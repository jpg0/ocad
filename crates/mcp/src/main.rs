mod engine;
mod image;
mod mesh;
mod model;
mod orca;
mod server;
mod silhouette;
mod tools;
mod treeops;
mod util;

use anyhow::{bail, Context, Result};
use kernel_host::Backend;
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = "\
openvcad-mcp -- render and verify OpenVCAD and OpenSCAD models over MCP.

USAGE:
    openvcad-mcp [OPTIONS]
    openvcad-mcp [OPTIONS] --exec <tool> '<json-args>'

OPTIONS:
    --root <DIR>       The OpenVCAD checkout (default: $OPENVCAD_ROOT, then an
                       ancestor of the working directory).
    --engine <PATH>    The Engine binary (default: $OPENVCAD_ENGINE, then
                       <root>/engine/_build/default/bin/serve.bc).
    --lib <DIR>        The Engine's library directory (default: $OPENVCAD_LIB).
    --index <PATH>     Projects index JSON (default: $OPENVCAD_PROJECT_INDEX).
    --backend <NAME>   vcad or occt (default: whichever this build prefers).
    --deg <DEGREES>    Default tessellation tolerance (default: 15).
    --exec <TOOL> <J>  Run one tool with JSON arguments and print the result.
    -h, --help         Print this help.
    -V, --version      Print the version.

Without --exec this speaks the Model Context Protocol on stdin/stdout.

The tools are: render, meshcheck, section, leaktest, geomdiff, verify, silhouette, xsection, view,
rename, list_projects, read_project_file, read_chat, search_chats, orca_status, orca_send_model,
orca_plate, orca_presets, orca_config, orca_slice, orca_preview, orca_printer, orca_save_project.
";

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("openvcad-mcp: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<ExitCode> {
    let mut root: Option<PathBuf> = None;
    let mut engine: Option<PathBuf> = None;
    let mut lib: Option<PathBuf> = None;
    let mut index: Option<PathBuf> = None;
    let mut backend: Option<Backend> = None;
    let mut deg: f64 = 15.0;
    let mut exec: Option<(String, String)> = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--root" => root = Some(PathBuf::from(value(&mut args, "--root")?)),
            "--engine" => engine = Some(PathBuf::from(value(&mut args, "--engine")?)),
            "--lib" => lib = Some(PathBuf::from(value(&mut args, "--lib")?)),
            "--index" => index = Some(PathBuf::from(value(&mut args, "--index")?)),
            "--backend" => {
                let name = value(&mut args, "--backend")?;
                backend = Some(
                    Backend::parse(&name).with_context(|| format!("unknown backend {name:?}"))?,
                );
            }
            "--deg" => {
                let raw = value(&mut args, "--deg")?;
                deg = raw
                    .parse()
                    .with_context(|| format!("--deg: {raw:?} is not a number"))?;
                if !deg.is_finite() || deg <= 0.0 {
                    bail!("--deg must be positive");
                }
            }
            "--exec" => {
                let tool = value(&mut args, "--exec")?;
                let payload = args.next().unwrap_or_else(|| "{}".to_string());
                exec = Some((tool, payload));
            }
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(ExitCode::SUCCESS);
            }
            "-V" | "--version" => {
                println!("openvcad-mcp {}", env!("CARGO_PKG_VERSION"));
                return Ok(ExitCode::SUCCESS);
            }
            other => bail!("unknown argument {other:?} (try --help)"),
        }
    }

    let index = index.or_else(|| {
        std::env::var_os("OPENVCAD_PROJECT_INDEX")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    });
    let backend = backend.unwrap_or_else(kernel_host::default_backend);
    let mut renderer = model::Renderer::new(root, engine, lib, backend, deg)?.with_index_path(index);

    if let Some((tool, payload)) = exec {
        let value: serde_json::Value =
            serde_json::from_str(&payload).context("--exec arguments must be JSON")?;
        let object = value
            .as_object()
            .cloned()
            .context("--exec arguments must be a JSON object")?;
        return match tools::dispatch(&mut renderer, &tool, &object) {
            Ok(result) => {
                println!("{}", serde_json::to_string_pretty(&result.value)?);
                Ok(ExitCode::SUCCESS)
            }
            Err(message) => {
                eprintln!("{message}");
                Ok(ExitCode::FAILURE)
            }
        };
    }

    server::serve(renderer, deg)
}

fn value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String> {
    args.next().with_context(|| format!("{flag} needs a value"))
}
