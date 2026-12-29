use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::AppConfig;
use crate::events::{EventHub, ServerEvent};
use crate::AppState;

#[derive(Debug, Clone, Serialize)]
pub struct ChatModelInfo {
    pub id: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ChatThreadMessage {
    pub role: String,
    pub text: String,
}

#[derive(Debug, Deserialize)]
pub struct SendChatRequest {
    pub prompt: String,
    pub active_file: Option<String>,
    pub active_mode: Option<String>,
    pub model: Option<String>,
    pub session_id: Option<String>,
}

const FORWARDED_TOOL_INPUT_SUFFIXES: &[&str] = &[
    "set_viewport",
    "slicer_slice",
    "slicer_send_to_plate",
    "__slice_model",
    "__workspace",
];

fn should_forward_tool_input(tool_name: &str) -> bool {
    FORWARDED_TOOL_INPUT_SUFFIXES
        .iter()
        .any(|suffix| tool_name.ends_with(suffix))
}

struct ActiveTurn {
    token: u64,
    pid: Option<u32>,
}

pub struct TurnGuard {
    active_turns: Arc<Mutex<HashMap<String, ActiveTurn>>>,
    project: String,
    token: u64,
}

impl TurnGuard {
    pub fn set_pid(&self, pid: u32) -> bool {
        let Ok(mut map) = self.active_turns.lock() else {
            return false;
        };
        if let Some(turn) = map.get_mut(&self.project) {
            if turn.token == self.token {
                turn.pid = Some(pid);
                return true;
            }
        }
        false
    }
}

impl Drop for TurnGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = self.active_turns.lock() {
            if map.get(&self.project).map(|t| t.token) == Some(self.token) {
                map.remove(&self.project);
            }
        }
    }
}

pub struct ChatManager {
    config: AppConfig,
    active_turns: Arc<Mutex<HashMap<String, ActiveTurn>>>,
    next_turn_token: AtomicU64,
    sessions_lock: Mutex<()>,
}

impl ChatManager {
    pub fn new(config: AppConfig) -> Self {
        Self {
            config,
            active_turns: Arc::new(Mutex::new(HashMap::new())),
            next_turn_token: AtomicU64::new(1),
            sessions_lock: Mutex::new(()),
        }
    }

    pub fn is_available(&self) -> bool {
        self.find_claude_binary().is_some()
    }

    pub fn is_streaming(&self, project: &str) -> bool {
        self.active_turns
            .lock()
            .map(|m| m.contains_key(project))
            .unwrap_or(false)
    }

    pub fn try_begin_turn(&self, project: &str) -> Option<TurnGuard> {
        let mut map = self.active_turns.lock().ok()?;
        if map.contains_key(project) {
            return None;
        }
        let token = self.next_turn_token.fetch_add(1, Ordering::Relaxed);
        map.insert(project.to_string(), ActiveTurn { token, pid: None });
        Some(TurnGuard {
            active_turns: Arc::clone(&self.active_turns),
            project: project.to_string(),
            token,
        })
    }

    fn find_claude_binary(&self) -> Option<PathBuf> {
        if let Some(ref custom) = self.config.claude_bin {
            let p = PathBuf::from(custom);
            if p.is_file() {
                return Some(p);
            }
        }
        let mut candidates = Vec::new();
        if let Some(home) = home_dir() {
            candidates.push(home.join(".local/bin/claude"));
            candidates.push(home.join(".claude/local/claude"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            candidates.push(PathBuf::from("/opt/homebrew/bin/claude"));
            candidates.push(PathBuf::from("/usr/local/bin/claude"));
        }
        for c in candidates {
            if c.is_file() {
                return Some(c);
            }
        }
        if let Some(path_var) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let candidate = dir.join("claude");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        None
    }

    fn load_sessions(&self) -> HashMap<String, String> {
        let Ok(data) = std::fs::read_to_string(self.config.chat_sessions_path()) else {
            return HashMap::new();
        };
        serde_json::from_str(&data).unwrap_or_default()
    }

    fn save_session(&self, project: &str, session_id: &str) {
        if session_id.trim().is_empty() {
            return;
        }
        let _guard = self.sessions_lock.lock();
        let path = self.config.chat_sessions_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut map = self.load_sessions();
        map.insert(project.to_string(), session_id.to_string());
        if let Ok(json) = serde_json::to_string_pretty(&map) {
            let _ = std::fs::write(path, json);
        }
    }

    fn clear_session(&self, project: &str) {
        let _guard = self.sessions_lock.lock();
        let path = self.config.chat_sessions_path();
        let mut map = self.load_sessions();
        map.remove(project);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&map) {
            let _ = std::fs::write(path, json);
        }
    }

    fn get_session(&self, project: &str) -> Option<String> {
        self.load_sessions()
            .get(project)
            .filter(|s| !s.trim().is_empty())
            .cloned()
    }

    fn stop_project(&self, project: &str) -> bool {
        let turn = self
            .active_turns
            .lock()
            .ok()
            .and_then(|mut m| m.remove(project));
        let Some(turn) = turn else {
            return false;
        };
        if let Some(pid) = turn.pid {
            kill_pid(pid);
        }
        true
    }
}

fn kill_pid(pid: u32) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status();
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .status();
    }
}

