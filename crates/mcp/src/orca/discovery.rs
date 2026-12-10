use anyhow::{bail, Result};
use serde_json::Value;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::orca::http::parse_http_url;

const DEFAULT_URL: &str = "http://127.0.0.1:13130";
const DEFAULT_PORT: u16 = 13130;
const PLUGIN_PRODUCT: &str = "orcaslicer-mcp-plugin";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub url: String,
    pub token: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    conn: Connection,
    port: u16,
    is_build: bool,
    listening: bool,
}

fn clean_env(value: Option<&str>) -> Option<String> {
    let raw = value?.trim();
    if raw.is_empty() || (raw.starts_with("${") && raw.ends_with('}')) {
        return None;
    }
    Some(raw.to_string())
}

pub fn default_datadirs() -> Vec<PathBuf> {
    if let Some(dir) = clean_env(std::env::var("ORCA_DATADIR").ok().as_deref()) {
        return vec![PathBuf::from(dir)];
    }
    let mut dirs = Vec::new();
    if cfg!(target_os = "macos") {
        if let Some(h) = std::env::var_os("HOME").map(PathBuf::from) {
            dirs.push(h.join("Library/Application Support/OrcaSlicer"));
        }
    } else if cfg!(target_os = "windows") {
        if let Some(appdata) = clean_env(std::env::var("APPDATA").ok().as_deref()) {
            dirs.push(PathBuf::from(appdata).join("OrcaSlicer"));
        }
        if let Some(local) = clean_env(std::env::var("LOCALAPPDATA").ok().as_deref()) {
            dirs.push(PathBuf::from(local).join("OrcaSlicer"));
        }
        if let Some(h) = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
        {
            dirs.push(h.join(".config/OrcaSlicer"));
        }
    } else {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        if let Some(xdg) = clean_env(std::env::var("XDG_CONFIG_HOME").ok().as_deref()) {
            dirs.push(PathBuf::from(xdg).join("OrcaSlicer"));
        } else if let Some(h) = &home {
            dirs.push(h.join(".config/OrcaSlicer"));
        }
    }
    dirs
}

pub fn resolve_connection() -> Result<Connection> {
    let env_url = std::env::var("ORCA_API_URL").ok();
    let env_token = std::env::var("ORCA_API_TOKEN").ok();
    let datadirs = default_datadirs();
    resolve_from(env_url.as_deref(), env_token.as_deref(), &datadirs, is_port_listening)
}

pub fn resolve_from(
    env_url: Option<&str>,
    env_token: Option<&str>,
    datadirs: &[PathBuf],
    probe: impl Fn(u16) -> bool,
) -> Result<Connection> {
    let url_override = clean_env(env_url);
    if let Some(token) = clean_env(env_token) {
        let url = url_override.unwrap_or_else(|| DEFAULT_URL.to_string());
        return Ok(Connection {
            url: url.trim_end_matches('/').to_string(),
            token,
            source: "env".to_string(),
        });
    }

    let mut candidates = Vec::new();
    for dir in datadirs {
        if let Some(build) = parse_build_config(&dir.join("OrcaSlicer.conf")) {
            let listening = probe(build.port);
            candidates.push(Candidate {
                listening,
                ..build
            });
        }
        for plugin in scan_plugin_configs(dir) {
            let listening = probe(plugin.port);
            candidates.push(Candidate {
                listening,
                ..plugin
            });
        }
    }

    if let Some(target_url) = url_override {
        if let Ok(ep) = parse_http_url(&target_url) {
            if let Some(hit) = candidates
                .iter()
                .find(|c| c.port == ep.port && c.listening)
                .or_else(|| candidates.iter().find(|c| c.port == ep.port))
            {
                return Ok(hit.conn.clone());
            }
        }
    }

    candidates.sort_by_key(|c| match (c.listening, c.is_build) {
        (true, true) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (false, false) => 3,
    });

    if let Some(best) = candidates.into_iter().next() {
        return Ok(best.conn);
    }

    bail!(
        "OrcaSlicer Remote API was not found. Open the OrcaSlicer MCP build, enable \
         Preferences -> Remote API, or set ORCA_API_URL and ORCA_API_TOKEN."
    )
}

fn is_port_listening(port: u16) -> bool {
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok()
}

