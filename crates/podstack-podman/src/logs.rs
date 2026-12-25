// SPDX-License-Identifier: GPL-3.0-or-later
//! Logs (demux do framing Docker de 8 bytes), stats por polling e utilitários
//! de coleta limitada usados pelos streams síncronos.

use crate::util::{enc, param_bool, param_f64, param_i64, param_str, require_id, HandlerResult};
use crate::Inner;
use podstack_core::redact_str;
use reqwest::Method;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const MAX_MAX_LINES: usize = 10_000;
pub const MAX_LINE_BYTES: usize = 64 * 1024;
pub const MAX_FOLLOW_SECONDS: f64 = 10.0;
/// Teto de bytes coletados por stream/resposta, contando o tamanho **já
/// escapado para JSON** de cada linha (aspas/controle/UTF-8). Deixa margem
/// para o frame NDJSON de 8 MiB (overhead de campos/objetos auxiliares).
pub const MAX_COLLECTED_BYTES: usize = 4 * 1024 * 1024;
/// Teto total de bytes lidos de um stream por chamada (inclui linhas
/// descartadas), evitando CPU/IO ilimitados em produtores abusivos.
const MAX_STREAM_READ_BYTES: usize = MAX_COLLECTED_BYTES + 2 * 1024 * 1024;

/// Linha de log já demultiplexada.
#[derive(Debug, Clone)]
pub struct LogLine {
    pub stream: &'static str,
    pub ts: Option<String>,
    pub line: String,
}

impl LogLine {
    pub fn to_json(&self) -> Value {
        json!({
            "stream": self.stream,
            "ts": self.ts,
            "line": self.line,
        })
    }
}

pub struct LogCollection {
    pub lines: Vec<LogLine>,
    pub dropped: u64,
    pub truncated: bool,
}

fn looks_like_timestamp(token: &str) -> bool {
    token.len() >= 20
        && token.as_bytes().get(4) == Some(&b'-')
        && token.as_bytes().get(7) == Some(&b'-')
        && token.as_bytes().get(10) == Some(&b'T')
}

fn sanitize_line(raw: &[u8], max_chars: usize) -> (String, bool) {
    let text = String::from_utf8_lossy(raw);
    let text = text.trim_end_matches('\r');
    if text.chars().count() > max_chars {
        (text.chars().take(max_chars).collect(), true)
    } else {
        (text.to_string(), false)
    }
}

/// Bytes que a string ocupa serializada como JSON (inclui aspas/escapes).
fn json_string_bytes(text: &str) -> usize {
    serde_json::to_vec(text)
        .map(|bytes| bytes.len())
        .unwrap_or(text.len())
}

struct LineSink {
    lines: Vec<LogLine>,
    dropped: u64,
    truncated: bool,
    max_lines: usize,
    max_chars: usize,
    used_bytes: usize,
    max_total_bytes: usize,
}

impl LineSink {
    fn push(&mut self, stream: &'static str, raw: &[u8], timestamps: bool) {
        let (text, line_truncated) = sanitize_line(raw, self.max_chars);
        if line_truncated {
            self.truncated = true;
        }
        let (ts, content) = if timestamps {
            match text.split_once(' ') {
                Some((first, rest)) if looks_like_timestamp(first) => {
                    (Some(first.to_string()), rest.to_string())
                }
                _ => (None, text),
            }
        } else {
            (None, text)
        };
        if self.lines.len() >= self.max_lines {
            self.dropped += 1;
            self.truncated = true;
            return;
        }
        let cost = json_string_bytes(&content)
            + ts.as_ref()
                .map(|value| json_string_bytes(value))
                .unwrap_or(0);
        if self.used_bytes.saturating_add(cost) > self.max_total_bytes {
            self.dropped += 1;
            self.truncated = true;
            return;
        }
        self.used_bytes += cost;
        self.lines.push(LogLine {
            stream,
            ts,
            line: content,
        });
    }
}

struct Demux {
    buffer: Vec<u8>,
    multipart: Option<bool>,
    stream_buffers: [Vec<u8>; 2],
    stream_discard: [bool; 2],
    /// Quantos bytes de `stream_buffers[i]` já foram varridos atrás de `\n`.
    stream_scan: [usize; 2],
}

impl Demux {
    fn new() -> Self {
        Self {
            buffer: Vec::new(),
            multipart: None,
            stream_buffers: [Vec::new(), Vec::new()],
            stream_discard: [false, false],
            stream_scan: [0, 0],
        }
    }

