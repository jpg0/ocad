use anyhow::{bail, Context, Result};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    pub base_path: String,
}

impl Endpoint {
    pub fn host_header(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == 80 {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }

    pub fn full_path(&self, path_and_query: &str) -> String {
        let suffix = if path_and_query.starts_with('/') {
            path_and_query.to_string()
        } else {
            format!("/{path_and_query}")
        };
        if self.base_path.is_empty() {
            suffix
        } else {
            format!("{}{}", self.base_path, suffix)
        }
    }
}

pub fn parse_http_url(base_url: &str) -> Result<Endpoint> {
    let trimmed = base_url.trim();
    let rest = if let Some(after) = trimmed.strip_prefix("http://") {
        after
    } else if trimmed.starts_with("https://") {
        bail!("unsupported URL scheme in {trimmed:?}: only http:// is supported");
    } else {
        bail!("invalid URL {trimmed:?}: expected http://host[:port]");
    };

    let (authority, raw_path) = match rest.find(['/', '?', '#']) {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    if authority.is_empty() {
        bail!("missing host in URL {trimmed:?}");
    }

    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open
            .find(']')
            .with_context(|| format!("unterminated IPv6 host in {trimmed:?}"))?;
        let host = &after_open[..close];
        let tail = &after_open[close + 1..];
        let port = if tail.is_empty() {
            80
        } else if let Some(port_str) = tail.strip_prefix(':') {
            port_str
                .parse::<u16>()
                .with_context(|| format!("invalid port in {trimmed:?}"))?
        } else {
            bail!("invalid authority in {trimmed:?}");
        };
        (host.to_string(), port)
    } else if let Some((host, port_str)) = authority.rsplit_once(':') {
        let port = port_str
            .parse::<u16>()
            .with_context(|| format!("invalid port in {trimmed:?}"))?;
        (host.to_string(), port)
    } else {
        (authority.to_string(), 80)
    };

    if host.is_empty() {
        bail!("missing host in URL {trimmed:?}");
    }

    let path_only = raw_path.split(['?', '#']).next().unwrap_or("");
    let base_path = path_only.trim_end_matches('/').to_string();

    Ok(Endpoint {
        host,
        port,
        base_path,
    })
}

pub fn request(
    base_url: &str,
    method: &str,
    path_and_query: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    connect_timeout: Duration,
    read_timeout: Duration,
) -> Result<HttpResponse> {
    let endpoint = parse_http_url(base_url)?;
    let addrs: Vec<_> = (endpoint.host.as_str(), endpoint.port)
        .to_socket_addrs()
        .with_context(|| format!("resolving {}:{}", endpoint.host, endpoint.port))?
        .collect();
    if addrs.is_empty() {
        bail!("no addresses resolved for {}:{}", endpoint.host, endpoint.port);
    }

    let mut stream = None;
    let mut last_err = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, connect_timeout) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(err) => last_err = Some(err),
        }
    }
    let mut stream = match stream {
        Some(s) => s,
        None => {
            let err = last_err.unwrap_or_else(|| std::io::Error::other("connection failed"));
            return Err(err).with_context(|| {
                format!("connecting to OrcaSlicer at {base_url} (is OrcaSlicer running with Remote API enabled?)")
            });
        }
    };

    stream.set_read_timeout(Some(read_timeout))?;
    stream.set_write_timeout(Some(read_timeout))?;

    let target = endpoint.full_path(path_and_query);
    let mut raw = format!(
        "{method} {target} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
        endpoint.host_header()
    );
    for (name, value) in headers {
        raw.push_str(name);
        raw.push_str(": ");
        raw.push_str(value);
        raw.push_str("\r\n");
    }
    if let Some(payload) = body {
        raw.push_str("Content-Type: application/json\r\n");
        raw.push_str(&format!("Content-Length: {}\r\n", payload.len()));
    }
    raw.push_str("\r\n");

    stream.write_all(raw.as_bytes())?;
    if let Some(payload) = body {
        stream.write_all(payload)?;
    }
    stream.flush()?;

    let mut response_bytes = Vec::new();
    stream
        .read_to_end(&mut response_bytes)
        .with_context(|| format!("reading response from {base_url}{target}"))?;

    parse_response(&response_bytes)
}

fn parse_response(bytes: &[u8]) -> Result<HttpResponse> {
    let split = bytes
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .context("malformed HTTP response: missing header terminator")?;
    let header_bytes = &bytes[..split];
    let body_bytes = &bytes[split + 4..];

    let header_text = String::from_utf8_lossy(header_bytes);
    let mut lines = header_text.split("\r\n");
    let status_line = lines.next().context("missing HTTP status line")?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .with_context(|| format!("invalid HTTP status line: {status_line:?}"))?;

    let is_chunked = lines.any(|line| {
        if let Some((name, value)) = line.split_once(':') {
            name.trim().eq_ignore_ascii_case("transfer-encoding")
                && value.to_ascii_lowercase().contains("chunked")
        } else {
            false
        }
    });

    let body = if is_chunked {
        decode_chunked(body_bytes)?
    } else {
        body_bytes.to_vec()
    };

    Ok(HttpResponse { status, body })
}

fn decode_chunked(data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    loop {
        let rel_end = data[pos..]
            .windows(2)
            .position(|w| w == b"\r\n")
            .context("malformed chunked response: missing size terminator")?;
        let size_line = std::str::from_utf8(&data[pos..pos + rel_end])
            .context("non-UTF-8 chunk size")?
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let size = usize::from_str_radix(size_line, 16)
            .with_context(|| format!("invalid chunk size {size_line:?}"))?;
        pos += rel_end + 2;
        if size == 0 {
            break;
        }
        if pos + size + 2 > data.len() {
            bail!("truncated chunked response body");
        }
        out.extend_from_slice(&data[pos..pos + size]);
        pos += size + 2;
    }
    Ok(out)
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for byte in s.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn parses_http_urls_and_rejects_https() {
        let ep = parse_http_url("http://127.0.0.1:13130/").unwrap();
        assert_eq!(ep.host, "127.0.0.1");
        assert_eq!(ep.port, 13130);
        assert_eq!(ep.base_path, "");
        assert_eq!(ep.full_path("/api/v1/status"), "/api/v1/status");

        let ipv6 = parse_http_url("http://[::1]:8080/prefix").unwrap();
        assert_eq!(ipv6.host, "::1");
        assert_eq!(ipv6.port, 8080);
        assert_eq!(ipv6.host_header(), "[::1]:8080");
        assert_eq!(ipv6.full_path("/status"), "/prefix/status");

        assert!(parse_http_url("https://127.0.0.1:13130").is_err());
    }

    #[test]
    fn decodes_chunked_response() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        let resp = parse_response(raw).unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, b"hello world");
    }

    #[test]
    fn performs_round_trip_against_local_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut data = Vec::new();
            let mut buf = [0u8; 1024];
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
            let req = String::from_utf8_lossy(&data).to_string();
            let body = r#"{"ok":true}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).unwrap();
            sock.flush().unwrap();
            let _ = sock.shutdown(std::net::Shutdown::Write);
            req
        });

        let url = format!("http://127.0.0.1:{}", addr.port());
        let resp = request(
            &url,
            "POST",
            "/api/v1/test",
            &[("X-Api-Token", "secret")],
            Some(br#"{"a":1}"#),
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, br#"{"ok":true}"#);

        let received = handle.join().unwrap();
        assert!(received.starts_with("POST /api/v1/test HTTP/1.1\r\n"));
        assert!(received.contains("X-Api-Token: secret\r\n"));
        assert!(received.ends_with(r#"{"a":1}"#));
    }
}
