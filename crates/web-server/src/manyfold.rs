use anyhow::{anyhow, bail, Context, Result};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use reqwest::header::{ACCEPT, CONTENT_TYPE, LOCATION};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path as StdPath;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tokio::sync::Mutex as AsyncMutex;

use crate::config::AppConfig;
use crate::engine::EngineClient;
use crate::events::{EventHub, ServerEvent};
use crate::workspace::{ProjectSummary, WorkspaceStore};
use crate::AppState;

const TOKEN_REFRESH_MARGIN: Duration = Duration::from_secs(60);
const DEFAULT_TOKEN_TTL_SECS: u64 = 3600;
const DEBOUNCE_MS: u64 = 3500;
const TUS_VERSION: &str = "1.0.0";
const MANYFOLD_ACCEPT: &str = "application/vnd.manyfold.v0+json";
const SYNCABLE_EXTENSIONS: &[&str] = &["ocad", "ml", "scad", "stl", "step", "stp", "3mf"];

#[derive(Debug, Deserialize)]
pub struct ListModelsQuery {
    pub q: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct OpenModelRequest {
    pub manyfold_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManyfoldModel {
    pub id: String,
    pub name: String,
    pub slug: Option<String>,
    pub updated_at: Option<String>,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListModelsResponse {
    pub models: Vec<ManyfoldModel>,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: Option<u64>,
}

struct CachedToken {
    access_token: String,
    expires_at: Instant,
}

struct ManyfoldConfig {
    base_url: String,
    client_id: String,
    client_secret: String,
    ocad_mime: String,
}

struct ManyfoldInner {
    config: Option<ManyfoldConfig>,
    client: reqwest::Client,
    token: AsyncMutex<Option<CachedToken>>,
    generations: StdMutex<HashMap<String, u64>>,
    stl_generations: StdMutex<HashMap<String, u64>>,
    workspace: Arc<WorkspaceStore>,
    events: EventHub,
    engine: Arc<EngineClient>,
}

pub struct ManyfoldSync {
    inner: Arc<ManyfoldInner>,
}

impl ManyfoldSync {
    pub fn new(
        config: &AppConfig,
        workspace: Arc<WorkspaceStore>,
        events: EventHub,
        engine: Arc<EngineClient>,
    ) -> Self {
        let base_url = config
            .manyfold_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_end_matches('/').to_string());
        let client_id = config
            .manyfold_client_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let client_secret = config
            .manyfold_client_secret
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let mf_config = match (base_url, client_id, client_secret) {
            (Some(base_url), Some(client_id), Some(client_secret)) => Some(ManyfoldConfig {
                base_url,
                client_id,
                client_secret,
                ocad_mime: config.manyfold_ocad_mime.clone(),
            }),
            _ => None,
        };

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            inner: Arc::new(ManyfoldInner {
                config: mf_config,
                client,
                token: AsyncMutex::new(None),
                generations: StdMutex::new(HashMap::new()),
                stl_generations: StdMutex::new(HashMap::new()),
                workspace,
                events,
                engine,
            }),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.inner.config.is_some()
    }

    pub fn schedule_push(&self, project_id: String, immediate: bool) {
        if !self.is_configured() {
            return;
        }
        let gen = {
            let Ok(mut map) = self.inner.generations.lock() else {
                return;
            };
            let entry = map.entry(project_id.clone()).or_insert(0);
            *entry = entry.wrapping_add(1);
            *entry
        };
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move {
            if !immediate {
                tokio::time::sleep(Duration::from_millis(DEBOUNCE_MS)).await;
            }
            let still_latest = inner
                .generations
                .lock()
                .ok()
                .and_then(|map| map.get(&project_id).copied())
                == Some(gen);
            if !still_latest {
                return;
            }
            if let Err(err) = inner.push_project(&project_id).await {
                eprintln!("manyfold background push failed for {project_id}: {err:#}");
            }
        });
    }

    pub async fn list_models(&self, q: Option<&str>) -> Result<Vec<ManyfoldModel>> {
        self.inner.list_models(q).await
    }

    pub async fn open_model(&self, manyfold_id: &str) -> Result<ProjectSummary> {
        self.inner.open_model(manyfold_id).await
    }

    pub async fn pull_project(&self, project_id: &str) -> Result<ProjectSummary> {
        self.inner.pull_project(project_id).await
    }

    pub async fn push_project(&self, project_id: &str) -> Result<ProjectSummary> {
        self.inner.push_project(project_id).await
    }
}

impl ManyfoldInner {
    fn require_config(&self) -> Result<&ManyfoldConfig> {
        self.config
            .as_ref()
            .ok_or_else(|| anyhow!("Manyfold sync is not configured"))
    }

    async fn get_token(&self) -> Result<String> {
        let cfg = self.require_config()?;
        let mut guard = self.token.lock().await;
        if let Some(cached) = guard.as_ref() {
            if Instant::now() + TOKEN_REFRESH_MARGIN < cached.expires_at {
                return Ok(cached.access_token.clone());
            }
        }
        let url = format!("{}/oauth/token", cfg.base_url);
        let resp = self
            .client
            .post(&url)
            .json(&json!({
                "grant_type": "client_credentials",
                "client_id": cfg.client_id,
                "client_secret": cfg.client_secret,
                "scope": "read write upload",
            }))
            .send()
            .await
            .with_context(|| format!("requesting Manyfold token from {url}"))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            bail!("Manyfold token request failed ({status}): {body}");
        }
        let parsed: TokenResponse = resp
            .json()
            .await
            .context("parsing Manyfold token response")?;
        let ttl = parsed.expires_in.unwrap_or(DEFAULT_TOKEN_TTL_SECS);
        let access_token = parsed.access_token;
        *guard = Some(CachedToken {
            access_token: access_token.clone(),
            expires_at: Instant::now() + Duration::from_secs(ttl),
        });
        Ok(access_token)
    }

