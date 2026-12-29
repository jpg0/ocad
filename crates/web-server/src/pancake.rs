use std::collections::HashSet;
use std::fmt::Write as _;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use axum::body::Body;
use axum::extract::{Path as AxumPath, State};
use axum::http::header::{self, HeaderName, HeaderValue};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::config::AppConfig;
use crate::events::ServerEvent;
use crate::render::evaluate_request;
use crate::AppState;

const HOP_BY_HOP_HEADERS: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "host",
];

const SLICER_SESSION_ID: &str = "ocad-web-sync";

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SliceOverrides {
    #[serde(default)]
    pub printer: Option<String>,
    #[serde(default)]
    pub process: Option<String>,
    #[serde(default)]
    pub settings: Option<serde_json::Map<String, Value>>,
}

#[derive(Debug, Deserialize)]
pub struct SendToSlicerRequest {
    pub file: String,
    pub source: String,
    pub language: String,
    pub format: Option<String>,
    #[serde(default)]
    pub printer: Option<String>,
    #[serde(default)]
    pub process: Option<String>,
    #[serde(default)]
    pub settings: Option<serde_json::Map<String, Value>>,
}

#[derive(Debug, Serialize)]
pub struct SendToSlicerResponse {
    pub pancake_project_id: Option<String>,
    pub slicer_url: String,
    pub sha256: String,
    pub triangles: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub struct ProjectSyncRequest<'a> {
    pub project_id: &'a str,
    pub project_name: &'a str,
    pub existing_pancake_id: Option<&'a str>,
    pub bytes: &'a [u8],
    pub ext: &'a str,
    pub sha256: &'a str,
    pub triangles: usize,
    pub overrides: &'a SliceOverrides,
}

pub trait PancakeTransport: Send + Sync {
    fn upload_file<'a>(&'a self, bytes: &'a [u8]) -> BoxFuture<'a, Result<()>>;
    fn put_asset<'a>(&'a self, asset_key: &'a str, bytes: &'a [u8]) -> BoxFuture<'a, Result<()>>;
    fn take_lease<'a>(&'a self, project_id: &'a str, session_id: &'a str) -> BoxFuture<'a, Result<()>>;
    fn get_project<'a>(&'a self, project_id: &'a str) -> BoxFuture<'a, Option<Value>>;
    fn resolve_printer_id<'a>(&'a self, requested: Option<&'a str>) -> BoxFuture<'a, Option<String>>;
    fn put_project<'a>(
        &'a self,
        project_id: &'a str,
        session_id: &'a str,
        payload: &'a Value,
    ) -> BoxFuture<'a, Result<()>>;
}

struct HttpPancakeTransport<'a> {
    base: &'a str,
    token: Option<&'a str>,
    http: &'a reqwest::Client,
}

impl HttpPancakeTransport<'_> {
    fn apply_auth(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if let Some(token) = self.token {
            builder.bearer_auth(token)
        } else {
            builder
        }
    }
}

impl PancakeTransport for HttpPancakeTransport<'_> {
    fn upload_file<'a>(&'a self, bytes: &'a [u8]) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let files_url = format!("{}/api/v1/files", self.base);
            let upload_resp = self
                .apply_auth(self.http.post(&files_url))
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .body(bytes.to_vec())
                .send()
                .await
                .with_context(|| format!("uploading file to {files_url}"))?;

            if !upload_resp.status().is_success() {
                let status = upload_resp.status();
                let text = upload_resp.text().await.unwrap_or_default();
                bail!("PancakeSlicer /api/v1/files returned {status}: {text}");
            }
            Ok(())
        })
    }

    fn put_asset<'a>(&'a self, asset_key: &'a str, bytes: &'a [u8]) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let asset_url = format!("{}/api/assets/{asset_key}", self.base);
            let asset_resp = self
                .apply_auth(self.http.put(&asset_url))
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .body(bytes.to_vec())
                .send()
                .await
                .with_context(|| format!("uploading asset to {asset_url}"))?;
            if !asset_resp.status().is_success() {
                let status = asset_resp.status();
                let text = asset_resp.text().await.unwrap_or_default();
                bail!("PUT /api/assets/{asset_key} returned {status}: {text}");
            }
            Ok(())
        })
    }

    fn take_lease<'a>(
        &'a self,
        project_id: &'a str,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let lease_url = format!("{}/api/project-leases/{project_id}", self.base);
            let lease_resp = self
                .apply_auth(self.http.post(&lease_url))
                .header("x-orca-session", session_id)
                .json(&json!({ "session": session_id, "take": true }))
                .send()
                .await
                .with_context(|| format!("acquiring lease at {lease_url}"))?;
            if !lease_resp.status().is_success() && lease_resp.status() != StatusCode::NOT_FOUND {
                let status = lease_resp.status();
                let text = lease_resp.text().await.unwrap_or_default();
                bail!("POST /api/project-leases/{project_id} returned {status}: {text}");
            }
            Ok(())
        })
    }

    fn get_project<'a>(&'a self, project_id: &'a str) -> BoxFuture<'a, Option<Value>> {
        Box::pin(async move {
            let project_url = format!("{}/api/projects/{project_id}", self.base);
            match self.apply_auth(self.http.get(&project_url)).send().await {
                Ok(resp) if resp.status().is_success() => resp.json::<Value>().await.ok(),
                _ => None,
            }
        })
    }

    fn resolve_printer_id<'a>(&'a self, requested: Option<&'a str>) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move {
            let library_url = format!("{}/api/library", self.base);
            let library = match self.apply_auth(self.http.get(&library_url)).send().await {
                Ok(resp) if resp.status().is_success() => resp.json::<Value>().await.ok()?,
                _ => return None,
            };
            resolve_printer_id_from_library(&library, requested)
        })
    }

    fn put_project<'a>(
        &'a self,
        project_id: &'a str,
        session_id: &'a str,
        payload: &'a Value,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let project_url = format!("{}/api/projects/{project_id}", self.base);
            let put_resp = self
                .apply_auth(self.http.put(&project_url))
                .header("x-orca-session", session_id)
                .json(payload)
                .send()
                .await
                .with_context(|| format!("updating project at {project_url}"))?;
            if !put_resp.status().is_success() {
                let status = put_resp.status();
                let text = put_resp.text().await.unwrap_or_default();
                bail!("PUT /api/projects/{project_id} returned {status}: {text}");
            }
            Ok(())
        })
    }
}

