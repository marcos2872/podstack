// SPDX-License-Identifier: GPL-3.0-or-later
//! Serviço embutido `system.*`: `system.hello`, `system.status` e
//! `system.capabilities`.

use crate::admin::RuntimeHandle;
use podstack_core::redact::{redact_json, redact_str};
use podstack_core::Paths;
use podstack_protocol::{codes, CallContext, RpcError, RpcService, API_VERSION};
use serde_json::{json, Map, Value};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

/// Métodos do serviço embutido.
pub const METHODS: &[&str] = &[
    "system.hello",
    "system.status",
    "system.capabilities",
    "system.doctor",
    "system.report",
    "system.disk",
    "system.emulation",
    "system.logs",
    "system.engineStart",
];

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

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn level_rank(level: &str) -> u8 {
    match level.to_ascii_lowercase().as_str() {
        "error" | "err" => 4,
        "warn" | "warning" => 3,
        "info" => 2,
        "debug" => 1,
        "trace" => 0,
        _ => 2,
    }
}

fn parse_since(raw: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(raw) {
        return Some(parsed.with_timezone(&chrono::Utc));
    }
    let (digits, unit) = raw.split_at(raw.find(|c: char| !c.is_ascii_digit())?);
    let value: i64 = digits.parse().ok()?;
    let seconds = match unit.trim() {
        "s" => value,
        "m" => value * 60,
        "h" => value * 3600,
        "d" => value * 86400,
        _ => return None,
    };
    chrono::Utc::now().checked_sub_signed(chrono::Duration::seconds(seconds))
}

const MAX_LOG_LINE_BYTES: usize = 256 * 1024;
const MAX_LOG_SCAN_BYTES: u64 = 8 * 1024 * 1024;
/// Teto total do texto dos logs já escapado para JSON (deixa margem para o
/// frame NDJSON de 8 MiB e evita respostas/relatórios sem limite).
const MAX_LOG_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

/// Bytes que uma linha ocupa serializada como string JSON (aspas/escapes).
fn json_string_bytes(text: &str) -> usize {
    serde_json::to_vec(text)
        .map(|bytes| bytes.len())
        .unwrap_or(text.len())
}

enum BoundedLine {
    Line(Vec<u8>),
    Oversized,
    Eof,
}

fn next_bounded_line<R: std::io::BufRead>(reader: &mut R) -> std::io::Result<BoundedLine> {
    let mut buf: Vec<u8> = Vec::new();
    let mut oversized = false;
    let mut saw_any = false;
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            if !saw_any {
                return Ok(BoundedLine::Eof);
            }
            break;
        }
        saw_any = true;
        if let Some(pos) = chunk.iter().position(|&byte| byte == b'\n') {
            if !oversized {
                if buf.len().saturating_add(pos) > MAX_LOG_LINE_BYTES {
                    oversized = true;
                    buf.clear();
                } else {
                    buf.extend_from_slice(&chunk[..pos]);
                }
            }
            reader.consume(pos + 1);
            break;
        }
        let len = chunk.len();
        if !oversized {
            if buf.len().saturating_add(len) > MAX_LOG_LINE_BYTES {
                oversized = true;
                buf.clear();
            } else {
                buf.extend_from_slice(chunk);
            }
        }
        reader.consume(len);
    }
    if oversized {
        Ok(BoundedLine::Oversized)
    } else {
        if buf.last() == Some(&b'\r') {
            buf.pop();
        }
        Ok(BoundedLine::Line(buf))
    }
}

fn skip_partial_log_line<R: std::io::BufRead>(reader: &mut R) -> std::io::Result<()> {
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            return Ok(());
        }
        if let Some(pos) = chunk.iter().position(|&byte| byte == b'\n') {
            reader.consume(pos + 1);
            return Ok(());
        }
        let len = chunk.len();
        reader.consume(len);
    }
}

