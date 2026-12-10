#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chat;
mod engine;
mod ipc;
mod paths;
mod scad;

use anyhow::{bail, Context, Result};
use engine::{EngineClient, EvalResult};
use ipc::{encode_mesh_frame, RenderMeta};
use kernel_host::geometry::Request;
use kernel_host::kernel::Degradation;
use kernel_host::stl;
use paths::AppPaths;
use scad::{ScadDiagnostic, ScadImporter};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Instant, UNIX_EPOCH};
use tauri::ipc::Response;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{Emitter, Manager, State};

pub struct AppState {
    engine: Arc<EngineClient>,
    scad: Arc<ScadImporter>,
    pub paths: AppPaths,
    recent_files: Mutex<Vec<String>>,
    recent_menu: Mutex<Option<Submenu<tauri::Wry>>>,
}

#[derive(Serialize)]
struct ExportResult {
    backend: String,
    triangles: usize,
    fidelity: String,
    degradations: Vec<Degradation>,
}

fn evaluate_request(
    engine: &EngineClient,
    scad: &ScadImporter,
    source: &str,
    language: &str,
    file_path: Option<&str>,
    deadline_ms: u64,
    tessellation_deg: f64,
) -> Result<(Request, Vec<ScadDiagnostic>)> {
    let (json, diagnostics) = match language {
        "openscad" | "scad" => {
            let base_dir = file_path.and_then(|p| Path::new(p).parent());
            let out = scad.request(source, base_dir, tessellation_deg)?;
            (out.text, out.diagnostics)
        }
        _ => match engine.evaluate(source, deadline_ms, tessellation_deg)? {
            EvalResult::Request(json) => (json, Vec::new()),
            EvalResult::Diagnostic(diag) => bail!("{}: {}", diag.phase, diag.message),
        },
    };
    let request: Request = serde_json::from_str(&json).context("parsing Geometry tree JSON")?;
    Ok((request, diagnostics))
}