fn is_archived(record: &Value) -> bool {
    match record.get("archived") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(_) => true,
    }
}

pub fn resolve_printer_id_from_library(library: &Value, requested: Option<&str>) -> Option<String> {
    let printers = library
        .get("document")
        .and_then(|d| d.get("printers"))
        .or_else(|| library.get("printers"))
        .or_else(|| library.get("items"))
        .and_then(Value::as_array)?;

    let live: Vec<&Value> = printers
        .iter()
        .filter(|p| {
            !is_archived(p)
                && p.get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .is_some_and(|id| !id.is_empty())
        })
        .collect();

    if live.is_empty() {
        return None;
    }

    let id_of = |p: &&Value| {
        p.get("id")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
    };

    let Some(needle) = requested.map(str::trim).filter(|s| !s.is_empty()) else {
        return live.first().and_then(id_of);
    };

    if let Some(p) = live
        .iter()
        .find(|p| p.get("id").and_then(Value::as_str).map(str::trim) == Some(needle))
    {
        return id_of(p);
    }

    if let Some(p) = live.iter().find(|p| {
        p.get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .is_some_and(|n| n.eq_ignore_ascii_case(needle))
    }) {
        return id_of(p);
    }

    if let Some(p) = live.iter().find(|p| {
        p.get("model")
            .and_then(Value::as_str)
            .map(str::trim)
            .is_some_and(|m| m.eq_ignore_ascii_case(needle))
    }) {
        return id_of(p);
    }

    if let Some(p) = live.iter().find(|p| {
        p.get("nozzles")
            .and_then(Value::as_array)
            .is_some_and(|nozzles| {
                nozzles.iter().any(|n| {
                    n.get("variant")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .is_some_and(|v| v.eq_ignore_ascii_case(needle))
                })
            })
    }) {
        return id_of(p);
    }

    let lower = needle.to_ascii_lowercase();
    if let Some(p) = live.iter().find(|p| {
        let name_hit = p
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n.to_ascii_lowercase().contains(&lower));
        let model_hit = p
            .get("model")
            .and_then(Value::as_str)
            .is_some_and(|m| m.to_ascii_lowercase().contains(&lower));
        let variant_hit = p
            .get("nozzles")
            .and_then(Value::as_array)
            .is_some_and(|nozzles| {
                nozzles.iter().any(|n| {
                    n.get("variant")
                        .and_then(Value::as_str)
                        .is_some_and(|v| v.to_ascii_lowercase().contains(&lower))
                })
            });
        name_hit || model_hit || variant_hit
    }) {
        return id_of(p);
    }

    None
}

