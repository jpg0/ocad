use anyhow::{bail, Context, Result};
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};

use crate::orca::discovery::{self, Connection};
use crate::orca::http::{self, url_encode, HttpResponse};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(30);
const LONG_READ_TIMEOUT: Duration = Duration::from_secs(130);
const CLIENT_NAME: &str = "OpenVCAD";

pub struct OrcaClient {
    conn: Connection,
}

impl OrcaClient {
    pub fn connect() -> Result<Self> {
        let conn = discovery::resolve_connection()?;
        Ok(Self { conn })
    }

    #[cfg(test)]
    pub fn new(url: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            conn: Connection {
                url: url.into().trim_end_matches('/').to_string(),
                token: token.into(),
                source: "manual".to_string(),
            },
        }
    }

    pub fn source(&self) -> &str {
        &self.conn.source
    }

    pub fn is_protected_config_key(key: &str) -> bool {
        if matches!(
            key,
            "post_process"
                | "printer_model"
                | "printer_technology"
                | "filename_format"
                | "slicing_pipeline_plugin"
                | "plugins"
                | "print_host"
                | "print_host_webui"
                | "host_type"
                | "printer_agent"
        ) {
            return true;
        }
        key.starts_with("printhost_") || key.ends_with("_gcode") || key.ends_with("_gcodes")
    }

    fn send(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&Value>,
        read_timeout: Duration,
    ) -> Result<HttpResponse> {
        let payload = match body {
            Some(v) => Some(serde_json::to_vec(v)?),
            None => None,
        };
        let headers = [
            ("X-Api-Token", self.conn.token.as_str()),
            ("X-OrcaSlicer-MCP-Client", CLIENT_NAME),
        ];
        http::request(
            &self.conn.url,
            method,
            path_and_query,
            &headers,
            payload.as_deref(),
            CONNECT_TIMEOUT,
            read_timeout,
        )
    }

    fn request_json(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&Value>,
        read_timeout: Duration,
    ) -> Result<Value> {
        let resp = self.send(method, path_and_query, body, read_timeout)?;
        if resp.status >= 400 {
            bail!("{}", format_http_error(resp.status, &resp.body));
        }
        if resp.body.is_empty() {
            return Ok(json!({ "ok": true }));
        }
        serde_json::from_slice(&resp.body)
            .with_context(|| format!("parsing JSON from {method} {path_and_query}"))
    }

    fn request_bytes(
        &self,
        method: &str,
        path_and_query: &str,
        read_timeout: Duration,
    ) -> Result<Vec<u8>> {
        let resp = self.send(method, path_and_query, None, read_timeout)?;
        if resp.status >= 400 {
            bail!("{}", format_http_error(resp.status, &resp.body));
        }
        Ok(resp.body)
    }

    pub fn status(&self) -> Result<Value> {
        let mut data = self.request_json("GET", "/api/v1/status", None, DEFAULT_READ_TIMEOUT)?;
        if let Some(presets) = data.get_mut("presets").and_then(Value::as_object_mut) {
            if let Some(filaments) = presets.remove("filaments") {
                presets.entry("filament").or_insert(filaments);
            }
        }
        Ok(data)
    }

    pub fn load_model(&self, path: &str) -> Result<Value> {
        let body = json!({ "path": path });
        self.request_json("POST", "/api/v1/model", Some(&body), LONG_READ_TIMEOUT)
    }

    pub fn objects(&self) -> Result<Value> {
        self.request_json("GET", "/api/v1/objects", None, DEFAULT_READ_TIMEOUT)
    }

    pub fn delete_object(&self, id: u64) -> Result<Value> {
        self.request_json(
            "DELETE",
            &format!("/api/v1/objects/{id}"),
            None,
            DEFAULT_READ_TIMEOUT,
        )
    }

    pub fn transform_object(
        &self,
        id: u64,
        translate: Option<Value>,
        rotate: Option<Value>,
        scale: Option<Value>,
    ) -> Result<Value> {
        let mut body = Map::new();
        if let Some(t) = translate {
            body.insert("translate".to_string(), t);
        }
        if let Some(r) = rotate {
            body.insert("rotate".to_string(), r);
        }
        if let Some(s) = scale {
            body.insert("scale".to_string(), s);
        }
        self.request_json(
            "POST",
            &format!("/api/v1/objects/{id}/transform"),
            Some(&Value::Object(body)),
            DEFAULT_READ_TIMEOUT,
        )
    }

    pub fn arrange(&self) -> Result<Value> {
        self.request_json("POST", "/api/v1/arrange", None, DEFAULT_READ_TIMEOUT)
    }

    pub fn orient(&self) -> Result<Value> {
        self.request_json("POST", "/api/v1/orient", None, DEFAULT_READ_TIMEOUT)
    }

    pub fn job_status(&self) -> Result<Value> {
        self.request_json("GET", "/api/v1/jobs/status", None, DEFAULT_READ_TIMEOUT)
    }

    pub fn plates(&self) -> Result<Value> {
        self.request_json("GET", "/api/v1/plates", None, DEFAULT_READ_TIMEOUT)
    }

    pub fn select_plate(&self, index: u64) -> Result<Value> {
        self.request_json(
            "POST",
            &format!("/api/v1/plates/{index}/select"),
            None,
            DEFAULT_READ_TIMEOUT,
        )
    }

    pub fn presets(&self) -> Result<Value> {
        self.request_json("GET", "/api/v1/presets", None, DEFAULT_READ_TIMEOUT)
    }

    pub fn select_preset(&self, ptype: &str, name: &str, slot: Option<u64>) -> Result<Value> {
        let mut body = json!({ "type": ptype, "name": name });
        if let Some(s) = slot {
            body["slot"] = json!(s);
        }
        self.request_json("PUT", "/api/v1/preset", Some(&body), DEFAULT_READ_TIMEOUT)
    }

    pub fn filaments(&self) -> Result<Value> {
        self.request_json("GET", "/api/v1/filaments", None, DEFAULT_READ_TIMEOUT)
    }

    pub fn get_config(&self, keys: Option<&[String]>) -> Result<Value> {
        let data = self.request_json("GET", "/api/v1/config", None, DEFAULT_READ_TIMEOUT)?;
        let cfg = data.get("config").cloned().unwrap_or(Value::Null);
        let Some(keys) = keys else {
            return Ok(cfg);
        };
        let Some(obj) = cfg.as_object() else {
            return Ok(json!({}));
        };
        let mut filtered = Map::new();
        for key in keys {
            if let Some(val) = obj.get(key) {
                filtered.insert(key.clone(), val.clone());
            }
        }
        Ok(Value::Object(filtered))
    }

    pub fn put_config(&self, changes: &Map<String, Value>, slot: Option<u64>) -> Result<Value> {
        for key in changes.keys() {
            if Self::is_protected_config_key(key) {
                bail!(
                    "refused to modify protected config key {key:?}; \
                     scripts, custom G-code and printer connection settings stay a human decision in OrcaSlicer"
                );
            }
        }
        let path = match slot {
            Some(s) => format!("/api/v1/config?slot={s}"),
            None => "/api/v1/config".to_string(),
        };
        let body = Value::Object(changes.clone());
        self.request_json("PUT", &path, Some(&body), DEFAULT_READ_TIMEOUT)
    }

    pub fn slice(&self) -> Result<Value> {
        let resp = self.send("POST", "/api/v1/slice", None, DEFAULT_READ_TIMEOUT)?;
        if resp.status == 422 {
            let text = String::from_utf8_lossy(&resp.body);
            if text.contains("slice_not_started") {
                std::thread::sleep(Duration::from_millis(1500));
                return self.request_json("POST", "/api/v1/slice", None, DEFAULT_READ_TIMEOUT);
            }
        }
        if resp.status >= 400 {
            bail!("{}", format_http_error(resp.status, &resp.body));
        }
        if resp.body.is_empty() {
            return Ok(json!({ "ok": true }));
        }
        serde_json::from_slice(&resp.body).context("parsing JSON from POST /api/v1/slice")
    }

    pub fn slice_status(&self) -> Result<Value> {
        self.request_json("GET", "/api/v1/slice/status", None, DEFAULT_READ_TIMEOUT)
    }

    pub fn cancel_slice(&self) -> Result<Value> {
        self.request_json("POST", "/api/v1/slice/cancel", None, DEFAULT_READ_TIMEOUT)
    }

    pub fn slice_and_wait(&self, timeout_secs: u64) -> Result<Value> {
        let started = self.slice()?;
        if started.get("already_valid").and_then(Value::as_bool) == Some(true) {
            return self.slice_status();
        }
        let deadline = Instant::now() + Duration::from_secs(timeout_secs);
        loop {
            let status = self.slice_status()?;
            let state = status.get("state").and_then(Value::as_str).unwrap_or("");
            if matches!(state, "done" | "error" | "idle") || Instant::now() >= deadline {
                return Ok(status);
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    pub fn plate_render(
        &self,
        view: &str,
        angle: &str,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>> {
        let path = format!(
            "/api/v1/plate/render?view={}&angle={}&width={width}&height={height}",
            url_encode(view),
            url_encode(angle)
        );
        self.request_bytes("GET", &path, DEFAULT_READ_TIMEOUT)
    }

    pub fn save_project(&self, path: Option<&str>, overwrite: bool) -> Result<Value> {
        let mut body = json!({ "overwrite": overwrite });
        if let Some(p) = path {
            body["path"] = json!(p);
        }
        self.request_json("POST", "/api/v1/project/save", Some(&body), LONG_READ_TIMEOUT)
    }

    pub fn printer_status(&self) -> Result<Value> {
        self.request_json("GET", "/api/v1/printer/status", None, DEFAULT_READ_TIMEOUT)
    }

    pub fn printer_devices(&self) -> Result<Value> {
        self.request_json("GET", "/api/v1/printer/devices", None, DEFAULT_READ_TIMEOUT)
    }

    pub fn select_printer_device(&self, id: &str) -> Result<Value> {
        let body = json!({ "id": id });
        self.request_json(
            "PUT",
            "/api/v1/printer/device",
            Some(&body),
            DEFAULT_READ_TIMEOUT,
        )
    }

    pub fn printer_slots(&self) -> Result<Value> {
        self.request_json("GET", "/api/v1/printer/slots", None, DEFAULT_READ_TIMEOUT)
    }

    pub fn slot_mapping(&self) -> Result<Value> {
        self.request_json(
            "GET",
            "/api/v1/printer/slot_mapping",
            None,
            DEFAULT_READ_TIMEOUT,
        )
    }
}

fn format_http_error(status: u16, body: &[u8]) -> String {
    if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(body) {
        if let Some(msg) = map
            .get("error")
            .or_else(|| map.get("message"))
            .or_else(|| map.get("detail"))
            .and_then(Value::as_str)
        {
            return format!("OrcaSlicer API HTTP {status}: {msg}");
        }
        return format!("OrcaSlicer API HTTP {status}: {}", Value::Object(map));
    }
    let text = String::from_utf8_lossy(body).trim().to_string();
    if text.is_empty() {
        format!("OrcaSlicer API HTTP {status}")
    } else {
        format!("OrcaSlicer API HTTP {status}: {text}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn read_http_request(sock: &mut std::net::TcpStream) -> String {
        let mut data = Vec::new();
        let mut buf = [0u8; 4096];
        let mut header_end = None;
        let mut content_len = 0usize;
        loop {
            let n = sock.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            data.extend_from_slice(&buf[..n]);
            if header_end.is_none() {
                if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = Some(pos + 4);
                    let hdr = String::from_utf8_lossy(&data[..pos]);
                    for line in hdr.lines() {
                        if let Some((k, v)) = line.split_once(':') {
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                }
            }
            if let Some(end) = header_end {
                if data.len() >= end + content_len {
                    break;
                }
            }
        }
        String::from_utf8_lossy(&data).to_string()
    }

    fn spawn_mock(
        responses: Vec<(u16, &'static str, Vec<u8>)>,
    ) -> (String, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let mut seen = Vec::new();
            for (status, content_type, body) in responses {
                let (mut sock, _) = listener.accept().unwrap();
                let req = read_http_request(&mut sock);
                seen.push(req);
                let header = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                sock.write_all(header.as_bytes()).unwrap();
                sock.write_all(&body).unwrap();
                sock.flush().unwrap();
                let _ = sock.shutdown(std::net::Shutdown::Write);
            }
            seen
        });
        (format!("http://127.0.0.1:{}", addr.port()), handle)
    }

    #[test]
    fn blocks_protected_config_keys() {
        for key in [
            "post_process",
            "printer_model",
            "printer_technology",
            "filename_format",
            "slicing_pipeline_plugin",
            "plugins",
            "print_host",
            "print_host_webui",
            "host_type",
            "printer_agent",
            "printhost_apikey",
            "start_gcode",
            "toolchange_gcodes",
        ] {
            assert!(OrcaClient::is_protected_config_key(key), "{key}");
        }
        assert!(!OrcaClient::is_protected_config_key("layer_height"));
        assert!(!OrcaClient::is_protected_config_key("sparse_infill_density"));

        let client = OrcaClient::new("http://127.0.0.1:1", "tok");
        let mut changes = Map::new();
        changes.insert("post_process".to_string(), json!("rm -rf /"));
        let err = client.put_config(&changes, None).unwrap_err();
        assert!(err.to_string().contains("protected config key"));
    }

    #[test]
    fn normalizes_status_filters_config_and_puts_with_slot() {
        let (url, handle) = spawn_mock(vec![
            (
                200,
                "application/json",
                br#"{"presets":{"filaments":["PLA"]}}"#.to_vec(),
            ),
            (
                200,
                "application/json",
                br#"{"config":{"layer_height":0.2,"wall_loops":3,"infill":15}}"#.to_vec(),
            ),
            (200, "application/json", br#"{"applied":["infill"]}"#.to_vec()),
        ]);
        let client = OrcaClient::new(url, "secret");

        let st = client.status().unwrap();
        assert_eq!(st["presets"]["filament"], json!(["PLA"]));
        assert!(st["presets"].get("filaments").is_none());

        let cfg = client
            .get_config(Some(&["layer_height".to_string(), "wall_loops".to_string()]))
            .unwrap();
        assert_eq!(cfg, json!({ "layer_height": 0.2, "wall_loops": 3 }));

        let mut changes = Map::new();
        changes.insert("infill".to_string(), json!(25));
        let put = client.put_config(&changes, Some(1)).unwrap();
        assert_eq!(put["applied"], json!(["infill"]));

        let reqs = handle.join().unwrap();
        assert!(reqs[0].contains("X-Api-Token: secret\r\n"));
        assert!(reqs[0].contains("X-OrcaSlicer-MCP-Client: OpenVCAD\r\n"));
        assert!(reqs[2].starts_with("PUT /api/v1/config?slot=1 HTTP/1.1\r\n"));
    }

    #[test]
    fn retries_slice_not_started_and_polls_slice_and_wait() {
        let (url, handle) = spawn_mock(vec![
            (
                422,
                "application/json",
                br#"{"error":"slice_not_started"}"#.to_vec(),
            ),
            (200, "application/json", br#"{"started":true}"#.to_vec()),
            (200, "application/json", br#"{"state":"slicing"}"#.to_vec()),
            (
                200,
                "application/json",
                br#"{"state":"done","time_s":123}"#.to_vec(),
            ),
        ]);
        let client = OrcaClient::new(url, "tok");
        let res = client.slice_and_wait(10).unwrap();
        assert_eq!(res["state"], json!("done"));
        assert_eq!(res["time_s"], json!(123));
        let reqs = handle.join().unwrap();
        assert_eq!(reqs.len(), 4);
    }

    #[test]
    fn loads_model_renders_png_and_surfaces_http_errors() {
        let (url, handle) = spawn_mock(vec![
            (200, "application/json", br#"{"objects":[1]}"#.to_vec()),
            (200, "image/png", vec![137, 80, 78, 71]),
            (
                404,
                "application/json",
                br#"{"error":"object_not_found"}"#.to_vec(),
            ),
        ]);
        let client = OrcaClient::new(url, "tok");
        let loaded = client.load_model("/tmp/test.stl").unwrap();
        assert_eq!(loaded["objects"], json!([1]));

        let png = client.plate_render("preview", "iso", 640, 480).unwrap();
        assert_eq!(png, vec![137, 80, 78, 71]);

        let err = client.delete_object(99).unwrap_err();
        assert!(err.to_string().contains("HTTP 404"));
        assert!(err.to_string().contains("object_not_found"));

        let reqs = handle.join().unwrap();
        assert!(reqs[1].starts_with(
            "GET /api/v1/plate/render?view=preview&angle=iso&width=640&height=480 HTTP/1.1\r\n"
        ));
    }
}
