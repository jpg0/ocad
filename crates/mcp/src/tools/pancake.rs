use anyhow::{bail, Context, Result};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{spec_from_tool_args, Renderer};
use crate::pancake::client::{
    slice_id, PancakeClient, PancakeTransport, ProjectSyncRequest, SliceOverrides,
};
use crate::pancake::http::url_encode;
use crate::pancake::sync::{
    extract_foreground_state, project_revision, update_project_filaments, update_project_objects,
    update_project_settings, FilamentUpdateRequest, ObjectAction, ObjectExtruderAssignment,
    ObjectSelector, ObjectUpdateRequest, SettingsUpdateRequest,
};
use crate::tools::{backend, boolean, integer, optional_number, RenderedImage, ToolResult};

const DEFAULT_SLICE_DEG: f64 = 2.0;
const DEFAULT_SLICE_TIMEOUT: usize = 300;

fn required_str<'a>(args: &'a Map<String, Value>, key: &str) -> Result<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .with_context(|| format!("missing required string `{key}`"))
}

fn optional_str<'a>(args: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn safe_stem(label: &str) -> String {
    let base = Path::new(label)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("model");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "model".to_string()
    } else {
        cleaned
    }
}

fn unique_stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn slice_deg(args: &Map<String, Value>) -> Result<f64> {
    let value = optional_number(args, "deg")?.unwrap_or(DEFAULT_SLICE_DEG);
    if !value.is_finite() || value <= 0.0 {
        bail!("deg must be positive");
    }
    Ok(value)
}

fn export_model_bytes(
    renderer: &mut Renderer,
    args: &Map<String, Value>,
    format: &str,
) -> Result<(String, Vec<u8>)> {
    let spec = spec_from_tool_args(args)?;
    let deg = slice_deg(args)?;
    let bk = backend(renderer, args)?;
    match format {
        "stl" => {
            let rendered = renderer.render(&spec, deg, bk)?;
            let mesh = &rendered.evaluation.mesh;
            if mesh.triangles.is_empty() {
                bail!("model {} produced an empty mesh", spec.label);
            }
            Ok((spec.label, kernel_host::stl::binary_stl(mesh)))
        }
        "step" => {
            let prepared = renderer.prepare(&spec, deg)?;
            let temp_path = std::env::temp_dir().join(format!(
                "ocad-pancake-{}-{}.step",
                std::process::id(),
                unique_stamp()
            ));
            let path_str = temp_path.to_string_lossy().to_string();
            let export_result = kernel_host::export_step(bk, &prepared.tree, &path_str);
            if let Err(err) = export_result {
                let _ = std::fs::remove_file(&temp_path);
                return Err(err).context("exporting model to STEP");
            }
            let read_result = std::fs::read(&temp_path)
                .with_context(|| format!("reading exported STEP {}", temp_path.display()));
            let _ = std::fs::remove_file(&temp_path);
            let bytes = read_result?;
            Ok((spec.label, bytes))
        }
        other => bail!("unsupported format {other:?}; expected \"stl\" or \"step\""),
    }
}

pub fn status(args: &Map<String, Value>) -> Result<Value> {
    let client = PancakeClient::connect()?;
    let printer = optional_str(args, "printer");
    let health = client.healthz()?;
    let mut warnings = Vec::new();

    let printers = match client.printers() {
        Ok(v) => v,
        Err(err) => {
            warnings.push(format!("printers: {err:#}"));
            Value::Null
        }
    };
    let processes = match client.processes() {
        Ok(v) => v,
        Err(err) => {
            warnings.push(format!("processes: {err:#}"));
            Value::Null
        }
    };
    let filaments = match client.filaments() {
        Ok(v) => v,
        Err(err) => {
            warnings.push(format!("filaments: {err:#}"));
            Value::Null
        }
    };
    let methods = match client.methods(printer) {
        Ok(v) => v,
        Err(err) => {
            warnings.push(format!("methods: {err:#}"));
            Value::Null
        }
    };

    Ok(json!({
        "ok": true,
        "health": health,
        "printers": printers,
        "processes": processes,
        "filaments": filaments,
        "methods": methods,
        "warnings": warnings,
    }))
}

fn use_ui_target(args: &Map<String, Value>) -> Result<bool> {
    match optional_str(args, "target") {
        None | Some("ui") => Ok(true),
        Some("headless") => Ok(false),
        Some(other) => bail!("`target` must be \"ui\" or \"headless\", got {other:?}"),
    }
}

