use anyhow::{anyhow, bail, Context, Result};
use axum::body::Bytes;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kernel_host::geometry::{Op, Tree};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::events::{EventHub, ServerEvent};
use crate::AppState;

const STARTER_OCAD: &str = "cube ~size:(v 20. 20. 20.) ()\n";
const STARTER_SCAD: &str = "cube([20, 20, 20]);\n";
const SELF_WRITE_TTL_MS: u64 = 3000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    pub files: Vec<String>,
    pub manyfold_id: Option<String>,
    pub pancake_project_id: Option<String>,
    pub sync_status: String,
    pub sync_error: Option<String>,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredProject {
    pub id: String,
    pub name: String,
    pub manyfold_id: Option<String>,
    pub pancake_project_id: Option<String>,
    pub sync_status: String,
    pub sync_error: Option<String>,
    pub updated_at_ms: u64,
}

impl StoredProject {
    fn to_summary(&self, files: Vec<String>) -> ProjectSummary {
        ProjectSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            files,
            manyfold_id: self.manyfold_id.clone(),
            pancake_project_id: self.pancake_project_id.clone(),
            sync_status: self.sync_status.clone(),
            sync_error: self.sync_error.clone(),
            updated_at_ms: self.updated_at_ms,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ProjectsFile {
    #[serde(default)]
    projects: BTreeMap<String, StoredProject>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct IndexFile {
    projects: Vec<IndexEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct IndexEntry {
    path: String,
    name: Option<String>,
    language: Option<String>,
    open: bool,
    active: bool,
    is_edited: bool,
    is_scratch: bool,
    recent: bool,
    session_id: Option<String>,
}

struct WorkspaceInner {
    projects: BTreeMap<String, StoredProject>,
    self_writes: HashMap<(String, String), (u64, u64)>,
    seen_mtimes: HashMap<(String, String), u64>,
}

pub struct WorkspaceStore {
    root: PathBuf,
    projects_file: PathBuf,
    index_file: PathBuf,
    chat_sessions_file: PathBuf,
    inner: Mutex<WorkspaceInner>,
}

impl WorkspaceStore {
    pub fn new(
        root: PathBuf,
        projects_file: PathBuf,
        index_file: PathBuf,
        chat_sessions_file: PathBuf,
    ) -> Result<Self> {
        std::fs::create_dir_all(&root)
            .with_context(|| format!("creating workspace dir {}", root.display()))?;
        if let Some(parent) = projects_file.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating state dir {}", parent.display()))?;
        }
        let projects = load_projects_file(&projects_file).projects;
        let canonical_root = std::fs::canonicalize(&root).unwrap_or(root);
        let store = Self {
            root: canonical_root,
            projects_file,
            index_file,
            chat_sessions_file,
            inner: Mutex::new(WorkspaceInner {
                projects,
                self_writes: HashMap::new(),
                seen_mtimes: HashMap::new(),
            }),
        };
        let _ = store.rebuild_index();
        Ok(store)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn project_dir(&self, project_id: &str) -> Result<PathBuf> {
        validate_segment(project_id)?;
        let candidate = self.root.join(project_id);
        let joined = ensure_within(&self.root, &candidate, true)?;
        Ok(joined)
    }

    pub fn resolve_project_file(&self, project_id: &str, rel_path: &str) -> Result<PathBuf> {
        let proj_dir = self.project_dir(project_id)?;
        let clean = normalize_rel_path(rel_path)?;
        let candidate = proj_dir.join(&clean);
        ensure_within(&proj_dir, &candidate, false)
    }

    pub fn list_projects(&self) -> Result<Vec<ProjectSummary>> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| anyhow!("workspace lock poisoned"))?;
        let mut disk_ids = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&self.root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                        if !name.starts_with('.') && validate_segment(name).is_ok() {
                            disk_ids.push(name.to_string());
                        }
                    }
                }
            }
        }
        disk_ids.sort();
        let mut changed = false;
        for id in disk_ids {
            if !inner.projects.contains_key(&id) {
                let now = now_ms();
                inner.projects.insert(
                    id.clone(),
                    StoredProject {
                        id: id.clone(),
                        name: id,
                        manyfold_id: None,
                        pancake_project_id: None,
                        sync_status: "idle".to_string(),
                        sync_error: None,
                        updated_at_ms: now,
                    },
                );
                changed = true;
            }
        }
        if changed {
            let _ = save_projects_file(&self.projects_file, &inner.projects);
        }
        let mut summaries = Vec::with_capacity(inner.projects.len());
        for stored in inner.projects.values() {
            let dir = self.root.join(&stored.id);
            let files = if dir.is_dir() {
                list_files_recursive(&dir)
            } else {
                Vec::new()
            };
            summaries.push(stored.to_summary(files));
        }
        summaries.sort_by(|a, b| b.updated_at_ms.cmp(&a.updated_at_ms).then(a.id.cmp(&b.id)));
        Ok(summaries)
    }

    pub fn get_project(&self, project_id: &str) -> Result<Option<ProjectSummary>> {
        validate_segment(project_id)?;
        let inner = self
            .inner
            .lock()
            .map_err(|_| anyhow!("workspace lock poisoned"))?;
        let Some(stored) = inner.projects.get(project_id) else {
            return Ok(None);
        };
        let dir = self.root.join(&stored.id);
        let files = if dir.is_dir() {
            list_files_recursive(&dir)
        } else {
            Vec::new()
        };
        Ok(Some(stored.to_summary(files)))
    }

    pub fn create_project(
        &self,
        name: &str,
        initial_file: Option<&str>,
        language: Option<&str>,
    ) -> Result<ProjectSummary> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            bail!("project name cannot be empty");
        }
        let base_slug = slugify(trimmed);
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| anyhow!("workspace lock poisoned"))?;
        let mut slug = base_slug.clone();
        let mut n = 2u32;
        while inner.projects.contains_key(&slug) || self.root.join(&slug).exists() {
            slug = format!("{base_slug}-{n}");
            n += 1;
        }
        let dir = self.root.join(&slug);
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("creating project dir {}", dir.display()))?;

        let lang = language.unwrap_or("ocad").trim().to_ascii_lowercase();
        let is_scad = lang == "openscad" || lang == "scad";
        let default_file = if is_scad { "main.scad" } else { "main.ml" };
        let rel = normalize_rel_path(initial_file.unwrap_or(default_file))?;
        let starter_path = ensure_within(&dir, &dir.join(&rel), false)?;
        if let Some(parent) = starter_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let starter = if is_scad || rel.ends_with(".scad") {
            STARTER_SCAD
        } else {
            STARTER_OCAD
        };
        atomic_write(&starter_path, starter.as_bytes())?;
        let mtime = file_mtime_ms(&starter_path);
        let now = now_ms();
        inner
            .self_writes
            .insert((slug.clone(), rel.clone()), (mtime, now));
        inner.seen_mtimes.insert((slug.clone(), rel.clone()), mtime);

        let stored = StoredProject {
            id: slug.clone(),
            name: trimmed.to_string(),
            manyfold_id: None,
            pancake_project_id: None,
            sync_status: "idle".to_string(),
            sync_error: None,
            updated_at_ms: now,
        };
        inner.projects.insert(slug.clone(), stored.clone());
        save_projects_file(&self.projects_file, &inner.projects)?;
        drop(inner);
        let _ = self.rebuild_index();

        Ok(stored.to_summary(vec![rel]))
    }

    pub fn delete_project(&self, project_id: &str) -> Result<bool> {
        validate_segment(project_id)?;
        let dir = self.root.join(project_id);
        let existed_dir = dir.exists();
        if existed_dir {
            let safe = ensure_within(&self.root, &dir, true)?;
            std::fs::remove_dir_all(&safe)
                .with_context(|| format!("removing project dir {}", safe.display()))?;
        }
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| anyhow!("workspace lock poisoned"))?;
        let existed_meta = inner.projects.remove(project_id).is_some();
        inner.self_writes.retain(|(p, _), _| p != project_id);
        inner.seen_mtimes.retain(|(p, _), _| p != project_id);
        save_projects_file(&self.projects_file, &inner.projects)?;
        drop(inner);
        let _ = self.rebuild_index();
        Ok(existed_dir || existed_meta)
    }

    pub fn read_file(&self, project_id: &str, rel_path: &str) -> Result<(String, String, u64)> {
        let clean = normalize_rel_path(rel_path)?;
        let full = self.resolve_project_file(project_id, &clean)?;
        if !full.is_file() {
            bail!("file not found: {clean}");
        }
        let contents = std::fs::read_to_string(&full)
            .with_context(|| format!("reading {}", full.display()))?;
        let mtime = file_mtime_ms(&full);
        Ok((clean, contents, mtime))
    }

    pub fn write_file(
        &self,
        project_id: &str,
        rel_path: &str,
        contents: &[u8],
    ) -> Result<(String, u64, String)> {
        let clean = normalize_rel_path(rel_path)?;
        let proj_dir = self.project_dir(project_id)?;
        if !proj_dir.is_dir() {
            bail!("project not found: {project_id}");
        }
        let full = ensure_within(&proj_dir, &proj_dir.join(&clean), false)?;
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        atomic_write(&full, contents)?;
        let mtime = file_mtime_ms(&full);
        let now = now_ms();
        let sync_status = {
            let mut inner = self
                .inner
                .lock()
                .map_err(|_| anyhow!("workspace lock poisoned"))?;
            inner
                .self_writes
                .insert((project_id.to_string(), clean.clone()), (mtime, now));
            inner
                .seen_mtimes
                .insert((project_id.to_string(), clean.clone()), mtime);
            let status = if let Some(entry) = inner.projects.get_mut(project_id) {
                entry.updated_at_ms = now;
                entry.sync_status.clone()
            } else {
                inner.projects.insert(
                    project_id.to_string(),
                    StoredProject {
                        id: project_id.to_string(),
                        name: project_id.to_string(),
                        manyfold_id: None,
                        pancake_project_id: None,
                        sync_status: "idle".to_string(),
                        sync_error: None,
                        updated_at_ms: now,
                    },
                );
                "idle".to_string()
            };
            let _ = save_projects_file(&self.projects_file, &inner.projects);
            status
        };
        let _ = self.rebuild_index();
        Ok((clean, mtime, sync_status))
    }

    pub fn delete_file(&self, project_id: &str, rel_path: &str) -> Result<bool> {
        let clean = normalize_rel_path(rel_path)?;
        let full = self.resolve_project_file(project_id, &clean)?;
        if !full.exists() {
            return Ok(false);
        }
        std::fs::remove_file(&full).with_context(|| format!("deleting {}", full.display()))?;
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| anyhow!("workspace lock poisoned"))?;
        inner
            .self_writes
            .remove(&(project_id.to_string(), clean.clone()));
        inner.seen_mtimes.remove(&(project_id.to_string(), clean));
        if let Some(entry) = inner.projects.get_mut(project_id) {
            entry.updated_at_ms = now_ms();
        }
        let _ = save_projects_file(&self.projects_file, &inner.projects);
        drop(inner);
        let _ = self.rebuild_index();
        Ok(true)
    }

    pub fn rename_file(&self, project_id: &str, from: &str, to: &str) -> Result<(String, String)> {
        let from_clean = normalize_rel_path(from)?;
        let to_clean = normalize_rel_path(to)?;
        let proj_dir = self.project_dir(project_id)?;
        let from_full = ensure_within(&proj_dir, &proj_dir.join(&from_clean), false)?;
        let to_full = ensure_within(&proj_dir, &proj_dir.join(&to_clean), false)?;
        if !from_full.exists() {
            bail!("source file not found: {from_clean}");
        }
        if let Some(parent) = to_full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(&from_full, &to_full)
            .with_context(|| format!("renaming {from_clean} to {to_clean}"))?;
        let mtime = file_mtime_ms(&to_full);
        let now = now_ms();
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| anyhow!("workspace lock poisoned"))?;
        inner
            .self_writes
            .remove(&(project_id.to_string(), from_clean.clone()));
        inner
            .seen_mtimes
            .remove(&(project_id.to_string(), from_clean.clone()));
        inner
            .self_writes
            .insert((project_id.to_string(), to_clean.clone()), (mtime, now));
        inner
            .seen_mtimes
            .insert((project_id.to_string(), to_clean.clone()), mtime);
        if let Some(entry) = inner.projects.get_mut(project_id) {
            entry.updated_at_ms = now;
        }
        let _ = save_projects_file(&self.projects_file, &inner.projects);
        drop(inner);
        let _ = self.rebuild_index();
        Ok((from_clean, to_clean))
    }

    pub fn rebuild_index(&self) -> Result<()> {
        let projects_snapshot = {
            let inner = self
                .inner
                .lock()
                .map_err(|_| anyhow!("workspace lock poisoned"))?;
            inner.projects.values().cloned().collect::<Vec<_>>()
        };
        let sessions = load_chat_sessions_map(&self.chat_sessions_file);
        let mut entries = Vec::new();
        for proj in projects_snapshot {
            let dir = self.root.join(&proj.id);
            if !dir.is_dir() {
                continue;
            }
            let session_id = sessions.get(&proj.id).cloned();
            for rel in list_files_recursive(&dir) {
                let lower = rel.to_ascii_lowercase();
                let language = if lower.ends_with(".scad") {
                    Some("openscad".to_string())
                } else if lower.ends_with(".ml") || lower.ends_with(".ocad") {
                    Some("ocad".to_string())
                } else {
                    continue;
                };
                entries.push(IndexEntry {
                    path: dir.join(&rel).to_string_lossy().into_owned(),
                    name: Some(format!("{}/{}", proj.name, rel)),
                    language,
                    open: true,
                    active: false,
                    is_edited: false,
                    is_scratch: false,
                    recent: true,
                    session_id: session_id.clone(),
                });
            }
        }
        if let Some(parent) = self.index_file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let data = serde_json::to_vec_pretty(&IndexFile { projects: entries })?;
        atomic_write(&self.index_file, &data)?;
        Ok(())
    }

    pub fn scan_changes(&self, events: &EventHub) {
        let now = now_ms();
        let mut project_ids = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&self.root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                        if !name.starts_with('.') && validate_segment(name).is_ok() {
                            project_ids.push(name.to_string());
                        }
                    }
                }
            }
        }

        let mut current = HashMap::new();
        for proj in project_ids {
            let dir = self.root.join(&proj);
            for rel in list_files_recursive(&dir) {
                let full = dir.join(&rel);
                current.insert((proj.clone(), rel), file_mtime_ms(&full));
            }
        }

        let mut changed_events = Vec::new();
        let mut inner = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        inner
            .self_writes
            .retain(|_, (_, recorded_at)| now.saturating_sub(*recorded_at) <= SELF_WRITE_TTL_MS);

        let is_initial = inner.seen_mtimes.is_empty();
        for (key, mtime) in &current {
            let prev = inner.seen_mtimes.get(key).copied();
            if prev != Some(*mtime) && !is_initial {
                let is_self = inner
                    .self_writes
                    .get(key)
                    .is_some_and(|(w_mtime, _)| *w_mtime == *mtime);
                if !is_self {
                    changed_events.push(ServerEvent::FileChanged {
                        project: key.0.clone(),
                        path: key.1.clone(),
                        mtime_ms: *mtime,
                    });
                }
            }
        }
        let current_keys: HashSet<_> = current.keys().cloned().collect();
        inner.seen_mtimes = current;
        inner.self_writes.retain(|k, _| current_keys.contains(k));
        drop(inner);

        for ev in changed_events {
            events.send(ev);
        }
    }

    pub fn set_pancake_project_id(&self, project_id: &str, pancake_project_id: &str) -> Result<()> {
        validate_segment(project_id)?;
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| anyhow!("workspace lock poisoned"))?;
        let now = now_ms();
        if let Some(entry) = inner.projects.get_mut(project_id) {
            entry.pancake_project_id = Some(pancake_project_id.to_string());
            entry.updated_at_ms = now;
        } else {
            inner.projects.insert(
                project_id.to_string(),
                StoredProject {
                    id: project_id.to_string(),
                    name: project_id.to_string(),
                    manyfold_id: None,
                    pancake_project_id: Some(pancake_project_id.to_string()),
                    sync_status: "idle".to_string(),
                    sync_error: None,
                    updated_at_ms: now,
                },
            );
        }
        save_projects_file(&self.projects_file, &inner.projects)?;
        Ok(())
    }

    pub fn set_manyfold_id(&self, project_id: &str, manyfold_id: &str) -> Result<()> {
        validate_segment(project_id)?;
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| anyhow!("workspace lock poisoned"))?;
        let now = now_ms();
        if let Some(entry) = inner.projects.get_mut(project_id) {
            entry.manyfold_id = Some(manyfold_id.to_string());
            entry.updated_at_ms = now;
        } else {
            inner.projects.insert(
                project_id.to_string(),
                StoredProject {
                    id: project_id.to_string(),
                    name: project_id.to_string(),
                    manyfold_id: Some(manyfold_id.to_string()),
                    pancake_project_id: None,
                    sync_status: "idle".to_string(),
                    sync_error: None,
                    updated_at_ms: now,
                },
            );
        }
        save_projects_file(&self.projects_file, &inner.projects)?;
        Ok(())
    }

    pub fn set_sync_status(
        &self,
        project_id: &str,
        status: &str,
        error: Option<String>,
    ) -> Result<()> {
        validate_segment(project_id)?;
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| anyhow!("workspace lock poisoned"))?;
        if let Some(entry) = inner.projects.get_mut(project_id) {
            entry.sync_status = status.to_string();
            entry.sync_error = error;
            save_projects_file(&self.projects_file, &inner.projects)?;
        }
        Ok(())
    }

    pub fn ensure_project_for_manyfold(
        &self,
        manyfold_id: &str,
        name: &str,
        slug_hint: Option<&str>,
    ) -> Result<ProjectSummary> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| anyhow!("workspace lock poisoned"))?;
        if let Some(existing) = inner
            .projects
            .values()
            .find(|p| p.manyfold_id.as_deref() == Some(manyfold_id))
            .cloned()
        {
            let dir = self.root.join(&existing.id);
            let files = if dir.is_dir() {
                list_files_recursive(&dir)
            } else {
                std::fs::create_dir_all(&dir)?;
                Vec::new()
            };
            return Ok(existing.to_summary(files));
        }
        let base_slug = slugify(slug_hint.unwrap_or(name));
        let mut slug = base_slug.clone();
        let mut n = 2u32;
        while inner.projects.contains_key(&slug) || self.root.join(&slug).exists() {
            slug = format!("{base_slug}-{n}");
            n += 1;
        }
        let dir = self.root.join(&slug);
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("creating project dir {}", dir.display()))?;
        let now = now_ms();
        let stored = StoredProject {
            id: slug.clone(),
            name: if name.trim().is_empty() {
                slug.clone()
            } else {
                name.trim().to_string()
            },
            manyfold_id: Some(manyfold_id.to_string()),
            pancake_project_id: None,
            sync_status: "syncing".to_string(),
            sync_error: None,
            updated_at_ms: now,
        };
        inner.projects.insert(slug.clone(), stored.clone());
        save_projects_file(&self.projects_file, &inner.projects)?;
        drop(inner);
        let _ = self.rebuild_index();
        Ok(stored.to_summary(Vec::new()))
    }

    pub fn list_project_files(&self, project_id: &str) -> Result<Vec<String>> {
        let dir = self.project_dir(project_id)?;
        if !dir.is_dir() {
            bail!("project not found: {project_id}");
        }
        Ok(list_files_recursive(&dir))
    }
}

