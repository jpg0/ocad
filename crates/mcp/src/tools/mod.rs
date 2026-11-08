pub mod geomdiff;
pub mod leaktest;
pub mod meshcheck;
pub mod render;
pub mod section;
pub mod silhouette;
pub mod verify;
pub mod view;
pub mod xsection;

use anyhow::{bail, Result};
use kernel_host::Backend;
use serde_json::{json, Map, Value};

use crate::model::{spec_from_tool_args, ModelSpec, Rendered, Renderer};

pub struct RenderedImage {
    pub mime: &'static str,
    pub data: Vec<u8>,
}

pub struct ToolResult {
    pub value: Value,
    pub images: Vec<RenderedImage>,
}

impl ToolResult {
    pub fn json(value: Value) -> Self {
        Self {
            value,
            images: Vec::new(),
        }
    }
}

pub fn dispatch(
    renderer: &mut Renderer,
    name: &str,
    args: &Map<String, Value>,
) -> Result<ToolResult, String> {
    let result = match name {
        "render" => render::run(renderer, args).map(ToolResult::json),
        "meshcheck" => meshcheck::run(renderer, args).map(ToolResult::json),
        "section" => section::run(renderer, args).map(ToolResult::json),
        "leaktest" => leaktest::run(renderer, args).map(ToolResult::json),
        "geomdiff" => geomdiff::run(renderer, args).map(ToolResult::json),
        "verify" => verify::run(renderer, args).map(ToolResult::json),
        "silhouette" => silhouette::run(renderer, args),
        "xsection" | "cross_section" | "x_section" => xsection::run(renderer, args),
        "view" => view::run(renderer, args),
        other => {
            return Err(format!(
            "unknown tool {other:?}; try render, meshcheck, section, leaktest, geomdiff, verify, silhouette, xsection or view"
        ))
        }
    };
    result.map_err(|error| format!("{error:#}"))
}

pub fn common(
    renderer: &mut Renderer,
    args: &Map<String, Value>,
) -> Result<(ModelSpec, Rendered, Backend)> {
    let spec = spec_from_tool_args(args)?;
    let deg = degree(args, renderer)?;
    let backend = backend(renderer, args)?;
    let rendered = renderer.render(&spec, deg, backend)?;
    Ok((spec, rendered, backend))
}

pub fn degree(args: &Map<String, Value>, renderer: &Renderer) -> Result<f64> {
    let value = optional_number(args, "deg")?.unwrap_or(renderer.deg);
    if !value.is_finite() || value <= 0.0 {
        bail!("deg must be positive");
    }
    Ok(value)
}

pub fn backend(renderer: &Renderer, args: &Map<String, Value>) -> Result<Backend> {
    renderer.backend(args.get("backend").and_then(Value::as_str))
}

pub fn number(args: &Map<String, Value>, key: &str, default: f64) -> Result<f64> {
    Ok(optional_number(args, key)?.unwrap_or(default))
}

pub fn optional_number(args: &Map<String, Value>, key: &str) -> Result<Option<f64>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .map(Some)
            .ok_or_else(|| anyhow::anyhow!("{key} must be a number")),
    }
}

pub fn integer(args: &Map<String, Value>, key: &str, default: usize) -> Result<usize> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(value) => {
            let number = value
                .as_f64()
                .ok_or_else(|| anyhow::anyhow!("{key} must be a number"))?;
            if number < 0.0 {
                bail!("{key} must not be negative");
            }
            Ok(number as usize)
        }
    }
}

pub fn boolean(args: &Map<String, Value>, key: &str, default: bool) -> Result<bool> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(value) => value
            .as_bool()
            .ok_or_else(|| anyhow::anyhow!("{key} must be a boolean")),
    }
}

pub fn bounds_json(bounds: Option<(crate::mesh::V3, crate::mesh::V3)>) -> Value {
    match bounds {
        Some((lo, hi)) => json!({ "min": lo, "max": hi }),
        None => Value::Null,
    }
}

