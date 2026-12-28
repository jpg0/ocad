use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Mutex;

#[derive(Debug, Clone, Deserialize)]
pub struct EngineDiagnostic {
    pub phase: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub enum EvalResult {
    Request(String),
    Diagnostic(EngineDiagnostic),
}

struct EngineProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

const SAFE_ENGINE_ENV_VARS: &[&str] = &["PATH", "TMPDIR", "TEMP", "TMP", "LC_ALL", "LANG"];

fn build_engine_command(binary: &Path, lib_dir: &Path) -> Command {
    let mut cmd = Command::new(binary);
    cmd.env_clear();
    for key in SAFE_ENGINE_ENV_VARS {
        if let Some(val) = std::env::var_os(key) {
            cmd.env(key, val);
        }
    }
    cmd.arg(lib_dir)
        .arg("2")
        .arg("100")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

pub(crate) fn eval_over_streams<W: Write, R: BufRead>(
    writer: &mut W,
    reader: &mut R,
    id: u64,
    model: &str,
    deadline_ms: u64,
    tessellation_deg: f64,
) -> Result<EvalResult> {
    let payload = model.as_bytes();
    let header = format!(
        "EVAL {} {} {} {}\n",
        id,
        deadline_ms,
        tessellation_deg,
        payload.len()
    );
    writer.write_all(header.as_bytes())?;
    if !payload.is_empty() {
        writer.write_all(payload)?;
    }
    writer.flush()?;

    let mut line = String::new();
    let n = reader.read_line(&mut line)?;
    if n == 0 {
        bail!("Engine closed the connection");
    }
    let trimmed = line.trim_end_matches(['\n', '\r']);
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if parts.len() < 3 {
        bail!("unexpected Engine header: {}", trimmed);
    }
    let length: usize = parts[2]
        .parse()
        .map_err(|_| anyhow!("invalid Engine length in header: {}", trimmed))?;
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    let text = String::from_utf8_lossy(&body).into_owned();
    match parts[0] {
        "OK" => Ok(EvalResult::Request(text)),
        "ERR" => {
            let diagnostic =
                serde_json::from_slice::<EngineDiagnostic>(&body).unwrap_or_else(|_| {
                    EngineDiagnostic {
                        phase: "engine".to_string(),
                        message: text,
                    }
                });
            Ok(EvalResult::Diagnostic(diagnostic))
        }
        other => bail!("unexpected Engine status: {}", other),
    }
}

impl EngineProcess {
    fn spawn(binary: &Path, lib_dir: &Path) -> Result<Self> {
        if !binary.exists() {
            bail!(
                "Engine binary not found at {} (run `cd engine && dune build`)",
                binary.display()
            );
        }
        let mut cmd = build_engine_command(binary, lib_dir);
        let mut child = cmd
            .spawn()
            .with_context(|| format!("spawning Engine at {}", binary.display()))?;
        let stdin = child.stdin.take().context("Engine stdin missing")?;
        let stdout = BufReader::new(child.stdout.take().context("Engine stdout missing")?);
        Ok(Self {
            child,
            stdin,
            stdout,
            next_id: 1,
        })
    }

    fn evaluate(
        &mut self,
        model: &str,
        deadline_ms: u64,
        tessellation_deg: f64,
    ) -> Result<EvalResult> {
        let id = self.next_id;
        self.next_id += 1;
        eval_over_streams(
            &mut self.stdin,
            &mut self.stdout,
            id,
            model,
            deadline_ms,
            tessellation_deg,
        )
    }
}

impl Drop for EngineProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct EngineClient {
    binary: PathBuf,
    lib_dir: PathBuf,
    process: Mutex<Option<EngineProcess>>,
}

impl EngineClient {
    pub fn new(binary: PathBuf, lib_dir: PathBuf) -> Self {
        Self {
            binary,
            lib_dir,
            process: Mutex::new(None),
        }
    }

    pub fn evaluate(
        &self,
        model: &str,
        deadline_ms: u64,
        tessellation_deg: f64,
    ) -> Result<EvalResult> {
        let mut guard = self
            .process
            .lock()
            .map_err(|_| anyhow!("Engine lock poisoned"))?;
        if guard.is_none() {
            *guard = Some(EngineProcess::spawn(&self.binary, &self.lib_dir)?);
        }
        let proc = guard.as_mut().unwrap();
        match proc.evaluate(model, deadline_ms, tessellation_deg) {
            Ok(res) => Ok(res),
            Err(_) => {
                *guard = Some(EngineProcess::spawn(&self.binary, &self.lib_dir)?);
                guard
                    .as_mut()
                    .unwrap()
                    .evaluate(model, deadline_ms, tessellation_deg)
            }
        }
    }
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
        assert_eq!(args[2], std::ffi::OsStr::new("100"));
        for key in secret_keys {
            std::env::remove_var(key);
        }
    }

    #[test]
    fn eval_over_streams_handles_ok_and_empty_payload() {
        let mut writer = Vec::new();
        let body = r#"{"ok":true}"#;
        let reply = format!("OK 7 {}\n{}", body.len(), body);
        let mut reader = BufReader::new(reply.as_bytes());
        let res = eval_over_streams(&mut writer, &mut reader, 7, "box 1", 2500, 1.5).unwrap();
        assert_eq!(
            String::from_utf8(writer).unwrap(),
            "EVAL 7 2500 1.5 5\nbox 1"
        );
        match res {
            EvalResult::Request(text) => assert_eq!(text, body),
            EvalResult::Diagnostic(d) => panic!("unexpected diagnostic: {d:?}"),
        }

        let mut writer = Vec::new();
        let mut reader = BufReader::new(&b"OK 8 0\n"[..]);
        let res = eval_over_streams(&mut writer, &mut reader, 8, "", 100, 2.0).unwrap();
        assert_eq!(String::from_utf8(writer).unwrap(), "EVAL 8 100 2 0\n");
        match res {
            EvalResult::Request(text) => assert_eq!(text, ""),
            EvalResult::Diagnostic(d) => panic!("unexpected diagnostic: {d:?}"),
        }
    }

    #[test]
    fn eval_over_streams_handles_diagnostic_json_and_text_fallback() {
        let json_body = r#"{"phase":"typecheck","message":"bad type"}"#;
        let reply = format!("ERR 1 {}\n{}", json_body.len(), json_body);
        let mut writer = Vec::new();
        let mut reader = BufReader::new(reply.as_bytes());
        match eval_over_streams(&mut writer, &mut reader, 1, "x", 500, 2.0).unwrap() {
            EvalResult::Diagnostic(d) => {
                assert_eq!(d.phase, "typecheck");
                assert_eq!(d.message, "bad type");
            }
            EvalResult::Request(_) => panic!("expected diagnostic"),
        }

        let text_body = "boom";
        let reply = format!("ERR 2 {}\r\n{}", text_body.len(), text_body);
        let mut writer = Vec::new();
        let mut reader = BufReader::new(reply.as_bytes());
        match eval_over_streams(&mut writer, &mut reader, 2, "x", 500, 2.0).unwrap() {
            EvalResult::Diagnostic(d) => {
                assert_eq!(d.phase, "engine");
                assert_eq!(d.message, "boom");
            }
            EvalResult::Request(_) => panic!("expected diagnostic"),
        }
    }

    #[test]
    fn eval_over_streams_rejects_malformed_protocol() {
        for raw in [
            b"".as_slice(),
            b"OK 1\n".as_slice(),
            b"OK 1 notanumber\n".as_slice(),
            b"OK 1 10\nhi".as_slice(),
            b"WAIT 1 2\nhi".as_slice(),
        ] {
            let mut writer = Vec::new();
            let mut reader = BufReader::new(raw);
            assert!(eval_over_streams(&mut writer, &mut reader, 1, "m", 100, 1.0).is_err());
        }
    }
}