pub fn spawn_watcher(workspace: Arc<WorkspaceStore>, events: EventHub) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(750));
        loop {
            interval.tick().await;
            let ws = Arc::clone(&workspace);
            let ev = events.clone();
            let _ = tokio::task::spawn_blocking(move || {
                ws.scan_changes(&ev);
            })
            .await;
        }
    });
}

pub fn rewrite_step_imports(tree: &mut Tree, file_dir: &Path, project_dir: &Path) -> Result<()> {
    let canonical_project =
        std::fs::canonicalize(project_dir).unwrap_or_else(|_| project_dir.to_path_buf());
    for op in tree.nodes.values_mut() {
        if let Op::StepImport { path } = op {
            let raw = Path::new(path.as_str());
            if raw.is_absolute() {
                bail!("STEP import path must be relative: {}", path);
            }
            for comp in raw.components() {
                if matches!(comp, Component::RootDir | Component::Prefix(_)) {
                    bail!("STEP import path must be relative: {}", path);
                }
            }
            let joined = file_dir.join(raw);
            let resolved = ensure_within(&canonical_project, &joined, false)
                .with_context(|| format!("STEP import escapes project directory: {}", path))?;
            *path = resolved.to_string_lossy().into_owned();
        }
    }
    Ok(())
}

pub fn validate_segment(seg: &str) -> Result<()> {
    if seg.is_empty() || seg == "." || seg == ".." {
        bail!("invalid path segment: {seg:?}");
    }
    if seg.contains('/') || seg.contains('\\') || seg.contains('\0') {
        bail!("invalid path segment: {seg:?}");
    }
    Ok(())
}

