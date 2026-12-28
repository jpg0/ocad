use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde_json::{json, Map, Value};

pub trait PancakeTransport {
    fn upload_file(&self, bytes: &[u8]) -> Result<Value>;
    fn slice_and_wait(&self, spec: &Value, timeout_secs: u64) -> Result<Value>;
    fn put_asset(&self, key: &str, bytes: &[u8]) -> Result<Value>;
    fn get_asset(&self, key: &str) -> Result<Vec<u8>>;
    fn take_lease(&self, id: &str, session_id: &str) -> Result<Value>;
    fn get_project(&self, id: &str) -> Result<Option<Value>>;
    fn put_project(&self, id: &str, body: &Value, session_id: &str) -> Result<Value>;

    fn sync_project(&self, req: &ProjectSyncRequest<'_>) -> Result<()> {
        sync_project(self, req)
    }
}

#[derive(Debug, Clone, Default)]
pub struct SliceOverrides {
    pub printer: Option<String>,
    pub process: Option<String>,
    pub filaments: Option<Vec<String>>,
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
        let filaments = args
            .get("filaments")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .filter(|list| !list.is_empty());
        let settings = args.get("settings").and_then(Value::as_object).cloned();
        Self {
            printer,
            process,
            filaments,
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

fn merge_overrides_into_doc(doc: &mut Map<String, Value>, overrides: &SliceOverrides) {
    if let Some(printer) = overrides
        .printer
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        doc.insert("printer".to_string(), Value::String(printer.to_string()));
    }
    if let Some(process) = overrides
        .process
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        doc.insert("process".to_string(), Value::String(process.to_string()));
    }
    if let Some(filaments) = overrides.filaments.as_ref() {
        set_doc_filaments(doc, filaments);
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

    merge_overrides_into_doc(&mut doc, req.overrides);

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

    let payload = build_project_record(req, existing.as_ref(), expected_revision, now_ms());
    let _ = transport.put_project(req.project_id, &payload, req.session_id)?;
    Ok(())
}

#[derive(Debug, Clone)]
pub enum ObjectSelector {
    All,
    Id(u64),
    Name(String),
}

#[derive(Debug, Clone)]
pub struct ObjectExtruderAssignment {
    pub target: ObjectSelector,
    pub extruder: u64,
}

#[derive(Debug, Clone, Default)]
pub struct FilamentUpdateRequest {
    pub filaments: Option<Vec<String>>,
    pub slot: Option<usize>,
    pub profile: Option<String>,
    pub slot_settings: Option<Map<String, Value>>,
    pub filament_edits: Option<Map<String, Value>>,
    pub replace_edits: bool,
    pub assignments: Vec<ObjectExtruderAssignment>,
}

fn ensure_presets_filaments_mut(doc: &mut Map<String, Value>) -> &mut Vec<Value> {
    let presets = doc
        .entry("projectPresets".to_string())
        .or_insert_with(|| json!({ "machine": {}, "process": {}, "filaments": [] }));
    if !presets.is_object() {
        *presets = json!({ "machine": {}, "process": {}, "filaments": [] });
    }
    let presets_obj = presets.as_object_mut().expect("projectPresets object");
    let filaments = presets_obj
        .entry("filaments".to_string())
        .or_insert_with(|| json!([]));
    if !filaments.is_array() {
        *filaments = json!([]);
    }
    filaments.as_array_mut().expect("filaments array")
}

fn set_doc_filaments(doc: &mut Map<String, Value>, filaments: &[String]) {
    let list = ensure_presets_filaments_mut(doc);
    list.clear();
    for name in filaments {
        list.push(Value::String(name.clone()));
    }
}

fn ensure_filament_edits_mut(doc: &mut Map<String, Value>) -> &mut Map<String, Value> {
    let edits = doc
        .entry("filamentEdits".to_string())
        .or_insert_with(|| json!({}));
    if !edits.is_object() {
        *edits = json!({});
    }
    edits.as_object_mut().expect("filamentEdits object")
}

pub fn build_filament_update_record(
    project_id: &str,
    existing: Option<&Value>,
    req: &FilamentUpdateRequest,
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

    if let Some(ref filaments) = req.filaments {
        set_doc_filaments(&mut doc, filaments);
    }

    if let Some(slot_one_based) = req.slot {
        let slot_idx = slot_one_based.saturating_sub(1);
        if let Some(ref profile) = req.profile {
            let list = ensure_presets_filaments_mut(&mut doc);
            while list.len() <= slot_idx {
                list.push(Value::Null);
            }
            list[slot_idx] = Value::String(profile.clone());
        }
        if let Some(ref settings) = req.slot_settings {
            let edits = ensure_filament_edits_mut(&mut doc);
            let slot_key = slot_idx.to_string();
            if req.replace_edits {
                edits.insert(slot_key, Value::Object(settings.clone()));
            } else {
                let entry = edits.entry(slot_key).or_insert_with(|| json!({}));
                if !entry.is_object() {
                    *entry = json!({});
                }
                if let Some(map) = entry.as_object_mut() {
                    for (k, v) in settings {
                        map.insert(k.clone(), v.clone());
                    }
                }
            }
        }
    }

    if let Some(ref bulk_edits) = req.filament_edits {
        let edits = ensure_filament_edits_mut(&mut doc);
        if req.replace_edits {
            edits.clear();
        }
        for (slot_key, value) in bulk_edits {
            if let Some(incoming_obj) = value.as_object() {
                let entry = edits
                    .entry(slot_key.clone())
                    .or_insert_with(|| json!({}));
                if !entry.is_object() {
                    *entry = json!({});
                }
                if let Some(map) = entry.as_object_mut() {
                    for (k, v) in incoming_obj {
                        map.insert(k.clone(), v.clone());
                    }
                }
            } else {
                edits.insert(slot_key.clone(), value.clone());
            }
        }
    }

    if !req.assignments.is_empty() {
        if let Some(objects) = doc.get_mut("objects").and_then(Value::as_array_mut) {
            for assignment in &req.assignments {
                for obj in objects.iter_mut() {
                    let matches = match &assignment.target {
                        ObjectSelector::All => true,
                        ObjectSelector::Id(id) => {
                            obj.get("id").and_then(Value::as_u64) == Some(*id)
                        }
                        ObjectSelector::Name(name) => obj
                            .get("name")
                            .and_then(Value::as_str)
                            .is_some_and(|n| n.eq_ignore_ascii_case(name)),
                    };
                    if matches {
                        if let Some(map) = obj.as_object_mut() {
                            map.insert("extruder".to_string(), json!(assignment.extruder));
                        }
                    }
                }
            }
        }
    }

    let object_count = doc
        .get("objects")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);