    async fn list_models(&self, q: Option<&str>) -> Result<Vec<ManyfoldModel>> {
        let cfg = self.require_config()?;
        let token = self.get_token().await?;
        let url = match q.map(str::trim).filter(|s| !s.is_empty()) {
            Some(query) => format!("{}/models?q={}", cfg.base_url, encode_path_segment(query)),
            None => format!("{}/models", cfg.base_url),
        };
        let req = self
            .client
            .get(&url)
            .bearer_auth(&token)
            .header(ACCEPT, MANYFOLD_ACCEPT);
        let resp = req
            .send()
            .await
            .with_context(|| format!("listing Manyfold models from {url}"))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            bail!("Manyfold list models failed ({status}): {body}");
        }
        let payload: Value = resp
            .json()
            .await
            .context("parsing Manyfold models response")?;
        Ok(parse_models_list(&payload))
    }

    async fn fetch_model(&self, token: &str, manyfold_id: &str) -> Result<ManyfoldModel> {
        let cfg = self.require_config()?;
        let url = format!(
            "{}/models/{}",
            cfg.base_url,
            encode_path_segment(manyfold_id)
        );
        let resp = self
            .client
            .get(&url)
            .bearer_auth(token)
            .header(ACCEPT, MANYFOLD_ACCEPT)
            .send()
            .await
            .with_context(|| format!("fetching Manyfold model {manyfold_id}"))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            bail!("Manyfold get model failed ({status}): {body}");
        }
        let payload: Value = resp
            .json()
            .await
            .context("parsing Manyfold model response")?;
        let mut model =
            parse_model(&payload).ok_or_else(|| anyhow!("invalid Manyfold model payload"))?;
        if model.files.is_empty() {
            model.files = self
                .fetch_has_part_filenames(token, manyfold_id, &payload)
                .await;
        }
        Ok(model)
    }

    async fn fetch_has_part_filenames(
        &self,
        token: &str,
        manyfold_id: &str,
        payload: &Value,
    ) -> Vec<String> {
        let Some(cfg) = self.config.as_ref() else {
            return Vec::new();
        };
        let Some(parts) = payload.get("hasPart").and_then(Value::as_array) else {
            return Vec::new();
        };
        let encoded_model_id = encode_path_segment(manyfold_id);
        let mut out = Vec::new();
        for part in parts {
            let Some(at_id) = part.get("@id").and_then(Value::as_str) else {
                continue;
            };
            if !at_id.contains("/model_files/") {
                continue;
            }
            let Some(file_id) = trailing_path_segment(at_id) else {
                continue;
            };
            let url = format!(
                "{}/models/{}/model_files/{}",
                cfg.base_url,
                encoded_model_id,
                encode_path_segment(file_id)
            );
            let Ok(resp) = self
                .client
                .get(&url)
                .bearer_auth(token)
                .header(ACCEPT, MANYFOLD_ACCEPT)
                .send()
                .await
            else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let Ok(file_payload) = resp.json::<Value>().await else {
                continue;
            };
            if let Some(name) = extract_filename_from_file_payload(&file_payload) {
                if !out.contains(&name) {
                    out.push(name);
                }
            }
        }
        out
    }

    async fn pull_model_files(
        &self,
        token: &str,
        project_id: &str,
        manyfold_id: &str,
        filenames: &[String],
    ) -> Result<()> {
        let cfg = self.require_config()?;
        let encoded_id = encode_path_segment(manyfold_id);
        for filename in filenames {
            let url = format!(
                "{}/models/{encoded_id}/raw/{}",
                cfg.base_url,
                encode_rel_path(filename)
            );
            let resp = self
                .client
                .get(&url)
                .bearer_auth(token)
                .send()
                .await
                .with_context(|| format!("downloading {filename} from Manyfold"))?;
            let status = resp.status();
            if !status.is_success() {
                let body = resp.text().await.unwrap_or_default();
                bail!("Manyfold download failed for {filename} ({status}): {body}");
            }
            let bytes = resp
                .bytes()
                .await
                .with_context(|| format!("reading response bytes for {filename}"))?;
            let (clean, mtime_ms, _) = self.workspace.write_file(project_id, filename, &bytes)?;
            self.events.send(ServerEvent::FileChanged {
                project: project_id.to_string(),
                path: clean,
                mtime_ms,
            });
        }
        Ok(())
    }

    async fn open_model(&self, manyfold_id: &str) -> Result<ProjectSummary> {
        let trimmed = manyfold_id.trim();
        if trimmed.is_empty() {
            bail!("manyfold_id cannot be empty");
        }
        let token = self.get_token().await?;
        let model = self.fetch_model(&token, trimmed).await?;
        let project = self.workspace.ensure_project_for_manyfold(
            &model.id,
            &model.name,
            model.slug.as_deref(),
        )?;
        self.events.send(ServerEvent::Sync {
            project: project.id.clone(),
            status: "syncing".to_string(),
            message: None,
        });
        if let Err(err) = self
            .pull_model_files(&token, &project.id, &model.id, &model.files)
            .await
        {
            let msg = format!("{err:#}");
            let _ = self
                .workspace
                .set_sync_status(&project.id, "error", Some(msg.clone()));
            self.events.send(ServerEvent::Sync {
                project: project.id.clone(),
                status: "error".to_string(),
                message: Some(msg),
            });
            return Err(err);
        }
        let _ = self.workspace.set_sync_status(&project.id, "synced", None);
        self.events.send(ServerEvent::Sync {
            project: project.id.clone(),
            status: "synced".to_string(),
            message: None,
        });
        self.workspace
            .get_project(&project.id)?
            .ok_or_else(|| anyhow!("project disappeared after pull: {}", project.id))
    }

    async fn pull_project(&self, project_id: &str) -> Result<ProjectSummary> {
        let project = self
            .workspace
            .get_project(project_id)?
            .ok_or_else(|| anyhow!("project not found: {project_id}"))?;
        let manyfold_id = project
            .manyfold_id
            .clone()
            .ok_or_else(|| anyhow!("project {project_id} is not linked to Manyfold"))?;
        let _ = self.workspace.set_sync_status(project_id, "syncing", None);
        self.events.send(ServerEvent::Sync {
            project: project_id.to_string(),
            status: "syncing".to_string(),
            message: None,
        });
        let result = async {
            let token = self.get_token().await?;
            let model = self.fetch_model(&token, &manyfold_id).await?;
            self.pull_model_files(&token, project_id, &manyfold_id, &model.files)
                .await
        }
        .await;
        match result {
            Ok(()) => {
                let _ = self.workspace.set_sync_status(project_id, "synced", None);
                self.events.send(ServerEvent::Sync {
                    project: project_id.to_string(),
                    status: "synced".to_string(),
                    message: None,
                });
                self.workspace
                    .get_project(project_id)?
                    .ok_or_else(|| anyhow!("project disappeared after pull: {project_id}"))
            }
            Err(err) => {
                let msg = format!("{err:#}");
                let _ = self
                    .workspace
                    .set_sync_status(project_id, "error", Some(msg.clone()));
                self.events.send(ServerEvent::Sync {
                    project: project_id.to_string(),
                    status: "error".to_string(),
                    message: Some(msg),
                });
                Err(err)
            }
        }
    }

    async fn tus_upload(
        &self,
        token: &str,
        filename: &str,
        mime_type: &str,
        bytes: &[u8],
    ) -> Result<String> {
        let cfg = self.require_config()?;
        let url = format!("{}/upload", cfg.base_url);
        let metadata = format!(
            "filename {},filetype {}",
            base64_encode(filename.as_bytes()),
            base64_encode(mime_type.as_bytes())
        );
        let resp = self
            .client
            .post(&url)
            .bearer_auth(token)
            .header("Tus-Resumable", TUS_VERSION)
            .header("Upload-Length", bytes.len().to_string())
            .header("Upload-Metadata", metadata)
            .send()
            .await
            .with_context(|| format!("initiating tus upload for {filename}"))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            bail!("tus upload init failed for {filename} ({status}): {body}");
        }
        let location = resp
            .headers()
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| anyhow!("tus upload init response missing Location header"))?
            .to_string();
        let upload_url = resolve_location_url(&cfg.base_url, &location);
        let patch_resp = self
            .client
            .patch(&upload_url)
            .bearer_auth(token)
            .header("Tus-Resumable", TUS_VERSION)
            .header("Upload-Offset", "0")
            .header(CONTENT_TYPE, "application/offset+octet-stream")
            .body(bytes.to_vec())
            .send()
            .await
            .with_context(|| format!("uploading bytes via tus for {filename}"))?;
        let patch_status = patch_resp.status();
        if !patch_status.is_success() {
            let body = patch_resp.text().await.unwrap_or_default();
            bail!("tus upload PATCH failed for {filename} ({patch_status}): {body}");
        }
        extract_upload_id(&upload_url)
            .ok_or_else(|| anyhow!("could not extract upload id from Location: {location}"))
    }

    async fn upload_remote_file(
        &self,
        token: &str,
        encoded_id: &str,
        rel: &str,
        mime: &str,
        bytes: Vec<u8>,
    ) -> Result<()> {
        let cfg = self.require_config()?;
        let file_id = self.tus_upload(token, rel, mime, &bytes).await?;
        let url = format!("{}/models/{encoded_id}/model_files", cfg.base_url);
        let resp = self
            .client
            .post(&url)
            .bearer_auth(token)
            .header(ACCEPT, MANYFOLD_ACCEPT)
            .header(CONTENT_TYPE, MANYFOLD_ACCEPT)
            .json(&json!({
                "files": [
                    {
                        "id": file_id,
                        "name": rel,
                    }
                ]
            }))
            .send()
            .await
            .with_context(|| format!("uploading {rel} to Manyfold model"))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            bail!("Manyfold model_files POST failed for {rel} ({status}): {body}");
        }
        Ok(())
    }

    fn is_latest_stl_generation(&self, project_id: &str, gen: u64) -> bool {
        self.stl_generations
            .lock()
            .ok()
            .and_then(|map| map.get(project_id).copied())
            == Some(gen)
    }

    fn schedule_stl_exports(
        self: &Arc<Self>,
        project_id: String,
        manyfold_id: String,
        targets: Vec<(String, String)>,
    ) {
        if targets.is_empty() || self.config.is_none() {
            return;
        }
        let gen = {
            let Ok(mut map) = self.stl_generations.lock() else {
                return;
            };
            let entry = map.entry(project_id.clone()).or_insert(0);
            *entry = entry.wrapping_add(1);
            *entry
        };
        let inner = Arc::clone(self);
        tokio::spawn(async move {
            if let Err(err) = inner
                .export_and_upload_stls(&project_id, &manyfold_id, targets, gen)
                .await
            {
                eprintln!("manyfold background stl sync failed for {project_id}: {err:#}");
            }
        });
    }

    async fn export_and_upload_stls(
        &self,
        project_id: &str,
        manyfold_id: &str,
        targets: Vec<(String, String)>,
        gen: u64,
    ) -> Result<()> {
        let cfg = self.require_config()?;
        if !self.is_latest_stl_generation(project_id, gen) {
            return Ok(());
        }
        let _ = cfg;
        let project_dir = self.workspace.project_dir(project_id)?;
        let encoded_id = encode_path_segment(manyfold_id);
        let token = self.get_token().await?;

        for (ocad_rel, stl_rel) in targets {
            if !self.is_latest_stl_generation(project_id, gen) {
                return Ok(());
            }
            let path = match self.workspace.resolve_project_file(project_id, &ocad_rel) {
                Ok(p) => p,
                Err(err) => {
                    eprintln!(
                        "manyfold background stl export failed for {project_id}/{ocad_rel}: {err:#}"
                    );
                    continue;
                }
            };
            let source = match std::fs::read_to_string(&path) {
                Ok(s) => s,
                Err(err) => {
                    eprintln!(
                        "manyfold background stl export failed reading {project_id}/{ocad_rel}: {err:#}"
                    );
                    continue;
                }
            };
            let file_dir = path.parent().map(StdPath::to_path_buf);
            let bytes = match crate::render::export_stl_bytes_for_file(
                Arc::clone(&self.engine),
                source,
                "ocad".to_string(),
                file_dir,
                Some(project_dir.clone()),
            )
            .await
            {
                Ok(b) => b,
                Err(err) => {
                    eprintln!(
                        "manyfold background stl export failed for {project_id}/{ocad_rel}: {err:#}"
                    );
                    continue;
                }
            };
            if !self.is_latest_stl_generation(project_id, gen) {
                return Ok(());
            }
            if let Err(err) = self
                .upload_remote_file(&token, &encoded_id, &stl_rel, "model/stl", bytes)
                .await
            {
                eprintln!(
                    "manyfold background stl upload failed for {project_id}/{stl_rel}: {err:#}"
                );
                continue;
            }
        }
        Ok(())
    }

    async fn push_project(self: &Arc<Self>, project_id: &str) -> Result<ProjectSummary> {
        let cfg = self.require_config()?;
        let project = self
            .workspace
            .get_project(project_id)?
            .ok_or_else(|| anyhow!("project not found: {project_id}"))?;
        let _ = self.workspace.set_sync_status(project_id, "syncing", None);
        self.events.send(ServerEvent::Sync {
            project: project_id.to_string(),
            status: "syncing".to_string(),
            message: None,
        });

        let result = self.push_project_inner(cfg, &project).await;
        match result {
            Ok((manyfold_id, stl_targets)) => {
                let _ = self.workspace.set_sync_status(project_id, "synced", None);
                self.events.send(ServerEvent::Sync {
                    project: project_id.to_string(),
                    status: "synced".to_string(),
                    message: None,
                });
                self.schedule_stl_exports(project_id.to_string(), manyfold_id, stl_targets);
                self.workspace
                    .get_project(project_id)?
                    .ok_or_else(|| anyhow!("project disappeared after push: {project_id}"))
            }
            Err(err) => {
                let msg = format!("{err:#}");
                let _ = self
                    .workspace
                    .set_sync_status(project_id, "error", Some(msg.clone()));
                self.events.send(ServerEvent::Sync {
                    project: project_id.to_string(),
                    status: "error".to_string(),
                    message: Some(msg),
                });
                Err(err)
            }
        }
    }

    async fn push_project_inner(
        &self,
        cfg: &ManyfoldConfig,
        project: &ProjectSummary,
    ) -> Result<(String, Vec<(String, String)>)> {
        let token = self.get_token().await?;
        let all_files = self.workspace.list_project_files(&project.id)?;
        let mut local_files = Vec::new();
        for rel in all_files {
            if is_syncable_file(&rel) {
                let path = self.workspace.resolve_project_file(&project.id, &rel)?;
                if path.is_file() {
                    let bytes = std::fs::read(&path)
                        .with_context(|| format!("reading local file {rel}"))?;
                    let mime = mime_for_path(&rel, &cfg.ocad_mime);
                    local_files.push((rel, mime, bytes));
                }
            }
        }
        let stl_targets = collect_stl_export_targets(&local_files);

        let manyfold_id = if let Some(manyfold_id) = project.manyfold_id.as_deref() {
            let encoded_id = encode_path_segment(manyfold_id);

            for (rel, mime, bytes) in local_files {
                self.upload_remote_file(&token, &encoded_id, &rel, mime, bytes)
                    .await?;
            }
            manyfold_id.to_string()
        } else {
            let mut uploaded_files = Vec::with_capacity(local_files.len());
            for (rel, mime, bytes) in local_files {
                let file_id = self.tus_upload(&token, &rel, mime, &bytes).await?;
                uploaded_files.push(json!({
                    "id": file_id,
                    "name": rel,
                }));
            }
            let url = format!("{}/models", cfg.base_url);
            let resp = self
                .client
                .post(&url)
                .bearer_auth(&token)
                .header(ACCEPT, MANYFOLD_ACCEPT)
                .header(CONTENT_TYPE, MANYFOLD_ACCEPT)
                .json(&json!({
                    "name": project.name,
                    "files": uploaded_files,
                }))
                .send()
                .await
                .with_context(|| format!("creating Manyfold model for {}", project.id))?;
            let status = resp.status();
            if !status.is_success() {
                let body = resp.text().await.unwrap_or_default();
                bail!("Manyfold create model failed ({status}): {body}");
            }
            let location_id = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .and_then(trailing_path_segment)
                .map(str::to_string);
            let created_id = if let Some(id) = location_id {
                id
            } else {
                let body_bytes = resp
                    .bytes()
                    .await
                    .context("reading created Manyfold model response")?;
                if body_bytes.is_empty() {
                    bail!("Manyfold create model response missing Location header and body");
                }
                let payload: Value = serde_json::from_slice(&body_bytes)
                    .context("parsing created Manyfold model response")?;
                extract_model_id(&payload)
                    .ok_or_else(|| anyhow!("Manyfold create model response missing id"))?
            };
            self.workspace.set_manyfold_id(&project.id, &created_id)?;
            created_id
        };

        Ok((manyfold_id, stl_targets))
    }
}

