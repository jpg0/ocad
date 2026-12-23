use anyhow::{bail, Context, Result};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{spec_from_tool_args, Renderer};
use crate::pancake::client::{slice_id, PancakeClient};
use crate::pancake::http::url_encode;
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

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
fn sync_model_to_project(
    client: &PancakeClient,
    project_id: &str,
    model_name: &str,
    ext: &str,
    asset_key: &str,
    bytes: &[u8],
    session_id: &str,
    args: &Map<String, Value>,
) -> Result<()> {
    let _ = client.put_asset(asset_key, bytes)?;
    let _ = client.take_lease(project_id, session_id);

    let expected_revision = client
        .get_project(project_id)
        .ok()
        .and_then(|v| {
            v.get("revision")
                .or_else(|| v.get("meta").and_then(|m| m.get("revision")))
                .and_then(Value::as_u64)
        })
        .unwrap_or(0);

    let printer_val = optional_str(args, "printer")
        .map(|s| Value::String(s.to_string()))
        .unwrap_or(Value::Null);
    let process_val = optional_str(args, "process")
        .map(|s| Value::String(s.to_string()))
        .unwrap_or(Value::Null);
    let process_dirty = args
        .get("settings")
        .and_then(Value::as_object)
        .map(|m| Value::Object(m.clone()))
        .unwrap_or_else(|| json!({}));

    let saved_at = now_ms();
    let operation_id = format!("ocad-mcp-{saved_at}");
    let display_file = format!("{model_name}.{ext}");
    let payload = json!({
        "operationId": operation_id,
        "expectedRevision": expected_revision,
        "record": {
            "meta": {
                "id": project_id,
                "name": model_name,
                "objects": 1,
                "savedAt": saved_at,
            },
            "doc": {
                "objects": [
                    {
                        "id": 1,
                        "name": display_file,
                        "rotX": 0,
                        "rotY": 0,
                        "scale": [1, 1, 1],
                        "extruder": 1,
                        "settings": {},
                        "instances": [
                            {
                                "id": 2,
                                "x": 128,
                                "y": 128,
                                "rotZ": 0,
                            }
                        ],
                        "source": asset_key,
                    }
                ],
                "projectPlates": [],
                "plateIndex": 1,
                "project": null,
                "projectName": null,
                "projectMaterials": null,
                "projectPresets": {
                    "machine": {},
                    "process": {},
                    "filaments": [],
                },
                "projectSlotValues": null,
                "events": [],
                "printer": printer_val,
                "process": process_val,
                "dirty": {
                    "machine": {},
                    "process": process_dirty,
                },
                "filamentEdits": {},
                "selected": {
                    "object": 1,
                    "instance": 2,
                    "allInstances": true,
                },
                "wipeTowerPos": {},
                "processVariant": null,
                "projectProfileContexts": {},
                "files": {
                    asset_key: display_file,
                },
            }
        }
    });

    let _ = client.put_project(project_id, &payload, session_id)?;
    Ok(())
}

pub fn slice(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<Value> {
    let client = PancakeClient::connect()?;
    let format = optional_str(args, "format")
        .unwrap_or("stl")
        .to_ascii_lowercase();
    let mut exported_model: Option<(String, Vec<u8>)> = None;
    let (sha256, filename) = if let Some(existing) = optional_str(args, "sha256") {
        let name = optional_str(args, "name")
            .or_else(|| optional_str(args, "filename"))
            .map(str::to_string)
            .unwrap_or_else(|| format!("model.{format}"));
        (existing.to_string(), name)
    } else {
        let (label, bytes) = export_model_bytes(renderer, args, &format)?;
        let uploaded = client.upload_file(&bytes)?;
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
        exported_model = Some((label, bytes));
        (sha, name)
    };

    let mut spec = Map::new();
    spec.insert(
        "files".to_string(),
        json!([{ "name": filename, "sha256": sha256 }]),
    );
    for key in ["printer", "process", "filaments", "method", "output", "settings"] {
        if let Some(value) = args.get(key) {
            if !value.is_null() {
                spec.insert(key.to_string(), value.clone());
            }
        }
    }

    let ui_target = use_ui_target(args)?;
    let target_project_id = if ui_target {
        optional_str(args, "project_id")
            .map(str::to_string)
            .or_else(env_project_id)
    } else {
        None
    };
    let mut sync_warning: Option<String> = None;
    let mut synced_project_id: Option<String> = None;
    if let (Some(project_id), Some((label, bytes))) =
        (target_project_id.as_deref(), exported_model.as_ref())
    {
        let stem = safe_stem(label);
        let short_len = sha256.len().min(12);
        let asset_key = format!("{project_id}-{}.{format}", &sha256[..short_len]);
        let session_id = format!("ocad-mcp-{}", unique_stamp());
        match sync_model_to_project(
            &client,
            project_id,
            &stem,
            &format,
            &asset_key,
            bytes,
            &session_id,
            args,
        ) {
            Ok(()) => synced_project_id = Some(project_id.to_string()),
            Err(err) => sync_warning = Some(format!("foreground project sync failed: {err:#}")),
        }
    }

    let timeout = integer(args, "timeout", DEFAULT_SLICE_TIMEOUT)? as u64;
    let result = client.slice_and_wait(&Value::Object(spec), timeout)?;
    let job_id = slice_id(&result).map(str::to_string);

    let mut response = json!({
        "ok": true,
        "target": if ui_target { "ui" } else { "headless" },
        "job_id": job_id,
        "sha256": sha256,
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
    let ui_target = use_ui_target(args)?;
    let (label, bytes) = export_model_bytes(renderer, args, "stl")?;
    let stem = safe_stem(&label);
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

    let client = PancakeClient::connect()?;
    let warning = sync_model_to_project(
        &client,
        &project_id,
        &stem,
        "stl",
        &asset_key,
        &bytes,
        &session_id,
        args,
    )
    .err()
    .map(|err| {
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
