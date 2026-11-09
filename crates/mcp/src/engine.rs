use anyhow::{Context, Result};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

#[derive(Debug)]
#[allow(dead_code)]
pub enum EngineStatus {
    Stopped,
    Running(Engine),
    Failed(String),
}

#[allow(dead_code)]
impl EngineStatus {
    pub fn is_stopped(&self) -> bool {
        matches!(self, Self::Stopped)
    }

    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running(_))
    }

    pub fn is_failed(&self) -> bool {
        matches!(self, Self::Failed(_))
    }

    pub fn failure_reason(&self) -> Option<&str> {
        match self {
            Self::Failed(reason) => Some(reason),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub enum EvalError {
    Model(String),
    Connection(String),
}

impl std::fmt::Display for EvalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Model(message) => write!(f, "the Engine reported {message}"),
            Self::Connection(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for EvalError {}

#[derive(Debug)]
pub struct Engine {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next_id: u64,
}

impl Engine {
    pub fn spawn(binary: &Path, lib: &Path) -> Result<Self> {
        let mut child = Command::new(binary)
            .arg(lib)
            .arg("2")
            .arg("256")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .with_context(|| format!("spawning the Engine at {}", binary.display()))?;
        let input = child.stdin.take().context("Engine stdin is not piped")?;
        let output = BufReader::new(child.stdout.take().context("Engine stdout is not piped")?);
        Ok(Self {
            child,
            input,
            output,
            next_id: 1,
        })
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn evaluate(&mut self, source: &str, deadline_ms: u64, deg: f64) -> Result<String, EvalError> {
        if !self.is_alive() {
            return Err(EvalError::Connection("the Engine process is not running".to_string()));
        }
        let id = self.next_id;
        self.next_id += 1;
        let payload = source.as_bytes();
        if let Err(error) = writeln!(
            self.input,
            "EVAL {} {} {} {}",
            id,
            deadline_ms,
            deg,
            payload.len()
        ) {
            return Err(EvalError::Connection(format!("writing to Engine: {error}")));
        }
        if let Err(error) = self.input.write_all(payload) {
            return Err(EvalError::Connection(format!("writing payload to Engine: {error}")));
        }
        if let Err(error) = self.input.flush() {
            return Err(EvalError::Connection(format!("flushing Engine stdin: {error}")));
        }

        let mut header = String::new();
        match self.output.read_line(&mut header) {
            Ok(0) => return Err(EvalError::Connection("the Engine closed the connection".to_string())),
            Ok(_) => {}
            Err(error) => return Err(EvalError::Connection(format!("reading Engine header: {error}"))),
        }
        let header = header.trim_end_matches(['\n', '\r']);
        let parts: Vec<&str> = header.split_whitespace().collect();
        if parts.len() < 3 {
            return Err(EvalError::Connection(format!("unexpected Engine header: {header:?}")));
        }
        let len: usize = match parts[2].parse() {
            Ok(len) => len,
            Err(error) => return Err(EvalError::Connection(format!("invalid length in Engine header {header:?}: {error}"))),
        };
        let mut body = vec![0u8; len];
        if let Err(error) = self.output.read_exact(&mut body) {
            return Err(EvalError::Connection(format!("reading {len}-byte Engine reply: {error}")));
        }
        let text = match String::from_utf8(body) {
            Ok(text) => text,
            Err(error) => return Err(EvalError::Connection(format!("the Engine reply is not UTF-8: {error}"))),
        };
        match parts[0] {
            "OK" => Ok(text),
            "ERR" => Err(EvalError::Model(text.trim().to_string())),
            other => Err(EvalError::Connection(format!("unexpected Engine reply {other:?}"))),
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.input.write_all(b"SHUTDOWN\n");
        let _ = self.input.flush();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn default_engine_path(root: &Path) -> PathBuf {
    root.join("engine/_build/default/bin/serve.bc")
}

pub fn default_lib_path(root: &Path) -> PathBuf {
    root.join("engine/_build/default/lib")
}