pub fn normalize_rel_path(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("empty file path");
    }
    if trimmed.contains('\0') {
        bail!("invalid null byte in path");
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        bail!("path traversal rejected: {raw:?}");
    }
    let path = Path::new(trimmed);
    let mut parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(os) => {
                let s = os
                    .to_str()
                    .ok_or_else(|| anyhow!("non-utf8 path component"))?;
                if s.is_empty() {
                    continue;
                }
                parts.push(s.to_string());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("path traversal rejected: {raw:?}");
            }
        }
    }
    if parts.is_empty() {
        bail!("empty file path");
    }
    Ok(parts.join("/"))
}

fn ensure_within(root: &Path, candidate: &Path, must_not_escape_missing: bool) -> Result<PathBuf> {
    let canonical_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    if candidate.exists() || std::fs::symlink_metadata(candidate).is_ok() {
        let canonical = std::fs::canonicalize(candidate)
            .with_context(|| format!("resolving {}", candidate.display()))?;
        if !canonical.starts_with(&canonical_root) {
            bail!("path escapes workspace root: {}", candidate.display());
        }
        return Ok(canonical);
    }
    if must_not_escape_missing {
        let rel = candidate
            .strip_prefix(root)
            .or_else(|_| candidate.strip_prefix(&canonical_root))
            .map_err(|_| anyhow!("path escapes workspace root: {}", candidate.display()))?;
        for comp in rel.components() {
            if !matches!(comp, Component::Normal(_)) {
                bail!("path escapes workspace root: {}", candidate.display());
            }
        }
        return Ok(canonical_root.join(rel));
    }
    let mut ancestor = candidate.to_path_buf();
    let mut tail = Vec::new();
    while !ancestor.exists() {
        let Some(name) = ancestor.file_name().map(PathBuf::from) else {
            bail!("path escapes workspace root: {}", candidate.display());
        };
        tail.push(name);
        if !ancestor.pop() {
            bail!("path escapes workspace root: {}", candidate.display());
        }
    }
    let canonical_ancestor = std::fs::canonicalize(&ancestor)?;
    if !canonical_ancestor.starts_with(&canonical_root) {
        bail!("path escapes workspace root: {}", candidate.display());
    }
    let mut out = canonical_ancestor;
    for part in tail.into_iter().rev() {
        out.push(part);
    }
    Ok(out)
}