    fn process_payload(
        &mut self,
        stream_index: usize,
        mut payload: &[u8],
        sink: &mut LineSink,
        timestamps: bool,
    ) {
        let stream = if stream_index == 0 {
            "stdout"
        } else {
            "stderr"
        };
        if self.stream_discard[stream_index] {
            match payload.iter().position(|byte| *byte == b'\n') {
                Some(position) => {
                    self.stream_discard[stream_index] = false;
                    payload = &payload[position + 1..];
                    if payload.is_empty() {
                        return;
                    }
                }
                None => return,
            }
        }
        let previous_scan = self.stream_scan[stream_index];
        let (new_scan, overflow) = {
            let buffer = &mut self.stream_buffers[stream_index];
            buffer.extend_from_slice(payload);
            // Varre só a partir do último ponto sem newline e remove o
            // prefixo consumido de uma vez: evita varrer/drenar O(n²) em
            // frames com muitas linhas ou linhas partidas em muitos frames.
            let mut line_start = 0usize;
            let mut search_from = previous_scan.min(buffer.len());
            while let Some(relative) = buffer[search_from..].iter().position(|byte| *byte == b'\n')
            {
                let newline = search_from + relative;
                sink.push(stream, &buffer[line_start..newline], timestamps);
                line_start = newline + 1;
                search_from = line_start;
            }
            if line_start > 0 {
                buffer.drain(..line_start);
            }
            let scan = if line_start > 0 {
                buffer.len()
            } else {
                search_from
            };
            let overflow = buffer.len() > MAX_LINE_BYTES;
            if overflow {
                // Linha sem newline maior que o teto: descarta até o próximo
                // newline sem crescer `stream_buffers`.
                buffer.clear();
            }
            (if overflow { 0 } else { scan }, overflow)
        };
        self.stream_scan[stream_index] = new_scan;
        if overflow {
            self.stream_discard[stream_index] = true;
            sink.dropped += 1;
            sink.truncated = true;
        }
    }

    fn feed(&mut self, data: &[u8], sink: &mut LineSink, timestamps: bool) {
        self.buffer.extend_from_slice(data);
        if self.buffer.len() > 16 * 1024 * 1024 {
            // Proteção contra framing inválido: trata o restante como texto cru.
            let raw = std::mem::take(&mut self.buffer);
            self.process_raw(&raw, sink, timestamps);
            return;
        }
        if self.multipart.is_none() && self.buffer.len() >= 8 {
            let stream_type = self.buffer[0];
            let padding_zero = self.buffer[1] == 0 && self.buffer[2] == 0 && self.buffer[3] == 0;
            let length = u32::from_be_bytes([
                self.buffer[4],
                self.buffer[5],
                self.buffer[6],
                self.buffer[7],
            ]);
            let valid = stream_type <= 2 && padding_zero && length <= 16 * 1024 * 1024;
            self.multipart = Some(valid);
        }
        if self.multipart == Some(false) {
            let raw = std::mem::take(&mut self.buffer);
            self.process_raw(&raw, sink, timestamps);
            return;
        }
        if self.multipart != Some(true) {
            return;
        }
        let framed = std::mem::take(&mut self.buffer);
        let mut consumed = 0usize;
        loop {
            let rest = &framed[consumed..];
            if rest.len() < 8 {
                break;
            }
            let stream_type = rest[0];
            let length = u32::from_be_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize;
            if length > 16 * 1024 * 1024 {
                let raw = rest.to_vec();
                self.multipart = Some(false);
                self.process_raw(&raw, sink, timestamps);
                consumed = framed.len();
                break;
            }
            if rest.len() < 8 + length {
                break;
            }
            let payload = &rest[8..8 + length];
            let stream_index = if stream_type == 2 { 1 } else { 0 };
            self.process_payload(stream_index, payload, sink, timestamps);
            consumed += 8 + length;
        }
        if consumed < framed.len() {
            self.buffer.extend_from_slice(&framed[consumed..]);
        }
    }

    fn process_raw(&mut self, raw: &[u8], sink: &mut LineSink, timestamps: bool) {
        // Em modo TTY/cru tudo vai para stdout; mantém o buffer de linha.
        self.process_payload(0, raw, sink, timestamps);
    }