fn parse_log_line(
    raw_line: &str,
    since: Option<chrono::DateTime<chrono::Utc>>,
    level_filter: Option<u8>,
    component_filter: Option<&str>,
) -> Option<String> {
    let (ts, level, component, message) = match serde_json::from_str::<Value>(raw_line) {
        Ok(value) if value.is_object() => {
            let ts = value
                .get("ts")
                .or_else(|| value.get("time"))
                .or_else(|| value.get("timestamp"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let level = value
                .get("level")
                .or_else(|| value.get("lvl"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let component = value
                .get("component")
                .or_else(|| value.get("target"))
                .or_else(|| value.get("source"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let message = value
                .get("message")
                .or_else(|| value.get("msg"))
                .or_else(|| value.get("line"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| raw_line.to_string());
            (ts, level, component, message)
        }
        _ => (None, None, None, raw_line.to_string()),
    };
    if let (Some(ts), Some(since)) = (&ts, since) {
        if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(ts) {
            if parsed.with_timezone(&chrono::Utc) < since {
                return None;
            }
        }
    }
    if let Some(wanted) = level_filter {
        let line_level = level.as_ref()?;
        if level_rank(line_level) < wanted {
            return None;
        }
    }
    if let Some(wanted) = component_filter {
        let line_component = component.as_ref()?;
        if !line_component.contains(wanted) {
            return None;
        }
    }
    Some(redact_str(&message))
}

const FOLLOW_TAIL_BYTES: usize = 256;

#[derive(Debug, Clone)]
struct FollowCursor {
    offset: u64,
    dev: u64,
    ino: u64,
    tail: Vec<u8>,
    discard: bool,
}

fn read_tail_bytes(path: &Path, offset: u64, max: usize) -> Vec<u8> {
    use std::io::{Read, Seek, SeekFrom};
    if offset == 0 || max == 0 {
        return Vec::new();
    }
    let start = offset.saturating_sub(max as u64);
    let Ok(mut handle) = std::fs::File::open(path) else {
        return Vec::new();
    };
    if handle.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut buf = vec![0u8; (offset - start) as usize];
    match handle.read(&mut buf) {
        Ok(n) => {
            buf.truncate(n);
            buf
        }
        Err(_) => Vec::new(),
    }
}

fn follow_tail_matches(path: &Path, cursor: &FollowCursor) -> bool {
    if cursor.tail.is_empty() {
        return cursor.offset == 0;
    }
    read_tail_bytes(path, cursor.offset, cursor.tail.len()) == cursor.tail
}

fn extend_follow_tail(tail: &mut Vec<u8>, bytes: &[u8]) {
    tail.extend_from_slice(bytes);
    if tail.len() > FOLLOW_TAIL_BYTES {
        let cut = tail.len() - FOLLOW_TAIL_BYTES;
        tail.drain(..cut);
    }
}

fn read_logs(paths: &Paths, params: &Value, default_tail: usize) -> (Vec<String>, bool) {
    use std::collections::{HashMap, VecDeque};
    use std::io::{BufReader, Read, Seek, SeekFrom};
    use std::os::unix::fs::MetadataExt;

    let dir = paths.state_dir.join("logs");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return (Vec::new(), false);
    };
    let since = params
        .get("since")
        .and_then(Value::as_str)
        .and_then(parse_since);
    let level_filter = params
        .get("level")
        .and_then(Value::as_str)
        .filter(|v| !v.trim().is_empty())
        .map(level_rank);
    let component_filter = params
        .get("component")
        .and_then(Value::as_str)
        .filter(|v| !v.trim().is_empty())
        .map(str::to_string);
    let tail = params
        .get("tail")
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .unwrap_or(default_tail)
        .clamp(1, 10_000);
    let is_log_file = |path: &Path| {
        path.is_file()
            && matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("log") | Some("jsonl") | Some("txt")
            )
    };
    let mut files: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| is_log_file(path))
        .collect();
    files.sort();
    let mut lines: VecDeque<String> = VecDeque::with_capacity(tail.min(1024));
    let mut truncated = false;
    let mut used_bytes = 0usize;

    let parse_and_push = |raw_text: &str,
                          lines: &mut VecDeque<String>,
                          truncated: &mut bool,
                          used_bytes: &mut usize| {
        let raw_line = raw_text.trim();
        if raw_line.is_empty() {
            return;
        }
        let Some(message) =
            parse_log_line(raw_line, since, level_filter, component_filter.as_deref())
        else {
            return;
        };
        let cost = json_string_bytes(&message);
        if lines.len() >= tail {
            if let Some(old) = lines.pop_front() {
                *used_bytes = used_bytes.saturating_sub(json_string_bytes(&old));
            }
            *truncated = true;
        }
        while used_bytes.saturating_add(cost) > MAX_LOG_RESPONSE_BYTES {
            let Some(old) = lines.pop_front() else {
                break;
            };
            *used_bytes = used_bytes.saturating_sub(json_string_bytes(&old));
            *truncated = true;
        }
        if used_bytes.saturating_add(cost) > MAX_LOG_RESPONSE_BYTES {
            *truncated = true;
            return;
        }
        *used_bytes += cost;
        lines.push_back(message);
    };

    let mut follow_cursors: HashMap<std::path::PathBuf, FollowCursor> = HashMap::new();
    for file in &files {
        let Ok(metadata) = std::fs::metadata(file) else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let Ok(mut handle) = std::fs::File::open(file) else {
            continue;
        };
        let len = metadata.len();
        let mut start = 0u64;
        let mut skip_first_line = false;
        if len > MAX_LOG_SCAN_BYTES {
            start = len - MAX_LOG_SCAN_BYTES;
            truncated = true;
            let mut prev = [0u8; 1];
            if handle
                .seek(SeekFrom::Start(start.saturating_sub(1)))
                .is_err()
                || handle.read_exact(&mut prev).is_err()
            {
                continue;
            }
            if prev[0] != b'\n' {
                skip_first_line = true;
            }
        }
        if handle.seek(SeekFrom::Start(start)).is_err() {
            continue;
        }
        let mut reader = BufReader::new(handle);
        if skip_first_line && skip_partial_log_line(&mut reader).is_err() {
            continue;
        }
        loop {
            match next_bounded_line(&mut reader) {
                Ok(BoundedLine::Eof) => break,
                Ok(BoundedLine::Oversized) => {
                    truncated = true;
                    continue;
                }
                Ok(BoundedLine::Line(bytes)) => {
                    let Ok(raw_text) = String::from_utf8(bytes) else {
                        continue;
                    };
                    parse_and_push(&raw_text, &mut lines, &mut truncated, &mut used_bytes);
                }
                Err(_) => break,
            }
        }
        // Offset real consumido (não o metadata.len() do início, que pode ter
        // corrido com appends) para o follow não pular linhas.
        let consumed = reader.stream_position().unwrap_or(len);
        drop(reader);
        let tail = read_tail_bytes(file, consumed, FOLLOW_TAIL_BYTES);
        follow_cursors.insert(
            file.clone(),
            FollowCursor {
                offset: consumed,
                dev: metadata.dev(),
                ino: metadata.ino(),
                tail,
                discard: false,
            },
        );
    }

    let follow_requested = params
        .get("follow")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let follow_raw = params.get("followSeconds").and_then(|value| {
        value
            .as_f64()
            .or_else(|| value.as_u64().map(|n| n as f64))
            .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
    });
    let follow_seconds = match follow_raw {
        Some(seconds) if follow_requested || seconds > 0.0 => seconds,
        None if follow_requested => 10.0,
        _ => 0.0,
    };
    if follow_seconds > 0.0 {
        let deadline = Instant::now() + Duration::from_secs_f64(follow_seconds.min(60.0));
        // Arquivos existentes sem cursor inicial começam no fim atual; arquivos
        // novos descobertos durante a janela começam do início.
        for file in &files {
            follow_cursors.entry(file.clone()).or_insert_with(|| {
                let metadata = std::fs::metadata(file).ok();
                let offset = metadata.as_ref().map(|m| m.len()).unwrap_or(0);
                FollowCursor {
                    offset,
                    dev: metadata.as_ref().map(MetadataExt::dev).unwrap_or(0),
                    ino: metadata.as_ref().map(MetadataExt::ino).unwrap_or(0),
                    tail: read_tail_bytes(file, offset, FOLLOW_TAIL_BYTES),
                    discard: false,
                }
            });
        }
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            std::thread::sleep(remaining.min(Duration::from_millis(50)));
            if let Ok(new_entries) = std::fs::read_dir(&dir) {
                let mut present: Vec<std::path::PathBuf> = new_entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| is_log_file(path))
                    .collect();
                present.sort();
                for path in present {
                    if !files.contains(&path) {
                        follow_cursors.insert(
                            path.clone(),
                            FollowCursor {
                                offset: 0,
                                dev: 0,
                                ino: 0,
                                tail: Vec::new(),
                                discard: false,
                            },
                        );
                        files.push(path);
                    }
                }
            }
            for file in &files {
                let Ok(metadata) = std::fs::metadata(file) else {
                    continue;
                };
                let len = metadata.len();
                let dev = metadata.dev();
                let ino = metadata.ino();
                let Some(cursor) = follow_cursors.get_mut(file) else {
                    continue;
                };
                // Inode novo, truncate/regrow ou prefixo alterado: reparse do 0.
                let identity_changed = cursor.dev != dev || cursor.ino != ino;
                let truncated_file = len < cursor.offset;
                let prefix_changed =
                    !identity_changed && !truncated_file && !follow_tail_matches(file, cursor);
                if identity_changed || truncated_file || prefix_changed {
                    cursor.offset = 0;
                    cursor.dev = dev;
                    cursor.ino = ino;
                    cursor.tail.clear();
                    cursor.discard = false;
                }
                cursor.dev = dev;
                cursor.ino = ino;
                if len <= cursor.offset {
                    continue;
                }
                let Ok(mut handle) = std::fs::File::open(file) else {
                    continue;
                };
                let offset = cursor.offset;
                if handle.seek(SeekFrom::Start(offset)).is_err() {
                    continue;
                }
                let want = (len - offset).min(MAX_LOG_SCAN_BYTES) as usize;
                let mut chunk = vec![0u8; want];
                let read = handle.read(&mut chunk).unwrap_or(0);
                if read == 0 {
                    continue;
                }
                let mut chunk = &chunk[..read];
                let mut consumed = 0u64;
                if cursor.discard {
                    match chunk.iter().position(|byte| *byte == b'\n') {
                        Some(position) => {
                            cursor.discard = false;
                            consumed = position as u64 + 1;
                            extend_follow_tail(&mut cursor.tail, &chunk[..consumed as usize]);
                            chunk = &chunk[consumed as usize..];
                        }
                        None => {
                            truncated = true;
                            cursor.offset = offset + read as u64;
                            extend_follow_tail(&mut cursor.tail, chunk);
                            continue;
                        }
                    }
                }
                if chunk.is_empty() {
                    cursor.offset = offset + consumed;
                    continue;
                }
                let complete = chunk
                    .iter()
                    .rposition(|byte| *byte == b'\n')
                    .map(|index| index + 1)
                    .unwrap_or(0);
                if complete == 0 {
                    // Linha sem newline maior que o teto de varredura: avança
                    // para não travar o offset e descarta até o next newline.
                    if read as u64 == MAX_LOG_SCAN_BYTES {
                        truncated = true;
                        cursor.discard = true;
                        cursor.offset = offset + consumed + read as u64;
                        extend_follow_tail(&mut cursor.tail, chunk);
                    }
                    continue;
                }
                for raw in chunk[..complete].split(|byte| *byte == b'\n') {
                    if raw.len() > MAX_LOG_LINE_BYTES {
                        truncated = true;
                        continue;
                    }
                    if let Ok(raw_text) = std::str::from_utf8(raw) {
                        parse_and_push(raw_text, &mut lines, &mut truncated, &mut used_bytes);
                    } else {
                        truncated = true;
                    }
                }
                cursor.offset = offset + consumed + complete as u64;
                extend_follow_tail(&mut cursor.tail, &chunk[..complete]);
            }
        }
    }
    (lines.into_iter().collect(), truncated)
}

fn doctor_checks(
    probe: &EngineProbe,
    runtime: &crate::agent::AgentRuntime,
    deep: bool,
    engine_socket: &str,
) -> (bool, Vec<Value>) {
    let paths = &runtime.paths;
    let mut checks = Vec::new();
    let control = &paths.control_socket;
    let control_ok = control.exists();
    checks.push(json!({
        "id": "daemon.socket",
        "status": if control_ok { "ok" } else { "warn" },
        "detail": control.to_string_lossy(),
        "remediation": if control_ok { "" } else { "Inicie o daemon (`podstackd`) e verifique PODSTACK_CONTROL_SOCKET." },
    }));
    let engine_detail = if probe.reachable {
        match &probe.version {
            Some(version) => format!("{engine_socket} (Podman {version})"),
            None => format!("{engine_socket} (alcançável)"),
        }
    } else {
        format!(
            "{engine_socket}: {}",
            probe.note.as_deref().unwrap_or("indisponível")
        )
    };
    checks.push(json!({
        "id": "engine.socket",
        "status": if probe.reachable { "ok" } else { "error" },
        "detail": engine_detail,
        "remediation": if probe.reachable { "" } else { "Inicie o Podman (`systemctl --user start podman.socket`) ou ajuste engine.socket." },
    }));
    let config_ok = podstack_core::settings::Settings::load(&paths.config_file).is_ok();
    checks.push(json!({
        "id": "config",
        "status": if config_ok { "ok" } else { "error" },
        "detail": paths.config_file.to_string_lossy(),
        "remediation": if config_ok { "" } else { "Corrija config.json ou rode `podstack config reset`." },
    }));
    if deep {
        let kvm = Path::new("/dev/kvm").exists();
        checks.push(json!({
            "id": "kvm",
            "status": if kvm { "ok" } else { "warn" },
            "detail": "/dev/kvm",
            "remediation": if kvm { "" } else { "Habilite a virtualização KVM para rodar machines." },
        }));
        let tokens_ok = std::fs::metadata(&paths.token_dir)
            .map(|meta| {
                use std::os::unix::fs::PermissionsExt;
                meta.permissions().mode() & 0o777 == 0o700
            })
            .unwrap_or(false);
        checks.push(json!({
            "id": "tokens.dir",
            "status": if tokens_ok { "ok" } else { "warn" },
            "detail": paths.token_dir.to_string_lossy(),
            "remediation": if tokens_ok { "" } else { "Rode `podstack agent install --client <id>` para recriar o diretório 0700." },
        }));
    }
    let ok = checks
        .iter()
        .all(|check| check.get("status").and_then(Value::as_str) != Some("error"));
    (ok, checks)
}

fn statvfs_json(path: &Path, kind: &str) -> Result<Value, String> {
    use std::ffi::CString;
    let text = path.to_string_lossy().into_owned();
    let c_path = CString::new(text.clone()).map_err(|_| format!("caminho inválido: {text}"))?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: c_path é NUL-terminado e st é válido.
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut st) };
    if rc != 0 {
        return Err(format!("{text}: {}", std::io::Error::last_os_error()));
    }
    let block = st.f_frsize.max(st.f_bsize) as u64;
    let total = (st.f_blocks as u64).saturating_mul(block);
    let free = (st.f_bfree as u64).saturating_mul(block);
    let available = (st.f_bavail as u64).saturating_mul(block);
    let used = total.saturating_sub(free);
    let used_percent = if total > 0 {
        ((used as f64 / total as f64) * 100.0 * 100.0).round() / 100.0
    } else {
        0.0
    };
    Ok(json!({
        "path": text,
        "kind": kind,
        "totalBytes": total,
        "freeBytes": free,
        "availableBytes": available,
        "usedPercent": used_percent,
    }))
}

