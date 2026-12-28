use anyhow::{anyhow, bail, Context, Result};
use kernel_host::geometry::{Op, Request, Tessellation, Tree};
use kernel_host::kernel::Evaluation;
use kernel_host::Backend;
use serde_json::{Map, Value};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

pub use crate::engine::EngineStatus;
use crate::engine::{default_engine_path, default_lib_path, Engine, EvalError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Ocad,
    Openscad,
}

impl Language {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "ocad" | "ml" | "ocaml" => Some(Self::Ocad),
            "openscad" | "scad" => Some(Self::Openscad),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ocad => "ocad",
            Self::Openscad => "openscad",
        }
    }

    pub fn from_path(path: &Path) -> Self {
        match path.extension().and_then(|e| e.to_str()) {
            Some("scad") => Self::Openscad,
            _ => Self::Ocad,
        }
    }
}

pub struct ModelSpec {
    pub source: String,
    pub language: Language,
    pub base_dir: PathBuf,
    pub label: String,
    pub stamp: u128,
}

impl ModelSpec {
    pub fn from_path(
        path: &Path,
        language: Option<Language>,
        defines: Option<&Map<String, Value>>,
    ) -> Result<Self> {
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()?.join(path)
        };
        let path = path
            .canonicalize()
            .with_context(|| format!("cannot find the model at {}", path.display()))?;
        let raw = std::fs::read_to_string(&path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        let language = language.unwrap_or_else(|| Language::from_path(&path));
        let base_dir = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("model")
            .to_string();
        let stamp = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Ok(Self {
            source: apply_defines(&raw, language, defines)?,
            language,
            base_dir,
            label,
            stamp,
        })
    }

    pub fn from_source(
        source: &str,
        language: Language,
        base_dir: PathBuf,
        defines: Option<&Map<String, Value>>,
    ) -> Result<Self> {
        Ok(Self {
            source: apply_defines(source, language, defines)?,
            language,
            base_dir,
            label: "<inline>".to_string(),
            stamp: 0,
        })
    }
}

pub fn spec_from_value(
    value: &Value,
    language: Option<Language>,
    defines: Option<&Map<String, Value>>,
    base_dir: Option<PathBuf>,
) -> Result<ModelSpec> {
    match value {
        Value::String(path) => ModelSpec::from_path(Path::new(path), language, defines),
        Value::Object(object) => {
            let language = match object.get("language").and_then(Value::as_str) {
                Some(name) => Some(Language::parse(name).ok_or_else(|| {
                    anyhow!("unknown language {name:?}; use ocad or openscad")
                })?),
                None => language,
            };
            let defines = object.get("defines").and_then(Value::as_object).or(defines);
            let base_dir = object
                .get("base_dir")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .or(base_dir);
            if let Some(path) = object.get("path").and_then(Value::as_str) {
                ModelSpec::from_path(Path::new(path), language, defines)
            } else if let Some(source) = object.get("source").and_then(Value::as_str) {
                let base_dir = base_dir.unwrap_or(std::env::current_dir()?);
                ModelSpec::from_source(
                    source,
                    language.unwrap_or(Language::Ocad),
                    base_dir,
                    defines,
                )
            } else {
                bail!("a model object needs `path` or `source`")
            }
        }
        _ => bail!("a model must be a path string or an object with `path` or `source`"),
    }
}

pub fn spec_from_tool_args(args: &Map<String, Value>) -> Result<ModelSpec> {
    if let Some(value) = args.get("model") {
        let language = language_arg(args)?;
        let defines = args.get("defines").and_then(Value::as_object);
        let base_dir = args
            .get("base_dir")
            .and_then(Value::as_str)
            .map(PathBuf::from);
        return spec_from_value(value, language, defines, base_dir);
    }
    if let Some(source) = args.get("source").and_then(Value::as_str) {
        let language = language_arg(args)?.unwrap_or(Language::Ocad);
        let defines = args.get("defines").and_then(Value::as_object);
        let base_dir = args
            .get("base_dir")
            .and_then(Value::as_str)
            .map(PathBuf::from)
            .unwrap_or(std::env::current_dir()?);
        return ModelSpec::from_source(source, language, base_dir, defines);
    }
    bail!("give `model` (a path) or `source` plus `language`")
}

