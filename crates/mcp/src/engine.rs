use anyhow::{bail, Context, Result};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// A warm Engine (`serve <libdir> [pool-size] [max-evals]`), spoken to over the
/// framed protocol in `engine/bin/protocol.ml`. One child per MCP session.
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

    /// `EVAL <id> <deadline_ms> <deg> <len>\n<source>` -> `OK|ERR <id> <len>\n<json>`.
    pub fn evaluate(&mut self, source: &str, deadline_ms: u64, deg: f64) -> Result<String> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = source.as_bytes();
        writeln!(
            self.input,
            "EVAL {} {} {} {}",
            id,
            deadline_ms,
            deg,
            payload.len()
        )?;
        self.input.write_all(payload)?;
        self.input.flush()?;

        let mut header = String::new();
        if self.output.read_line(&mut header)? == 0 {
            bail!("the Engine closed the connection");
        }
        let header = header.trim_end_matches(['\n', '\r']);
        let parts: Vec<&str> = header.split_whitespace().collect();
        if parts.len() < 3 {
            bail!("unexpected Engine header: {header:?}");
        }
        let len: usize = parts[2]
            .parse()
            .with_context(|| format!("unexpected Engine header: {header:?}"))?;
        let mut body = vec![0u8; len];
        self.output
            .read_exact(&mut body)
            .with_context(|| format!("reading the {len}-byte Engine reply"))?;
        let text = String::from_utf8(body).context("the Engine reply is not UTF-8")?;
        match parts[0] {
            "OK" => Ok(text),
            "ERR" => bail!("the Engine reported {}", text.trim()),
            other => bail!("unexpected Engine reply {other:?}"),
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