#[tauri::command]
async fn render_model(
    state: State<'_, AppState>,
    source: String,
    language: String,
    file_path: Option<String>,
    tessellation_deg: Option<f64>,
    deadline_ms: Option<u64>,
) -> Result<Response, String> {
    let engine = Arc::clone(&state.engine);
    let scad = Arc::clone(&state.scad);

    tauri::async_runtime::spawn_blocking(move || {
        let start = Instant::now();
        let deg = tessellation_deg.unwrap_or(15.0);
        let deadline = deadline_ms.unwrap_or(2000);
        let resolved_backend = kernel_host::default_backend();
        let (request, diagnostics) = evaluate_request(
            &engine,
            &scad,
            &source,
            &language,
            file_path.as_deref(),
            deadline,
            deg,
        )?;
        let eval = kernel_host::realize_with(resolved_backend, &request.tree, request.tessellation)?;
        if eval.mesh.triangles.is_empty() {
            bail!("kernel produced an empty mesh");
        }
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        let meta = RenderMeta {
            backend: resolved_backend.name().to_string(),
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
    .await
    .map_err(|e| e.to_string())?
    .map(Response::new)
    .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn export_stl(
    state: State<'_, AppState>,
    source: String,
    language: String,
    file_path: Option<String>,
    out_path: String,
) -> Result<ExportResult, String> {
    let engine = Arc::clone(&state.engine);
    let scad = Arc::clone(&state.scad);

    tauri::async_runtime::spawn_blocking(move || {
        let resolved_backend = kernel_host::default_backend();
        let (request, _) =
            evaluate_request(&engine, &scad, &source, &language, file_path.as_deref(), 5000, 2.0)?;
        let eval = kernel_host::realize_with(resolved_backend, &request.tree, request.tessellation)?;
        if eval.mesh.triangles.is_empty() {
            bail!("kernel produced an empty mesh");
        }
        std::fs::write(&out_path, stl::binary_stl(&eval.mesh))
            .with_context(|| format!("writing STL to {out_path}"))?;
        Ok::<ExportResult, anyhow::Error>(ExportResult {
            backend: resolved_backend.name().to_string(),
            triangles: eval.mesh.triangles.len(),
            fidelity: eval.fidelity.as_str().to_string(),
            degradations: eval.degradations,
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn export_step(
    state: State<'_, AppState>,
    source: String,
    language: String,
    file_path: Option<String>,
    out_path: String,
) -> Result<ExportResult, String> {
    let engine = Arc::clone(&state.engine);
    let scad = Arc::clone(&state.scad);

    tauri::async_runtime::spawn_blocking(move || {
        let resolved_backend = kernel_host::default_backend();
        let (request, _) =
            evaluate_request(&engine, &scad, &source, &language, file_path.as_deref(), 5000, 2.0)?;
        let degradations = kernel_host::export_step(resolved_backend, &request.tree, &out_path)?;
        Ok::<ExportResult, anyhow::Error>(ExportResult {
            backend: resolved_backend.name().to_string(),
            triangles: 0,
            fidelity: "analytic".to_string(),
            degradations,
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))
}

#[cfg(not(target_os = "windows"))]
fn find_orcaslicer_app() -> Option<std::path::PathBuf> {
    let system_app = std::path::PathBuf::from("/Applications/OrcaSlicer.app");
    if system_app.exists() {
        return Some(system_app);
    }
    if let Some(home) = paths::home_dir() {
        let user_app = home.join("Applications/OrcaSlicer.app");
        if user_app.exists() {
            return Some(user_app);
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn find_orcaslicer_app() -> Option<std::path::PathBuf> {
    let mut candidates = Vec::new();
    if let Some(pf) = std::env::var_os("ProgramFiles").filter(|v| !v.is_empty()) {
        candidates.push(PathBuf::from(pf).join("OrcaSlicer").join("orca-slicer.exe"));
    }
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)").filter(|v| !v.is_empty()) {
        candidates.push(PathBuf::from(pf86).join("OrcaSlicer").join("orca-slicer.exe"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        candidates.push(
            PathBuf::from(local)
                .join("Programs")
                .join("OrcaSlicer")
                .join("orca-slicer.exe"),
        );
    }
    for candidate in candidates {
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("orca-slicer.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[tauri::command]
async fn open_in_orcaslicer(
    state: State<'_, AppState>,
    source: String,
    language: String,
    file_path: Option<String>,
    document_name: String,
) -> Result<String, String> {
    let engine = Arc::clone(&state.engine);
    let scad = Arc::clone(&state.scad);

    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(not(target_os = "windows"))]
        let not_found_msg = "OrcaSlicer.app was not found in /Applications or ~/Applications.";
        #[cfg(target_os = "windows")]
        let not_found_msg = "OrcaSlicer was not found in Program Files, LocalAppData, or PATH.";
        let app_path = find_orcaslicer_app().ok_or_else(|| anyhow::anyhow!(not_found_msg))?;
        let resolved_backend = kernel_host::default_backend();
        let (request, _) =
            evaluate_request(&engine, &scad, &source, &language, file_path.as_deref(), 5000, 2.0)?;
        let eval = kernel_host::realize_with(resolved_backend, &request.tree, request.tessellation)?;
        if eval.mesh.triangles.is_empty() {
            bail!("kernel produced an empty mesh");
        }
        let stem = Path::new(&document_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("model");
        let out_dir = std::env::temp_dir().join("ocad-orcaslicer");
        std::fs::create_dir_all(&out_dir)
            .with_context(|| format!("creating {}", out_dir.display()))?;
        let file_name = format!("{stem}.stl");
        let stl_path = out_dir.join(&file_name);
        std::fs::write(&stl_path, stl::binary_stl(&eval.mesh))
            .with_context(|| format!("writing STL to {}", stl_path.display()))?;
        #[cfg(not(target_os = "windows"))]
        {
            let status = std::process::Command::new("open")
                .arg("-a")
                .arg(&app_path)
                .arg(&stl_path)
                .status()
                .with_context(|| format!("launching {}", app_path.display()))?;
            if !status.success() {
                bail!("open -a {} exited with status {status}", app_path.display());
            }
        }
        #[cfg(target_os = "windows")]
        {
            let status = std::process::Command::new(&app_path)
                .arg(&stl_path)
                .status()
                .with_context(|| format!("launching {}", app_path.display()))?;
            if !status.success() {
                bail!("{} exited with status {status}", app_path.display());
            }
        }
        Ok::<String, anyhow::Error>(file_name)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn convert_scad_to_ocad(
    state: State<'_, AppState>,
    source: String,
    file_path: Option<String>,
) -> Result<String, String> {
    let scad = Arc::clone(&state.scad);
    tauri::async_runtime::spawn_blocking(move || {
        let base_dir = file_path.as_deref().and_then(|p| Path::new(p).parent());
        let out = scad.to_model(&source, base_dir)?;
        Ok::<String, anyhow::Error>(out.text)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn read_document(path: String) -> Result<String, String> {
    std::fs::read_to_string(&path).map_err(|e| format!("reading {path}: {e}"))
}

#[tauri::command]
fn write_document(path: String, contents: String) -> Result<(), String> {
    std::fs::write(&path, contents).map_err(|e| format!("writing {path}: {e}"))
}

#[tauri::command]
fn check_file_mtime(path: String) -> Result<Option<u64>, String> {
    let meta = match std::fs::metadata(&path) {
        Ok(m) => m,
        Err(_) => return Ok(None),
    };
    let modified = meta.modified().map_err(|e| e.to_string())?;
    let ms = modified
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Ok(Some(ms))
}

fn recent_files_store_path() -> Option<PathBuf> {
    let home = paths::home_dir()?;
    Some(home.join(".ocad").join("recent-files.json"))
}

fn load_recent_files() -> Vec<String> {
    let Some(path) = recent_files_store_path() else {
        return Vec::new();
    };
    let Ok(data) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(&data)
        .unwrap_or_default()
        .into_iter()
        .take(10)
        .collect()
}

fn save_recent_files(items: &[String]) {
    let Some(path) = recent_files_store_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(items) {
        let _ = std::fs::write(path, json);
    }
}

fn populate_recent_submenu<R: tauri::Runtime, M: tauri::Manager<R>>(
    manager: &M,
    submenu: &Submenu<R>,
    items: &[String],
) -> tauri::Result<()> {
    for existing in submenu.items()? {
        submenu.remove(&existing)?;
    }
    if items.is_empty() {
        let empty = MenuItem::with_id(manager, "recent-empty", "No Recent Models", false, None::<&str>)?;
        submenu.append(&empty)?;
        return Ok(());
    }
    for (idx, path) in items.iter().enumerate() {
        let title = Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(path);
        let item = MenuItem::with_id(manager, format!("recent:{idx}"), title, true, None::<&str>)?;
        submenu.append(&item)?;
    }
    submenu.append(&PredefinedMenuItem::separator(manager)?)?;
    let clear = MenuItem::with_id(manager, "file-clear-recent", "Clear Menu", true, None::<&str>)?;
    submenu.append(&clear)?;
    Ok(())
}

#[tauri::command]
fn get_recent_files(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let guard = state.recent_files.lock().map_err(|e| e.to_string())?;
    Ok(guard
        .iter()
        .filter(|p| Path::new(p).is_file())
        .cloned()
        .collect())
}

#[tauri::command]
fn record_recent_file(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<(), String> {
    let items_snapshot = {
        let mut guard = state.recent_files.lock().map_err(|e| e.to_string())?;
        guard.retain(|p| p != &path);
        guard.insert(0, path);
        guard.truncate(10);
        save_recent_files(&guard);
        guard.clone()
    };
    if let Ok(menu_guard) = state.recent_menu.lock() {
        if let Some(ref submenu) = *menu_guard {
            let _ = populate_recent_submenu(&app, submenu, &items_snapshot);
        }
    }
    Ok(())
}

fn build_menu<R: tauri::Runtime>(
    app: &tauri::App<R>,
    recent_items: &[String],
) -> tauri::Result<(Menu<R>, Submenu<R>)> {
    let file_new_ocad = MenuItem::with_id(app, "file-new-ocad", "New Model", true, Some("CmdOrCtrl+T"))?;
    let file_new_scad = MenuItem::with_id(app, "file-new-scad", "New OpenSCAD Script", true, Some("CmdOrCtrl+Shift+T"))?;
    let file_open = MenuItem::with_id(app, "file-open", "Open…", true, Some("CmdOrCtrl+O"))?;
    let recent_menu = Submenu::new(app, "Open Recent", true)?;
    populate_recent_submenu(app, &recent_menu, recent_items)?;
    let file_save = MenuItem::with_id(app, "file-save", "Save", true, Some("CmdOrCtrl+S"))?;
    let file_save_as = MenuItem::with_id(app, "file-save-as", "Save As…", true, Some("CmdOrCtrl+Shift+S"))?;
    let file_export_stl = MenuItem::with_id(app, "file-export-stl", "Export STL…", true, Some("CmdOrCtrl+Shift+E"))?;
    let file_export_step = MenuItem::with_id(app, "file-export-step", "Export STEP…", true, None::<&str>)?;
    let file_orcaslicer = MenuItem::with_id(app, "file-orcaslicer", "Open in OrcaSlicer", true, None::<&str>)?;
    let file_convert_ocad = MenuItem::with_id(app, "file-convert-ocad", "Convert to OCAD", true, None::<&str>)?;
    let file_close_tab = MenuItem::with_id(app, "file-close-tab", "Close Tab", true, Some("CmdOrCtrl+W"))?;

    let file_menu = Submenu::with_items(
        app,
        "File",
        true,
        &[
            &file_new_ocad,
            &file_new_scad,
            &file_open,
            &recent_menu,
            &file_save,
            &file_save_as,
            &PredefinedMenuItem::separator(app)?,
            &file_export_stl,
            &file_export_step,
            &file_orcaslicer,
            &file_convert_ocad,
            &PredefinedMenuItem::separator(app)?,
            &file_close_tab,
        ],
    )?;

    let edit_menu = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;

    let view_iso = MenuItem::with_id(app, "view-iso", "Iso", true, None::<&str>)?;
    let view_top = MenuItem::with_id(app, "view-top", "Top", true, None::<&str>)?;
    let view_front = MenuItem::with_id(app, "view-front", "Front", true, None::<&str>)?;
    let view_right = MenuItem::with_id(app, "view-right", "Right", true, None::<&str>)?;
    let view_fit = MenuItem::with_id(app, "view-fit", "Fit", true, Some("CmdOrCtrl+Shift+A"))?;
    let view_ortho = MenuItem::with_id(app, "view-ortho", "Orthographic", true, None::<&str>)?;
    let view_axes = MenuItem::with_id(app, "view-axes", "Axes", true, None::<&str>)?;
    let view_compass = MenuItem::with_id(app, "view-compass", "Compass", true, None::<&str>)?;
    let view_console = MenuItem::with_id(app, "view-console", "Console", true, None::<&str>)?;
    let view_chat = MenuItem::with_id(app, "view-chat", "Chat", true, Some("CmdOrCtrl+Shift+C"))?;

    let view_menu = Submenu::with_items(
        app,
        "View",
        true,
        &[
            &view_iso,
            &view_top,
            &view_front,
            &view_right,
            &view_fit,
            &PredefinedMenuItem::separator(app)?,
            &view_ortho,
            &view_axes,
            &view_compass,
            &PredefinedMenuItem::separator(app)?,
            &view_console,
            &view_chat,
        ],
    )?;

    #[cfg(target_os = "macos")]
    {
        let app_menu = Submenu::with_items(
            app,
            "OCAD",
            true,
            &[
                &PredefinedMenuItem::about(app, None, None)?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::services(app, None)?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::hide(app, None)?,
                &PredefinedMenuItem::hide_others(app, None)?,
                &PredefinedMenuItem::show_all(app, None)?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::quit(app, None)?,
            ],
        )?;
        let menu = Menu::with_items(app, &[&app_menu, &file_menu, &edit_menu, &view_menu])?;
        Ok((menu, recent_menu))
    }

    #[cfg(not(target_os = "macos"))]
    {
        let menu = Menu::with_items(app, &[&file_menu, &edit_menu, &view_menu])?;
        Ok((menu, recent_menu))
    }
}

fn main() {
    let paths = AppPaths::discover();
    let initial_recent = load_recent_files();
    let state = AppState {
        engine: Arc::new(EngineClient::new(paths.engine.clone(), paths.lib.clone())),
        scad: Arc::new(ScadImporter::new(paths.scad.clone())),
        paths,
        recent_files: Mutex::new(initial_recent),
        recent_menu: Mutex::new(None),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .setup(|app| {
            let initial_recent = app
                .state::<AppState>()
                .recent_files
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            let (menu, recent_submenu) = build_menu(app, &initial_recent)?;
            if let Ok(mut guard) = app.state::<AppState>().recent_menu.lock() {
                *guard = Some(recent_submenu);
            }
            app.set_menu(menu)?;
            app.on_menu_event(|app_handle, event| {
                let id = event.id().as_ref();
                if id == "file-clear-recent" {
                    let state = app_handle.state::<AppState>();
                    if let Ok(mut guard) = state.recent_files.lock() {
                        guard.clear();
                        save_recent_files(&guard);
                    }
                    if let Ok(menu_guard) = state.recent_menu.lock() {
                        if let Some(ref submenu) = *menu_guard {
                            let _ = populate_recent_submenu(app_handle, submenu, &[]);
                        }
                    };
                } else if let Some(idx_str) = id.strip_prefix("recent:") {
                    if let Ok(idx) = idx_str.parse::<usize>() {
                        let state = app_handle.state::<AppState>();
                        if let Ok(guard) = state.recent_files.lock() {
                            if let Some(path) = guard.get(idx) {
                                let _ = app_handle.emit("open-recent-file", path.clone());
                            }
                        };
                    }
                } else {
                    let _ = app_handle.emit("menu-action", id);
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            render_model,
            export_stl,
            export_step,
            convert_scad_to_ocad,
            open_in_orcaslicer,
            read_document,
            write_document,
            check_file_mtime,
            get_recent_files,
            record_recent_file,
            chat::get_chat_harnesses,
            chat::load_chat_thread,
            chat::send_chat_message,
        ])
        .run(tauri::generate_context!())
        .expect("error while running OCAD desktop");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_pipeline_produces_binary_frame() {
        let paths = AppPaths::discover();
        let engine = EngineClient::new(paths.engine, paths.lib);
        let scad = ScadImporter::new(paths.scad);
        let source = "cube ~size:(v 20. 20. 20.) ()\n-- cylinder ~radius:5. ~height:40. ()\n";
        let (request, diagnostics) =
            evaluate_request(&engine, &scad, source, "ocad", None, 2000, 15.0).unwrap();
        let backend = kernel_host::default_backend();
        let eval = kernel_host::realize_with(backend, &request.tree, request.tessellation).unwrap();
        assert!(!eval.mesh.triangles.is_empty());
        let meta = RenderMeta {
            backend: backend.name().to_string(),
            fidelity: eval.fidelity.as_str().to_string(),
            why_not_brep: eval.why_not_brep,
            degradations: eval.degradations,
            diagnostics,
            vertices: eval.mesh.vertices.len(),
            triangles: eval.mesh.triangles.len(),
            elapsed_ms: 1.0,
        };
        let frame = encode_mesh_frame(&meta, &eval.mesh);
        assert_eq!(&frame[0..4], b"OCAD");
    }
}
