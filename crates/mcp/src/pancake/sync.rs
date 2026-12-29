use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde_json::{json, Map, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryPrinter {
    pub id: String,
    pub name: String,
    pub archived: bool,
}

pub trait PancakeTransport {
    fn upload_file(&self, bytes: &[u8]) -> Result<Value>;
    fn slice_and_wait(&self, spec: &Value, timeout_secs: u64) -> Result<Value>;
    fn put_asset(&self, key: &str, bytes: &[u8]) -> Result<Value>;
    fn get_asset(&self, key: &str) -> Result<Vec<u8>>;
    fn take_lease(&self, id: &str, session_id: &str) -> Result<Value>;
    fn get_project(&self, id: &str) -> Result<Option<Value>>;
    fn put_project(&self, id: &str, body: &Value, session_id: &str) -> Result<Value>;

    fn list_library_printers(&self) -> Result<Vec<LibraryPrinter>> {
        Ok(Vec::new())
    }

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

#[derive(Debug, Clone, Default)]
pub struct ForegroundProjectState {
    pub printer: Option<String>,
    pub process: Option<String>,
    pub filaments: Vec<String>,
    pub process_settings: Map<String, Value>,
    pub plate_assets: Vec<(String, String)>,
}

pub fn extract_foreground_state(existing: &Value) -> ForegroundProjectState {
    let doc = existing
        .get("record")
        .and_then(|r| r.get("doc"))
        .or_else(|| existing.get("doc"));

    let mut state = ForegroundProjectState::default();

    let Some(doc) = doc else {
        return state;
    };

    state.printer = doc
        .get("printer")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    state.process = doc
        .get("process")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if let Some(filaments) = doc
        .get("projectPresets")
        .and_then(|p| p.get("filaments"))
        .and_then(Value::as_array)
    {
        for item in filaments {
            let name = item
                .as_str()
                .or_else(|| item.get("name").and_then(Value::as_str))
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(name) = name {
                state.filaments.push(name.to_string());
            }
        }
    }

    if let Some(dirty_process) = doc
        .get("dirty")
        .and_then(|d| d.get("process"))
        .and_then(Value::as_object)
    {
        state.process_settings = dirty_process.clone();
    }

    let files_map = doc.get("files").and_then(Value::as_object);
    if let Some(objects) = doc.get("objects").and_then(Value::as_array) {
        let mut seen = HashSet::new();
        for obj in objects {
            let Some(source) = obj
                .get("source")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if !seen.insert(source.to_string()) {
                continue;
            }
            let display = files_map
                .and_then(|f| f.get(source))
                .and_then(Value::as_str)
                .or_else(|| obj.get("name").and_then(Value::as_str))
                .unwrap_or(source)
                .to_string();
            state.plate_assets.push((source.to_string(), display));
        }
    }

    state
}

pub fn project_revision(value: &Value) -> u64 {
    value
        .get("revision")
        .or_else(|| value.get("meta").and_then(|m| m.get("revision")))
        .or_else(|| {
            value
                .get("record")
                .and_then(|r| r.get("meta"))
                .and_then(|m| m.get("revision"))
        })
        .and_then(Value::as_u64)
        .unwrap_or(0)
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

fn default_object(id: u64, instance_id: u64, display_file: &str, asset_key: &str) -> Value {
    json!({
        "id": id,
        "name": display_file,
        "rotX": 0,
        "rotY": 0,
        "scale": [1, 1, 1],
        "extruder": 1,
        "settings": {},
        "instances": [
            {
                "id": instance_id,
                "x": 128,
                "y": 128,
                "rotZ": 0,
            }
        ],
        "source": asset_key,
    })
}

fn default_doc() -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("objects".to_string(), json!([]));
    map.insert("projectPlates".to_string(), json!([]));
    map.insert("plateIndex".to_string(), json!(1));
    map.insert("project".to_string(), Value::Null);
    map.insert("projectName".to_string(), Value::Null);
    map.insert("projectMaterials".to_string(), Value::Null);
    map.insert(
        "projectPresets".to_string(),
        json!({
            "machine": {},
            "process": {},
            "filaments": [],
        }),
    );
    map.insert("projectSlotValues".to_string(), Value::Null);
    map.insert("events".to_string(), json!([]));
    map.insert("printer".to_string(), Value::Null);
    map.insert("process".to_string(), Value::Null);
    map.insert(
        "dirty".to_string(),
        json!({
            "machine": {},
            "process": {},
        }),
    );
    map.insert("filamentEdits".to_string(), json!({}));
    map.insert(
        "selected".to_string(),
        json!({
            "object": 1,
            "instance": 2,
            "allInstances": true,
        }),
    );
    map.insert("wipeTowerPos".to_string(), json!({}));
    map.insert("processVariant".to_string(), Value::Null);
    map.insert("projectProfileContexts".to_string(), json!({}));
    map.insert("files".to_string(), json!({}));
    map
}

fn next_free_ids(objects: &[Value]) -> (u64, u64) {
    let mut max_id = 0u64;
    for obj in objects {
        if let Some(id) = obj.get("id").and_then(Value::as_u64) {
            max_id = max_id.max(id);
        }
        if let Some(instances) = obj.get("instances").and_then(Value::as_array) {
            for inst in instances {
                if let Some(id) = inst.get("id").and_then(Value::as_u64) {
                    max_id = max_id.max(id);
                }
            }
        }
    }
    (max_id + 1, max_id + 2)
}

fn resolve_printer_id(
    override_printer: Option<&str>,
    existing_printer: Option<&str>,
    library_printers: &[LibraryPrinter],
) -> Option<String> {
    let live: Vec<&LibraryPrinter> = library_printers.iter().filter(|p| !p.archived).collect();

    if let Some(requested) = override_printer.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(matched) = live
            .iter()
            .find(|p| p.id == requested)
            .or_else(|| live.iter().find(|p| p.name.eq_ignore_ascii_case(requested)))
        {
            return Some(matched.id.clone());
        }
        return Some(requested.to_string());
    }

    if let Some(current) = existing_printer.map(str::trim).filter(|s| !s.is_empty()) {
        if live.is_empty() || live.iter().any(|p| p.id == current) {
            return Some(current.to_string());
        }
        if let Some(matched) = live.iter().find(|p| p.name.eq_ignore_ascii_case(current)) {
            return Some(matched.id.clone());
        }
        return Some(live[0].id.clone());
    }

    live.first().map(|p| p.id.clone())
}

fn merge_overrides_into_doc(
    doc: &mut Map<String, Value>,
    overrides: &SliceOverrides,
    library_printers: &[LibraryPrinter],
) {
    if let Some(printer) = resolve_printer_id(
        overrides.printer.as_deref(),
        doc.get("printer").and_then(Value::as_str),
        library_printers,
    ) {
        doc.insert("printer".to_string(), Value::String(printer));
    }
    if let Some(process) = overrides
        .process
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        doc.insert("process".to_string(), Value::String(process.to_string()));
    }
    if let Some(settings) = overrides.settings.as_ref() {
        let dirty = doc
            .entry("dirty".to_string())
            .or_insert_with(|| json!({ "machine": {}, "process": {} }));
        if !dirty.is_object() {
            *dirty = json!({ "machine": {}, "process": {} });
        }
        if let Some(dirty_obj) = dirty.as_object_mut() {
            let process_dirty = dirty_obj
                .entry("process".to_string())
                .or_insert_with(|| json!({}));
            if !process_dirty.is_object() {
                *process_dirty = json!({});
            }
            if let Some(process_map) = process_dirty.as_object_mut() {
                for (k, v) in settings {
                    process_map.insert(k.clone(), v.clone());
                }
            }
        }
    }
}

