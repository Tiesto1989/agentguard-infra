//! Minimaler HTTP/1.1 Client (GET/POST, SSE-Streaming) + TLS-GET via rustls.
//! Read-only, feste Argumente, keine Injection.
//! Read-only, feste Argumente, keine Injection.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

#[derive(Debug, Clone)]
pub struct StreamToken {
    pub at_ms: u128, // ms seit Request-Start
    pub text: String,
}

fn connect(host: &str, port: u16, timeout_ms: u64) -> Result<TcpStream, String> {
    if host.is_empty() {
        return Err("empty host".into());
    }
    let addr = (host, port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .next()
        .ok_or("no address")?;
    let stream = TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms))
        .map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_millis(timeout_ms)))
        .map_err(|e| e.to_string())?;
    Ok(stream)
}

pub fn http_get(host: &str, port: u16, path: &str, timeout_ms: u64) -> Result<HttpResponse, String> {
    if path.is_empty() || !path.starts_with('/') {
        return Err("invalid path".into());
    }
    let mut stream = connect(host, port, timeout_ms)?;
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nUser-Agent: agentguard/0.1\r\nAccept: application/json\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf);
    let text = text.as_ref();
    let (head, body) = match text.split_once("\r\n\r\n") {
        Some(pair) => pair,
        None => (text, ""),
    };
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    Ok(HttpResponse { status, body: body.to_string() })
}

/// GET über TLS (rustls) mit binärem Body.
pub fn https_get_bytes(connect_host: &str, tls_name: &str, port: u16, path: &str, timeout_ms: u64) -> Result<(u16, Vec<u8>), String> {
    if path.is_empty() || !path.starts_with('/') {
        return Err("invalid path".into());
    }
    let mut tcp = connect(connect_host, port, timeout_ms)?;
    let mut store = rustls::RootCertStore::empty();
    store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let cfg = rustls::ClientConfig::builder()
        .with_root_certificates(store)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(tls_name.to_string()).map_err(|e| e.to_string())?;
    let mut conn = rustls::ClientConnection::new(std::sync::Arc::new(cfg), name).map_err(|e| e.to_string())?;
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {tls_name}\r\nUser-Agent: agentguard/0.1\r\nConnection: close\r\n\r\n"
    );
    let mut buf = Vec::new();
    {
        let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
        tls.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        tls.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    }
    let head_end = buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4);
    let status = match head_end {
        Some(pos) => {
            let head = String::from_utf8_lossy(&buf[..pos - 4]);
            head.lines().next().and_then(|l| l.split_whitespace().nth(1)).and_then(|s| s.parse::<u16>().ok()).unwrap_or(0)
        }
        None => 0,
    };
    let body = match head_end { Some(pos) => buf[pos..].to_vec(), None => Vec::new() };
    Ok((status, body))
}

/// GET mit binärem Body (für Artefakte) — keine UTF-8-Korruption.
pub fn http_get_bytes(host: &str, port: u16, path: &str, timeout_ms: u64) -> Result<(u16, Vec<u8>), String> {
    if path.is_empty() || !path.starts_with('/') {
        return Err("invalid path".into());
    }
    let mut stream = connect(host, port, timeout_ms)?;
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nUser-Agent: agentguard/0.1\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let head_end = buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4);
    let status = match head_end {
        Some(pos) => {
            let head = String::from_utf8_lossy(&buf[..pos - 4]);
            head.lines().next().and_then(|l| l.split_whitespace().nth(1)).and_then(|s| s.parse::<u16>().ok()).unwrap_or(0)
        }
        None => 0,
    };
    let body = match head_end { Some(pos) => buf[pos..].to_vec(), None => Vec::new() };
    Ok((status, body))
}