    fn flush(&mut self, sink: &mut LineSink, timestamps: bool) {
        for (index, stream) in ["stdout", "stderr"].iter().enumerate() {
            if self.stream_discard[index] {
                self.stream_buffers[index].clear();
                self.stream_discard[index] = false;
                self.stream_scan[index] = 0;
                sink.truncated = true;
            } else if !self.stream_buffers[index].is_empty() {
                let raw = std::mem::take(&mut self.stream_buffers[index]);
                self.stream_scan[index] = 0;
                sink.push(stream, &raw, timestamps);
            }
        }
        if self.multipart != Some(true) && !self.buffer.is_empty() {
            let raw = std::mem::take(&mut self.buffer);
            self.process_payload(0, &raw, sink, timestamps);
        }
    }
}

/// Coleta logs de um container (usado por `containers.logs.subscribe` e Compose).
/// Assinatura espelha os parâmetros RPC de `containers.logs`.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn collect_logs(
    inner: &Arc<Inner>,
    id: &str,
    tail: i64,
    follow: bool,
    window: f64,
    max_lines: usize,
    timestamps: bool,
    since: Option<&str>,
) -> HandlerResult<LogCollection> {
    let tail_storage = tail.to_string();
    let mut query: Vec<(&str, &str)> = vec![
        ("follow", if follow { "true" } else { "false" }),
        ("stdout", "true"),
        ("stderr", "true"),
        ("tail", tail_storage.as_str()),
        ("timestamps", if timestamps { "true" } else { "false" }),
    ];
    if let Some(since) = since {
        if !since.is_empty() {
            query.push(("since", since));
        }
    }
    let timeout = if follow {
        Duration::from_secs_f64(window + 5.0)
    } else {
        Duration::from_secs(30)
    };
    let response = inner
        .client
        .stream(
            Method::GET,
            &format!("/containers/{}/logs", enc(id)),
            &query,
            None,
            timeout,
        )
        .await?;
    read_log_stream(response, follow, window, max_lines, timestamps).await
}

/// `containers.logs.subscribe` no modelo requisição/resposta: coleta limitada
/// por `followSeconds` (≤10), `maxLines` e `tail`.
pub async fn logs_subscribe(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let tail = param_i64(params, &["tail"])
        .unwrap_or(200)
        .clamp(0, 100_000);
    let follow_param = param_bool(params, &["follow"]);
    let follow_seconds_raw = param_f64(
        params,
        &[
            "followSeconds",
            "follow_seconds",
            "forSeconds",
            "durationSeconds",
        ],
    );
    let window = follow_seconds_raw
        .unwrap_or(1.0)
        .clamp(0.0, MAX_FOLLOW_SECONDS);
    let follow_requested = follow_param.unwrap_or(false) || follow_seconds_raw.is_some();
    let follow = follow_requested && window > 0.0;
    let max_lines = param_i64(params, &["maxLines", "max_lines", "lines", "limit"])
        .unwrap_or(1000)
        .clamp(1, MAX_MAX_LINES as i64) as usize;
    let timestamps = param_bool(params, &["timestamps"]).unwrap_or(true);
    let since = param_str(params, &["since"]);

    let collection = collect_logs(
        inner,
        &id,
        tail,
        follow,
        window,
        max_lines,
        timestamps,
        since.as_deref(),
    )
    .await?;
    let subscription_id = inner.next_subscription_id("logs");
    let lines: Vec<Value> = collection.lines.iter().map(LogLine::to_json).collect();
    Ok(json!({
        "subscriptionId": subscription_id,
        "id": id,
        "lines": lines,
        "events": [],
        "dropped": collection.dropped,
        "truncated": collection.truncated,
        "follow": follow,
    }))
}

