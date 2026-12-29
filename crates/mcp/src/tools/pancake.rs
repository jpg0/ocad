use anyhow::{bail, Context, Result};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{spec_from_tool_args, Renderer};
use crate::pancake::client::{
    slice_id, PancakeClient, PancakeTransport, ProjectSyncRequest, SliceOverrides,
};
use crate::pancake::http::url_encode;
use crate::pancake::sync::{extract_foreground_state, project_revision};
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
        || overrides.settings.as_ref().is_some_and(|m| !m.is_empty());

    let mut sync_warning: Option<String> = None;
    let mut synced_project_id: Option<String> = None;
    if let Some(project_id) = target_project_id.as_deref() {
        let session_id = format!("ocad-mcp-{}", unique_stamp());
        if let Some((label, bytes)) = exported_model.as_ref() {
            let stem = safe_stem(label);
            let sha = primary_sha256.as_deref().unwrap_or("model");
            let asset_key = format!("sha256-{sha}");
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
    let asset_key = match optional_str(args, "asset_key") {
        Some(key) => key.to_string(),
        None => transport
            .upload_file(bytes)
            .ok()
            .and_then(|v| {
                v.get("sha256")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(|sha| format!("sha256-{sha}"))
            })
            .unwrap_or_else(|| format!("{stem}-{stamp}.stl")),
    };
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
    use crate::pancake::client::LibraryPrinter;
    use crate::pancake::sync::sync_project;
    use std::cell::RefCell;

    struct FakeTransport {
        steps: RefCell<Vec<String>>,
        existing_project: Option<Value>,
        library_printers: Vec<LibraryPrinter>,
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
                library_printers: Vec::new(),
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
                library_printers: Vec::new(),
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

        fn list_library_printers(&self) -> Result<Vec<LibraryPrinter>> {
            Ok(self.library_printers.clone())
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
                    "printer": "printer:p1s",
                    "process": "0.16mm Optimal",
                    "dirty": {
                        "machine": { "nozzle_diameter": [0.4] },
                        "process": { "sparse_infill_density": "25%", "layer_height": 0.16 }
                    },
                    "projectPresets": {
                        "machine": {},
                        "process": {},
                        "filaments": [{ "name": "Generic PLA", "nozzle_temperature": ["210"] }]
                    },
                    "filamentEdits": { "filament:pla": { "nozzle_temperature": ["215"] } },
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
        assert_eq!(res["printer"], json!("printer:p1s"));
        assert_eq!(res["process"], json!("0.16mm Optimal"));
        assert_eq!(res["dirty"]["process"]["sparse_infill_density"], json!("25%"));
        assert_eq!(res["filaments"][0]["name"], json!("Generic PLA"));
        assert_eq!(res["objects"][0]["instances"][0]["x"], json!(80));
        assert_eq!(res["objects"][0]["rotX"], json!(90));
    }

    #[test]
    fn sync_project_preserves_existing_settings_presets_and_transforms() {
        let fake = FakeTransport::with_project(Some(sample_foreground_project()));
        let overrides = SliceOverrides {
            printer: None,
            process: None,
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
        assert_eq!(body["record"]["doc"]["printer"], json!("printer:p1s"));
        assert_eq!(body["record"]["doc"]["process"], json!("0.16mm Optimal"));
        assert_eq!(
            body["record"]["doc"]["projectPresets"]["filaments"],
            json!([{ "name": "Generic PLA", "nozzle_temperature": ["210"] }])
        );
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
    fn sync_project_resolves_default_and_display_name_printers_from_library() {
        let mut fake = FakeTransport::with_project(None);
        fake.library_printers = vec![
            LibraryPrinter {
                id: "printer:archived".to_string(),
                name: "Old Printer".to_string(),
                archived: true,
            },
            LibraryPrinter {
                id: "printer:p1s".to_string(),
                name: "Bambu Lab P1S".to_string(),
                archived: false,
            },
            LibraryPrinter {
                id: "printer:x1c".to_string(),
                name: "Bambu Lab X1C".to_string(),
                archived: false,
            },
        ];

        let req_default = ProjectSyncRequest {
            project_id: "new-proj",
            model_name: "box",
            ext: "stl",
            asset_key: "box.stl",
            bytes: b"solid box",
            session_id: "sess-1",
            overrides: &SliceOverrides::default(),
        };
        sync_project(&fake, &req_default).expect("sync default printer");
        let body = fake.captured_project_body.borrow().clone().expect("body");
        assert_eq!(body["record"]["doc"]["printer"], json!("printer:p1s"));

        let overrides = SliceOverrides {
            printer: Some("Bambu Lab X1C".to_string()),
            process: None,
            settings: None,
        };
        let req_named = ProjectSyncRequest {
            project_id: "new-proj",
            model_name: "box",
            ext: "stl",
            asset_key: "box.stl",
            bytes: b"solid box",
            session_id: "sess-1",
            overrides: &overrides,
        };
        sync_project(&fake, &req_named).expect("sync display name printer");
        let body = fake.captured_project_body.borrow().clone().expect("body");
        assert_eq!(body["record"]["doc"]["printer"], json!("printer:x1c"));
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
        assert_eq!(spec["printer"], json!("printer:p1s"));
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
        assert_eq!(steps[2], "put_asset:sha256-deadbeef12345678");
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
    fn use_ui_target_rejects_invalid_value() {
        let args = json_map(json!({ "target": "invalid" }));
        assert!(use_ui_target(&args).is_err());
        assert!(use_ui_target(&Map::new()).unwrap());
        assert!(!use_ui_target(&json_map(json!({ "target": "headless" }))).unwrap());
    }
}
