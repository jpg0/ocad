use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct AppPaths {
    pub engine: PathBuf,
    pub lib: PathBuf,
    pub scad: PathBuf,
    pub mcp: PathBuf,
    pub index_path: PathBuf,
}

pub fn home_dir() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        return Some(PathBuf::from(home));
    }
    if let Some(profile) = std::env::var_os("USERPROFILE").filter(|h| !h.is_empty()) {
        return Some(PathBuf::from(profile));
    }
    let drive = std::env::var_os("HOMEDRIVE").filter(|d| !d.is_empty())?;
    let path = std::env::var_os("HOMEPATH").filter(|p| !p.is_empty())?;
    let mut combined = drive;
    combined.push(path);
    Some(PathBuf::from(combined))
}

impl AppPaths {
    pub fn discover() -> Self {
        let root = find_repo_root().unwrap_or_else(|| PathBuf::from("."));
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        let in_app_bundle = exe_dir
            .as_ref()
            .is_some_and(|d| d.ends_with("Contents/MacOS"));

        let scad_bin = format!("scad-import{}", std::env::consts::EXE_SUFFIX);
        let mcp_bin = format!("ocad-mcp{}", std::env::consts::EXE_SUFFIX);

        let mut engine_candidates = Vec::new();
        let mut lib_candidates = Vec::new();
        let mut scad_candidates = Vec::new();
        let mut mcp_candidates = Vec::new();

        let push_repo_candidates = |engine: &mut Vec<PathBuf>,
                                    lib: &mut Vec<PathBuf>,
                                    scad: &mut Vec<PathBuf>,
                                    mcp: &mut Vec<PathBuf>| {
            engine.push(root.join("engine/_build/default/bin/serve.exe"));
            engine.push(root.join("engine/_build/default/bin/serve.bc.exe"));
            engine.push(root.join("engine/_build/default/bin/serve.bc"));
            lib.push(root.join("engine/_build/default/lib"));
            scad.push(root.join("target/debug").join(&scad_bin));
            scad.push(root.join("target/release").join(&scad_bin));
            mcp.push(root.join("target/debug").join(&mcp_bin));
            mcp.push(root.join("target/release").join(&mcp_bin));
        };

        let push_bundle_candidates = |dir: &Path,
                                      engine: &mut Vec<PathBuf>,
                                      lib: &mut Vec<PathBuf>,
                                      scad: &mut Vec<PathBuf>,
                                      mcp: &mut Vec<PathBuf>| {
            let res_dir = dir.join("resources");
            if let Some(contents) = dir.parent() {
                let macos_res = contents.join("Resources");
                engine.push(macos_res.join("Engine/serve.exe"));
                engine.push(macos_res.join("serve.exe"));
                engine.push(macos_res.join("Engine/serve.bc.exe"));
                engine.push(macos_res.join("serve.bc.exe"));
                engine.push(macos_res.join("Engine/serve.bc"));
                engine.push(macos_res.join("serve.bc"));

                lib.push(macos_res.join("Engine/lib"));
                lib.push(macos_res.join("lib"));
                lib.push(macos_res.join("resources/lib"));

                scad.push(macos_res.join(&scad_bin));
                mcp.push(macos_res.join(&mcp_bin));
            }

            engine.push(dir.join("Engine/serve.exe"));
            engine.push(dir.join("serve.exe"));
            engine.push(res_dir.join("Engine/serve.exe"));
            engine.push(res_dir.join("serve.exe"));
            engine.push(dir.join("Engine/serve.bc.exe"));
            engine.push(dir.join("serve.bc.exe"));
            engine.push(res_dir.join("Engine/serve.bc.exe"));
            engine.push(res_dir.join("serve.bc.exe"));
            engine.push(dir.join("Engine/serve.bc"));
            engine.push(dir.join("serve.bc"));
            engine.push(res_dir.join("Engine/serve.bc"));
            engine.push(res_dir.join("serve.bc"));

            lib.push(dir.join("Engine/lib"));
            lib.push(dir.join("lib"));
            lib.push(res_dir.join("Engine/lib"));
            lib.push(res_dir.join("lib"));

            scad.push(dir.join(&scad_bin));
            scad.push(res_dir.join(&scad_bin));

            mcp.push(dir.join(&mcp_bin));
            mcp.push(res_dir.join(&mcp_bin));
        };

        if in_app_bundle {
            if let Some(ref dir) = exe_dir {
                push_bundle_candidates(
                    dir,
                    &mut engine_candidates,
                    &mut lib_candidates,
                    &mut scad_candidates,
                    &mut mcp_candidates,
                );
            }
            push_repo_candidates(
                &mut engine_candidates,
                &mut lib_candidates,
                &mut scad_candidates,
                &mut mcp_candidates,
            );
        } else {
            push_repo_candidates(
                &mut engine_candidates,
                &mut lib_candidates,
                &mut scad_candidates,
                &mut mcp_candidates,
            );
            if let Some(ref dir) = exe_dir {
                push_bundle_candidates(
                    dir,
                    &mut engine_candidates,
                    &mut lib_candidates,
                    &mut scad_candidates,
                    &mut mcp_candidates,
                );
            }
        }

        let engine = pick_env("OCAD_ENGINE", &engine_candidates);
        let lib = pick_env("OCAD_LIB", &lib_candidates);
        let scad = pick_env("OCAD_SCAD", &scad_candidates);
        let mcp = pick_env("OCAD_MCP", &mcp_candidates);
        let index_path = home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".ocad")
            .join("index.json");
        Self {
            engine,
            lib,
            scad,
            mcp,
            index_path,
        }
    }
}

fn pick_env(var: &str, candidates: &[PathBuf]) -> PathBuf {
    if let Ok(val) = std::env::var(var) {
        if !val.is_empty() {
            return PathBuf::from(val);
        }
    }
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
