use crate::paths::{home_dir, AppPaths};
use crate::AppState;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Emitter, State};

#[derive(Serialize)]
pub struct ChatModelInfo {
    pub id: String,
    pub display_name: String,
}

#[derive(Serialize)]
pub struct ChatHarnessInfo {
    pub id: String,
    pub display_name: String,
    pub available: bool,
    pub models: Vec<ChatModelInfo>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ChatThreadMessage {
    pub role: String,
    pub text: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ChatThreadPayload {
    pub session_id: String,
    pub messages: Vec<ChatThreadMessage>,
}

fn chat_sessions_store_path() -> Option<PathBuf> {
    let home = home_dir()?;
    Some(home.join(".ocad").join("chat-sessions.json"))
}

fn canonical_file_key(file_path: &str) -> String {
    std::fs::canonicalize(file_path)
        .unwrap_or_else(|_| PathBuf::from(file_path))
        .to_string_lossy()
        .into_owned()
}

fn chat_session_key(harness_id: &str, file_path: &str) -> String {
    format!("{harness_id}:{}", canonical_file_key(file_path))
}

fn load_chat_sessions_map() -> HashMap<String, String> {
    let Some(path) = chat_sessions_store_path() else {
        return HashMap::new();
    };
    let Ok(data) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    serde_json::from_str::<HashMap<String, String>>(&data).unwrap_or_default()
}

fn save_chat_session_id(harness_id: &str, file_path: &str, session_id: &str) {
    if session_id.trim().is_empty() || file_path.trim().is_empty() {
        return;
    }
    let Some(path) = chat_sessions_store_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut map = load_chat_sessions_map();
    map.insert(
        chat_session_key(harness_id, file_path),
        session_id.to_string(),
    );
    if let Ok(json) = serde_json::to_string_pretty(&map) {
        let _ = std::fs::write(path, json);
    }
}

fn lookup_chat_session_id(harness_id: &str, file_path: &str) -> Option<String> {
    let map = load_chat_sessions_map();
    let key = chat_session_key(harness_id, file_path);
    if let Some(sid) = map.get(&key).filter(|s| !s.trim().is_empty()) {
        return Some(sid.clone());
    }
    let raw_key = format!("{harness_id}:{file_path}");
    map.get(&raw_key)
        .filter(|s| !s.trim().is_empty())
        .cloned()
}

fn claude_projects_dir() -> Option<PathBuf> {
    let home = home_dir()?;
    Some(home.join(".claude").join("projects"))
}

fn encode_claude_project_dir(dir: &Path) -> String {
    dir.to_string_lossy()
        .replace(['/', '\\', ':'], "-")
}

fn find_claude_transcript_path(
    session_id: &str,
    file_path: &str,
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
    if let Some(parent) = Path::new(file_path).parent() {
        if !parent.as_os_str().is_empty() {
            let mut candidates = vec![parent.to_path_buf()];
            if let Ok(canonical) = std::fs::canonicalize(parent) {
                if canonical != parent {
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

#[tauri::command]
pub async fn load_chat_thread(
    file_path: String,
    harness_id: String,
) -> Result<Option<ChatThreadPayload>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(session_id) = lookup_chat_session_id(&harness_id, &file_path) else {
            return Ok(None);
        };
        let messages = if harness_id == "claude" {
            claude_projects_dir()
                .and_then(|root| find_claude_transcript_path(&session_id, &file_path, &root))
                .and_then(|path| std::fs::read_to_string(path).ok())
                .map(|content| parse_claude_jsonl_messages(&content))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(Some(ChatThreadPayload {
            session_id,
            messages,
        }))
    })
    .await
    .map_err(|e| format!("failed to join load_chat_thread: {e}"))?
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(target_os = "windows")]
fn windows_extensions() -> Vec<String> {
    if let Some(pathext) = std::env::var_os("PATHEXT") {
        let exts: Vec<String> = pathext
            .to_string_lossy()
            .split(';')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if !exts.is_empty() {
            return exts;
        }
    }
    vec![".exe".to_string(), ".cmd".to_string(), ".bat".to_string()]
}

fn probe_binary(base: &Path) -> Option<PathBuf> {
    if base.is_file() {
        return Some(base.to_path_buf());
    }
    #[cfg(target_os = "windows")]
    {
        for ext in windows_extensions() {
            let mut os = base.as_os_str().to_os_string();
            os.push(&ext);
            let with_ext = PathBuf::from(os);
            if with_ext.is_file() {
                return Some(with_ext);
            }
        }
    }
    None
}

fn find_binary(env_var: &str, bin_name: &str, home_subpaths: &[&str]) -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var(env_var) {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if path.is_file() {
                return Some(path);
            }
        }
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(home_path) = crate::paths::home_dir() {
        for sub in home_subpaths {
            candidates.push(home_path.join(sub));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        candidates.push(PathBuf::from("/opt/homebrew/bin").join(bin_name));
        candidates.push(PathBuf::from("/usr/local/bin").join(bin_name));
    }

    for candidate in candidates {
        if let Some(found) = probe_binary(&candidate) {
            return Some(found);
        }
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if let Some(found) = probe_binary(&dir.join(bin_name)) {
                return Some(found);
            }
        }
    }

    None
}

fn find_claude_binary() -> Option<PathBuf> {
    find_binary(
        "OCAD_CLAUDE",
        "claude",
        &[".local/bin/claude", ".claude/local/claude"],
    )
}

fn find_agy_binary() -> Option<PathBuf> {
    find_binary("OCAD_AGY", "agy", &[".local/bin/agy"])
}

fn find_opencode_binary() -> Option<PathBuf> {
    find_binary("OCAD_OPENCODE", "opencode", &[".local/bin/opencode"])
}

fn parse_models_output(output: &str) -> Vec<ChatModelInfo> {
    let mut models = Vec::new();
    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let split_idx = line.find('\t').or_else(|| line.find("  "));
        let (id, display_name) = match split_idx {
            Some(idx) => {
                let id = line[..idx].trim();
                let rest = line[idx..].trim();
                let display = if rest.is_empty() { id } else { rest };
                (id, display)
            }
            None => (line, line),
        };
        if !id.is_empty() {
            models.push(ChatModelInfo {
                id: id.to_string(),
                display_name: display_name.to_string(),
            });
        }
    }
    models
}

fn query_models(bin: &Path) -> Vec<ChatModelInfo> {
    let mut cmd = Command::new(bin);
    cmd.arg("models");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    match cmd.output() {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            parse_models_output(&stdout)
        }
        _ => Vec::new(),
    }
}

#[tauri::command]
pub async fn get_chat_harnesses() -> Result<Vec<ChatHarnessInfo>, String> {
    tauri::async_runtime::spawn_blocking(collect_chat_harnesses)
        .await
        .map_err(|e| e.to_string())
}

fn collect_chat_harnesses() -> Vec<ChatHarnessInfo> {
    let claude_available = find_claude_binary().is_some();
    let claude = ChatHarnessInfo {
        id: "claude".to_string(),
        display_name: "Claude Code".to_string(),
        available: claude_available,
        models: vec![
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
        ],
    };

    let agy_bin = find_agy_binary();
    let agy_models = agy_bin.as_deref().map(query_models).unwrap_or_default();
    let agy = ChatHarnessInfo {
        id: "agy".to_string(),
        display_name: "Agy".to_string(),
        available: agy_bin.is_some(),
        models: agy_models,
    };

    let opencode_bin = find_opencode_binary();
    let opencode_models = opencode_bin.as_deref().map(query_models).unwrap_or_default();
    let opencode = ChatHarnessInfo {
        id: "opencode".to_string(),
        display_name: "OpenCode".to_string(),
        available: opencode_bin.is_some(),
        models: opencode_models,
    };

    vec![claude, agy, opencode]
}

fn mcp_args(paths: &AppPaths) -> Vec<String> {
    vec![
        "--engine".to_string(),
        paths.engine.to_string_lossy().into_owned(),
        "--lib".to_string(),
        paths.lib.to_string_lossy().into_owned(),
        "--index".to_string(),
        paths.index_path.to_string_lossy().into_owned(),
    ]
}

fn build_mcp_servers_json(paths: &AppPaths) -> Value {
    json!({
        "mcpServers": {
            "ocad": {
                "command": paths.mcp.to_string_lossy(),
                "args": mcp_args(paths)
            }
        }
    })
}

fn build_opencode_mcp_json(paths: &AppPaths) -> Value {
    let mut command = vec![paths.mcp.to_string_lossy().into_owned()];
    command.extend(mcp_args(paths));
    json!({
        "mcp": {
            "ocad": {
                "type": "local",
                "command": command,
                "enabled": true
            }
        }
    })
}

#[cfg(windows)]
fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &dst_path)?;
        } else {
            std::fs::copy(entry.path(), dst_path)?;
        }
    }
    Ok(())
}

