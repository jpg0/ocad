use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde_json::{json, Map, Value};

pub trait PancakeTransport {
    fn upload_file(&self, bytes: &[u8]) -> Result<Value>;
    fn slice_and_wait(&self, spec: &Value, timeout_secs: u64) -> Result<Value>;
    fn put_asset(&self, key: &str, bytes: &[u8]) -> Result<Value>;
    fn take_lease(&self, id: &str, session_id: &str) -> Result<Value>;
    fn get_project(&self, id: &str) -> Result<Value>;
    fn put_project(&self, id: &str, body: &Value, session_id: &str) -> Result<Value>;

    fn sync_project(&self, req: &ProjectSyncRequest<'_>) -> Result<()> {
        sync_project(self, req)
    }
}

#[derive(Debug, Clone, Default)]
pub struct SliceOverrides {
    pub printer: Option<String>,
    pub process: Option<String>,
    pub settings: Option<Map<String, Value>>,
}

impl SliceOverrides {
    pub fn from_args(args: &Map<String, Value>) -> Self {
        let printer = args
            .get("printer")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let process = args
            .get("process")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let settings = args.get("settings").and_then(Value::as_object).cloned();
        Self {
            printer,
            process,
            settings,
        }
    }
}

pub struct ProjectSyncRequest<'a> {
    pub project_id: &'a str,
    pub model_name: &'a str,
    pub ext: &'a str,
    pub asset_key: &'a str,
    pub bytes: &'a [u8],
    pub session_id: &'a str,
    pub overrides: &'a SliceOverrides,
}

pub fn build_project_record(
    req: &ProjectSyncRequest<'_>,
    expected_revision: u64,
    saved_at: u64,
) -> Value {
    let printer_val = req
        .overrides
        .printer
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| Value::String(s.to_string()))
        .unwrap_or(Value::Null);
    let process_val = req
        .overrides
        .process
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| Value::String(s.to_string()))
        .unwrap_or(Value::Null);
    let process_dirty = req
        .overrides
        .settings
        .as_ref()
        .map(|m| Value::Object(m.clone()))
        .unwrap_or_else(|| json!({}));

    let operation_id = format!("ocad-mcp-{saved_at}");
    let display_file = format!("{}.{}", req.model_name, req.ext);

    json!({
        "operationId": operation_id,
        "expectedRevision": expected_revision,
        "record": {
            "meta": {
                "id": req.project_id,
                "name": req.model_name,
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
                        "source": req.asset_key,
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
                    req.asset_key: display_file,
                },
            }
        }
    })
}

pub fn sync_project<T: PancakeTransport + ?Sized>(
    transport: &T,
    req: &ProjectSyncRequest<'_>,
) -> Result<()> {
    let _ = transport.put_asset(req.asset_key, req.bytes)?;
    let _ = transport.take_lease(req.project_id, req.session_id);

    let expected_revision = transport
        .get_project(req.project_id)
        .ok()
        .and_then(|v| {
            v.get("revision")
                .or_else(|| v.get("meta").and_then(|m| m.get("revision")))
                .and_then(Value::as_u64)
        })
        .unwrap_or(0);

    let payload = build_project_record(req, expected_revision, now_ms());
    let _ = transport.put_project(req.project_id, &payload, req.session_id)?;
    Ok(())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
