// SPDX-License-Identifier: GPL-3.0-or-later
//! Serviço embutido `system.*`: `system.hello`, `system.status` e
//! `system.capabilities`.

use podstack_protocol::{codes, CallContext, RpcError, RpcService, API_VERSION};
use serde_json::{json, Map, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

/// Métodos do serviço embutido.
pub const METHODS: &[&str] = &["system.hello", "system.status", "system.capabilities"];

/// Tempo máximo para conectar ao socket do Podman.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(400);
/// Tempo máximo para a requisição `/version`.
const VERSION_TIMEOUT: Duration = Duration::from_millis(700);
/// Tempo máximo para o fallback `/_ping`.
const PING_TIMEOUT: Duration = Duration::from_millis(400);
/// Tetos de leitura da resposta HTTP do Podman.
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
/// Validade curta do cache do probe para não martelar o socket.
const PROBE_CACHE_TTL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct EngineProbe {
    reachable: bool,
    version: Option<String>,
    api_version: Option<String>,
    note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProbeFailure {
    Timeout,
    Unavailable,
    Protocol,
}

impl ProbeFailure {
    fn note(self) -> &'static str {
        match self {
            ProbeFailure::Timeout => "timeout ao sondar o Podman",
            ProbeFailure::Unavailable => "socket do Podman indisponível",
            ProbeFailure::Protocol => "resposta inválida do Podman",
        }
    }
}

fn unreachable(failure: ProbeFailure) -> EngineProbe {
    EngineProbe {
        reachable: false,
        version: None,
        api_version: None,
        note: Some(failure.note().to_string()),
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|index| index + 4)
}

fn find_crlf(buf: &[u8]) -> Option<usize> {
    buf.windows(2).position(|window| window == b"\r\n")
}

fn header_response_info(headers: &str) -> (Option<usize>, bool) {
    let mut content_length = None;
    let mut chunked = false;
    for line in headers.split("\r\n").skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" => content_length = value.trim().parse::<usize>().ok(),
            "transfer-encoding" if value.to_ascii_lowercase().contains("chunked") => {
                chunked = true;
            }
            _ => {}
        }
    }
    (content_length, chunked)
}

fn chunked_complete(body: &[u8]) -> bool {
    let mut offset = 0;
    loop {
        let Some(line_end) = find_crlf(&body[offset..]) else {
            return false;
        };
        let size_line = &body[offset..offset + line_end];
        let size_part = size_line
            .split(|byte| *byte == b';')
            .next()
            .unwrap_or(size_line);
        let Ok(size_text) = std::str::from_utf8(size_part) else {
            return true;
        };
        let Ok(size) = usize::from_str_radix(size_text.trim(), 16) else {
            return false;
        };
        offset += line_end + 2;
        if size == 0 {
            return true;
        }
        if body.len() < offset.saturating_add(size).saturating_add(2) {
            return false;
        }
        offset += size + 2;
    }
}

fn response_complete(buf: &[u8]) -> bool {
    let Some(header_end) = find_header_end(buf) else {
        return false;
    };
    let headers = String::from_utf8_lossy(&buf[..header_end]);
    let (content_length, chunked) = header_response_info(&headers);
    let body = &buf[header_end..];
    if chunked {
        chunked_complete(body)
    } else if let Some(length) = content_length {
        body.len() >= length
    } else {
        false
    }
}

fn decode_chunked(data: &[u8]) -> Result<Vec<u8>, ProbeFailure> {
    let mut out = Vec::new();
    let mut offset = 0;
    loop {
        let line_end = find_crlf(&data[offset..]).ok_or(ProbeFailure::Protocol)?;
        let size_line = &data[offset..offset + line_end];
        let size_part = size_line
            .split(|byte| *byte == b';')
            .next()
            .unwrap_or(size_line);
        let size_text = std::str::from_utf8(size_part).map_err(|_| ProbeFailure::Protocol)?;
        let size =
            usize::from_str_radix(size_text.trim(), 16).map_err(|_| ProbeFailure::Protocol)?;
        offset += line_end + 2;
        if size == 0 {
            break;
        }
        let end = offset.checked_add(size).ok_or(ProbeFailure::Protocol)?;
        if data.len() < end + 2 {
            return Err(ProbeFailure::Protocol);
        }
        out.extend_from_slice(&data[offset..end]);
        offset = end + 2;
    }
    Ok(out)
}