fn parse_build_config(conf_path: &Path) -> Option<Candidate> {
    let raw = std::fs::read_to_string(conf_path).ok()?;
    let body: String = raw
        .lines()
        .filter(|line| !line.trim_start().starts_with("# MD5 checksum"))
        .collect::<Vec<_>>()
        .join("\n");
    let root: Value = serde_json::from_str(&body).ok()?;
    let app = root.get("app")?.as_object()?;

    let enabled = match app.get("remote_api_enabled") {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true"),
        Some(Value::Number(n)) => n.as_u64() == Some(1),
        _ => false,
    };
    if !enabled {
        return None;
    }

    let token = app
        .get("remote_api_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())?
        .to_string();

    let port = match app.get("remote_api_port") {
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .unwrap_or(DEFAULT_PORT),
        Some(Value::String(s)) => s.trim().parse::<u16>().unwrap_or(DEFAULT_PORT),
        _ => DEFAULT_PORT,
    };

    Some(Candidate {
        conn: Connection {
            url: format!("http://127.0.0.1:{port}"),
            token,
            source: "build".to_string(),
        },
        port,
        is_build: true,
        listening: false,
    })
}

fn scan_plugin_configs(datadir: &Path) -> Vec<Candidate> {
    let mut files = Vec::new();
    let plugin_data = datadir.join("orca_plugins/plugin_data");
    if let Ok(entries) = std::fs::read_dir(&plugin_data) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if path.file_name().and_then(|n| n.to_str()) == Some("_subscribed") {
                if let Ok(users) = std::fs::read_dir(&path) {
                    for user in users.flatten() {
                        if let Ok(plugins) = std::fs::read_dir(user.path()) {
                            for plugin in plugins.flatten() {
                                let conn_file = plugin.path().join("connection.json");
                                if conn_file.is_file() {
                                    files.push(conn_file);
                                }
                            }
                        }
                    }
                }
            } else {
                let conn_file = path.join("connection.json");
                if conn_file.is_file() {
                    files.push(conn_file);
                }
            }
        }
    }

    let mut out = Vec::new();
    for file in files {
        if let Some(candidate) = parse_plugin_connection(&file) {
            out.push(candidate);
        }
    }
    out
}

fn parse_plugin_connection(path: &Path) -> Option<Candidate> {
    let raw = std::fs::read_to_string(path).ok()?;
    let data: Value = serde_json::from_str(&raw).ok()?;
    let obj = data.as_object()?;

    if obj.get("product").and_then(Value::as_str) != Some(PLUGIN_PRODUCT) {
        return None;
    }

    let url = obj
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|u| !u.is_empty())?
        .trim_end_matches('/')
        .to_string();
    let token = obj
        .get("token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())?
        .to_string();

    let ep = parse_http_url(&url).ok()?;
    let host_lower = ep.host.to_ascii_lowercase();
    if !matches!(host_lower.as_str(), "127.0.0.1" | "localhost" | "::1") {
        return None;
    }

    Some(Candidate {
        conn: Connection {
            url,
            token,
            source: "plugin".to_string(),
        },
        port: ep.port,
        is_build: false,
        listening: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ocad-orca-disc-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_orcaslicer_conf_with_checksum_and_string_port() {
        let dir = temp_dir("conf");
        let conf = dir.join("OrcaSlicer.conf");
        std::fs::write(
            &conf,
            r#"{
                "app": {
                    "remote_api_enabled": "1",
                    "remote_api_port": "13135",
                    "remote_api_token": "tok-abc"
                }
            }
            # MD5 checksum 0123456789abcdef
            "#,
        )
        .unwrap();

        let conn = resolve_from(None, None, &[dir.clone()], |p| p == 13135).unwrap();
        assert_eq!(conn.url, "http://127.0.0.1:13135");
        assert_eq!(conn.token, "tok-abc");
        assert_eq!(conn.source, "build");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ignores_disabled_build_and_non_localhost_plugin() {
        let dir = temp_dir("plugin");
        std::fs::write(
            dir.join("OrcaSlicer.conf"),
            r#"{"app": {"remote_api_enabled": false, "remote_api_token": "ignored"}}"#,
        )
        .unwrap();

        let remote_plugin = dir.join("orca_plugins/plugin_data/bad");
        std::fs::create_dir_all(&remote_plugin).unwrap();
        std::fs::write(
            remote_plugin.join("connection.json"),
            r#"{"product": "orcaslicer-mcp-plugin", "url": "http://192.168.1.50:13131", "token": "bad"}"#,
        )
        .unwrap();

        let local_plugin = dir.join("orca_plugins/plugin_data/_subscribed/alice/orca");
        std::fs::create_dir_all(&local_plugin).unwrap();
        std::fs::write(
            local_plugin.join("connection.json"),
            r#"{"product": "orcaslicer-mcp-plugin", "url": "http://127.0.0.1:13131", "token": "good"}"#,
        )
        .unwrap();

        let conn = resolve_from(None, None, &[dir.clone()], |p| p == 13131).unwrap();
        assert_eq!(conn.url, "http://127.0.0.1:13131");
        assert_eq!(conn.token, "good");
        assert_eq!(conn.source, "plugin");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn env_override_ignores_unexpanded_placeholders() {
        let dir = temp_dir("env");
        let err = resolve_from(Some("${url}"), Some("${token}"), &[dir.clone()], |_| false);
        assert!(err.is_err());

        let conn = resolve_from(
            Some("http://127.0.0.1:19999/"),
            Some("env-tok"),
            &[dir.clone()],
            |_| false,
        )
        .unwrap();
        assert_eq!(conn.url, "http://127.0.0.1:19999");
        assert_eq!(conn.token, "env-tok");
        assert_eq!(conn.source, "env");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