fn env_project_id() -> Option<String> {
    std::env::var("PANCAKE_PROJECT_ID")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

pub fn project(args: &Map<String, Value>) -> Result<Value> {
    let client = PancakeClient::connect()?;
    let project_id = optional_str(args, "project_id")
        .map(str::to_string)
        .or_else(env_project_id)
        .context("missing `project_id` and PANCAKE_PROJECT_ID is not set")?;
    project_with_transport(&client, &project_id)
}

fn project_with_transport<T: PancakeTransport + ?Sized>(
    transport: &T,
    project_id: &str,
) -> Result<Value> {
    let slicer_url = format!("/slicer/p/{project_id}");
    let Some(raw) = transport.get_project(project_id)? else {
        return Ok(json!({
            "ok": true,
            "exists": false,
            "project_id": project_id,
            "slicer_url": slicer_url,
        }));
    };

    let revision = project_revision(&raw);
    let record = raw.get("record").unwrap_or(&raw);
    let meta = record.get("meta");
    let doc = record.get("doc");

    let name = meta
        .and_then(|m| m.get("name"))
        .cloned()
        .unwrap_or(Value::Null);
    let saved_at = meta
        .and_then(|m| m.get("savedAt"))
        .cloned()
        .unwrap_or(Value::Null);
    let plate_index = doc
        .and_then(|d| d.get("plateIndex"))
        .cloned()
        .unwrap_or(Value::Null);
    let printer = doc
        .and_then(|d| d.get("printer"))
        .cloned()
        .unwrap_or(Value::Null);
    let process = doc
        .and_then(|d| d.get("process"))
        .cloned()
        .unwrap_or(Value::Null);
    let dirty = doc
        .and_then(|d| d.get("dirty"))
        .cloned()
        .unwrap_or_else(|| json!({ "machine": {}, "process": {} }));
    let filaments = doc
        .and_then(|d| d.get("projectPresets"))
        .and_then(|p| p.get("filaments"))
        .cloned()
        .unwrap_or_else(|| json!([]));
    let filament_edits = doc
        .and_then(|d| d.get("filamentEdits"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let project_materials = doc
        .and_then(|d| d.get("projectMaterials"))
        .cloned()
        .unwrap_or(Value::Null);
    let project_slot_values = doc
        .and_then(|d| d.get("projectSlotValues"))
        .cloned()
        .unwrap_or(Value::Null);
    let objects = doc
        .and_then(|d| d.get("objects"))
        .cloned()
        .unwrap_or_else(|| json!([]));
    let files = doc
        .and_then(|d| d.get("files"))
        .cloned()
        .unwrap_or_else(|| json!({}));

    Ok(json!({
        "ok": true,
        "exists": true,
        "project_id": project_id,
        "slicer_url": slicer_url,
        "revision": revision,
        "name": name,
        "saved_at": saved_at,
        "plate_index": plate_index,
        "printer": printer,
        "process": process,
        "dirty": dirty,
        "filaments": filaments,
        "filament_edits": filament_edits,
        "project_materials": project_materials,
        "project_slot_values": project_slot_values,
        "objects": objects,
        "files": files,
    }))
}

pub fn filaments(args: &Map<String, Value>) -> Result<Value> {
    let client = PancakeClient::connect()?;
    let project_id = optional_str(args, "project_id")
        .map(str::to_string)
        .or_else(env_project_id)
        .context("missing `project_id` and PANCAKE_PROJECT_ID is not set")?;
    filaments_with_transport(&client, &project_id, args)
}

fn parse_filament_update_request(args: &Map<String, Value>) -> Result<FilamentUpdateRequest> {
    let filaments = match args.get("filaments") {
        None | Some(Value::Null) => None,
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let name = item
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .context("`filaments` must be an array of non-empty profile name strings")?;
                out.push(name.to_string());
            }
            Some(out)
        }
        Some(_) => bail!("`filaments` must be an array of strings"),
    };

    let slot = match args.get("slot") {
        None | Some(Value::Null) => None,
        Some(val) => {
            let n = val
                .as_u64()
                .context("`slot` must be a positive 1-based integer")?;
            if n == 0 {
                bail!("`slot` is 1-based and must be >= 1");
            }
            Some(n as usize)
        }
    };

    let profile = optional_str(args, "profile").map(str::to_string);
    let slot_settings = match args.get("settings") {
        None | Some(Value::Null) => None,
        Some(Value::Object(map)) => Some(map.clone()),
        Some(_) => bail!("`settings` must be a JSON object"),
    };

    if (profile.is_some() || slot_settings.is_some()) && slot.is_none() {
        bail!("`profile` and `settings` require `slot` (1-based filament slot index)");
    }

    let filament_edits = match args.get("filament_edits") {
        None | Some(Value::Null) => None,
        Some(Value::Object(map)) => Some(map.clone()),
        Some(_) => bail!("`filament_edits` must be a JSON object"),
    };

    let replace_edits = boolean(args, "replace_edits", false)?;

    let mut assignments = Vec::new();
    if let Some(raw_assignments) = args.get("assignments") {
        if !raw_assignments.is_null() {
            let items = raw_assignments
                .as_array()
                .context("`assignments` must be an array")?;
            for item in items {
                let obj = item
                    .as_object()
                    .context("each entry in `assignments` must be an object")?;
                let extruder = obj
                    .get("extruder")
                    .and_then(Value::as_u64)
                    .filter(|&n| n >= 1)
                    .context("each assignment requires a 1-based integer `extruder` >= 1")?;
                let target = match obj.get("object") {
                    None | Some(Value::Null) => ObjectSelector::All,
                    Some(Value::Number(n)) => {
                        let id = n
                            .as_u64()
                            .context("assignment `object` numeric id must be a non-negative integer")?;
                        ObjectSelector::Id(id)
                    }
                    Some(Value::String(s)) if !s.trim().is_empty() => {
                        ObjectSelector::Name(s.trim().to_string())
                    }
                    Some(_) => bail!("assignment `object` must be an object id integer or name string"),
                };
                assignments.push(ObjectExtruderAssignment { target, extruder });
            }
        }
    }

    if filaments.is_none()
        && profile.is_none()
        && slot_settings.is_none()
        && filament_edits.is_none()
        && assignments.is_empty()
    {
        bail!(
            "specify at least one of `filaments`, `slot` with `profile`/`settings`, `filament_edits`, or `assignments`"
        );
    }

    Ok(FilamentUpdateRequest {
        filaments,
        slot,
        profile,
        slot_settings,
        filament_edits,
        replace_edits,
        assignments,
    })
}

fn filaments_with_transport<T: PancakeTransport + ?Sized>(
    transport: &T,
    project_id: &str,
    args: &Map<String, Value>,
) -> Result<Value> {
    let req = parse_filament_update_request(args)?;
    let session_id = format!("ocad-mcp-{}", unique_stamp());
    let updated = update_project_filaments(transport, project_id, &session_id, &req)?;

    let doc = updated.get("record").and_then(|r| r.get("doc"));
    let filaments = doc
        .and_then(|d| d.get("projectPresets"))
        .and_then(|p| p.get("filaments"))
        .cloned()
        .unwrap_or_else(|| json!([]));
    let filament_edits = doc
        .and_then(|d| d.get("filamentEdits"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let objects: Vec<Value> = doc
        .and_then(|d| d.get("objects"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|obj| {
                    json!({
                        "id": obj.get("id").cloned().unwrap_or(Value::Null),
                        "name": obj.get("name").cloned().unwrap_or(Value::Null),
                        "extruder": obj.get("extruder").cloned().unwrap_or(Value::Null),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(json!({
        "ok": true,
        "project_id": project_id,
        "slicer_url": format!("/slicer/p/{project_id}"),
        "filaments": filaments,
        "filament_edits": filament_edits,
        "objects": objects,
    }))
}

fn parse_string_list(args: &Map<String, Value>, key: &str) -> Result<Vec<String>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let s = item
                    .as_str()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .with_context(|| format!("`{key}` must be an array of non-empty strings"))?;
                out.push(s.to_string());
            }
            Ok(out)
        }
        Some(_) => bail!("`{key}` must be an array of strings"),
    }
}

pub fn settings(args: &Map<String, Value>) -> Result<Value> {
    let client = PancakeClient::connect()?;
    let project_id = optional_str(args, "project_id")
        .map(str::to_string)
        .or_else(env_project_id)
        .context("missing `project_id` and PANCAKE_PROJECT_ID is not set")?;
    settings_with_transport(&client, &project_id, args)
}

fn settings_with_transport<T: PancakeTransport + ?Sized>(
    transport: &T,
    project_id: &str,
    args: &Map<String, Value>,
) -> Result<Value> {
    let printer = optional_str(args, "printer").map(str::to_string);
    let process = optional_str(args, "process").map(str::to_string);
    let process_settings = match args.get("settings").or_else(|| args.get("process_settings")) {
        None | Some(Value::Null) => None,
        Some(Value::Object(map)) => Some(map.clone()),
        Some(_) => bail!("`settings` must be a JSON object"),
    };
    let machine_settings = match args.get("machine_settings") {
        None | Some(Value::Null) => None,
        Some(Value::Object(map)) => Some(map.clone()),
        Some(_) => bail!("`machine_settings` must be a JSON object"),
    };
    let unset_process = parse_string_list(args, "unset")?;
    let unset_machine = parse_string_list(args, "unset_machine")?;
    let reset_process = boolean(args, "reset_process", false)?;
    let reset_machine = boolean(args, "reset_machine", false)?;
    let plate_index = match args.get("plate_index") {
        None | Some(Value::Null) => None,
        Some(val) => {
            let n = val
                .as_u64()
                .filter(|&v| v >= 1)
                .context("`plate_index` must be a 1-based integer >= 1")?;
            Some(n)
        }
    };

    if printer.is_none()
        && process.is_none()
        && process_settings.is_none()
        && machine_settings.is_none()
        && unset_process.is_empty()
        && unset_machine.is_empty()
        && !reset_process
        && !reset_machine
        && plate_index.is_none()
    {
        bail!(
            "specify at least one of `printer`, `process`, `settings`, `machine_settings`, `unset`, `unset_machine`, `reset_process`, `reset_machine`, or `plate_index`"
        );
    }

    let req = SettingsUpdateRequest {
        printer,
        process,
        process_settings,
        machine_settings,
        unset_process,
        unset_machine,
        reset_process,
        reset_machine,
        plate_index,
    };
    let session_id = format!("ocad-mcp-{}", unique_stamp());
    let updated = update_project_settings(transport, project_id, &session_id, &req)?;

    let doc = updated.get("record").and_then(|r| r.get("doc"));
    Ok(json!({
        "ok": true,
        "project_id": project_id,
        "slicer_url": format!("/slicer/p/{project_id}"),
        "printer": doc.and_then(|d| d.get("printer")).cloned().unwrap_or(Value::Null),
        "process": doc.and_then(|d| d.get("process")).cloned().unwrap_or(Value::Null),
        "plate_index": doc.and_then(|d| d.get("plateIndex")).cloned().unwrap_or(Value::Null),
        "dirty": doc.and_then(|d| d.get("dirty")).cloned().unwrap_or_else(|| json!({ "machine": {}, "process": {} })),
    }))
}

pub fn objects(args: &Map<String, Value>) -> Result<Value> {
    let client = PancakeClient::connect()?;
    let project_id = optional_str(args, "project_id")
        .map(str::to_string)
        .or_else(env_project_id)
        .context("missing `project_id` and PANCAKE_PROJECT_ID is not set")?;
    objects_with_transport(&client, &project_id, args)
}

fn parse_scale(args: &Map<String, Value>) -> Result<Option<[f64; 3]>> {
    match args.get("scale") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => {
            let s = n.as_f64().context("`scale` must be a finite number")?;
            if !s.is_finite() || s <= 0.0 {
                bail!("`scale` must be positive");
            }
            Ok(Some([s, s, s]))
        }
        Some(Value::Array(arr)) if arr.len() == 3 => {
            let mut out = [1.0; 3];
            for (idx, item) in arr.iter().enumerate() {
                let s = item
                    .as_f64()
                    .context("`scale` elements must be positive numbers")?;
                if !s.is_finite() || s <= 0.0 {
                    bail!("`scale` elements must be positive");
                }
                out[idx] = s;
            }
            Ok(Some(out))
        }
        Some(_) => bail!("`scale` must be a positive number or [sx, sy, sz]"),
    }
}

fn objects_with_transport<T: PancakeTransport + ?Sized>(
    transport: &T,
    project_id: &str,
    args: &Map<String, Value>,
) -> Result<Value> {
    let action_name = required_str(args, "action")?;
    let target = match args.get("object") {
        None | Some(Value::Null) => ObjectSelector::All,
        Some(Value::Number(n)) => {
            let id = n
                .as_u64()
                .context("`object` numeric id must be a non-negative integer")?;
            ObjectSelector::Id(id)
        }
        Some(Value::String(s)) if !s.trim().is_empty() => ObjectSelector::Name(s.trim().to_string()),
        Some(_) => bail!("`object` must be an object id integer or name string"),
    };
    let instance_id = match args.get("instance_id") {
        None | Some(Value::Null) => None,
        Some(val) => Some(
            val.as_u64()
                .context("`instance_id` must be a non-negative integer")?,
        ),
    };

    let action = match action_name {
        "transform" => {
            let x = optional_number(args, "x")?;
            let y = optional_number(args, "y")?;
            let rot_x = optional_number(args, "rot_x")?;
            let rot_y = optional_number(args, "rot_y")?;
            let rot_z = optional_number(args, "rot_z")?;
            let scale = parse_scale(args)?;
            if x.is_none()
                && y.is_none()
                && rot_x.is_none()
                && rot_y.is_none()
                && rot_z.is_none()
                && scale.is_none()
            {
                bail!("action \"transform\" requires at least one of x, y, rot_x, rot_y, rot_z, or scale");
            }
            ObjectAction::Transform {
                x,
                y,
                rot_x,
                rot_y,
                rot_z,
                scale,
            }
        }
        "set_settings" => {
            let settings = match args.get("settings") {
                None | Some(Value::Null) => Map::new(),
                Some(Value::Object(map)) => map.clone(),
                Some(_) => bail!("`settings` must be a JSON object"),
            };
            let unset = parse_string_list(args, "unset")?;
            let replace = boolean(args, "replace", false)?;
            if settings.is_empty() && unset.is_empty() && !replace {
                bail!("action \"set_settings\" requires `settings`, `unset`, or `replace: true`");
            }
            ObjectAction::SetSettings {
                settings,
                unset,
                replace,
            }
        }
        "clone" => {
            let count = integer(args, "count", 1)?;
            if count == 0 {
                bail!("`count` must be >= 1");
            }
            let spacing_x = optional_number(args, "spacing_x")?.unwrap_or(25.0);
            let spacing_y = optional_number(args, "spacing_y")?.unwrap_or(0.0);
            ObjectAction::Clone {
                count,
                spacing_x,
                spacing_y,
            }
        }
        "remove" => ObjectAction::Remove,
        "rename" => {
            let name = required_str(args, "name")?.to_string();
            ObjectAction::Rename { name }
        }
        other => bail!(
            "unknown slicer_objects action {other:?}; expected transform, set_settings, clone, remove, or rename"
        ),
    };

    let req = ObjectUpdateRequest {
        target,
        instance_id,
        action,
    };
    let session_id = format!("ocad-mcp-{}", unique_stamp());
    let (updated, matched) = update_project_objects(transport, project_id, &session_id, &req)?;

    let doc = updated.get("record").and_then(|r| r.get("doc"));
    Ok(json!({
        "ok": true,
        "project_id": project_id,
        "slicer_url": format!("/slicer/p/{project_id}"),
        "matched": matched,
        "objects": doc.and_then(|d| d.get("objects")).cloned().unwrap_or_else(|| json!([])),
    }))
}

pub fn slice(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<Value> {
    let client = PancakeClient::connect()?;
    let format = optional_str(args, "format")
        .unwrap_or("stl")
        .to_ascii_lowercase();
    let has_model_arg =
        optional_str(args, "model").is_some() || optional_str(args, "source").is_some();
    let exported = if optional_str(args, "sha256").is_some() || !has_model_arg {
        None
    } else {
        Some(export_model_bytes(renderer, args, &format)?)
    };
    slice_with_transport(&client, exported, args)
}

fn slice_with_transport<T: PancakeTransport + ?Sized>(
    transport: &T,
    exported_model: Option<(String, Vec<u8>)>,
    args: &Map<String, Value>,
) -> Result<Value> {
    let format = optional_str(args, "format")
        .unwrap_or("stl")
        .to_ascii_lowercase();
    let ui_target = use_ui_target(args)?;
    let target_project_id = if ui_target {
        optional_str(args, "project_id")
            .map(str::to_string)
            .or_else(env_project_id)
    } else {
        None
    };

    let foreground = target_project_id
        .as_deref()
        .and_then(|pid| transport.get_project(pid).ok().flatten())
        .map(|raw| extract_foreground_state(&raw));

    let mut slice_files: Vec<Value> = Vec::new();
    let mut primary_sha256: Option<String> = None;

    if let Some(existing_sha) = optional_str(args, "sha256") {
        let name = optional_str(args, "name")
            .or_else(|| optional_str(args, "filename"))
            .map(str::to_string)
            .unwrap_or_else(|| format!("model.{format}"));
        primary_sha256 = Some(existing_sha.to_string());
        slice_files.push(json!({ "name": name, "sha256": existing_sha }));
    } else if let Some((label, bytes)) = exported_model.as_ref() {
        let uploaded = transport.upload_file(bytes)?;
        let sha = uploaded
            .get("sha256")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .context("PancakeSlicer upload response missing `sha256`")?;
        let name = uploaded
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                let ext = format!(".{format}");
                if label.to_ascii_lowercase().ends_with(&ext) {
                    label.clone()
                } else {
                    format!("{label}{ext}")
                }
            });
        primary_sha256 = Some(sha.clone());
        slice_files.push(json!({ "name": name, "sha256": sha }));
    } else if let Some(ref fg) = foreground {
        if fg.plate_assets.is_empty() {
            bail!("foreground PancakeSlicer project has no models on the plate; pass `model`, `source`, or `sha256`");
        }
        for (asset_key, display_name) in &fg.plate_assets {
            let bytes = transport.get_asset(asset_key).with_context(|| {
                format!("fetching foreground plate asset {asset_key:?}")
            })?;
            let uploaded = transport.upload_file(&bytes)?;
            let sha = uploaded
                .get("sha256")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .context("PancakeSlicer upload response missing `sha256`")?;
            if primary_sha256.is_none() {
                primary_sha256 = Some(sha.clone());
            }
            slice_files.push(json!({ "name": display_name, "sha256": sha }));
        }
    } else {
        bail!("missing `model`, `source`, or `sha256` (and no foreground PancakeSlicer project is available)");
    }

    let mut spec = Map::new();
    spec.insert("files".to_string(), Value::Array(slice_files));

    if let Some(ref fg) = foreground {
        if let Some(ref printer) = fg.printer {
            spec.insert("printer".to_string(), Value::String(printer.clone()));
        }
        if let Some(ref process) = fg.process {
            spec.insert("process".to_string(), Value::String(process.clone()));
        }
        if !fg.filaments.is_empty() {
            spec.insert("filaments".to_string(), json!(fg.filaments));
        }
        if !fg.process_settings.is_empty() {
            spec.insert(
                "settings".to_string(),
                Value::Object(fg.process_settings.clone()),
            );
        }
    }

    for key in ["printer", "process", "filaments", "method", "output"] {
        if let Some(value) = args.get(key) {
            if !value.is_null() {
                spec.insert(key.to_string(), value.clone());
            }
        }
    }
    if let Some(explicit_settings) = args.get("settings").and_then(Value::as_object) {
        let merged = spec
            .entry("settings".to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if !merged.is_object() {
            *merged = Value::Object(Map::new());
        }
        if let Some(map) = merged.as_object_mut() {
            for (k, v) in explicit_settings {
                map.insert(k.clone(), v.clone());
            }
        }
    }

    let overrides = SliceOverrides::from_args(args);
    let has_overrides = overrides.printer.is_some()
        || overrides.process.is_some()
        || overrides.filaments.is_some()
        || overrides.settings.as_ref().is_some_and(|m| !m.is_empty());

    let mut sync_warning: Option<String> = None;
    let mut synced_project_id: Option<String> = None;
    if let Some(project_id) = target_project_id.as_deref() {
        let session_id = format!("ocad-mcp-{}", unique_stamp());
        if let Some((label, bytes)) = exported_model.as_ref() {
            let stem = safe_stem(label);
            let sha = primary_sha256.as_deref().unwrap_or("model");
            let short_len = sha.len().min(12);
            let asset_key = format!("{project_id}-{}.{format}", &sha[..short_len]);
            let req = ProjectSyncRequest {
                project_id,
                model_name: &stem,
                ext: &format,
                asset_key: &asset_key,
                bytes,
                session_id: &session_id,
                overrides: &overrides,
            };
            match transport.sync_project(&req) {
                Ok(()) => synced_project_id = Some(project_id.to_string()),
                Err(err) => sync_warning = Some(format!("foreground project sync failed: {err:#}")),
            }
        } else if has_overrides {
            let req = ProjectSyncRequest {
                project_id,
                model_name: project_id,
                ext: &format,
                asset_key: "",
                bytes: &[],
                session_id: &session_id,
                overrides: &overrides,
            };
            match transport.sync_project(&req) {
                Ok(()) => synced_project_id = Some(project_id.to_string()),
                Err(err) => sync_warning = Some(format!("foreground project sync failed: {err:#}")),
            }
        } else {
            synced_project_id = Some(project_id.to_string());
        }
    }

    let timeout = integer(args, "timeout", DEFAULT_SLICE_TIMEOUT)? as u64;
    let result = transport.slice_and_wait(&Value::Object(spec), timeout)?;
    let job_id = slice_id(&result).map(str::to_string);

    let mut response = json!({
        "ok": true,
        "target": if ui_target { "ui" } else { "headless" },
        "job_id": job_id,
        "sha256": primary_sha256,
        "result": result,
    });
    if let Some(pid) = synced_project_id {
        response["project_id"] = json!(pid);
        response["slicer_url"] = json!(format!("/slicer/p/{pid}"));
    }
    if let Some(warning) = sync_warning {
        response["sync_warning"] = json!(warning);
    }
    Ok(response)
}

pub fn inspect(args: &Map<String, Value>) -> Result<Value> {
    let client = PancakeClient::connect()?;
    let job_id = required_str(args, "job_id")?;
    let compare_to = optional_str(args, "compare_to");
    client.inspect_slice(job_id, compare_to)
}

pub fn render(args: &Map<String, Value>) -> Result<ToolResult> {
    let client = PancakeClient::connect()?;
    let job_id = required_str(args, "job_id")?;
    let mut query_parts = Vec::new();
    for key in [
        "mode",
        "layer",
        "z",
        "color_by",
        "show_travels",
        "zoom",
        "compare_to",
    ] {
        if let Some(value) = args.get(key) {
            let encoded = match value {
                Value::Null => continue,
                Value::String(s) if !s.trim().is_empty() => url_encode(s.trim()),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => continue,
            };
            query_parts.push(format!("{key}={encoded}"));
        }
    }
    let query = query_parts.join("&");
    let png = client.render_slice(job_id, &query)?;

    Ok(ToolResult {
        value: json!({
            "ok": true,
            "job_id": job_id,
            "query": query,
            "bytes": png.len(),
        }),
        images: vec![RenderedImage {
            mime: "image/png",
            data: png,
        }],
    })
}

pub fn printers(args: &Map<String, Value>) -> Result<Value> {
    let action = required_str(args, "action")?;
    let client = PancakeClient::connect()?;
    match action {
        "list" => client.api_passthrough("GET", "/api/v1/printers", None),
        "status" => {
            let path = match optional_str(args, "printer_id") {
                Some(id) => format!("/api/v1/printers/{}/status", url_encode(id)),
                None => "/api/v1/printers/status".to_string(),
            };
            client.api_passthrough("GET", &path, None)
        }
        "preflight" => {
            let path = match optional_str(args, "printer_id") {
                Some(id) => format!("/api/v1/printers/{}/preflight", url_encode(id)),
                None => "/api/v1/printers/preflight".to_string(),
            };
            let body = args.get("body");
            client.api_passthrough("POST", &path, body)
        }
        "send" => {
            if !boolean(args, "confirm", false)? {
                bail!("action \"send\" requires `confirm: true`");
            }
            let path = match optional_str(args, "printer_id") {
                Some(id) => format!("/api/v1/printers/{}/send", url_encode(id)),
                None => "/api/v1/printers/send".to_string(),
            };
            let body = args.get("body");
            client.api_passthrough("POST", &path, body)
        }
        "control" => {
            if !boolean(args, "confirm", false)? {
                bail!("action \"control\" requires `confirm: true`");
            }
            let path = match optional_str(args, "printer_id") {
                Some(id) => format!("/api/v1/printers/{}/control", url_encode(id)),
                None => "/api/v1/printers/control".to_string(),
            };
            let body = args.get("body");
            client.api_passthrough("POST", &path, body)
        }
        other => bail!(
            "unknown slicer_printers action {other:?}; expected list, status, preflight, send or control"
        ),
    }
}

pub fn send_to_plate(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<Value> {
    let client = PancakeClient::connect()?;
    let (label, bytes) = export_model_bytes(renderer, args, "stl")?;
    send_to_plate_with_transport(&client, &label, &bytes, args)
}

fn send_to_plate_with_transport<T: PancakeTransport + ?Sized>(
    transport: &T,
    label: &str,
    bytes: &[u8],
    args: &Map<String, Value>,
) -> Result<Value> {
    let ui_target = use_ui_target(args)?;
    let stem = safe_stem(label);
    let stamp = unique_stamp();
    let asset_key = optional_str(args, "asset_key")
        .map(str::to_string)
        .unwrap_or_else(|| format!("{stem}-{stamp}.stl"));
    let project_id = optional_str(args, "project_id")
        .map(str::to_string)
        .or_else(|| if ui_target { env_project_id() } else { None })
        .unwrap_or_else(|| format!("{stem}-{stamp}"));
    let session_id = optional_str(args, "session_id")
        .map(str::to_string)
        .unwrap_or_else(|| format!("ocad-mcp-{stamp}"));

    let overrides = SliceOverrides::from_args(args);
    let req = ProjectSyncRequest {
        project_id: &project_id,
        model_name: &stem,
        ext: "stl",
        asset_key: &asset_key,
        bytes,
        session_id: &session_id,
        overrides: &overrides,
    };
    let warning = transport.sync_project(&req).err().map(|err| {
        format!(
            "syncing model asset {asset_key:?} to project {project_id:?} failed: {err:#}"
        )
    });

    let mut response = json!({
        "ok": true,
        "target": if ui_target { "ui" } else { "headless" },
        "project_id": project_id,
        "slicer_url": format!("/slicer/p/{project_id}"),
        "asset_key": asset_key,
        "bytes": bytes.len(),
    });

    if let Some(warning) = warning {
        response["warning"] = json!(warning);
    }

    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pancake::sync::sync_project;
    use std::cell::RefCell;

    struct FakeTransport {
        steps: RefCell<Vec<String>>,
        existing_project: Option<Value>,
        assets: std::collections::HashMap<String, Vec<u8>>,
        fail_put_project: Option<String>,
        fail_take_lease: bool,
        captured_project_body: RefCell<Option<Value>>,
        captured_slice_spec: RefCell<Option<Value>>,
    }

    impl FakeTransport {
        fn new(revision: u64) -> Self {
            Self {
                steps: RefCell::new(Vec::new()),
                existing_project: Some(json!({ "revision": revision })),
                assets: std::collections::HashMap::new(),
                fail_put_project: None,
                fail_take_lease: false,
                captured_project_body: RefCell::new(None),
                captured_slice_spec: RefCell::new(None),
            }
        }

        fn with_project(project: Option<Value>) -> Self {
            Self {
                steps: RefCell::new(Vec::new()),
                existing_project: project,
                assets: std::collections::HashMap::new(),
                fail_put_project: None,
                fail_take_lease: false,
                captured_project_body: RefCell::new(None),
                captured_slice_spec: RefCell::new(None),
            }
        }
    }

    impl PancakeTransport for FakeTransport {
        fn upload_file(&self, _bytes: &[u8]) -> Result<Value> {
            self.steps.borrow_mut().push("upload".to_string());
            Ok(json!({ "sha256": "deadbeef12345678", "name": "box.stl" }))
        }

        fn slice_and_wait(&self, spec: &Value, _timeout_secs: u64) -> Result<Value> {
            self.steps.borrow_mut().push("slice".to_string());
            *self.captured_slice_spec.borrow_mut() = Some(spec.clone());
            Ok(json!({ "id": "job-42", "state": "done" }))
        }

        fn put_asset(&self, key: &str, _bytes: &[u8]) -> Result<Value> {
            self.steps.borrow_mut().push(format!("put_asset:{key}"));
            Ok(json!({ "key": key }))
        }

        fn get_asset(&self, key: &str) -> Result<Vec<u8>> {
            self.steps.borrow_mut().push(format!("get_asset:{key}"));
            self.assets
                .get(key)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("missing asset {key}"))
        }

        fn take_lease(&self, id: &str, session_id: &str) -> Result<Value> {
            self.steps
                .borrow_mut()
                .push(format!("lease:{id}:{session_id}"));
            if self.fail_take_lease {
                bail!("lease unavailable");
            }
            Ok(json!({ "leased": true }))
        }

        fn get_project(&self, id: &str) -> Result<Option<Value>> {
            self.steps.borrow_mut().push(format!("get_project:{id}"));
            Ok(self.existing_project.clone())
        }

        fn put_project(&self, id: &str, body: &Value, session_id: &str) -> Result<Value> {
            self.steps
                .borrow_mut()
                .push(format!("put_project:{id}:{session_id}"));
            *self.captured_project_body.borrow_mut() = Some(body.clone());
            if let Some(ref msg) = self.fail_put_project {
                bail!("{msg}");
            }
            Ok(json!({ "id": id }))
        }
    }

    fn json_map(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap_or_default()
    }

    fn sample_foreground_project() -> Value {
        json!({
            "revision": 7,
            "record": {
                "meta": {
                    "id": "ui-proj",
                    "name": "Existing Part",
                    "objects": 1,
                    "savedAt": 12345
                },
                "doc": {
                    "objects": [
                        {
                            "id": 1,
                            "name": "existing.stl",
                            "rotX": 90,
                            "rotY": 0,
                            "scale": [1, 1, 1],
                            "extruder": 2,
                            "settings": { "wall_loops": 4 },
                            "instances": [
                                { "id": 2, "x": 80, "y": 140, "rotZ": 45 }
                            ],
                            "source": "existing-asset.stl"
                        }
                    ],
                    "plateIndex": 1,
                    "printer": "Bambu Lab P1S",
                    "process": "0.16mm Optimal",
                    "dirty": {
                        "machine": { "nozzle_diameter": [0.4] },
                        "process": { "sparse_infill_density": "25%", "layer_height": 0.16 }
                    },
                    "projectPresets": {
                        "machine": {},
                        "process": {},
                        "filaments": ["Generic PLA"]
                    },
                    "filamentEdits": { "0": { "color": "#ff0000" } },
                    "files": {
                        "existing-asset.stl": "existing.stl"
                    }
                }
            }
        })
    }

    #[test]
    fn project_tool_reads_foreground_state_and_handles_missing() {
        let missing = FakeTransport::with_project(None);
        let res = project_with_transport(&missing, "proj-missing").expect("missing ok");
        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["exists"], json!(false));
        assert_eq!(res["slicer_url"], json!("/slicer/p/proj-missing"));

        let present = FakeTransport::with_project(Some(sample_foreground_project()));
        let res = project_with_transport(&present, "ui-proj").expect("present ok");
        assert_eq!(res["exists"], json!(true));
        assert_eq!(res["revision"], json!(7));
        assert_eq!(res["printer"], json!("Bambu Lab P1S"));
        assert_eq!(res["process"], json!("0.16mm Optimal"));
        assert_eq!(res["dirty"]["process"]["sparse_infill_density"], json!("25%"));
        assert_eq!(res["objects"][0]["instances"][0]["x"], json!(80));
        assert_eq!(res["objects"][0]["rotX"], json!(90));
    }

    #[test]
    fn sync_project_preserves_existing_settings_and_transforms() {
        let fake = FakeTransport::with_project(Some(sample_foreground_project()));
        let overrides = SliceOverrides {
            printer: None,
            process: None,
            filaments: None,
            settings: Some(json_map(json!({ "layer_height": 0.12 }))),
        };
        let req = ProjectSyncRequest {
            project_id: "ui-proj",
            model_name: "updated",
            ext: "stl",
            asset_key: "updated-new.stl",
            bytes: b"solid updated",
            session_id: "sess-1",
            overrides: &overrides,
        };

        sync_project(&fake, &req).expect("sync");
        let body = fake.captured_project_body.borrow().clone().expect("body");
        assert_eq!(body["expectedRevision"], json!(7));
        assert_eq!(body["record"]["doc"]["printer"], json!("Bambu Lab P1S"));
        assert_eq!(body["record"]["doc"]["process"], json!("0.16mm Optimal"));
        assert_eq!(
            body["record"]["doc"]["dirty"]["process"]["sparse_infill_density"],
            json!("25%")
        );
        assert_eq!(
            body["record"]["doc"]["dirty"]["process"]["layer_height"],
            json!(0.12)
        );
        assert_eq!(
            body["record"]["doc"]["dirty"]["machine"]["nozzle_diameter"],
            json!([0.4])
        );
        assert_eq!(body["record"]["doc"]["objects"][0]["rotX"], json!(90));
        assert_eq!(body["record"]["doc"]["objects"][0]["extruder"], json!(2));
        assert_eq!(
            body["record"]["doc"]["objects"][0]["instances"][0]["x"],
            json!(80)
        );
        assert_eq!(
            body["record"]["doc"]["objects"][0]["source"],
            json!("updated-new.stl")
        );
        assert!(body["record"]["doc"]["files"].get("existing-asset.stl").is_none());
        assert_eq!(
            body["record"]["doc"]["files"]["updated-new.stl"],
            json!("updated.stl")
        );
    }

    #[test]
    fn slice_ui_target_inherits_foreground_settings_and_slices_existing_plate() {
        let mut fake = FakeTransport::with_project(Some(sample_foreground_project()));
        fake.assets
            .insert("existing-asset.stl".to_string(), b"solid existing".to_vec());
        let args = json_map(json!({
            "project_id": "ui-proj",
            "target": "ui",
            "settings": { "wall_loops": 3 }
        }));

        let res = slice_with_transport(&fake, None, &args).expect("slice foreground plate");
        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["project_id"], json!("ui-proj"));

        let spec = fake.captured_slice_spec.borrow().clone().expect("spec");
        assert_eq!(spec["printer"], json!("Bambu Lab P1S"));
        assert_eq!(spec["process"], json!("0.16mm Optimal"));
        assert_eq!(spec["filaments"], json!(["Generic PLA"]));
        assert_eq!(spec["settings"]["sparse_infill_density"], json!("25%"));
        assert_eq!(spec["settings"]["wall_loops"], json!(3));
        assert_eq!(spec["files"][0]["name"], json!("existing.stl"));

        let body = fake.captured_project_body.borrow().clone().expect("body");
        assert_eq!(body["record"]["doc"]["objects"][0]["source"], json!("existing-asset.stl"));
        assert_eq!(body["record"]["doc"]["dirty"]["process"]["wall_loops"], json!(3));
        assert_eq!(
            body["record"]["doc"]["dirty"]["process"]["sparse_infill_density"],
            json!("25%")
        );
    }

    #[test]
    fn sync_project_executes_protocol_and_tolerates_lease_failure() {
        let mut fake = FakeTransport::new(9);
        fake.fail_take_lease = true;
        let overrides = SliceOverrides {
            printer: Some("P1S".to_string()),
            process: Some("0.20mm".to_string()),
            filaments: None,
            settings: Some(json_map(json!({ "infill": 20 }))),
        };
        let req = ProjectSyncRequest {
            project_id: "proj-1",
            model_name: "widget",
            ext: "stl",
            asset_key: "widget-abc.stl",
            bytes: b"solid w",
            session_id: "sess-1",
            overrides: &overrides,
        };

        sync_project(&fake, &req).expect("sync succeeds despite lease error");
        assert_eq!(
            *fake.steps.borrow(),
            vec![
                "put_asset:widget-abc.stl",
                "lease:proj-1:sess-1",
                "get_project:proj-1",
                "put_project:proj-1:sess-1",
            ]
        );
        let body = fake.captured_project_body.borrow().clone().expect("body");
        assert_eq!(body["expectedRevision"], json!(9));
        assert_eq!(body["record"]["meta"]["id"], json!("proj-1"));
        assert_eq!(body["record"]["doc"]["printer"], json!("P1S"));
        assert_eq!(body["record"]["doc"]["process"], json!("0.20mm"));
        assert_eq!(body["record"]["doc"]["dirty"]["process"]["infill"], json!(20));
        assert_eq!(
            body["record"]["doc"]["files"]["widget-abc.stl"],
            json!("widget.stl")
        );
    }

    #[test]
    fn slice_ui_target_syncs_project_and_slices() {
        let fake = FakeTransport::new(3);
        let args = json_map(json!({
            "project_id": "ui-proj",
            "target": "ui",
            "printer": "X1C",
            "settings": { "layer_height": 0.16 }
        }));

        let res = slice_with_transport(
            &fake,
            Some(("my box".to_string(), b"solid b".to_vec())),
            &args,
        )
        .expect("slice");

        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["target"], json!("ui"));
        assert_eq!(res["job_id"], json!("job-42"));
        assert_eq!(res["project_id"], json!("ui-proj"));
        assert_eq!(res["slicer_url"], json!("/slicer/p/ui-proj"));
        assert!(res.get("sync_warning").is_none());

        let steps = fake.steps.borrow().clone();
        assert_eq!(steps[0], "get_project:ui-proj");
        assert_eq!(steps[1], "upload");
        assert!(steps[2].starts_with("put_asset:ui-proj-deadbeef1234.stl"));
        assert!(steps[3].starts_with("lease:ui-proj:"));
        assert_eq!(steps[4], "get_project:ui-proj");
        assert!(steps[5].starts_with("put_project:ui-proj:"));
        assert_eq!(steps[6], "slice");

        let spec = fake.captured_slice_spec.borrow().clone().expect("spec");
        assert_eq!(spec["printer"], json!("X1C"));
        assert_eq!(spec["settings"]["layer_height"], json!(0.16));
    }

    #[test]
    fn slice_headless_target_skips_project_sync() {
        let fake = FakeTransport::new(3);
        let args = json_map(json!({
            "project_id": "ignored-proj",
            "target": "headless",
        }));

        let res = slice_with_transport(
            &fake,
            Some(("part".to_string(), b"solid p".to_vec())),
            &args,
        )
        .expect("slice");

        assert_eq!(res["target"], json!("headless"));
        assert!(res.get("project_id").is_none());
        assert_eq!(*fake.steps.borrow(), vec!["upload", "slice"]);
    }

    #[test]
    fn send_to_plate_reports_warning_when_put_project_fails() {
        let mut fake = FakeTransport::new(1);
        fake.fail_put_project = Some("bad schema".to_string());
        let args = json_map(json!({
            "project_id": "plate-1",
            "asset_key": "part-1.stl",
            "session_id": "sess-1",
            "target": "ui",
        }));

        let res = send_to_plate_with_transport(&fake, "part.ocad", b"solid p", &args)
            .expect("send_to_plate");

        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["target"], json!("ui"));
        assert_eq!(res["project_id"], json!("plate-1"));
        assert_eq!(res["asset_key"], json!("part-1.stl"));
        assert!(res["warning"].as_str().unwrap_or("").contains("bad schema"));
    }

    #[test]
    fn filaments_tool_edits_slots_merges_overrides_and_assigns_extruder() {
        let fake = FakeTransport::with_project(Some(sample_foreground_project()));
        let args = json_map(json!({
            "slot": 1,
            "profile": "Bambu PLA Basic @BBL X1C",
            "settings": { "nozzle_temperature": ["220"] },
            "assignments": [{ "object": 1, "extruder": 1 }]
        }));

        let res = filaments_with_transport(&fake, "ui-proj", &args).expect("filaments update");
        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["project_id"], json!("ui-proj"));
        assert_eq!(res["filaments"], json!(["Bambu PLA Basic @BBL X1C"]));
        assert_eq!(res["filament_edits"]["0"]["color"], json!("#ff0000"));
        assert_eq!(
            res["filament_edits"]["0"]["nozzle_temperature"],
            json!(["220"])
        );
        assert_eq!(res["objects"][0]["extruder"], json!(1));

        let body = fake.captured_project_body.borrow().clone().expect("body");
        assert_eq!(body["expectedRevision"], json!(7));
        assert_eq!(body["record"]["doc"]["printer"], json!("Bambu Lab P1S"));
        assert_eq!(body["record"]["doc"]["objects"][0]["rotX"], json!(90));
    }

    #[test]
    fn filaments_tool_replaces_filaments_and_edits_when_requested() {
        let fake = FakeTransport::with_project(Some(sample_foreground_project()));
        let args = json_map(json!({
            "filaments": ["Generic PLA", "Generic PETG"],
            "filament_edits": { "1": { "filament_colour": ["#00ff00"] } },
            "replace_edits": true,
            "assignments": [{ "object": "existing.stl", "extruder": 2 }]
        }));

        let res = filaments_with_transport(&fake, "ui-proj", &args).expect("replace filaments");
        assert_eq!(res["filaments"], json!(["Generic PLA", "Generic PETG"]));
        assert!(res["filament_edits"].get("0").is_none());
        assert_eq!(
            res["filament_edits"]["1"]["filament_colour"],
            json!(["#00ff00"])
        );
        assert_eq!(res["objects"][0]["extruder"], json!(2));
    }

    #[test]
    fn filaments_tool_validates_inputs() {
        let fake = FakeTransport::with_project(Some(sample_foreground_project()));
        assert!(filaments_with_transport(&fake, "ui-proj", &Map::new()).is_err());
        assert!(filaments_with_transport(
            &fake,
            "ui-proj",
            &json_map(json!({ "profile": "Generic PLA" }))
        )
        .is_err());
        assert!(filaments_with_transport(
            &fake,
            "ui-proj",
            &json_map(json!({ "slot": 0, "profile": "Generic PLA" }))
        )
        .is_err());
    }

    #[test]
    fn settings_tool_switches_profiles_merges_and_resets_dirty_overrides() {
        let fake = FakeTransport::with_project(Some(sample_foreground_project()));
        let args = json_map(json!({
            "printer": "Bambu Lab X1C",
            "settings": { "wall_loops": 4 },
            "unset": ["layer_height"],
            "machine_settings": { "bed_mesh_min": [0, 0] },
            "plate_index": 2
        }));

        let res = settings_with_transport(&fake, "ui-proj", &args).expect("settings update");
        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["printer"], json!("Bambu Lab X1C"));
        assert_eq!(res["process"], json!("0.16mm Optimal"));
        assert_eq!(res["plate_index"], json!(2));
        assert_eq!(res["dirty"]["process"]["sparse_infill_density"], json!("25%"));
        assert_eq!(res["dirty"]["process"]["wall_loops"], json!(4));
        assert!(res["dirty"]["process"].get("layer_height").is_none());
        assert_eq!(res["dirty"]["machine"]["bed_mesh_min"], json!([0, 0]));
        assert_eq!(res["dirty"]["machine"]["nozzle_diameter"], json!([0.4]));

        let reset_args = json_map(json!({ "reset_process": true, "reset_machine": true }));
        let res2 = settings_with_transport(&fake, "ui-proj", &reset_args).expect("reset");
        assert_eq!(res2["dirty"]["process"], json!({}));
        assert_eq!(res2["dirty"]["machine"], json!({}));
    }

    #[test]
    fn objects_tool_transforms_overrides_clones_renames_and_removes() {
        let fake = FakeTransport::with_project(Some(sample_foreground_project()));

        let res = objects_with_transport(
            &fake,
            "ui-proj",
            &json_map(json!({
                "action": "transform",
                "object": 1,
                "x": 100,
                "y": 110,
                "rot_x": 0,
                "rot_z": 180,
                "scale": 1.5
            })),
        )
        .expect("transform");
        assert_eq!(res["matched"], json!(1));
        assert_eq!(res["objects"][0]["rotX"], json!(0.0));
        assert_eq!(res["objects"][0]["scale"], json!([1.5, 1.5, 1.5]));
        assert_eq!(res["objects"][0]["instances"][0]["x"], json!(100.0));
        assert_eq!(res["objects"][0]["instances"][0]["rotZ"], json!(180.0));

        let res_cfg = objects_with_transport(
            &fake,
            "ui-proj",
            &json_map(json!({
                "action": "set_settings",
                "object": "existing.stl",
                "settings": { "sparse_infill_density": "40%" }
            })),
        )
        .expect("set_settings");
        assert_eq!(res_cfg["objects"][0]["settings"]["wall_loops"], json!(4));
        assert_eq!(
            res_cfg["objects"][0]["settings"]["sparse_infill_density"],
            json!("40%")
        );

        let res_clone = objects_with_transport(
            &fake,
            "ui-proj",
            &json_map(json!({
                "action": "clone",
                "object": 1,
                "count": 2,
                "spacing_x": 30
            })),
        )
        .expect("clone");
        assert_eq!(res_clone["objects"][0]["instances"].as_array().unwrap().len(), 3);
        assert_eq!(res_clone["objects"][0]["instances"][1]["x"], json!(110.0));
        assert_eq!(res_clone["objects"][0]["instances"][2]["x"], json!(140.0));

        let res_rename = objects_with_transport(
            &fake,
            "ui-proj",
            &json_map(json!({
                "action": "rename",
                "object": 1,
                "name": "bracket.stl"
            })),
        )
        .expect("rename");
        assert_eq!(res_rename["objects"][0]["name"], json!("bracket.stl"));

        let res_remove = objects_with_transport(
            &fake,
            "ui-proj",
            &json_map(json!({
                "action": "remove",
                "object": 1
            })),
        )
        .expect("remove");
        assert_eq!(res_remove["objects"].as_array().unwrap().len(), 0);
        let body = fake.captured_project_body.borrow().clone().expect("body");
        assert_eq!(body["record"]["doc"]["files"], json!({}));
    }

    #[test]
    fn use_ui_target_rejects_invalid_value() {
        let args = json_map(json!({ "target": "invalid" }));
        assert!(use_ui_target(&args).is_err());
        assert!(use_ui_target(&Map::new()).unwrap());
        assert!(!use_ui_target(&json_map(json!({ "target": "headless" }))).unwrap());
    }
}
