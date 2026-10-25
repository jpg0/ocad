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
                            what a change did to the solid, section to see gaps and thin walls, and \
                            leaktest to find where a basin stops holding."
                    }),
                )
            }
            "ping" => ok_response(id, json!({})),
            "tools/list" => ok_response(id, json!({ "tools": tools::list() })),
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
                    Ok(value) => {
                        let text = serde_json::to_string_pretty(&value)
                            .unwrap_or_else(|_| "{}".to_string());
                        ok_response(
                            id,
                            json!({
                                "content": [{ "type": "text", "text": text }],
                                "structuredContent": value,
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
