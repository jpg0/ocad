use anyhow::{bail, Context, Result};
use serde_json::{json, Map, Value};
use std::path::{Component, Path};

pub fn run(args: &Map<String, Value>) -> Result<Value> {
    let model = required_string(args, "model")?;
    let raw_name = required_string(args, "name")?;

    let old_path = Path::new(model);
    if !old_path.exists() {
        bail!("{} does not exist", old_path.display());
    }
    if !old_path.is_file() {
        bail!("{} is not a file", old_path.display());
    }

    if let Some(ws) = std::env::var_os("OCAD_WORKSPACE_DIR")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
    {
        let ws_canon = ws
            .canonicalize()
            .with_context(|| format!("canonicalizing workspace {}", ws.display()))?;
        let old_canon = old_path
            .canonicalize()
            .with_context(|| format!("canonicalizing {}", old_path.display()))?;
        if !old_canon.starts_with(&ws_canon) {
            bail!(
                "refusing to rename {}: path is outside workspace {}",
                old_path.display(),
                ws_canon.display()
            );
        }
    }

    let file_name = resolved_file_name(raw_name, old_path)?;
    let new_path = match old_path.parent() {
        Some(parent) => parent.join(&file_name),
        None => Path::new(&file_name).to_path_buf(),
    };

    if old_path != new_path {
        if new_path.exists() {
            bail!("{} already exists", new_path.display());
        }
        std::fs::rename(old_path, &new_path)
            .with_context(|| format!("rename {} to {}", old_path.display(), new_path.display()))?;
    }

    Ok(json!({
        "ok": true,
        "old_path": old_path.to_string_lossy(),
        "new_path": new_path.to_string_lossy(),
        "name": file_name,
    }))
}

fn required_string<'a>(args: &'a Map<String, Value>, key: &str) -> Result<&'a str> {
    let value = args
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("{key} must be a non-empty string"))?;
    Ok(value)
}

fn resolved_file_name(raw_name: &str, old_path: &Path) -> Result<String> {
    if raw_name.contains('/') || raw_name.contains('\\') {
        bail!("name must be a filename without directory separators");
    }
    let mut components = Path::new(raw_name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => bail!("name must be a plain filename"),
    }

    let candidate = Path::new(raw_name);
    if candidate.extension().is_none() {
        if let Some(ext) = old_path.extension().and_then(|e| e.to_str()) {
            return Ok(format!("{raw_name}.{ext}"));
        }
    }
    Ok(raw_name.to_string())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::{json, Map, Value};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "ocad-rename-test-{label}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn args(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn renames_file_in_same_directory_and_preserves_extension() {
        let dir = TempDir::new("preserve-ext");
        let old = dir.path().join("Untitled.ml");
        fs::write(&old, "let model = box 10. 10. 10.").unwrap();

        let result = run(&args(json!({
            "model": old.to_string_lossy(),
            "name": "bracket"
        })))
        .unwrap();

        let expected = dir.path().join("bracket.ml");
        assert!(!old.exists());
        assert!(expected.exists());
        assert_eq!(result["ok"], true);
        assert_eq!(result["name"], "bracket.ml");
        assert_eq!(result["new_path"], expected.to_string_lossy().as_ref());
    }

    #[test]
    fn rejects_directory_separators_and_existing_targets() {
        let dir = TempDir::new("reject");
        let old = dir.path().join("Untitled.ml");
        let existing = dir.path().join("taken.ml");
        fs::write(&old, "a").unwrap();
        fs::write(&existing, "b").unwrap();

        assert!(run(&args(json!({
            "model": old.to_string_lossy(),
            "name": "sub/bracket.ml"
        })))
        .is_err());

        assert!(run(&args(json!({
            "model": old.to_string_lossy(),
            "name": "taken.ml"
        })))
        .is_err());
        assert!(old.exists());
    }
}