fn project_revision(value: &Value) -> u64 {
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

fn default_object(id: u64, instance_id: u64, display_name: &str, asset_key: &str) -> Value {
    json!({
        "id": id,
        "name": display_name,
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

fn default_doc() -> serde_json::Map<String, Value> {
    let mut map = serde_json::Map::new();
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

pub fn build_project_record(
    req: &ProjectSyncRequest<'_>,
    existing: Option<&Value>,
    pancake_project_id: &str,
    asset_key: &str,
    expected_revision: u64,
    saved_at: u64,
) -> Value {
    let short_len = req.sha256.len().min(12);
    let short_sha = &req.sha256[..short_len];
    let operation_id = format!("ocad-{short_sha}-{saved_at}");
    let display_name = format!("{}.{}", req.project_name, req.ext);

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

    let objects_val = doc
        .entry("objects".to_string())
        .or_insert_with(|| json!([]));
    if !objects_val.is_array() {
        *objects_val = json!([]);
    }
    let objects = objects_val.as_array_mut().expect("objects array");

    if objects.is_empty() {
        objects.push(default_object(1, 2, &display_name, asset_key));
    } else if let Some(existing_obj) = objects.iter_mut().find(|obj| {
        obj.get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n.eq_ignore_ascii_case(&display_name))
    }) {
        if let Some(map) = existing_obj.as_object_mut() {
            map.insert("name".to_string(), Value::String(display_name.clone()));
            map.insert("source".to_string(), Value::String(asset_key.to_string()));
        }
    } else if objects.len() == 1 {
        if let Some(map) = objects[0].as_object_mut() {
            map.insert("name".to_string(), Value::String(display_name.clone()));
            map.insert("source".to_string(), Value::String(asset_key.to_string()));
        }
    } else {
        let (obj_id, inst_id) = next_free_ids(objects);
        objects.push(default_object(obj_id, inst_id, &display_name, asset_key));
    }

    let referenced_sources: HashSet<String> = objects
        .iter()
        .filter_map(|obj| obj.get("source").and_then(Value::as_str).map(str::to_string))
        .collect();
    let object_count = objects.len();

    let files_val = doc.entry("files".to_string()).or_insert_with(|| json!({}));
    if !files_val.is_object() {
        *files_val = json!({});
    }
    if let Some(files) = files_val.as_object_mut() {
        files.retain(|k, _| referenced_sources.contains(k));
        files.insert(asset_key.to_string(), Value::String(display_name));
    }

    if let Some(printer) = req
        .overrides
        .printer
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        doc.insert("printer".to_string(), Value::String(printer.to_string()));
    }
    if let Some(process) = req
        .overrides
        .process
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        doc.insert("process".to_string(), Value::String(process.to_string()));
    }
    if let Some(settings) = req.overrides.settings.as_ref() {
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

    meta.insert(
        "id".to_string(),
        Value::String(pancake_project_id.to_string()),
    );
    let keep_name = meta
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some();
    if !keep_name {
        meta.insert(
            "name".to_string(),
            Value::String(req.project_name.to_string()),
        );
    }
    meta.insert("objects".to_string(), json!(object_count));
    meta.insert("savedAt".to_string(), json!(saved_at));

    json!({
        "operationId": operation_id,
        "expectedRevision": expected_revision,
        "record": {
            "meta": Value::Object(meta),
            "doc": Value::Object(doc),
        }
    })
}

pub async fn sync_project_with<T: PancakeTransport + ?Sized>(
    transport: &T,
    req: &ProjectSyncRequest<'_>,
) -> Result<SendToSlicerResponse> {
    transport.upload_file(req.bytes).await?;

    let sanitized = sanitize_id(req.project_id);
    let pid = req
        .existing_pancake_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("ocad-{sanitized}"));

    match try_sync_project(transport, &sanitized, &pid, req).await {
        Ok(()) => Ok(SendToSlicerResponse {
            pancake_project_id: Some(pid.clone()),
            slicer_url: format!("/slicer/p/{pid}"),
            sha256: req.sha256.to_string(),
            triangles: req.triangles,
            warning: None,
        }),
        Err(err) => Ok(SendToSlicerResponse {
            pancake_project_id: None,
            slicer_url: "/slicer/".to_string(),
            sha256: req.sha256.to_string(),
            triangles: req.triangles,
            warning: Some(format!("{err:#}")),
        }),
    }
}

async fn try_sync_project<T: PancakeTransport + ?Sized>(
    transport: &T,
    sanitized_project: &str,
    pancake_project_id: &str,
    req: &ProjectSyncRequest<'_>,
) -> Result<()> {
    let short_len = req.sha256.len().min(12);
    let short_sha = &req.sha256[..short_len];
    let asset_key = format!("ocad-{sanitized_project}-{short_sha}.{}", req.ext);

    transport.put_asset(&asset_key, req.bytes).await?;
    transport
        .take_lease(pancake_project_id, SLICER_SESSION_ID)
        .await?;
    let existing = transport.get_project(pancake_project_id).await;
    let expected_revision = existing.as_ref().map(project_revision).unwrap_or(0);
    let override_printer = req
        .overrides
        .printer
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let existing_printer = existing
        .as_ref()
        .and_then(|v| v.get("record").or(Some(v)))
        .and_then(|r| r.get("doc"))
        .and_then(|d| d.get("printer"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let resolved_printer = match (override_printer, existing_printer) {
        (Some(requested), _) => transport.resolve_printer_id(Some(requested)).await,
        (None, None) => transport.resolve_printer_id(None).await,
        (None, Some(current)) => match transport.resolve_printer_id(Some(current)).await {
            Some(id) => Some(id),
            None => transport.resolve_printer_id(None).await,
        },
    };

    let effective_overrides = resolved_printer.map(|printer_id| {
        let mut overrides = req.overrides.clone();
        overrides.printer = Some(printer_id);
        overrides
    });
    let effective_req = ProjectSyncRequest {
        overrides: effective_overrides.as_ref().unwrap_or(req.overrides),
        ..*req
    };
    let payload = build_project_record(
        &effective_req,
        existing.as_ref(),
        pancake_project_id,
        &asset_key,
        expected_revision,
        now_ms(),
    );
    transport
        .put_project(pancake_project_id, SLICER_SESSION_ID, &payload)
        .await?;
    Ok(())
}

pub struct PancakeClient {
    url: Option<String>,
    token: Option<String>,
    http: reqwest::Client,
}

impl PancakeClient {
    pub fn new(config: &AppConfig) -> Self {
        let url = config
            .pancake_url
            .as_deref()
            .map(|u| u.trim().trim_end_matches('/').to_string())
            .filter(|u| !u.is_empty());
        let token = config
            .pancake_token
            .as_deref()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        let http = reqwest::Client::builder()
            .no_gzip()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { url, token, http }
    }

    pub fn is_configured(&self) -> bool {
        self.url.is_some()
    }

    fn base_url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    fn apply_auth(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if let Some(token) = self.token.as_deref() {
            builder.bearer_auth(token)
        } else {
            builder
        }
    }

    pub async fn upload_and_sync_project(
        &self,
        req: &ProjectSyncRequest<'_>,
    ) -> Result<SendToSlicerResponse> {
        let base = self
            .base_url()
            .context("PANCAKE_URL is not configured")?;
        let transport = HttpPancakeTransport {
            base,
            token: self.token.as_deref(),
            http: &self.http,
        };
        sync_project_with(&transport, req).await
    }
}

pub async fn proxy_handler(State(state): State<AppState>, req: Request<Body>) -> Response {
    let Some(base) = state.pancake.base_url() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "PANCAKE_URL is not configured" })),
        )
            .into_response();
    };

    let (parts, body) = req.into_parts();
    let path_and_query = parts
        .uri
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or_else(|| parts.uri.path());
    let target_url = format!("{base}{path_and_query}");

    let original_host = parts
        .headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let forwarded_proto = parts
        .headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("http")
        .to_string();

    let mut upstream_req = state.pancake.http.request(parts.method, &target_url);

    for (name, value) in &parts.headers {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop(&lower) {
            continue;
        }
        if lower == "authorization" && state.pancake.token.is_some() {
            continue;
        }
        if lower == "x-forwarded-proto" || lower == "x-forwarded-host" {
            continue;
        }
        upstream_req = upstream_req.header(name, value);
    }

    if let Some(host) = original_host {
        if let Ok(val) = HeaderValue::from_str(&host) {
            upstream_req = upstream_req.header("x-forwarded-host", val);
        }
    }
    if let Ok(val) = HeaderValue::from_str(&forwarded_proto) {
        upstream_req = upstream_req.header("x-forwarded-proto", val);
    }

    upstream_req = state.pancake.apply_auth(upstream_req);
    upstream_req = upstream_req.body(reqwest::Body::wrap_stream(body.into_data_stream()));

    let upstream_resp = match upstream_req.send().await {
        Ok(resp) => resp,
        Err(err) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("PancakeSlicer proxy error: {err}") })),
            )
                .into_response();
        }
    };

    let status = upstream_resp.status();
    let mut out_headers = HeaderMap::new();
    for (name, value) in upstream_resp.headers() {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop(&lower) || lower == "x-frame-options" {
            continue;
        }
        if let Ok(header_name) = HeaderName::from_bytes(name.as_str().as_bytes()) {
            out_headers.append(header_name, value.clone());
        }
    }

    let stream = upstream_resp.bytes_stream();
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = status;
    *response.headers_mut() = out_headers;
    response
}

