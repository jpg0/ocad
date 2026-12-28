use anyhow::{bail, Context, Result};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{spec_from_tool_args, Renderer};
use crate::pancake::client::{
    slice_id, PancakeClient, PancakeTransport, ProjectSyncRequest, SliceOverrides,
};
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

pub fn slice(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<Value> {
    let client = PancakeClient::connect()?;
    let format = optional_str(args, "format")
        .unwrap_or("stl")
        .to_ascii_lowercase();
    let exported = if optional_str(args, "sha256").is_some() {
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
    let (sha256, filename) = if let Some(existing) = optional_str(args, "sha256") {
        let name = optional_str(args, "name")
            .or_else(|| optional_str(args, "filename"))
            .map(str::to_string)
            .unwrap_or_else(|| format!("model.{format}"));
        (existing.to_string(), name)
    } else {
        let (label, bytes) = exported_model
            .as_ref()
            .context("missing exported model bytes")?;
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
    let overrides = SliceOverrides::from_args(args);
    let mut sync_warning: Option<String> = None;
    let mut synced_project_id: Option<String> = None;
    if let (Some(project_id), Some((label, bytes))) =
        (target_project_id.as_deref(), exported_model.as_ref())
    {
        let stem = safe_stem(label);
        let short_len = sha256.len().min(12);
        let asset_key = format!("{project_id}-{}.{format}", &sha256[..short_len]);
        let session_id = format!("ocad-mcp-{}", unique_stamp());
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
    }

    let timeout = integer(args, "timeout", DEFAULT_SLICE_TIMEOUT)? as u64;
    let result = transport.slice_and_wait(&Value::Object(spec), timeout)?;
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
        revision: u64,
        fail_put_project: Option<String>,
        fail_take_lease: bool,
        captured_project_body: RefCell<Option<Value>>,
        captured_slice_spec: RefCell<Option<Value>>,
    }

    impl FakeTransport {
        fn new(revision: u64) -> Self {
            Self {
                steps: RefCell::new(Vec::new()),
                revision,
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

        fn take_lease(&self, id: &str, session_id: &str) -> Result<Value> {
            self.steps
                .borrow_mut()
                .push(format!("lease:{id}:{session_id}"));
            if self.fail_take_lease {
                bail!("lease unavailable");
            }
            Ok(json!({ "leased": true }))
        }

        fn get_project(&self, id: &str) -> Result<Value> {
            self.steps.borrow_mut().push(format!("get_project:{id}"));
            Ok(json!({ "revision": self.revision }))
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
        assert_eq!(steps[0], "upload");
        assert!(steps[1].starts_with("put_asset:ui-proj-deadbeef1234.stl"));
        assert!(steps[2].starts_with("lease:ui-proj:"));
        assert_eq!(steps[3], "get_project:ui-proj");
        assert!(steps[4].starts_with("put_project:ui-proj:"));
        assert_eq!(steps[5], "slice");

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
