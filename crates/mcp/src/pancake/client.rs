use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

use crate::pancake::http::{self, url_encode, HttpResponse};
pub use crate::pancake::sync::{
    LibraryPrinter, PancakeTransport, ProjectSyncRequest, SliceOverrides,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(30);
const WAIT_CAP_SECS: u64 = 60;

pub struct PancakeClient {
    base_url: String,
    token: Option<String>,
}

impl PancakeClient {
    pub fn connect() -> Result<Self> {
        let url = std::env::var("PANCAKE_URL")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .ok_or_else(|| {
                anyhow::anyhow!("PANCAKE_URL environment variable is not set or empty")
            })?;
        let token = std::env::var("PANCAKE_TOKEN")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        Ok(Self::new(url, token))
    }

    pub fn new(url: impl Into<String>, token: Option<String>) -> Self {
        Self {
            base_url: url.into().trim_end_matches('/').to_string(),
            token: token.filter(|t| !t.is_empty()),
        }
    }

    fn send(
        &self,
        method: &str,
        path_and_query: &str,
        extra_headers: &[(&str, &str)],
        body: Option<&[u8]>,
        read_timeout: Duration,
    ) -> Result<HttpResponse> {
        let auth_value = self.token.as_ref().map(|t| format!("Bearer {t}"));
        let mut headers: Vec<(&str, &str)> = Vec::with_capacity(extra_headers.len() + 1);
        if let Some(ref auth) = auth_value {
            headers.push(("Authorization", auth.as_str()));
        }
        headers.extend_from_slice(extra_headers);
        http::request(
            &self.base_url,
            method,
            path_and_query,
            &headers,
            body,
            CONNECT_TIMEOUT,
            read_timeout,
        )
    }

    fn request_json(
        &self,
        method: &str,
        path_and_query: &str,
        extra_headers: &[(&str, &str)],
        body: Option<&[u8]>,
        read_timeout: Duration,
    ) -> Result<Value> {
        let resp = self.send(method, path_and_query, extra_headers, body, read_timeout)?;
        if resp.status >= 400 {
            bail!("{}", format_http_error(resp.status, &resp.body));
        }
        if resp.body.is_empty() {
            return Ok(json!({ "ok": true }));
        }
        serde_json::from_slice(&resp.body)
            .with_context(|| format!("parsing JSON from {method} {path_and_query}"))
    }

    fn request_json_body(
        &self,
        method: &str,
        path_and_query: &str,
        extra_headers: &[(&str, &str)],
        body: Option<&Value>,
        read_timeout: Duration,
    ) -> Result<Value> {
        let payload = match body {
            Some(v) => Some(serde_json::to_vec(v)?),
            None => None,
        };
        let mut headers = Vec::with_capacity(extra_headers.len() + 1);
        if payload.is_some() {
            headers.push(("Content-Type", "application/json"));
        }
        headers.extend_from_slice(extra_headers);
        self.request_json(method, path_and_query, &headers, payload.as_deref(), read_timeout)
    }

    fn request_bytes(
        &self,
        method: &str,
        path_and_query: &str,
        read_timeout: Duration,
    ) -> Result<Vec<u8>> {
        let resp = self.send(method, path_and_query, &[], None, read_timeout)?;
        if resp.status >= 400 {
            bail!("{}", format_http_error(resp.status, &resp.body));
        }
        Ok(resp.body)
    }

    pub fn healthz(&self) -> Result<Value> {
        self.request_json("GET", "/api/healthz", &[], None, DEFAULT_READ_TIMEOUT)
    }

    pub fn printers(&self) -> Result<Value> {
        self.request_json("GET", "/api/v1/printers", &[], None, DEFAULT_READ_TIMEOUT)
    }

    pub fn list_library_printers(&self) -> Result<Vec<LibraryPrinter>> {
        let value = self.request_json("GET", "/api/library", &[], None, DEFAULT_READ_TIMEOUT)?;
        Ok(parse_library_printers(&value))
    }

    pub fn processes(&self) -> Result<Value> {
        self.request_json("GET", "/api/v1/processes", &[], None, DEFAULT_READ_TIMEOUT)
    }

    pub fn filaments(&self) -> Result<Value> {
        self.request_json("GET", "/api/v1/filaments", &[], None, DEFAULT_READ_TIMEOUT)
    }

    pub fn methods(&self, printer: Option<&str>) -> Result<Value> {
        let path = match printer {
            Some(p) if !p.is_empty() => format!("/api/v1/methods?printer={}", url_encode(p)),
            _ => "/api/v1/methods".to_string(),
        };
        self.request_json("GET", &path, &[], None, DEFAULT_READ_TIMEOUT)
    }

    pub fn upload_file(&self, bytes: &[u8]) -> Result<Value> {
        let headers = [("Content-Type", "application/octet-stream")];
        self.request_json(
            "POST",
            "/api/v1/files",
            &headers,
            Some(bytes),
            DEFAULT_READ_TIMEOUT,
        )
    }

    pub fn create_slice(&self, spec: &Value, wait_secs: u64) -> Result<Value> {
        let prefer = format!("wait={wait_secs}");
        let headers = [("Prefer", prefer.as_str())];
        let timeout = Duration::from_secs(wait_secs.saturating_add(15).max(30));
        self.request_json_body("POST", "/api/v1/slices", &headers, Some(spec), timeout)
    }

    pub fn get_slice(&self, id: &str, wait_secs: Option<u64>) -> Result<Value> {
        let path = format!("/api/v1/slices/{}", url_encode(id));
        match wait_secs {
            Some(wait) => {
                let prefer = format!("wait={wait}");
                let headers = [("Prefer", prefer.as_str())];
                let timeout = Duration::from_secs(wait.saturating_add(15).max(30));
                self.request_json("GET", &path, &headers, None, timeout)
            }
            None => self.request_json("GET", &path, &[], None, DEFAULT_READ_TIMEOUT),
        }
    }

    pub fn slice_and_wait(&self, spec: &Value, timeout_secs: u64) -> Result<Value> {
        let deadline = Instant::now() + Duration::from_secs(timeout_secs);
        let initial_wait = timeout_secs.min(WAIT_CAP_SECS);
        let mut status = self.create_slice(spec, initial_wait)?;

        loop {
            let state = slice_state(&status);
            if !is_pending_state(state) {
                return Ok(status);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(status);
            }
            let Some(id) = slice_id(&status).map(str::to_string) else {
                return Ok(status);
            };
            let wait = remaining.as_secs().clamp(1, WAIT_CAP_SECS);
            status = self.get_slice(&id, Some(wait))?;
        }
    }

    pub fn inspect_slice(&self, id: &str, compare_to: Option<&str>) -> Result<Value> {
        let encoded_id = url_encode(id);
        let path = match compare_to {
            Some(other) if !other.is_empty() => {
                format!("/api/v1/slices/{encoded_id}/compare?to={}", url_encode(other))
            }
            _ => format!("/api/v1/slices/{encoded_id}/inspect"),
        };
        self.request_json("GET", &path, &[], None, DEFAULT_READ_TIMEOUT)
    }

    pub fn render_slice(&self, id: &str, query: &str) -> Result<Vec<u8>> {
        let trimmed = query.trim_start_matches('?');
        let path = if trimmed.is_empty() {
            format!("/api/v1/slices/{}/render", url_encode(id))
        } else {
            format!("/api/v1/slices/{}/render?{trimmed}", url_encode(id))
        };
        self.request_bytes("GET", &path, DEFAULT_READ_TIMEOUT)
    }

    pub fn put_asset(&self, key: &str, bytes: &[u8]) -> Result<Value> {
        let path = format!("/api/assets/{}", url_encode(key));
        let headers = [("Content-Type", "application/octet-stream")];
        self.request_json("PUT", &path, &headers, Some(bytes), DEFAULT_READ_TIMEOUT)
    }

    pub fn get_asset(&self, key: &str) -> Result<Vec<u8>> {
        let path = format!("/api/assets/{}", url_encode(key));
        self.request_bytes("GET", &path, DEFAULT_READ_TIMEOUT)
    }

    pub fn get_project(&self, id: &str) -> Result<Option<Value>> {
        let path = format!("/api/projects/{}", url_encode(id));
        let resp = self.send("GET", &path, &[], None, DEFAULT_READ_TIMEOUT)?;
        if resp.status == 404 {
            return Ok(None);
        }
        if resp.status >= 400 {
            bail!("{}", format_http_error(resp.status, &resp.body));
        }
        if resp.body.is_empty() {
            return Ok(None);
        }
        let parsed = serde_json::from_slice(&resp.body)
            .with_context(|| format!("parsing JSON from GET {path}"))?;
        Ok(Some(parsed))
    }

    pub fn put_project(&self, id: &str, body: &Value, session_id: &str) -> Result<Value> {
        let path = format!("/api/projects/{}", url_encode(id));
        let headers = [("X-Orca-Session", session_id)];
        self.request_json_body("PUT", &path, &headers, Some(body), DEFAULT_READ_TIMEOUT)
    }

    pub fn take_lease(&self, id: &str, session_id: &str) -> Result<Value> {
        let path = format!("/api/project-leases/{}", url_encode(id));
        let headers = [("X-Orca-Session", session_id)];
        let body = json!({ "session": session_id, "take": true });
        self.request_json_body("POST", &path, &headers, Some(&body), DEFAULT_READ_TIMEOUT)
    }

    pub fn api_passthrough(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value> {
        if !path.starts_with("/api/") {
            bail!("API passthrough path must start with /api/, got {path:?}");
        }
        let method_upper = method.trim().to_ascii_uppercase();
        self.request_json_body(&method_upper, path, &[], body, DEFAULT_READ_TIMEOUT)
    }
}

impl PancakeTransport for PancakeClient {
    fn upload_file(&self, bytes: &[u8]) -> Result<Value> {
        PancakeClient::upload_file(self, bytes)
    }

    fn slice_and_wait(&self, spec: &Value, timeout_secs: u64) -> Result<Value> {
        PancakeClient::slice_and_wait(self, spec, timeout_secs)
    }

    fn put_asset(&self, key: &str, bytes: &[u8]) -> Result<Value> {
        PancakeClient::put_asset(self, key, bytes)
    }

    fn get_asset(&self, key: &str) -> Result<Vec<u8>> {
        PancakeClient::get_asset(self, key)
    }

    fn take_lease(&self, id: &str, session_id: &str) -> Result<Value> {
        PancakeClient::take_lease(self, id, session_id)
    }

    fn get_project(&self, id: &str) -> Result<Option<Value>> {
        PancakeClient::get_project(self, id)
    }

    fn put_project(&self, id: &str, body: &Value, session_id: &str) -> Result<Value> {
        PancakeClient::put_project(self, id, body, session_id)
    }

    fn list_library_printers(&self) -> Result<Vec<LibraryPrinter>> {
        PancakeClient::list_library_printers(self)
    }
}

fn is_archived(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.trim().is_empty(),
        Some(Value::Number(n)) => n.as_f64().is_some_and(|v| v != 0.0),
        Some(_) => true,
    }
}

pub fn parse_library_printers(value: &Value) -> Vec<LibraryPrinter> {
    let printers = value
        .get("document")
        .and_then(|d| d.get("printers"))
        .and_then(Value::as_array)
        .or_else(|| value.get("printers").and_then(Value::as_array))
        .or_else(|| value.as_array());

    let Some(printers) = printers else {
        return Vec::new();
    };

    printers
        .iter()
        .filter_map(|item| {
            let id = item
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())?
                .to_string();
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            let archived = is_archived(item.get("archived"));
            Some(LibraryPrinter { id, name, archived })
        })
        .collect()
}