fn emulation_json() -> Value {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    let mut handlers = Vec::new();
    let dir = Path::new("/proc/sys/fs/binfmt_misc");
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
            .filter(|name| name != "status" && name != "register")
            .collect();
        names.sort();
        for name in names {
            let Ok(contents) = std::fs::read_to_string(dir.join(&name)) else {
                continue;
            };
            let enabled = contents
                .lines()
                .next()
                .map(|l| l.trim() == "enabled")
                .unwrap_or(false);
            let interpreter = contents
                .lines()
                .find_map(|line| line.strip_prefix("interpreter "))
                .map(|value| value.trim().to_string())
                .unwrap_or_default();
            handlers.push(json!({
                "name": name,
                "interpreter": interpreter,
                "enabled": enabled,
            }));
        }
    }
    let foreign = handlers.iter().any(|handler| {
        handler
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    });
    json!({
        "hostArch": arch,
        "handlers": handlers,
        "foreignEmulation": foreign,
    })
}

/// Serviço `system.*`.
#[derive(Debug, Clone)]
pub struct BuiltinService {
    daemon_version: String,
    engine_socket: String,
    engine_mode: String,
    runtime: Option<RuntimeHandle>,
    capabilities: Vec<String>,
    probe_cache: Arc<Mutex<Option<(Instant, EngineProbe)>>>,
}