fn list_files_recursive(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    walk_dir(dir, dir, &mut out);
    out.sort();
    out
}

fn walk_dir(root: &Path, current: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(current) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            walk_dir(root, &path, out);
        } else if path.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                let rel_str = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push(rel_str);
            }
        }
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("tmp");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = parent.join(format!(".{file_name}.{}.{nanos}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes).with_context(|| format!("writing temp {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("renaming to {}", path.display()))?;
    Ok(())
}

pub fn file_mtime_ms(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_end_matches('-');
    if trimmed.is_empty() {
        "project".to_string()
    } else {
        trimmed.to_string()
    }
}

fn load_projects_file(path: &Path) -> ProjectsFile {
    let Ok(data) = std::fs::read_to_string(path) else {
        return ProjectsFile::default();
    };
    serde_json::from_str(&data).unwrap_or_default()
}

fn save_projects_file(path: &Path, projects: &BTreeMap<String, StoredProject>) -> Result<()> {
    let data = serde_json::to_vec_pretty(&ProjectsFile {
        projects: projects.clone(),
    })?;
    atomic_write(path, &data)
}

fn load_chat_sessions_map(path: &Path) -> HashMap<String, String> {
    let Ok(data) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    serde_json::from_str(&data).unwrap_or_default()
}

#[derive(Debug, Deserialize)]
pub struct CreateProjectRequest {
    pub name: String,
    pub initial_file: Option<String>,
    pub language: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct WriteFileRequest {
    pub contents: String,
    #[serde(default)]
    pub sync_now: bool,
}

#[derive(Debug, Deserialize)]
pub struct UploadQuery {
    pub filename: String,
}

#[derive(Debug, Deserialize)]
pub struct RenameFileRequest {
    pub from: String,
    pub to: String,
}

pub async fn list_projects_handler(State(state): State<AppState>) -> Response {
    match state.workspace.list_projects() {
        Ok(projects) => (StatusCode::OK, Json(json!({ "projects": projects }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("{e:#}") })),
        )
            .into_response(),
    }
}

pub async fn create_project_handler(
    State(state): State<AppState>,
    Json(body): Json<CreateProjectRequest>,
) -> Response {
    match state.workspace.create_project(
        &body.name,
        body.initial_file.as_deref(),
        body.language.as_deref(),
    ) {
        Ok(summary) => (StatusCode::CREATED, Json(summary)).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("{e:#}") })),
        )
            .into_response(),
    }
}

