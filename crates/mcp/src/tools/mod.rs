pub mod feature;
pub mod geomdiff;
pub mod guide;
pub mod leaktest;
pub mod meshcheck;
pub mod pancake;
pub mod projects;
pub mod rename;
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
        "request_feature" => feature::run(args).map(ToolResult::json),
        "dsl_guide" => guide::run().map(ToolResult::json),
        "rename" => rename::run(args).map(ToolResult::json),
        "list_projects" => projects::list_projects(renderer, args).map(ToolResult::json),
        "read_project_file" => projects::read_project_file(renderer, args).map(ToolResult::json),
        "read_chat" => projects::read_chat(renderer, args).map(ToolResult::json),
        "search_chats" => projects::search_chats(renderer, args).map(ToolResult::json),
        "slicer_status" => pancake::status(args).map(ToolResult::json),
        "slicer_project" => pancake::project(args).map(ToolResult::json),
        "slicer_settings" => pancake::settings(args).map(ToolResult::json),
        "slicer_filaments" => pancake::filaments(args).map(ToolResult::json),
        "slicer_objects" => pancake::objects(args).map(ToolResult::json),
        "slicer_slice" => pancake::slice(renderer, args).map(ToolResult::json),
        "slicer_inspect" => pancake::inspect(args).map(ToolResult::json),
        "slicer_render" => pancake::render(args),
        "slicer_printers" => pancake::printers(args).map(ToolResult::json),
        "slicer_send_to_plate" => pancake::send_to_plate(renderer, args).map(ToolResult::json),
        "set_viewport" => set_viewport(args).map(ToolResult::json),
        other => {
            return Err(format!(
            "unknown tool {other:?}; try dsl_guide, request_feature, render, meshcheck, section, leaktest, geomdiff, verify, silhouette, xsection, view, rename, set_viewport, list_projects, read_project_file, read_chat, search_chats, or slicer_*"
        ))
        }
    };
    result.map_err(|error| format!("{error:#}"))
}

