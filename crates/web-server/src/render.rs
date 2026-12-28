use anyhow::{bail, Context, Result};
use axum::extract::State;
use axum::http::{header, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use kernel_host::geometry::{Op, Request};
use kernel_host::stl;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Semaphore;

use crate::engine::{EngineClient, EvalResult};
use crate::ipc::{encode_mesh_frame, RenderMeta, ScadDiagnostic};
use crate::workspace::{normalize_rel_path, rewrite_step_imports};
use crate::AppState;

const DEFAULT_MAX_CONCURRENT_EXPORTS: usize = 2;
const MAX_COMPANION_FILES: usize = 16;
const MAX_COMPANION_BYTES: usize = 20 * 1024 * 1024;

static EXPORT_SEMAPHORE: OnceLock<Arc<Semaphore>> = OnceLock::new();
static TEMP_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn export_semaphore() -> Arc<Semaphore> {
    Arc::clone(EXPORT_SEMAPHORE.get_or_init(|| {
        let limit = std::env::var("OCAD_MAX_CONCURRENT_EXPORTS")
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(DEFAULT_MAX_CONCURRENT_EXPORTS)
            .clamp(1, 16);
        Arc::new(Semaphore::new(limit))
    }))
}

struct TempRequestDir(PathBuf);

impl TempRequestDir {
    fn new(prefix: &str) -> Result<Self> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEMP_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "{prefix}-{}-{nanos}-{seq}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("creating temp dir {}", dir.display()))?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempRequestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn decode_base64(input: &str) -> Result<Vec<u8>> {
    let bytes: Vec<u8> = input
        .bytes()
        .filter(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .collect();
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if !bytes.len().is_multiple_of(4) {
        bail!("invalid base64 length");
    }
    let val = |b: u8| -> Result<u8> {
        match b {
            b'A'..=b'Z' => Ok(b - b'A'),
            b'a'..=b'z' => Ok(b - b'a' + 26),
            b'0'..=b'9' => Ok(b - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => bail!("invalid base64 character"),
        }
    };
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let last_chunk = bytes.len() - 4;
    for (i, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let is_last = i * 4 == last_chunk;
        let pad = if chunk[2] == b'=' {
            if chunk[3] != b'=' || !is_last {
                bail!("invalid base64 padding");
            }
            2
        } else if chunk[3] == b'=' {
            if !is_last {
                bail!("invalid base64 padding");
            }
            1
        } else {
            0
        };
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        out.push((a << 2) | (b >> 4));
        if pad < 2 {
            let c = val(chunk[2])?;
            out.push((b << 4) | (c >> 2));
            if pad < 1 {
                let d = val(chunk[3])?;
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}

fn stage_companion_files(root: &Path, files: &HashMap<String, String>) -> Result<()> {
    if files.len() > MAX_COMPANION_FILES {
        bail!("too many companion files (max {MAX_COMPANION_FILES})");
    }
    let mut total_bytes: usize = 0;
    for (raw_rel, encoded) in files {
        let clean = normalize_rel_path(raw_rel)?;
        for seg in clean.split('/') {
            if seg.starts_with('.') {
                bail!("hidden path segment rejected: {raw_rel:?}");
            }
        }
        let lower = clean.to_ascii_lowercase();
        if !(lower.ends_with(".step") || lower.ends_with(".stp")) {
            bail!("unsupported companion file extension: {raw_rel:?}");
        }
        let decoded = decode_base64(encoded)
            .with_context(|| format!("invalid base64 for {clean}"))?;
        total_bytes = total_bytes
            .checked_add(decoded.len())
            .context("companion files size overflow")?;
        if total_bytes > MAX_COMPANION_BYTES {
            bail!("companion files exceed max size ({MAX_COMPANION_BYTES} bytes)");
        }
        let target = root.join(&clean);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating directory for {clean}"))?;
        }
        std::fs::write(&target, &decoded)
            .with_context(|| format!("writing companion file {clean}"))?;
    }
    Ok(())
}

fn resolve_tessellation_deg(raw: Option<f64>) -> Result<f64> {
    let deg = raw.unwrap_or(2.0);
    if !deg.is_finite() {
        bail!("tessellation_deg must be finite");
    }
    Ok(deg.clamp(0.5, 45.0))
}

fn resolve_deadline_ms(raw: Option<u64>) -> u64 {
    raw.unwrap_or(5000).clamp(100, 30_000)
}

fn insert_header(resp: &mut Response, name: &'static str, value: &str) {
    if let Ok(val) = HeaderValue::from_str(value) {
        resp.headers_mut().insert(HeaderName::from_static(name), val);
    }
}

#[derive(Debug, Deserialize)]
pub struct RenderRequest {
    pub project: Option<String>,
    pub file: Option<String>,
    pub source: String,
    pub language: String,
    pub tessellation_deg: Option<f64>,
    pub deadline_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct ConvertRequest {
    pub project: Option<String>,
    pub file: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportRequest {
    pub project: Option<String>,
    pub file: Option<String>,
    pub source: String,
    pub language: String,
    pub filename: Option<String>,
    pub tessellation_deg: Option<f64>,
    pub deadline_ms: Option<u64>,
    pub files: Option<HashMap<String, String>>,
}

pub fn evaluate_request(
    engine: &EngineClient,
    source: &str,
    language: &str,
    file_dir: Option<&Path>,
    project_dir: Option<&Path>,
    deadline_ms: u64,
    deg: f64,
) -> Result<(Request, Vec<ScadDiagnostic>)> {
    let base_dir = file_dir
        .or(project_dir)
        .unwrap_or_else(|| Path::new("."));
    let (json, diagnostics) = match language {
        "openscad" | "scad" => {
            let json = scad_import::import_to_json(source, base_dir, deg).map_err(|diag| {
                anyhow::anyhow!(
                    "{} error at {}:{}: {}",
                    diag.phase,
                    diag.pos.line,
                    diag.pos.col,
                    diag.message
                )
            })?;
            (json, Vec::new())
        }
        _ => match engine.evaluate(source, deadline_ms, deg)? {
            EvalResult::Request(json) => (json, Vec::new()),
            EvalResult::Diagnostic(diag) => {
                bail!("{}: {}", diag.phase, diag.message);
            }
        },
    };
    let mut request: Request =
        serde_json::from_str(&json).context("parsing Geometry tree JSON")?;
    if let (Some(fd), Some(pd)) = (file_dir, project_dir) {
        rewrite_step_imports(&mut request.tree, fd, pd)?;
    } else if request
        .tree
        .nodes
        .values()
        .any(|op| matches!(op, Op::StepImport { .. }))
    {
        bail!("STEP import requires a project or request directory");
    }
    Ok((request, diagnostics))
}

fn resolve_dirs(
    state: &AppState,
    project: Option<&str>,
    file: Option<&str>,
) -> Result<(Option<PathBuf>, Option<PathBuf>)> {
    let Some(proj_id) = project.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok((None, None));
    };
    let proj_dir = state.workspace.project_dir(proj_id)?;
    let file_dir = if let Some(rel) = file.map(str::trim).filter(|s| !s.is_empty()) {
        let full = state.workspace.resolve_project_file(proj_id, rel)?;
        full.parent().map(Path::to_path_buf)
    } else {
        Some(proj_dir.clone())
    };
    Ok((file_dir, Some(proj_dir)))
}

fn safe_attachment_name(name: Option<&str>, fallback: &str, ext: &str) -> String {
    let raw = name
        .and_then(|s| Path::new(s).file_stem())
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback);
    let mut stem = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
            stem.push(ch);
        } else {
            stem.push('_');
        }
    }
    if stem.is_empty() {
        stem = fallback.to_string();
    }
    format!("{stem}.{ext}")
}

pub async fn render_handler(
    State(state): State<AppState>,
    Json(body): Json<RenderRequest>,
) -> Response {
    let (mut file_dir, mut project_dir) =
        match resolve_dirs(&state, body.project.as_deref(), body.file.as_deref()) {
            Ok(dirs) => dirs,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("{e:#}") })),
                )
                    .into_response();
            }
        };
    let temp_dir = if project_dir.is_none() {
        match TempRequestDir::new("ocad-render") {
            Ok(tmp) => {
                file_dir = Some(tmp.path().to_path_buf());
                project_dir = Some(tmp.path().to_path_buf());
                Some(tmp)
            }
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("{e:#}") })),
                )
                    .into_response();
            }
        }
    } else {
        None
    };
    let engine = Arc::clone(&state.engine);
    let source = body.source;
    let language = body.language;
    let deg = body.tessellation_deg.unwrap_or(15.0);
    let deadline = body.deadline_ms.unwrap_or(2000);

    let res = tokio::task::spawn_blocking(move || {
        let _temp_guard = temp_dir;
        let start = Instant::now();
        let backend = kernel_host::default_backend();
        let (request, diagnostics) = evaluate_request(
            &engine,
            &source,
            &language,
            file_dir.as_deref(),
            project_dir.as_deref(),
            deadline,
            deg,
        )?;
        let eval = kernel_host::realize_with(backend, &request.tree, request.tessellation)?;
        if eval.mesh.triangles.is_empty() {
            bail!("kernel produced an empty mesh");
        }
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        let meta = RenderMeta {
            backend: backend.name().to_string(),
            fidelity: eval.fidelity.as_str().to_string(),
            why_not_brep: eval.why_not_brep,
            degradations: eval.degradations,
            diagnostics,
            vertices: eval.mesh.vertices.len(),
            triangles: eval.mesh.triangles.len(),
            elapsed_ms,
        };
        Ok::<Vec<u8>, anyhow::Error>(encode_mesh_frame(&meta, &eval.mesh))
    })
    .await;

    match res {
        Ok(Ok(bytes)) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )
            .into_response(),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("{e:#}") })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("{e}") })),
        )
            .into_response(),
    }
}