    meta.insert("id".to_string(), Value::String(project_id.to_string()));
    let keep_name = meta
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some();
    if !keep_name {
        meta.insert("name".to_string(), Value::String(project_id.to_string()));
    }
    meta.insert("objects".to_string(), json!(object_count));
    meta.insert("savedAt".to_string(), json!(saved_at));

    let operation_id = format!("ocad-mcp-filaments-{saved_at}");

    json!({
        "operationId": operation_id,
        "expectedRevision": expected_revision,
        "record": {
            "meta": Value::Object(meta),
            "doc": Value::Object(doc),
        }
    })
}

pub fn update_project_filaments<T: PancakeTransport + ?Sized>(
    transport: &T,
    project_id: &str,
    session_id: &str,
    req: &FilamentUpdateRequest,
) -> Result<Value> {
    let _ = transport.take_lease(project_id, session_id);
    let existing = transport.get_project(project_id)?;
    let expected_revision = existing.as_ref().map(project_revision).unwrap_or(0);
    let payload =
        build_filament_update_record(project_id, existing.as_ref(), req, expected_revision, now_ms());
    let _ = transport.put_project(project_id, &payload, session_id)?;
    Ok(payload)
}

#[derive(Debug, Clone, Default)]
pub struct SettingsUpdateRequest {
    pub printer: Option<String>,
    pub process: Option<String>,
    pub process_settings: Option<Map<String, Value>>,
    pub machine_settings: Option<Map<String, Value>>,
    pub unset_process: Vec<String>,
    pub unset_machine: Vec<String>,
    pub reset_process: bool,
    pub reset_machine: bool,
    pub plate_index: Option<u64>,
}

