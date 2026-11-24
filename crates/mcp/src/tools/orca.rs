use anyhow::{bail, Context, Result};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::mesh::bounds;
use crate::model::Renderer;
use crate::orca::client::OrcaClient;
use crate::tools::{boolean, bounds_json, common, integer, RenderedImage, ToolResult};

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

fn default_stl_path(label: &str) -> PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    std::env::temp_dir()
        .join("openvcad-orca")
        .join(format!("{}-{ts}.stl", safe_stem(label)))
}

fn required_str<'a>(args: &'a Map<String, Value>, key: &str) -> Result<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .with_context(|| format!("missing required string `{key}`"))
}

fn required_u64(args: &Map<String, Value>, key: &str) -> Result<u64> {
    args.get(key)
        .and_then(Value::as_u64)
        .with_context(|| format!("missing required integer `{key}`"))
}

fn optional_u64(args: &Map<String, Value>, key: &str) -> Result<Option<u64>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .map(Some)
            .with_context(|| format!("`{key}` must be a non-negative integer")),
    }
}

pub fn send_model(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<Value> {
    let (spec, rendered, backend) = common(renderer, args)?;
    let mesh = &rendered.evaluation.mesh;
    if mesh.triangles.is_empty() {
        bail!("model {} produced an empty mesh", spec.label);
    }

    let stl_path = match args.get("out").and_then(Value::as_str) {
        Some(path) if !path.is_empty() => PathBuf::from(path),
        _ => default_stl_path(&spec.label),
    };
    if let Some(parent) = stl_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
    }
    let bytes = kernel_host::stl::binary_stl(mesh);
    std::fs::write(&stl_path, bytes)
        .with_context(|| format!("writing {}", stl_path.display()))?;

    let client = OrcaClient::connect()?;
    if boolean(args, "clear_plate", false)? {
        let existing = client.objects()?;
        if let Some(list) = existing.get("objects").and_then(Value::as_array) {
            for obj in list {
                if let Some(id) = obj.get("id").and_then(Value::as_u64) {
                    let _ = client.delete_object(id)?;
                }
            }
        }
    }

    let path_str = stl_path.to_string_lossy().to_string();
    let orca = client.load_model(&path_str)?;
    let arranged = if boolean(args, "arrange", false)? {
        Some(client.arrange()?)
    } else {
        None
    };

    Ok(json!({
        "ok": true,
        "model": spec.label,
        "backend": backend.name(),
        "stl": path_str,
        "triangles": mesh.triangles.len(),
        "bounds": bounds_json(bounds(mesh)),
        "orca": orca,
        "arranged": arranged,
    }))
}

pub fn status(_args: &Map<String, Value>) -> Result<Value> {
    let client = OrcaClient::connect()?;
    let mut data = client.status()?;
    if let Some(obj) = data.as_object_mut() {
        obj.insert("discovery_source".to_string(), json!(client.source()));
    }
    Ok(data)
}

pub fn plate(args: &Map<String, Value>) -> Result<Value> {
    let action = required_str(args, "action")?;
    let client = OrcaClient::connect()?;
    match action {
        "objects" => client.objects(),
        "plates" => client.plates(),
        "arrange" => client.arrange(),
        "orient" => client.orient(),
        "job_status" => client.job_status(),
        "select_plate" => client.select_plate(required_u64(args, "index")?),
        "delete_object" => client.delete_object(required_u64(args, "object_id")?),
        "transform_object" => {
            let id = required_u64(args, "object_id")?;
            client.transform_object(
                id,
                args.get("translate").cloned(),
                args.get("rotate").cloned(),
                args.get("scale").cloned(),
            )
        }
        other => bail!(
            "unknown orca_plate action {other:?}; expected objects, plates, arrange, orient, select_plate, delete_object, transform_object or job_status"
        ),
    }
}

pub fn presets(args: &Map<String, Value>) -> Result<Value> {
    let action = required_str(args, "action")?;
    let client = OrcaClient::connect()?;
    match action {
        "list" => client.presets(),
        "filaments" => client.filaments(),
        "select" => {
            let ptype = required_str(args, "type")?;
            let name = required_str(args, "name")?;
            let slot = optional_u64(args, "slot")?;
            client.select_preset(ptype, name, slot)
        }
        other => bail!("unknown orca_presets action {other:?}; expected list, filaments or select"),
    }
}

pub fn config(args: &Map<String, Value>) -> Result<Value> {
    let client = OrcaClient::connect()?;
    let slot = optional_u64(args, "slot")?;
    if let Some(changes_val) = args.get("changes") {
        let changes = changes_val
            .as_object()
            .context("`changes` must be a JSON object")?;
        return client.put_config(changes, slot);
    }
    let keys = match args.get("keys") {
        None | Some(Value::Null) => None,
        Some(Value::Array(arr)) => {
            let mut list = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item
                    .as_str()
                    .context("`keys` must be an array of strings")?;
                list.push(s.to_string());
            }
            Some(list)
        }
        _ => bail!("`keys` must be an array of strings"),
    };
    client.get_config(keys.as_deref())
}

pub fn slice(args: &Map<String, Value>) -> Result<Value> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("slice_and_wait");
    let client = OrcaClient::connect()?;
    match action {
        "slice_and_wait" => {
            let timeout = integer(args, "timeout", 300)? as u64;
            client.slice_and_wait(timeout)
        }
        "start" => client.slice(),
        "status" => client.slice_status(),
        "cancel" => client.cancel_slice(),
        other => bail!(
            "unknown orca_slice action {other:?}; expected slice_and_wait, start, status or cancel"
        ),
    }
}

pub fn preview(args: &Map<String, Value>) -> Result<ToolResult> {
    let view = args
        .get("view")
        .and_then(Value::as_str)
        .unwrap_or("preview");
    let angle = args
        .get("angle")
        .and_then(Value::as_str)
        .unwrap_or("iso");
    let width = integer(args, "width", 800)? as u32;
    let height = integer(args, "height", 600)? as u32;

    let client = OrcaClient::connect()?;
    let png = client.plate_render(view, angle, width, height)?;

    Ok(ToolResult {
        value: json!({
            "ok": true,
            "view": view,
            "angle": angle,
            "width": width,
            "height": height,
            "bytes": png.len(),
        }),
        images: vec![RenderedImage {
            mime: "image/png",
            data: png,
        }],
    })
}

pub fn printer(args: &Map<String, Value>) -> Result<Value> {
    let action = required_str(args, "action")?;
    let client = OrcaClient::connect()?;
    match action {
        "devices" => client.printer_devices(),
        "select_device" => {
            let device_id = required_str(args, "device_id")?;
            client.select_printer_device(device_id)
        }
        "status" => client.printer_status(),
        "slots" => client.printer_slots(),
        "slot_mapping" => client.slot_mapping(),
        other => bail!(
            "unknown orca_printer action {other:?}; expected devices, select_device, status, slots or slot_mapping"
        ),
    }
}

pub fn save_project(args: &Map<String, Value>) -> Result<Value> {
    let path = args.get("path").and_then(Value::as_str);
    let overwrite = boolean(args, "overwrite", false)?;
    let client = OrcaClient::connect()?;
    client.save_project(path, overwrite)
}