fn language_arg(args: &Map<String, Value>) -> Result<Option<Language>> {
    match args.get("language").and_then(Value::as_str) {
        Some(name) => Ok(Some(Language::parse(name).ok_or_else(|| {
            anyhow!("unknown language {name:?}; use ocad or openscad")
        })?)),
        None => Ok(None),
    }
}

fn apply_defines(
    source: &str,
    language: Language,
    defines: Option<&Map<String, Value>>,
) -> Result<String> {
    let Some(defines) = defines else {
        return Ok(source.to_string());
    };
    if defines.is_empty() {
        return Ok(source.to_string());
    }
    let mut prefix = String::new();
    for (name, value) in defines {
        if language == Language::Ocad && name.starts_with(|c: char| c.is_ascii_uppercase()) {
            bail!(
                "{name:?} cannot be an OCaml binding: define names must start with a lowercase letter"
            );
        }
        if !valid_identifier(name, language) {
            bail!("invalid define name {name:?}");
        }
        let literal = literal(value)?;
        match language {
            Language::Openscad => prefix.push_str(&format!("{name} = {literal};\n")),
            Language::Ocad => prefix.push_str(&format!("let {name} = {literal} in\n")),
        }
    }
    Ok(match language {
        Language::Openscad => prefix + source,
        Language::Ocad => format!("{prefix}(\n{source}\n)"),
    })
}

fn valid_identifier(name: &str, language: Language) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let first_ok = first.is_ascii_alphabetic()
        || first == '_'
        || (language == Language::Openscad && first == '$');
    first_ok && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\'')
}