fn ensure_dirty_bucket_mut<'a>(
    doc: &'a mut Map<String, Value>,
    bucket: &str,
) -> &'a mut Map<String, Value> {
    let dirty = doc
        .entry("dirty".to_string())
        .or_insert_with(|| json!({ "machine": {}, "process": {} }));
    if !dirty.is_object() {
        *dirty = json!({ "machine": {}, "process": {} });
    }
    let dirty_obj = dirty.as_object_mut().expect("dirty object");
    let section = dirty_obj
        .entry(bucket.to_string())
        .or_insert_with(|| json!({}));
    if !section.is_object() {
        *section = json!({});
    }
    section.as_object_mut().expect("dirty bucket object")
}

pub fn build_settings_update_record(
    project_id: &str,
    existing: Option<&Value>,
    req: &SettingsUpdateRequest,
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

    if let Some(ref printer) = req.printer {
        doc.insert("printer".to_string(), Value::String(printer.clone()));
    }
    if let Some(ref process) = req.process {
        doc.insert("process".to_string(), Value::String(process.clone()));
    }
    if let Some(plate_index) = req.plate_index {
        doc.insert("plateIndex".to_string(), json!(plate_index));
    }

    if req.reset_process || !req.unset_process.is_empty() || req.process_settings.is_some() {
        let map = ensure_dirty_bucket_mut(&mut doc, "process");
        if req.reset_process {
            map.clear();
        }
        for key in &req.unset_process {
            map.remove(key);
        }
        if let Some(ref settings) = req.process_settings {
            for (k, v) in settings {
                map.insert(k.clone(), v.clone());
            }
        }
    }

    if req.reset_machine || !req.unset_machine.is_empty() || req.machine_settings.is_some() {
        let map = ensure_dirty_bucket_mut(&mut doc, "machine");
        if req.reset_machine {
            map.clear();
        }
        for key in &req.unset_machine {
            map.remove(key);
        }
        if let Some(ref settings) = req.machine_settings {
            for (k, v) in settings {
                map.insert(k.clone(), v.clone());
            }
        }
    }

    let object_count = doc
        .get("objects")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);

    meta.insert("id".to_string(), Value::String(project_id.to_string()));
    let keep_name = meta
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some();
    if !keep_name {
        meta.insert("name".to_string(), Value::String(project_id.to_string()));
    }
    meta.insert("objects".to_string(), json!(object_count));
    meta.insert("savedAt".to_string(), json!(saved_at));

    let operation_id = format!("ocad-mcp-settings-{saved_at}");

    json!({
        "operationId": operation_id,
        "expectedRevision": expected_revision,
        "record": {
            "meta": Value::Object(meta),
            "doc": Value::Object(doc),
        }
    })
}

pub fn update_project_settings<T: PancakeTransport + ?Sized>(
    transport: &T,
    project_id: &str,
    session_id: &str,
    req: &SettingsUpdateRequest,
) -> Result<Value> {
    let _ = transport.take_lease(project_id, session_id);
    let existing = transport.get_project(project_id)?;
    let expected_revision = existing.as_ref().map(project_revision).unwrap_or(0);
    let payload =
        build_settings_update_record(project_id, existing.as_ref(), req, expected_revision, now_ms());
    let _ = transport.put_project(project_id, &payload, session_id)?;
    Ok(payload)
}