pub async fn convert_handler(
    State(state): State<AppState>,
    Json(body): Json<ConvertRequest>,
) -> Response {
    let (mut file_dir, mut project_dir) =
        match resolve_dirs(&state, body.project.as_deref(), body.file.as_deref()) {
            Ok(dirs) => dirs,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("{e:#}") })),
                )
                    .into_response();
            }
        };
    let temp_dir = if project_dir.is_none() {
        match TempRequestDir::new("ocad-convert") {
            Ok(tmp) => {
                file_dir = Some(tmp.path().to_path_buf());
                project_dir = Some(tmp.path().to_path_buf());
                Some(tmp)
            }
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("{e:#}") })),
                )
                    .into_response();
            }
        }
    } else {
        None
    };
    let source = body.source;
    let res = tokio::task::spawn_blocking(move || {
        let _temp_guard = temp_dir;
        let base_dir = file_dir
            .as_deref()
            .or(project_dir.as_deref())
            .unwrap_or_else(|| Path::new("."));
        scad_import::import_to_dsl(&source, base_dir).map_err(|diag| {
            anyhow::anyhow!(
                "{} error at {}:{}: {}",
                diag.phase,
                diag.pos.line,
                diag.pos.col,
                diag.message
            )
        })
    })
    .await;

    match res {
        Ok(Ok(dsl)) => (StatusCode::OK, Json(json!({ "source": dsl }))).into_response(),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("{e:#}") })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("{e}") })),
        )
            .into_response(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExportFormat {
    Stl,
    Step,
}

impl ExportFormat {
    fn extension(self) -> &'static str {
        match self {
            Self::Stl => "stl",
            Self::Step => "step",
        }
    }

    fn content_type(self) -> &'static str {
        match self {
            Self::Stl => "model/stl",
            Self::Step => "model/step",
        }
    }

    fn temp_prefix(self) -> &'static str {
        match self {
            Self::Stl => "ocad-export-stl",
            Self::Step => "ocad-export-step",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ExportArtifact {
    pub bytes: Vec<u8>,
    pub backend: String,
    pub fidelity: String,
    pub triangles: Option<usize>,
    pub degradations: usize,
}

fn build_export_response(artifact: ExportArtifact, format: ExportFormat, filename: &str) -> Response {
    let mut resp = (StatusCode::OK, artifact.bytes).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(format.content_type()),
    );
    if let Ok(val) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        resp.headers_mut()
            .insert(header::CONTENT_DISPOSITION, val);
    }
    insert_header(&mut resp, "x-ocad-backend", &artifact.backend);
    insert_header(&mut resp, "x-ocad-fidelity", &artifact.fidelity);
    if let Some(triangles) = artifact.triangles {
        insert_header(&mut resp, "x-ocad-triangles", &triangles.to_string());
    }
    insert_header(
        &mut resp,
        "x-ocad-degradations",
        &artifact.degradations.to_string(),
    );
    resp
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn export_model_artifact(
    engine: &EngineClient,
    format: ExportFormat,
    source: &str,
    language: &str,
    file_dir: Option<&Path>,
    project_dir: Option<&Path>,
    deadline_ms: u64,
    deg: f64,
) -> Result<ExportArtifact> {
    let backend = kernel_host::default_backend();
    let (request, _) = evaluate_request(
        engine,
        source,
        language,
        file_dir,
        project_dir,
        deadline_ms,
        deg,
    )?;
    match format {
        ExportFormat::Stl => {
            let eval = kernel_host::realize_with(backend, &request.tree, request.tessellation)?;
            if eval.mesh.triangles.is_empty() {
                bail!("kernel produced an empty mesh");
            }
            Ok(ExportArtifact {
                bytes: stl::binary_stl(&eval.mesh),
                backend: backend.name().to_string(),
                fidelity: eval.fidelity.as_str().to_string(),
                triangles: Some(eval.mesh.triangles.len()),
                degradations: eval.degradations.len(),
            })
        }
        ExportFormat::Step => {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let tmp_path = std::env::temp_dir()
                .join(format!("ocad-export-{}-{nanos}.step", std::process::id()));
            let tmp_str = tmp_path.to_string_lossy().into_owned();
            let degradations = match kernel_host::export_step(backend, &request.tree, &tmp_str) {
                Ok(degs) => degs,
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp_path);
                    return Err(e);
                }
            };
            let bytes = std::fs::read(&tmp_path).with_context(|| format!("reading {tmp_str}"));
            let _ = std::fs::remove_file(&tmp_path);
            bytes.map(|b| ExportArtifact {
                bytes: b,
                backend: backend.name().to_string(),
                fidelity: "analytic".to_string(),
                triangles: None,
                degradations: degradations.len(),
            })
        }
    }
}