fn upsert_object_in_doc(
    doc: &mut Map<String, Value>,
    display_file: &str,
    asset_key: &str,
) -> usize {
    let objects_val = doc
        .entry("objects".to_string())
        .or_insert_with(|| json!([]));
    if !objects_val.is_array() {
        *objects_val = json!([]);
    }
    let objects = objects_val.as_array_mut().expect("objects array");

    if objects.is_empty() {
        objects.push(default_object(1, 2, display_file, asset_key));
    } else if let Some(existing_obj) = objects.iter_mut().find(|obj| {
        obj.get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n.eq_ignore_ascii_case(display_file))
    }) {
        if let Some(map) = existing_obj.as_object_mut() {
            map.insert("name".to_string(), Value::String(display_file.to_string()));
            map.insert("source".to_string(), Value::String(asset_key.to_string()));
        }
    } else if objects.len() == 1 {
        if let Some(map) = objects[0].as_object_mut() {
            map.insert("name".to_string(), Value::String(display_file.to_string()));
            map.insert("source".to_string(), Value::String(asset_key.to_string()));
        }
    } else {
        let (obj_id, inst_id) = next_free_ids(objects);
        objects.push(default_object(obj_id, inst_id, display_file, asset_key));
    }

    let referenced_sources: HashSet<String> = objects
        .iter()
        .filter_map(|obj| obj.get("source").and_then(Value::as_str).map(str::to_string))
        .collect();
    let count = objects.len();

    let files_val = doc.entry("files".to_string()).or_insert_with(|| json!({}));
    if !files_val.is_object() {
        *files_val = json!({});
    }
    if let Some(files) = files_val.as_object_mut() {
        files.retain(|k, _| referenced_sources.contains(k));
        files.insert(asset_key.to_string(), Value::String(display_file.to_string()));
    }

    count
}

