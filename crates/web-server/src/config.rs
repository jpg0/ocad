use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub listen: String,
    pub workspace_dir: PathBuf,
    pub data_dir: PathBuf,
    pub static_dir: PathBuf,
    pub engine: PathBuf,
    pub lib: PathBuf,
    pub mcp: PathBuf,
    pub auth_token: Option<String>,
    pub pancake_url: Option<String>,
    pub pancake_token: Option<String>,
    pub bambuddy_url: Option<String>,
    pub manyfold_url: Option<String>,
    pub manyfold_client_id: Option<String>,
    pub manyfold_client_secret: Option<String>,
    pub manyfold_ocad_mime: String,
    pub claude_bin: Option<String>,
}

impl AppConfig {
    pub fn from_env() -> Self {
        let root = find_repo_root().unwrap_or_else(|| PathBuf::from("."));

        let listen = env_non_empty("OCAD_LISTEN").unwrap_or_else(|| "0.0.0.0:3000".to_string());

        let workspace_dir = env_path("OCAD_WORKSPACE_DIR").unwrap_or_else(|| {
            let default = PathBuf::from("/workspace");
            if default.exists() {
                default
            } else {
                root.join("workspace")
            }
        });

        let data_dir = env_path("OCAD_DATA_DIR").unwrap_or_else(|| {
            let default = PathBuf::from("/data");
            if default.exists() {
                default
            } else {
                root.join(".ocad-data")
            }
        });

        let static_dir = env_path("OCAD_STATIC_DIR").unwrap_or_else(|| {
            let default = PathBuf::from("/app/web");
            if default.exists() {
                default
            } else {
                root.join("desktop/dist")
            }
        });

        let engine = env_path("OCAD_ENGINE").unwrap_or_else(|| {
            pick_existing(&[
                PathBuf::from("/app/engine/serve.exe"),
                PathBuf::from("/app/engine/serve.bc"),
                root.join("engine/_build/default/bin/serve.exe"),
                root.join("engine/_build/default/bin/serve.bc.exe"),
                root.join("engine/_build/default/bin/serve.bc"),
            ])
        });

        let lib = env_path("OCAD_LIB").unwrap_or_else(|| {
            pick_existing(&[
                PathBuf::from("/app/engine/lib"),
                root.join("engine/_build/default/lib"),
            ])
        });

        let mcp_name = format!("ocad-mcp{}", std::env::consts::EXE_SUFFIX);
        let mcp = env_path("OCAD_MCP").unwrap_or_else(|| {
            pick_existing(&[
                PathBuf::from("/app").join(&mcp_name),
                PathBuf::from("/app/bin").join(&mcp_name),
                root.join("target/release").join(&mcp_name),
                root.join("target/debug").join(&mcp_name),
            ])
        });

        let auth_token = env_non_empty("OCAD_AUTH_TOKEN");
        let pancake_url = env_non_empty("PANCAKE_URL");
        let pancake_token = env_non_empty("PANCAKE_TOKEN");
        let bambuddy_url = env_non_empty("BAMBUDDY_URL")
            .map(|u| u.trim_end_matches('/').to_string())
            .filter(|u| !u.is_empty());
        let manyfold_url = env_non_empty("MANYFOLD_URL");
        let manyfold_client_id = env_non_empty("MANYFOLD_CLIENT_ID");
        let manyfold_client_secret = env_non_empty("MANYFOLD_CLIENT_SECRET");
        let manyfold_ocad_mime =
            env_non_empty("MANYFOLD_OCAD_MIME").unwrap_or_else(|| "text/x-ocad".to_string());
        let claude_bin = env_non_empty("OCAD_CLAUDE");

        Self {
            listen,
            workspace_dir,
            data_dir,
            static_dir,
            engine,
            lib,
            mcp,
            auth_token,
            pancake_url,
            pancake_token,
            bambuddy_url,
            manyfold_url,
            manyfold_client_id,
            manyfold_client_secret,
            manyfold_ocad_mime,
            claude_bin,
        }
    }

    pub fn index_path(&self) -> PathBuf {
        self.data_dir.join("state").join("index.json")
    }

    pub fn projects_store_path(&self) -> PathBuf {
        self.data_dir.join("state").join("projects.json")
    }

    pub fn chat_sessions_path(&self) -> PathBuf {
        self.data_dir.join("state").join("chat-sessions.json")
    }
}

fn env_non_empty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn env_path(name: &str) -> Option<PathBuf> {
    env_non_empty(name).map(PathBuf::from)
}

fn pick_existing(candidates: &[PathBuf]) -> PathBuf {
    for candidate in candidates {
        if candidate.exists() {
            return candidate.clone();
        }
    }
    candidates[0].clone()
}

fn find_repo_root() -> Option<PathBuf> {
    let mut dir = std::env::current_dir().ok()?;
    for _ in 0..8 {
        if dir.join("Cargo.toml").exists() && dir.join("engine").exists() {
            return Some(dir);
        }
        if !dir.pop() {
            break;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent().map(Path::to_path_buf)?;
        for _ in 0..8 {
            if dir.join("Cargo.toml").exists() && dir.join("engine").exists() {
                return Some(dir);
            }
            if !dir.pop() {
                break;
            }
        }
    }
    None
}
