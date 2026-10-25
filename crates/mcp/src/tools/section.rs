use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use kernel_host::geometry::Mesh;
use serde_json::{json, Map, Value};

use crate::mesh::slice::{self, Cut, Plane};
use crate::model::Renderer;
use crate::tools::{boolean, common, number};

pub struct Options {
    pub thickness: bool,
    pub step: f64,
    pub reach: f64,
    pub include_loops: bool,
    pub svg_dir: Option<PathBuf>,
}

impl Options {
    pub fn from_args(args: &Map<String, Value>) -> Result<Self> {
        Ok(Self {
            thickness: boolean(args, "thickness", true)?,
            step: number(args, "step", 0.5)?,
            reach: number(args, "reach", 60.0)?,
            include_loops: boolean(args, "include_loops", false)?,
            svg_dir: args
                .get("svg_dir")
                .and_then(Value::as_str)
                .map(PathBuf::from),
        })
    }
}

pub fn run(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<Value> {
    let (spec, rendered, _) = common(renderer, args)?;
    let planes = planes_from_args(args)?;
    let options = Options::from_args(args)?;
    let mut value = report(&rendered.evaluation.mesh, &planes, &options, &spec.label)?;
    if let Some(object) = value.as_object_mut() {
        object.insert("model".into(), json!(spec.label));
    }
    Ok(value)
}

pub fn report(mesh: &Mesh, planes: &[Plane], options: &Options, label: &str) -> Result<Value> {
    let mut results = Vec::with_capacity(planes.len());
    for plane in planes {
        let cut = slice::cut(mesh, plane);
        let mut entry = json!({
            "plane": plane.label(),
            "normal": plane.normal,
            "offset": plane.offset,
            "loops": cut.loops.len(),
            "area": cut.area(),
            "perimeter": cut.perimeter,
            "segments": cut.segments,
            "open_chains": cut.open_chains,
            "coplanar_triangles": cut.coplanar_triangles,
            "bounds": cut.bbox.map(|(lo, hi)| json!({ "min": lo, "max": hi }))
        });
        if options.thickness {
            if let Some((mm, at)) = slice::thickness(&cut, plane, options.step, options.reach) {
                entry["thinnest"] = json!({
                    "mm": mm,
                    "at": at,
                    "below_nozzle": mm < 0.4
                });
            } else {
                entry["thinnest"] = Value::Null;
            }
        }
        if options.include_loops {
            entry["loop_points"] = json!(cut.loops);
        }
        if let Some(directory) = &options.svg_dir {
            let path = directory.join(file_name(label, plane));
            write_svg(&path, &cut, plane)?;
            entry["svg"] = json!(path);
        }
        results.push(entry);
    }

    Ok(json!({ "planes": results }))
}

pub fn planes_from_args(args: &Map<String, Value>) -> Result<Vec<Plane>> {
    let mut planes = Vec::new();

    if let Some(list) = args.get("planes").and_then(Value::as_array) {
        for item in list {
            planes.push(plane_from_value(item)?);
        }
    }

    for axis in ["x", "y", "z"] {
        if let Some(values) = args.get(axis) {
            let values = values
                .as_array()
                .ok_or_else(|| anyhow::anyhow!("{axis} must be a list of numbers"))?;
            for value in values {
                let at = value
                    .as_f64()
                    .ok_or_else(|| anyhow::anyhow!("{axis} planes must be numbers"))?;
                planes.push(Plane::axis(axis, at).expect("axis is one of x, y, z"));
            }
        }
    }

    if let Some(axis) = args.get("axis").and_then(Value::as_str) {
        let at = args.get("at").and_then(Value::as_f64).unwrap_or(0.0);
        planes.push(Plane::axis(axis, at).ok_or_else(|| anyhow::anyhow!("unknown axis {axis:?}"))?);
    }

    if planes.is_empty() {
        bail!("give at least one plane: `planes`, or the x/y/z shorthand")
    }
    Ok(planes)
}

pub fn has_planes(args: &Map<String, Value>) -> bool {
    ["planes", "x", "y", "z", "axis"]
        .iter()
        .any(|key| args.contains_key(*key))
}

fn plane_from_value(value: &Value) -> Result<Plane> {
    let object = value
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("each plane must be an object"))?;
    let at = object.get("at").and_then(Value::as_f64).unwrap_or(0.0);
    if let Some(axis) = object.get("axis").and_then(Value::as_str) {
        return Plane::axis(axis, at).ok_or_else(|| anyhow::anyhow!("unknown axis {axis:?}"));
    }
    if let Some(normal) = object.get("normal") {
        let normal = normal
            .as_array()
            .filter(|values| values.len() == 3)
            .ok_or_else(|| anyhow::anyhow!("a plane normal needs three numbers"))?;
        let normal = [normal[0].as_f64(), normal[1].as_f64(), normal[2].as_f64()];
        let normal = match (normal[0], normal[1], normal[2]) {
            (Some(x), Some(y), Some(z)) => [x, y, z],
            _ => bail!("a plane normal needs three numbers"),
        };
        return Ok(Plane::new(normal, at));
    }
    bail!("a plane needs `axis` or `normal`, and optionally `at`")
}

fn file_name(label: &str, plane: &Plane) -> String {
    let stem = label.rfind('.').map(|dot| &label[..dot]).unwrap_or(label);
    let tag: String = plane
        .label()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{stem}_{tag}.svg")
}

fn write_svg(path: &Path, cut: &Cut, plane: &Plane) -> Result<()> {
    let (u, v) = cut.basis;
    if cut.bbox.is_none() {
        return Ok(());
    }
    let project = |p: crate::mesh::V3| [crate::mesh::dot(p, u), crate::mesh::dot(p, v)];
    let points: Vec<Vec<[f64; 2]>> = cut
        .loops
        .iter()
        .map(|loop_points| loop_points.iter().map(|p| project(*p)).collect())
        .collect();
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for loop_points in &points {
        for p in loop_points {
            min[0] = min[0].min(p[0]);
            min[1] = min[1].min(p[1]);
            max[0] = max[0].max(p[0]);
            max[1] = max[1].max(p[1]);
        }
    }
    let margin = 2.0;
    let width = (max[0] - min[0]).max(1e-6) + margin * 2.0;
    let height = (max[1] - min[1]).max(1e-6) + margin * 2.0;

    let mut data = String::new();
    for loop_points in &points {
        for (index, p) in loop_points.iter().enumerate() {
            let x = p[0] - min[0] + margin;
            let y = height - (p[1] - min[1] + margin);
            data.push_str(if index == 0 { "M" } else { "L" });
            data.push_str(&format!("{x:.4} {y:.4} "));
        }
        data.push('Z');
    }

    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width:.3}mm\" height=\"{height:.3}mm\" \
         viewBox=\"0 0 {width:.4} {height:.4}\">\n\
         <rect width=\"100%\" height=\"100%\" fill=\"white\"/>\n\
         <path d=\"{data}\" fill=\"#2f5c96\" fill-rule=\"evenodd\" stroke=\"#12294a\" \
         stroke-width=\"0.15\"/>\n\
         <text x=\"2\" y=\"{:.3}\" font-family=\"sans-serif\" font-size=\"{}\">{}</text>\n\
         </svg>\n",
        height - 1.0,
        (height * 0.05).clamp(2.0, 8.0),
        plane.label()
    );

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, svg)?;
    Ok(())
}
