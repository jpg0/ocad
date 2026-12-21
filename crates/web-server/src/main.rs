pub mod auth;
pub mod chat;
pub mod config;
pub mod engine;
pub mod events;
pub mod ipc;
pub mod manyfold;
pub mod pancake;
pub mod render;
pub mod workspace;

use anyhow::{Context, Result};
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post};
use axum::{Json, Router};
use serde_json::json;
use std::sync::Arc;
use tower_http::services::{ServeDir, ServeFile};

use crate::chat::ChatManager;
use crate::config::AppConfig;
use crate::engine::EngineClient;
use crate::events::EventHub;
use crate::manyfold::ManyfoldSync;
use crate::pancake::PancakeClient;
use crate::workspace::WorkspaceStore;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<AppConfig>,
    pub engine: Arc<EngineClient>,
    pub workspace: Arc<WorkspaceStore>,
    pub events: EventHub,
    pub chat: Arc<ChatManager>,
    pub pancake: Arc<PancakeClient>,
    pub manyfold: Arc<ManyfoldSync>,
}

async fn health_handler(State(state): State<AppState>) -> Response {
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "auth_required": state.config.auth_token.is_some(),
            "pancake_configured": state.pancake.is_configured(),
            "bambuddy_configured": state.config.bambuddy_url.is_some(),
            "bambuddy_url": state.config.bambuddy_url,
            "manyfold_configured": state.manyfold.is_configured(),
            "chat_available": state.chat.is_available(),
        })),
    )
        .into_response()
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

pub fn build_router(state: AppState) -> Router {
    let static_dir = state.config.static_dir.clone();
    let index_file = static_dir.join("index.html");
    let spa = ServeDir::new(&static_dir).not_found_service(ServeFile::new(index_file));

    let upload_route = Router::new()
        .route(
            "/api/projects/{project}/upload",
            post(workspace::upload_file_handler),
        )
        .layer(DefaultBodyLimit::max(100 * 1024 * 1024));

    let slicer_routes = Router::new()
        .route("/slicer", any(pancake::proxy_handler))
        .route("/slicer/", any(pancake::proxy_handler))
        .route("/slicer/{*rest}", any(pancake::proxy_handler))
        .layer(DefaultBodyLimit::max(512 * 1024 * 1024));

    Router::new()
        .route("/api/health", get(health_handler))
        .route("/api/auth/login", post(auth::login_handler))
        .route("/api/auth/logout", post(auth::logout_handler))
        .route("/api/events", get(events::sse_handler))
        .route(
            "/api/projects",
            get(workspace::list_projects_handler).post(workspace::create_project_handler),
        )
        .route(
            "/api/projects/{project}",
            delete(workspace::delete_project_handler),
        )
        .route(
            "/api/projects/{project}/files/{*path}",
            get(workspace::read_file_handler)
                .put(workspace::write_file_handler)
                .delete(workspace::delete_file_handler),
        )
        .route(
            "/api/projects/{project}/rename-file",
            post(workspace::rename_file_handler),
        )
        .route("/api/render", post(render::render_handler))
        .route("/api/convert", post(render::convert_handler))
        .route("/api/export/stl", post(render::export_stl_handler))
        .route("/api/export/step", post(render::export_step_handler))
        .route("/api/chat/info", get(chat::chat_info_handler))
        .route(
            "/api/projects/{project}/chat",
            get(chat::get_chat_handler),
        )
        .route(
            "/api/projects/{project}/chat/send",
            post(chat::send_chat_handler),
        )
        .route(
            "/api/projects/{project}/chat/stop",
            post(chat::stop_chat_handler),
        )
        .route(
            "/api/projects/{project}/chat/reset",
            post(chat::reset_chat_handler),
        )
        .route(
            "/api/projects/{project}/send-to-slicer",
            post(pancake::send_to_slicer_handler),
        )
        .route(
            "/api/manyfold/models",
            get(manyfold::list_models_handler),
        )
        .route(
            "/api/manyfold/open",
            post(manyfold::open_model_handler),
        )
        .route(
            "/api/projects/{project}/sync/pull",
            post(manyfold::pull_handler),
        )
        .route(
            "/api/projects/{project}/sync/push",
            post(manyfold::push_handler),
        )
        .merge(upload_route)
        .merge(slicer_routes)
        .fallback_service(spa)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::auth_middleware,
        ))
        .with_state(state)
}

#[tokio::main]
async fn main() -> Result<()> {
    let config = Arc::new(AppConfig::from_env());
    let engine = Arc::new(EngineClient::new(config.engine.clone(), config.lib.clone()));
    let workspace = Arc::new(WorkspaceStore::new(
        config.workspace_dir.clone(),
        config.projects_store_path(),
        config.index_path(),
        config.chat_sessions_path(),
    )?);
    let events = EventHub::new();
    let chat = Arc::new(ChatManager::new((*config).clone()));
    let pancake = Arc::new(PancakeClient::new(&config));
    let manyfold = Arc::new(ManyfoldSync::new(
        &config,
        Arc::clone(&workspace),
        events.clone(),
        Arc::clone(&engine),
    ));

    workspace::spawn_watcher(Arc::clone(&workspace), events.clone());

    let listen_addr = config.listen.clone();
    let state = AppState {
        config,
        engine,
        workspace,
        events,
        chat,
        pancake,
        manyfold,
    };

    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(&listen_addr)
        .await
        .with_context(|| format!("binding {listen_addr}"))?;
    eprintln!("ocad-web listening on http://{listen_addr}");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("running http server")?;
    Ok(())
}