pub async fn delete_project_handler(
    State(state): State<AppState>,
    AxumPath(project): AxumPath<String>,
) -> Response {
    match state.workspace.delete_project(&project) {
        Ok(true) => (StatusCode::OK, Json(json!({ "ok": true }))).into_response(),
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "project not found" })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("{e:#}") })),
        )
            .into_response(),
    }
}

pub async fn read_file_handler(
    State(state): State<AppState>,
    AxumPath((project, path)): AxumPath<(String, String)>,
) -> Response {
    match state.workspace.read_file(&project, &path) {
        Ok((clean, contents, mtime_ms)) => (
            StatusCode::OK,
            Json(json!({ "path": clean, "contents": contents, "mtime_ms": mtime_ms })),
        )
            .into_response(),
        Err(e) => {
            let msg = format!("{e:#}");
            let status = if msg.contains("not found") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({ "error": msg }))).into_response()
        }
    }
}

pub async fn write_file_handler(
    State(state): State<AppState>,
    AxumPath((project, path)): AxumPath<(String, String)>,
    Json(body): Json<WriteFileRequest>,
) -> Response {
    match state
        .workspace
        .write_file(&project, &path, body.contents.as_bytes())
    {
        Ok((_clean, mtime_ms, sync_status)) => {
            state.manyfold.schedule_push(project, body.sync_now);
            (
                StatusCode::OK,
                Json(json!({ "mtime_ms": mtime_ms, "sync_status": sync_status })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("{e:#}") })),
        )
            .into_response(),
    }
}

