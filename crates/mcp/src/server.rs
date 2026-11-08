use crate::{model::Renderer, tools};
use anyhow::Result;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::process::ExitCode;

pub fn serve(mut renderer: Renderer, _deg: f64) -> Result<ExitCode> {
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut stdout = std::io::stdout();
    let mut line = String::new();

    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let message: Value = match serde_json::from_str(trimmed) {
            Ok(message) => message,
            Err(error) => {
                write_message(
                    &mut stdout,
                    &error_response(Value::Null, -32700, &format!("parse error: {error}")),
                )?;
                continue;
            }
        };

        let id = message.get("id").cloned();
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let params = message.get("params").cloned().unwrap_or(Value::Null);

        if method == "exit" {
            break;
        }
        let Some(id) = id else {
            continue;
        };

        let response = match method.as_str() {
            "initialize" => {
                let version = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or("2025-06-18");
                ok_response(
                    id,
                    json!({
                        "protocolVersion": version,
                        "capabilities": { "tools": { "listChanged": false } },
                        "serverInfo": {
                            "name": "openvcad",
                            "version": env!("CARGO_PKG_VERSION")
                        },
                        "instructions": "Render and verify OpenVCAD (.ml/.ocad) and OpenSCAD (.scad) models. \
                            Start with meshcheck before any boolean comparison; use geomdiff to inventory \
                            what a change did to the solid, section to see gaps and thin walls, \
                            leaktest to find where a basin stops holding, silhouette to see \
                            the top, front and end outlines, xsection to produce cross-section images, \
                            and view to produce shaded images from any direction."
                    }),
                )
            }
            "ping" => ok_response(id, json!({})),
            "tools/list" => ok_response(id, json!({ "tools": tools::list(renderer.deg) })),
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let arguments = params
                    .get("arguments")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                match tools::dispatch(&mut renderer, &name, &arguments) {
                    Ok(result) => {
                        let text = serde_json::to_string_pretty(&result.value)
                            .unwrap_or_else(|_| "{}".to_string());
                        let mut content = vec![json!({ "type": "text", "text": text })];
                        for image in &result.images {
                            content.push(json!({
                                "type": "image",
                                "data": base64(&image.data),
                                "mimeType": image.mime
                            }));
                        }
                        ok_response(
                            id,
                            json!({
                                "content": content,
                                "structuredContent": result.value,
                                "isError": false
                            }),
                        )
                    }
                    Err(message) => ok_response(
                        id,
                        json!({
                            "content": [{ "type": "text", "text": message }],
                            "isError": true
                        }),
                    ),
                }
            }
            "resources/list" => ok_response(id, json!({ "resources": [] })),
            "prompts/list" => ok_response(id, json!({ "prompts": [] })),
            "shutdown" => ok_response(id, Value::Null),
            other => error_response(id, -32601, &format!("method not found: {other}")),
        };

        write_message(&mut stdout, &response)?;
    }

    Ok(ExitCode::SUCCESS)
}

fn ok_response(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

fn write_message(out: &mut impl Write, message: &Value) -> Result<()> {
    serde_json::to_writer(&mut *out, message)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}

fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        let value = ((chunk[0] as u32) << 16) | ((second as u32) << 8) | third as u32;
        out.push(ALPHABET[(value >> 18) as usize & 63] as char);
        out.push(ALPHABET[(value >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(value >> 6) as usize & 63] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[value as usize & 63] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::base64;

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}