fn home_dir() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        return Some(PathBuf::from(home));
    }
    if let Some(profile) = std::env::var_os("USERPROFILE").filter(|h| !h.is_empty()) {
        return Some(PathBuf::from(profile));
    }
    None
}

fn claude_projects_dir() -> Option<PathBuf> {
    Some(home_dir()?.join(".claude").join("projects"))
}

fn encode_claude_project_dir(dir: &Path) -> String {
    dir.to_string_lossy().replace(['/', '\\', ':'], "-")
}

fn find_claude_transcript_path(
    session_id: &str,
    project_dir: &Path,
    projects_root: &Path,
) -> Option<PathBuf> {
    if session_id.is_empty()
        || session_id.contains('/')
        || session_id.contains('\\')
        || session_id.contains("..")
    {
        return None;
    }
    let file_name = format!("{session_id}.jsonl");
    let mut candidates = vec![project_dir.to_path_buf()];
    if let Ok(canonical) = std::fs::canonicalize(project_dir) {
        if canonical != project_dir {
            candidates.push(canonical);
        }
    }
    for candidate in candidates {
        let encoded = encode_claude_project_dir(&candidate);
        let path = projects_root.join(encoded).join(&file_name);
        if path.is_file() {
            return Some(path);
        }
    }
    let entries = std::fs::read_dir(projects_root).ok()?;
    for entry in entries.flatten() {
        let path = entry.path().join(&file_name);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

fn active_claude_branch(ordered: &[Value], by_uuid: &HashMap<String, usize>) -> Vec<usize> {
    let leaf_idx = ordered.iter().rposition(|obj| {
        let ty = obj.get("type").and_then(Value::as_str);
        matches!(ty, Some("user") | Some("assistant"))
            && obj.get("uuid").and_then(Value::as_str).is_some()
    });
    let Some(mut idx) = leaf_idx else {
        return (0..ordered.len()).collect();
    };
    let mut chain = Vec::new();
    let mut visited = HashSet::new();
    while let Some(uuid) = ordered[idx].get("uuid").and_then(Value::as_str) {
        if !visited.insert(uuid.to_string()) {
            break;
        }
        chain.push(idx);
        let Some(parent_uuid) = ordered[idx].get("parentUuid").and_then(Value::as_str) else {
            break;
        };
        let Some(&parent_idx) = by_uuid.get(parent_uuid) else {
            break;
        };
        idx = parent_idx;
    }
    chain.reverse();
    chain
}

fn push_assistant_text(messages: &mut Vec<ChatThreadMessage>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = messages.last_mut() {
        if last.role == "assistant" {
            last.text.push_str(text);
            return;
        }
    }
    messages.push(ChatThreadMessage {
        role: "assistant".to_string(),
        text: text.to_string(),
    });
}

fn parse_claude_jsonl_messages(content: &str) -> Vec<ChatThreadMessage> {
    let mut ordered = Vec::new();
    let mut by_uuid = HashMap::new();
    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(obj) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if obj.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let idx = ordered.len();
        if let Some(uuid) = obj.get("uuid").and_then(Value::as_str) {
            by_uuid.insert(uuid.to_string(), idx);
        }
        ordered.push(obj);
    }

    let branch = active_claude_branch(&ordered, &by_uuid);
    let mut messages = Vec::new();
    for idx in branch {
        let obj = &ordered[idx];
        if obj.get("isMeta").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        match obj.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                if let Some(blocks) = obj
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(Value::as_array)
                {
                    for block in blocks {
                        match block.get("type").and_then(Value::as_str) {
                            Some("text") => {
                                if let Some(text) = block.get("text").and_then(Value::as_str) {
                                    push_assistant_text(&mut messages, text);
                                }
                            }
                            Some("tool_use") => {
                                if let Some(name) = block.get("name").and_then(Value::as_str) {
                                    messages.push(ChatThreadMessage {
                                        role: "tool".to_string(),
                                        text: format!("Tool: {name}"),
                                    });
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            Some("user") => {
                let Some(content) = obj.get("message").and_then(|m| m.get("content")) else {
                    continue;
                };
                if let Some(text) = content.as_str() {
                    if !text.trim().is_empty() {
                        messages.push(ChatThreadMessage {
                            role: "user".to_string(),
                            text: text.to_string(),
                        });
                    }
                } else if let Some(blocks) = content.as_array() {
                    let mut texts = Vec::new();
                    for block in blocks {
                        if block.get("type").and_then(Value::as_str) == Some("text") {
                            if let Some(text) = block.get("text").and_then(Value::as_str) {
                                if !text.is_empty() {
                                    texts.push(text);
                                }
                            }
                        }
                    }
                    if !texts.is_empty() {
                        messages.push(ChatThreadMessage {
                            role: "user".to_string(),
                            text: texts.join("\n"),
                        });
                    }
                }
            }
            _ => {}
        }
    }
    messages
}

fn build_mcp_config(config: &AppConfig) -> Value {
    let args = vec![
        "--engine".to_string(),
        config.engine.to_string_lossy().into_owned(),
        "--lib".to_string(),
        config.lib.to_string_lossy().into_owned(),
        "--index".to_string(),
        config.index_path().to_string_lossy().into_owned(),
    ];
    let mut servers = serde_json::Map::new();
    servers.insert(
        "ocad".to_string(),
        json!({
            "command": config.mcp.to_string_lossy(),
            "args": args
        }),
    );
    if let Some(url) = config
        .pancake_url
        .as_deref()
        .map(|u| u.trim().trim_end_matches('/'))
        .filter(|u| !u.is_empty())
    {
        let mut entry = serde_json::Map::new();
        entry.insert("type".to_string(), Value::String("http".to_string()));
        entry.insert("url".to_string(), Value::String(format!("{url}/mcp")));
        if let Some(tok) = config
            .pancake_token
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            entry.insert(
                "headers".to_string(),
                json!({
                    "Authorization": format!("Bearer {tok}")
                }),
            );
        }
        servers.insert("pancakeslicer".to_string(), Value::Object(entry));
    }
    json!({
        "mcpServers": Value::Object(servers)
    })
}

fn emit_chat(events: &EventHub, project: &str, request_id: &str, event: Value) {
    events.send(ServerEvent::Chat {
        project: project.to_string(),
        request_id: request_id.to_string(),
        event,
    });
}

fn handle_stream_line(
    events: &EventHub,
    project: &str,
    request_id: &str,
    line: &str,
    default_pancake_id: &str,
    last_session_id: &mut Option<String>,
    synced_pancake_id: &mut Option<String>,
) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return;
    }
    let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
        return;
    };

    let sid = val
        .get("session_id")
        .and_then(Value::as_str)
        .or_else(|| val.get("sessionID").and_then(Value::as_str))
        .or_else(|| {
            val.get("session")
                .and_then(|s| s.get("id"))
                .and_then(Value::as_str)
        });
    if let Some(sid) = sid.filter(|s| !s.is_empty()) {
        if last_session_id.as_deref() != Some(sid) {
            *last_session_id = Some(sid.to_string());
            emit_chat(
                events,
                project,
                request_id,
                json!({ "type": "session", "session_id": sid }),
            );
        }
    }

    match val.get("type").and_then(Value::as_str) {
        Some("assistant") => {
            if let Some(content) = val
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(Value::as_array)
            {
                for item in content {
                    match item.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            if let Some(text) = item
                                .get("text")
                                .and_then(Value::as_str)
                                .filter(|t| !t.is_empty())
                            {
                                emit_chat(
                                    events,
                                    project,
                                    request_id,
                                    json!({ "type": "text", "text": text }),
                                );
                            }
                        }
                        Some("tool_use") => {
                            if let Some(name) = item.get("name").and_then(Value::as_str) {
                                let payload = if should_forward_tool_input(name) {
                                    if let Some(input) = item.get("input") {
                                        let mut enriched = input.clone();
                                        let is_ocad_slicer = (name.ends_with("slicer_slice")
                                            || name.ends_with("slicer_send_to_plate"))
                                            && enriched
                                                .get("target")
                                                .and_then(Value::as_str)
                                                != Some("headless");
                                        let is_pancake_slicer = name.ends_with("__slice_model")
                                            || name.ends_with("__workspace");
                                        if is_ocad_slicer || is_pancake_slicer {
                                            let effective_pid = enriched
                                                .get("project_id")
                                                .or_else(|| enriched.get("project"))
                                                .and_then(Value::as_str)
                                                .map(str::trim)
                                                .filter(|s| !s.is_empty())
                                                .map(str::to_string)
                                                .unwrap_or_else(|| default_pancake_id.to_string());
                                            if let Some(obj) = enriched.as_object_mut() {
                                                obj.insert(
                                                    "pancake_project_id".to_string(),
                                                    Value::String(effective_pid.clone()),
                                                );
                                            }
                                            if is_ocad_slicer {
                                                *synced_pancake_id = Some(effective_pid);
                                            }
                                        }
                                        json!({ "type": "tool", "name": name, "input": enriched })
                                    } else {
                                        json!({ "type": "tool", "name": name })
                                    }
                                } else {
                                    json!({ "type": "tool", "name": name })
                                };
                                emit_chat(events, project, request_id, payload);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        Some("content_block_delta")
            if val
                .get("delta")
                .and_then(|d| d.get("type"))
                .and_then(Value::as_str)
                == Some("text_delta") =>
        {
            if let Some(text) = val
                .get("delta")
                .and_then(|d| d.get("text"))
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
            {
                emit_chat(
                    events,
                    project,
                    request_id,
                    json!({ "type": "text", "text": text }),
                );
            }
        }
        Some("result") if val.get("is_error").and_then(Value::as_bool) == Some(true) => {
            let message = val
                .get("result")
                .and_then(Value::as_str)
                .or_else(|| val.get("error").and_then(Value::as_str))
                .unwrap_or("unknown error");
            emit_chat(
                events,
                project,
                request_id,
                json!({ "type": "error", "message": message }),
            );
        }
        Some("error") => {
            let message = val
                .get("error")
                .and_then(|e| {
                    e.get("data")
                        .and_then(|d| d.get("message"))
                        .or_else(|| e.get("message"))
                        .or(Some(e))
                })
                .and_then(Value::as_str)
                .or_else(|| val.get("message").and_then(Value::as_str))
                .unwrap_or("unknown error");
            emit_chat(
                events,
                project,
                request_id,
                json!({ "type": "error", "message": message }),
            );
        }
        _ => {}
    }
}

pub async fn chat_info_handler(State(state): State<AppState>) -> Response {
    let available = state.chat.is_available();
    let models = vec![
        ChatModelInfo {
            id: "sonnet".to_string(),
            display_name: "Sonnet".to_string(),
        },
        ChatModelInfo {
            id: "opus".to_string(),
            display_name: "Opus".to_string(),
        },
        ChatModelInfo {
            id: "haiku".to_string(),
            display_name: "Haiku".to_string(),
        },
    ];
    (
        StatusCode::OK,
        Json(json!({ "available": available, "models": models })),
    )
        .into_response()
}

pub async fn get_chat_handler(
    State(state): State<AppState>,
    AxumPath(project): AxumPath<String>,
) -> Response {
    let project_dir = match state.workspace.project_dir(&project) {
        Ok(d) => d,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("{e:#}") })),
            )
                .into_response();
        }
    };
    let streaming = state.chat.is_streaming(&project);
    let session_id = state.chat.get_session(&project);
    let messages = match session_id.as_deref() {
        Some(sid) => claude_projects_dir()
            .and_then(|root| find_claude_transcript_path(sid, &project_dir, &root))
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map(|content| parse_claude_jsonl_messages(&content))
            .unwrap_or_default(),
        None => Vec::new(),
    };
    (
        StatusCode::OK,
        Json(json!({
            "session_id": session_id,
            "messages": messages,
            "streaming": streaming,
        })),
    )
        .into_response()
}