pub fn mime_for_path<'a>(path: &str, ocad_mime: &'a str) -> &'a str {
    let ext = StdPath::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("ocad") | Some("ml") => ocad_mime,
        Some("scad") => "application/x-openscad",
        Some("stl") => "model/stl",
        Some("step") | Some("stp") => "model/step",
        Some("3mf") => "model/3mf",
        _ => "application/octet-stream",
    }
}

fn is_syncable_file(rel: &str) -> bool {
    if rel.split('/').any(|seg| seg.starts_with('.')) {
        return false;
    }
    let Some(ext) = StdPath::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
    else {
        return false;
    };
    SYNCABLE_EXTENSIONS.contains(&ext.as_str())
}

fn is_ocad_file(rel: &str) -> bool {
    let ext = StdPath::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    matches!(ext.as_deref(), Some("ocad") | Some("ml"))
}

fn stl_rel_path_for(rel: &str) -> String {
    let p = StdPath::new(rel).with_extension("stl");
    p.to_string_lossy().replace('\\', "/")
}

fn collect_stl_export_targets(local_files: &[(String, &str, Vec<u8>)]) -> Vec<(String, String)> {
    let local_stls: HashSet<String> = local_files
        .iter()
        .filter(|(rel, _, _)| {
            StdPath::new(rel)
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("stl"))
                .unwrap_or(false)
        })
        .map(|(rel, _, _)| rel.to_ascii_lowercase())
        .collect();
    local_files
        .iter()
        .filter(|(rel, _, _)| is_ocad_file(rel))
        .filter_map(|(rel, _, _)| {
            let stl_rel = stl_rel_path_for(rel);
            if local_stls.contains(&stl_rel.to_ascii_lowercase()) {
                None
            } else {
                Some((rel.clone(), stl_rel))
            }
        })
        .collect()
}