fn symlink_entries_except(src_dir: &Path, dst_dir: &Path, skip_name: &str) {
    let Ok(entries) = std::fs::read_dir(src_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy() == skip_name {
            continue;
        }
        let target = entry.path();
        let link_path = dst_dir.join(&name);
        #[cfg(unix)]
        {
            let _ = std::os::unix::fs::symlink(target, link_path);
        }
        #[cfg(windows)]
        {
            if target.is_dir() {
                if std::os::windows::fs::symlink_dir(&target, &link_path).is_err() {
                    let _ = copy_dir_recursive(&target, &link_path);
                }
            } else if std::os::windows::fs::symlink_file(&target, &link_path).is_err() {
                let _ = std::fs::copy(&target, &link_path);
            }
        }
    }
}

fn prepare_agy_temp_home(paths: &AppPaths) -> Result<TempDirGuard, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_home = std::env::temp_dir().join(format!("ocad-agy-{}-{nanos}", std::process::id()));
    let temp_gemini = temp_home.join(".gemini");
    let temp_config = temp_gemini.join("config");
    std::fs::create_dir_all(&temp_config)
        .map_err(|e| format!("creating agy temp home {}: {e}", temp_config.display()))?;

    let guard = TempDirGuard(temp_home);

    if let Some(real_home) = crate::paths::home_dir() {
        let real_gemini = real_home.join(".gemini");
        symlink_entries_except(&real_gemini, &temp_gemini, "config");
        symlink_entries_except(&real_gemini.join("config"), &temp_config, "mcp_config.json");
    }

    if paths.mcp.exists() {
        let mcp_json = serde_json::to_string_pretty(&build_mcp_servers_json(paths))
            .map_err(|e| format!("serializing agy mcp_config.json: {e}"))?;
        std::fs::write(temp_config.join("mcp_config.json"), mcp_json)
            .map_err(|e| format!("writing agy mcp_config.json: {e}"))?;
    }

    Ok(guard)
}