pub async fn send_to_slicer_handler(
    State(state): State<AppState>,
    AxumPath(project): AxumPath<String>,
    Json(body): Json<SendToSlicerRequest>,
) -> Response {
    if !state.pancake.is_configured() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "PANCAKE_URL is not configured" })),
        )
            .into_response();
    }

    let project_dir = match state.workspace.project_dir(&project) {
        Ok(dir) => dir,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("{err:#}") })),
            )
                .into_response();
        }
    };
    let file_path = match state.workspace.resolve_project_file(&project, &body.file) {
        Ok(path) => path,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("{err:#}") })),
            )
                .into_response();
        }
    };
    let file_dir = file_path.parent().map(Path::to_path_buf);

    let is_step = body
        .format
        .as_deref()
        .is_some_and(|f| f.trim().eq_ignore_ascii_case("step"));
    let ext = if is_step { "step" } else { "stl" };

    let engine = Arc::clone(&state.engine);
    let source = body.source;
    let language = body.language;

    let exported = tokio::task::spawn_blocking(move || {
        let backend = kernel_host::default_backend();
        let (request, _) = evaluate_request(
            &engine,
            &source,
            &language,
            file_dir.as_deref(),
            Some(&project_dir),
            5000,
            2.0,
        )?;
        if is_step {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let tmp_path = std::env::temp_dir()
                .join(format!("ocad-slicer-{}-{nanos}.step", std::process::id()));
            let tmp_str = tmp_path.to_string_lossy().into_owned();
            if let Err(err) = kernel_host::export_step(backend, &request.tree, &tmp_str) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(err);
            }
            let bytes = std::fs::read(&tmp_path).with_context(|| format!("reading {tmp_str}"));
            let _ = std::fs::remove_file(&tmp_path);
            Ok::<(Vec<u8>, usize), anyhow::Error>((bytes?, 0))
        } else {
            let eval = kernel_host::realize_with(backend, &request.tree, request.tessellation)?;
            if eval.mesh.triangles.is_empty() {
                bail!("kernel produced an empty mesh");
            }
            let triangles = eval.mesh.triangles.len();
            let bytes = kernel_host::stl::binary_stl(&eval.mesh);
            Ok::<(Vec<u8>, usize), anyhow::Error>((bytes, triangles))
        }
    })
    .await;

    let (bytes, triangles) = match exported {
        Ok(Ok(pair)) => pair,
        Ok(Err(err)) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("{err:#}") })),
            )
                .into_response();
        }
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("{err}") })),
            )
                .into_response();
        }
    };

    let sha256 = sha256_hex(&bytes);
    let summary = state.workspace.get_project(&project).ok().flatten();
    let project_name = summary
        .as_ref()
        .map(|p| p.name.as_str())
        .unwrap_or(project.as_str());
    let existing_pancake_id = summary
        .as_ref()
        .and_then(|p| p.pancake_project_id.as_deref());

    let overrides = SliceOverrides {
        printer: body.printer,
        process: body.process,
        settings: body.settings,
    };

    let sync_req = ProjectSyncRequest {
        project_id: &project,
        project_name,
        existing_pancake_id,
        bytes: &bytes,
        ext,
        sha256: &sha256,
        triangles,
        overrides: &overrides,
    };

    let result = match state.pancake.upload_and_sync_project(&sync_req).await {
        Ok(res) => res,
        Err(err) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("{err:#}") })),
            )
                .into_response();
        }
    };

    if let Some(ref pid) = result.pancake_project_id {
        let _ = state.workspace.set_pancake_project_id(&project, pid);
        state.events.send(ServerEvent::SlicerUpdated {
            project,
            pancake_project_id: pid.clone(),
            slicer_url: result.slicer_url.clone(),
        });
    }

    (StatusCode::OK, Json(result)).into_response()
}

