use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderValue, Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

const COOKIE_NAME: &str = "ocad_auth";

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub token: String,
}

fn extract_bearer(req: &Request<Body>) -> Option<&str> {
    let raw = req.headers().get(header::AUTHORIZATION)?.to_str().ok()?;
    raw.strip_prefix("Bearer ").map(str::trim)
}

fn extract_cookie<'a>(req: &'a Request<Body>, name: &str) -> Option<&'a str> {
    let header_val = req.headers().get(header::COOKIE)?.to_str().ok()?;
    for part in header_val.split(';') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim() == name {
                return Some(v.trim());
            }
        }
    }
    None
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn is_protected_path(path: &str) -> bool {
    if path == "/api/health" || path == "/api/auth/login" || path == "/api/auth/logout" {
        return false;
    }
    if path.starts_with("/api/") || path == "/api" {
        return true;
    }
    if path == "/slicer" || path.starts_with("/slicer/") {
        return true;
    }
    false
}

pub async fn auth_middleware(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let Some(expected) = state.config.auth_token.as_deref() else {
        return next.run(req).await;
    };
    let path = req.uri().path();
    if !is_protected_path(path) {
        return next.run(req).await;
    }
    let provided = extract_bearer(&req).or_else(|| extract_cookie(&req, COOKIE_NAME));
    match provided {
        Some(tok) if constant_time_eq(tok, expected) => next.run(req).await,
        _ => (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        )
            .into_response(),
    }
}

pub async fn login_handler(
    State(state): State<AppState>,
    Json(body): Json<LoginRequest>,
) -> Response {
    let Some(expected) = state.config.auth_token.as_deref() else {
        return (StatusCode::OK, Json(json!({ "ok": true }))).into_response();
    };
    if !constant_time_eq(body.token.trim(), expected) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid token" })),
        )
            .into_response();
    }
    let cookie_str = format!("{COOKIE_NAME}={expected}; HttpOnly; SameSite=Lax; Path=/");
    let mut resp = (StatusCode::OK, Json(json!({ "ok": true }))).into_response();
    if let Ok(val) = HeaderValue::from_str(&cookie_str) {
        resp.headers_mut().insert(header::SET_COOKIE, val);
    }
    resp
}

pub async fn logout_handler() -> Response {
    let cookie_str = format!("{COOKIE_NAME}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0");
    let mut resp = (StatusCode::OK, Json(json!({ "ok": true }))).into_response();
    if let Ok(val) = HeaderValue::from_str(&cookie_str) {
        resp.headers_mut().insert(header::SET_COOKIE, val);
    }
    resp
}