fn emit_event(app: &tauri::AppHandle, payload: Value) {
    let _ = app.emit("chat-event", payload);
}

fn emit_chat_events_from_line(
    app: &tauri::AppHandle,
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
            emit_event(app, json!({ "type": "session", "session_id": sid }));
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
                                emit_event(app, json!({ "type": "text", "text": text }));
                            }
                        }
                        Some("tool_use") => {
                            if let Some(name) = item.get("name").and_then(Value::as_str) {
                                emit_event(app, json!({ "type": "tool", "name": name }));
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
                emit_event(app, json!({ "type": "text", "text": text }));
            }
        }
        Some("text") => {
            let text = val
                .get("part")
                .and_then(|p| p.get("text"))
                .and_then(Value::as_str)
                .or_else(|| val.get("text").and_then(Value::as_str));
            if let Some(text) = text.filter(|t| !t.is_empty()) {
                emit_event(app, json!({ "type": "text", "text": text }));
            }
        }
        Some("tool_use") => {
            let name = val
                .get("part")
                .and_then(|p| p.get("tool").or_else(|| p.get("name")))
                .and_then(Value::as_str)
                .or_else(|| {
                    val.get("tool")
                        .or_else(|| val.get("name"))
                        .and_then(Value::as_str)
                });
            if let Some(name) = name {
                emit_event(app, json!({ "type": "tool", "name": name }));
            }
        }
        Some("result") if val.get("is_error").and_then(Value::as_bool) == Some(true) => {
            let message = val
                .get("result")
                .and_then(Value::as_str)
                .or_else(|| val.get("error").and_then(Value::as_str))
                .unwrap_or("unknown error");
            emit_event(app, json!({ "type": "error", "message": message }));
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
            emit_event(app, json!({ "type": "error", "message": message }));
        }
        _ => {}
    }
}

