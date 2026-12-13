use anyhow::{bail, Result};
use serde_json::{json, Map, Value};
use std::process::Command;

const REPO: &str = "jpg0/ocad";
const LABEL: &str = "feature-request";
const FIELD_LIMIT: usize = 1500;

pub fn run(args: &Map<String, Value>) -> Result<Value> {
    let (url, title, body) = draft(args)?;
    let opened = open(&url);
    Ok(json!({
        "opened": opened,
        "url": url,
        "title": title,
        "body": body,
        "next": if opened {
            "A pre-filled GitHub issue is open in the browser. Tell the user to review it and press Submit; nothing has been filed."
        } else {
            "The browser could not be opened. Show the user the title and body, and the URL to open themselves; nothing has been filed."
        },
    }))
}

fn draft(args: &Map<String, Value>) -> Result<(String, String, String)> {
    let title = required(args, "title")?;
    let missing = required(args, "missing")?;
    let section = |heading: &str, value: String| format!("**{heading}**\n{value}\n\n");
    let body = format!(
        "{}{}{}{}",
        section("Missing", missing),
        section("OCCT API", optional(args, "occt_api", "unknown")),
        section("Workaround used", optional(args, "workaround", "none")),
        section("Cost", optional(args, "cost", "not measured")),
    );
    let url = format!(
        "https://github.com/{REPO}/issues/new?labels={LABEL}&title={}&body={}",
        encode(&title),
        encode(body.trim_end())
    );
    Ok((url, title, body))
}

fn required(args: &Map<String, Value>, key: &str) -> Result<String> {
    match args.get(key).and_then(Value::as_str).map(str::trim) {
        Some(value) if !value.is_empty() => Ok(clip(value)),
        _ => bail!("`{key}` is required"),
    }
}

fn optional(args: &Map<String, Value>, key: &str, default: &str) -> String {
    match args.get(key).and_then(Value::as_str).map(str::trim) {
        Some(value) if !value.is_empty() => clip(value),
        _ => default.to_string(),
    }
}

fn clip(value: &str) -> String {
    value.chars().take(FIELD_LIMIT).collect()
}

fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn open(url: &str) -> bool {
    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut command = Command::new("xdg-open");
    command.arg(url).status().map(|status| status.success()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::{draft, encode};
    use serde_json::json;

    fn args(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn encodes_everything_but_unreserved() {
        assert_eq!(encode("a b&c/é"), "a%20b%26c%2F%C3%A9");
    }

    #[test]
    fn draft_targets_the_repo_and_fills_sections() {
        let (url, title, body) = draft(&args(json!({
            "title": "Variable fillet",
            "missing": "Per-edge radius",
            "occt_api": "BRepFilletAPI_MakeFillet",
        })))
        .unwrap();
        assert!(url.starts_with("https://github.com/jpg0/ocad/issues/new?labels=feature-request&title=Variable%20fillet&body="));
        assert_eq!(title, "Variable fillet");
        assert!(body.contains("**OCCT API**\nBRepFilletAPI_MakeFillet"));
        assert!(body.contains("**Workaround used**\nnone"));
    }

    #[test]
    fn title_and_missing_are_required() {
        assert!(draft(&args(json!({ "title": "x" }))).is_err());
        assert!(draft(&args(json!({ "missing": "x", "title": "  " }))).is_err());
    }

    #[test]
    fn long_fields_are_clipped() {
        let long = "x".repeat(5000);
        let (_, _, body) = draft(&args(json!({ "title": "t", "missing": long }))).unwrap();
        assert!(body.len() < 2000);
    }
}
