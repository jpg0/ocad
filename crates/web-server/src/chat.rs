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

pub struct ChatManager {
    config: AppConfig,
    active_pids: Arc<Mutex<HashMap<String, u32>>>,
    sessions_lock: Mutex<()>,
}

impl ChatManager {
    pub fn new(config: AppConfig) -> Self {
        Self {
            config,
            active_pids: Arc::new(Mutex::new(HashMap::new())),
            sessions_lock: Mutex::new(()),
        }
    }

    pub fn is_available(&self) -> bool {
        self.find_claude_binary().is_some()
    }

    pub fn is_streaming(&self, project: &str) -> bool {
        self.active_pids
            .lock()
            .map(|m| m.contains_key(project))
            .unwrap_or(false)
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
        let pid = self
            .active_pids
            .lock()
            .ok()
            .and_then(|mut m| m.remove(project));
        let Some(pid) = pid else {
            return false;
        };
        kill_pid(pid);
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
    let mut args = vec![
        "--engine".to_string(),
        config.engine.to_string_lossy().into_owned(),
        "--lib".to_string(),
        config.lib.to_string_lossy().into_owned(),
        "--index".to_string(),
        config.index_path().to_string_lossy().into_owned(),
    ];
    let _ = &mut args;
    json!({
        "mcpServers": {
            "ocad": {
                "command": config.mcp.to_string_lossy(),
                "args": args
            }
        }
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
    last_session_id: &mut Option<String>,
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
                                let include_input = name.ends_with("set_viewport")
                                    || name.ends_with("slicer_slice")
                                    || name.ends_with("slicer_send_to_plate");
                                let payload = if include_input {
                                    if let Some(input) = item.get("input") {
                                        json!({ "type": "tool", "name": name, "input": input })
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

    if state.chat.is_streaming(&project) {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "chat stream already active for this project" })),
        )
            .into_response();
    }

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
            "You are working inside the OCAD project `{project_bg}` at `{}`. The active file is `{active_file}` (mode: {active_mode}). The foreground PancakeSlicer project ID is `{pancake_project_id}`. Prefer the UI session (`target: \"ui\"`, the default) when calling `slicer_slice` or `slicer_send_to_plate`; use `target: \"headless\"` only when you intentionally want an isolated background run without changing the user's foreground model. Edit files in this directory directly when making changes, and use the `mcp__ocad__*` tools when helpful. Before writing or restructuring a model, call the `dsl_guide` tool. You can switch the user's visible viewport tab between `design`, `slice`, and `print` with `mcp__ocad__set_viewport` (for example, switch to `slice` once slicing finishes).",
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
            "Read,Edit,Write,Glob,Grep,WebSearch,WebFetch,mcp__ocad__*",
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

        let pid = child.id();
        if let Ok(mut map) = state_bg.chat.active_pids.lock() {
            map.insert(project_bg.clone(), pid);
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
        if let Some(stdout) = child.stdout.take() {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                let prev = last_session_id.clone();
                handle_stream_line(
                    &state_bg.events,
                    &project_bg,
                    &request_id,
                    &line,
                    &mut last_session_id,
                );
                if last_session_id != prev {
                    if let Some(sid) = last_session_id.as_deref() {
                        state_bg.chat.save_session(&project_bg, sid);
                    }
                }
            }
        }

        let status = child.wait();
        let stderr_text = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        if let Ok(mut map) = state_bg.chat.active_pids.lock() {
            if map.get(&project_bg).copied() == Some(pid) {
                map.remove(&project_bg);
            }
        }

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
