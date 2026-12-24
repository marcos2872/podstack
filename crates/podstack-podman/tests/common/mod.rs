// SPDX-License-Identifier: GPL-3.0-or-later
//! Servidor HTTP/1.1 mínimo sobre Unix socket para testes herméticos.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;
use tokio::task::JoinHandle;

fn decode_percent(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[index + 1..index + 3]) {
                if let Ok(value) = u8::from_str_radix(hex, 16) {
                    out.push(value);
                    index += 3;
                    continue;
                }
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[derive(Debug, Clone)]
pub struct RecordedRequest {
    pub method: String,
    pub target: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl RecordedRequest {
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or("")
    }

    pub fn decoded_path(&self) -> String {
        decode_percent(self.path())
    }

    pub fn query(&self) -> &str {
        self.target.split_once('?').map(|(_, q)| q).unwrap_or("")
    }

    pub fn query_param(&self, key: &str) -> Option<String> {
        for pair in self.query().split('&') {
            if pair.is_empty() {
                continue;
            }
            let (raw_key, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
            if decode_percent(raw_key) == key {
                return Some(decode_percent(raw_value));
            }
        }
        None
    }

    pub fn json_body(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

#[derive(Debug, Clone)]
pub struct MockResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl MockResponse {
    pub fn new(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    pub fn json(status: u16, value: Value) -> Self {
        Self::new(status)
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(&value).unwrap_or_default())
    }

    pub fn bytes(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self::new(status).body(body.into())
    }

    pub fn body(mut self, body: Vec<u8>) -> Self {
        self.body = body;
        self
    }

    pub fn header(mut self, key: &str, value: &str) -> Self {
        self.headers.push((key.to_string(), value.to_string()));
        self
    }

    pub fn empty(status: u16) -> Self {
        Self::new(status)
    }
}

pub struct MockServer {
    pub socket_path: String,
    pub requests: Arc<Mutex<Vec<RecordedRequest>>>,
    _tempdir: TempDir,
    task: JoinHandle<()>,
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl MockServer {
    pub fn socket_path(&self) -> &str {
        &self.socket_path
    }

    pub async fn start<F>(handler: F) -> Self
    where
        F: Fn(&RecordedRequest) -> Option<MockResponse> + Send + Sync + 'static,
    {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let socket = tempdir.path().join("podman.sock");
        let listener = UnixListener::bind(&socket).expect("bind unix socket");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let handler = Arc::new(handler);
        let requests_clone = Arc::clone(&requests);
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let handler = Arc::clone(&handler);
                let requests = Arc::clone(&requests_clone);
                tokio::spawn(async move {
                    let _ = handle_connection(stream, handler, requests).await;
                });
            }
        });
        Self {
            socket_path: socket.to_string_lossy().into_owned(),
            requests,
            _tempdir: tempdir,
            task,
        }
    }

    pub fn recorded(&self) -> Vec<RecordedRequest> {
        self.requests
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn find(&self, method: &str, decoded_path_suffix: &str) -> Option<RecordedRequest> {
        self.recorded().into_iter().rev().find(|request| {
            request.method == method && request.decoded_path().ends_with(decoded_path_suffix)
        })
    }

    pub fn count(&self, method: &str, decoded_path_suffix: &str) -> usize {
        self.recorded()
            .iter()
            .filter(|request| {
                request.method == method && request.decoded_path().ends_with(decoded_path_suffix)
            })
            .count()
    }
}

async fn handle_connection<F>(
    mut stream: tokio::net::UnixStream,
    handler: Arc<F>,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
) -> std::io::Result<()>
where
    F: Fn(&RecordedRequest) -> Option<MockResponse> + Send + Sync + 'static,
{
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(position) = find_subslice(&buffer, b"\r\n\r\n") {
            break position;
        }
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Ok(());
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.len() > 1024 * 1024 {
            return Ok(());
        }
    };
    let header_text = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let content_length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let mut body = buffer[header_end + 4..].to_vec();
    while body.len() < content_length {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(content_length);

    let request = RecordedRequest {
        method: method.clone(),
        target: target.clone(),
        headers,
        body,
    };
    requests
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push(request.clone());

    let response = handler(&request).unwrap_or_else(|| {
        if request.method == "GET" && request.path() == "/_ping" {
            MockResponse::bytes(200, b"OK".to_vec()).header("libpod-api-version", "5.0.0")
        } else {
            MockResponse::new(404)
        }
    });

    let mut response_bytes = format!(
        "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        response.status,
        reason_phrase(response.status),
        response.body.len()
    );
    for (key, value) in &response.headers {
        response_bytes.push_str(&format!("{key}: {value}\r\n"));
    }
    response_bytes.push_str("\r\n");
    let mut out = response_bytes.into_bytes();
    out.extend_from_slice(&response.body);
    stream.write_all(&out).await?;
    stream.flush().await?;
    Ok(())
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    }
}
