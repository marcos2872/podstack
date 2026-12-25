// SPDX-License-Identifier: GPL-3.0-or-later
//! `events.subscribe` como coleta limitada por janela (`followSeconds` ≤ 10),
//! `since` e número máximo de eventos.

use crate::util::{
    json_str_any, param_f64, param_i64, param_str, string_list_from_value, HandlerResult,
};
use crate::Inner;
use podstack_core::redact_str;
use reqwest::Method;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn event_matches(event: &Value, types: &[String]) -> bool {
    if types.is_empty() {
        return true;
    }
    let event_type = json_str_any(event, &["Type", "type"], "");
    let action = json_str_any(event, &["Action", "action", "Status", "status"], "");
    let combined = format!("{event_type}.{action}");
    types.iter().any(|wanted| {
        let wanted = wanted.trim();
        if wanted.is_empty() {
            return true;
        }
        if wanted.contains('.') {
            combined == wanted || combined.starts_with(&format!("{wanted}:"))
        } else {
            event_type == wanted
        }
    })
}

pub async fn subscribe(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let window = param_f64(
        params,
        &[
            "followSeconds",
            "follow_seconds",
            "forSeconds",
            "for_seconds",
            "durationSeconds",
            "duration_seconds",
        ],
    )
    .unwrap_or(1.0)
    .clamp(0.0, 10.0);
    let max_lines = param_i64(
        params,
        &["maxLines", "max_lines", "limit", "maxEvents", "max_events"],
    )
    .unwrap_or(200)
    .clamp(1, 1000) as usize;
    let types = string_list_from_value(
        params
            .get("types")
            .or_else(|| params.get("type"))
            .or_else(|| params.get("filters")),
    );
    let since = param_str(params, &["since"]);

    let mut query: Vec<(&str, &str)> = vec![("stream", "true")];
    if let Some(since) = since.as_deref() {
        if !since.is_empty() {
            query.push(("since", since));
        }
    }
    let timeout = Duration::from_secs_f64(window + 5.0);
    let mut response = inner
        .client
        .stream(Method::GET, "/events", &query, None, timeout)
        .await?;

    let mut events: Vec<Value> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut dropped = 0u64;
    let mut truncated = false;
    let mut buffer: Vec<u8> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs_f64(window);

    let handle_line = |raw: &[u8],
                       events: &mut Vec<Value>,
                       lines: &mut Vec<String>,
                       dropped: &mut u64,
                       truncated: &mut bool| {
        let text = String::from_utf8_lossy(raw).trim().to_string();
        if text.is_empty() {
            return;
        }
        let parsed = serde_json::from_str::<Value>(&text).ok();
        let Some(value) = parsed else {
            return;
        };
        if !value.is_object() || !event_matches(&value, &types) {
            return;
        }
        if events.len() >= max_lines {
            *dropped += 1;
            *truncated = true;
            return;
        }
        lines.push(text);
        events.push(value);
    };

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let wait = remaining.min(Duration::from_millis(500));
        match tokio::time::timeout(wait, response.chunk()).await {
            Err(_) => {
                if Instant::now() >= deadline {
                    break;
                }
            }
            Ok(Ok(Some(chunk))) => {
                buffer.extend_from_slice(&chunk);
                if buffer.len() > 16 * 1024 * 1024 {
                    truncated = true;
                    buffer.clear();
                }
                while let Some(position) = buffer.iter().position(|byte| *byte == b'\n') {
                    let line: Vec<u8> = buffer.drain(..=position).collect();
                    handle_line(
                        &line[..line.len() - 1],
                        &mut events,
                        &mut lines,
                        &mut dropped,
                        &mut truncated,
                    );
                }
            }
            Ok(Ok(None)) => break,
            Ok(Err(err)) => {
                return Err(crate::util::internal_error(
                    "Falha ao ler os eventos do engine.",
                    Some(redact_str(&err.to_string())),
                ))
            }
        }
    }
    if !buffer.is_empty() {
        handle_line(
            &buffer,
            &mut events,
            &mut lines,
            &mut dropped,
            &mut truncated,
        );
    }
    let subscription_id = inner.next_subscription_id("events");
    Ok(json!({
        "subscriptionId": subscription_id,
        "events": events,
        "lines": lines,
        "dropped": dropped,
        "truncated": truncated,
        "windowSeconds": window,
    }))
}