#[allow(dead_code)]
pub(crate) fn export_stl_bytes_blocking(
    engine: &EngineClient,
    source: &str,
    language: &str,
    file_dir: Option<&Path>,
    project_dir: Option<&Path>,
    deadline_ms: u64,
    deg: f64,
) -> Result<(Vec<u8>, String, String, usize, usize)> {
    let artifact = export_model_artifact(
        engine,
        ExportFormat::Stl,
        source,
        language,
        file_dir,
        project_dir,
        deadline_ms,
        deg,
    )?;
    Ok((
        artifact.bytes,
        artifact.backend,
        artifact.fidelity,
        artifact.triangles.unwrap_or(0),
        artifact.degradations,
    ))
}

pub(crate) async fn export_stl_bytes_for_file(
    engine: Arc<EngineClient>,
    source: String,
    language: String,
    file_dir: Option<PathBuf>,
    project_dir: Option<PathBuf>,
) -> Result<Vec<u8>> {
    let permit = export_semaphore()
        .acquire_owned()
        .await
        .context("export semaphore closed")?;
    let deg = resolve_tessellation_deg(None)?;
    let deadline_ms = resolve_deadline_ms(None);
    let res = tokio::task::spawn_blocking(move || {
        export_model_artifact(
            &engine,
            ExportFormat::Stl,
            &source,
            &language,
            file_dir.as_deref(),
            project_dir.as_deref(),
            deadline_ms,
            deg,
        )
        .map(|artifact| artifact.bytes)
    })
    .await;
    drop(permit);
    match res {
        Ok(Ok(bytes)) => Ok(bytes),
        Ok(Err(e)) => Err(e),
        Err(e) => bail!("{e}"),
    }
}

