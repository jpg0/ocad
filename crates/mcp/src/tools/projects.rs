use crate::model::Renderer;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Default, Deserialize)]
pub struct ProjectIndex {
    #[serde(default)]
    pub projects: Vec<ProjectEntry>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ProjectEntry {
    pub path: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub open: bool,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub is_edited: bool,
    #[serde(default)]
    pub is_scratch: bool,
    #[serde(default)]
    pub recent: bool,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub transcript_path: Option<String>,
    #[serde(default)]
    pub buffer: Option<String>,
}

#[derive(Debug, Serialize)]
struct ProjectSummary {
    path: String,
    name: String,
    language: String,
    open: bool,
    active: bool,
    is_edited: bool,
    is_scratch: bool,
    recent: bool,
    session_id: Option<String>,
    has_chat: bool,
    last_modified: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatTurn {
    pub index: usize,
    pub role: String,
    pub text: String,
    pub timestamp: Option<String>,
}

#[derive(Debug, Serialize)]
struct SearchMatch {
    path: String,
    name: String,
    session_id: Option<String>,
    turn_index: usize,
    role: String,
    snippet: String,
}

pub fn list_projects(renderer: &Renderer, args: &Map<String, Value>) -> Result<Value> {
    let include_cwd = super::boolean(args, "include_cwd", true)?;
    let include_default_dir = super::boolean(args, "include_default_dir", true)?;
    let index = load_index(renderer.index_path.as_deref())?;

    let mut seen = HashSet::new();
    let mut items = Vec::new();

    for entry in &index.projects {
        let path = Path::new(&entry.path);
        let key = canonical_key(path);
        if !seen.insert(key) {
            continue;
        }
        let has_chat =
            resolve_transcript(entry.transcript_path.as_deref(), entry.session_id.as_deref())
                .is_some();
        items.push(ProjectSummary {
            path: entry.path.clone(),
            name: entry
                .name
                .clone()
                .unwrap_or_else(|| file_name_or_path(path)),
            language: entry
                .language
                .clone()
                .unwrap_or_else(|| infer_language(path).to_string()),
            open: entry.open,
            active: entry.active,
            is_edited: entry.is_edited,
            is_scratch: entry.is_scratch,
            recent: entry.recent,
            session_id: entry.session_id.clone(),
            has_chat,
            last_modified: modified_iso8601(path),
        });
    }

    if include_cwd {
        if let Ok(cwd) = std::env::current_dir() {
            scan_directory(&cwd, &mut seen, &mut items);
        }
    }

    if include_default_dir {
        let default_dir = workspace_dir().or_else(|| {
            home_dir().map(|home| home.join("Documents").join("OCAD").join("projects"))
        });
        if let Some(dir) = default_dir {
            if dir.is_dir() {
                scan_directory(&dir, &mut seen, &mut items);
            }
        }
    }

    items.sort_by(|a, b| {
        (!a.active, !a.open, !a.recent, a.name.to_lowercase(), &a.path).cmp(&(
            !b.active,
            !b.open,
            !b.recent,
            b.name.to_lowercase(),
            &b.path,
        ))
    });

    Ok(json!({ "projects": items }))
}

pub fn read_project_file(renderer: &Renderer, args: &Map<String, Value>) -> Result<Value> {
    let path_str = required_string(args, "path")?;
    let source_mode = optional_string(args, "source")?.unwrap_or("auto");
    if !matches!(source_mode, "auto" | "disk" | "buffer") {
        bail!("source must be one of \"auto\", \"disk\", or \"buffer\"");
    }

    let index = load_index(renderer.index_path.as_deref())?;
    let entry = find_entry_by_path(&index, path_str);
    let path = Path::new(path_str);

    if entry.is_none() && !has_model_extension(path) {
        bail!(
            "refusing to read {path_str}: only indexed projects or .ocad/.ml/.scad files may be read"
        );
    }

    if let Some(ws) = workspace_dir() {
        let ws_canon = std::fs::canonicalize(&ws).unwrap_or_else(|_| canonical_key(&ws));
        let target_canon = std::fs::canonicalize(path).unwrap_or_else(|_| canonical_key(path));
        if !target_canon.starts_with(&ws_canon) {
            bail!(
                "refusing to read {path_str}: path is outside workspace {}",
                ws_canon.display()
            );
        }
    }

    let disk_exists = path.exists();

    match source_mode {
        "buffer" => {
            let Some(entry) = entry else {
                bail!("no index entry for {path_str}");
            };
            let Some(buffer) = entry.buffer.as_ref() else {
                bail!("no unsaved buffer in index for {path_str}");
            };
            Ok(json!({
                "path": path_str,
                "source": "buffer",
                "content": buffer,
                "is_edited": entry.is_edited,
                "disk_exists": disk_exists
            }))
        }
        "disk" => {
            let content = std::fs::read_to_string(path)
                .with_context(|| format!("cannot read {path_str} from disk"))?;
            Ok(json!({
                "path": path_str,
                "source": "disk",
                "content": content,
                "is_edited": false,
                "disk_exists": true
            }))
        }
        _ => {
            if let Some(entry) = entry {
                if let Some(buffer) = entry.buffer.as_ref() {
                    return Ok(json!({
                        "path": path_str,
                        "source": "buffer",
                        "content": buffer,
                        "is_edited": entry.is_edited,
                        "disk_exists": disk_exists
                    }));
                }
            }
            let content = std::fs::read_to_string(path)
                .with_context(|| format!("cannot read {path_str} from disk"))?;
            Ok(json!({
                "path": path_str,
                "source": "disk",
                "content": content,
                "is_edited": false,
                "disk_exists": true
            }))
        }
    }
}

pub fn read_chat(renderer: &Renderer, args: &Map<String, Value>) -> Result<Value> {
    let path_arg = optional_string(args, "path")?;
    let session_arg = optional_string(args, "session_id")?;
    if path_arg.is_none() && session_arg.is_none() {
        bail!("either path or session_id is required");
    }

    let offset = super::integer(args, "offset", 0)?;
    let limit = super::integer(args, "limit", 50)?;
    let include_tools = super::boolean(args, "include_tools", false)?;

    let index = load_index(renderer.index_path.as_deref())?;
    let entry = path_arg
        .and_then(|p| find_entry_by_path(&index, p))
        .or_else(|| session_arg.and_then(|sid| find_entry_by_session(&index, sid)));

    let resolved_path = path_arg
        .map(str::to_string)
        .or_else(|| entry.map(|e| e.path.clone()));
    let resolved_session_id = session_arg
        .map(str::to_string)
        .or_else(|| entry.and_then(|e| e.session_id.clone()));

    let transcript_path = resolve_transcript(
        entry.and_then(|e| e.transcript_path.as_deref()),
        resolved_session_id.as_deref(),
    )
    .ok_or_else(|| anyhow::anyhow!("no chat transcript found for the requested project/session"))?;

    let turns = parse_transcript_turns(&transcript_path, include_tools)?;
    let total_turns = turns.len();
    let paged: Vec<ChatTurn> = turns.into_iter().skip(offset).take(limit).collect();

    Ok(json!({
        "path": resolved_path,
        "session_id": resolved_session_id,
        "total_turns": total_turns,
        "offset": offset,
        "limit": limit,
        "turns": paged
    }))
}

pub fn search_chats(renderer: &Renderer, args: &Map<String, Value>) -> Result<Value> {
    let query = required_string(args, "query")?;
    let limit = super::integer(args, "limit", 20)?;
    let query_lower = query.to_lowercase();

    let index = load_index(renderer.index_path.as_deref())?;
    let mut matches = Vec::new();

    if limit == 0 {
        return Ok(json!({ "query": query, "matches": matches }));
    }

    for entry in &index.projects {
        if matches.len() >= limit {
            break;
        }
        let Some(transcript_path) =
            resolve_transcript(entry.transcript_path.as_deref(), entry.session_id.as_deref())
        else {
            continue;
        };
        let Ok(turns) = parse_transcript_turns(&transcript_path, false) else {
            continue;
        };
        let name = entry
            .name
            .clone()
            .unwrap_or_else(|| file_name_or_path(Path::new(&entry.path)));

        for turn in turns {
            let text_lower = turn.text.to_lowercase();
            if let Some(pos) = text_lower.find(&query_lower) {
                let snippet = build_snippet(&turn.text, pos, query.len());
                matches.push(SearchMatch {
                    path: entry.path.clone(),
                    name: name.clone(),
                    session_id: entry.session_id.clone(),
                    turn_index: turn.index,
                    role: turn.role,
                    snippet,
                });
                if matches.len() >= limit {
                    break;
                }
            }
        }
    }

    Ok(json!({ "query": query, "matches": matches }))
}

fn load_index(index_path: Option<&Path>) -> Result<ProjectIndex> {
    let Some(path) = index_path else {
        return Ok(ProjectIndex::default());
    };
    if !path.exists() {
        return Ok(ProjectIndex::default());
    }
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read project index at {}", path.display()))?;
    serde_json::from_str(&raw)
        .with_context(|| format!("invalid project index JSON at {}", path.display()))
}

fn find_entry_by_path<'a>(index: &'a ProjectIndex, path_str: &str) -> Option<&'a ProjectEntry> {
    let target_key = canonical_key(Path::new(path_str));
    index
        .projects
        .iter()
        .find(|entry| entry.path == path_str || canonical_key(Path::new(&entry.path)) == target_key)
}