pub fn list(deg: f64) -> Value {
    json!([
        tool(
            "render",
            "Render an OpenVCAD (.ml/.ocad) or OpenSCAD (.scad) model to a mesh and report \
             its triangle count, bounds, volume and Kernel fidelity. Use this first to confirm \
             the model evaluates; every other tool renders through the same path.",
            schema(
                json!({
                    "out": { "type": "string", "description": "Write a binary STL here as well." }
                }),
                vec![],
                true,
                deg
            )
        ),
        tool(
            "meshcheck",
            "Check whether a rendered mesh is a solid: open edges, non-manifold edges (parts \
             meeting at zero thickness), winding consistency, loose bodies, volume and Euler \
             characteristic. Run this before geomdiff: a boolean over a non-watertight solid \
             invents volume.",
            schema(
                json!({
                    "list": { "type": "integer", "description": "How many bad edges to sample (default 10)." }
                }),
                vec![],
                true,
                deg
            )
        ),
        tool(
            "section",
            "Cut a model with planes and report closed loops, material area, perimeter and the \
             thinnest wall in each plane, with the point where it occurs. A gap or a wall thinner \
             than a nozzle is invisible from outside; this is where it shows.",
            schema(
                json!({
                    "planes": {
                        "type": "array",
                        "description": "Planes to cut at. Use {axis: x|y|z, at: mm} or {normal: [x,y,z], at: mm}.",
                        "items": { "type": "object" }
                    },
                    "x": { "type": "array", "items": { "type": "number" }, "description": "Shorthand: x planes." },
                    "y": { "type": "array", "items": { "type": "number" }, "description": "Shorthand: y planes." },
                    "z": { "type": "array", "items": { "type": "number" }, "description": "Shorthand: z planes." },
                    "axis": { "type": "string", "enum": ["x", "y", "z"] },
                    "at": { "type": "number", "description": "Offset when using `axis` alone." },
                    "thickness": { "type": "boolean", "description": "Measure the thinnest wall (default true)." },
                    "step": { "type": "number", "description": "Sampling step along the section boundary, mm (default 0.5)." },
                    "reach": { "type": "number", "description": "Longest wall to measure, mm (default 60)." },
                    "include_loops": { "type": "boolean", "description": "Return every loop's points (default false)." },
                    "svg_dir": { "type": "string", "description": "Write one SVG of the loops per plane here." }
                }),
                vec![],
                true,
                deg
            )
        ),
        tool(
            "leaktest",
            "Voxel flood-fill: with `seed`, report the water level at which the basin containing \
             that air point first reaches the outside; without one, list the enclosed voids with \
             volume, bounds and centroid. A gap narrower than one voxel can read as closed, so \
             report the pitch alongside the answer.",
            schema(
                json!({
                    "pitch": { "type": "number", "description": "Voxel size in mm (default 0.5)." },
                    "seed": {
                        "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3,
                        "description": "A point in the air just above the basin floor."
                    },
                    "max_cells": { "type": "integer", "description": "Grid size cap (default 64000000)." },
                    "limit": { "type": "integer", "description": "Voids to list (default 12)." }
                }),
                vec![],
                true,
                deg
            )
        ),
        tool(
            "geomdiff",
            "Render two versions of a model, subtract each from the other in the Kernel, and list \
             the lumps of material that differ with volume and bounding box. A refactor meant to be \
             geometry-neutral should come back empty. Run meshcheck on both first.",
            schema(
                json!({
                    "a": { "type": ["string", "object"], "description": "The before model: a path, or {path|source, language, defines}." },
                    "b": { "type": ["string", "object"], "description": "The after model: a path, or {path|source, language, defines}." },
                    "ignore_z": { "description": "Mask a band you changed on purpose: [lo, hi] or \"lo,hi\"." },
                    "limit": { "type": "integer", "description": "Lumps to list per direction (default 12)." },
                    "force": { "type": "boolean", "description": "Diff even when an input is not watertight." }
                }),
                vec!["a", "b"],
                false,
                deg
            )
        ),
        tool(
            "verify",
            "One call, one verdict: render once, then meshcheck, sections at 25/50/75% of height \
             (or the planes you give), leaktest, and geomdiff against a baseline when supplied. \
             Returns ok plus the findings; geomdiff is refused unless the model is watertight.",
            schema(
                json!({
                    "checks": {
                        "type": "array", "items": { "type": "string" },
                        "description": "Subset of meshcheck, section, leaktest, geomdiff. Default: all."
                    },
                    "baseline": { "type": ["string", "object"], "description": "Compare against this earlier model." },
                    "pitch": { "type": "number", "description": "Voxel size for leaktest (default 0.5)." },
                    "seed": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "planes": { "type": "array", "items": { "type": "object" } },
                    "x": { "type": "array", "items": { "type": "number" } },
                    "y": { "type": "array", "items": { "type": "number" } },
                    "z": { "type": "array", "items": { "type": "number" } },
                    "axis": { "type": "string", "enum": ["x", "y", "z"] },
                    "at": { "type": "number" },
                    "ignore_z": { "description": "Passed to geomdiff: [lo, hi] or \"lo,hi\"." },
                    "force": { "type": "boolean", "description": "Diff even when the model is not watertight." },
                    "list": { "type": "integer", "description": "Bad edges to sample (default 10)." }
                }),
                vec![],
                true,
                deg
            )
        ),
        tool(
            "silhouette",
            "Project the model along any orthographic direction and return one unlabelled PNG per \
             view, one pixel per grid cell. Also report the filled cell count, its area and the \
             projected bounds. The caller chooses the cell size, so sub-millimetre grids work for \
             small parts.",
            schema(
                json!({
                    "views": {
                        "type": "array",
                        "description": "Named views (top, front, end) or {eye, up?, name?} objects for an arbitrary direction. Defaults to all three named views.",
                        "items": {
                            "oneOf": [
                                { "type": "string", "enum": ["top", "front", "end"] },
                                {
                                    "type": "object",
                                    "properties": {
                                        "eye": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": "Direction from the model toward the camera." },
                                        "up": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": "Screen-up hint; defaults to +Z, or +Y when eye is vertical." },
                                        "name": { "type": "string", "description": "Label for the report and file name." }
                                    },
                                    "required": ["eye"]
                                }
                            ]
                        }
                    },
                    "pitch": {
                        "type": "number",
                        "description": "Grid cell size in mm; required, may be less than 1."
                    },
                    "out_dir": {
                        "type": "string",
                        "description": "Write <stem>_<view>.png here."
                    }
                }),
                vec!["pitch"],
                true,
                deg
            )
        ),
        tool(
            "xsection",
            "Cut the model with a plane and produce a cross-section PNG image (with scale and dimension indicators) \
             as well as loop count, material area and perimeter metrics.",
            schema(
                json!({
                    "plane": {
                        "description": "Cutting plane: an object with `axis` (\"x\", \"y\", \"z\") or `normal` ([x, y, z]), and `at` (number), or a string like \"z=5\"."
                    },
                    "axis": {
                        "type": "string",
                        "enum": ["x", "y", "z"],
                        "description": "Cutting plane axis shorthand."
                    },
                    "at": {
                        "type": "number",
                        "description": "Offset along the cutting plane axis or normal (default 0)."
                    },
                    "normal": {
                        "type": "array",
                        "items": { "type": "number" },
                        "minItems": 3,
                        "maxItems": 3,
                        "description": "Cutting plane normal vector [x, y, z]."
                    },
                    "planes": {
                        "type": "array",
                        "description": "Multiple cutting planes to section."
                    },
                    "px_per_mm": {
                        "type": "number",
                        "description": "Pixel density in pixels per millimetre (default 8, max 64)."
                    },
                    "out": {
                        "type": "string",
                        "description": "File path to write the section PNG (or SVG) image to."
                    },
                    "out_dir": {
                        "type": "string",
                        "description": "Directory to write <stem>_<plane>.png and .svg images to."
                    }
                }),
                vec![],
                true,
                deg
            )
        ),
        tool(
            "view",
            "Render a shaded image of the model from any direction with z-buffering, flat Lambert shading, silhouette and crease edge lines, and a scale bar.",
            schema(
                json!({
                    "eye": {
                        "description": "Named view (top, front, end, iso) or a direction vector [x, y, z]. Defaults to iso."
                    },
                    "up": {
                        "type": "array",
                        "items": { "type": "number" },
                        "minItems": 3,
                        "maxItems": 3,
                        "description": "Camera up direction vector [x, y, z]."
                    },
                    "size": {
                        "type": "integer",
                        "description": "Longest image side in pixels (default 800)."
                    },
                    "fov": {
                        "type": "number",
                        "description": "Field of view in degrees (absent = orthographic; present = perspective)."
                    },
                    "out": {
                        "type": "string",
                        "description": "File path to write the PNG image to."
                    },
                    "out_dir": {
                        "type": "string",
                        "description": "Directory to write <stem>_<view>.png to."
                    }
                }),
                vec![],
                true,
                deg
            )
        )
    ])
}

