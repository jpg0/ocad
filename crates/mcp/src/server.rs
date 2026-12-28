use crate::{model::Renderer, tools};
use anyhow::Result;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::process::ExitCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServerState {
    Uninitialized,
    Ready,
    Shutdown,
}

pub fn serve(mut renderer: Renderer, _deg: f64) -> Result<ExitCode> {
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut stdout = std::io::stdout();
    serve_with(&mut renderer, &mut input, &mut stdout)
}

pub fn serve_with(
    renderer: &mut Renderer,
    input: &mut impl BufRead,
    stdout: &mut impl Write,
) -> Result<ExitCode> {
    let mut state = ServerState::Uninitialized;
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
                    stdout,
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

        let response = match state {
            ServerState::Shutdown => error_response(id, -32600, "server is shutting down"),
            ServerState::Uninitialized => match method.as_str() {
                "initialize" => {
                    state = ServerState::Ready;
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
                                "name": "ocad",
                                "version": env!("CARGO_PKG_VERSION")
                            },
                            "instructions": "Render and verify OCAD (.ml/.ocad) and OpenSCAD (.scad) models. Call dsl_guide \
                                before writing or restructuring an OCAD model, and request_feature when the \
                                language lacks an operation the model needs. Start with meshcheck before any boolean comparison; use geomdiff to inventory \
                                what a change did to the solid, section to see gaps and thin walls, \
                                leaktest to find where a basin stops holding, silhouette to see \
                                the top, front and end outlines, xsection to produce cross-section images, \
                                and view to produce shaded images from any direction, and rename to rename a model file in place. Use the slicer_* tools \
                                (slicer_status, slicer_project, slicer_settings, slicer_filaments, slicer_objects, slicer_slice, slicer_inspect, slicer_render, \
                                slicer_printers, slicer_send_to_plate) to inspect and edit the foreground plate, settings, filaments, and objects, slice models, inspect and \
                                render toolpaths, manage printers, and upload models to PancakeSlicer."
                        }),
                    )
                }
                "ping" => ok_response(id, json!({})),
                _ => error_response(id, -32002, "server not initialized"),
            },
            ServerState::Ready => match method.as_str() {
                "initialize" => error_response(id, -32600, "server already initialized"),
                "shutdown" => {
                    state = ServerState::Shutdown;
                    renderer.stop_engine();
                    ok_response(id, Value::Null)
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
                    match tools::dispatch(renderer, &name, &arguments) {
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
                other => error_response(id, -32601, &format!("method not found: {other}")),
            },
        };

        write_message(stdout, &response)?;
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
    use super::*;
    use std::io::Cursor;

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

    fn run_server_session(inputs: &[Value]) -> Vec<Value> {
        let mut raw = String::new();
        for msg in inputs {
            raw.push_str(&serde_json::to_string(msg).unwrap());
            raw.push('\n');
        }
        let mut input = Cursor::new(raw);
        let mut output = Vec::new();
        let mut renderer = Renderer::new(None, None, None, kernel_host::default_backend(), 15.0).unwrap();
        let result = serve_with(&mut renderer, &mut input, &mut output);
        assert!(result.is_ok());

        let out_str = String::from_utf8(output).unwrap();
        out_str
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn uninitialized_rejects_tools_list() {
        let responses = run_server_session(&[json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/list"
        })]);
        assert_eq!(responses.len(), 1);
        assert_eq!(responses[0]["id"], 1);
        assert_eq!(responses[0]["error"]["code"], -32002);
        assert_eq!(responses[0]["error"]["message"], "server not initialized");
    }

    #[test]
    fn uninitialized_allows_ping() {
        let responses = run_server_session(&[json!({
            "jsonrpc": "2.0",
            "id": 42,
            "method": "ping"
        })]);
        assert_eq!(responses.len(), 1);
        assert_eq!(responses[0]["id"], 42);
        assert_eq!(responses[0]["result"], json!({}));
    }

    #[test]
    fn initialize_transitions_to_ready_and_rejects_second_initialize() {
        let responses = run_server_session(&[
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2025-06-18" }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "initialize"
            }),
        ]);
        assert_eq!(responses.len(), 2);
        assert_eq!(responses[0]["id"], 1);
        assert!(responses[0]["result"]["capabilities"].is_object());
        assert_eq!(responses[1]["id"], 2);
        assert_eq!(responses[1]["error"]["code"], -32600);
        assert_eq!(responses[1]["error"]["message"], "server already initialized");
    }

    #[test]
    fn shutdown_transitions_to_shutdown_and_rejects_methods() {
        let responses = run_server_session(&[
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize"
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "shutdown"
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "ping"
            }),
        ]);
        assert_eq!(responses.len(), 3);
        assert_eq!(responses[1]["id"], 2);
        assert_eq!(responses[1]["result"], Value::Null);
        assert_eq!(responses[2]["id"], 3);
        assert_eq!(responses[2]["error"]["code"], -32600);
        assert_eq!(responses[2]["error"]["message"], "server is shutting down");
    }

    #[test]
    fn exit_terminates_session() {
        let responses = run_server_session(&[
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize"
            }),
            json!({
                "jsonrpc": "2.0",
                "method": "exit"
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "ping"
            }),
        ]);
        assert_eq!(responses.len(), 1);
        assert_eq!(responses[0]["id"], 1);
    }

    #[test]
    fn exit_terminates_session_when_uninitialized() {
        let responses = run_server_session(&[
            json!({
                "jsonrpc": "2.0",
                "method": "exit"
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "ping"
            }),
        ]);
        assert_eq!(responses.len(), 0);
    }
}