#[derive(Debug, Clone)]
pub enum ObjectAction {
    Transform {
        x: Option<f64>,
        y: Option<f64>,
        rot_x: Option<f64>,
        rot_y: Option<f64>,
        rot_z: Option<f64>,
        scale: Option<[f64; 3]>,
    },
    SetSettings {
        settings: Map<String, Value>,
        unset: Vec<String>,
        replace: bool,
    },
    Clone {
        count: usize,
        spacing_x: f64,
        spacing_y: f64,
    },
    Remove,
    Rename {
        name: String,
    },
}

#[derive(Debug, Clone)]
pub struct ObjectUpdateRequest {
    pub target: ObjectSelector,
    pub instance_id: Option<u64>,
    pub action: ObjectAction,
}

fn object_matches(obj: &Value, selector: &ObjectSelector) -> bool {
    match selector {
        ObjectSelector::All => true,
        ObjectSelector::Id(id) => obj.get("id").and_then(Value::as_u64) == Some(*id),
        ObjectSelector::Name(name) => obj
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n.eq_ignore_ascii_case(name)),
    }
}

pub fn build_object_update_record(
    project_id: &str,
    existing: &Value,
    req: &ObjectUpdateRequest,
    expected_revision: u64,
    saved_at: u64,
) -> Result<(Value, usize)> {
    let existing_record = existing.get("record").unwrap_or(existing);
    let mut doc = existing_record
        .get("doc")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_else(default_doc);

    let mut meta = existing_record
        .get("meta")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    let objects_val = doc
        .entry("objects".to_string())
        .or_insert_with(|| json!([]));
    if !objects_val.is_array() {
        *objects_val = json!([]);
    }
    let objects = objects_val.as_array_mut().expect("objects array");

    let mut matched = 0usize;

    match &req.action {
        ObjectAction::Transform {
            x,
            y,
            rot_x,
            rot_y,
            rot_z,
            scale,
        } => {
            for obj in objects.iter_mut() {
                if !object_matches(obj, &req.target) {
                    continue;
                }
                matched += 1;
                if let Some(map) = obj.as_object_mut() {
                    if let Some(rx) = rot_x {
                        map.insert("rotX".to_string(), json!(rx));
                    }
                    if let Some(ry) = rot_y {
                        map.insert("rotY".to_string(), json!(ry));
                    }
                    if let Some(sc) = scale {
                        map.insert("scale".to_string(), json!([sc[0], sc[1], sc[2]]));
                    }
                    if x.is_some() || y.is_some() || rot_z.is_some() {
                        if let Some(instances) =
                            map.get_mut("instances").and_then(Value::as_array_mut)
                        {
                            for inst in instances.iter_mut() {
                                if let Some(target_inst) = req.instance_id {
                                    if inst.get("id").and_then(Value::as_u64) != Some(target_inst) {
                                        continue;
                                    }
                                }
                                if let Some(imap) = inst.as_object_mut() {
                                    if let Some(xv) = x {
                                        imap.insert("x".to_string(), json!(xv));
                                    }
                                    if let Some(yv) = y {
                                        imap.insert("y".to_string(), json!(yv));
                                    }
                                    if let Some(rz) = rot_z {
                                        imap.insert("rotZ".to_string(), json!(rz));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        ObjectAction::SetSettings {
            settings,
            unset,
            replace,
        } => {
            for obj in objects.iter_mut() {
                if !object_matches(obj, &req.target) {
                    continue;
                }
                matched += 1;
                if let Some(map) = obj.as_object_mut() {
                    let entry = map
                        .entry("settings".to_string())
                        .or_insert_with(|| json!({}));
                    if !entry.is_object() {
                        *entry = json!({});
                    }
                    if let Some(smap) = entry.as_object_mut() {
                        if *replace {
                            smap.clear();
                        }
                        for key in unset {
                            smap.remove(key);
                        }
                        for (k, v) in settings {
                            smap.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
        }
        ObjectAction::Clone {
            count,
            spacing_x,
            spacing_y,
        } => {
            let (mut next_id, _) = next_free_ids(objects);
            for obj in objects.iter_mut() {
                if !object_matches(obj, &req.target) {
                    continue;
                }
                matched += 1;
                if let Some(instances) = obj.get_mut("instances").and_then(Value::as_array_mut) {
                    let base = req
                        .instance_id
                        .and_then(|id| {
                            instances
                                .iter()
                                .find(|i| i.get("id").and_then(Value::as_u64) == Some(id))
                        })
                        .or_else(|| instances.last())
                        .cloned();
                    if let Some(base_inst) = base {
                        let base_x = base_inst.get("x").and_then(Value::as_f64).unwrap_or(128.0);
                        let base_y = base_inst.get("y").and_then(Value::as_f64).unwrap_or(128.0);
                        let base_rz = base_inst.get("rotZ").and_then(Value::as_f64).unwrap_or(0.0);
                        for idx in 1..=*count {
                            let offset = idx as f64;
                            instances.push(json!({
                                "id": next_id,
                                "x": base_x + spacing_x * offset,
                                "y": base_y + spacing_y * offset,
                                "rotZ": base_rz,
                            }));
                            next_id += 1;
                        }
                    }
                }
            }
        }
        ObjectAction::Remove => {
            if let Some(target_inst) = req.instance_id {
                let mut remove_empty = false;
                for obj in objects.iter_mut() {
                    if !object_matches(obj, &req.target) {
                        continue;
                    }
                    if let Some(instances) =
                        obj.get_mut("instances").and_then(Value::as_array_mut)
                    {
                        let before = instances.len();
                        instances.retain(|i| i.get("id").and_then(Value::as_u64) != Some(target_inst));
                        if instances.len() < before {
                            matched += 1;
                            if instances.is_empty() {
                                remove_empty = true;
                            }
                        }
                    }
                }
                if remove_empty {
                    objects.retain(|obj| {
                        obj.get("instances")
                            .and_then(Value::as_array)
                            .is_some_and(|a| !a.is_empty())
                    });
                }
            } else {
                let before = objects.len();
                objects.retain(|obj| !object_matches(obj, &req.target));
                matched = before.saturating_sub(objects.len());
            }
        }
        ObjectAction::Rename { name } => {
            for obj in objects.iter_mut() {
                if !object_matches(obj, &req.target) {
                    continue;
                }
                matched += 1;
                if let Some(map) = obj.as_object_mut() {
                    map.insert("name".to_string(), Value::String(name.clone()));
                }
            }
        }
    }

    if matched == 0 {
        anyhow::bail!("no matching object found on the foreground plate");
    }

    let referenced_sources: HashSet<String> = objects
        .iter()
        .filter_map(|obj| obj.get("source").and_then(Value::as_str).map(str::to_string))
        .collect();
    let object_count = objects.len();

    if let Some(files) = doc.get_mut("files").and_then(Value::as_object_mut) {
        files.retain(|k, _| referenced_sources.contains(k));
    }

    meta.insert("id".to_string(), Value::String(project_id.to_string()));
    meta.insert("objects".to_string(), json!(object_count));
    meta.insert("savedAt".to_string(), json!(saved_at));

    let operation_id = format!("ocad-mcp-objects-{saved_at}");

    Ok((
        json!({
            "operationId": operation_id,
            "expectedRevision": expected_revision,
            "record": {
                "meta": Value::Object(meta),
                "doc": Value::Object(doc),
            }
        }),
        matched,
    ))
}

pub fn update_project_objects<T: PancakeTransport + ?Sized>(
    transport: &T,
    project_id: &str,
    session_id: &str,
    req: &ObjectUpdateRequest,
) -> Result<(Value, usize)> {
    let _ = transport.take_lease(project_id, session_id);
    let existing = transport
        .get_project(project_id)?
        .ok_or_else(|| anyhow::anyhow!("foreground PancakeSlicer project {project_id:?} does not exist"))?;
    let expected_revision = project_revision(&existing);
    let (payload, matched) =
        build_object_update_record(project_id, &existing, req, expected_revision, now_ms())?;
    let _ = transport.put_project(project_id, &payload, session_id)?;
    Ok((payload, matched))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