fn tool(name: &str, description: &str, input_schema: Value) -> Value {
    json!({ "name": name, "description": description, "inputSchema": input_schema })
}

fn schema(extras: Value, required: Vec<&str>, needs_model: bool, deg: f64) -> Value {
    let mut properties = base_properties(deg);
    if let Some(extra) = extras.as_object() {
        for (key, value) in extra {
            properties.insert(key.clone(), value.clone());
        }
    }
    let mut schema = json!({
        "type": "object",
        "properties": properties,
        "required": required
    });
    if needs_model {
        schema["anyOf"] = json!([
            { "required": ["model"] },
            { "required": ["source"] }
        ]);
    }
    schema
}

fn base_properties(deg: f64) -> Map<String, Value> {
    let mut properties = Map::new();
    properties.insert(
        "model".into(),
        json!({ "type": "string", "description": "Path to a .ml, .ocad or .scad file." }),
    );
    properties.insert(
        "source".into(),
        json!({ "type": "string", "description": "Inline model source; requires `language`." }),
    );
    properties.insert(
        "language".into(),
        json!({ "type": "string", "enum": ["openvcad", "openscad"], "description": "Needed for inline source; inferred from the extension for a path." }),
    );
    properties.insert(
        "defines".into(),
        json!({
            "type": "object",
            "additionalProperties": { "type": ["number", "string", "boolean"] },
            "description": "OCaml let-bindings (or OpenSCAD variables) prepended to the source."
        }),
    );
    properties.insert(
        "deg".into(),
        json!({ "type": "number", "description": format!("Tessellation tolerance in degrees (default {deg}).") }),
    );
    properties.insert(
        "backend".into(),
        json!({ "type": "string", "enum": ["vcad", "occt"], "description": "Kernel backend; defaults to the build's preference." }),
    );
    properties
}

#[cfg(test)]
mod tests {
    use super::list;

    #[test]
    fn every_tool_reports_the_servers_degree() {
        let value = list(7.5);
        let tools = value.as_array().expect("a tool list");
        assert!(!tools.is_empty());
        for tool in tools {
            let description = tool["inputSchema"]["properties"]["deg"]["description"]
                .as_str()
                .expect("a deg description");
            assert!(description.contains("7.5"), "{description}");
        }
    }
}