impl BuiltinService {
    pub fn new(engine_socket: impl Into<String>) -> Self {
        Self {
            daemon_version: env!("CARGO_PKG_VERSION").to_string(),
            engine_socket: engine_socket.into(),
            engine_mode: "rootless".to_string(),
            runtime: None,
            capabilities: METHODS.iter().map(|m| (*m).to_string()).collect(),
            probe_cache: Arc::new(Mutex::new(None)),
        }
    }

    /// Modo do engine reportado em `system.status`/`system.hello`.
    pub fn with_engine_mode(mut self, mode: impl Into<String>) -> Self {
        self.engine_mode = match mode.into().as_str() {
            "rootful" => "rootful".to_string(),
            _ => "rootless".to_string(),
        };
        self
    }

    /// Runtime de agente para derivar política efetiva e paths (doctor/report).
    pub fn with_runtime(mut self, runtime: RuntimeHandle) -> Self {
        self.runtime = Some(runtime);
        self
    }

    fn current_runtime(&self) -> Arc<crate::agent::AgentRuntime> {
        match &self.runtime {
            Some(handle) => crate::admin::current_runtime(handle),
            None => Arc::new(crate::agent::AgentRuntime::from_env()),
        }
    }

    fn agent_status_json(&self) -> Value {
        let policy = self.current_runtime().policy_json();
        json!({
            "policy": policy.get("mode").cloned().unwrap_or(json!("trusted")),
            "execEnabled": policy.get("execEnabled").cloned().unwrap_or(json!(true)),
            "filesEnabled": policy.get("filesEnabled").cloned().unwrap_or(json!(true)),
        })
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

    async fn system_engine_start(&self) -> Result<Value, RpcError> {
        if self.engine_mode == "rootful" {
            return Err(RpcError::with_data(
                codes::PODSTACK_UNSUPPORTED,
                "O engine rootful não é iniciado pelo daemon.",
                json!({"remediation": "Inicie o podman.socket do sistema manualmente (`sudo systemctl start podman.socket`)."}),
            ));
        }
        let output = tokio::task::spawn_blocking(|| {
            std::process::Command::new("systemctl")
                .args(["--user", "start", "podman.socket"])
                .output()
        })
        .await
        .map_err(|err| RpcError::internal(format!("falha ao executar systemctl: {err}")))?
        .map_err(|err| {
            RpcError::with_data(
                codes::PODSTACK_ENGINE_UNAVAILABLE,
                "Não foi possível executar `systemctl --user start podman.socket`.",
                json!({
                    "detail": redact_str(&err.to_string()),
                    "remediation": "Inicie o podman.socket manualmente no seu usuário.",
                    "retryable": true,
                }),
            )
        })?;
        if !output.status.success() {
            let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(RpcError::with_data(
                codes::PODSTACK_ENGINE_UNAVAILABLE,
                "Falha ao iniciar o podman.socket do usuário.",
                json!({
                    "detail": redact_str(&detail),
                    "remediation": "Verifique `systemctl --user status podman.socket`.",
                    "retryable": true,
                }),
            ));
        }
        if let Ok(mut guard) = self.probe_cache.lock() {
            *guard = None;
        }
        let probe = self.engine_probe().await;
        Ok(json!({
            "started": true,
            "socket": self.engine_socket,
            "reachable": probe.reachable,
            "version": probe.version,
        }))
    }

    async fn system_report(&self, params: &Value) -> Result<Value, RpcError> {
        let include_logs = params
            .get("includeLogs")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let runtime = self.current_runtime();
        let probe = self.engine_probe().await;
        let (ok, checks) = doctor_checks(&probe, &runtime, false, &self.engine_socket);
        let settings = match podstack_core::settings::Settings::load(&runtime.paths.config_file) {
            Ok(settings) => redact_json(&settings.to_json()),
            Err(err) => json!({"error": redact_str(&err.to_string())}),
        };
        let mut report = Map::new();
        report.insert("generatedAt".into(), json!(now_rfc3339()));
        report.insert("daemonVersion".into(), json!(self.daemon_version));
        report.insert("apiVersion".into(), json!(API_VERSION));
        report.insert(
            "platform".into(),
            json!({"os": std::env::consts::OS, "arch": std::env::consts::ARCH}),
        );
        report.insert(
            "engine".into(),
            json!({
                "mode": self.engine_mode,
                "socket": self.engine_socket,
                "reachable": probe.reachable,
                "version": probe.version,
                "apiVersion": probe.api_version,
                "note": probe.note,
            }),
        );
        report.insert("settings".into(), settings);
        report.insert("doctor".into(), json!({"ok": ok, "checks": checks}));
        report.insert("includeLogs".into(), json!(include_logs));
        if include_logs {
            let paths = runtime.paths.clone();
            let (logs, truncated) = tokio::task::spawn_blocking(move || {
                read_logs(&paths, &json!({"tail": 10000}), 10000)
            })
            .await
            .map_err(|err| RpcError::internal(format!("falha ao ler logs: {err}")))?;
            report.insert(
                "logs".into(),
                json!({"lines": logs, "truncated": truncated}),
            );
        }
        let contents = serde_json::to_string_pretty(&Value::Object(report))
            .map_err(|err| RpcError::internal(err.to_string()))?;
        let dir = runtime.paths.state_dir.join("reports");
        let path = dir.join(format!(
            "report-{}.json",
            chrono::Utc::now().format("%Y%m%dT%H%M%S%.3fZ")
        ));
        crate::admin::write_export_0600(&path, &contents)?;
        let bytes = contents.len();
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(contents.as_bytes());
        let mut sha256 = String::with_capacity(64);
        for byte in digest {
            sha256.push_str(&format!("{byte:02x}"));
        }
        Ok(json!({
            "path": path.to_string_lossy(),
            "bytes": bytes,
            "sha256": sha256,
        }))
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
                            "mode": self.engine_mode,
                        }
                    })))
                }
                "system.status" => {
                    let probe = self.engine_probe().await;
                    let mut engine = Map::new();
                    engine.insert("mode".to_string(), json!(self.engine_mode));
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
                        "agent": self.agent_status_json(),
                    })))
                }
                "system.capabilities" => Some(Ok(json!({
                    "apiVersion": API_VERSION,
                    "daemonVersion": self.daemon_version,
                    "methods": self.capabilities,
                }))),
                "system.doctor" => {
                    let deep = params.get("deep").and_then(Value::as_bool).unwrap_or(false);
                    let probe = self.engine_probe().await;
                    let runtime = self.current_runtime();
                    let (ok, checks) = doctor_checks(&probe, &runtime, deep, &self.engine_socket);
                    Some(Ok(json!({"ok": ok, "checks": checks})))
                }
                "system.report" => Some(self.system_report(&params).await),
                "system.disk" => {
                    let runtime = self.current_runtime();
                    let paths = &runtime.paths;
                    let threshold = 90.0f64;
                    let mut filesystems = Vec::new();
                    let mut errors = Vec::new();
                    let targets = [
                        (Path::new("/"), "root"),
                        (paths.state_dir.as_path(), "state"),
                        (paths.data_dir.as_path(), "data"),
                    ];
                    for (path, kind) in targets {
                        if !path.exists() {
                            let _ = std::fs::create_dir_all(path);
                        }
                        match statvfs_json(path, kind) {
                            Ok(value) => filesystems.push(value),
                            Err(err) => errors.push(json!(redact_str(&err))),
                        }
                    }
                    let low = filesystems.iter().any(|fs| {
                        fs.get("usedPercent")
                            .and_then(Value::as_f64)
                            .map(|used| used >= threshold)
                            .unwrap_or(false)
                    });
                    Some(Ok(json!({
                        "checkedAt": now_rfc3339(),
                        "thresholdPercent": threshold,
                        "low": low,
                        "filesystems": filesystems,
                        "errors": errors,
                    })))
                }
                "system.emulation" => Some(Ok(emulation_json())),
                "system.logs" => {
                    let runtime = self.current_runtime();
                    let paths = runtime.paths.clone();
                    let params = params.clone();
                    let result =
                        match tokio::task::spawn_blocking(move || read_logs(&paths, &params, 500))
                            .await
                        {
                            Ok((lines, truncated)) => Ok(json!({
                                "lines": lines,
                                "truncated": truncated,
                                "count": lines.len(),
                            })),
                            Err(err) => {
                                Err(RpcError::internal(format!("falha ao ler logs: {err}")))
                            }
                        };
                    Some(result)
                }
                "system.engineStart" => Some(self.system_engine_start().await),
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

    fn temp_service() -> (tempfile::TempDir, BuiltinService) {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir
            .path()
            .join("podman.sock")
            .to_string_lossy()
            .into_owned();
        temp_service_in(dir, socket)
    }

    fn temp_service_with_socket(socket: &str) -> (tempfile::TempDir, BuiltinService) {
        let dir = tempfile::tempdir().expect("tempdir");
        temp_service_in(dir, socket.to_string())
    }

    fn temp_service_in(
        dir: tempfile::TempDir,
        engine_socket: String,
    ) -> (tempfile::TempDir, BuiltinService) {
        let mut paths = Paths::from_env();
        paths.runtime_dir = dir.path().join("runtime");
        paths.control_socket = paths.runtime_dir.join("control.sock");
        paths.agent_socket = paths.runtime_dir.join("agent.sock");
        paths.data_dir = dir.path().join("data");
        paths.config_file = dir.path().join("config.json");
        paths.state_dir = dir.path().join("state");
        paths.audit_dir = paths.state_dir.join("agent");
        paths.token_dir = paths.data_dir.join("agent").join("tokens");
        paths.podman_socket = dir.path().join("podman.sock");
        std::fs::create_dir_all(&paths.runtime_dir).expect("runtime");
        std::fs::create_dir_all(&paths.audit_dir).expect("audit");
        std::fs::create_dir_all(&paths.token_dir).expect("tokens");
        let settings = podstack_core::settings::Settings::defaults_for(&paths);
        settings.save(&paths.config_file).expect("config");
        let runtime = crate::agent::AgentRuntime::for_paths(paths);
        let handle = crate::admin::runtime_handle(runtime);
        let service = BuiltinService::new(engine_socket).with_runtime(handle);
        (dir, service)
    }

    async fn call_method(service: &BuiltinService, method: &str, params: Value) -> Value {
        let ctx = CallContext::default();
        service
            .handle(method, params, &ctx)
            .await
            .expect("handle Some")
            .unwrap_or_else(|err| panic!("{method} falhou: {err:?}"))
    }

    #[tokio::test]
    async fn doctor_report_disk_emulation_and_logs_are_real_and_redacted() {
        let (dir, service) = temp_service();
        let doctor = call_method(&service, "system.doctor", json!({"deep": true})).await;
        assert_eq!(doctor["ok"], json!(false));
        let checks = doctor["checks"].as_array().expect("checks");
        let ids: Vec<&str> = checks
            .iter()
            .filter_map(|c| c.get("id").and_then(Value::as_str))
            .collect();
        assert!(ids.contains(&"daemon.socket"));
        assert!(ids.contains(&"engine.socket"));
        assert!(ids.contains(&"config"));
        assert!(ids.contains(&"kvm"));
        assert!(ids.contains(&"tokens.dir"));
        let engine = checks
            .iter()
            .find(|c| c["id"] == json!("engine.socket"))
            .unwrap();
        assert_eq!(engine["status"], json!("error"));
        assert!(engine["remediation"]
            .as_str()
            .unwrap()
            .contains("podman.socket"));

        let report = call_method(&service, "system.report", json!({"includeLogs": true})).await;
        let report_path = report["path"].as_str().expect("path");
        assert!(report_path.starts_with(
            &dir.path()
                .join("state")
                .join("reports")
                .to_string_lossy()
                .into_owned()
        ));
        let metadata = std::fs::metadata(report_path).expect("report meta");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        let contents = std::fs::read_to_string(report_path).expect("report");
        assert_eq!(report["bytes"], json!(contents.len()));
        assert_eq!(report["sha256"].as_str().unwrap().len(), 64);
        let parsed: Value = serde_json::from_str(&contents).expect("report json");
        assert_eq!(parsed["daemonVersion"], json!(env!("CARGO_PKG_VERSION")));
        assert!(parsed["settings"].get("agent.policy").is_some());
        assert!(parsed["doctor"]["checks"].is_array());
        assert!(parsed["logs"]["lines"].is_array());
        assert!(!contents.contains("tok_test_secret"));

        let disk = call_method(&service, "system.disk", json!({})).await;
        assert!(disk["checkedAt"].is_string());
        assert!(disk["thresholdPercent"].as_f64().is_some());
        assert!(disk["low"].is_boolean());
        assert!(!disk["filesystems"].as_array().unwrap().is_empty());
        assert!(disk["errors"].is_array());

        let emu = call_method(&service, "system.emulation", json!({})).await;
        assert!(!emu["hostArch"].as_str().unwrap().is_empty());
        assert!(emu["handlers"].is_array());
        assert!(emu["foreignEmulation"].is_boolean());

        // Logs: filtro por nível/componente, tail e redaction.
        let logs_dir = dir.path().join("state").join("logs");
        std::fs::create_dir_all(&logs_dir).expect("logs dir");
        std::fs::write(
            logs_dir.join("daemon.log"),
            concat!(
                "{\"ts\":\"2026-12-25T10:00:00Z\",\"level\":\"info\",\"component\":\"rpc\",\"message\":\"ok info\"}\n",
                "{\"ts\":\"2026-12-25T10:01:00Z\",\"level\":\"warn\",\"component\":\"api\",\"message\":\"Authorization: Bearer super-secret-token\"}\n",
                "{\"ts\":\"2026-12-25T10:02:00Z\",\"level\":\"warn\",\"component\":\"api\",\"message\":\"segunda\"}\n",
            ),
        )
        .expect("log file");
        let logs = call_method(
            &service,
            "system.logs",
            json!({"level": "warn", "component": "api", "tail": 5}),
        )
        .await;
        let lines = logs["lines"].as_array().expect("lines");
        assert_eq!(lines.len(), 2);
        let joined = lines
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("segunda"));
        assert!(!joined.contains("super-secret-token"));
        assert_eq!(logs["truncated"], json!(false));
        let tailed = call_method(&service, "system.logs", json!({"tail": 1})).await;
        assert_eq!(tailed["lines"].as_array().unwrap().len(), 1);
        assert_eq!(tailed["truncated"], json!(true));

        // follow limitado captura linhas anexadas durante a janela.
        let follow_log = logs_dir.join("follow.log");
        std::fs::write(&follow_log, "follow-inicial\n").unwrap();
        let writer_path = follow_log.clone();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(80));
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(&writer_path)
                .unwrap();
            use std::io::Write;
            file.write_all(b"follow-novo\n").unwrap();
        });
        let followed = call_method(
            &service,
            "system.logs",
            json!({"tail": 10, "follow": true, "followSeconds": 0.35}),
        )
        .await;
        writer.join().unwrap();
        let joined_follow = followed["lines"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined_follow.contains("follow-inicial"), "{joined_follow}");
        assert!(joined_follow.contains("follow-novo"), "{joined_follow}");
    }

    #[tokio::test]
    async fn doctor_reports_configured_engine_socket() {
        let (_dir, service) = temp_service_with_socket("/run/podman/podman.sock");
        let doctor = call_method(&service, "system.doctor", json!({})).await;
        let engine = doctor["checks"]
            .as_array()
            .expect("checks")
            .iter()
            .find(|c| c["id"] == json!("engine.socket"))
            .expect("engine.socket check");
        let detail = engine["detail"].as_str().unwrap_or_default();
        assert!(
            detail.starts_with("/run/podman/podman.sock"),
            "detail={detail}"
        );
    }

    #[tokio::test]
    async fn logs_large_file_reads_bounded_tail() {
        use std::io::Write;
        let (dir, service) = temp_service();
        let logs_dir = dir.path().join("state").join("logs");
        std::fs::create_dir_all(&logs_dir).expect("logs dir");
        let log_path = logs_dir.join("daemon.log");
        let file = std::fs::File::create(&log_path).expect("log file");
        let mut writer = std::io::BufWriter::new(file);
        let line_count = 120_000usize;
        for index in 0..line_count {
            writeln!(
                writer,
                "{{\"level\":\"info\",\"component\":\"api\",\"message\":\"linha {index} padding padding padding padding padding\"}}"
            )
            .expect("write log");
        }
        writer.flush().expect("flush log");
        assert!(std::fs::metadata(&log_path).unwrap().len() > 8 * 1024 * 1024);
        let logs = call_method(&service, "system.logs", json!({"tail": 3})).await;
        let lines = logs["lines"].as_array().expect("lines");
        assert_eq!(lines.len(), 3);
        assert!(lines[2]
            .as_str()
            .unwrap()
            .contains(&format!("linha {}", line_count - 1)));
        assert!(lines[0]
            .as_str()
            .unwrap()
            .contains(&format!("linha {}", line_count - 3)));
        assert_eq!(logs["truncated"], json!(true));
    }

    #[tokio::test]
    async fn logs_and_report_are_bounded_below_frame_limit() {
        use std::io::Write;
        let (dir, service) = temp_service();
        let logs_dir = dir.path().join("state").join("logs");
        std::fs::create_dir_all(&logs_dir).expect("logs dir");
        let log_path = logs_dir.join("huge.log");
        let file = std::fs::File::create(&log_path).expect("log file");
        let mut writer = std::io::BufWriter::new(file);
        let line = "\"".repeat(64 * 1024);
        for _ in 0..100 {
            writeln!(writer, "{line}").expect("write log");
        }
        writer.flush().expect("flush log");
        assert!(std::fs::metadata(&log_path).unwrap().len() > 6 * 1024 * 1024);
        assert!(
            std::fs::metadata(&log_path).unwrap().len() < MAX_LOG_SCAN_BYTES,
            "fixture deve caber no scan para exercitar o cap total"
        );

        let logs = call_method(&service, "system.logs", json!({"tail": 500})).await;
        assert_eq!(logs["truncated"], json!(true));
        let lines = logs["lines"].as_array().expect("lines");
        assert!(!lines.is_empty());
        let serialized = serde_json::to_vec(&logs).expect("serialize logs");
        assert!(
            serialized.len() <= podstack_protocol::MAX_FRAME_BYTES,
            "resposta system.logs excedeu frame: {} bytes",
            serialized.len()
        );

        let report = call_method(&service, "system.report", json!({"includeLogs": true})).await;
        let report_path = report["path"].as_str().expect("report path");
        let contents = std::fs::read(report_path).expect("read report");
        assert!(
            contents.len() <= podstack_protocol::MAX_FRAME_BYTES,
            "report com logs excedeu frame: {} bytes",
            contents.len()
        );
        let parsed: Value = serde_json::from_slice(&contents).expect("report json");
        assert_eq!(parsed["logs"]["truncated"], json!(true));
        assert!(!parsed["logs"]["lines"]
            .as_array()
            .expect("report lines")
            .is_empty());
    }

    #[tokio::test]
    async fn engine_start_rejects_rootful_with_remediation() {
        let service = BuiltinService::new("").with_engine_mode("rootful");
        let ctx = CallContext::default();
        let err = service
            .handle("system.engineStart", json!({}), &ctx)
            .await
            .expect("Some")
            .expect_err("rootful recusado");
        assert_eq!(err.code, codes::PODSTACK_UNSUPPORTED);
        assert!(err
            .data
            .as_ref()
            .and_then(|d| d.get("remediation"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .contains("systemctl"));
    }

    #[tokio::test]
    async fn follow_rereads_after_truncate_and_regrow_past_old_offset() {
        let (dir, service) = temp_service();
        let logs_dir = dir.path().join("state").join("logs");
        std::fs::create_dir_all(&logs_dir).expect("logs dir");
        let path = logs_dir.join("regrow.log");
        std::fs::write(&path, "old-line\n").expect("initial");
        let worker_path = path.clone();
        let worker = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(80));
            std::fs::write(&worker_path, "new-1\nnew-2\nnew-3\n").unwrap();
        });
        let followed = call_method(
            &service,
            "system.logs",
            json!({"tail": 20, "follow": true, "followSeconds": 0.4}),
        )
        .await;
        worker.join().unwrap();
        let joined = followed["lines"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("new-1"), "prefixo novo pulado: {joined}");
        assert!(joined.contains("new-2"), "{joined}");
        assert!(joined.contains("new-3"), "{joined}");
    }

    #[tokio::test]
    async fn follow_skips_giant_unterminated_line_and_reads_next() {
        let (dir, service) = temp_service();
        let logs_dir = dir.path().join("state").join("logs");
        std::fs::create_dir_all(&logs_dir).expect("logs dir");
        let path = logs_dir.join("giant.log");
        std::fs::write(&path, "").expect("initial");
        let worker_path = path.clone();
        let worker = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(&worker_path)
                .unwrap();
            use std::io::Write;
            let giant = vec![b'x'; MAX_LOG_SCAN_BYTES as usize + 1024];
            file.write_all(&giant).unwrap();
            file.write_all(b"\nafter-giant\n").unwrap();
            file.flush().unwrap();
        });
        let followed = call_method(
            &service,
            "system.logs",
            json!({"tail": 20, "follow": true, "followSeconds": 0.45}),
        )
        .await;
        worker.join().unwrap();
        let joined = followed["lines"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("after-giant"), "{joined}");
        assert_eq!(followed["truncated"], json!(true));
    }
}