pub async fn send_chat_handler(
    State(state): State<AppState>,
    AxumPath(project): AxumPath<String>,
    Json(body): Json<SendChatRequest>,
) -> Response {
    let project_dir = match state.workspace.project_dir(&project) {
        Ok(d) if d.is_dir() => d,
        Ok(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "project not found" })),
            )
                .into_response();
        }
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("{e:#}") })),
            )
                .into_response();
        }
    };

    let Some(claude_bin) = state.chat.find_claude_binary() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "claude binary not found; set OCAD_CLAUDE or install Claude Code" })),
        )
            .into_response();
    };

    let Some(turn_guard) = state.chat.try_begin_turn(&project) else {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "chat stream already active for this project" })),
        )
            .into_response();
    };

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let request_id = format!("req-{nanos}");
    let request_id_resp = request_id.clone();

    let state_bg = state.clone();
    let project_bg = project.clone();

    tokio::task::spawn_blocking(move || {
        let active_file = body
            .active_file
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("main.ml");
        let active_mode = body
            .active_mode
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("code");
        let pancake_project_id = state_bg
            .workspace
            .get_project(&project_bg)
            .ok()
            .flatten()
            .and_then(|p| p.pancake_project_id)
            .unwrap_or_else(|| format!("ocad-{}", crate::pancake::sanitize_id(&project_bg)));
        let sys_prompt = format!(
            "You are working inside the OCAD project `{project_bg}` at `{}`. The active file is `{active_file}` (mode: {active_mode}). The foreground PancakeSlicer project ID is `{pancake_project_id}`. PancakeSlicer's native MCP server (`mcp__pancakeslicer__*`) is connected for inspecting, editing, and slicing the foreground project `{pancake_project_id}` (including `workspace`, `projects`, `list_profiles`, `resolve_profiles`, `library`, `printer_ams`, `slice_model`, and related tools). Use `mcp__ocad__slicer_send_to_plate` to render and upload OCAD/OpenSCAD models to the foreground plate. Edit files in this directory directly when making changes, and use the `mcp__ocad__*` tools when helpful. Before writing or restructuring a model, call the `dsl_guide` tool. You can switch the user's visible viewport tab between `design`, `slice`, and `print` with `mcp__ocad__set_viewport` (for example, switch to `slice` once slicing finishes).",
            project_dir.display()
        );

        let mut cmd = Command::new(&claude_bin);
        cmd.args([
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--permission-mode",
            "dontAsk",
            "--allowedTools",
            "Read,Edit,Write,Glob,Grep,WebSearch,WebFetch,mcp__ocad__*,mcp__pancakeslicer__*",
            "--strict-mcp-config",
            "--append-system-prompt",
            &sys_prompt,
        ]);
        if let Some(m) = body
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cmd.args(["--model", m]);
        }
        if state_bg.config.mcp.exists() {
            if let Ok(mcp_json) = serde_json::to_string(&build_mcp_config(&state_bg.config)) {
                cmd.args(["--mcp-config", &mcp_json]);
            }
        }
        let resume_id = body
            .session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| state_bg.chat.get_session(&project_bg));
        if let Some(sid) = resume_id.as_deref() {
            cmd.args(["--resume", sid]);
        }

        cmd.current_dir(&project_dir);
        cmd.env("OCAD_WORKSPACE_DIR", state_bg.workspace.root());
        if let Some(ref url) = state_bg.config.pancake_url {
            cmd.env("PANCAKE_URL", url);
            cmd.env("PANCAKE_PROJECT_ID", &pancake_project_id);
        }
        if let Some(ref tok) = state_bg.config.pancake_token {
            cmd.env("PANCAKE_TOKEN", tok);
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                emit_chat(
                    &state_bg.events,
                    &project_bg,
                    &request_id,
                    json!({ "type": "error", "message": format!("spawning claude: {e}") }),
                );
                emit_chat(
                    &state_bg.events,
                    &project_bg,
                    &request_id,
                    json!({ "type": "finished" }),
                );
                return;
            }
        };

        let _turn_guard = turn_guard;
        let pid = child.id();
        if !_turn_guard.set_pid(pid) {
            kill_pid(pid);
            let _ = child.wait();
            return;
        }

        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(body.prompt.as_bytes());
        }

        let stderr_handle = child.stderr.take().map(|mut stderr| {
            std::thread::spawn(move || {
                let mut buf = String::new();
                let _ = stderr.read_to_string(&mut buf);
                buf
            })
        });

        let mut last_session_id: Option<String> = None;
        let mut synced_pancake_id: Option<String> = None;
        if let Some(stdout) = child.stdout.take() {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                let prev = last_session_id.clone();
                let prev_pancake = synced_pancake_id.clone();
                handle_stream_line(
                    &state_bg.events,
                    &project_bg,
                    &request_id,
                    &line,
                    &pancake_project_id,
                    &mut last_session_id,
                    &mut synced_pancake_id,
                );
                if last_session_id != prev {
                    if let Some(sid) = last_session_id.as_deref() {
                        state_bg.chat.save_session(&project_bg, sid);
                    }
                }
                if synced_pancake_id != prev_pancake {
                    if let Some(pid) = synced_pancake_id.as_deref() {
                        let _ = state_bg.workspace.set_pancake_project_id(&project_bg, pid);
                    }
                }
            }
        }

        let status = child.wait();
        let stderr_text = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        drop(_turn_guard);

        match status {
            Ok(s) if s.success() => {
                emit_chat(
                    &state_bg.events,
                    &project_bg,
                    &request_id,
                    json!({ "type": "finished" }),
                );
            }
            Ok(s) => {
                let msg = if stderr_text.trim().is_empty() {
                    format!("claude exited with status {s}")
                } else {
                    stderr_text
                };
                emit_chat(
                    &state_bg.events,
                    &project_bg,
                    &request_id,
                    json!({ "type": "error", "message": msg }),
                );
                emit_chat(
                    &state_bg.events,
                    &project_bg,
                    &request_id,
                    json!({ "type": "finished" }),
                );
            }
            Err(e) => {
                emit_chat(
                    &state_bg.events,
                    &project_bg,
                    &request_id,
                    json!({ "type": "error", "message": format!("waiting for claude: {e}") }),
                );
                emit_chat(
                    &state_bg.events,
                    &project_bg,
                    &request_id,
                    json!({ "type": "finished" }),
                );
            }
        }

        state_bg.manyfold.schedule_push(project_bg, true);
    });

    (
        StatusCode::ACCEPTED,
        Json(json!({ "request_id": request_id_resp })),
    )
        .into_response()
}