fn is_hop_by_hop(lower_name: &str) -> bool {
    HOP_BY_HOP_HEADERS.contains(&lower_name)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub(crate) fn sanitize_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "project".to_string()
    } else {
        trimmed.to_string()
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Bytes;
    use axum::routing::{any, get, post, put};
    use axum::Router;
    use futures_util::stream;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use tokio::net::TcpListener;

    use crate::chat::ChatManager;
    use crate::engine::EngineClient;
    use crate::events::EventHub;
    use crate::manyfold::ManyfoldSync;
    use crate::workspace::WorkspaceStore;

    fn test_config(base_dir: &Path, pancake_url: Option<String>, pancake_token: Option<String>) -> AppConfig {
        AppConfig {
            listen: "127.0.0.1:0".to_string(),
            workspace_dir: base_dir.join("workspace"),
            data_dir: base_dir.join("data"),
            static_dir: base_dir.join("static"),
            engine: PathBuf::from("/nonexistent-engine"),
            lib: PathBuf::from("/nonexistent-lib"),
            mcp: PathBuf::from("/nonexistent-mcp"),
            auth_token: None,
            pancake_url,
            pancake_token,
            bambuddy_url: None,
            manyfold_url: None,
            manyfold_client_id: None,
            manyfold_client_secret: None,
            manyfold_ocad_mime: "text/x-ocad".to_string(),
            claude_bin: None,
        }
    }

    fn test_state(config: AppConfig) -> AppState {
        let config = Arc::new(config);
        let engine = Arc::new(EngineClient::new(config.engine.clone(), config.lib.clone()));
        let workspace = Arc::new(
            WorkspaceStore::new(
                config.workspace_dir.clone(),
                config.projects_store_path(),
                config.index_path(),
                config.chat_sessions_path(),
            )
            .expect("workspace store"),
        );
        let events = EventHub::new();
        let chat = Arc::new(ChatManager::new((*config).clone()));
        let pancake = Arc::new(PancakeClient::new(&config));
        let manyfold = Arc::new(ManyfoldSync::new(
            &config,
            Arc::clone(&workspace),
            events.clone(),
            Arc::clone(&engine),
        ));
        AppState {
            config,
            engine,
            workspace,
            events,
            chat,
            pancake,
            manyfold,
        }
    }

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "ocad-pancake-test-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[tokio::test]
    async fn proxy_returns_503_when_unconfigured() {
        let dir = unique_temp_dir("unconfigured");
        let cfg = test_config(&dir, None, Some("orphan-token".to_string()));
        let state = test_state(cfg);
        assert!(!state.pancake.is_configured());

        let req = Request::builder()
            .uri("/slicer/api/events")
            .body(Body::empty())
            .expect("request");
        let resp = proxy_handler(State(state), req).await;
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn proxy_forwards_path_query_auth_headers_strips_xfo_and_streams() {
        let captured = Arc::new(Mutex::new(None::<(String, Option<String>, Option<String>)>));
        let captured_clone = Arc::clone(&captured);

        let mock = Router::new().route(
            "/slicer/api/events",
            any(move |req: Request<Body>| {
                let cap = Arc::clone(&captured_clone);
                async move {
                    let pq = req
                        .uri()
                        .path_and_query()
                        .map(|v| v.as_str().to_string())
                        .unwrap_or_default();
                    let auth = req
                        .headers()
                        .get(header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    let xfh = req
                        .headers()
                        .get("x-forwarded-host")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    *cap.lock().expect("lock") = Some((pq, auth, xfh));

                    let chunks = stream::iter(vec![
                        Ok::<Bytes, std::io::Error>(Bytes::from_static(b"data: one\n\n")),
                        Ok::<Bytes, std::io::Error>(Bytes::from_static(b"data: two\n\n")),
                    ]);
                    let mut resp = Response::new(Body::from_stream(chunks));
                    resp.headers_mut()
                        .insert("x-frame-options", HeaderValue::from_static("DENY"));
                    resp.headers_mut().insert(
                        header::CONTENT_TYPE,
                        HeaderValue::from_static("text/event-stream"),
                    );
                    resp
                }
            }),
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, mock).await;
        });

        let dir = unique_temp_dir("proxy-ok");
        let cfg = test_config(
            &dir,
            Some(format!("http://{addr}")),
            Some("secret-token".to_string()),
        );
        let state = test_state(cfg);
        assert!(state.pancake.is_configured());

        let req = Request::builder()
            .uri("/slicer/api/events?topic=jobs")
            .header(header::HOST, "ocad.local:3000")
            .body(Body::empty())
            .expect("request");
        let resp = proxy_handler(State(state), req).await;

        assert_eq!(resp.status(), StatusCode::OK);
        assert!(resp.headers().get("x-frame-options").is_none());
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("text/event-stream")
        );

        let body_bytes = axum::body::to_bytes(resp.into_body(), 4096)
            .await
            .expect("read body");
        assert_eq!(&body_bytes[..], b"data: one\n\ndata: two\n\n");

        let guard = captured.lock().expect("lock");
        let (pq, auth, xfh) = guard.as_ref().expect("captured request");
        assert_eq!(pq, "/slicer/api/events?topic=jobs");
        assert_eq!(auth.as_deref(), Some("Bearer secret-token"));
        assert_eq!(xfh.as_deref(), Some("ocad.local:3000"));

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn upload_and_sync_happy_path() {
        let saw_revision = Arc::new(Mutex::new(None::<u64>));
        let saw_revision_clone = Arc::clone(&saw_revision);
        let saw_doc = Arc::new(Mutex::new(None::<Value>));
        let saw_doc_clone = Arc::clone(&saw_doc);

        let mock = Router::new()
            .route(
                "/api/v1/files",
                post(|| async { (StatusCode::OK, Json(json!({ "ok": true }))) }),
            )
            .route(
                "/api/assets/{key}",
                put(|| async { (StatusCode::OK, Json(json!({ "ok": true }))) }),
            )
            .route(
                "/api/project-leases/{id}",
                post(|| async { (StatusCode::OK, Json(json!({ "ok": true }))) }),
            )
            .route(
                "/api/projects/{id}",
                get(|| async { (StatusCode::OK, Json(json!({ "revision": 7 }))) }).put(
                    move |Json(body): Json<Value>| {
                        let rev = Arc::clone(&saw_revision_clone);
                        let doc = Arc::clone(&saw_doc_clone);
                        async move {
                            *rev.lock().expect("lock") =
                                body.get("expectedRevision").and_then(Value::as_u64);
                            *doc.lock().expect("lock") = body
                                .get("record")
                                .and_then(|r| r.get("doc"))
                                .cloned();
                            (StatusCode::OK, Json(json!({ "revision": 8 })))
                        }
                    },
                ),
            );

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, mock).await;
        });

        let dir = unique_temp_dir("sync-ok");
        let cfg = test_config(&dir, Some(format!("http://{addr}")), None);
        let client = PancakeClient::new(&cfg);
        let bytes = b"solid test";
        let sha = sha256_hex(bytes);
        let mut settings = serde_json::Map::new();
        settings.insert("layer_height".to_string(), json!(0.16));
        let overrides = SliceOverrides {
            printer: Some("Bambu Lab P1S 0.4 nozzle".to_string()),
            process: Some("0.16mm Optimal @BBL X1C".to_string()),
            settings: Some(settings),
        };

        let res = client
            .upload_and_sync_project(&ProjectSyncRequest {
                project_id: "my-proj",
                project_name: "My Proj",
                existing_pancake_id: None,
                bytes,
                ext: "stl",
                sha256: &sha,
                triangles: 42,
                overrides: &overrides,
            })
            .await
            .expect("sync ok");

        assert_eq!(res.pancake_project_id.as_deref(), Some("ocad-my-proj"));
        assert_eq!(res.slicer_url, "/slicer/p/ocad-my-proj");
        assert_eq!(res.sha256, sha);
        assert_eq!(res.triangles, 42);
        assert!(res.warning.is_none());
        assert_eq!(*saw_revision.lock().expect("lock"), Some(7));
        let doc = saw_doc.lock().expect("lock").clone().expect("doc captured");
        assert_eq!(
            doc.get("printer").and_then(Value::as_str),
            Some("Bambu Lab P1S 0.4 nozzle")
        );
        assert_eq!(
            doc.get("process").and_then(Value::as_str),
            Some("0.16mm Optimal @BBL X1C")
        );
        assert_eq!(
            doc.pointer("/dirty/process/layer_height"),
            Some(&json!(0.16))
        );

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn upload_and_sync_degrades_gracefully_on_422() {
        let mock = Router::new()
            .route(
                "/api/v1/files",
                post(|| async { (StatusCode::OK, Json(json!({ "ok": true }))) }),
            )
            .route(
                "/api/assets/{key}",
                put(|| async { (StatusCode::OK, Json(json!({ "ok": true }))) }),
            )
            .route(
                "/api/project-leases/{id}",
                post(|| async { (StatusCode::OK, Json(json!({ "ok": true }))) }),
            )
            .route(
                "/api/projects/{id}",
                get(|| async { StatusCode::NOT_FOUND }).put(|| async {
                    (
                        StatusCode::UNPROCESSABLE_ENTITY,
                        Json(json!({ "error": "schema mismatch" })),
                    )
                }),
            );

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, mock).await;
        });

        let dir = unique_temp_dir("sync-422");
        let cfg = test_config(&dir, Some(format!("http://{addr}")), None);
        let client = PancakeClient::new(&cfg);
        let bytes = b"solid fallback";
        let sha = sha256_hex(bytes);

        let res = client
            .upload_and_sync_project(&ProjectSyncRequest {
                project_id: "my-proj",
                project_name: "My Proj",
                existing_pancake_id: None,
                bytes,
                ext: "stl",
                sha256: &sha,
                triangles: 12,
                overrides: &SliceOverrides::default(),
            })
            .await
            .expect("graceful fallback");

        assert!(res.pancake_project_id.is_none());
        assert_eq!(res.slicer_url, "/slicer/");
        assert_eq!(res.sha256, sha);
        assert_eq!(res.triangles, 12);
        let warn = res.warning.expect("warning present");
        assert!(warn.contains("422"), "unexpected warning: {warn}");

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    struct InMemoryTransport {
        steps: Mutex<Vec<String>>,
        revision: u64,
        existing_project: Option<Value>,
        library: Option<Value>,
        fail_upload: Option<String>,
        fail_put_project: Option<String>,
        captured_payload: Mutex<Option<Value>>,
    }

    impl InMemoryTransport {
        fn ok(revision: u64) -> Self {
            Self {
                steps: Mutex::new(Vec::new()),
                revision,
                existing_project: None,
                library: None,
                fail_upload: None,
                fail_put_project: None,
                captured_payload: Mutex::new(None),
            }
        }
    }

    impl PancakeTransport for InMemoryTransport {
        fn upload_file<'a>(&'a self, _bytes: &'a [u8]) -> BoxFuture<'a, Result<()>> {
            Box::pin(async move {
                self.steps.lock().expect("lock").push("upload".to_string());
                if let Some(ref msg) = self.fail_upload {
                    bail!("{msg}");
                }
                Ok(())
            })
        }

        fn put_asset<'a>(
            &'a self,
            asset_key: &'a str,
            _bytes: &'a [u8],
        ) -> BoxFuture<'a, Result<()>> {
            Box::pin(async move {
                self.steps
                    .lock()
                    .expect("lock")
                    .push(format!("put_asset:{asset_key}"));
                Ok(())
            })
        }

        fn take_lease<'a>(
            &'a self,
            project_id: &'a str,
            session_id: &'a str,
        ) -> BoxFuture<'a, Result<()>> {
            Box::pin(async move {
                self.steps
                    .lock()
                    .expect("lock")
                    .push(format!("lease:{project_id}:{session_id}"));
                Ok(())
            })
        }

        fn get_project<'a>(&'a self, project_id: &'a str) -> BoxFuture<'a, Option<Value>> {
            Box::pin(async move {
                self.steps
                    .lock()
                    .expect("lock")
                    .push(format!("get_rev:{project_id}"));
                Some(
                    self.existing_project
                        .clone()
                        .unwrap_or_else(|| json!({ "revision": self.revision })),
                )
            })
        }

        fn resolve_printer_id<'a>(
            &'a self,
            requested: Option<&'a str>,
        ) -> BoxFuture<'a, Option<String>> {
            Box::pin(async move {
                self.steps.lock().expect("lock").push(format!(
                    "resolve_printer:{}",
                    requested.unwrap_or("<default>")
                ));
                self.library
                    .as_ref()
                    .and_then(|lib| resolve_printer_id_from_library(lib, requested))
            })
        }

        fn put_project<'a>(
            &'a self,
            project_id: &'a str,
            session_id: &'a str,
            payload: &'a Value,
        ) -> BoxFuture<'a, Result<()>> {
            Box::pin(async move {
                self.steps
                    .lock()
                    .expect("lock")
                    .push(format!("put_project:{project_id}:{session_id}"));
                *self.captured_payload.lock().expect("lock") = Some(payload.clone());
                if let Some(ref msg) = self.fail_put_project {
                    bail!("{msg}");
                }
                Ok(())
            })
        }
    }

    #[tokio::test]
    async fn sync_project_with_runs_protocol_and_preserves_existing_id() {
        let transport = InMemoryTransport::ok(5);
        let req = ProjectSyncRequest {
            project_id: "My Project",
            project_name: "Bracket",
            existing_pancake_id: Some("custom-id"),
            bytes: b"solid b",
            ext: "stl",
            sha256: "abcdef1234567890",
            triangles: 100,
            overrides: &SliceOverrides {
                printer: Some("  P1S  ".to_string()),
                process: Some("".to_string()),
                settings: None,
            },
        };

        let res = sync_project_with(&transport, &req).await.expect("sync");
        assert_eq!(res.pancake_project_id.as_deref(), Some("custom-id"));
        assert_eq!(res.slicer_url, "/slicer/p/custom-id");
        assert!(res.warning.is_none());

        let steps = transport.steps.lock().expect("lock").clone();
        assert_eq!(
            steps,
            vec![
                "upload",
                "put_asset:ocad-my-project-abcdef123456.stl",
                "lease:custom-id:ocad-web-sync",
                "get_rev:custom-id",
                "resolve_printer:P1S",
                "put_project:custom-id:ocad-web-sync",
            ]
        );

        let payload = transport
            .captured_payload
            .lock()
            .expect("lock")
            .clone()
            .expect("payload");
        assert_eq!(payload["expectedRevision"], json!(5));
        assert_eq!(payload["record"]["meta"]["id"], json!("custom-id"));
        assert_eq!(payload["record"]["doc"]["printer"], json!("P1S"));
        assert_eq!(payload["record"]["doc"]["process"], Value::Null);
        assert_eq!(
            payload["record"]["doc"]["objects"][0]["source"],
            json!("ocad-my-project-abcdef123456.stl")
        );
        assert_eq!(
            payload["record"]["doc"]["files"]["ocad-my-project-abcdef123456.stl"],
            json!("Bracket.stl")
        );
    }

    #[tokio::test]
    async fn sync_project_with_propagates_upload_error_and_warns_on_sync_error() {
        let mut failing_upload = InMemoryTransport::ok(0);
        failing_upload.fail_upload = Some("boom".to_string());
        let req = ProjectSyncRequest {
            project_id: "proj",
            project_name: "Proj",
            existing_pancake_id: None,
            bytes: b"x",
            ext: "stl",
            sha256: "1234",
            triangles: 1,
            overrides: &SliceOverrides::default(),
        };
        assert!(sync_project_with(&failing_upload, &req).await.is_err());

        let mut failing_put = InMemoryTransport::ok(2);
        failing_put.fail_put_project = Some("rejected".to_string());
        let res = sync_project_with(&failing_put, &req).await.expect("fallback");
        assert!(res.pancake_project_id.is_none());
        assert_eq!(res.slicer_url, "/slicer/");
        assert!(res.warning.unwrap_or_default().contains("rejected"));
    }

    #[test]
    fn resolve_printer_id_from_library_skips_archived_and_matches_names() {
        let lib = json!({
            "document": {
                "printers": [
                    {
                        "id": "printer:old-archived",
                        "name": "Bambu Lab P1S",
                        "model": "Bambu Lab P1S",
                        "archived": { "at": 1700000000, "operationId": "op-1" },
                        "nozzles": [{ "variant": "Bambu Lab P1S 0.4 nozzle", "diameter": 0.4 }]
                    },
                    {
                        "id": "printer:live-p1s",
                        "name": "Desk P1S",
                        "model": "Bambu Lab P1S",
                        "nozzles": [{ "variant": "Bambu Lab P1S 0.4 nozzle", "diameter": 0.4 }]
                    },
                    {
                        "id": "printer:live-a1",
                        "name": "A1 Mini",
                        "model": "Bambu Lab A1 mini",
                        "nozzles": [{ "variant": "Bambu Lab A1 mini 0.4 nozzle", "diameter": 0.4 }]
                    }
                ]
            }
        });

        assert_eq!(
            resolve_printer_id_from_library(&lib, None).as_deref(),
            Some("printer:live-p1s")
        );
        assert_eq!(
            resolve_printer_id_from_library(&lib, Some("printer:live-a1")).as_deref(),
            Some("printer:live-a1")
        );
        assert_eq!(
            resolve_printer_id_from_library(&lib, Some("printer:old-archived")),
            None
        );
        assert_eq!(
            resolve_printer_id_from_library(&lib, Some("desk p1s")).as_deref(),
            Some("printer:live-p1s")
        );
        assert_eq!(
            resolve_printer_id_from_library(&lib, Some("Bambu Lab A1 mini 0.4 nozzle")).as_deref(),
            Some("printer:live-a1")
        );
        assert_eq!(
            resolve_printer_id_from_library(&lib, Some("P1S")).as_deref(),
            Some("printer:live-p1s")
        );
        assert_eq!(
            resolve_printer_id_from_library(&lib, Some("Nonexistent Printer")),
            None
        );
    }

    #[tokio::test]
    async fn sync_project_with_resolves_default_and_display_name_printer_ids() {
        let library = json!({
            "document": {
                "printers": [
                    {
                        "id": "printer:archived-1",
                        "name": "Retired",
                        "archived": true
                    },
                    {
                        "id": "printer:p1s-001",
                        "name": "Workshop P1S",
                        "model": "Bambu Lab P1S",
                        "nozzles": [{ "variant": "Bambu Lab P1S 0.4 nozzle", "diameter": 0.4 }]
                    },
                    {
                        "id": "printer:x1c-002",
                        "name": "Office X1C",
                        "model": "Bambu Lab X1 Carbon",
                        "nozzles": [{ "variant": "Bambu Lab X1 Carbon 0.4 nozzle", "diameter": 0.4 }]
                    }
                ]
            }
        });

        let mut transport_default = InMemoryTransport::ok(0);
        transport_default.library = Some(library.clone());
        let req_default = ProjectSyncRequest {
            project_id: "new-proj",
            project_name: "New Proj",
            existing_pancake_id: None,
            bytes: b"solid a",
            ext: "stl",
            sha256: "111122223333",
            triangles: 10,
            overrides: &SliceOverrides::default(),
        };
        sync_project_with(&transport_default, &req_default)
            .await
            .expect("sync default");
        let payload_default = transport_default
            .captured_payload
            .lock()
            .expect("lock")
            .clone()
            .expect("payload");
        assert_eq!(
            payload_default["record"]["doc"]["printer"],
            json!("printer:p1s-001")
        );

        let mut transport_named = InMemoryTransport::ok(1);
        transport_named.library = Some(library.clone());
        let req_named = ProjectSyncRequest {
            project_id: "named-proj",
            project_name: "Named Proj",
            existing_pancake_id: None,
            bytes: b"solid b",
            ext: "stl",
            sha256: "444455556666",
            triangles: 10,
            overrides: &SliceOverrides {
                printer: Some("Office X1C".to_string()),
                process: None,
                settings: None,
            },
        };
        sync_project_with(&transport_named, &req_named)
            .await
            .expect("sync named");
        let payload_named = transport_named
            .captured_payload
            .lock()
            .expect("lock")
            .clone()
            .expect("payload");
        assert_eq!(
            payload_named["record"]["doc"]["printer"],
            json!("printer:x1c-002")
        );

        let mut transport_stale = InMemoryTransport::ok(2);
        transport_stale.library = Some(library);
        transport_stale.existing_project = Some(json!({
            "revision": 2,
            "record": {
                "meta": { "id": "ocad-stale-proj", "revision": 2 },
                "doc": {
                    "printer": "printer:archived-1",
                    "objects": []
                }
            }
        }));
        let req_stale = ProjectSyncRequest {
            project_id: "stale-proj",
            project_name: "Stale Proj",
            existing_pancake_id: None,
            bytes: b"solid c",
            ext: "stl",
            sha256: "777788889999",
            triangles: 10,
            overrides: &SliceOverrides::default(),
        };
        sync_project_with(&transport_stale, &req_stale)
            .await
            .expect("sync stale");
        let payload_stale = transport_stale
            .captured_payload
            .lock()
            .expect("lock")
            .clone()
            .expect("payload");
        assert_eq!(
            payload_stale["record"]["doc"]["printer"],
            json!("printer:p1s-001")
        );
    }

    #[tokio::test]
    async fn http_transport_resolves_printer_id_from_library_endpoint() {
        let saw_doc = Arc::new(Mutex::new(None::<Value>));
        let saw_doc_clone = Arc::clone(&saw_doc);

        let mock = Router::new()
            .route(
                "/api/v1/files",
                post(|| async { (StatusCode::OK, Json(json!({ "ok": true }))) }),
            )
            .route(
                "/api/assets/{key}",
                put(|| async { (StatusCode::OK, Json(json!({ "ok": true }))) }),
            )
            .route(
                "/api/project-leases/{id}",
                post(|| async { (StatusCode::OK, Json(json!({ "ok": true }))) }),
            )
            .route(
                "/api/library",
                get(|| async {
                    (
                        StatusCode::OK,
                        Json(json!({
                            "document": {
                                "printers": [
                                    {
                                        "id": "printer:p1s-live",
                                        "name": "Bambu Lab P1S",
                                        "model": "Bambu Lab P1S",
                                        "nozzles": [{ "variant": "Bambu Lab P1S 0.4 nozzle", "diameter": 0.4 }]
                                    }
                                ]
                            },
                            "problems": {},
                            "notices": []
                        })),
                    )
                }),
            )
            .route(
                "/api/projects/{id}",
                get(|| async { StatusCode::NOT_FOUND }).put(move |Json(body): Json<Value>| {
                    let doc = Arc::clone(&saw_doc_clone);
                    async move {
                        *doc.lock().expect("lock") = body
                            .get("record")
                            .and_then(|r| r.get("doc"))
                            .cloned();
                        (StatusCode::OK, Json(json!({ "revision": 1 })))
                    }
                }),
            );

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, mock).await;
        });

        let dir = unique_temp_dir("sync-library");
        let cfg = test_config(&dir, Some(format!("http://{addr}")), None);
        let client = PancakeClient::new(&cfg);
        let bytes = b"solid lib";
        let sha = sha256_hex(bytes);

        let res = client
            .upload_and_sync_project(&ProjectSyncRequest {
                project_id: "fresh",
                project_name: "Fresh",
                existing_pancake_id: None,
                bytes,
                ext: "stl",
                sha256: &sha,
                triangles: 8,
                overrides: &SliceOverrides::default(),
            })
            .await
            .expect("sync ok");

        assert!(res.warning.is_none());
        let doc = saw_doc.lock().expect("lock").clone().expect("doc captured");
        assert_eq!(
            doc.get("printer").and_then(Value::as_str),
            Some("printer:p1s-live")
        );

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