fn literal(value: &Value) -> Result<String> {
    match value {
        Value::Number(n) => Ok(n.to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        Value::String(s) => Ok(quote(s)),
        _ => bail!("define values must be numbers, strings or booleans"),
    }
}

fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

pub struct Prepared {
    pub tree: Tree,
    pub deg: f64,
    pub warnings: Vec<String>,
}

pub struct Rendered {
    pub evaluation: Evaluation,
    pub warnings: Vec<String>,
    pub cache_hit: bool,
    pub elapsed_ms: f64,
}

pub struct Renderer {
    pub root: Option<PathBuf>,
    pub engine_path: Option<PathBuf>,
    pub lib_dir: Option<PathBuf>,
    pub index_path: Option<PathBuf>,
    pub backend: Backend,
    pub deg: f64,
    pub engine: EngineStatus,
    cache: Vec<(u64, Evaluation, Vec<String>)>,
}

impl Renderer {
    pub fn new(
        root: Option<PathBuf>,
        engine_path: Option<PathBuf>,
        lib_dir: Option<PathBuf>,
        backend: Backend,
        deg: f64,
    ) -> Result<Self> {
        let root = match root {
            Some(root) => Some(root.canonicalize().unwrap_or(root)),
            None => discover_root(),
        };
        Ok(Self {
            root,
            engine_path,
            lib_dir,
            index_path: None,
            backend,
            deg,
            engine: EngineStatus::Stopped,
            cache: Vec::new(),
        })
    }

    pub fn with_index_path(mut self, index_path: Option<PathBuf>) -> Self {
        self.index_path = index_path;
        self
    }

    pub fn backend(&self, requested: Option<&str>) -> Result<Backend> {
        let Some(name) = requested else {
            return Ok(self.backend);
        };
        let backend = Backend::parse(name)
            .ok_or_else(|| anyhow!("unknown backend {name:?}; try occt"))?;
        let available = kernel_host::available_backends();
        if !available.contains(&backend) {
            let names: Vec<&str> = available.iter().map(|b| b.name()).collect();
            bail!(
                "this build has no {name} backend (built with: {})",
                names.join(", ")
            );
        }
        Ok(backend)
    }

    pub fn prepare(&mut self, spec: &ModelSpec, deg: f64) -> Result<Prepared> {
        match spec.language {
            Language::Openscad => {
                let imported = scad_import::import(&spec.source, &spec.base_dir)
                    .map_err(|diag| anyhow!("{diag}"))?;
                let warnings = imported
                    .warnings
                    .iter()
                    .map(|w| w.message.clone())
                    .collect();
                let request = scad_import::tree::to_request(&imported.shape, deg);
                Ok(Prepared {
                    tree: request.tree,
                    deg: request.tessellation.deg,
                    warnings,
                })
            }
            Language::Ocad => {
                let source = spec.source.clone();
                let json = self.evaluate_ocad(&source, deg)?;
                let request: Request = serde_json::from_str(&json)
                    .with_context(|| "the Engine returned a request this Kernel cannot read")?;
                Ok(Prepared {
                    tree: request.tree,
                    deg: request.tessellation.deg,
                    warnings: Vec::new(),
                })
            }
        }
    }

    pub fn realize(&self, tree: &Tree, deg: f64, backend: Backend) -> Result<Evaluation> {
        kernel_host::realize_with(backend, tree, Tessellation { deg })
            .with_context(|| format!("the {} Kernel could not realize the tree", backend.name()))
    }

    pub fn render(&mut self, spec: &ModelSpec, deg: f64, backend: Backend) -> Result<Rendered> {
        let key = cache_key(spec, deg, backend);
        if let Some((_, evaluation, warnings)) = self.cache.iter().find(|(k, _, _)| *k == key) {
            return Ok(Rendered {
                evaluation: evaluation.clone(),
                warnings: warnings.clone(),
                cache_hit: true,
                elapsed_ms: 0.0,
            });
        }
        let start = Instant::now();
        let mut prepared = self.prepare(spec, deg)?;
        resolve_step_imports(&mut prepared.tree, &spec.base_dir)?;
        let hulls = crate::treeops::hulls_over_spheres(&prepared.tree);
        if hulls > 0 {
            prepared.warnings.push(format!(
                "{hulls} hull(s) over spheres: a hull of two spheres took about 11 s on OpenCascade in testing. \
                 Build a capsule from a cylinder and a sphere at each end, or hull in 2D and extrude. See dsl_guide."
            ));
        }
        let evaluation = self.realize(&prepared.tree, prepared.deg, backend)?;
        if self.cache.len() >= 8 {
            self.cache.remove(0);
        }
        self.cache
            .push((key, evaluation.clone(), prepared.warnings.clone()));
        Ok(Rendered {
            evaluation,
            warnings: prepared.warnings,
            cache_hit: false,
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
        })
    }

    pub fn ensure_engine(&mut self) -> Result<&mut Engine> {
        let is_running_and_alive = match &mut self.engine {
            EngineStatus::Running(engine) => engine.is_alive(),
            _ => false,
        };

        if !is_running_and_alive {
            let (binary, lib) = match self.engine_paths() {
                Ok(paths) => paths,
                Err(error) => {
                    let message = error.to_string();
                    self.engine = EngineStatus::Failed(message.clone());
                    bail!("{message}");
                }
            };
            match Engine::spawn(&binary, &lib) {
                Ok(engine) => {
                    self.engine = EngineStatus::Running(engine);
                }
                Err(error) => {
                    let message = format!("cannot spawn the Engine: {error}");
                    self.engine = EngineStatus::Failed(message.clone());
                    bail!("{message}");
                }
            }
        }

        match &mut self.engine {
            EngineStatus::Running(engine) => Ok(engine),
            _ => unreachable!(),
        }
    }

    #[allow(dead_code)]
    pub fn engine(&mut self) -> Result<&mut Engine> {
        self.ensure_engine()
    }

    pub fn stop_engine(&mut self) {
        self.engine = EngineStatus::Stopped;
    }

    #[allow(dead_code)]
    pub fn restart_engine(&mut self) -> Result<&mut Engine> {
        self.stop_engine();
        self.ensure_engine()
    }

    pub fn evaluate_ocad(&mut self, source: &str, deg: f64) -> Result<String> {
        let first = {
            let engine = self.ensure_engine()?;
            engine.evaluate(source, 10_000, deg)
        };
        match first {
            Ok(json) => Ok(json),
            Err(EvalError::Model(message)) => {
                bail!("the Engine reported {message}")
            }
            Err(EvalError::Connection(_)) => {
                self.stop_engine();
                let engine = self.ensure_engine()?;
                match engine.evaluate(source, 10_000, deg) {
                    Ok(json) => Ok(json),
                    Err(EvalError::Model(message)) => {
                        bail!("the Engine reported {message}")
                    }
                    Err(EvalError::Connection(message)) => {
                        self.engine = EngineStatus::Failed(message.clone());
                        bail!("the Engine connection failed: {message}")
                    }
                }
            }
        }
    }

    fn engine_paths(&self) -> Result<(PathBuf, PathBuf)> {
        let binary = std::env::var_os("OCAD_ENGINE")
            .map(PathBuf::from)
            .or_else(|| self.engine_path.clone())
            .or_else(|| self.root.as_ref().map(|r| default_engine_path(r)));
        let lib = std::env::var_os("OCAD_LIB")
            .map(PathBuf::from)
            .or_else(|| self.lib_dir.clone())
            .or_else(|| self.root.as_ref().map(|r| default_lib_path(r)));
        match (binary, lib) {
            (Some(binary), Some(lib)) if binary.is_file() && lib.is_dir() => Ok((binary, lib)),
            (Some(binary), Some(lib)) => bail!(
                "the Engine is not built where this server expects it: {} / {}; \
                 pass --engine and --lib, or set OCAD_ENGINE and OCAD_LIB",
                binary.display(),
                lib.display()
            ),
            _ => bail!(
                "cannot find the OCAD Engine; pass --root, --engine/--lib, \
                 or set OCAD_ROOT/OCAD_ENGINE/OCAD_LIB"
            ),
        }
    }
}

fn resolve_step_imports(tree: &mut Tree, base_dir: &Path) -> Result<()> {
    let workspace_canon = std::env::var_os("OCAD_WORKSPACE_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .map(|ws| {
            ws.canonicalize()
                .with_context(|| format!("canonicalizing workspace {}", ws.display()))
        })
        .transpose()?;

    for op in tree.nodes.values_mut() {
        if let Op::StepImport { path } = op {
            let candidate = {
                let raw = Path::new(path.as_str());
                if raw.is_absolute() {
                    raw.to_path_buf()
                } else {
                    base_dir.join(raw)
                }
            };
            let resolved = if let Some(ref ws_canon) = workspace_canon {
                let canon = candidate
                    .canonicalize()
                    .with_context(|| format!("cannot resolve STEP import {}", candidate.display()))?;
                if !canon.starts_with(ws_canon) {
                    bail!(
                        "STEP import {} escapes workspace {}",
                        candidate.display(),
                        ws_canon.display()
                    );
                }
                canon
            } else {
                candidate.canonicalize().unwrap_or(candidate)
            };
            *path = resolved.to_string_lossy().to_string();
        }
    }
    Ok(())
}

