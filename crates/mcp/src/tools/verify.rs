use anyhow::Result;
use serde_json::{json, Map, Value};

use crate::mesh::bounds;
use crate::mesh::slice::Plane;
use crate::model::Renderer;
use crate::tools::{boolean, common, geomdiff, integer, leaktest, section};

pub fn run(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<Value> {
    let (spec, rendered, backend) = common(renderer, args)?;
    let mesh = &rendered.evaluation.mesh;
    let list = integer(args, "list", 10)?;
    let force = boolean(args, "force", false)?;
    let checks: Vec<String> = args
        .get("checks")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(|value| value.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let want = |name: &str| checks.is_empty() || checks.iter().any(|check| check == name);

    let mut defects: Vec<String> = Vec::new();
    let mut findings: Vec<String> = Vec::new();

    let report = crate::mesh::manifold::check(mesh, list);
    if want("meshcheck") {
        if !report.watertight {
            defects.push(format!(
                "the surface is not closed ({} open, {} non-manifold edges)",
                report.open_edges, report.non_manifold_edges
            ));
        }
        if !report.winding_consistent {
            defects.push(format!(
                "{} edges are traversed the same way by both faces",
                report.inconsistent_edges
            ));
        }
        if report.bodies > 1 {
            defects.push(format!("{} loose bodies", report.bodies));
        }
        if report.degenerate_triangles > 0 {
            findings.push(format!(
                "{} degenerate triangles",
                report.degenerate_triangles
            ));
        }
    }

    let leak_value = if want("leaktest") {
        let pitch = crate::tools::number(args, "pitch", 0.5)?;
        let max_cells = integer(args, "max_cells", 64_000_000)?;
        let limit = integer(args, "limit", 12)?;
        let seed = leaktest::seed_from_args(args)?;
        match leaktest::analysis(mesh, pitch, max_cells, seed, limit) {
            Ok(value) => {
                let voids = value["voids"]["count"].as_u64().unwrap_or(0);
                if voids > 0 {
                    findings.push(format!(
                        "{voids} enclosed air volume(s), {} mm3 total (is a hollow solid intended?)",
                        value["voids"]["volume"].as_f64().unwrap_or(0.0).round()
                    ));
                }
                if let Some(true) = value["spill"]["leaks"].as_bool() {
                    findings.push(format!(
                        "the seeded basin reaches the outside at z = {} mm",
                        value["spill"]["level"].as_f64().unwrap_or(0.0).round()
                    ));
                }
                Some(value)
            }
            Err(error) => {
                findings.push(format!("leaktest skipped: {error:#}"));
                None
            }
        }
    } else {
        None
    };

    let planes = if section::has_planes(args) {
        section::planes_from_args(args)?
    } else {
        default_planes(mesh)
    };
    let section_value = if want("section") {
        let options = section::Options::from_args(args)?;
        let value = section::report(mesh, &planes, &options, &spec.label)?;
        if let Some(entries) = value["planes"].as_array() {
            for entry in entries {
                let plane = entry["plane"].as_str().unwrap_or("?");
                if let Some(mm) = entry["thinnest"]["mm"].as_f64() {
                    if mm > 0.0 && mm < 0.4 {
                        findings.push(format!(
                            "{plane}: thinnest wall {mm:.2} mm, below a 0.4 mm nozzle"
                        ));
                    }
                }
                if entry["open_chains"].as_u64().unwrap_or(0) > 0 {
                    findings.push(format!(
                        "{plane}: {} section chains did not close - the cut is not a clean loop",
                        entry["open_chains"].as_u64().unwrap_or(0)
                    ));
                }
            }
        }
        Some(value)
    } else {
        None
    };

    let diff_value = match args.get("baseline") {
        None | Some(Value::Null) => None,
        Some(baseline) => {
            if !report.watertight && !force {
                findings
                    .push("skipped geomdiff: the model is not watertight (run meshcheck)".into());
                None
            } else {
                let baseline = crate::model::spec_from_value(baseline, None, None, None)?;
                let deg = crate::tools::degree(args, renderer)?;
                let limit = integer(args, "limit", 12)?;
                let band = geomdiff_ignore(args);
                let value = geomdiff::compare(
                    renderer, &baseline, &spec, deg, backend, band, limit, force,
                )?;
                let lumps = value["lost"]["lumps"].as_u64().unwrap_or(0)
                    + value["gained"]["lumps"].as_u64().unwrap_or(0);
                if lumps > 0 {
                    defects.push(format!(
                        "{lumps} lump(s) of material changed against the baseline"
                    ));
                }
                if value["trustworthy"].as_bool() == Some(false) {
                    findings.push(
                        "geomdiff is not trustworthy: an input is not watertight, or the Kernel \
                         declined the boolean - treat the diff as unknown, not empty"
                            .into(),
                    );
                }
                Some(value)
            }
        }
    };

    Ok(json!({
        "ok": defects.is_empty(),
        "model": spec.label,
        "backend": backend.name(),
        "fidelity": rendered.evaluation.fidelity.as_str(),
        "defects": defects,
        "findings": findings,
        "meshcheck": report,
        "section": section_value,
        "leaktest": leak_value,
        "geomdiff": diff_value,
        "warnings": rendered.warnings,
        "elapsed_ms": (rendered.elapsed_ms * 10.0).round() / 10.0
    }))
}

fn default_planes(mesh: &kernel_host::geometry::Mesh) -> Vec<Plane> {
    let Some((lo, hi)) = bounds(mesh) else {
        return Vec::new();
    };
    let height = hi[2] - lo[2];
    [0.25, 0.5, 0.75]
        .iter()
        .map(|fraction| Plane::axis("z", lo[2] + height * fraction).expect("z is an axis"))
        .collect()
}

fn geomdiff_ignore(args: &Map<String, Value>) -> Option<(f64, f64)> {
    match args.get("ignore_z") {
        Some(Value::Array(values)) if values.len() == 2 => {
            match (values[0].as_f64(), values[1].as_f64()) {
                (Some(lo), Some(hi)) => Some((lo, hi)),
                _ => None,
            }
        }
        Some(Value::String(text)) => {
            let mut parts = text.split(',');
            let lo = parts.next()?.trim().parse().ok()?;
            let hi = parts.next()?.trim().parse().ok()?;
            Some((lo, hi))
        }
        _ => None,
    }
}
