use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourcePosition {
    pub line: u32,
    pub col: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScadDiagnostic {
    pub kind: String,
    pub phase: Option<String>,
    pub message: String,
    pub position: Option<SourcePosition>,
}

#[derive(Debug, Clone)]
pub struct ScadOutput {
    pub text: String,
    pub diagnostics: Vec<ScadDiagnostic>,
}

pub struct ScadImporter {
    binary: PathBuf,
}

impl ScadImporter {
    pub fn new(binary: PathBuf) -> Self {
        Self { binary }
    }

    pub fn request(
        &self,
        source: &str,
        base_dir: Option<&Path>,
        tessellation_deg: f64,
    ) -> Result<ScadOutput> {
        let deg_str = tessellation_deg.to_string();
        let mut args = vec!["-", "--to", "json", "--diagnostics", "json", "--deg", &deg_str];
        let base_str;
        if let Some(dir) = base_dir {
            base_str = dir.to_string_lossy().into_owned();
            args.push("--base-dir");
            args.push(&base_str);
        }
        self.run(&args, source)
    }

    pub fn to_model(&self, source: &str, base_dir: Option<&Path>) -> Result<ScadOutput> {
        let mut args = vec!["-", "--to", "ml", "--diagnostics", "json"];
        let base_str;
        if let Some(dir) = base_dir {
            base_str = dir.to_string_lossy().into_owned();
            args.push("--base-dir");
            args.push(&base_str);
        }
        self.run(&args, source)
    }

    fn run(&self, args: &[&str], source: &str) -> Result<ScadOutput> {
        if !self.binary.exists() {
            bail!(
                "scad-import not found at {} (run `cargo build -p scad-import`)",
                self.binary.display()
            );
        }
        let mut cmd = Command::new(&self.binary);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd
            .spawn()
            .with_context(|| format!("spawning scad-import at {}", self.binary.display()))?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(source.as_bytes())?;
        }
        let output = child.wait_with_output()?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

        let mut diagnostics = Vec::new();
        for line in stderr.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('{') {
                if let Ok(diag) = serde_json::from_str::<ScadDiagnostic>(trimmed) {
                    diagnostics.push(diag);
                }
            }
        }

        if !output.status.success() {
            if let Some(err) = diagnostics.iter().rev().find(|d| d.kind == "error") {
                let pos = err
                    .position
                    .as_ref()
                    .map(|p| format!("line {}, col {}: ", p.line, p.col))
                    .unwrap_or_default();
                bail!("{}{}", pos, err.message);
            }
            let msg = stderr.trim();
            bail!(
                "{}",
                if msg.is_empty() {
                    "scad-import failed with no message"
                } else {
                    msg
                }
            );
        }

        Ok(ScadOutput {
            text: stdout,
            diagnostics,
        })
    }
}