async fn read_log_stream(
    mut response: reqwest::Response,
    follow: bool,
    window: f64,
    max_lines: usize,
    timestamps: bool,
) -> HandlerResult<LogCollection> {
    let mut sink = LineSink {
        lines: Vec::new(),
        dropped: 0,
        truncated: false,
        max_lines,
        max_chars: MAX_LINE_BYTES,
        used_bytes: 0,
        max_total_bytes: MAX_COLLECTED_BYTES,
    };
    let mut demux = Demux::new();
    let mut read_bytes = 0usize;
    let deadline = Instant::now() + Duration::from_secs_f64(window.max(0.0));
    loop {
        let wait = if follow {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            remaining.min(Duration::from_millis(500))
        } else {
            Duration::from_secs(30)
        };
        match tokio::time::timeout(wait, response.chunk()).await {
            Err(_) => {
                if follow {
                    if Instant::now() >= deadline {
                        break;
                    }
                    continue;
                }
                return Err(crate::util::timeout_error(
                    "Tempo limite ao ler os logs do container.",
                    None,
                ));
            }
            Ok(Ok(Some(chunk))) => {
                read_bytes = read_bytes.saturating_add(chunk.len());
                if read_bytes > MAX_STREAM_READ_BYTES {
                    sink.truncated = true;
                    break;
                }
                demux.feed(&chunk, &mut sink, timestamps);
            }
            Ok(Ok(None)) => break,
            Ok(Err(err)) => {
                return Err(crate::util::internal_error(
                    "Falha ao ler os logs do container.",
                    Some(redact_str(&err.to_string())),
                ))
            }
        }
    }
    demux.flush(&mut sink, timestamps);
    Ok(LogCollection {
        lines: sink.lines,
        dropped: sink.dropped,
        truncated: sink.truncated,
    })
}

/// `containers.stats.subscribe`: coleta N amostras (default 1) via
/// `GET /containers/stats?stream=false&containers=id`.
pub async fn stats_subscribe(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let interval = param_i64(params, &["intervalSeconds", "interval_seconds", "interval"])
        .unwrap_or(1)
        .clamp(1, 60);
    let follow_seconds = param_f64(
        params,
        &[
            "followSeconds",
            "follow_seconds",
            "forSeconds",
            "durationSeconds",
        ],
    );
    let samples_param = param_i64(params, &["samples", "count", "maxSamples", "max_samples"]);
    let samples = match samples_param {
        Some(value) => value.clamp(1, 60),
        None => match follow_seconds {
            Some(seconds) => {
                ((seconds.clamp(0.0, 60.0) / interval as f64).ceil() as i64).clamp(1, 60)
            }
            None => 1,
        },
    };
    let mut samples_out = Vec::new();
    for index in 0..samples {
        let value = inner
            .client
            .get_json(
                "/containers/stats",
                &[("stream", "false"), ("containers", id.as_str())],
            )
            .await?;
        samples_out.push(value);
        if index + 1 < samples {
            tokio::time::sleep(Duration::from_secs(interval as u64)).await;
        }
    }
    let subscription_id = inner.next_subscription_id("stats");
    Ok(json!({
        "subscriptionId": subscription_id,
        "id": id,
        "samples": samples_out,
        "samplesCount": samples_out.len(),
        "dropped": 0,
        "truncated": false,
    }))
}

/// Streams são coletados dentro da própria requisição; unsubscribe é
/// idempotente e informa que não há assinatura persistente.
pub async fn unsubscribe(_inner: &Arc<Inner>, params: &Value, _kind: &str) -> HandlerResult<Value> {
    let subscription_id =
        param_str(params, &["subscriptionId", "subscription_id", "id"]).unwrap_or_default();
    Ok(json!({
        "subscriptionId": subscription_id,
        "cancelled": false,
        "note": "streams são coletados de forma síncrona/limitada; não há assinatura persistente",
    }))
}

/// Linhas JSON-lines coletadas de um stream de progresso (pull/push/build).
pub struct CollectedJsonStream {
    pub lines: Vec<String>,
    pub events: Vec<Value>,
    pub dropped: u64,
    pub truncated: bool,
    pub stream_error: Option<String>,
}

