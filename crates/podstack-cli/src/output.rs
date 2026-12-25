// SPDX-License-Identifier: GPL-3.0-or-later
//! Renderização de saída: envelope JSON, JSONL, tabela/texto, quiet,
//! projeção `--fields`, redaction e `--max-output`.

use crate::errors::{render_error_envelope, CliFailure};
use crate::globals::{Globals, Lang, OutputFormat};
use chrono::{SecondsFormat, Utc};
use podstack_core::redact::{is_sensitive_key, redact_json, redact_str, REDACTED};
use podstack_protocol::{success_envelope, API_VERSION};
use serde_json::{json, Map, Value};
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct StreamEvent {
    pub kind: &'static str,
    pub stream: Option<String>,
    pub source: Option<String>,
    pub data: Value,
}

impl StreamEvent {
    pub fn line(line: impl Into<String>, stream: Option<String>, source: Option<String>) -> Self {
        Self {
            kind: "event",
            stream: Some(stream.unwrap_or_else(|| "stdout".to_string())),
            source,
            data: json!({"line": line.into()}),
        }
    }

    pub fn event(data: Value) -> Self {
        Self {
            kind: "event",
            stream: None,
            source: None,
            data,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CommandOutput {
    pub data: Value,
    pub warnings: Vec<String>,
    pub exit_code: i32,
    pub human: Option<String>,
    pub quiet_values: Option<Vec<String>>,
    pub jsonl_events: Vec<StreamEvent>,
    /// Preserva campos estruturais chamados `key` (schema/settings).
    pub preserve_key_fields: bool,
}

impl CommandOutput {
    pub fn new(data: Value) -> Self {
        Self {
            data,
            warnings: Vec::new(),
            exit_code: 0,
            human: None,
            quiet_values: None,
            jsonl_events: Vec::new(),
            preserve_key_fields: false,
        }
    }

    pub fn with_human(mut self, human: impl Into<String>) -> Self {
        self.human = Some(human.into());
        self
    }

    pub fn with_events(mut self, events: Vec<StreamEvent>) -> Self {
        self.jsonl_events = events;
        self
    }

    pub fn preserve_keys(mut self) -> Self {
        self.preserve_key_fields = true;
        self
    }
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn redact_preserving_keys(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map {
                if key == "key" {
                    out.insert(key.clone(), redact_preserving_keys(item));
                } else if is_sensitive_key(key) {
                    out.insert(key.clone(), Value::String(REDACTED.into()));
                } else {
                    out.insert(key.clone(), redact_preserving_keys(item));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(redact_preserving_keys).collect()),
        Value::String(text) => Value::String(redact_str(text)),
        other => other.clone(),
    }
}

pub fn redact_data(value: &Value, preserve_keys: bool) -> Value {
    if preserve_keys {
        redact_preserving_keys(value)
    } else {
        redact_json(value)
    }
}

pub fn project_fields(data: &Value, fields: &[String]) -> Value {
    let project_one = |item: &Value| -> Value {
        match item {
            Value::Object(map) => {
                let mut out = Map::new();
                for field in fields {
                    if let Some(value) = map.get(field) {
                        out.insert(field.clone(), value.clone());
                    }
                }
                Value::Object(out)
            }
            other => other.clone(),
        }
    };
    match data {
        Value::Object(map) if map.get("items").map(Value::is_array).unwrap_or(false) => {
            let mut out = map.clone();
            if let Some(Value::Array(items)) = map.get("items") {
                out.insert(
                    "items".into(),
                    Value::Array(items.iter().map(project_one).collect()),
                );
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(project_one).collect()),
        Value::Object(_) => project_one(data),
        other => other.clone(),
    }
}

fn derive_quiet(data: &Value) -> Vec<String> {
    fn id_of(item: &Value) -> Option<String> {
        match item {
            Value::Object(map) => map
                .get("id")
                .or_else(|| map.get("name"))
                .and_then(Value::as_str)
                .map(ToString::to_string),
            Value::String(text) => Some(text.clone()),
            _ => None,
        }
    }
    let items: Vec<&Value> = match data {
        Value::Array(items) => items.iter().collect(),
        Value::Object(map) => {
            if let Some(Value::Array(items)) = map.get("items") {
                items.iter().collect()
            } else if let Some(Value::Array(items)) = map.get("lines") {
                items.iter().collect()
            } else {
                vec![data]
            }
        }
        _ => vec![data],
    };
    items.into_iter().filter_map(id_of).collect()
}

pub fn line_text_from_entry(entry: &Value) -> Option<(String, Option<String>)> {
    match entry {
        Value::String(line) => Some((line.clone(), None)),
        Value::Object(map) => {
            let line = map
                .get("line")
                .or_else(|| map.get("text"))
                .or_else(|| map.get("message"))
                .or_else(|| map.get("output"))
                .and_then(Value::as_str)?;
            let stream = map
                .get("stream")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            Some((line.to_string(), stream))
        }
        _ => None,
    }
}

pub fn line_events_from_value(
    value: &Value,
    source: &str,
    default_stream: &str,
) -> Vec<StreamEvent> {
    let mut out = Vec::new();
    let mut add_entry = |entry: &Value, inherited_stream: Option<&str>| {
        if let Some((line, stream)) = line_text_from_entry(entry) {
            out.push(StreamEvent::line(
                line,
                Some(
                    stream
                        .or_else(|| inherited_stream.map(ToString::to_string))
                        .unwrap_or_else(|| default_stream.to_string()),
                ),
                Some(source.to_string()),
            ));
        } else if let Value::Object(map) = entry {
            if let Some(Value::String(data)) = map.get("data") {
                for line in data.split('\n') {
                    if !line.is_empty() {
                        out.push(StreamEvent::line(
                            line.to_string(),
                            Some(
                                map.get("stream")
                                    .and_then(Value::as_str)
                                    .unwrap_or(default_stream)
                                    .to_string(),
                            ),
                            Some(source.to_string()),
                        ));
                    }
                }
            }
        }
    };
    match value {
        Value::Array(items) => {
            for item in items {
                add_entry(item, None);
            }
        }
        Value::String(text) => {
            for line in text.split('\n') {
                if !line.is_empty() {
                    out.push(StreamEvent::line(
                        line.to_string(),
                        Some(default_stream.to_string()),
                        Some(source.to_string()),
                    ));
                }
            }
        }
        Value::Object(map) => {
            let mut saw_list = false;
            for key in [
                "lines", "items", "entries", "logs", "records", "events", "samples",
            ] {
                if let Some(Value::Array(items)) = map.get(key) {
                    saw_list = true;
                    for item in items {
                        add_entry(item, map.get("stream").and_then(Value::as_str));
                    }
                    break;
                }
            }
            if !saw_list {
                if let Some(line) = map.get("line").and_then(Value::as_str) {
                    out.push(StreamEvent::line(
                        line.to_string(),
                        map.get("stream")
                            .and_then(Value::as_str)
                            .map(ToString::to_string),
                        Some(source.to_string()),
                    ));
                } else if let Some(data) = map.get("data").and_then(Value::as_str) {
                    for line in data.split('\n') {
                        if !line.is_empty() {
                            out.push(StreamEvent::line(
                                line.to_string(),
                                map.get("stream")
                                    .and_then(Value::as_str)
                                    .map(ToString::to_string),
                                Some(source.to_string()),
                            ));
                        }
                    }
                }
            }
        }
        _ => {}
    }
    out
}

pub fn stats_events_from_value(value: &Value, source: &str) -> Vec<StreamEvent> {
    let mut out = Vec::new();
    match value {
        Value::Array(items) => {
            for item in items {
                out.push(StreamEvent::event(redact_json(item)));
            }
        }
        Value::Object(map) => {
            if let Some(Value::Array(items)) = map
                .get("items")
                .or_else(|| map.get("samples"))
                .or_else(|| map.get("stats"))
            {
                for item in items {
                    out.push(StreamEvent::event(redact_json(item)));
                }
            } else if map.contains_key("cpuPercent")
                || map.contains_key("cpu_percent")
                || map.contains_key("memPercent")
                || map.contains_key("memUsageBytes")
            {
                out.push(StreamEvent::event(json!({
                    "source": source,
                    "sample": redact_json(value)
                })));
            }
        }
        _ => {}
    }
    out
}

pub fn human_table(items: &[Value]) -> String {
    if items.is_empty() {
        return "Nenhum item.\n".to_string();
    }
    let mut columns: Vec<String> = Vec::new();
    for item in items {
        if let Value::Object(map) = item {
            for key in map.keys() {
                if columns.len() >= 10 {
                    break;
                }
                if !columns.contains(key) {
                    columns.push(key.clone());
                }
            }
        }
    }
    if columns.is_empty() {
        return items.iter().map(scalar_text).collect::<Vec<_>>().join("\n") + "\n";
    }
    let mut rows: Vec<Vec<String>> = vec![columns.clone()];
    for item in items {
        let map = item.as_object();
        let row = columns
            .iter()
            .map(|col| {
                map.and_then(|m| m.get(col))
                    .map(scalar_text)
                    .unwrap_or_else(|| "-".to_string())
            })
            .collect();
        rows.push(row);
    }
    let widths: Vec<usize> = (0..columns.len())
        .map(|idx| {
            rows.iter()
                .map(|row| row[idx].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut out = String::new();
    for (row_idx, row) in rows.iter().enumerate() {
        let line = row
            .iter()
            .enumerate()
            .map(|(idx, cell)| {
                if idx + 1 == row.len() {
                    cell.clone()
                } else {
                    format!("{cell:<width$}", width = widths[idx])
                }
            })
            .collect::<Vec<_>>()
            .join("  ");
        out.push_str(line.trim_end());
        out.push('\n');
        if row_idx == 0 {
            let sep = widths
                .iter()
                .map(|w| "-".repeat(*w))
                .collect::<Vec<_>>()
                .join("  ");
            out.push_str(&sep);
            out.push('\n');
        }
    }
    out
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "-".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

pub fn render_human(data: &Value) -> String {
    match data {
        Value::Array(items) => human_table(items),
        Value::Object(map) => {
            if let Some(Value::Array(items)) = map.get("items") {
                return human_table(items);
            }
            if let Some(Value::Array(lines)) = map.get("lines") {
                let text = lines
                    .iter()
                    .filter_map(|entry| line_text_from_entry(entry).map(|(line, _)| line))
                    .collect::<Vec<_>>()
                    .join("\n");
                return if text.is_empty() {
                    String::new()
                } else {
                    format!("{text}\n")
                };
            }
            if let Some(Value::Object(values)) = map.get("values") {
                let mut out = String::new();
                for (key, value) in values {
                    out.push_str(&format!("{key} = {}\n", scalar_text(value)));
                }
                return out;
            }
            if let Some(Value::Array(schema)) = map.get("schema") {
                return human_table(schema);
            }
            if let Some(Value::Array(commands)) = map.get("commands") {
                return human_table(commands);
            }
            if let Some(Value::Array(events)) = map.get("events") {
                return human_table(events);
            }
            let mut out = String::new();
            for (key, value) in map {
                match value {
                    Value::String(text) => out.push_str(&format!("{key}: {text}\n")),
                    Value::Number(n) => out.push_str(&format!("{key}: {n}\n")),
                    Value::Bool(b) => out.push_str(&format!("{key}: {b}\n")),
                    Value::Null => out.push_str(&format!("{key}: -\n")),
                    other => out.push_str(&format!(
                        "{key}: {}\n",
                        serde_json::to_string(other).unwrap_or_default()
                    )),
                }
            }
            out
        }
        Value::String(text) => format!("{text}\n"),
        other => format!("{}\n", scalar_text(other)),
    }
}

fn meta_value(trace_id: &str, duration_ms: u64, warnings: &[String], truncated: bool) -> Value {
    json!({
        "traceId": trace_id,
        "daemonApi": API_VERSION,
        "durationMs": duration_ms,
        "warnings": warnings,
        "truncated": truncated,
    })
}

fn truncate_bytes_on_char_boundary(text: &str, max_bytes: usize) -> &str {
    if max_bytes >= text.len() {
        return text;
    }
    let mut cut = max_bytes;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    &text[..cut]
}

/// Menor envelope JSON possível para caps extremos (menores que o envelope
/// canônico). Mantém `ok:true`/`truncated:true` quando couber.
fn minimal_truncated_envelope(max_bytes: usize, original_bytes: usize) -> Option<Value> {
    let candidates = [
        json!({"ok": true, "truncated": true, "originalBytes": original_bytes}),
        json!({"ok": true, "truncated": true}),
        json!({"truncated": true}),
        json!({}),
    ];
    candidates.into_iter().find(|candidate| {
        serde_json::to_string(candidate)
            .map(|text| text.len() <= max_bytes)
            .unwrap_or(false)
    })
}

/// Trunca o envelope de resultado JSONL preservando os campos estruturais
/// obrigatórios (`api`, `type`, `seq`, `ts`, `ok`). Retorna `None` quando o cap
/// não cabe nem a linha estrutural mínima (o chamador devolve erro claro).
fn truncate_jsonl_result(
    envelope: Value,
    max_output: usize,
    warnings: &mut Vec<String>,
) -> Option<Value> {
    let max_bytes = max_output.saturating_sub(1);
    let serialized = serde_json::to_string(&envelope).ok()?;
    if serialized.len() <= max_bytes {
        return Some(envelope);
    }
    let original_data = envelope.get("data").cloned().unwrap_or(Value::Null);
    let data_text = serde_json::to_string(&original_data).unwrap_or_default();
    let original_bytes = serialized.len();
    warnings.push(format!(
        "saída truncada de {original_bytes} para {max_output} bytes"
    ));
    let mut budget = max_bytes.saturating_sub(128);
    loop {
        let preview = truncate_bytes_on_char_boundary(&data_text, budget).to_string();
        let mut candidate = envelope.clone();
        if let Some(obj) = candidate.as_object_mut() {
            obj.insert(
                "data".into(),
                json!({
                    "truncated": true,
                    "originalBytes": original_bytes,
                    "preview": preview,
                }),
            );
            obj.insert(
                "meta".into(),
                meta_value_with_warnings(envelope.get("meta"), warnings, true),
            );
            obj.insert("truncated".into(), json!(true));
        }
        let len = serde_json::to_string(&candidate)
            .map(|s| s.len())
            .unwrap_or(usize::MAX);
        if len <= max_bytes {
            return Some(candidate);
        }
        if budget == 0 {
            break;
        }
        let overflow = len.saturating_sub(max_bytes);
        budget = budget.saturating_sub(overflow.max(4));
    }
    let api = envelope.get("api").cloned().unwrap_or(json!(1));
    let kind = envelope.get("type").cloned().unwrap_or(json!("result"));
    let seq = envelope.get("seq").cloned().unwrap_or(json!(1));
    let ts = envelope.get("ts").cloned().unwrap_or(Value::Null);
    let ok = envelope.get("ok").cloned().unwrap_or(json!(true));
    let candidates = [
        json!({
            "api": api.clone(),
            "type": kind.clone(),
            "seq": seq.clone(),
            "ts": ts.clone(),
            "ok": ok.clone(),
            "truncated": true,
            "data": {"truncated": true, "originalBytes": original_bytes},
        }),
        json!({
            "api": api,
            "type": kind,
            "seq": seq,
            "ts": ts,
            "ok": ok,
            "truncated": true,
        }),
    ];
    candidates.into_iter().find(|candidate| {
        serde_json::to_string(candidate)
            .map(|text| text.len() <= max_bytes)
            .unwrap_or(false)
    })
}

/// Trunca o envelope de erro preservando `api`, `ok`, `error.code`,
/// `error.message` (quando couber) e `truncated`. Retorna `None` se nem o
/// menor JSON válido couber no cap.
fn truncate_error_envelope(envelope: Value, max_output: usize) -> Option<Value> {
    let max_bytes = max_output.saturating_sub(1);
    let serialized = serde_json::to_string(&envelope).ok()?;
    if serialized.len() <= max_bytes {
        return Some(envelope);
    }
    let api = envelope.get("api").cloned().unwrap_or(json!(1));
    let ok = envelope.get("ok").cloned().unwrap_or(json!(false));
    let error = envelope.get("error");
    let code = error
        .and_then(|e| e.get("code"))
        .cloned()
        .unwrap_or(Value::Null);
    let message = error
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    // Primeiro tenta manter o restante do envelope (sem `details`, que é o
    // campo potencialmente grande) e encurtar apenas `message`.
    let mut lean = envelope.clone();
    if let Some(obj) = lean.as_object_mut() {
        obj.insert("truncated".into(), json!(true));
        if let Some(err) = obj.get_mut("error").and_then(Value::as_object_mut) {
            err.remove("details");
            err.insert("truncated".into(), json!(true));
            err.insert("message".into(), json!(""));
        }
    }
    if let Some(obj) = lean.as_object_mut() {
        if let Some(err) = obj.get_mut("error").and_then(Value::as_object_mut) {
            err.insert("message".into(), json!(message));
        }
    }
    let mut budget = message.len();
    loop {
        if let Some(obj) = lean.as_object_mut() {
            if let Some(err) = obj.get_mut("error").and_then(Value::as_object_mut) {
                err.insert(
                    "message".into(),
                    json!(truncate_bytes_on_char_boundary(&message, budget)),
                );
            }
        }
        let len = serde_json::to_string(&lean)
            .map(|s| s.len())
            .unwrap_or(usize::MAX);
        if len <= max_bytes {
            return Some(lean);
        }
        if budget == 0 {
            break;
        }
        let overflow = len.saturating_sub(max_bytes);
        budget = budget.saturating_sub(overflow.max(4));
    }

    let mut budget = message.len();
    loop {
        let preview = truncate_bytes_on_char_boundary(&message, budget);
        let candidate = json!({
            "api": api.clone(),
            "ok": ok.clone(),
            "error": {"code": code.clone(), "message": preview, "truncated": true},
            "truncated": true,
        });
        if serde_json::to_string(&candidate)
            .map(|s| s.len() <= max_bytes)
            .unwrap_or(false)
        {
            return Some(candidate);
        }
        if budget == 0 {
            break;
        }
        let len = serde_json::to_string(&candidate)
            .map(|s| s.len())
            .unwrap_or(usize::MAX);
        budget = budget.saturating_sub(len.saturating_sub(max_bytes).max(4));
    }
    let candidates = [
        json!({"api": api.clone(), "ok": ok.clone(), "error": {"code": code.clone(), "truncated": true}, "truncated": true}),
        json!({"api": api.clone(), "ok": ok.clone(), "error": {"code": code.clone()}, "truncated": true}),
        json!({"api": api.clone(), "ok": ok.clone(), "truncated": true}),
        json!({"ok": ok, "truncated": true}),
        json!({"truncated": true}),
    ];
    candidates.into_iter().find(|candidate| {
        serde_json::to_string(candidate)
            .map(|text| text.len() <= max_bytes)
            .unwrap_or(false)
    })
}

/// Trunca uma linha JSONL de erro preservando `api/type/seq/ts/ok` e o
/// essencial de `error` (`code`/`message`). Retorna `None` se não couber.
fn truncate_jsonl_error_line(line: Value, max_output: usize) -> Option<Value> {
    let max_bytes = max_output.saturating_sub(1);
    let serialized = serde_json::to_string(&line).ok()?;
    if serialized.len() <= max_bytes {
        return Some(line);
    }
    let api = line.get("api").cloned().unwrap_or(json!(1));
    let kind = line.get("type").cloned().unwrap_or(json!("error"));
    let seq = line.get("seq").cloned().unwrap_or(json!(1));
    let ts = line.get("ts").cloned().unwrap_or(Value::Null);
    let ok = line.get("ok").cloned().unwrap_or(json!(false));
    let code = line
        .get("error")
        .and_then(|e| e.get("code"))
        .cloned()
        .unwrap_or(Value::Null);
    let message = line
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut budget = message.len();
    loop {
        let preview = truncate_bytes_on_char_boundary(&message, budget);
        let candidate = json!({
            "api": api.clone(),
            "type": kind.clone(),
            "seq": seq.clone(),
            "ts": ts.clone(),
            "ok": ok.clone(),
            "error": {"code": code.clone(), "message": preview, "truncated": true},
            "truncated": true,
        });
        let len = serde_json::to_string(&candidate)
            .map(|s| s.len())
            .unwrap_or(usize::MAX);
        if len <= max_bytes {
            return Some(candidate);
        }
        if budget == 0 {
            break;
        }
        budget = budget.saturating_sub(len.saturating_sub(max_bytes).max(4));
    }
    let candidates = [
        json!({"api": api.clone(), "type": kind.clone(), "seq": seq.clone(), "ts": ts.clone(), "ok": ok.clone(), "error": {"code": code.clone(), "truncated": true}, "truncated": true}),
        json!({"api": api.clone(), "type": kind.clone(), "seq": seq.clone(), "ts": ts.clone(), "ok": ok.clone(), "error": {"code": code.clone()}, "truncated": true}),
    ];
    candidates.into_iter().find(|candidate| {
        serde_json::to_string(candidate)
            .map(|text| text.len() <= max_bytes)
            .unwrap_or(false)
    })
}

fn truncate_envelope(envelope: Value, max_output: usize, warnings: &mut Vec<String>) -> Value {
    // O cap cobre o stdout total, incluindo o `\n` final da linha.
    let max_bytes = max_output.saturating_sub(1);
    let serialized = match serde_json::to_string(&envelope) {
        Ok(text) => text,
        Err(_) => return envelope,
    };
    if serialized.len() <= max_bytes {
        return envelope;
    }
    let original_data = envelope.get("data").cloned().unwrap_or(Value::Null);
    let data_text = serde_json::to_string(&original_data).unwrap_or_default();
    let original_bytes = serialized.len();
    warnings.push(format!(
        "saída truncada de {original_bytes} para {max_output} bytes"
    ));
    // Calcula o preview máximo cabível no envelope (em bytes UTF-8, não chars).
    let mut budget = max_bytes.saturating_sub(128);
    loop {
        let preview = truncate_bytes_on_char_boundary(&data_text, budget).to_string();
        let data = json!({
            "truncated": true,
            "originalBytes": original_bytes,
            "preview": preview,
        });
        let mut candidate = envelope.clone();
        if let Some(obj) = candidate.as_object_mut() {
            obj.insert("data".into(), data);
            obj.insert(
                "meta".into(),
                meta_value_with_warnings(envelope.get("meta"), warnings, true),
            );
        }
        let len = serde_json::to_string(&candidate)
            .map(|s| s.len())
            .unwrap_or(usize::MAX);
        if len <= max_bytes {
            return candidate;
        }
        if budget == 0 {
            break;
        }
        let overflow = len.saturating_sub(max_bytes);
        budget = budget.saturating_sub(overflow.max(4));
    }
    // Cap menor que o envelope canônico: devolve JSON mínimo que caiba no cap.
    minimal_truncated_envelope(max_bytes, original_bytes).unwrap_or(Value::Null)
}

fn meta_value_with_warnings(
    existing: Option<&Value>,
    warnings: &[String],
    truncated: bool,
) -> Value {
    let mut meta = existing
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    meta.insert("warnings".into(), json!(warnings));
    meta.insert("truncated".into(), json!(truncated));
    Value::Object(meta)
}

fn truncate_text(text: &str, max_output: usize) -> String {
    if text.len() <= max_output {
        return text.to_string();
    }
    let marker = "\n[output truncated]\n";
    if max_output <= marker.len() {
        return marker.chars().take(max_output).collect();
    }
    let budget = max_output - marker.len();
    let mut truncated = String::new();
    for ch in text.chars() {
        if truncated.len() + ch.len_utf8() > budget {
            break;
        }
        truncated.push(ch);
    }
    truncated.push_str(marker);
    truncated
}

pub fn emit_success(
    globals: &Globals,
    trace_id: &str,
    started: Instant,
    out: CommandOutput,
    io: &mut dyn crate::CliIo,
) -> i32 {
    let mut warnings = out.warnings.clone();
    let redacted = redact_data(&out.data, out.preserve_key_fields);
    let data = match &globals.fields {
        Some(fields) => project_fields(&redacted, fields),
        None => redacted,
    };
    let duration_ms = started.elapsed().as_millis() as u64;

    match globals.format {
        OutputFormat::Json => {
            let meta = meta_value(trace_id, duration_ms, &warnings, false);
            let envelope = success_envelope(data, meta);
            let envelope = match globals.max_output {
                Some(max) => truncate_envelope(envelope, max, &mut warnings),
                None => envelope,
            };
            if let Ok(text) = serde_json::to_string(&envelope) {
                let line = format!("{text}\n");
                if globals
                    .max_output
                    .map(|max| line.len() <= max)
                    .unwrap_or(true)
                {
                    io.write_stdout(&line);
                }
            }
        }
        OutputFormat::Jsonl => {
            let ts = now_rfc3339();
            let mut seq = 1u64;
            let mut event_lines: Vec<String> = Vec::new();
            for event in &out.jsonl_events {
                let event_data = redact_data(&event.data, out.preserve_key_fields);
                let event_data = match &globals.fields {
                    Some(fields) => project_fields(&event_data, fields),
                    None => event_data,
                };
                let mut line = Map::new();
                line.insert("api".into(), json!(1));
                line.insert("type".into(), json!(event.kind));
                line.insert("seq".into(), json!(seq));
                line.insert("ts".into(), json!(ts));
                if let Some(stream) = &event.stream {
                    line.insert("stream".into(), json!(redact_str(stream)));
                }
                if let Some(source) = &event.source {
                    line.insert("source".into(), json!(redact_str(source)));
                }
                line.insert("data".into(), event_data);
                event_lines.push(
                    serde_json::to_string(&Value::Object(line)).unwrap_or_else(|_| "{}".into()),
                );
                seq += 1;
            }
            let mut truncated = false;
            let build_result = |seq: u64, warnings: &[String], truncated: bool, data: Value| {
                json!({
                    "api": 1,
                    "type": "result",
                    "seq": seq,
                    "ts": ts,
                    "ok": true,
                    "data": data,
                    "meta": meta_value(trace_id, duration_ms, warnings, truncated),
                })
            };
            let mut result_obj = build_result(seq, &warnings, truncated, data.clone());
            let mut result_line =
                serde_json::to_string(&result_obj).unwrap_or_else(|_| "{}".into());
            if let Some(max) = globals.max_output {
                let total_len = |events: &[String], result: &str| -> usize {
                    events.iter().map(|e| e.len() + 1).sum::<usize>() + result.len() + 1
                };
                while !event_lines.is_empty() && total_len(&event_lines, &result_line) > max {
                    event_lines.pop();
                    truncated = true;
                    result_obj = build_result(seq, &warnings, truncated, data.clone());
                    result_line =
                        serde_json::to_string(&result_obj).unwrap_or_else(|_| "{}".into());
                }
                if total_len(&event_lines, &result_line) > max {
                    match truncate_jsonl_result(result_obj.clone(), max, &mut warnings) {
                        Some(truncated_obj) => {
                            result_obj = truncated_obj;
                            result_line = serde_json::to_string(&result_obj).unwrap_or_default();
                        }
                        None => {
                            let message = crate::globals::t(
                                globals.lang,
                                "erro: --max-output insuficiente para uma linha JSONL válida",
                                "error: --max-output is too small for a valid JSONL line",
                            );
                            io.write_stderr(&format!("{message}\n"));
                            return 2;
                        }
                    }
                }
            }
            let mut output = String::new();
            for line in event_lines {
                output.push_str(&line);
                output.push('\n');
            }
            output.push_str(&result_line);
            output.push('\n');
            if globals
                .max_output
                .map(|max| output.len() > max)
                .unwrap_or(false)
            {
                // Cap extremo menor que qualquer JSON válido: não emite nada.
                output.clear();
            }
            io.write_stdout(&output);
        }
        OutputFormat::Quiet => {
            let values = out
                .quiet_values
                .clone()
                .unwrap_or_else(|| derive_quiet(&data));
            let mut text = String::new();
            for value in values {
                text.push_str(&redact_str(&value));
                text.push('\n');
            }
            let text = match globals.max_output {
                Some(max) => truncate_text(&text, max),
                None => text,
            };
            io.write_stdout(&text);
        }
        OutputFormat::Table | OutputFormat::Text => {
            let mut text = if globals.fields.is_none() {
                out.human.clone().unwrap_or_else(|| render_human(&data))
            } else {
                render_human(&data)
            };
            if globals.format == OutputFormat::Table && text.is_empty() && !data.is_null() {
                text = render_human(&data);
            }
            let text = redact_str(&text);
            let text = match globals.max_output {
                Some(max) => truncate_text(&text, max),
                None => text,
            };
            if !text.is_empty() {
                io.write_stdout(&text);
            }
            if !warnings.is_empty() {
                for warning in &warnings {
                    io.write_stderr(&format!("aviso: {}\n", redact_str(warning)));
                }
            }
        }
    }
    out.exit_code
}

pub fn emit_error(
    globals: &Globals,
    trace_id: &str,
    failure: &CliFailure,
    io: &mut dyn crate::CliIo,
) {
    let envelope = render_error_envelope(failure, trace_id);
    match globals.format {
        OutputFormat::Json => {
            let envelope = match globals.max_output {
                Some(max) => truncate_error_envelope(envelope, max),
                None => Some(envelope),
            };
            if let Some(envelope) = envelope {
                if let Ok(text) = serde_json::to_string(&envelope) {
                    let line = format!("{text}\n");
                    if globals
                        .max_output
                        .map(|max| line.len() <= max)
                        .unwrap_or(true)
                    {
                        io.write_stdout(&line);
                    }
                }
            }
        }
        OutputFormat::Jsonl => {
            let line = json!({
                "api": 1,
                "type": "error",
                "seq": 1,
                "ts": now_rfc3339(),
                "ok": false,
                "error": envelope.get("error").cloned().unwrap_or(Value::Null),
            });
            let line = match globals.max_output {
                Some(max) => truncate_jsonl_error_line(line, max),
                None => Some(line),
            };
            if let Some(line) = line {
                if let Ok(text) = serde_json::to_string(&line) {
                    let out = format!("{text}\n");
                    if globals
                        .max_output
                        .map(|max| out.len() <= max)
                        .unwrap_or(true)
                    {
                        io.write_stdout(&out);
                    }
                }
            }
        }
        OutputFormat::Table | OutputFormat::Text | OutputFormat::Quiet => {
            let message = envelope["error"]["message"]
                .as_str()
                .map(redact_str)
                .unwrap_or_else(|| redact_str(&failure.err.message));
            io.write_stderr(&format!("podstack: {message}\n"));
            if let Some(hint) = envelope["error"]["hint"].as_str() {
                let label = match globals.lang {
                    Lang::PtBr => "dica",
                    Lang::EnUs => "hint",
                };
                io.write_stderr(&format!("{label}: {}\n", redact_str(hint)));
            }
        }
    }
}
