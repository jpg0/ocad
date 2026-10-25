use anyhow::{bail, Result};
use kernel_host::geometry::Mesh;
use serde_json::{json, Map, Value};

use crate::mesh::{lumps, manifold};
use crate::model::{spec_from_value, ModelSpec, Renderer};
use crate::tools::{backend, boolean, degree, integer};
use crate::treeops;

pub fn run(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<Value> {
    let a = args
        .get("a")
        .ok_or_else(|| anyhow::anyhow!("geomdiff needs `a`, the before model"))?;
    let b = args
        .get("b")
        .ok_or_else(|| anyhow::anyhow!("geomdiff needs `b`, the after model"))?;
    let a = spec_from_value(a, None, None, None)?;
    let b = spec_from_value(b, None, None, None)?;
    let deg = degree(args, renderer)?;
    let backend = backend(renderer, args)?;
    let limit = integer(args, "limit", 12)?;
    let ignore_z = ignore_z(args)?;
    let force = boolean(args, "force", false)?;
    compare(renderer, &a, &b, deg, backend, ignore_z, limit, force)
}

#[allow(clippy::too_many_arguments)]
pub fn compare(
    renderer: &mut Renderer,
    a: &ModelSpec,
    b: &ModelSpec,
    deg: f64,
    backend: kernel_host::Backend,
    ignore_z: Option<(f64, f64)>,
    limit: usize,
    force: bool,
) -> Result<Value> {
    let prepared_a = renderer.prepare(a, deg)?;
    let prepared_b = renderer.prepare(b, deg)?;
    let evaluation_a = renderer.realize(&prepared_a.tree, prepared_a.deg, backend)?;
    let evaluation_b = renderer.realize(&prepared_b.tree, prepared_b.deg, backend)?;

    let report_a = manifold::check(&evaluation_a.mesh, 0);
    let report_b = manifold::check(&evaluation_b.mesh, 0);
    let mut warnings = Vec::new();
    for (label, report) in [(&a.label, &report_a), (&b.label, &report_b)] {
        if !report.watertight {
            warnings.push(format!(
                "{label} is not a closed solid - run meshcheck on it first; these lumps may include phantom volumes"
            ));
        }
    }
    if !force && !warnings.is_empty() {
        bail!(
            "refusing to diff: {}. Pass \"force\": true if you want the numbers anyway",
            warnings.join("; ")
        );
    }

    let mut lost_tree = treeops::difference(&prepared_a.tree, &prepared_b.tree);
    let mut gained_tree = treeops::difference(&prepared_b.tree, &prepared_a.tree);
    if let Some((lo, hi)) = ignore_z {
        lost_tree = treeops::mask_band(&lost_tree, lo, hi);
        gained_tree = treeops::mask_band(&gained_tree, lo, hi);
    }

    if let Some(directory) = std::env::var_os("OPENVCAD_MCP_DUMP") {
        let directory = std::path::PathBuf::from(directory);
        let _ = std::fs::write(
            directory.join("a.tree.json"),
            serde_json::to_vec_pretty(&prepared_a.tree)?,
        );
        let _ = std::fs::write(
            directory.join("b.tree.json"),
            serde_json::to_vec_pretty(&prepared_b.tree)?,
        );
        let _ = std::fs::write(
            directory.join("lost.tree.json"),
            serde_json::to_vec_pretty(&lost_tree)?,
        );
        let _ = std::fs::write(
            directory.join("gained.tree.json"),
            serde_json::to_vec_pretty(&gained_tree)?,
        );
    }

    let (lost, lost_note) = realize_optional(renderer, &lost_tree, prepared_a.deg, backend)?;
    let (gained, gained_note) = realize_optional(renderer, &gained_tree, prepared_a.deg, backend)?;

    Ok(json!({
        "a": input_summary(&report_a),
        "b": input_summary(&report_b),
        "lost": summarize(lost.as_ref(), lost_note.as_deref(), limit),
        "gained": summarize(gained.as_ref(), gained_note.as_deref(), limit),
        "trustworthy": report_a.watertight
            && report_b.watertight
            && lost_note.is_none()
            && gained_note.is_none(),
        "warnings": warnings,
        "backend": backend.name()
    }))
}

fn realize_optional(
    renderer: &Renderer,
    tree: &kernel_host::geometry::Tree,
    deg: f64,
    backend: kernel_host::Backend,
) -> Result<(Option<Mesh>, Option<String>)> {
    match renderer.realize(tree, deg, backend) {
        Ok(evaluation) => Ok((
            if evaluation.mesh.triangles.is_empty() {
                None
            } else {
                Some(evaluation.mesh)
            },
            None,
        )),
        Err(error) if format!("{error:#}").to_ascii_lowercase().contains("empty") => {
            Ok((None, Some(format!("{error:#}"))))
        }
        Err(error) => Err(error),
    }
}

fn input_summary(report: &manifold::MeshReport) -> Value {
    json!({
        "triangles": report.triangles,
        "volume": report.volume,
        "watertight": report.watertight,
        "bodies": report.bodies
    })
}

fn summarize(mesh: Option<&Mesh>, note: Option<&str>, limit: usize) -> Value {
    let Some(mesh) = mesh else {
        return json!({
            "empty": true,
            "total_volume": 0.0,
            "lumps": 0,
            "open_shells": 0,
            "items": [],
            "note": note
        });
    };
    let parts = lumps::split(mesh);
    let total: f64 = parts
        .iter()
        .filter(|lump| lump.watertight)
        .map(|lump| lump.volume)
        .sum();
    let open_shells = parts.iter().filter(|lump| !lump.watertight).count();
    json!({
        "empty": parts.is_empty(),
        "total_volume": total,
        "lumps": parts.len() - open_shells,
        "open_shells": open_shells,
        "items": parts.iter().take(limit).collect::<Vec<_>>(),
        "note": note
    })
}

fn ignore_z(args: &Map<String, Value>) -> Result<Option<(f64, f64)>> {
    match args.get("ignore_z") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(values)) if values.len() == 2 => {
            let lo = values[0]
                .as_f64()
                .ok_or_else(|| anyhow::anyhow!("ignore_z needs two numbers"))?;
            let hi = values[1]
                .as_f64()
                .ok_or_else(|| anyhow::anyhow!("ignore_z needs two numbers"))?;
            Ok(Some((lo, hi)))
        }
        Some(Value::String(text)) => {
            let mut parts = text.split(',');
            let lo = parts
                .next()
                .and_then(|v| v.trim().parse::<f64>().ok())
                .ok_or_else(|| anyhow::anyhow!("ignore_z must look like \"9,13\""))?;
            let hi = parts
                .next()
                .and_then(|v| v.trim().parse::<f64>().ok())
                .ok_or_else(|| anyhow::anyhow!("ignore_z must look like \"9,13\""))?;
            Ok(Some((lo, hi)))
        }
        Some(_) => bail!("ignore_z must be [lo, hi] or \"lo,hi\""),
    }
}
