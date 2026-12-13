pub mod feature;
pub mod geomdiff;
pub mod guide;
pub mod leaktest;
pub mod meshcheck;
pub mod orca;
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
        "orca_status" => orca::status(args).map(ToolResult::json),
        "orca_send_model" => orca::send_model(renderer, args).map(ToolResult::json),
        "orca_plate" => orca::plate(args).map(ToolResult::json),
        "orca_presets" => orca::presets(args).map(ToolResult::json),
        "orca_config" => orca::config(args).map(ToolResult::json),
        "orca_slice" => orca::slice(args).map(ToolResult::json),
        "orca_preview" => orca::preview(args),
        "orca_printer" => orca::printer(args).map(ToolResult::json),
        "orca_save_project" => orca::save_project(args).map(ToolResult::json),
        other => {
            return Err(format!(
            "unknown tool {other:?}; try dsl_guide, request_feature, render, meshcheck, section, leaktest, geomdiff, verify, silhouette, xsection, view, rename, list_projects, read_project_file, read_chat, search_chats, or orca_*"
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
            "orca_status",
            "Check the running OrcaSlicer MCP build status, active project, presets, and capabilities.",
            plain_schema(json!({}), vec![])
        ),
        tool(
            "orca_send_model",
            "Export the OCAD or OpenSCAD model to a binary STL and load it onto the plate in OrcaSlicer.",
            schema(
                json!({
                    "out": { "type": "string", "description": "Optional path to write the exported STL (defaults to a temporary file)." },
                    "clear_plate": { "type": "boolean", "description": "Delete existing objects on the plate before loading (default false)." },
                    "arrange": { "type": "boolean", "description": "Run auto-arrange after loading the model (default false)." }
                }),
                vec![],
                true,
                deg
            )
        ),
        tool(
            "orca_plate",
            "Inspect or manipulate plates and objects in OrcaSlicer: list objects/plates, arrange, orient, select plate, delete or transform objects, or check background job status.",
            plain_schema(
                json!({
                    "action": {
                        "type": "string",
                        "enum": ["objects", "plates", "arrange", "orient", "select_plate", "delete_object", "transform_object", "job_status"],
                        "description": "Plate or object operation to perform."
                    },
                    "index": { "type": "integer", "description": "Plate index for select_plate." },
                    "object_id": { "type": "integer", "description": "Object id for delete_object or transform_object." },
                    "translate": { "type": "array", "items": { "type": "number" }, "description": "[x, y, z] translation in mm for transform_object." },
                    "rotate": { "type": "array", "items": { "type": "number" }, "description": "[rx, ry, rz] rotation in degrees for transform_object." },
                    "scale": { "type": "array", "items": { "type": "number" }, "description": "[sx, sy, sz] scale factors for transform_object." }
                }),
                vec!["action"]
            )
        ),
        tool(
            "orca_presets",
            "List available OrcaSlicer presets or filaments, or select a printer/print/filament preset.",
            plain_schema(
                json!({
                    "action": { "type": "string", "enum": ["list", "filaments", "select"], "description": "Preset action." },
                    "type": { "type": "string", "enum": ["printer", "print", "filament"], "description": "Preset type for select." },
                    "name": { "type": "string", "description": "Preset name for select." },
                    "slot": { "type": "integer", "description": "Optional 0-based filament slot for select." }
                }),
                vec!["action"]
            )
        ),
        tool(
            "orca_config",
            "Read or update OrcaSlicer print/filament settings. Omit `changes` to read (`keys` optional); pass `changes` to update.",
            plain_schema(
                json!({
                    "keys": { "type": "array", "items": { "type": "string" }, "description": "Config keys to read (omit for all)." },
                    "changes": { "type": "object", "description": "Map of OrcaSlicer config keys to new values." },
                    "slot": { "type": "integer", "description": "Optional 0-based filament slot." }
                }),
                vec![]
            )
        ),
        tool(
            "orca_slice",
            "Slice the current plate in OrcaSlicer and wait for time, filament, and warnings (or start, poll status, or cancel).",
            plain_schema(
                json!({
                    "action": { "type": "string", "enum": ["slice_and_wait", "start", "status", "cancel"], "description": "Slice action (default slice_and_wait)." },
                    "timeout": { "type": "integer", "description": "Maximum seconds to wait for slice_and_wait (default 300)." }
                }),
                vec![]
            )
        ),
        tool(
            "orca_preview",
            "Render a PNG preview image of the current OrcaSlicer plate (editor or sliced preview).",
            plain_schema(
                json!({
                    "view": { "type": "string", "enum": ["editor", "preview"], "description": "Plate view mode (default preview)." },
                    "angle": { "type": "string", "enum": ["iso", "top", "front", "back", "left", "right"], "description": "Camera angle (default iso)." },
                    "width": { "type": "integer", "description": "Image width in pixels (default 800)." },
                    "height": { "type": "integer", "description": "Image height in pixels (default 600)." }
                }),
                vec![]
            )
        ),
        tool(
            "orca_printer",
            "Inspect OrcaSlicer printer devices (such as a Bambuddy virtual printer or Bambu printer), select a device, or check live printer/AMS status and slot mapping.",
            plain_schema(
                json!({
                    "action": { "type": "string", "enum": ["devices", "select_device", "status", "slots", "slot_mapping"], "description": "Printer action." },
                    "device_id": { "type": "string", "description": "Device id for select_device." }
                }),
                vec!["action"]
            )
        ),
        tool(
            "orca_save_project",
            "Save the current OrcaSlicer project as a .3mf file.",
            plain_schema(
                json!({
                    "path": { "type": "string", "description": "Destination .3mf path (omit to save to the current project path)." },
                    "overwrite": { "type": "boolean", "description": "Overwrite an existing file at `path` (default false)." }
                }),
                vec![]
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