pub async fn upload_file_handler(
    State(state): State<AppState>,
    AxumPath(project): AxumPath<String>,
    Query(query): Query<UploadQuery>,
    body: Bytes,
) -> Response {
    let bytes_len = body.len();
    match state.workspace.write_file(&project, &query.filename, &body) {
        Ok((clean, _mtime_ms, _sync_status)) => (
            StatusCode::OK,
            Json(json!({ "path": clean, "bytes": bytes_len })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("{e:#}") })),
        )
            .into_response(),
    }
}

pub async fn delete_file_handler(
    State(state): State<AppState>,
    AxumPath((project, path)): AxumPath<(String, String)>,
) -> Response {
    match state.workspace.delete_file(&project, &path) {
        Ok(true) => (StatusCode::OK, Json(json!({ "ok": true }))).into_response(),
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "file not found" })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("{e:#}") })),
        )
            .into_response(),
    }
}

pub async fn rename_file_handler(
    State(state): State<AppState>,
    AxumPath(project): AxumPath<String>,
    Json(body): Json<RenameFileRequest>,
) -> Response {
    match state.workspace.rename_file(&project, &body.from, &body.to) {
        Ok((from, to)) => {
            (StatusCode::OK, Json(json!({ "from": from, "to": to }))).into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("{e:#}") })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store() -> (WorkspaceStore, PathBuf) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "ocad-ws-test-{}-{}-{seq}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let ws_dir = root.join("workspace");
        let state_dir = root.join("data/state");
        let store = WorkspaceStore::new(
            ws_dir,
            state_dir.join("projects.json"),
            state_dir.join("index.json"),
            state_dir.join("chat-sessions.json"),
        )
        .unwrap();
        (store, root)
    }

    #[test]
    fn rejects_path_traversal() {
        let (store, root) = temp_store();
        let proj = store.create_project("Test Box", None, None).unwrap();
        assert!(store.resolve_project_file(&proj.id, "../secret").is_err());
        assert!(store.resolve_project_file(&proj.id, "/etc/passwd").is_err());
        assert!(store.resolve_project_file("..", "main.ml").is_err());
        assert!(store.resolve_project_file(&proj.id, "sub/../../x").is_err());
        assert!(store.resolve_project_file(&proj.id, "sub/ok.ml").is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn project_crud_roundtrip() {
        let (store, root) = temp_store();
        let created = store
            .create_project("Gear Housing", Some("housing.ml"), Some("ocad"))
            .unwrap();
        assert_eq!(created.id, "gear-housing");
        assert_eq!(created.files, vec!["housing.ml".to_string()]);

        let list = store.list_projects().unwrap();
        assert_eq!(list.len(), 1);

        let (path, contents, mtime) = store.read_file(&created.id, "housing.ml").unwrap();
        assert_eq!(path, "housing.ml");
        assert!(contents.contains("cube"));
        assert!(mtime > 0);

        store
            .write_file(&created.id, "housing.ml", b"cube ~size:(v 10. 10. 10.) ()\n")
            .unwrap();
        let (_, updated, _) = store.read_file(&created.id, "housing.ml").unwrap();
        assert!(updated.contains("10."));

        let (from, to) = store
            .rename_file(&created.id, "housing.ml", "body.ml")
            .unwrap();
        assert_eq!(from, "housing.ml");
        assert_eq!(to, "body.ml");

        assert!(store.delete_file(&created.id, "body.ml").unwrap());
        assert!(store.delete_project(&created.id).unwrap());
        assert!(store.list_projects().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rewrites_relative_step_imports_and_rejects_escape() {
        let (store, root) = temp_store();
        let proj = store.create_project("Step Test", None, None).unwrap();
        let proj_dir = store.project_dir(&proj.id).unwrap();
        let sub_dir = proj_dir.join("parts");
        std::fs::create_dir_all(&sub_dir).unwrap();
        let step_file = sub_dir.join("bracket.step");
        std::fs::write(&step_file, b"ISO").unwrap();

        let mut nodes = BTreeMap::new();
        nodes.insert(
            1,
            Op::StepImport {
                path: "bracket.step".to_string(),
            },
        );
        let mut tree = Tree { nodes, root: 1 };
        rewrite_step_imports(&mut tree, &sub_dir, &proj_dir).unwrap();
        match tree.nodes.get(&1).unwrap() {
            Op::StepImport { path } => assert!(path.ends_with("parts/bracket.step")),
            _ => panic!("unexpected op"),
        }

        let mut bad_nodes = BTreeMap::new();
        bad_nodes.insert(
            1,
            Op::StepImport {
                path: "../../outside.step".to_string(),
            },
        );
        let mut bad_tree = Tree {
            nodes: bad_nodes,
            root: 1,
        };
        assert!(rewrite_step_imports(&mut bad_tree, &sub_dir, &proj_dir).is_err());

        let mut abs_nodes = BTreeMap::new();
        abs_nodes.insert(
            1,
            Op::StepImport {
                path: "/etc/passwd".to_string(),
            },
        );
        let mut abs_tree = Tree {
            nodes: abs_nodes,
            root: 1,
        };
        assert!(rewrite_step_imports(&mut abs_tree, &sub_dir, &proj_dir).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_changes_suppresses_self_writes_and_emits_external_edits() {
        let (store, root) = temp_store();
        let events = EventHub::new();
        let mut rx = events.subscribe();

        let proj = store.create_project("Watch Box", None, None).unwrap();
        store.scan_changes(&events);
        assert!(rx.try_recv().is_err());

        store
            .write_file(&proj.id, "main.ml", b"cube ~size:(v 15. 15. 15.) ()\n")
            .unwrap();
        store.scan_changes(&events);
        assert!(rx.try_recv().is_err());

        let full = store.resolve_project_file(&proj.id, "main.ml").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&full, b"cube ~size:(v 30. 30. 30.) ()\n").unwrap();
        store.scan_changes(&events);

        let ev = rx.try_recv().expect("external edit should emit event");
        match ev {
            ServerEvent::FileChanged { project, path, .. } => {
                assert_eq!(project, proj.id);
                assert_eq!(path, "main.ml");
            }
            _ => panic!("unexpected event"),
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rebuild_index_indexes_model_files_and_sessions() {
        let (store, root) = temp_store();
        let ocad = store
            .create_project("Bracket", Some("main.ml"), Some("ocad"))
            .unwrap();
        store
            .write_file(&ocad.id, "helper.scad", b"sphere(5);\n")
            .unwrap();
        store
            .write_file(&ocad.id, "notes.txt", b"ignored\n")
            .unwrap();

        let mut sessions = HashMap::new();
        sessions.insert(ocad.id.clone(), "sess-42".to_string());
        std::fs::write(
            &store.chat_sessions_file,
            serde_json::to_vec(&sessions).unwrap(),
        )
        .unwrap();

        store.rebuild_index().unwrap();
        let raw = std::fs::read_to_string(&store.index_file).unwrap();
        let index: IndexFile = serde_json::from_str(&raw).unwrap();
        assert_eq!(index.projects.len(), 2);

        let scad = index
            .projects
            .iter()
            .find(|e| e.path.ends_with("helper.scad"))
            .unwrap();
        assert_eq!(scad.language.as_deref(), Some("openscad"));
        assert_eq!(scad.name.as_deref(), Some("Bracket/helper.scad"));
        assert_eq!(scad.session_id.as_deref(), Some("sess-42"));

        let ml = index
            .projects
            .iter()
            .find(|e| e.path.ends_with("main.ml"))
            .unwrap();
        assert_eq!(ml.language.as_deref(), Some("ocad"));
        assert_eq!(ml.name.as_deref(), Some("Bracket/main.ml"));
        assert_eq!(ml.session_id.as_deref(), Some("sess-42"));

        let _ = std::fs::remove_dir_all(&root);
    }
}