fn parse_models_list(value: &Value) -> Vec<ManyfoldModel> {
    let items = if let Some(arr) = value.as_array() {
        arr
    } else if let Some(arr) = value.get("member").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = value.get("models").and_then(Value::as_array) {
        arr
    } else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let mut model = parse_model(item)?;
            if model.files.is_empty() {
                model.files = extract_has_part_entries(item);
            }
            Some(model)
        })
        .collect()
}

fn parse_model(value: &Value) -> Option<ManyfoldModel> {
    let id = extract_model_id(value)?;
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| id.clone());
    let slug = value
        .get("slug")
        .and_then(Value::as_str)
        .map(str::to_string);
    let updated_at = value
        .get("updated_at")
        .or_else(|| value.get("updatedAt"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let files = extract_model_files(value);
    Some(ManyfoldModel {
        id,
        name,
        slug,
        updated_at,
        files,
    })
}

fn extract_model_id(value: &Value) -> Option<String> {
    if let Some(id) = value.get("public_id").and_then(Value::as_str) {
        if !id.trim().is_empty() {
            return Some(id.to_string());
        }
    }
    if let Some(at_id) = value.get("@id").and_then(Value::as_str) {
        if let Some(last) = trailing_path_segment(at_id) {
            return Some(last.to_string());
        }
    }
    if let Some(id) = value.get("id").and_then(Value::as_str) {
        if !id.trim().is_empty() {
            return Some(id.to_string());
        }
    }
    if let Some(id) = value.get("id").and_then(Value::as_u64) {
        return Some(id.to_string());
    }
    None
}

fn extract_filename_from_file_payload(value: &Value) -> Option<String> {
    if let Some(content_url) = value.get("contentUrl").and_then(Value::as_str) {
        let stripped = content_url
            .split('?')
            .next()
            .unwrap_or(content_url)
            .split('#')
            .next()
            .unwrap_or(content_url);
        if let Some(pos) = stripped.find("/raw/") {
            let rel = &stripped[pos + 5..];
            if !rel.is_empty() {
                return Some(rel.to_string());
            }
        }
        if let Some(last) = trailing_path_segment(stripped) {
            if !last.is_empty() {
                return Some(last.to_string());
            }
        }
    }
    value
        .get("filename")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn extract_model_files(value: &Value) -> Vec<String> {
    let arr = value
        .get("model_files")
        .or_else(|| value.get("modelFiles"))
        .or_else(|| value.get("files"))
        .and_then(Value::as_array);
    let Some(arr) = arr else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        if let Some(s) = item.as_str() {
            if !s.is_empty() {
                out.push(s.to_string());
            }
        } else if let Some(name) = item
            .get("filename")
            .or_else(|| item.get("name"))
            .and_then(Value::as_str)
        {
            if !name.is_empty() {
                out.push(name.to_string());
            }
        } else if let Some(at_id) = item.get("@id").and_then(Value::as_str) {
            if let Some(last) = trailing_path_segment(at_id) {
                out.push(last.to_string());
            }
        }
    }
    out
}

fn extract_has_part_entries(value: &Value) -> Vec<String> {
    let Some(arr) = value.get("hasPart").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        if let Some(s) = item.as_str() {
            if !s.is_empty() {
                out.push(s.to_string());
            }
        } else if let Some(name) = extract_filename_from_file_payload(item) {
            out.push(name);
        } else if let Some(name) = item.get("name").and_then(Value::as_str) {
            if !name.is_empty() {
                out.push(name.to_string());
            }
        } else if let Some(at_id) = item.get("@id").and_then(Value::as_str) {
            if let Some(last) = trailing_path_segment(at_id) {
                out.push(last.to_string());
            }
        }
    }
    out
}