pub fn build_project_record(
    req: &ProjectSyncRequest<'_>,
    existing: Option<&Value>,
    library_printers: &[LibraryPrinter],
    expected_revision: u64,
    saved_at: u64,
) -> Value {
    let existing_record = existing.and_then(|v| v.get("record")).or(existing);
    let mut doc = existing_record
        .and_then(|r| r.get("doc"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_else(default_doc);

    let mut meta = existing_record
        .and_then(|r| r.get("meta"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    let display_file = format!("{}.{}", req.model_name, req.ext);
    let object_count = if !req.asset_key.is_empty() {
        upsert_object_in_doc(&mut doc, &display_file, req.asset_key)
    } else {
        doc.get("objects")
            .and_then(Value::as_array)
            .map(Vec::len)
            .unwrap_or(0)
    };

    merge_overrides_into_doc(&mut doc, req.overrides, library_printers);

    meta.insert("id".to_string(), Value::String(req.project_id.to_string()));
    let keep_name = meta
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some();
    if !keep_name {
        meta.insert("name".to_string(), Value::String(req.model_name.to_string()));
    }
    meta.insert("objects".to_string(), json!(object_count));
    meta.insert("savedAt".to_string(), json!(saved_at));

    let operation_id = format!("ocad-mcp-{saved_at}");

    json!({
        "operationId": operation_id,
        "expectedRevision": expected_revision,
        "record": {
            "meta": Value::Object(meta),
            "doc": Value::Object(doc),
        }
    })
}

pub fn sync_project<T: PancakeTransport + ?Sized>(
    transport: &T,
    req: &ProjectSyncRequest<'_>,
) -> Result<()> {
    if !req.asset_key.is_empty() && !req.bytes.is_empty() {
        let _ = transport.put_asset(req.asset_key, req.bytes)?;
    }
    let _ = transport.take_lease(req.project_id, req.session_id);

    let existing = transport.get_project(req.project_id).ok().flatten();
    let expected_revision = existing.as_ref().map(project_revision).unwrap_or(0);
    let library_printers = transport.list_library_printers().unwrap_or_default();

    let payload = build_project_record(
        req,
        existing.as_ref(),
        &library_printers,
        expected_revision,
        now_ms(),
    );
    let _ = transport.put_project(req.project_id, &payload, req.session_id)?;
    Ok(())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
