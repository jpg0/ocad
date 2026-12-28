use anyhow::{Context, Result};
use std::io::{BufRead, BufReader, Write};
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

const SAFE_ENGINE_ENV_VARS: &[&str] = &["PATH", "TMPDIR", "TEMP", "TMP", "LC_ALL", "LANG"];

fn build_engine_command(binary: &Path, lib: &Path) -> Command {
    let mut cmd = Command::new(binary);
    cmd.env_clear();
    for key in SAFE_ENGINE_ENV_VARS {
        if let Some(val) = std::env::var_os(key) {
            cmd.env(key, val);
        }
    }
    cmd.arg(lib)
        .arg("2")
        .arg("256")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    cmd
}

pub(crate) fn eval_over_streams<W: Write, R: BufRead>(
    writer: &mut W,
    reader: &mut R,
    id: u64,
    source: &str,
    deadline_ms: u64,
    deg: f64,
) -> Result<String, EvalError> {
    let payload = source.as_bytes();
    if let Err(error) = writeln!(writer, "EVAL {} {} {} {}", id, deadline_ms, deg, payload.len()) {
        return Err(EvalError::Connection(format!("writing to Engine: {error}")));
    }
    if !payload.is_empty() {
        if let Err(error) = writer.write_all(payload) {
            return Err(EvalError::Connection(format!(
                "writing payload to Engine: {error}"
            )));
        }
    }
    if let Err(error) = writer.flush() {
        return Err(EvalError::Connection(format!(
            "flushing Engine stdin: {error}"
        )));
    }

    let mut header = String::new();
    match reader.read_line(&mut header) {
        Ok(0) => {
            return Err(EvalError::Connection(
                "the Engine closed the connection".to_string(),
            ));
        }
        Ok(_) => {}
        Err(error) => {
            return Err(EvalError::Connection(format!(
                "reading Engine header: {error}"
            )));
        }
    }
    let header = header.trim_end_matches(['\n', '\r']);
    let parts: Vec<&str> = header.split_whitespace().collect();
    if parts.len() < 3 {
        return Err(EvalError::Connection(format!(
            "unexpected Engine header: {header:?}"
        )));
    }
    let len: usize = match parts[2].parse() {
        Ok(len) => len,
        Err(error) => {
            return Err(EvalError::Connection(format!(
                "invalid length in Engine header {header:?}: {error}"
            )));
        }
    };
    let mut body = vec![0u8; len];
    if let Err(error) = reader.read_exact(&mut body) {
        return Err(EvalError::Connection(format!(
            "reading {len}-byte Engine reply: {error}"
        )));
    }
    let text = match String::from_utf8(body) {
        Ok(text) => text,
        Err(error) => {
            return Err(EvalError::Connection(format!(
                "the Engine reply is not UTF-8: {error}"
            )));
        }
    };
    match parts[0] {
        "OK" => Ok(text),
        "ERR" => Err(EvalError::Model(text.trim().to_string())),
        other => Err(EvalError::Connection(format!(
            "unexpected Engine reply {other:?}"
        ))),
    }
}

impl Engine {
    pub fn spawn(binary: &Path, lib: &Path) -> Result<Self> {
        let mut child = build_engine_command(binary, lib)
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
        eval_over_streams(&mut self.input, &mut self.output, id, source, deadline_ms, deg)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn build_engine_command_clears_secrets() {
        let secret_keys = [
            "ANTHROPIC_API_KEY",
            "OCAD_AUTH_TOKEN",
            "MANYFOLD_CLIENT_SECRET",
            "PANCAKE_TOKEN",
        ];
        for key in secret_keys {
            std::env::set_var(key, "test-secret-value");
        }
        let cmd = build_engine_command(Path::new("/bin/engine"), Path::new("/opt/lib"));
        let envs: HashMap<_, _> = cmd
            .get_envs()
            .filter_map(|(k, v)| v.map(|val| (k.to_os_string(), val.to_os_string())))
            .collect();
        for key in secret_keys {
            assert!(!envs.contains_key(std::ffi::OsStr::new(key)));
        }
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args.len(), 3);
        assert_eq!(args[0], std::ffi::OsStr::new("/opt/lib"));
        assert_eq!(args[1], std::ffi::OsStr::new("2"));
        assert_eq!(args[2], std::ffi::OsStr::new("256"));
        for key in secret_keys {
            std::env::remove_var(key);
        }
    }

    #[test]
    fn eval_over_streams_handles_ok_and_empty_payload() {
        let mut writer = Vec::new();
        let body = r#"{"ok":true}"#;
        let reply = format!("OK 3 {}\n{}", body.len(), body);
        let mut reader = BufReader::new(reply.as_bytes());
        let text = eval_over_streams(&mut writer, &mut reader, 3, "cube 1", 10_000, 15.0).unwrap();
        assert_eq!(
            String::from_utf8(writer).unwrap(),
            "EVAL 3 10000 15 6\ncube 1"
        );
        assert_eq!(text, body);

        let mut writer = Vec::new();
        let mut reader = BufReader::new(&b"OK 4 0\r\n"[..]);
        let text = eval_over_streams(&mut writer, &mut reader, 4, "", 500, 2.0).unwrap();
        assert_eq!(String::from_utf8(writer).unwrap(), "EVAL 4 500 2 0\n");
        assert_eq!(text, "");
    }

    #[test]
    fn eval_over_streams_classifies_model_and_connection_errors() {
        let err_body = "  syntax error\n";
        let reply = format!("ERR 1 {}\n{}", err_body.len(), err_body);
        let mut writer = Vec::new();
        let mut reader = BufReader::new(reply.as_bytes());
        match eval_over_streams(&mut writer, &mut reader, 1, "bad", 1000, 2.0) {
            Err(EvalError::Model(msg)) => assert_eq!(msg, "syntax error"),
            other => panic!("expected EvalError::Model, got {other:?}"),
        }

        for raw in [
            b"".as_slice(),
            b"OK 1\n".as_slice(),
            b"OK 1 abc\n".as_slice(),
            b"OK 1 5\nhi".as_slice(),
            b"OK 1 2\n\xff\xfe".as_slice(),
            b"NOPE 1 2\nhi".as_slice(),
        ] {
            let mut writer = Vec::new();
            let mut reader = BufReader::new(raw);
            match eval_over_streams(&mut writer, &mut reader, 1, "m", 100, 1.0) {
                Err(EvalError::Connection(_)) => {}
                other => panic!("expected EvalError::Connection for {raw:?}, got {other:?}"),
            }
        }
    }
}