pub async fn stop_chat_handler(
    State(state): State<AppState>,
    AxumPath(project): AxumPath<String>,
) -> Response {
    let stopped = state.chat.stop_project(&project);
    if stopped {
        emit_chat(
            &state.events,
            &project,
            "stop",
            json!({ "type": "finished" }),
        );
    }
    (StatusCode::OK, Json(json!({ "stopped": stopped }))).into_response()
}

pub async fn reset_chat_handler(
    State(state): State<AppState>,
    AxumPath(project): AxumPath<String>,
) -> Response {
    let _ = state.chat.stop_project(&project);
    state.chat.clear_session(&project);
    (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> AppConfig {
        AppConfig {
            listen: "127.0.0.1:0".to_string(),
            workspace_dir: PathBuf::from("/tmp/ocad-chat-test-ws"),
            data_dir: PathBuf::from("/tmp/ocad-chat-test-data"),
            static_dir: PathBuf::from("/tmp/ocad-web"),
            engine: PathBuf::from("/tmp/ocad-engine"),
            lib: PathBuf::from("/tmp/ocad-lib"),
            mcp: PathBuf::from("/tmp/ocad-mcp"),
            auth_token: None,
            pancake_url: None,
            pancake_token: None,
            bambuddy_url: None,
            manyfold_url: None,
            manyfold_client_id: None,
            manyfold_client_secret: None,
            manyfold_ocad_mime: "text/x-ocad".to_string(),
            claude_bin: None,
        }
    }

    #[test]
    fn turn_guard_prevents_concurrent_turns_and_releases_on_drop() {
        let mgr = ChatManager::new(test_config());
        assert!(!mgr.is_streaming("alpha"));

        let guard_a = mgr.try_begin_turn("alpha").expect("first turn succeeds");
        assert!(mgr.is_streaming("alpha"));
        assert!(mgr.try_begin_turn("alpha").is_none());

        let guard_b = mgr
            .try_begin_turn("beta")
            .expect("independent project succeeds");
        assert!(guard_a.set_pid(1234));
        assert!(guard_b.set_pid(5678));

        drop(guard_a);
        assert!(!mgr.is_streaming("alpha"));
        assert!(mgr.is_streaming("beta"));

        let guard_a2 = mgr
            .try_begin_turn("alpha")
            .expect("turn allowed after previous drop");
        assert!(mgr.stop_project("alpha"));
        assert!(!guard_a2.set_pid(9999));
        assert!(!mgr.is_streaming("alpha"));
    }

    #[test]
    fn should_forward_tool_input_matches_ui_suffixes() {
        assert!(should_forward_tool_input("set_viewport"));
        assert!(should_forward_tool_input("mcp__ocad__set_viewport"));
        assert!(should_forward_tool_input("mcp__ocad__slicer_slice"));
        assert!(should_forward_tool_input("mcp__ocad__slicer_send_to_plate"));
        assert!(!should_forward_tool_input("mcp__ocad__slicer_settings"));
        assert!(!should_forward_tool_input("mcp__ocad__slicer_filaments"));
        assert!(!should_forward_tool_input("mcp__ocad__slicer_objects"));
        assert!(!should_forward_tool_input("mcp__ocad__render"));
        assert!(!should_forward_tool_input("set_viewport_extra"));
    }

    #[test]
    fn build_mcp_config_adds_pancakeslicer_http_server_when_configured() {
        let mut cfg = test_config();
        let without = build_mcp_config(&cfg);
        assert!(without.pointer("/mcpServers/ocad").is_some());
        assert!(without.pointer("/mcpServers/pancakeslicer").is_none());

        cfg.pancake_token = Some("orphan-token".to_string());
        let token_only = build_mcp_config(&cfg);
        assert!(token_only.pointer("/mcpServers/pancakeslicer").is_none());

        cfg.pancake_url = Some("http://localhost:8080/".to_string());
        cfg.pancake_token = None;
        let url_only = build_mcp_config(&cfg);
        assert_eq!(
            url_only.pointer("/mcpServers/pancakeslicer"),
            Some(&json!({
                "type": "http",
                "url": "http://localhost:8080/mcp"
            }))
        );

        cfg.pancake_url = Some("  http://localhost:8080///  ".to_string());
        cfg.pancake_token = Some("  secret-tok  ".to_string());
        let with_auth = build_mcp_config(&cfg);
        assert_eq!(
            with_auth.pointer("/mcpServers/pancakeslicer"),
            Some(&json!({
                "type": "http",
                "url": "http://localhost:8080/mcp",
                "headers": {
                    "Authorization": "Bearer secret-tok"
                }
            }))
        );
    }

    #[test]
    fn active_claude_branch_follows_parent_chain_and_handles_cycles() {
        let ordered = vec![
            json!({ "type": "user", "uuid": "u1" }),
            json!({ "type": "assistant", "uuid": "a-old", "parentUuid": "u1" }),
            json!({ "type": "assistant", "uuid": "a1", "parentUuid": "u1" }),
            json!({ "type": "user", "uuid": "u2", "parentUuid": "a1" }),
        ];
        let mut by_uuid = HashMap::new();
        for (idx, item) in ordered.iter().enumerate() {
            if let Some(u) = item.get("uuid").and_then(Value::as_str) {
                by_uuid.insert(u.to_string(), idx);
            }
        }
        assert_eq!(active_claude_branch(&ordered, &by_uuid), vec![0, 2, 3]);

        let cyclic = vec![
            json!({ "type": "user", "uuid": "c1", "parentUuid": "c2" }),
            json!({ "type": "assistant", "uuid": "c2", "parentUuid": "c1" }),
        ];
        let mut cyclic_map = HashMap::new();
        cyclic_map.insert("c1".to_string(), 0);
        cyclic_map.insert("c2".to_string(), 1);
        assert_eq!(active_claude_branch(&cyclic, &cyclic_map), vec![0, 1]);

        let no_uuid = vec![
            json!({ "type": "user" }),
            json!({ "type": "assistant" }),
        ];
        assert_eq!(active_claude_branch(&no_uuid, &HashMap::new()), vec![0, 1]);
    }

    #[test]
    fn parse_claude_jsonl_messages_merges_assistant_text_and_filters_branches() {
        let input = [
            json!({ "type": "user", "uuid": "u1", "message": { "content": "Hello" } }).to_string(),
            "not json".to_string(),
            json!({ "type": "assistant", "uuid": "side", "parentUuid": "u1", "isSidechain": true, "message": { "content": [{ "type": "text", "text": "skip" }] } }).to_string(),
            json!({ "type": "user", "uuid": "meta", "parentUuid": "u1", "isMeta": true, "message": { "content": "meta" } }).to_string(),
            json!({ "type": "assistant", "uuid": "a1", "parentUuid": "meta", "message": { "content": [{ "type": "text", "text": "Part 1 " }, { "type": "text", "text": "Part 2" }] } }).to_string(),
            json!({ "type": "assistant", "uuid": "a2", "parentUuid": "a1", "message": { "content": [{ "type": "tool_use", "name": "render" }] } }).to_string(),
            json!({ "type": "user", "uuid": "u2", "parentUuid": "a2", "message": { "content": [{ "type": "text", "text": "Line A" }, { "type": "text", "text": "Line B" }] } }).to_string(),
        ]
        .join("\n");

        let msgs = parse_claude_jsonl_messages(&input);
        assert_eq!(
            msgs,
            vec![
                ChatThreadMessage {
                    role: "user".to_string(),
                    text: "Hello".to_string(),
                },
                ChatThreadMessage {
                    role: "assistant".to_string(),
                    text: "Part 1 Part 2".to_string(),
                },
                ChatThreadMessage {
                    role: "tool".to_string(),
                    text: "Tool: render".to_string(),
                },
                ChatThreadMessage {
                    role: "user".to_string(),
                    text: "Line A\nLine B".to_string(),
                },
            ]
        );
    }

    #[test]
    fn handle_stream_line_emits_expected_events() {
        let events = EventHub::new();
        let mut rx = events.subscribe();
        let mut last_sid = None;
        let mut synced_pid = None;

        let drain = |rx: &mut tokio::sync::broadcast::Receiver<ServerEvent>| -> Vec<Value> {
            let mut out = Vec::new();
            while let Ok(ServerEvent::Chat { event, .. }) = rx.try_recv() {
                out.push(event);
            }
            out
        };

        let assistant_line = json!({
            "session_id": "s-1",
            "type": "assistant",
            "message": {
                "content": [
                    { "type": "text", "text": "hi" },
                    { "type": "tool_use", "name": "mcp__ocad__set_viewport", "input": { "tab": "slice" } },
                    { "type": "tool_use", "name": "mcp__ocad__slicer_slice", "input": { "printer": "P1S" } },
                    { "type": "tool_use", "name": "mcp__ocad__render", "input": { "secret": true } }
                ]
            }
        })
        .to_string();
        handle_stream_line(
            &events,
            "proj",
            "req-1",
            &assistant_line,
            "ocad-proj",
            &mut last_sid,
            &mut synced_pid,
        );
        handle_stream_line(
            &events,
            "proj",
            "req-1",
            &json!({ "session_id": "s-1", "type": "content_block_delta", "delta": { "type": "text_delta", "text": "!" } }).to_string(),
            "ocad-proj",
            &mut last_sid,
            &mut synced_pid,
        );
        handle_stream_line(
            &events,
            "proj",
            "req-1",
            &json!({ "type": "result", "is_error": true, "result": "boom" }).to_string(),
            "ocad-proj",
            &mut last_sid,
            &mut synced_pid,
        );
        handle_stream_line(
            &events,
            "proj",
            "req-1",
            &json!({ "type": "error", "error": { "data": { "message": "bad" } } }).to_string(),
            "ocad-proj",
            &mut last_sid,
            &mut synced_pid,
        );

        let emitted = drain(&mut rx);
        assert_eq!(last_sid.as_deref(), Some("s-1"));
        assert_eq!(synced_pid.as_deref(), Some("ocad-proj"));
        assert_eq!(
            emitted,
            vec![
                json!({ "type": "session", "session_id": "s-1" }),
                json!({ "type": "text", "text": "hi" }),
                json!({ "type": "tool", "name": "mcp__ocad__set_viewport", "input": { "tab": "slice" } }),
                json!({ "type": "tool", "name": "mcp__ocad__slicer_slice", "input": { "printer": "P1S", "pancake_project_id": "ocad-proj" } }),
                json!({ "type": "tool", "name": "mcp__ocad__render" }),
                json!({ "type": "text", "text": "!" }),
                json!({ "type": "error", "message": "boom" }),
                json!({ "type": "error", "message": "bad" }),
            ]
        );
    }
}