fn trailing_path_segment(s: &str) -> Option<&str> {
    let without_query = s.split('?').next().unwrap_or(s);
    without_query
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|seg| !seg.is_empty())
}

fn extract_upload_id(upload_url: &str) -> Option<String> {
    trailing_path_segment(upload_url).map(str::to_string)
}

fn resolve_location_url(base_url: &str, location: &str) -> String {
    if let (Some(base_rest), Some(loc_rest)) = (
        base_url.strip_prefix("http://"),
        location.strip_prefix("https://"),
    ) {
        let base_auth = base_rest.split('/').next().unwrap_or(base_rest);
        let loc_auth = loc_rest.split('/').next().unwrap_or(loc_rest);
        if base_auth == loc_auth {
            return format!("http://{loc_rest}");
        }
    }
    if location.starts_with("http://") || location.starts_with("https://") {
        return location.to_string();
    }
    if location.starts_with('/') {
        if let Some(scheme_end) = base_url.find("://") {
            let after_scheme = &base_url[scheme_end + 3..];
            let authority_end = after_scheme
                .find('/')
                .map(|i| scheme_end + 3 + i)
                .unwrap_or(base_url.len());
            let origin = &base_url[..authority_end];
            return format!("{origin}{location}");
        }
    }
    format!("{}/{}", base_url.trim_end_matches('/'), location.trim_start_matches('/'))
}

fn encode_rel_path(path: &str) -> String {
    path.split('/')
        .map(encode_path_segment)
        .collect::<Vec<_>>()
        .join("/")
}

fn encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        let unreserved = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(hex_upper(byte >> 4));
            out.push(hex_upper(byte & 0x0f));
        }
    }
    out
}

fn hex_upper(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        10..=15 => (b'A' + (nibble - 10)) as char,
        _ => '0',
    }
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = if chunk.len() > 1 { chunk[1] } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] } else { 0 };
        let triple = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn unconfigured_response() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "error": "Manyfold sync is not configured" })),
    )
        .into_response()
}

pub async fn list_models_handler(
    State(state): State<AppState>,
    Query(q): Query<ListModelsQuery>,
) -> Response {
    if !state.manyfold.is_configured() {
        return unconfigured_response();
    }
    match state.manyfold.list_models(q.q.as_deref()).await {
        Ok(models) => (StatusCode::OK, Json(ListModelsResponse { models })).into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("{err:#}") })),
        )
            .into_response(),
    }
}

pub async fn open_model_handler(
    State(state): State<AppState>,
    Json(body): Json<OpenModelRequest>,
) -> Response {
    if !state.manyfold.is_configured() {
        return unconfigured_response();
    }
    match state.manyfold.open_model(&body.manyfold_id).await {
        Ok(project) => (StatusCode::OK, Json(project)).into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("{err:#}") })),
        )
            .into_response(),
    }
}

pub async fn pull_handler(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> Response {
    if !state.manyfold.is_configured() {
        return unconfigured_response();
    }
    match state.workspace.get_project(&project) {
        Ok(Some(p)) if p.manyfold_id.is_none() => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "project is not linked to Manyfold" })),
            )
                .into_response();
        }
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "project not found" })),
            )
                .into_response();
        }
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("{err:#}") })),
            )
                .into_response();
        }
        Ok(Some(_)) => {}
    }
    match state.manyfold.pull_project(&project).await {
        Ok(summary) => (StatusCode::OK, Json(summary)).into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("{err:#}") })),
        )
            .into_response(),
    }
}