fn set_viewport(args: &Map<String, Value>) -> Result<Value> {
    let mode = args
        .get("mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match mode.as_str() {
        "design" | "slice" | "print" => Ok(json!({ "ok": true, "mode": mode })),
        _ => anyhow::bail!("`mode` must be one of \"design\", \"slice\", or \"print\""),
    }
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
            "Render an OCAD (.ml/.ocad) or OpenSCAD (.scad) model to a mesh and report \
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
        ),
        tool(
            "dsl_guide",
            "How to write an OCAD Model: the DSL's shapes, placement with anchors and attach, what is slow to build and what to build instead, and the check loop. Call it before writing or restructuring a model.",
            plain_schema(json!({}), vec![])
        ),
        tool(
            "request_feature",
            "Draft a GitHub issue asking for an operation the OCAD language lacks, and open it pre-filled in the browser for the user to review and submit. Nothing is filed by this call. Use it when a model needs something OpenCascade can do that the DSL cannot express, or you worked around a gap at a real cost. Describe the operation and the OCCT API only: never include model source, file paths or other project details.",
            plain_schema(
                json!({
                    "title": { "type": "string", "description": "Short issue title naming the operation, e.g. \"Variable-radius fillet\"." },
                    "missing": { "type": "string", "description": "What the DSL cannot do, in general terms." },
                    "occt_api": { "type": "string", "description": "The OpenCascade class or function that would implement it, if known." },
                    "workaround": { "type": "string", "description": "What you did instead, in general terms." },
                    "cost": { "type": "string", "description": "What the workaround costs: render seconds, lost accuracy, extra code. Use a measured number if you have one." }
                }),
                vec!["title", "missing"]
            )
        ),
        tool(
            "rename",
            "Rename a model file in place (same directory). Preserves the current extension when `name` has none.",
            plain_schema(
                json!({
                    "model": { "type": "string", "description": "Path to the existing .ml, .ocad or .scad file." },
                    "name": { "type": "string", "description": "New filename (without directory separators)." }
                }),
                vec!["model", "name"]
            )
        ),
        tool(
            "slicer_status",
            "Check PancakeSlicer health and available printers, processes, filaments, and slicing methods.",
            plain_schema(
                json!({
                    "printer": { "type": "string", "description": "Optional printer profile filter for methods." }
                }),
                vec![]
            )
        ),
        tool(
            "slicer_project",
            "Read the current foreground PancakeSlicer project state: objects on the build plate (with transforms and source assets), active printer and process profiles, dirty setting overrides, and filaments.",
            plain_schema(
                json!({
                    "project_id": { "type": "string", "description": "Optional PancakeSlicer project ID (defaults to PANCAKE_PROJECT_ID)." }
                }),
                vec![]
            )
        ),
        tool(
            "slicer_settings",
            "Edit the foreground PancakeSlicer project's printer profile, process profile, process/machine setting overrides, or active plate index non-destructively (including unsetting or resetting dirty overrides).",
            plain_schema(
                json!({
                    "project_id": { "type": "string", "description": "Optional PancakeSlicer project ID (defaults to PANCAKE_PROJECT_ID)." },
                    "printer": { "type": "string", "description": "Switch the active printer profile." },
                    "process": { "type": "string", "description": "Switch the active process profile." },
                    "settings": { "type": "object", "description": "Process setting overrides to merge into `dirty.process` (e.g. layer_height, wall_loops, sparse_infill_density, enable_support)." },
                    "machine_settings": { "type": "object", "description": "Machine setting overrides to merge into `dirty.machine`." },
                    "unset": { "type": "array", "items": { "type": "string" }, "description": "Keys to remove from `dirty.process`." },
                    "unset_machine": { "type": "array", "items": { "type": "string" }, "description": "Keys to remove from `dirty.machine`." },
                    "reset_process": { "type": "boolean", "description": "Clear all `dirty.process` overrides before applying `settings` (default false)." },
                    "reset_machine": { "type": "boolean", "description": "Clear all `dirty.machine` overrides before applying `machine_settings` (default false)." },
                    "plate_index": { "type": "integer", "minimum": 1, "description": "Active 1-based plate index." }
                }),
                vec![]
            )
        ),
        tool(
            "slicer_objects",
            "Edit objects and instances on the foreground PancakeSlicer build plate: transform (move, rotate, scale), set per-object print settings, clone copies, rename, or remove objects/instances.",
            plain_schema(
                json!({
                    "project_id": { "type": "string", "description": "Optional PancakeSlicer project ID (defaults to PANCAKE_PROJECT_ID)." },
                    "action": {
                        "type": "string",
                        "enum": ["transform", "set_settings", "clone", "remove", "rename"],
                        "description": "Object operation to perform."
                    },
                    "object": {
                        "type": ["integer", "string"],
                        "description": "Target object ID or name; omit to target all objects on the plate."
                    },
                    "instance_id": {
                        "type": "integer",
                        "description": "Optional instance ID for transform, clone, or remove."
                    },
                    "x": { "type": "number", "description": "Build-plate X position in mm (for transform)." },
                    "y": { "type": "number", "description": "Build-plate Y position in mm (for transform)." },
                    "rot_x": { "type": "number", "description": "X rotation in degrees (for transform)." },
                    "rot_y": { "type": "number", "description": "Y rotation in degrees (for transform)." },
                    "rot_z": { "type": "number", "description": "Z rotation in degrees (for transform)." },
                    "scale": {
                        "oneOf": [
                            { "type": "number" },
                            { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 }
                        ],
                        "description": "Uniform scale factor or [sx, sy, sz] (for transform)."
                    },
                    "settings": { "type": "object", "description": "Per-object setting overrides to merge (for set_settings)." },
                    "unset": { "type": "array", "items": { "type": "string" }, "description": "Per-object setting keys to remove (for set_settings)." },
                    "replace": { "type": "boolean", "description": "Replace existing per-object settings instead of merging (for set_settings)." },
                    "count": { "type": "integer", "minimum": 1, "description": "Number of duplicate instances to add (for clone, default 1)." },
                    "spacing_x": { "type": "number", "description": "X offset in mm between cloned instances (default 25)." },
                    "spacing_y": { "type": "number", "description": "Y offset in mm between cloned instances (default 0)." },
                    "name": { "type": "string", "description": "New object name (for rename)." }
                }),
                vec!["action"]
            )
        ),
        tool(
            "slicer_filaments",
            "Edit the foreground PancakeSlicer project's filaments non-destructively: set filament slot profiles, merge or replace per-slot filament setting overrides (e.g. colour, temperatures, flow ratio), and assign build-plate objects to 1-based extruder/filament slots.",
            plain_schema(
                json!({
                    "project_id": { "type": "string", "description": "Optional PancakeSlicer project ID (defaults to PANCAKE_PROJECT_ID)." },
                    "filaments": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Replace the project's ordered list of filament profile names (slots 1..N)."
                    },
                    "slot": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "1-based filament slot index to update with `profile` and/or `settings`."
                    },
                    "profile": {
                        "type": "string",
                        "description": "Filament profile name for `slot` (e.g. from `slicer_status`)."
                    },
                    "settings": {
                        "type": "object",
                        "description": "Filament parameter overrides to merge into `filamentEdits` for `slot` (e.g. filament_colour, nozzle_temperature, hot_plate_temp)."
                    },
                    "filament_edits": {
                        "type": "object",
                        "description": "Map of 0-based slot keys (e.g. \"0\", \"1\") to filament setting override objects."
                    },
                    "replace_edits": {
                        "type": "boolean",
                        "description": "Replace existing edits for the target slot or all slots instead of merging (default false)."
                    },
                    "assignments": {
                        "type": "array",
                        "description": "Assign objects on the plate to 1-based extruder/filament slots.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "object": {
                                    "type": ["integer", "string"],
                                    "description": "Object id or name to assign; omit to assign all objects on the plate."
                                },
                                "extruder": {
                                    "type": "integer",
                                    "minimum": 1,
                                    "description": "1-based filament slot / extruder index."
                                }
                            },
                            "required": ["extruder"]
                        }
                    }
                }),
                vec![]
            )
        ),
        tool(
            "slicer_slice",
            "Slice an OCAD/OpenSCAD model (rendered to binary STL or STEP), an already-uploaded sha256, or the current foreground plate (when `model`, `source`, and `sha256` are omitted with `target: \"ui\"`) using PancakeSlicer and wait for the job to finish. Defaults to `target: \"ui\"`, which inherits foreground printer/process/settings unless overridden and merges updates non-destructively into the foreground PancakeSlicer project; use `target: \"headless\"` only for an isolated background slice.",
            schema(
                json!({
                    "target": { "type": "string", "enum": ["ui", "headless"], "description": "Use \"ui\" (default) to apply the model and overrides to the foreground PancakeSlicer session, or \"headless\" for an isolated background slice." },
                    "sha256": { "type": "string", "description": "Existing uploaded file sha256 instead of rendering a model." },
                    "project_id": { "type": "string", "description": "Optional target PancakeSlicer project ID (defaults to PANCAKE_PROJECT_ID when target is \"ui\")." },
                    "format": { "type": "string", "enum": ["stl", "step"], "description": "Export format when rendering a model (default stl)." },
                    "printer": { "type": "string", "description": "Printer profile name." },
                    "process": { "type": "string", "description": "Process profile name." },
                    "filaments": { "type": "array", "items": { "type": "string" }, "description": "Filament profiles." },
                    "method": { "type": "string", "description": "Slicing method identifier." },
                    "output": { "type": "object", "description": "Optional output specification." },
                    "settings": { "type": "object", "description": "Optional slicer setting overrides." },
                    "timeout": { "type": "integer", "description": "Maximum seconds to wait for slicing (default 300)." }
                }),
                vec![],
                false,
                deg
            )
        ),
        tool(
            "set_viewport",
            "Switch the OCAD Studio viewport tab shown to the user (`design`, `slice`, or `print`). Use `slice` after slicing to show PancakeSlicer, `print` to show Bambuddy, or `design` to return to the 3D CAD viewport.",
            plain_schema(
                json!({
                    "mode": {
                        "type": "string",
                        "enum": ["design", "slice", "print"],
                        "description": "Viewport tab to display."
                    }
                }),
                vec!["mode"]
            )
        ),
        tool(
            "slicer_inspect",
            "Inspect a completed PancakeSlicer job, or compare it against another job with `compare_to`.",
            plain_schema(
                json!({
                    "job_id": { "type": "string", "description": "Slice job ID." },
                    "compare_to": { "type": "string", "description": "Optional baseline job ID to compare against." }
                }),
                vec!["job_id"]
            )
        ),
        tool(
            "slicer_render",
            "Render a PNG image of a PancakeSlicer job toolpath or layer preview.",
            plain_schema(
                json!({
                    "job_id": { "type": "string", "description": "Slice job ID." },
                    "mode": { "type": "string", "description": "Render mode." },
                    "layer": { "type": "integer", "description": "Layer index to render." },
                    "z": { "type": "number", "description": "Z height in mm to render." },
                    "color_by": { "type": "string", "description": "Coloring scheme." },
                    "show_travels": { "type": "boolean", "description": "Show travel moves." },
                    "zoom": { "type": "number", "description": "Zoom factor." },
                    "compare_to": { "type": "string", "description": "Optional baseline job ID to compare against." }
                }),
                vec!["job_id"]
            )
        ),
        tool(
            "slicer_printers",
            "Interact with PancakeSlicer printers: list, status, preflight, send, or control. Actions `send` and `control` require `confirm: true`.",
            plain_schema(
                json!({
                    "action": {
                        "type": "string",
                        "enum": ["list", "status", "preflight", "send", "control"],
                        "description": "Printer action to perform."
                    },
                    "printer_id": { "type": "string", "description": "Optional target printer ID." },
                    "body": { "type": "object", "description": "Optional JSON request body for preflight, send, or control." },
                    "confirm": { "type": "boolean", "description": "Must be true for `send` and `control`." }
                }),
                vec!["action"]
            )
        ),
        tool(
            "slicer_send_to_plate",
            "Render an OCAD or OpenSCAD model to binary STL, upload it as a PancakeSlicer asset, and create or update a project plate. Defaults to `target: \"ui\"` (the foreground PancakeSlicer project); pass `target: \"headless\"` to create an isolated project instead.",
            schema(
                json!({
                    "target": { "type": "string", "enum": ["ui", "headless"], "description": "Use \"ui\" (default) to target the foreground PancakeSlicer project, or \"headless\" to create an isolated project." },
                    "project_id": { "type": "string", "description": "Optional target PancakeSlicer project ID." },
                    "asset_key": { "type": "string", "description": "Optional asset key override." },
                    "session_id": { "type": "string", "description": "Optional X-Orca-Session identifier." }
                }),
                vec![],
                true,
                deg
            )
        ),
        tool(
            "list_projects",
            "List OCAD and OpenSCAD projects from the live Shell index, working directory, and default projects directory.",
            plain_schema(
                json!({
                    "include_cwd": { "type": "boolean", "description": "Include .ocad/.ml/.scad files in the current working directory (default true)." },
                    "include_default_dir": { "type": "boolean", "description": "Include .ocad/.ml/.scad files in ~/Documents/OCAD/projects (default true)." }
                }),
                vec![]
            )
        ),
        tool(
            "read_project_file",
            "Read-only access to a project's model source from the live unsaved buffer or disk.",
            plain_schema(
                json!({
                    "path": { "type": "string", "description": "Path to the project file." },
                    "source": { "type": "string", "enum": ["auto", "disk", "buffer"], "description": "Read from live unsaved buffer, disk, or auto (buffer if present, else disk)." }
                }),
                vec!["path"]
            )
        ),
        tool(
            "read_chat",
            "Read the active-branch conversation transcript for a project or Claude session.",
            plain_schema(
                json!({
                    "path": { "type": "string", "description": "Project file path." },
                    "session_id": { "type": "string", "description": "Claude session UUID." },
                    "offset": { "type": "integer", "description": "Turn offset to start from (default 0)." },
                    "limit": { "type": "integer", "description": "Maximum turns to return (default 50)." },
                    "include_tools": { "type": "boolean", "description": "Include tool_use and tool_result summaries (default false)." }
                }),
                vec![]
            )
        ),
        tool(
            "search_chats",
            "Case-insensitive substring search across active-branch chat transcripts of indexed projects.",
            plain_schema(
                json!({
                    "query": { "type": "string", "description": "Non-empty search substring." },
                    "limit": { "type": "integer", "description": "Maximum matches to return (default 20)." }
                }),
                vec!["query"]
            )
        )
    ])
}

fn plain_schema(properties: Value, required: Vec<&str>) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required
    })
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
        json!({ "type": "string", "enum": ["ocad", "openscad"], "description": "Needed for inline source; inferred from the extension for a path." }),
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
        json!({ "type": "string", "enum": ["occt"], "description": "Kernel backend; defaults to the build's preference." }),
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
        let mut with_deg = 0;
        for tool in tools {
            if let Some(description) = tool["inputSchema"]["properties"]["deg"]["description"].as_str() {
                assert!(description.contains("7.5"), "{description}");
                with_deg += 1;
            }
        }
        assert!(with_deg >= 10);
    }
}