async fn export_handler_inner(
    state: AppState,
    body: ExportRequest,
    format: ExportFormat,
) -> Response {
    let permit = match tokio::time::timeout(
        Duration::from_secs(2),
        export_semaphore().acquire_owned(),
    )
    .await
    {
        Ok(Ok(permit)) => permit,
        Ok(Err(_)) | Err(_) => {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, "2")],
                Json(json!({ "error": "export busy" })),
            )
                .into_response();
        }
    };
    let deg = match resolve_tessellation_deg(body.tessellation_deg) {
        Ok(d) => d,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("{e:#}") })),
            )
                .into_response();
        }
    };
    let deadline_ms = resolve_deadline_ms(body.deadline_ms);
    let (mut file_dir, mut project_dir) =
        match resolve_dirs(&state, body.project.as_deref(), body.file.as_deref()) {
            Ok(dirs) => dirs,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("{e:#}") })),
                )
                    .into_response();
            }
        };
    let temp_dir = if project_dir.is_none() {
        let tmp = match TempRequestDir::new(format.temp_prefix()) {
            Ok(tmp) => tmp,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("{e:#}") })),
                )
                    .into_response();
            }
        };
        if let Some(files) = body.files.as_ref() {
            if let Err(e) = stage_companion_files(tmp.path(), files) {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("{e:#}") })),
                )
                    .into_response();
            }
        }
        file_dir = Some(tmp.path().to_path_buf());
        project_dir = Some(tmp.path().to_path_buf());
        Some(tmp)
    } else {
        None
    };
    let engine = Arc::clone(&state.engine);
    let source = body.source;
    let language = body.language;
    let project = body.project.clone();
    let filename = safe_attachment_name(
        body.filename.as_deref().or(body.file.as_deref()),
        "model",
        format.extension(),
    );

    let res = tokio::task::spawn_blocking(move || {
        let _temp_guard = temp_dir;
        export_model_artifact(
            &engine,
            format,
            &source,
            &language,
            file_dir.as_deref(),
            project_dir.as_deref(),
            deadline_ms,
            deg,
        )
    })
    .await;
    drop(permit);

    match res {
        Ok(Ok(artifact)) => {
            if let Some(proj_id) = project {
                state.manyfold.schedule_push(proj_id, false);
            }
            build_export_response(artifact, format, &filename)
        }
        Ok(Err(e)) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "error": format!("{e:#}") })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("{e}") })),
        )
            .into_response(),
    }
}