#[tauri::command]
pub async fn send_chat_message(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    prompt: String,
    file_path: String,
    harness_id: Option<String>,
    model: Option<String>,
    session_id: Option<String>,
) -> Result<(), String> {
    let paths = state.paths.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let harness = harness_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("claude");

        let sys_prompt = format!(
            "You are editing the OCAD model file at `{file_path}`. Edit that file on disk directly when making changes, and use the `mcp__ocad__*` tools when helpful. Before writing or restructuring a model, call the `dsl_guide` tool."
        );

        let mut _temp_home_guard: Option<TempDirGuard> = None;
        let mut stdin_payload: Option<String> = None;

        let (bin_path, mut cmd) = match harness {
            "claude" => {
                let bin = find_claude_binary()
                    .ok_or_else(|| "claude binary not found; set OCAD_CLAUDE or install Claude Code".to_string())?;
                let mut cmd = Command::new(&bin);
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
                if let Some(m) = model.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    cmd.args(["--model", m]);
                }
                if paths.mcp.exists() {
                    let mcp_json = serde_json::to_string(&build_mcp_servers_json(&paths))
                        .map_err(|e| format!("serializing mcp config: {e}"))?;
                    cmd.args(["--mcp-config", &mcp_json]);
                }
                if let Some(sid) = session_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    cmd.args(["--resume", sid]);
                }
                stdin_payload = Some(prompt);
                (bin, cmd)
            }
            "agy" => {
                let bin = find_agy_binary()
                    .ok_or_else(|| "agy binary not found; set OCAD_AGY or install agy".to_string())?;
                let guard = prepare_agy_temp_home(&paths)?;
                let mut cmd = Command::new(&bin);
                cmd.env("HOME", &guard.0);
                cmd.env("USERPROFILE", &guard.0);
                _temp_home_guard = Some(guard);
                cmd.args(["--output-format", "stream-json", "--dangerously-skip-permissions"]);
                if let Some(m) = model.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    cmd.args(["--model", m]);
                }
                if let Some(sid) = session_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    cmd.args(["--resume", sid]);
                }
                cmd.arg(format!("-p={sys_prompt}\n\n{prompt}"));
                (bin, cmd)
            }
            "opencode" => {
                let bin = find_opencode_binary()
                    .ok_or_else(|| "opencode binary not found; set OCAD_OPENCODE or install OpenCode".to_string())?;
                let mut cmd = Command::new(&bin);
                cmd.args(["run", "--standalone", "--format", "json", "--auto"]);
                if let Some(m) = model.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    cmd.args(["--model", m]);
                }
                if let Some(sid) = session_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    cmd.args(["--session", sid]);
                }
                if paths.mcp.exists() {
                    let mcp_json = serde_json::to_string(&build_opencode_mcp_json(&paths))
                        .map_err(|e| format!("serializing opencode mcp config: {e}"))?;
                    cmd.env("OPENCODE_CONFIG_CONTENT", mcp_json);
                }
                cmd.arg(format!("{sys_prompt}\n\n{prompt}"));
                (bin, cmd)
            }
            other => return Err(format!("unsupported chat harness: {other}")),
        };

        if let Some(parent) = Path::new(&file_path).parent() {
            if !parent.as_os_str().is_empty() && parent.exists() {
                cmd.current_dir(parent);
            }
        }

        if stdin_payload.is_some() {
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("spawning {harness} ({}): {e}", bin_path.display()))?;

        if let Some(payload) = stdin_payload {
            if let Some(mut stdin) = child.stdin.take() {
                stdin
                    .write_all(payload.as_bytes())
                    .map_err(|e| format!("writing prompt to {harness} stdin: {e}"))?;
            }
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
            for line in reader.lines() {
                match line {
                    Ok(line) => {
                        let prev = last_session_id.clone();
                        emit_chat_events_from_line(&app, &line, &mut last_session_id);
                        if last_session_id != prev {
                            if let Some(sid) = last_session_id.as_deref() {
                                save_chat_session_id(harness, &file_path, sid);
                            }
                        }
                    }
                    Err(e) => return Err(format!("reading {harness} stdout: {e}")),
                }
            }
        }

        let status = child
            .wait()
            .map_err(|e| format!("waiting for {harness} process: {e}"))?;

        let stderr_text = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        if status.success() {
            emit_event(&app, json!({ "type": "finished" }));
            Ok(())
        } else {
            let err_msg = if stderr_text.trim().is_empty() {
                format!("{harness} exited with status {status}")
            } else {
                stderr_text
            };
            emit_event(&app, json!({ "type": "error", "message": &err_msg }));
            emit_event(&app, json!({ "type": "finished" }));
            Err(err_msg)
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_claude_jsonl_active_branch_and_skips_sidechains() {
        let jsonl = [
            r#"{"type":"user","uuid":"u1","parentUuid":null,"message":{"role":"user","content":"Make a cube"}}"#,
            r#"{"type":"assistant","uuid":"a1-old","parentUuid":"u1","message":{"role":"assistant","content":[{"type":"text","text":"Old branch"}]}}"#,
            r#"{"type":"assistant","uuid":"a1","parentUuid":"u1","message":{"role":"assistant","content":[{"type":"tool_use","name":"Read"},{"type":"text","text":"Done!"}]}}"#,
            r#"{"type":"user","uuid":"u-side","parentUuid":"a1","isSidechain":true,"message":{"role":"user","content":"Sidechain"}}"#,
            r#"{"type":"user","uuid":"u-meta","parentUuid":"a1","isMeta":true,"message":{"role":"user","content":"Meta"}}"#,
            r#"{"type":"user","uuid":"u2","parentUuid":"u-meta","message":{"role":"user","content":[{"type":"text","text":"Make it taller"}]}}"#,
            r#"{"type":"assistant","uuid":"a2","parentUuid":"u2","message":{"role":"assistant","content":[{"type":"text","text":"Increased height."}]}}"#,
        ]
        .join("\n");

        let messages = parse_claude_jsonl_messages(&jsonl);
        assert_eq!(
            messages,
            vec![
                ChatThreadMessage {
                    role: "user".to_string(),
                    text: "Make a cube".to_string(),
                },
                ChatThreadMessage {
                    role: "tool".to_string(),
                    text: "Tool: Read".to_string(),
                },
                ChatThreadMessage {
                    role: "assistant".to_string(),
                    text: "Done!".to_string(),
                },
                ChatThreadMessage {
                    role: "user".to_string(),
                    text: "Make it taller".to_string(),
                },
                ChatThreadMessage {
                    role: "assistant".to_string(),
                    text: "Increased height.".to_string(),
                },
            ]
        );
    }

    #[test]
    fn finds_claude_transcript_in_encoded_project_dir() {
        let root = std::env::temp_dir().join(format!(
            "ocad-claude-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let doc_dir = root.join("parts");
        let projects_root = root.join("projects");
        std::fs::create_dir_all(&doc_dir).unwrap();
        let encoded = encode_claude_project_dir(&doc_dir);
        let project_dir = projects_root.join(encoded);
        std::fs::create_dir_all(&project_dir).unwrap();
        let transcript = project_dir.join("sess-123.jsonl");
        std::fs::write(&transcript, "{}\n").unwrap();

        let doc_file = doc_dir.join("box.ml");
        let found = find_claude_transcript_path(
            "sess-123",
            &doc_file.to_string_lossy(),
            &projects_root,
        );
        assert_eq!(found.as_deref(), Some(transcript.as_path()));
        let _ = std::fs::remove_dir_all(&root);
    }
}
