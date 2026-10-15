use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use scad_import::{diagnostics, dsl, import, tree, Diag, Mode};

const HELP: &str = "\
scad-import — convert OpenSCAD (.scad) to a Geometry tree, a Modelling DSL Model,
or an STL.

USAGE:
    scad-import [OPTIONS] <input.scad> [output]

ARGS:
    <input.scad>   The OpenSCAD source. `-` reads from stdin.
    [output]       Where to write. `-` (or omitted) writes to stdout.

OPTIONS:
    -t, --to <FORMAT>   json | ml | stl. Defaults to the output extension, then json.
        --deg <DEGREES> Tessellation tolerance for STL (default 15).
        --base-dir <DIR> Resolve `include`/`use` against DIR, not the input's.
        --diagnostics <MODE> text | json diagnostics on stderr (default text).
    -o, --output <PATH> Same as the positional [output].
    -h, --help          Print this help.
    -V, --version       Print the version.

EXAMPLES:
    scad-import part.scad part.json
    scad-import part.scad part.ml
    scad-import part.scad part.stl
    cat part.scad | scad-import - --to json
    cat part.scad | scad-import - --to json --diagnostics json
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Json,
    Ml,
    Stl,
}

impl Format {
    fn parse(s: &str) -> Option<Format> {
        match s.to_ascii_lowercase().as_str() {
            "json" | "tree" => Some(Format::Json),
            "ml" | "dsl" | "model" => Some(Format::Ml),
            "stl" => Some(Format::Stl),
            _ => None,
        }
    }

    fn from_path(path: &Path) -> Option<Format> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "json" => Some(Format::Json),
            "ml" => Some(Format::Ml),
            "stl" => Some(Format::Stl),
            _ => None,
        }
    }
}

struct Config {
    input: String,
    output: Option<String>,
    to: Option<Format>,
    deg: f64,
    base_dir: Option<PathBuf>,
    diagnostics: Mode,
}

enum Failure {
    Diagnostic(Diag),
    Message(String),
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Failure::Message(message)
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Diagnostic(diag)) => {
            diagnostics::emit_error(&diag);
            ExitCode::FAILURE
        }
        Err(Failure::Message(message)) => {
            eprintln!("scad-import: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Failure> {
    let Some(config) = parse_args(std::env::args().skip(1).collect())? else {
        return Ok(());
    };
    diagnostics::set_mode(config.diagnostics);

    let base_dir = config.base_dir.clone().unwrap_or_else(|| {
        if config.input == "-" {
            PathBuf::from(".")
        } else {
            Path::new(&config.input)
                .parent()
                .map(Path::to_path_buf)
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| PathBuf::from("."))
        }
    });

    let source = read_input(&config.input).map_err(|e| format!("cannot read input: {e}"))?;

    let imported = import(&source, &base_dir).map_err(Failure::Diagnostic)?;
    for w in &imported.warnings {
        diagnostics::emit_warning(w);
    }

    let format = config
        .to
        .or_else(|| {
            config
                .output
                .as_deref()
                .and_then(|p| Format::from_path(Path::new(p)))
        })
        .unwrap_or(Format::Json);

    let bytes: Vec<u8> = match format {
        Format::Json => {
            let mut s = tree::to_json(&imported.shape, config.deg);
            s.push('\n');
            s.into_bytes()
        }
        Format::Ml => {
            let mut s = format!(
                "(* Imported from {} by scad-import. *)\n",
                if config.input == "-" {
                    "stdin".to_string()
                } else {
                    config.input.clone()
                }
            );
            s.push_str(&dsl::to_dsl(&imported.shape));
            s.push('\n');
            s.into_bytes()
        }
        Format::Stl => scad_import::to_stl(&imported.shape, config.deg)
            .map_err(|e| format!("realizing STL: {e:#}"))?,
    };

    write_output(config.output.as_deref(), &bytes)?;
    Ok(())
}

fn parse_args(args: Vec<String>) -> Result<Option<Config>, String> {
    let mut positional: Vec<String> = Vec::new();
    let mut to: Option<Format> = None;
    let mut output: Option<String> = None;
    let mut deg: f64 = 15.0;
    let mut base_dir: Option<PathBuf> = None;
    let mut diagnostics = Mode::Text;

    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("scad-import {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "-t" | "--to" => {
                i += 1;
                let v = args.get(i).ok_or("--to needs a value (json|ml|stl)")?;
                to = Some(Format::parse(v).ok_or_else(|| format!("unknown format `{v}`"))?);
            }
            "-o" | "--output" => {
                i += 1;
                output = Some(args.get(i).ok_or("--output needs a path")?.clone());
            }
            "--deg" => {
                i += 1;
                let v = args.get(i).ok_or("--deg needs a number")?;
                deg = v
                    .parse()
                    .map_err(|_| format!("--deg: `{v}` is not a number"))?;
                if deg <= 0.0 {
                    return Err("--deg must be positive".to_string());
                }
            }
            "--base-dir" => {
                i += 1;
                let v = args.get(i).ok_or("--base-dir needs a directory")?;
                base_dir = Some(PathBuf::from(v));
            }
            "--diagnostics" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or("--diagnostics needs a mode (text|json)")?;
                diagnostics = Mode::parse(v)
                    .ok_or_else(|| format!("--diagnostics: unknown mode `{v}` (text|json)"))?;
            }
            "-" => positional.push("-".to_string()),
            other if other.starts_with('-') && other.len() > 1 => {
                return Err(format!("unknown option `{other}` (try --help)"));
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }

    if output.is_none() && positional.len() > 1 {
        output = Some(positional[1].clone());
    }
    let input = positional
        .first()
        .cloned()
        .ok_or("no input file (try --help)")?;

    Ok(Some(Config {
        input,
        output,
        to,
        deg,
        base_dir,
        diagnostics,
    }))
}

fn read_input(path: &str) -> std::io::Result<String> {
    if path == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    } else {
        std::fs::read_to_string(path)
    }
}

fn write_output(path: Option<&str>, bytes: &[u8]) -> Result<(), String> {
    match path {
        None | Some("-") => std::io::stdout()
            .write_all(bytes)
            .map_err(|e| format!("writing to stdout: {e}")),
        Some(p) => std::fs::write(p, bytes).map_err(|e| format!("writing {p}: {e}")),
    }
}