pub async fn export_stl_handler(
    State(state): State<AppState>,
    Json(body): Json<ExportRequest>,
) -> Response {
    export_handler_inner(state, body, ExportFormat::Stl).await
}

pub async fn export_step_handler(
    State(state): State<AppState>,
    Json(body): Json<ExportRequest>,
) -> Response {
    export_handler_inner(state, body, ExportFormat::Step).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel_host::geometry::Tree;
    use std::collections::BTreeMap;

    #[test]
    fn decode_base64_valid_and_invalid() {
        assert_eq!(decode_base64("").unwrap(), b"");
        assert_eq!(decode_base64("Zg==").unwrap(), b"f");
        assert_eq!(decode_base64("Zm8=").unwrap(), b"fo");
        assert_eq!(decode_base64("Zm9v").unwrap(), b"foo");
        assert_eq!(decode_base64("Zm9v\nYmFy\r\n").unwrap(), b"foobar");
        assert!(decode_base64("abc").is_err());
        assert!(decode_base64("ab=c").is_err());
        assert!(decode_base64("ab==abcd").is_err());
        assert!(decode_base64("a*cd").is_err());
    }

    #[test]
    fn stage_companion_files_validates_and_cleans_up() {
        let dir_path;
        {
            let tmp = TempRequestDir::new("ocad-test-stage").unwrap();
            dir_path = tmp.path().to_path_buf();
            let mut valid = HashMap::new();
            valid.insert("motor.step".to_string(), "c3RlcDE=".to_string());
            valid.insert("sub/plate.stp".to_string(), "c3RlcDI=".to_string());
            stage_companion_files(tmp.path(), &valid).unwrap();
            assert_eq!(std::fs::read(tmp.path().join("motor.step")).unwrap(), b"step1");
            assert_eq!(
                std::fs::read(tmp.path().join("sub/plate.stp")).unwrap(),
                b"step2"
            );

            for bad_name in [
                "../escape.step",
                "/abs.step",
                ".hidden.step",
                "sub/.hidden.stp",
                "notes.txt",
            ] {
                let mut m = HashMap::new();
                m.insert(bad_name.to_string(), "c3RlcA==".to_string());
                assert!(
                    stage_companion_files(tmp.path(), &m).is_err(),
                    "expected error for {bad_name}"
                );
            }

            let mut bad_b64 = HashMap::new();
            bad_b64.insert("bad.step".to_string(), "!!!".to_string());
            assert!(stage_companion_files(tmp.path(), &bad_b64).is_err());

            let mut too_many = HashMap::new();
            for i in 0..=MAX_COMPANION_FILES {
                too_many.insert(format!("f{i}.step"), "c3RlcA==".to_string());
            }
            assert!(stage_companion_files(tmp.path(), &too_many).is_err());
        }
        assert!(!dir_path.exists());
    }

    #[test]
    fn rewrite_step_imports_scoped_to_temp_dir() {
        let tmp = TempRequestDir::new("ocad-test-rewrite").unwrap();
        let mut files = HashMap::new();
        files.insert("motor.step".to_string(), "c3RlcA==".to_string());
        stage_companion_files(tmp.path(), &files).unwrap();

        let make_tree = |p: &str| {
            let mut nodes = BTreeMap::new();
            nodes.insert(
                1u64,
                Op::StepImport {
                    path: p.to_string(),
                },
            );
            Tree {
                root: 1u64,
                nodes,
            }
        };

        let mut ok_tree = make_tree("motor.step");
        rewrite_step_imports(&mut ok_tree, tmp.path(), tmp.path()).unwrap();
        let resolved = match &ok_tree.nodes[&1u64] {
            Op::StepImport { path } => PathBuf::from(path),
            _ => panic!("unexpected op"),
        };
        assert_eq!(
            resolved,
            std::fs::canonicalize(tmp.path().join("motor.step")).unwrap()
        );

        let mut escape_tree = make_tree("../secret.step");
        assert!(rewrite_step_imports(&mut escape_tree, tmp.path(), tmp.path()).is_err());

        let mut abs_tree = make_tree("/etc/passwd");
        assert!(rewrite_step_imports(&mut abs_tree, tmp.path(), tmp.path()).is_err());
    }

    #[test]
    fn export_request_serde_round_trip() {
        let minimal = r#"{"source":"cube()","language":"scad"}"#;
        let parsed: ExportRequest = serde_json::from_str(minimal).unwrap();
        assert!(parsed.tessellation_deg.is_none());
        assert!(parsed.deadline_ms.is_none());
        assert!(parsed.files.is_none());
        let reencoded = serde_json::to_string(&parsed).unwrap();
        let reparsed: ExportRequest = serde_json::from_str(&reencoded).unwrap();
        assert_eq!(reparsed.source, "cube()");
        assert_eq!(reparsed.language, "scad");

        let mut files = HashMap::new();
        files.insert("motor.step".to_string(), "c3RlcA==".to_string());
        let full = ExportRequest {
            project: None,
            file: None,
            source: "cube()".to_string(),
            language: "scad".to_string(),
            filename: Some("out.step".to_string()),
            tessellation_deg: Some(1.5),
            deadline_ms: Some(10_000),
            files: Some(files),
        };
        let encoded = serde_json::to_string(&full).unwrap();
        let decoded: ExportRequest = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.tessellation_deg, Some(1.5));
        assert_eq!(decoded.deadline_ms, Some(10_000));
        assert_eq!(
            decoded
                .files
                .as_ref()
                .and_then(|m| m.get("motor.step"))
                .map(String::as_str),
            Some("c3RlcA==")
        );
    }

    #[test]
    fn export_format_and_response_headers() {
        assert_eq!(ExportFormat::Stl.extension(), "stl");
        assert_eq!(ExportFormat::Stl.content_type(), "model/stl");
        assert_eq!(ExportFormat::Stl.temp_prefix(), "ocad-export-stl");
        assert_eq!(ExportFormat::Step.extension(), "step");
        assert_eq!(ExportFormat::Step.content_type(), "model/step");
        assert_eq!(ExportFormat::Step.temp_prefix(), "ocad-export-step");

        let stl_resp = build_export_response(
            ExportArtifact {
                bytes: vec![1, 2, 3],
                backend: "occt".to_string(),
                fidelity: "brep".to_string(),
                triangles: Some(42),
                degradations: 1,
            },
            ExportFormat::Stl,
            "part.stl",
        );
        assert_eq!(stl_resp.status(), StatusCode::OK);
        assert_eq!(
            stl_resp.headers().get(header::CONTENT_TYPE).unwrap(),
            "model/stl"
        );
        assert_eq!(
            stl_resp.headers().get(header::CONTENT_DISPOSITION).unwrap(),
            "attachment; filename=\"part.stl\""
        );
        assert_eq!(stl_resp.headers().get("x-ocad-backend").unwrap(), "occt");
        assert_eq!(stl_resp.headers().get("x-ocad-fidelity").unwrap(), "brep");
        assert_eq!(stl_resp.headers().get("x-ocad-triangles").unwrap(), "42");
        assert_eq!(stl_resp.headers().get("x-ocad-degradations").unwrap(), "1");

        let step_resp = build_export_response(
            ExportArtifact {
                bytes: vec![4, 5],
                backend: "occt".to_string(),
                fidelity: "analytic".to_string(),
                triangles: None,
                degradations: 0,
            },
            ExportFormat::Step,
            "part.step",
        );
        assert_eq!(step_resp.status(), StatusCode::OK);
        assert_eq!(
            step_resp.headers().get(header::CONTENT_TYPE).unwrap(),
            "model/step"
        );
        assert_eq!(
            step_resp.headers().get(header::CONTENT_DISPOSITION).unwrap(),
            "attachment; filename=\"part.step\""
        );
        assert!(step_resp.headers().get("x-ocad-triangles").is_none());
        assert_eq!(step_resp.headers().get("x-ocad-degradations").unwrap(), "0");
    }
}