pub fn http_post_json(host: &str, port: u16, path: &str, json_body: &str, timeout_ms: u64) -> Result<HttpResponse, String> {
    if path.is_empty() || !path.starts_with('/') {
        return Err("invalid path".into());
    }
    let mut stream = connect(host, port, timeout_ms)?;
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nUser-Agent: agentguard/0.1\r\nConnection: close\r\n\r\n{json_body}",
        json_body.len()
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf);
    let text = text.as_ref();
    let (head, body) = match text.split_once("\r\n\r\n") {
        Some(pair) => pair,
        None => (text, ""),
    };
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    Ok(HttpResponse { status, body: if head.to_lowercase().contains("transfer-encoding: chunked") { decode_chunked(body) } else { body.to_string() } })
}

fn decode_chunked(mut body: &str) -> String {
    let mut out = String::new();
    loop {
        let line_end = match body.find("\r\n") { Some(i) => i, None => break };
        let size = match usize::from_str_radix(body[..line_end].trim(), 16) { Ok(s) => s, Err(_) => break };
        if size == 0 { break; }
        let start = line_end + 2;
        if start + size > body.len() { out.push_str(&body[start..]); break; }
        out.push_str(&body[start..start + size]);
        body = &body[start + size + 2..];
    }
    out
}

/// POST mit SSE-Streaming: liefert (status, Token-Ankunftszeiten, Rohbody).
/// Unterstützt OpenAI-kompatible `data: {"choices":[{"delta":{"content":...}}]}` Frames.
pub fn http_post_stream(host: &str, port: u16, path: &str, json_body: &str, timeout_ms: u64) -> Result<(u16, Vec<StreamToken>, String), String> {
    if path.is_empty() || !path.starts_with('/') {
        return Err("invalid path".into());
    }
    let stream = connect(host, port, timeout_ms)?;
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nUser-Agent: agentguard/0.1\r\nConnection: close\r\n\r\n{json_body}",
        json_body.len()
    );
    {
        let mut s = &stream;
        s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    }
    let start = Instant::now();
    let reader = BufReader::new(stream);
    let mut tokens = Vec::new();
    let mut raw = String::new();
    for line in reader.lines() {
        let line = line.map_err(|e| e.to_string())?;
        raw.push_str(&line);
        raw.push('\n');
        if line.starts_with("data:") {
            let payload = line.trim_start_matches("data:").trim();
            if payload == "[DONE]" {
                break;
            }
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(payload) {
                let delta = v
                    .get("choices")
                    .and_then(|c| c.get(0))
                    .and_then(|c| c.get("delta"));
                let content = delta
                    .and_then(|d| d.get("content"))
                    .and_then(|c| c.as_str())
                    .unwrap_or("");
                let reasoning = delta
                    .and_then(|d| d.get("reasoning_content"))
                    .and_then(|c| c.as_str())
                    .unwrap_or("");
                let content = if content.is_empty() { reasoning } else { content };
                if !content.is_empty() {
                    tokens.push(StreamToken { at_ms: start.elapsed().as_millis(), text: content.to_string() });
                }
            }
        }
    }
    let status = raw
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    Ok((status, tokens, raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_get_against_local_test_server() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 512];
            let _ = sock.read(&mut buf);
            sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"version\":\"test-1.0\"}").unwrap();
        });
        let resp = http_get("127.0.0.1", port, "/api/version", 2000).unwrap();
        assert_eq!(resp.status, 200);
        assert!(resp.body.contains("test-1.0"));
        handle.join().unwrap();
    }

    #[test]
    fn http_post_stream_collects_sse_tokens() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf);
            let mut body = String::from("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
            for i in 0..10 {
                body.push_str(&format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"tok{i}\"}}}}]}}\n"));
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            body.push_str("data: [DONE]\n");
            sock.write_all(body.as_bytes()).unwrap();
        });
        let (status, tokens, _) = http_post_stream("127.0.0.1", port, "/v1/chat/completions", "{\"prompt\":\"hi\"}", 5000).unwrap();
        assert_eq!(status, 200);
        assert_eq!(tokens.len(), 10);
        assert!(tokens[0].at_ms > 0);
        handle.join().unwrap();
    }
}