fn parse_http_response(buf: &[u8]) -> Result<(u16, Vec<u8>), ProbeFailure> {
    let header_end = find_header_end(buf).ok_or(ProbeFailure::Protocol)?;
    let header_end_without_sep = header_end - 4;
    let headers =
        std::str::from_utf8(&buf[..header_end_without_sep]).map_err(|_| ProbeFailure::Protocol)?;
    let status_line = headers.lines().next().ok_or(ProbeFailure::Protocol)?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or(ProbeFailure::Protocol)?;
    let (content_length, chunked) = header_response_info(headers);
    let raw_body = &buf[header_end..];
    let body = if chunked {
        decode_chunked(raw_body)?
    } else if let Some(length) = content_length {
        if raw_body.len() < length {
            return Err(ProbeFailure::Protocol);
        }
        raw_body[..length].to_vec()
    } else {
        raw_body.to_vec()
    };
    Ok((status, body))
}

async fn http_get(stream: UnixStream, path: &str) -> Result<(u16, Vec<u8>), ProbeFailure> {
    let (mut read_half, mut write_half) = stream.into_split();
    let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    write_half
        .write_all(request.as_bytes())
        .await
        .map_err(|_| ProbeFailure::Unavailable)?;
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    loop {
        if response_complete(&buf) {
            break;
        }
        let read = read_half
            .read(&mut chunk)
            .await
            .map_err(|_| ProbeFailure::Unavailable)?;
        if read == 0 {
            break;
        }
        if buf.len().saturating_add(read) > MAX_RESPONSE_BYTES {
            return Err(ProbeFailure::Protocol);
        }
        buf.extend_from_slice(&chunk[..read]);
    }
    parse_http_response(&buf)
}

async fn fetch_http(
    socket: &str,
    path: &str,
    connect_timeout: Duration,
    request_timeout: Duration,
) -> Result<(u16, Vec<u8>), ProbeFailure> {
    let stream = match tokio::time::timeout(connect_timeout, UnixStream::connect(socket)).await {
        Ok(Ok(stream)) => stream,
        Ok(Err(_)) => return Err(ProbeFailure::Unavailable),
        Err(_) => return Err(ProbeFailure::Timeout),
    };
    match tokio::time::timeout(request_timeout, http_get(stream, path)).await {
        Ok(result) => result,
        Err(_) => Err(ProbeFailure::Timeout),
    }
}

fn extract_engine_version(value: &Value) -> Option<String> {
    if let Some(version) = value
        .get("Version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|version| !version.is_empty())
    {
        return Some(version.to_string());
    }
    value
        .get("Components")
        .and_then(Value::as_array)?
        .iter()
        .find_map(|component| {
            let name = component.get("Name").and_then(Value::as_str)?;
            if name.eq_ignore_ascii_case("Podman Engine") {
                component
                    .get("Version")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|version| !version.is_empty())
                    .map(str::to_string)
            } else {
                None
            }
        })
}

fn extract_api_version(value: &Value) -> Option<String> {
    value
        .get("ApiVersion")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .map(str::to_string)
}

async fn fallback_ping(socket: &str) -> EngineProbe {
    match fetch_http(socket, "/_ping", CONNECT_TIMEOUT, PING_TIMEOUT).await {
        Ok((200, _)) => EngineProbe {
            reachable: true,
            version: None,
            api_version: None,
            note: None,
        },
        Ok(_) => unreachable(ProbeFailure::Unavailable),
        Err(failure) => unreachable(failure),
    }
}

async fn probe_engine(socket: &str) -> EngineProbe {
    if socket.trim().is_empty() {
        return unreachable(ProbeFailure::Unavailable);
    }
    match fetch_http(socket, "/version", CONNECT_TIMEOUT, VERSION_TIMEOUT).await {
        Ok((200, body)) => match serde_json::from_slice::<Value>(&body) {
            Ok(value) => EngineProbe {
                reachable: true,
                version: extract_engine_version(&value),
                api_version: extract_api_version(&value),
                note: None,
            },
            Err(_) => fallback_ping(socket).await,
        },
        Ok(_) => fallback_ping(socket).await,
        Err(failure) => unreachable(failure),
    }
}

/// Serviço `system.*`.
#[derive(Debug, Clone)]
pub struct BuiltinService {
    daemon_version: String,
    engine_socket: String,
    capabilities: Vec<String>,
    probe_cache: Arc<Mutex<Option<(Instant, EngineProbe)>>>,
}

impl BuiltinService {
    pub fn new(engine_socket: impl Into<String>) -> Self {
        Self {
            daemon_version: env!("CARGO_PKG_VERSION").to_string(),
            engine_socket: engine_socket.into(),
            capabilities: METHODS.iter().map(|m| (*m).to_string()).collect(),
            probe_cache: Arc::new(Mutex::new(None)),
        }
    }

    /// Define a lista completa de métodos para `system.capabilities`.
    pub fn with_capabilities(mut self, mut methods: Vec<String>) -> Self {
        methods.sort();
        methods.dedup();
        self.capabilities = methods;
        self
    }

