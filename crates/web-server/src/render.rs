use anyhow::{bail, Context, Result};
use axum::extract::State;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use kernel_host::geometry::Request;
use kernel_host::stl;
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::engine::{EngineClient, EvalResult};
use crate::ipc::{encode_mesh_frame, RenderMeta, ScadDiagnostic, SourcePosition};
use crate::workspace::rewrite_step_imports;
use crate::AppState;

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

#[derive(Debug, Deserialize)]
pub struct ExportRequest {
    pub project: Option<String>,
    pub file: Option<String>,
    pub source: String,
    pub language: String,
    pub filename: Option<String>,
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
                let d = ScadDiagnostic {
                    kind: "error".to_string(),
                    phase: Some(diag.phase.clone()),
                    message: diag.message.clone(),
                    position: None::<SourcePosition>,
                };
                let _ = d;
                bail!("{}: {}", diag.phase, diag.message);
            }
        },
    };
    let mut request: Request =
        serde_json::from_str(&json).context("parsing Geometry tree JSON")?;
    if let (Some(fd), Some(pd)) = (file_dir, project_dir) {
        rewrite_step_imports(&mut request.tree, fd, pd)?;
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
    let (file_dir, project_dir) =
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
    let engine = Arc::clone(&state.engine);
    let source = body.source;
    let language = body.language;
    let deg = body.tessellation_deg.unwrap_or(15.0);
    let deadline = body.deadline_ms.unwrap_or(2000);

    let res = tokio::task::spawn_blocking(move || {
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
    let (file_dir, project_dir) =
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
    let source = body.source;
    let res = tokio::task::spawn_blocking(move || {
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

pub async fn export_stl_handler(
    State(state): State<AppState>,
    Json(body): Json<ExportRequest>,
) -> Response {
    let (file_dir, project_dir) =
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
    let engine = Arc::clone(&state.engine);
    let source = body.source;
    let language = body.language;
    let project = body.project.clone();
    let filename = safe_attachment_name(
        body.filename.as_deref().or(body.file.as_deref()),
        "model",
        "stl",
    );

    let res = tokio::task::spawn_blocking(move || {
        let backend = kernel_host::default_backend();
        let (request, _) = evaluate_request(
            &engine,
            &source,
            &language,
            file_dir.as_deref(),
            project_dir.as_deref(),
            5000,
            2.0,
        )?;
        let eval = kernel_host::realize_with(backend, &request.tree, request.tessellation)?;
        if eval.mesh.triangles.is_empty() {
            bail!("kernel produced an empty mesh");
        }
        Ok::<Vec<u8>, anyhow::Error>(stl::binary_stl(&eval.mesh))
    })
    .await;

    match res {
        Ok(Ok(bytes)) => {
            if let Some(proj_id) = project {
                state.manyfold.schedule_push(proj_id, false);
            }
            let mut resp = (StatusCode::OK, bytes).into_response();
            resp.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            );
            if let Ok(val) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
            {
                resp.headers_mut()
                    .insert(header::CONTENT_DISPOSITION, val);
            }
            resp
        }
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

pub async fn export_step_handler(
    State(state): State<AppState>,
    Json(body): Json<ExportRequest>,
) -> Response {
    let (file_dir, project_dir) =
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
    let engine = Arc::clone(&state.engine);
    let source = body.source;
    let language = body.language;
    let project = body.project.clone();
    let filename = safe_attachment_name(
        body.filename.as_deref().or(body.file.as_deref()),
        "model",
        "step",
    );

    let res = tokio::task::spawn_blocking(move || {
        let backend = kernel_host::default_backend();
        let (request, _) = evaluate_request(
            &engine,
            &source,
            &language,
            file_dir.as_deref(),
            project_dir.as_deref(),
            5000,
            2.0,
        )?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_path =
            std::env::temp_dir().join(format!("ocad-export-{}-{nanos}.step", std::process::id()));
        let tmp_str = tmp_path.to_string_lossy().into_owned();
        let result = kernel_host::export_step(backend, &request.tree, &tmp_str);
        if let Err(e) = result {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(e);
        }
        let bytes = std::fs::read(&tmp_path).with_context(|| format!("reading {tmp_str}"));
        let _ = std::fs::remove_file(&tmp_path);
        bytes
    })
    .await;

    match res {
        Ok(Ok(bytes)) => {
            if let Some(proj_id) = project {
                state.manyfold.schedule_push(proj_id, false);
            }
            let mut resp = (StatusCode::OK, bytes).into_response();
            resp.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            );
            if let Ok(val) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
            {
                resp.headers_mut()
                    .insert(header::CONTENT_DISPOSITION, val);
            }
            resp
        }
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
