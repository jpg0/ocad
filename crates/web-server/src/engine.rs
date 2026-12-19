use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use std::io::{BufRead, BufReader, Read, Write};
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
        let payload = model.as_bytes();
        let header = format!(
            "EVAL {} {} {} {}\n",
            id,
            deadline_ms,
            tessellation_deg,
            payload.len()
        );
        self.stdin.write_all(header.as_bytes())?;
        if !payload.is_empty() {
            self.stdin.write_all(payload)?;
        }
        self.stdin.flush()?;

        let mut line = String::new();
        let n = self.stdout.read_line(&mut line)?;
        if n == 0 {
            bail!("Engine closed the connection");
        }
        let parts: Vec<&str> = line.trim_end().split(' ').collect();
        if parts.len() < 3 {
            bail!("unexpected Engine header: {}", line.trim_end());
        }
        let length: usize = parts[2]
            .parse()
            .map_err(|_| anyhow!("invalid Engine length in header: {}", line.trim_end()))?;
        let mut body = vec![0u8; length];
        self.stdout.read_exact(&mut body)?;
        let text = String::from_utf8_lossy(&body).into_owned();
        if parts[0] == "OK" {
            Ok(EvalResult::Request(text))
        } else {
            let diagnostic = serde_json::from_slice::<EngineDiagnostic>(&body).unwrap_or_else(|_| {
                EngineDiagnostic {
                    phase: "engine".to_string(),
                    message: text,
                }
            });
            Ok(EvalResult::Diagnostic(diagnostic))
        }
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
}