pub async fn collect_json_lines(
    mut response: reqwest::Response,
    max_lines: usize,
    max_line_chars: usize,
    timeout: Duration,
) -> HandlerResult<CollectedJsonStream> {
    let mut lines = Vec::new();
    let mut events = Vec::new();
    let mut dropped = 0u64;
    let mut truncated = false;
    let mut used_bytes = 0usize;
    let mut stream_error: Option<String> = None;
    let mut buffer: Vec<u8> = Vec::new();
    let deadline = Instant::now() + timeout;

    let mut process_line = |raw: &[u8],
                            lines: &mut Vec<String>,
                            events: &mut Vec<Value>,
                            dropped: &mut u64,
                            truncated: &mut bool,
                            used_bytes: &mut usize| {
        let text = String::from_utf8_lossy(raw);
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        let mut text = text;
        if text.chars().count() > max_line_chars {
            text = text.chars().take(max_line_chars).collect();
            *truncated = true;
        }
        let parsed = serde_json::from_str::<Value>(&text).ok();
        if let Some(Value::Object(object)) = &parsed {
            if let Some(error) = object.get("error").and_then(|v| v.as_str()) {
                if !error.trim().is_empty() {
                    stream_error = Some(redact_str(error.trim()));
                }
            }
            if let Some(detail) = object.get("errorDetail").and_then(|v| v.as_object()) {
                if let Some(message) = detail.get("message").and_then(|v| v.as_str()) {
                    if !message.trim().is_empty() {
                        stream_error = Some(redact_str(message.trim()));
                    }
                }
            }
        }
        let line_cost = serde_json::to_vec(&text)
            .map(|b| b.len())
            .unwrap_or(text.len());
        let event_cost = match &parsed {
            Some(Value::Object(_)) => serde_json::to_vec(parsed.as_ref().unwrap())
                .map(|b| b.len())
                .unwrap_or(0),
            _ => 0,
        };
        if used_bytes
            .saturating_add(line_cost)
            .saturating_add(event_cost)
            > MAX_COLLECTED_BYTES
        {
            *dropped += 1;
            *truncated = true;
            return;
        }
        if lines.len() >= max_lines {
            *dropped += 1;
            *truncated = true;
        } else {
            lines.push(text.clone());
        }
        if let Some(parsed) = parsed {
            if matches!(parsed, Value::Object(_)) && events.len() < max_lines {
                *used_bytes = used_bytes.saturating_add(line_cost + event_cost);
                events.push(parsed);
            } else {
                *used_bytes = used_bytes.saturating_add(line_cost);
            }
        } else {
            *used_bytes = used_bytes.saturating_add(line_cost);
        }
    };

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            truncated = true;
            break;
        }
        match tokio::time::timeout(remaining, response.chunk()).await {
            Err(_) => {
                truncated = true;
                break;
            }
            Ok(Ok(Some(chunk))) => {
                buffer.extend_from_slice(&chunk);
                if buffer.len() > 32 * 1024 * 1024 {
                    truncated = true;
                    buffer.clear();
                }
                while let Some(position) = buffer.iter().position(|byte| *byte == b'\n') {
                    let line: Vec<u8> = buffer.drain(..=position).collect();
                    process_line(
                        &line[..line.len() - 1],
                        &mut lines,
                        &mut events,
                        &mut dropped,
                        &mut truncated,
                        &mut used_bytes,
                    );
                }
            }
            Ok(Ok(None)) => break,
            Ok(Err(err)) => {
                return Err(crate::util::internal_error(
                    "Falha ao ler o stream do engine.",
                    Some(redact_str(&err.to_string())),
                ))
            }
        }
    }
    if !buffer.is_empty() {
        process_line(
            &buffer,
            &mut lines,
            &mut events,
            &mut dropped,
            &mut truncated,
            &mut used_bytes,
        );
    }
    Ok(CollectedJsonStream {
        lines,
        events,
        dropped,
        truncated,
        stream_error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sink(max_lines: usize, max_chars: usize, max_total_bytes: usize) -> LineSink {
        LineSink {
            lines: Vec::new(),
            dropped: 0,
            truncated: false,
            max_lines,
            max_chars,
            used_bytes: 0,
            max_total_bytes,
        }
    }

    #[test]
    fn line_sink_caps_total_bytes_and_keeps_valid_utf8() {
        let mut s = sink(100, 1024, 64);
        for i in 0..10 {
            s.push("stdout", format!("linha-{i}-çãõ").as_bytes(), false);
        }
        assert!(s.truncated);
        assert!(s.dropped > 0);
        assert!(s.used_bytes <= 64);
        assert!(s
            .lines
            .iter()
            .all(|line| std::str::from_utf8(line.line.as_bytes()).is_ok()));
        assert!(s.lines.iter().any(|line| line.line.contains("çãõ")));
    }

    #[test]
    fn line_sink_truncates_oversized_line_on_char_boundary() {
        let mut s = sink(10, 5, 4096);
        s.push("stderr", "áááááá".as_bytes(), false);
        assert!(s.truncated);
        let line = &s.lines[0].line;
        assert_eq!(line.chars().count(), 5);
        assert!(std::str::from_utf8(line.as_bytes()).is_ok());
    }

    #[test]
    fn giant_unterminated_line_is_bounded_and_recovered_on_newline() {
        let mut demux = Demux::new();
        let mut s = sink(10, MAX_LINE_BYTES, MAX_COLLECTED_BYTES);
        let giant = vec![b'a'; MAX_LINE_BYTES + 64 * 1024];
        demux.feed(&giant, &mut s, false);
        assert!(
            demux.stream_buffers[0].len() <= MAX_LINE_BYTES,
            "buffer cresceu: {}",
            demux.stream_buffers[0].len()
        );
        assert!(s.truncated);
        assert_eq!(s.dropped, 1);
        // Nova linha após o newline é coletada normalmente.
        demux.feed(b"\nlinha-valida\n", &mut s, false);
        assert!(s.lines.iter().any(|line| line.line == "linha-valida"));
        assert!(s.used_bytes <= MAX_COLLECTED_BYTES);
    }

    fn multipart_frame(stream_type: u8, payload: &[u8]) -> Vec<u8> {
        let mut frame = vec![stream_type, 0, 0, 0];
        frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        frame.extend_from_slice(payload);
        frame
    }

    #[test]
    fn many_frames_and_chunked_giant_line_stay_bounded() {
        // Muitos frames em um único chunk: cada linha é processada uma vez e
        // o sink continua limitado por max_lines.
        let mut demux = Demux::new();
        let mut s = sink(100, MAX_LINE_BYTES, MAX_COLLECTED_BYTES);
        let mut many = Vec::new();
        for i in 0..5_000 {
            many.extend_from_slice(&multipart_frame(1, format!("linha-{i}\n").as_bytes()));
        }
        demux.feed(&many, &mut s, false);
        assert_eq!(s.lines.len(), 100);
        assert_eq!(s.dropped, 4_900);
        assert!(s.truncated);
        assert_eq!(s.lines.last().unwrap().line, "linha-99");

        // Linha gigante sem newline chegando em vários frames: o buffer nunca
        // passa do teto e o restante é descartado até o próximo newline.
        let mut chunked = Demux::new();
        let mut s2 = sink(10, MAX_LINE_BYTES, MAX_COLLECTED_BYTES);
        let piece = vec![b'a'; 1024];
        for _ in 0..((MAX_LINE_BYTES / piece.len()) + 16) {
            chunked.feed(&multipart_frame(1, &piece), &mut s2, false);
            assert!(chunked.stream_buffers[0].len() <= MAX_LINE_BYTES);
        }
        assert_eq!(s2.dropped, 1);
        assert!(s2.truncated);
        chunked.feed(&multipart_frame(1, b"\nlinha-valida\n"), &mut s2, false);
        assert!(s2.lines.iter().any(|line| line.line == "linha-valida"));
    }
    #[test]
    fn log_byte_budget_counts_json_escapes_and_fits_frame() {
        let mut s = sink(10_000, MAX_LINE_BYTES, MAX_COLLECTED_BYTES);
        let quote_line = vec![b'"'; MAX_LINE_BYTES];
        let control_line: Vec<u8> = vec![b'\x01'; MAX_LINE_BYTES];
        let utf8_line = "çãõ-\\\"\u{0001}ção-".repeat(4_000);
        for index in 0..64 {
            let raw: &[u8] = match index % 3 {
                0 => &quote_line,
                1 => &control_line,
                _ => utf8_line.as_bytes(),
            };
            s.push("stdout", raw, false);
        }
        assert!(s.truncated);
        assert!(s.dropped > 0);
        assert!(s.used_bytes <= MAX_COLLECTED_BYTES);
        // Sem contar escaping, 4 MiB de aspas produziriam ~8 MiB só de linhas.
        let raw_collected: usize = s.lines.iter().map(|line| line.line.len()).sum();
        assert!(raw_collected < MAX_COLLECTED_BYTES);
        let lines: Vec<Value> = s.lines.iter().map(LogLine::to_json).collect();
        let response = json!({
            "subscriptionId": "logs_1",
            "id": "c1",
            "lines": lines,
            "events": [],
            "dropped": s.dropped,
            "truncated": s.truncated,
            "follow": false,
        });
        let bytes = serde_json::to_vec(&response).expect("serializar resposta");
        assert!(
            bytes.len() <= podstack_protocol::MAX_FRAME_BYTES,
            "resposta de logs estouraria o frame: {} > {}",
            bytes.len(),
            podstack_protocol::MAX_FRAME_BYTES
        );
        assert!(s
            .lines
            .iter()
            .all(|line| std::str::from_utf8(line.line.as_bytes()).is_ok()));
    }
}