fn find_entry_by_session<'a>(index: &'a ProjectIndex, session_id: &str) -> Option<&'a ProjectEntry> {
    index
        .projects
        .iter()
        .find(|entry| entry.session_id.as_deref() == Some(session_id))
}

fn scan_directory(dir: &Path, seen: &mut HashSet<PathBuf>, items: &mut Vec<ProjectSummary>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| p.is_file() && has_model_extension(p))
        .collect();
    paths.sort();

    for path in paths {
        let key = canonical_key(&path);
        if !seen.insert(key.clone()) {
            continue;
        }
        let display_path = key.to_string_lossy().into_owned();
        items.push(ProjectSummary {
            path: display_path,
            name: file_name_or_path(&path),
            language: infer_language(&path).to_string(),
            open: false,
            active: false,
            is_edited: false,
            is_scratch: false,
            recent: false,
            session_id: None,
            has_chat: false,
            last_modified: modified_iso8601(&path),
        });
    }
}

fn resolve_transcript(
    transcript_path: Option<&str>,
    session_id: Option<&str>,
) -> Option<PathBuf> {
    if let Some(tp) = transcript_path {
        let p = PathBuf::from(tp);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(sid) = session_id {
        if let Some(found) = find_claude_transcript(sid) {
            return Some(found);
        }
    }
    None
}

fn find_claude_transcript(session_id: &str) -> Option<PathBuf> {
    if session_id.is_empty()
        || session_id.contains('/')
        || session_id.contains('\\')
        || session_id.contains("..")
    {
        return None;
    }
    let home = home_dir()?;
    let projects_dir = home.join(".claude").join("projects");
    let entries = std::fs::read_dir(projects_dir).ok()?;
    let file_name = format!("{session_id}.jsonl");
    for entry in entries.flatten() {
        let candidate = entry.path().join(&file_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

struct ParsedNode {
    uuid: Option<String>,
    parent_uuid: Option<String>,
    is_sidechain: bool,
    is_meta: bool,
    role: Option<String>,
    timestamp: Option<String>,
    content: Option<Value>,
}

pub fn parse_transcript_turns(path: &Path, include_tools: bool) -> Result<Vec<ChatTurn>> {
    let file = File::open(path)
        .with_context(|| format!("cannot open transcript {}", path.display()))?;
    let reader = BufReader::new(file);

    let mut nodes = Vec::new();
    let mut by_uuid: HashMap<String, usize> = HashMap::new();

    for line in reader.lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let is_sidechain = val
            .get("isSidechain")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let is_meta = val.get("isMeta").and_then(Value::as_bool).unwrap_or(false);
        let uuid = val.get("uuid").and_then(Value::as_str).map(str::to_string);
        let parent_uuid = val
            .get("parentUuid")
            .and_then(Value::as_str)
            .map(str::to_string);
        let node_type = val.get("type").and_then(Value::as_str);
        let message = val.get("message");
        let role = message
            .and_then(|m| m.get("role"))
            .and_then(Value::as_str)
            .or(node_type)
            .filter(|r| *r == "user" || *r == "assistant")
            .map(str::to_string);
        let timestamp = val
            .get("timestamp")
            .and_then(Value::as_str)
            .map(str::to_string);
        let content = message.and_then(|m| m.get("content")).cloned();

        let idx = nodes.len();
        if let Some(ref u) = uuid {
            by_uuid.insert(u.clone(), idx);
        }
        nodes.push(ParsedNode {
            uuid,
            parent_uuid,
            is_sidechain,
            is_meta,
            role,
            timestamp,
            content,
        });
    }

    let last_active_idx = nodes.iter().rposition(|n| {
        !n.is_sidechain
            && !n.is_meta
            && matches!(n.role.as_deref(), Some("user" | "assistant"))
            && n.content.is_some()
    });

    let Some(tip_idx) = last_active_idx else {
        return Ok(Vec::new());
    };

    let branch_indices: Vec<usize> = if nodes[tip_idx].uuid.is_some() {
        let mut chain = Vec::new();
        let mut visited = HashSet::new();
        let mut current = Some(tip_idx);
        while let Some(idx) = current {
            if !visited.insert(idx) {
                break;
            }
            chain.push(idx);
            current = nodes[idx]
                .parent_uuid
                .as_ref()
                .and_then(|p| by_uuid.get(p).copied());
        }
        chain.reverse();
        chain
    } else {
        (0..nodes.len()).collect()
    };

    let mut turns = Vec::new();
    for idx in branch_indices {
        let node = &nodes[idx];
        if node.is_sidechain || node.is_meta {
            continue;
        }
        let Some(role) = node.role.as_deref() else {
            continue;
        };
        let Some(content) = node.content.as_ref() else {
            continue;
        };
        let text = extract_content_text(content, include_tools);
        if text.is_empty() {
            continue;
        }
        turns.push(ChatTurn {
            index: turns.len(),
            role: role.to_string(),
            text,
            timestamp: node.timestamp.clone(),
        });
    }

    Ok(turns)
}

fn extract_content_text(content: &Value, include_tools: bool) -> String {
    match content {
        Value::String(s) => s.trim().to_string(),
        Value::Array(blocks) => {
            let mut parts = Vec::new();
            for block in blocks {
                let block_type = block.get("type").and_then(Value::as_str).unwrap_or("");
                match block_type {
                    "text" => {
                        if let Some(t) = block.get("text").and_then(Value::as_str) {
                            let trimmed = t.trim();
                            if !trimmed.is_empty() {
                                parts.push(trimmed.to_string());
                            }
                        }
                    }
                    "image" => {
                        parts.push("[image]".to_string());
                    }
                    "tool_use" if include_tools => {
                        let name = block
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown");
                        parts.push(format!("[tool_use: {name}]"));
                    }
                    "tool_result" if include_tools => {
                        let summary = block
                            .get("content")
                            .map(|c| match c {
                                Value::String(s) => truncate_chars(s.trim(), 120),
                                Value::Array(arr) => arr
                                    .iter()
                                    .filter_map(|item| {
                                        if item.get("type").and_then(Value::as_str) == Some("image")
                                        {
                                            Some("[image]".to_string())
                                        } else {
                                            item.get("text")
                                                .and_then(Value::as_str)
                                                .map(|t| truncate_chars(t.trim(), 120))
                                        }
                                    })
                                    .collect::<Vec<_>>()
                                    .join(" "),
                                _ => String::new(),
                            })
                            .unwrap_or_default();
                        if summary.is_empty() {
                            parts.push("[tool_result]".to_string());
                        } else {
                            parts.push(format!("[tool_result: {summary}]"));
                        }
                    }
                    _ => {}
                }
            }
            parts.join("\n")
        }
        _ => String::new(),
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let collapsed: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}...")
    } else {
        truncated
    }
}

fn build_snippet(text: &str, match_byte_start: usize, query_len: usize) -> String {
    let start_target = match_byte_start.saturating_sub(60);
    let end_target = (match_byte_start + query_len + 80).min(text.len());
    let start = floor_char_boundary(text, start_target);
    let end = ceil_char_boundary(text, end_target);
    let slice: String = text[start..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    match (start > 0, end < text.len()) {
        (true, true) => format!("...{slice}..."),
        (true, false) => format!("...{slice}"),
        (false, true) => format!("{slice}..."),
        (false, false) => slice,
    }
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn ceil_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

fn canonical_key(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };
    let mut normalized = PathBuf::new();
    for component in abs.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn has_model_extension(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("ocad" | "ml" | "scad")
    )
}

fn infer_language(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("scad") => "openscad",
        _ => "ocaml",
    }
}

fn file_name_or_path(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(str::to_string)
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn modified_iso8601(path: &Path) -> Option<String> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let secs = modified.duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(format_iso8601(secs))
}

fn format_iso8601(epoch_secs: u64) -> String {
    let days = (epoch_secs / 86_400) as i64;
    let rem = epoch_secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn workspace_dir() -> Option<PathBuf> {
    std::env::var_os("OCAD_WORKSPACE_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn required_string<'a>(args: &'a Map<String, Value>, key: &str) -> Result<&'a str> {
    optional_string(args, key)?
        .ok_or_else(|| anyhow::anyhow!("{key} must be a non-empty string"))
}

fn optional_string<'a>(args: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let s = value
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("{key} must be a string"))?
                .trim();
            if s.is_empty() {
                bail!("{key} must not be empty");
            }
            Ok(Some(s))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::SystemTime;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "ocad-projects-test-{label}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn renderer_with_index(index_path: Option<PathBuf>) -> Renderer {
        Renderer::new(None, None, None, kernel_host::default_backend(), 15.0)
            .unwrap()
            .with_index_path(index_path)
    }

    fn args(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn list_projects_merges_index_without_exposing_buffer() {
        let dir = TempDir::new("list");
        let file_a = dir.path().join("alpha.ml");
        fs::write(&file_a, "let model = box 10. 10. 10.").unwrap();

        let index_path = dir.path().join("projects-index.json");
        let index_json = json!({
            "version": 1,
            "updated_at": "2026-12-01T00:00:00Z",
            "projects": [
                {
                    "path": file_a.to_string_lossy(),
                    "name": "alpha.ml",
                    "language": "ocaml",
                    "open": true,
                    "active": true,
                    "is_edited": true,
                    "is_scratch": false,
                    "recent": true,
                    "session_id": "sess-1",
                    "buffer": "let model = box 20. 20. 20."
                },
                {
                    "path": dir.path().join("Untitled-1.ml").to_string_lossy(),
                    "name": "Untitled-1.ml",
                    "language": "ocaml",
                    "open": true,
                    "active": false,
                    "is_edited": true,
                    "is_scratch": true,
                    "recent": false,
                    "buffer": "let model = sphere 5."
                }
            ]
        });
        fs::write(&index_path, serde_json::to_string_pretty(&index_json).unwrap()).unwrap();

        let renderer = renderer_with_index(Some(index_path));
        let res = list_projects(
            &renderer,
            &args(json!({ "include_cwd": false, "include_default_dir": false })),
        )
        .unwrap();

        let projects = res["projects"].as_array().unwrap();
        assert_eq!(projects.len(), 2);
        assert_eq!(projects[0]["name"], "alpha.ml");
        assert_eq!(projects[0]["active"], true);
        assert_eq!(projects[0]["is_edited"], true);
        assert!(projects[0].get("buffer").is_none());
        assert!(projects[0]["last_modified"].is_string());

        assert_eq!(projects[1]["name"], "Untitled-1.ml");
        assert_eq!(projects[1]["is_scratch"], true);
        assert!(projects[1].get("buffer").is_none());
        assert!(projects[1]["last_modified"].is_null());
    }

    #[test]
    fn read_project_file_handles_auto_disk_and_buffer_and_blocks_non_models() {
        let dir = TempDir::new("read-file");
        let model_path = dir.path().join("part.ml");
        fs::write(&model_path, "disk content").unwrap();
        let secret_path = dir.path().join("notes.txt");
        fs::write(&secret_path, "not a model").unwrap();

        let index_path = dir.path().join("projects-index.json");
        let index_json = json!({
            "version": 1,
            "projects": [{
                "path": model_path.to_string_lossy(),
                "is_edited": true,
                "buffer": "unsaved buffer content"
            }]
        });
        fs::write(&index_path, serde_json::to_string(&index_json).unwrap()).unwrap();

        let renderer = renderer_with_index(Some(index_path));

        let auto_res =
            read_project_file(&renderer, &args(json!({ "path": model_path.to_string_lossy() })))
                .unwrap();
        assert_eq!(auto_res["source"], "buffer");
        assert_eq!(auto_res["content"], "unsaved buffer content");
        assert_eq!(auto_res["is_edited"], true);
        assert_eq!(auto_res["disk_exists"], true);

        let disk_res = read_project_file(
            &renderer,
            &args(json!({ "path": model_path.to_string_lossy(), "source": "disk" })),
        )
        .unwrap();
        assert_eq!(disk_res["source"], "disk");
        assert_eq!(disk_res["content"], "disk content");
        assert_eq!(disk_res["is_edited"], false);

        let buf_res = read_project_file(
            &renderer,
            &args(json!({ "path": model_path.to_string_lossy(), "source": "buffer" })),
        )
        .unwrap();
        assert_eq!(buf_res["source"], "buffer");
        assert_eq!(buf_res["content"], "unsaved buffer content");

        assert!(read_project_file(
            &renderer,
            &args(json!({ "path": secret_path.to_string_lossy() }))
        )
        .is_err());
    }

    #[test]
    fn read_chat_reconstructs_active_branch_strips_sidechain_and_images_and_paginates() {
        let dir = TempDir::new("read-chat");
        let transcript = dir.path().join("sess-abc.jsonl");
        let lines = vec![
            json!({
                "type": "user",
                "uuid": "u1",
                "parentUuid": null,
                "timestamp": "2026-12-01T10:00:00Z",
                "message": {
                    "role": "user",
                    "content": [
                        { "type": "text", "text": "Make a bracket" },
                        { "type": "image", "source": { "type": "base64", "data": "AAAA" } }
                    ]
                }
            }),
            json!({
                "type": "assistant",
                "uuid": "a1-abandoned",
                "parentUuid": "u1",
                "timestamp": "2026-12-01T10:00:05Z",
                "message": { "role": "assistant", "content": "Old abandoned reply" }
            }),
            json!({
                "type": "assistant",
                "uuid": "a1-sidechain",
                "parentUuid": "u1",
                "isSidechain": true,
                "timestamp": "2026-12-01T10:00:06Z",
                "message": { "role": "assistant", "content": "Sidechain reply" }
            }),
            json!({
                "type": "user",
                "uuid": "u-meta",
                "parentUuid": "u1",
                "isMeta": true,
                "timestamp": "2026-12-01T10:00:07Z",
                "message": { "role": "user", "content": "Meta prompt" }
            }),
            json!({
                "type": "assistant",
                "uuid": "a1",
                "parentUuid": "u-meta",
                "timestamp": "2026-12-01T10:00:10Z",
                "message": {
                    "role": "assistant",
                    "content": [
                        { "type": "tool_use", "name": "render", "input": {} },
                        { "type": "text", "text": "Rendered the bracket." }
                    ]
                }
            }),
            json!({
                "type": "user",
                "uuid": "u2",
                "parentUuid": "a1",
                "timestamp": "2026-12-01T10:00:20Z",
                "message": { "role": "user", "content": "Add a fillet" }
            }),
        ];
        let body = lines
            .into_iter()
            .map(|l| serde_json::to_string(&l).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&transcript, body).unwrap();

        let index_path = dir.path().join("projects-index.json");
        let model_path = dir.path().join("bracket.ml");
        let index_json = json!({
            "version": 1,
            "projects": [{
                "path": model_path.to_string_lossy(),
                "name": "bracket.ml",
                "session_id": "sess-abc",
                "transcript_path": transcript.to_string_lossy()
            }]
        });
        fs::write(&index_path, serde_json::to_string(&index_json).unwrap()).unwrap();

        let renderer = renderer_with_index(Some(index_path));

        let res = read_chat(
            &renderer,
            &args(json!({ "path": model_path.to_string_lossy(), "offset": 1, "limit": 2 })),
        )
        .unwrap();
        assert_eq!(res["total_turns"], 3);
        assert_eq!(res["offset"], 1);
        assert_eq!(res["limit"], 2);
        let turns = res["turns"].as_array().unwrap();
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0]["index"], 1);
        assert_eq!(turns[0]["role"], "assistant");
        assert_eq!(turns[0]["text"], "Rendered the bracket.");
        assert_eq!(turns[1]["index"], 2);
        assert_eq!(turns[1]["text"], "Add a fillet");

        let full = read_chat(
            &renderer,
            &args(json!({ "session_id": "sess-abc", "include_tools": true })),
        )
        .unwrap();
        let all_turns = full["turns"].as_array().unwrap();
        assert_eq!(all_turns[0]["text"], "Make a bracket\n[image]");
        assert_eq!(
            all_turns[1]["text"],
            "[tool_use: render]\nRendered the bracket."
        );
    }

    #[test]
    fn search_chats_finds_case_insensitive_matches_across_projects() {
        let dir = TempDir::new("search-chats");
        let t1 = dir.path().join("s1.jsonl");
        let t2 = dir.path().join("s2.jsonl");

        fs::write(
            &t1,
            [
                json!({"type":"user","uuid":"1","parentUuid":null,"message":{"role":"user","content":"Design a mounting BRACKET with M4 holes"}}),
                json!({"type":"assistant","uuid":"2","parentUuid":"1","message":{"role":"assistant","content":"Done."}}),
            ]
            .into_iter()
            .map(|v| serde_json::to_string(&v).unwrap())
            .collect::<Vec<_>>()
            .join("\n"),
        )
        .unwrap();

        fs::write(
            &t2,
            [
                json!({"type":"user","uuid":"1","parentUuid":null,"message":{"role":"user","content":"Make a simple gear"}}),
                json!({"type":"assistant","uuid":"2","parentUuid":"1","message":{"role":"assistant","content":"Here is your gear bracket."}}),
            ]
            .into_iter()
            .map(|v| serde_json::to_string(&v).unwrap())
            .collect::<Vec<_>>()
            .join("\n"),
        )
        .unwrap();

        let index_path = dir.path().join("projects-index.json");
        let index_json = json!({
            "version": 1,
            "projects": [
                {
                    "path": dir.path().join("a.ml").to_string_lossy(),
                    "name": "a.ml",
                    "session_id": "s1",
                    "transcript_path": t1.to_string_lossy()
                },
                {
                    "path": dir.path().join("b.ml").to_string_lossy(),
                    "name": "b.ml",
                    "session_id": "s2",
                    "transcript_path": t2.to_string_lossy()
                }
            ]
        });
        fs::write(&index_path, serde_json::to_string(&index_json).unwrap()).unwrap();

        let renderer = renderer_with_index(Some(index_path));
        let res = search_chats(&renderer, &args(json!({ "query": "bracket" }))).unwrap();
        let matches = res["matches"].as_array().unwrap();
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0]["name"], "a.ml");
        assert_eq!(matches[0]["turn_index"], 0);
        assert_eq!(matches[0]["role"], "user");
        assert!(matches[0]["snippet"].as_str().unwrap().contains("BRACKET"));
        assert_eq!(matches[1]["name"], "b.ml");
        assert_eq!(matches[1]["turn_index"], 1);
        assert_eq!(matches[1]["role"], "assistant");
    }
}