pub fn slice_state(value: &Value) -> &str {
    value
        .get("state")
        .or_else(|| value.get("status"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

pub fn slice_id(value: &Value) -> Option<&str> {
    value
        .get("id")
        .or_else(|| value.get("job_id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn is_pending_state(state: &str) -> bool {
    matches!(state, "queued" | "running" | "slicing")
}

fn format_http_error(status: u16, body: &[u8]) -> String {
    if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(body) {
        if let Some(msg) = map
            .get("error")
            .or_else(|| map.get("message"))
            .or_else(|| map.get("detail"))
            .and_then(Value::as_str)
        {
            return format!("PancakeSlicer API HTTP {status}: {msg}");
        }
        return format!("PancakeSlicer API HTTP {status}: {}", Value::Object(map));
    }
    let text = String::from_utf8_lossy(body).trim().to_string();
    if text.is_empty() {
        format!("PancakeSlicer API HTTP {status}")
    } else {
        format!("PancakeSlicer API HTTP {status}: {text}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    struct CapturedRequest {
        head: String,
        body: Vec<u8>,
    }

    fn read_http_request(sock: &mut std::net::TcpStream) -> CapturedRequest {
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
        let end = header_end.unwrap_or(data.len());
        let head = String::from_utf8_lossy(&data[..end]).to_string();
        let body = data[end..].to_vec();
        CapturedRequest { head, body }
    }

    fn spawn_mock(
        responses: Vec<(u16, &'static str, Vec<u8>)>,
    ) -> (String, thread::JoinHandle<Vec<CapturedRequest>>) {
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
    fn uploads_binary_with_bearer_token_and_octet_stream() {
        let (url, handle) = spawn_mock(vec![(
            201,
            "application/json",
            br#"{"sha256":"deadbeef"}"#.to_vec(),
        )]);
        let client = PancakeClient::new(url, Some("tok-abc".to_string()));
        let bytes = vec![0u8, 13, 10, 255, 42];
        let res = client.upload_file(&bytes).unwrap();
        assert_eq!(res["sha256"], json!("deadbeef"));

        let reqs = handle.join().unwrap();
        assert_eq!(reqs.len(), 1);
        assert!(reqs[0].head.starts_with("POST /api/v1/files HTTP/1.1\r\n"));
        assert!(reqs[0].head.contains("Authorization: Bearer tok-abc\r\n"));
        assert!(reqs[0]
            .head
            .contains("Content-Type: application/octet-stream\r\n"));
        assert_eq!(reqs[0].body, bytes);
    }

    #[test]
    fn slice_and_wait_sends_prefer_header_and_polls_until_done() {
        let (url, handle) = spawn_mock(vec![
            (
                202,
                "application/json",
                br#"{"id":"job-1","state":"queued"}"#.to_vec(),
            ),
            (
                200,
                "application/json",
                br#"{"id":"job-1","state":"running"}"#.to_vec(),
            ),
            (
                200,
                "application/json",
                br#"{"id":"job-1","state":"done","time_s":42}"#.to_vec(),
            ),
        ]);
        let client = PancakeClient::new(url, None);
        let spec = json!({ "files": [{ "name": "model.stl", "sha256": "deadbeef" }] });
        let result = client.slice_and_wait(&spec, 30).unwrap();
        assert_eq!(result["state"], json!("done"));
        assert_eq!(result["time_s"], json!(42));

        let reqs = handle.join().unwrap();
        assert_eq!(reqs.len(), 3);
        assert!(reqs[0].head.starts_with("POST /api/v1/slices HTTP/1.1\r\n"));
        assert!(reqs[0].head.contains("Prefer: wait=30\r\n"));
        assert!(!reqs[0].head.contains("Authorization:"));
        assert!(reqs[1]
            .head
            .starts_with("GET /api/v1/slices/job-1 HTTP/1.1\r\n"));
        assert!(reqs[1].head.contains("Prefer: wait="));
    }

    #[test]
    fn inspects_compares_renders_png_and_formats_errors() {
        let (url, handle) = spawn_mock(vec![
            (200, "application/json", br#"{"layers":120}"#.to_vec()),
            (200, "application/json", br#"{"delta_s":5}"#.to_vec()),
            (200, "image/png", vec![137, 80, 78, 71]),
            (
                404,
                "application/json",
                br#"{"error":"slice_not_found"}"#.to_vec(),
            ),
        ]);
        let client = PancakeClient::new(url, Some("s".to_string()));

        assert_eq!(client.inspect_slice("job-1", None).unwrap()["layers"], 120);
        assert_eq!(
            client.inspect_slice("job-1", Some("job-0")).unwrap()["delta_s"],
            5
        );
        assert_eq!(
            client.render_slice("job-1", "mode=layer&layer=5").unwrap(),
            vec![137, 80, 78, 71]
        );
        let err = client.get_slice("missing", None).unwrap_err();
        assert!(err.to_string().contains("HTTP 404"));
        assert!(err.to_string().contains("slice_not_found"));

        let reqs = handle.join().unwrap();
        assert!(reqs[0]
            .head
            .starts_with("GET /api/v1/slices/job-1/inspect HTTP/1.1\r\n"));
        assert!(reqs[1]
            .head
            .starts_with("GET /api/v1/slices/job-1/compare?to=job-0 HTTP/1.1\r\n"));
        assert!(reqs[2]
            .head
            .starts_with("GET /api/v1/slices/job-1/render?mode=layer&layer=5 HTTP/1.1\r\n"));
    }

    #[test]
    fn uploads_assets_takes_lease_and_puts_project_with_session_header() {
        let (url, handle) = spawn_mock(vec![
            (200, "application/json", br#"{"key":"part.stl"}"#.to_vec()),
            (200, "application/json", br#"{"leased":true}"#.to_vec()),
            (200, "application/json", br#"{"id":"proj-1"}"#.to_vec()),
            (200, "application/json", br#"{"id":"proj-1"}"#.to_vec()),
        ]);
        let client = PancakeClient::new(url, None);
        let stl = b"solid test";
        assert_eq!(client.put_asset("part.stl", stl).unwrap()["key"], "part.stl");
        assert_eq!(
            client.take_lease("proj-1", "sess-9").unwrap()["leased"],
            true
        );
        assert_eq!(
            client
                .put_project("proj-1", &json!({"name":"p"}), "sess-9")
                .unwrap()["id"],
            "proj-1"
        );
        assert_eq!(client.get_project("proj-1").unwrap().unwrap()["id"], "proj-1");

        let reqs = handle.join().unwrap();
        assert!(reqs[0]
            .head
            .starts_with("PUT /api/assets/part.stl HTTP/1.1\r\n"));
        assert!(reqs[0]
            .head
            .contains("Content-Type: application/octet-stream\r\n"));
        assert_eq!(reqs[0].body, stl);
        assert!(reqs[1]
            .head
            .starts_with("POST /api/project-leases/proj-1 HTTP/1.1\r\n"));
        assert!(reqs[1].head.contains("X-Orca-Session: sess-9\r\n"));
        assert!(reqs[2]
            .head
            .starts_with("PUT /api/projects/proj-1 HTTP/1.1\r\n"));
        assert!(reqs[2].head.contains("X-Orca-Session: sess-9\r\n"));
        assert!(reqs[3]
            .head
            .starts_with("GET /api/projects/proj-1 HTTP/1.1\r\n"));
    }

    #[test]
    fn api_passthrough_validates_prefix() {
        let client = PancakeClient::new("http://127.0.0.1:1", None);
        let err = client.api_passthrough("GET", "/other/path", None).unwrap_err();
        assert!(err.to_string().contains("/api/"));
    }

    #[test]
    fn lists_library_printers_from_api_library() {
        let (url, handle) = spawn_mock(vec![(
            200,
            "application/json",
            br#"{"document":{"printers":[{"id":"printer:old","name":"Old Printer","archived":"2026-01-01T00:00:00Z"},{"id":"printer:p1s","name":"Bambu Lab P1S"}]},"problems":{},"notices":[]}"#.to_vec(),
        )]);
        let client = PancakeClient::new(url, None);
        let printers = client.list_library_printers().unwrap();
        assert_eq!(
            printers,
            vec![
                LibraryPrinter {
                    id: "printer:old".to_string(),
                    name: "Old Printer".to_string(),
                    archived: true,
                },
                LibraryPrinter {
                    id: "printer:p1s".to_string(),
                    name: "Bambu Lab P1S".to_string(),
                    archived: false,
                },
            ]
        );

        let reqs = handle.join().unwrap();
        assert!(reqs[0].head.starts_with("GET /api/library HTTP/1.1\r\n"));
    }

    #[test]
    fn connects_using_env_or_errors_when_unset() {
        std::env::remove_var("PANCAKE_URL");
        let err = PancakeClient::connect().err().unwrap();
        assert!(err.to_string().contains("PANCAKE_URL"));
    }
}
