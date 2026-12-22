use std::fmt::Write as _;
use std::path::Path;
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

    #[allow(clippy::too_many_arguments)]
    pub async fn upload_and_sync_project(
        &self,
        project_id: &str,
        project_name: &str,
        existing_pancake_id: Option<&str>,
        bytes: &[u8],
        ext: &str,
        sha256: &str,
        triangles: usize,
        overrides: &SliceOverrides,
    ) -> Result<SendToSlicerResponse> {
        let base = self
            .base_url()
            .context("PANCAKE_URL is not configured")?;

        let files_url = format!("{base}/api/v1/files");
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

        let sanitized = sanitize_id(project_id);
        let pid = existing_pancake_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("ocad-{sanitized}"));

        match self
            .try_sync_project(
                base,
                &sanitized,
                project_name,
                &pid,
                bytes,
                ext,
                sha256,
                overrides,
            )
            .await
        {
            Ok(()) => Ok(SendToSlicerResponse {
                pancake_project_id: Some(pid.clone()),
                slicer_url: format!("/slicer/p/{pid}"),
                sha256: sha256.to_string(),
                triangles,
                warning: None,
            }),
            Err(err) => Ok(SendToSlicerResponse {
                pancake_project_id: None,
                slicer_url: "/slicer/".to_string(),
                sha256: sha256.to_string(),
                triangles,
                warning: Some(format!("{err:#}")),
            }),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn try_sync_project(
        &self,
        base: &str,
        sanitized_project: &str,
        project_name: &str,
        pancake_project_id: &str,
        bytes: &[u8],
        ext: &str,
        sha256: &str,
        overrides: &SliceOverrides,
    ) -> Result<()> {
        let short_len = sha256.len().min(12);
        let short_sha = &sha256[..short_len];
        let asset_key = format!("ocad-{sanitized_project}-{short_sha}.{ext}");

        let asset_url = format!("{base}/api/assets/{asset_key}");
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

        let lease_url = format!("{base}/api/project-leases/{pancake_project_id}");
        let lease_resp = self
            .apply_auth(self.http.post(&lease_url))
            .header("x-orca-session", SLICER_SESSION_ID)
            .json(&json!({ "session": SLICER_SESSION_ID, "take": true }))
            .send()
            .await
            .with_context(|| format!("acquiring lease at {lease_url}"))?;
        if !lease_resp.status().is_success() && lease_resp.status() != StatusCode::NOT_FOUND {
            let status = lease_resp.status();
            let text = lease_resp.text().await.unwrap_or_default();
            bail!("POST /api/project-leases/{pancake_project_id} returned {status}: {text}");
        }

        let project_url = format!("{base}/api/projects/{pancake_project_id}");
        let expected_revision = match self
            .apply_auth(self.http.get(&project_url))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => resp
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| {
                    v.get("revision")
                        .or_else(|| v.get("meta").and_then(|m| m.get("revision")))
                        .and_then(Value::as_u64)
                })
                .unwrap_or(0),
            _ => 0,
        };

        let process_dirty = overrides
            .settings
            .as_ref()
            .map(|m| Value::Object(m.clone()))
            .unwrap_or_else(|| json!({}));
        let printer_val = overrides
            .printer
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| Value::String(s.to_string()))
            .unwrap_or(Value::Null);
        let process_val = overrides
            .process
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| Value::String(s.to_string()))
            .unwrap_or(Value::Null);

        let saved_at = now_ms();
        let operation_id = format!("ocad-{short_sha}-{saved_at}");
        let payload = json!({
            "operationId": operation_id,
            "expectedRevision": expected_revision,
            "record": {
                "meta": {
                    "id": pancake_project_id,
                    "name": project_name,
                    "objects": 1,
                    "savedAt": saved_at,
                },
                "doc": {
                    "objects": [
                        {
                            "id": 1,
                            "name": format!("{project_name}.{ext}"),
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
                        asset_key.clone(): format!("{project_name}.{ext}"),
                    },
                }
            }
        });

        let put_resp = self
            .apply_auth(self.http.put(&project_url))
            .header("x-orca-session", SLICER_SESSION_ID)
            .json(&payload)
            .send()
            .await
            .with_context(|| format!("updating project at {project_url}"))?;
        if !put_resp.status().is_success() {
            let status = put_resp.status();
            let text = put_resp.text().await.unwrap_or_default();
            bail!("PUT /api/projects/{pancake_project_id} returned {status}: {text}");
        }

        Ok(())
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

    let result = match state
        .pancake
        .upload_and_sync_project(
            &project,
            project_name,
            existing_pancake_id,
            &bytes,
            ext,
            &sha256,
            triangles,
            &overrides,
        )
        .await
    {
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
            .upload_and_sync_project(
                "my-proj",
                "My Proj",
                None,
                bytes,
                "stl",
                &sha,
                42,
                &overrides,
            )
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
            .upload_and_sync_project(
                "my-proj",
                "My Proj",
                None,
                bytes,
                "stl",
                &sha,
                12,
                &SliceOverrides::default(),
            )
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
}