pub async fn push_handler(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> Response {
    if !state.manyfold.is_configured() {
        return unconfigured_response();
    }
    match state.workspace.get_project(&project) {
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "project not found" })),
            )
                .into_response();
        }
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("{err:#}") })),
            )
                .into_response();
        }
        Ok(Some(_)) => {}
    }
    match state.manyfold.push_project(&project).await {
        Ok(summary) => (StatusCode::OK, Json(summary)).into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("{err:#}") })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Bytes;
    use axum::extract::State as MockState;
    use axum::http::HeaderMap;
    use axum::routing::{get, patch, post};
    use axum::Router;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    use crate::chat::ChatManager;
    use crate::engine::EngineClient;
    use crate::pancake::PancakeClient;

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ocad-manyfold-test-{}-{}-{id}",
            std::process::id(),
            label
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_config(base: &StdPath, manyfold_url: Option<String>) -> AppConfig {
        let configured = manyfold_url.is_some();
        AppConfig {
            listen: "127.0.0.1:0".to_string(),
            workspace_dir: base.join("workspace"),
            data_dir: base.join("data"),
            static_dir: base.join("static"),
            engine: base.join("engine"),
            lib: base.join("lib"),
            mcp: base.join("mcp"),
            auth_token: None,
            pancake_url: None,
            pancake_token: None,
            bambuddy_url: None,
            manyfold_url,
            manyfold_client_id: configured.then(|| "test-client".to_string()),
            manyfold_client_secret: configured.then(|| "test-secret".to_string()),
            manyfold_ocad_mime: "text/x-ocad".to_string(),
            claude_bin: None,
        }
    }

    fn make_app_state(cfg: &AppConfig) -> AppState {
        let workspace = Arc::new(
            WorkspaceStore::new(
                cfg.workspace_dir.clone(),
                cfg.projects_store_path(),
                cfg.index_path(),
                cfg.chat_sessions_path(),
            )
            .unwrap(),
        );
        let events = EventHub::new();
        let engine = Arc::new(EngineClient::new(cfg.engine.clone(), cfg.lib.clone()));
        let manyfold = Arc::new(ManyfoldSync::new(
            cfg,
            Arc::clone(&workspace),
            events.clone(),
            Arc::clone(&engine),
        ));
        let chat = Arc::new(ChatManager::new(cfg.clone()));
        let pancake = Arc::new(PancakeClient::new(cfg));
        AppState {
            config: Arc::new(cfg.clone()),
            engine,
            workspace,
            events,
            chat,
            pancake,
            manyfold,
        }
    }

    #[derive(Default)]
    struct MockServerState {
        token_requests: usize,
        models: HashMap<String, (String, HashMap<String, (String, Vec<u8>)>)>,
        tus_uploads: HashMap<String, (String, Vec<u8>)>,
        last_put_content_type: Option<String>,
        created_model_file_ids: Vec<String>,
        accept_headers: Vec<(String, Option<String>)>,
    }

    fn record_accept(s: &mut MockServerState, endpoint: &str, headers: &HeaderMap) {
        let value = headers
            .get(ACCEPT)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        s.accept_headers.push((endpoint.to_string(), value));
    }

    async fn mock_token(MockState(state): MockState<Arc<Mutex<MockServerState>>>) -> Response {
        let mut s = state.lock().unwrap();
        s.token_requests += 1;
        (
            StatusCode::OK,
            Json(json!({
                "access_token": format!("tok-{}", s.token_requests),
                "token_type": "Bearer",
                "expires_in": 3600,
            })),
        )
            .into_response()
    }

    async fn mock_list_models(
        MockState(state): MockState<Arc<Mutex<MockServerState>>>,
        headers: HeaderMap,
    ) -> Response {
        let mut s = state.lock().unwrap();
        record_accept(&mut s, "GET /models", &headers);
        let member: Vec<Value> = s
            .models
            .iter()
            .map(|(id, (name, files))| {
                let model_files: Vec<Value> = files
                    .keys()
                    .map(|f| json!({ "filename": f }))
                    .collect();
                json!({
                    "@id": format!("/models/{id}"),
                    "public_id": id,
                    "name": name,
                    "slug": name.to_lowercase().replace(' ', "-"),
                    "model_files": model_files,
                })
            })
            .collect();
        (StatusCode::OK, Json(json!({ "member": member }))).into_response()
    }

    async fn mock_get_model(
        MockState(state): MockState<Arc<Mutex<MockServerState>>>,
        Path(id): Path<String>,
        headers: HeaderMap,
    ) -> Response {
        let mut s = state.lock().unwrap();
        record_accept(&mut s, "GET /models/{id}", &headers);
        let Some((name, files)) = s.models.get(&id) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let model_files: Vec<Value> = files.keys().map(|f| json!({ "filename": f })).collect();
        (
            StatusCode::OK,
            Json(json!({
                "@id": format!("/models/{id}"),
                "public_id": id,
                "name": name,
                "slug": name.to_lowercase().replace(' ', "-"),
                "model_files": model_files,
            })),
        )
            .into_response()
    }

    async fn mock_get_raw(
        MockState(state): MockState<Arc<Mutex<MockServerState>>>,
        Path((id, filename)): Path<(String, String)>,
    ) -> Response {
        let s = state.lock().unwrap();
        let Some((_, files)) = s.models.get(&id) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let Some((mime, bytes)) = files.get(&filename) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        (
            StatusCode::OK,
            [(CONTENT_TYPE, mime.clone())],
            bytes.clone(),
        )
            .into_response()
    }

    async fn mock_put_raw(
        MockState(state): MockState<Arc<Mutex<MockServerState>>>,
        Path((id, filename)): Path<(String, String)>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Response {
        let mut s = state.lock().unwrap();
        let content_type = headers
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        s.last_put_content_type = Some(content_type.clone());
        let Some((_, files)) = s.models.get_mut(&id) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        files.insert(filename, (content_type, body.to_vec()));
        StatusCode::NO_CONTENT.into_response()
    }

    async fn mock_tus_create(
        MockState(state): MockState<Arc<Mutex<MockServerState>>>,
        headers: HeaderMap,
    ) -> Response {
        if headers.get("Tus-Resumable").and_then(|v| v.to_str().ok()) != Some("1.0.0") {
            return StatusCode::PRECONDITION_FAILED.into_response();
        }
        let mut s = state.lock().unwrap();
        let id = format!("up-{}", s.tus_uploads.len() + 1);
        let meta = headers
            .get("Upload-Metadata")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        s.tus_uploads.insert(id.clone(), (meta, Vec::new()));
        (
            StatusCode::CREATED,
            [(LOCATION, format!("/upload/{id}"))],
        )
            .into_response()
    }

    async fn mock_tus_patch(
        MockState(state): MockState<Arc<Mutex<MockServerState>>>,
        Path(id): Path<String>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Response {
        if headers.get("Tus-Resumable").and_then(|v| v.to_str().ok()) != Some("1.0.0") {
            return StatusCode::PRECONDITION_FAILED.into_response();
        }
        let mut s = state.lock().unwrap();
        let Some((_, data)) = s.tus_uploads.get_mut(&id) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        data.extend_from_slice(&body);
        (
            StatusCode::NO_CONTENT,
            [("Upload-Offset", data.len().to_string())],
        )
            .into_response()
    }

    async fn mock_create_model(
        MockState(state): MockState<Arc<Mutex<MockServerState>>>,
        headers: HeaderMap,
        Json(body): Json<Value>,
    ) -> Response {
        let mut s = state.lock().unwrap();
        record_accept(&mut s, "POST /models", &headers);
        let name = body
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("unnamed")
            .to_string();
        let file_ids: Vec<String> = body
            .get("files")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.get("id").and_then(Value::as_str).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        s.created_model_file_ids = file_ids.clone();
        let id = "created-1".to_string();
        let mut files = HashMap::new();
        for fid in file_ids {
            if let Some((_, bytes)) = s.tus_uploads.get(&fid) {
                files.insert(fid, ("application/octet-stream".to_string(), bytes.clone()));
            }
        }
        s.models.insert(id.clone(), (name.clone(), files));
        (
            StatusCode::CREATED,
            [(LOCATION, format!("/models/{id}"))],
        )
            .into_response()
    }

    async fn mock_add_model_file(
        MockState(state): MockState<Arc<Mutex<MockServerState>>>,
        Path(id): Path<String>,
        headers: HeaderMap,
        Json(body): Json<Value>,
    ) -> Response {
        let mut s = state.lock().unwrap();
        record_accept(&mut s, "POST /models/{id}/model_files", &headers);
        let content_type = headers
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        if content_type != MANYFOLD_ACCEPT {
            return StatusCode::BAD_REQUEST.into_response();
        }
        let Some(entries) = body.get("files").and_then(Value::as_array) else {
            return StatusCode::UNPROCESSABLE_ENTITY.into_response();
        };
        let mut staged = Vec::new();
        for entry in entries {
            let Some(fid) = entry.get("id").and_then(Value::as_str) else {
                return StatusCode::UNPROCESSABLE_ENTITY.into_response();
            };
            let Some(name) = entry.get("name").and_then(Value::as_str) else {
                return StatusCode::UNPROCESSABLE_ENTITY.into_response();
            };
            let bytes = s
                .tus_uploads
                .get(fid)
                .map(|(_, b)| b.clone())
                .unwrap_or_default();
            staged.push((name.to_string(), bytes));
        }
        let Some((_, files)) = s.models.get_mut(&id) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        for (name, bytes) in staged {
            files.insert(name, ("application/octet-stream".to_string(), bytes));
        }
        StatusCode::CREATED.into_response()
    }

    async fn spawn_mock_server(state: Arc<Mutex<MockServerState>>) -> String {
        let app = Router::new()
            .route("/oauth/token", post(mock_token))
            .route("/models", get(mock_list_models).post(mock_create_model))
            .route("/models/{id}", get(mock_get_model))
            .route(
                "/models/{id}/raw/{filename}",
                get(mock_get_raw).put(mock_put_raw),
            )
            .route("/models/{id}/model_files", post(mock_add_model_file))
            .route("/upload", post(mock_tus_create))
            .route("/upload/{id}", patch(mock_tus_patch))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn token_acquisition_and_caching() {
        let mock = Arc::new(Mutex::new(MockServerState::default()));
        let url = spawn_mock_server(Arc::clone(&mock)).await;
        let dir = temp_dir("token");
        let cfg = make_config(&dir, Some(url));
        let state = make_app_state(&cfg);

        let _ = state.manyfold.list_models(None).await.unwrap();
        let _ = state.manyfold.list_models(Some("gear")).await.unwrap();
        let s = mock.lock().unwrap();
        assert_eq!(s.token_requests, 1);
        assert_eq!(
            s.accept_headers,
            vec![
                (
                    "GET /models".to_string(),
                    Some(MANYFOLD_ACCEPT.to_string()),
                ),
                (
                    "GET /models".to_string(),
                    Some(MANYFOLD_ACCEPT.to_string()),
                ),
            ]
        );
        drop(s);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn pull_on_open_downloads_files() {
        let mut init = MockServerState::default();
        let mut files = HashMap::new();
        files.insert(
            "main.ocad".to_string(),
            ("text/x-ocad".to_string(), b"cube ()".to_vec()),
        );
        init.models
            .insert("mf-42".to_string(), ("Test Bracket".to_string(), files));
        let mock = Arc::new(Mutex::new(init));
        let url = spawn_mock_server(Arc::clone(&mock)).await;
        let dir = temp_dir("pull");
        let cfg = make_config(&dir, Some(url));
        let state = make_app_state(&cfg);

        let project = state.manyfold.open_model("mf-42").await.unwrap();
        assert_eq!(project.manyfold_id.as_deref(), Some("mf-42"));
        assert_eq!(project.sync_status, "synced");
        assert!(project.files.contains(&"main.ocad".to_string()));
        let (_, contents, _) = state.workspace.read_file(&project.id, "main.ocad").unwrap();
        assert_eq!(contents, "cube ()");
        assert_eq!(
            mock.lock().unwrap().accept_headers,
            vec![(
                "GET /models/{id}".to_string(),
                Some(MANYFOLD_ACCEPT.to_string()),
            )]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn push_unlinked_project_uses_tus_and_create_model() {
        let mock = Arc::new(Mutex::new(MockServerState::default()));
        let url = spawn_mock_server(Arc::clone(&mock)).await;
        let dir = temp_dir("push-unlinked");
        let cfg = make_config(&dir, Some(url));
        let state = make_app_state(&cfg);

        let project = state
            .workspace
            .create_project("New Box", Some("main.ocad"), Some("ocad"))
            .unwrap();
        state
            .workspace
            .write_file(&project.id, "main.ocad", b"cube ~size:(v 10. 10. 10.) ()")
            .unwrap();

        let pushed = state.manyfold.push_project(&project.id).await.unwrap();
        assert_eq!(pushed.manyfold_id.as_deref(), Some("created-1"));
        assert_eq!(pushed.sync_status, "synced");
        let s = mock.lock().unwrap();
        assert_eq!(s.created_model_file_ids, vec!["up-1".to_string()]);
        let (meta, bytes) = s.tus_uploads.get("up-1").unwrap();
        assert!(meta.contains(&base64_encode(b"main.ocad")));
        assert!(meta.contains(&base64_encode(b"text/x-ocad")));
        assert_eq!(bytes, b"cube ~size:(v 10. 10. 10.) ()");
        assert_eq!(
            s.accept_headers,
            vec![(
                "POST /models".to_string(),
                Some(MANYFOLD_ACCEPT.to_string()),
            )]
        );

        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn push_linked_project_replaces_existing_file_via_model_files_api() {
        let mut init = MockServerState::default();
        let mut files = HashMap::new();
        files.insert(
            "main.ocad".to_string(),
            ("text/x-ocad".to_string(), b"old".to_vec()),
        );
        init.models
            .insert("mf-99".to_string(), ("Linked Part".to_string(), files));
        let mock = Arc::new(Mutex::new(init));
        let url = spawn_mock_server(Arc::clone(&mock)).await;
        let dir = temp_dir("push-linked");
        let cfg = make_config(&dir, Some(url));
        let state = make_app_state(&cfg);

        let project = state
            .workspace
            .ensure_project_for_manyfold("mf-99", "Linked Part", None)
            .unwrap();
        state
            .workspace
            .write_file(&project.id, "main.ocad", b"updated model")
            .unwrap();

        let pushed = state.manyfold.push_project(&project.id).await.unwrap();
        assert_eq!(pushed.sync_status, "synced");
        let s = mock.lock().unwrap();
        assert_eq!(s.last_put_content_type, None);
        let (meta, tus_bytes) = s.tus_uploads.get("up-1").unwrap();
        assert!(meta.contains(&base64_encode(b"main.ocad")));
        assert!(meta.contains(&base64_encode(b"text/x-ocad")));
        assert_eq!(tus_bytes, b"updated model");
        let (_, stored) = s.models.get("mf-99").unwrap().1.get("main.ocad").unwrap();
        assert_eq!(stored, b"updated model");
        assert_eq!(
            s.accept_headers,
            vec![(
                "POST /models/{id}/model_files".to_string(),
                Some(MANYFOLD_ACCEPT.to_string()),
            )]
        );

        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn push_linked_project_attaches_new_file_with_accept_header() {
        let mut init = MockServerState::default();
        init.models
            .insert("mf-100".to_string(), ("Linked New".to_string(), HashMap::new()));
        let mock = Arc::new(Mutex::new(init));
        let url = spawn_mock_server(Arc::clone(&mock)).await;
        let dir = temp_dir("push-linked-new-file");
        let cfg = make_config(&dir, Some(url));
        let state = make_app_state(&cfg);

        let project = state
            .workspace
            .ensure_project_for_manyfold("mf-100", "Linked New", None)
            .unwrap();
        state
            .workspace
            .write_file(&project.id, "extra.ocad", b"sphere ()")
            .unwrap();

        let pushed = state.manyfold.push_project(&project.id).await.unwrap();
        assert_eq!(pushed.sync_status, "synced");
        let s = mock.lock().unwrap();
        assert_eq!(
            s.accept_headers,
            vec![(
                "POST /models/{id}/model_files".to_string(),
                Some(MANYFOLD_ACCEPT.to_string()),
            )]
        );
        let (_, stored) = s.models.get("mf-100").unwrap().1.get("extra.ocad").unwrap();
        assert_eq!(stored, b"sphere ()");

        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn unconfigured_returns_503_and_schedule_push_is_noop() {
        let dir = temp_dir("unconfigured");
        let cfg = make_config(&dir, None);
        let state = make_app_state(&cfg);

        assert!(!state.manyfold.is_configured());
        state.manyfold.schedule_push("demo".to_string(), true);

        let resp = list_models_handler(State(state.clone()), Query(ListModelsQuery { q: None })).await;
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

        let resp = open_model_handler(
            State(state.clone()),
            Json(OpenModelRequest {
                manyfold_id: "x".to_string(),
            }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

        let resp = pull_handler(State(state.clone()), Path("demo".to_string())).await;
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

        let resp = push_handler(State(state), Path("demo".to_string())).await;
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn collect_stl_export_targets_maps_ocad_and_ml_and_skips_local_stl() {
        let local_files = vec![
            ("main.ocad".to_string(), "text/x-ocad", Vec::new()),
            ("sub/part.ml".to_string(), "text/x-ocad", Vec::new()),
            ("manual.ocad".to_string(), "text/x-ocad", Vec::new()),
            ("manual.STL".to_string(), "model/stl", Vec::new()),
            ("shape.scad".to_string(), "application/x-openscad", Vec::new()),
        ];
        assert_eq!(
            collect_stl_export_targets(&local_files),
            vec![
                ("main.ocad".to_string(), "main.stl".to_string()),
                ("sub/part.ml".to_string(), "sub/part.stl".to_string()),
            ]
        );
    }

    #[test]
    fn parse_models_list_counts_has_part_without_breaking_parse_model() {
        let item = json!({
            "@id": "/models/mf-1",
            "public_id": "mf-1",
            "name": "grinder-holder",
            "slug": "grinder-holder",
            "hasPart": [
                { "@id": "/models/mf-1/model_files/101" },
                { "@id": "/models/mf-1/model_files/102", "contentUrl": "/models/mf-1/raw/grinder-holder.ml" }
            ]
        });
        let single = parse_model(&item).unwrap();
        assert!(single.files.is_empty());

        let listed = parse_models_list(&json!({ "member": [item] }));
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].files, vec!["101", "grinder-holder.ml"]);
    }
}