fn cache_key(spec: &ModelSpec, deg: f64, backend: Backend) -> u64 {
    let mut hasher = DefaultHasher::new();
    spec.source.hash(&mut hasher);
    spec.language.name().hash(&mut hasher);
    spec.stamp.hash(&mut hasher);
    deg.to_bits().hash(&mut hasher);
    backend.name().hash(&mut hasher);
    hasher.finish()
}

fn discover_root() -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("OCAD_ROOT") {
        return Some(PathBuf::from(root));
    }
    let mut dir = std::env::current_dir().ok()?;
    loop {
        if dir.join("engine").join("dune-project").is_file() {
            return Some(dir);
        }
        if !dir.pop() {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_starts_with_stopped_engine() {
        let renderer = Renderer::new(None, None, None, kernel_host::default_backend(), 15.0).unwrap();
        assert!(renderer.engine.is_stopped());
        assert!(!renderer.engine.is_running());
        assert!(!renderer.engine.is_failed());
    }

    #[test]
    fn stop_engine_transitions_to_stopped() {
        let mut renderer = Renderer::new(None, None, None, kernel_host::default_backend(), 15.0).unwrap();
        renderer.engine = EngineStatus::Failed("simulated failure".to_string());
        assert!(renderer.engine.is_failed());
        assert_eq!(renderer.engine.failure_reason(), Some("simulated failure"));
        renderer.stop_engine();
        assert!(renderer.engine.is_stopped());
    }

    #[test]
    fn ensure_engine_transitions_stopped_to_failed_on_invalid_binary() {
        let mut renderer = Renderer::new(
            None,
            Some(PathBuf::from("/nonexistent/bin/engine")),
            Some(PathBuf::from("/nonexistent/lib")),
            kernel_host::default_backend(),
            15.0,
        )
        .unwrap();
        assert!(renderer.engine.is_stopped());
        let result = renderer.ensure_engine();
        assert!(result.is_err());
        assert!(renderer.engine.is_failed());
        let restart_result = renderer.restart_engine();
        assert!(restart_result.is_err());
        assert!(renderer.engine.is_failed());
    }
}