    pub fn daemon_version(&self) -> &str {
        &self.daemon_version
    }

    async fn engine_probe(&self) -> EngineProbe {
        if let Ok(guard) = self.probe_cache.lock() {
            if let Some((at, probe)) = guard.as_ref() {
                if at.elapsed() < PROBE_CACHE_TTL {
                    return probe.clone();
                }
            }
        }
        let probe = probe_engine(&self.engine_socket).await;
        let entry = Some((Instant::now(), probe.clone()));
        match self.probe_cache.lock() {
            Ok(mut guard) => *guard = entry,
            Err(poisoned) => *poisoned.into_inner() = entry,
        }
        probe
    }
}

impl RpcService for BuiltinService {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        _ctx: &'a CallContext,
    ) -> Pin<Box<dyn Future<Output = Option<Result<Value, RpcError>>> + Send + 'a>> {
        Box::pin(async move {
            match method {
                "system.hello" => {
                    if let Some(api) = params.get("api") {
                        let requested = api.as_u64().unwrap_or(0);
                        if requested != u64::from(API_VERSION) {
                            return Some(Err(RpcError::with_data(
                                codes::PODSTACK_API_MISMATCH,
                                format!(
                                    "apiVersion {requested} não suportada (esperada {API_VERSION})"
                                ),
                                json!({"apiVersion": API_VERSION, "requested": requested}),
                            )));
                        }
                    }
                    Some(Ok(json!({
                        "apiVersion": API_VERSION,
                        "daemonVersion": self.daemon_version,
                        "podman": {
                            "apiVersion": API_VERSION,
                            "socket": self.engine_socket,
                            "mode": "rootless",
                        }
                    })))
                }
                "system.status" => {
                    let probe = self.engine_probe().await;
                    let mut engine = Map::new();
                    engine.insert("mode".to_string(), json!("rootless"));
                    engine.insert("socket".to_string(), json!(self.engine_socket));
                    engine.insert("reachable".to_string(), json!(probe.reachable));
                    engine.insert(
                        "version".to_string(),
                        probe.version.map(Value::String).unwrap_or(Value::Null),
                    );
                    engine.insert(
                        "apiVersion".to_string(),
                        probe.api_version.map(Value::String).unwrap_or(Value::Null),
                    );
                    if let Some(note) = probe.note {
                        engine.insert("note".to_string(), json!(note));
                    }
                    Some(Ok(json!({
                        "apiVersion": API_VERSION,
                        "daemonVersion": self.daemon_version,
                        "state": "ok",
                        "engine": Value::Object(engine),
                        "agent": {
                            "policy": "trusted",
                            "execEnabled": true,
                            "filesEnabled": true,
                        }
                    })))
                }
                "system.capabilities" => Some(Ok(json!({
                    "apiVersion": API_VERSION,
                    "daemonVersion": self.daemon_version,
                    "methods": self.capabilities,
                }))),
                _ => None,
            }
        })
    }

    fn methods(&self) -> &'static [&'static str] {
        METHODS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use podstack_protocol::{CallContext, RpcService};
    use tokio::net::UnixListener;
    use tokio::task::JoinHandle;

    async fn call_status(socket: &str) -> Value {
        let service = BuiltinService::new(socket);
        let ctx = CallContext::default();
        service
            .handle("system.status", json!({}), &ctx)
            .await
            .expect("handle retorna Some")
            .expect("system.status ok")
    }

    fn http_response(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    async fn read_request(stream: &mut UnixStream) -> String {
        let mut buf = [0u8; 2048];
        let read = stream.read(&mut buf).await.expect("leitura da requisição");
        String::from_utf8_lossy(&buf[..read]).to_string()
    }

    #[test]
    fn extracts_version_and_api_version() {
        let value = json!({
            "Version": "6.2.1",
            "ApiVersion": "1.44",
            "Components": [{"Name": "Podman Engine", "Version": "0.0.0"}]
        });
        assert_eq!(extract_engine_version(&value).as_deref(), Some("6.2.1"));
        assert_eq!(extract_api_version(&value).as_deref(), Some("1.44"));

        let fallback = json!({
            "Components": [
                {"Name": "Conmon", "Version": "2.2.1"},
                {"Name": "Podman Engine", "Version": "5.8.0"}
            ]
        });
        assert_eq!(extract_engine_version(&fallback).as_deref(), Some("5.8.0"));
        assert_eq!(extract_api_version(&fallback), None);
        assert_eq!(extract_engine_version(&json!({"Version": " "})), None);
    }

    #[test]
    fn parses_chunked_http_response() {
        let body = r#"{"Version":"6.2.1","ApiVersion":"1.44"}"#;
        let raw = format!(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n",
            body.len()
        );
        let (status, parsed) = parse_http_response(raw.as_bytes()).expect("parse chunked");
        assert_eq!(status, 200);
        assert_eq!(String::from_utf8(parsed).expect("utf8"), body);
    }

    #[tokio::test]
    async fn status_probes_real_version_and_preserves_contract() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("podman.sock");
        let listener = UnixListener::bind(&socket).expect("bind mock");
        let handle: JoinHandle<String> = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept");
            let request = read_request(&mut stream).await;
            let body = r#"{"Version":"6.2.1","ApiVersion":"1.44","Components":[{"Name":"Podman Engine","Version":"6.2.1"}]}"#;
            let response = http_response("200 OK", body);
            stream
                .write_all(response.as_bytes())
                .await
                .expect("write response");
            request
        });

        let status = call_status(&socket.to_string_lossy()).await;
        let request = handle.await.expect("mock task");
        assert!(request.starts_with("GET /version HTTP/1.1\r\n"));
        assert!(request.contains("Host: localhost\r\n"));
        assert!(request.contains("Connection: close\r\n"));

        assert_eq!(status["state"], json!("ok"));
        assert_eq!(status["apiVersion"], json!(1));
        assert_eq!(status["daemonVersion"], json!(env!("CARGO_PKG_VERSION")));
        assert_eq!(status["engine"]["mode"], json!("rootless"));
        assert_eq!(status["engine"]["socket"], json!(socket.to_string_lossy()));
        assert_eq!(status["engine"]["reachable"], json!(true));
        assert_eq!(status["engine"]["version"], json!("6.2.1"));
        assert_eq!(status["engine"]["apiVersion"], json!("1.44"));
        assert!(status["engine"].get("note").is_none());
        assert_eq!(status["agent"]["policy"], json!("trusted"));
        assert_eq!(status["agent"]["execEnabled"], json!(true));
        assert_eq!(status["agent"]["filesEnabled"], json!(true));
    }

    #[tokio::test]
    async fn status_falls_back_to_ping_when_version_fails() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("podman.sock");
        let listener = UnixListener::bind(&socket).expect("bind mock");
        let handle = tokio::spawn(async move {
            let mut paths = Vec::new();
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let request = read_request(&mut stream).await;
                let path = request
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_string();
                paths.push(path.clone());
                let response = if path == "/version" {
                    http_response("500 Internal Server Error", "{}")
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK"
                        .to_string()
                };
                stream
                    .write_all(response.as_bytes())
                    .await
                    .expect("write response");
            }
            paths
        });

        let status = call_status(&socket.to_string_lossy()).await;
        let paths = handle.await.expect("mock task");
        assert_eq!(paths, vec!["/version", "/_ping"]);
        assert_eq!(status["engine"]["reachable"], json!(true));
        assert!(status["engine"]["version"].is_null());
        assert!(status["engine"]["apiVersion"].is_null());
        assert!(status["engine"].get("note").is_none());
    }

    #[tokio::test]
    async fn status_reports_missing_socket_quickly() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("ausente.sock");
        let started = Instant::now();
        let status = call_status(&socket.to_string_lossy()).await;
        let elapsed = started.elapsed();
        assert_eq!(status["engine"]["reachable"], json!(false));
        assert!(status["engine"]["version"].is_null());
        let note = status["engine"]["note"].as_str().expect("note");
        assert!(note.contains("indisponível"), "note inesperada: {note}");
        assert!(
            elapsed < Duration::from_millis(500),
            "socket ausente demorou demais: {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn status_times_out_on_silent_server() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("lento.sock");
        let listener = UnixListener::bind(&socket).expect("bind mock");
        let handle = tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let _ = read_request(&mut stream).await;
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        });

        let started = Instant::now();
        let status = call_status(&socket.to_string_lossy()).await;
        let elapsed = started.elapsed();
        handle.abort();
        assert_eq!(status["engine"]["reachable"], json!(false));
        assert!(status["engine"]["version"].is_null());
        let note = status["engine"]["note"].as_str().expect("note");
        assert!(note.contains("timeout"), "note inesperada: {note}");
        assert!(
            elapsed < Duration::from_millis(1500),
            "timeout demorou demais: {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn status_does_not_probe_empty_socket() {
        let started = Instant::now();
        let status = call_status("").await;
        assert_eq!(status["engine"]["reachable"], json!(false));
        assert_eq!(status["engine"]["socket"], json!(""));
        assert!(status["engine"]["note"].as_str().is_some());
        assert!(started.elapsed() < Duration::from_millis(200));
    }
}
