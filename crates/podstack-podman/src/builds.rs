// SPDX-License-Identifier: GPL-3.0-or-later
//! Builds single-plataforma via `POST /libpod/build` (contexto tar ≤512 MB),
//! com histórico em memória/log em disco, cancelamento cooperativo e coleta
//! limitada de logs.

use crate::archive::build_context_tar;
use crate::util::{
    coded_error, invalid_params, invalid_params_detail, labels_from_params, not_found, param_i64,
    param_str, require_id, require_str, value_to_string, HandlerResult,
};
use crate::Inner;
use podstack_core::Paths;
use podstack_protocol::codes;
use reqwest::Method;
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Notify;

#[derive(Debug, Clone)]
pub struct BuildStepRecord {
    pub id: String,
    pub build_id: String,
    pub index: i64,
    pub name: String,
    pub status: String,
    pub started_at: String,
    pub finished_at: String,
    pub log_path: String,
}

impl BuildStepRecord {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "buildId": self.build_id,
            "index": self.index,
            "name": self.name,
            "status": self.status,
            "startedAt": self.started_at,
            "finishedAt": self.finished_at,
            "logPath": self.log_path,
        })
    }
}

#[derive(Debug, Clone)]
pub struct BuildRecord {
    pub id: String,
    pub image_ref: String,
    pub status: String,
    pub started_at: String,
    pub finished_at: String,
    pub duration_ms: i64,
    pub trigger: String,
    pub context_path: String,
    pub dockerfile: String,
    pub log_path: String,
    pub error: String,
    pub platforms: Vec<String>,
    pub steps: Vec<BuildStepRecord>,
}

impl BuildRecord {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "imageRef": self.image_ref,
            "status": self.status,
            "startedAt": self.started_at,
            "finishedAt": self.finished_at,
            "durationMs": self.duration_ms,
            "trigger": self.trigger,
            "contextPath": self.context_path,
            "dockerfile": self.dockerfile,
            "logPath": self.log_path,
            "error": self.error,
            "platforms": self.platforms,
            "steps": self.steps.iter().map(BuildStepRecord::to_json).collect::<Vec<_>>(),
        })
    }
}

#[derive(Default, Debug)]
pub struct BuildStore {
    records: Vec<BuildRecord>,
}

impl BuildStore {
    pub fn insert(&mut self, record: BuildRecord) {
        self.records.push(record);
    }

    pub fn get(&self, id: &str) -> Option<&BuildRecord> {
        self.records.iter().find(|record| record.id == id)
    }

    pub fn remove(&mut self, id: &str) -> Option<BuildRecord> {
        if let Some(position) = self.records.iter().position(|record| record.id == id) {
            Some(self.records.remove(position))
        } else {
            None
        }
    }

    pub fn list(&self, limit: usize, offset: usize) -> (Vec<BuildRecord>, usize) {
        let total = self.records.len();
        let items: Vec<BuildRecord> = self
            .records
            .iter()
            .rev()
            .skip(offset)
            .take(limit)
            .cloned()
            .collect();
        (items, total)
    }
}

#[derive(Debug)]
pub struct BuildControl {
    cancelled: AtomicBool,
    notify: Notify,
}

impl BuildControl {
    pub fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            notify: Notify::new(),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

fn validate_platforms(platforms: &[String]) -> HandlerResult<()> {
    if platforms.len() > 8 {
        return Err(invalid_params("Informe no máximo 8 plataformas."));
    }
    for platform in platforms {
        let parts: Vec<&str> = platform.split('/').collect();
        if !(parts.len() == 2 || parts.len() == 3)
            || parts.iter().any(|part| {
                part.is_empty()
                    || !part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
            })
        {
            return Err(invalid_params(format!(
                "Plataforma inválida: “{platform}” (use os/arch[/variant])."
            )));
        }
    }
    if platforms.len() > 1 {
        return Err(coded_error(
            codes::PODSTACK_UNSUPPORTED,
            "PODSTACK_MULTI_PLATFORM_UNSUPPORTED",
            "Builds multi-plataforma não são suportados no V1 (D7).",
            Some(platforms.join(",")),
            Some("Informe uma única plataforma (ex.: linux/amd64).".into()),
            false,
        ));
    }
    Ok(())
}

fn extract_build_text(object: &Value) -> String {
    if let Some(text) = object.get("stream").and_then(|v| v.as_str()) {
        return text.to_string();
    }
    if let Some(text) = object.get("error").and_then(|v| v.as_str()) {
        return text.to_string();
    }
    if let Some(text) = object.get("status").and_then(|v| v.as_str()) {
        return text.to_string();
    }
    String::new()
}

fn parse_step(line: &str) -> Option<(i64, String)> {
    let rest = line.strip_prefix("STEP ")?;
    let (index_part, name_part) = rest.split_once('/')?;
    let index: i64 = index_part.trim().parse().ok()?;
    let name = name_part
        .split_once(':')
        .map(|(_, name)| name.trim().to_string())
        .unwrap_or_default();
    Some((index, name))
}

pub async fn start(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let context_path = require_str(
        params,
        &["contextPath", "context_path", "context", "contextDir"],
        "Informe o contexto e a tag do build.",
    )?;
    let tag = require_str(params, &["tag"], "Informe o contexto e a tag do build.")?;
    if tag.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid_params("Tag de imagem inválida."));
    }
    let dockerfile = param_str(params, &["dockerfile", "file"])
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "Dockerfile".to_string());
    let trigger = param_str(params, &["trigger"]).unwrap_or_else(|| "gui".to_string());

    let platforms = {
        let mut list = Vec::new();
        let raw = params.get("platforms").or_else(|| params.get("platform"));
        let mut candidates = match raw {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(value_to_string)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>(),
            Some(Value::String(text)) => text
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            _ => Vec::new(),
        };
        for candidate in candidates.drain(..) {
            if !list.contains(&candidate) {
                list.push(candidate);
            }
        }
        list
    };
    validate_platforms(&platforms)?;

    let context_dir = std::path::Path::new(&context_path);
    if !context_dir.is_dir() {
        return Err(invalid_params_detail(
            "Diretório de contexto inválido.",
            context_path.clone(),
        ));
    }
    let dockerfile_path = context_dir.join(&dockerfile);
    if !dockerfile_path.is_file() {
        return Err(invalid_params_detail(
            "Dockerfile não encontrado.",
            dockerfile_path.to_string_lossy().into_owned(),
        ));
    }
    let build_args = labels_from_params(params, &["buildArgs", "build_args", "args"]);
    let mut args_object = Map::new();
    for (key, value) in build_args {
        if let Some(text) = value_to_string(&value) {
            args_object.insert(key, Value::String(text));
        }
    }
    let build_args_value = Value::Object(args_object.clone());
    let max_lines = param_i64(params, &["maxLines", "max_lines", "limit"])
        .unwrap_or(5000)
        .clamp(1, 20_000) as usize;
    let timeout_seconds = param_i64(params, &["timeoutSeconds", "timeout_seconds", "timeout"])
        .unwrap_or(600)
        .clamp(1, 3600);

    let context_owned = context_path.clone();
    let tar = tokio::task::spawn_blocking(move || build_context_tar(&context_owned))
        .await
        .map_err(|err| {
            crate::util::internal_error(
                "Falha ao montar o contexto de build.",
                Some(err.to_string()),
            )
        })??;

    let build_id = inner.next_subscription_id("build");
    let log_dir = Paths::from_env().state_dir.join("builds");
    let log_path_buf = log_dir.join(format!("{build_id}.log"));
    let log_path = log_path_buf.to_string_lossy().into_owned();
    let started_at = crate::util::now_rfc3339();
    let record = BuildRecord {
        id: build_id.clone(),
        image_ref: tag.clone(),
        status: "running".into(),
        started_at: started_at.clone(),
        finished_at: String::new(),
        duration_ms: 0,
        trigger: trigger.clone(),
        context_path: context_path.clone(),
        dockerfile: dockerfile.clone(),
        log_path: log_path.clone(),
        error: String::new(),
        platforms: platforms.clone(),
        steps: Vec::new(),
    };
    {
        let mut store = match inner.builds.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        store.insert(record);
    }
    let control = Arc::new(BuildControl::new());
    {
        let mut active = match inner.active_builds.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        active.insert(build_id.clone(), Arc::clone(&control));
    }

    let started = Instant::now();
    let buildargs_string = if args_object.is_empty() {
        String::new()
    } else {
        serde_json::to_string(&build_args_value).unwrap_or_default()
    };
    let platform = platforms.first().cloned().unwrap_or_default();
    let mut query: Vec<(&str, &str)> = vec![
        ("t", tag.as_str()),
        ("dockerfile", dockerfile.as_str()),
        ("cache", "true"),
    ];
    if !platform.is_empty() {
        query.push(("platform", platform.as_str()));
    }
    if !buildargs_string.is_empty() {
        query.push(("buildargs", buildargs_string.as_str()));
    }

    let timeout = Duration::from_secs(timeout_seconds as u64);
    let mut response: Option<reqwest::Response> = None;
    let mut error_message = String::new();
    let mut cancelled = false;
    tokio::select! {
        biased;
        _ = control.notify.notified() => {
            cancelled = true;
        }
        result = inner.client.stream(
            Method::POST,
            "/build",
            &query,
            Some((tar, "application/x-tar".into())),
            timeout,
        ) => {
            match result {
                Ok(value) => response = Some(value),
                Err(err) => {
                    error_message = err.message.clone();
                }
            }
        }
    }

    let mut lines: Vec<String> = Vec::new();
    let mut events: Vec<Value> = Vec::new();
    let mut dropped = 0u64;
    let mut truncated = false;
    let mut used_bytes = 0usize;
    let mut image_id = String::new();
    let mut steps: Vec<BuildStepRecord> = Vec::new();

    if let Some(mut response) = response {
        let deadline = Instant::now() + timeout;
        let mut buffer: Vec<u8> = Vec::new();
        loop {
            if control.is_cancelled() {
                cancelled = true;
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                truncated = true;
                error_message = "Tempo limite do build excedido.".into();
                break;
            }
            let wait = remaining.min(Duration::from_millis(200));
            let chunk_result = tokio::select! {
                biased;
                _ = control.notify.notified() => {
                    cancelled = true;
                    break;
                }
                result = tokio::time::timeout(wait, response.chunk()) => result,
            };
            match chunk_result {
                Err(_) => {
                    if Instant::now() >= deadline {
                        truncated = true;
                        error_message = "Tempo limite do build excedido.".into();
                        break;
                    }
                }
                Ok(Ok(Some(chunk))) => {
                    buffer.extend_from_slice(&chunk);
                    if buffer.len() > 32 * 1024 * 1024 {
                        truncated = true;
                        buffer.clear();
                    }
                    while let Some(position) = buffer.iter().position(|byte| *byte == b'\n') {
                        let raw: Vec<u8> = buffer.drain(..=position).collect();
                        process_build_line(
                            &raw[..raw.len() - 1],
                            &mut lines,
                            &mut events,
                            &mut dropped,
                            &mut truncated,
                            &mut image_id,
                            &mut error_message,
                            &mut steps,
                            &build_id,
                            &log_path,
                            max_lines,
                            &started_at,
                            &mut used_bytes,
                        );
                    }
                }
                Ok(Ok(None)) => break,
                Ok(Err(_)) => {
                    if error_message.is_empty() {
                        error_message = "Falha ao ler o stream do build.".into();
                    }
                    break;
                }
            }
        }
        if !buffer.is_empty() {
            process_build_line(
                &buffer,
                &mut lines,
                &mut events,
                &mut dropped,
                &mut truncated,
                &mut image_id,
                &mut error_message,
                &mut steps,
                &build_id,
                &log_path,
                max_lines,
                &started_at,
                &mut used_bytes,
            );
        }
    }

    let duration_ms = started.elapsed().as_millis() as i64;
    let finished_at = crate::util::now_rfc3339();
    let status = if cancelled {
        "cancelled"
    } else if !error_message.is_empty() {
        "failed"
    } else {
        "success"
    };
    let error_text = if status == "success" {
        String::new()
    } else {
        error_message.clone()
    };
    for step in &mut steps {
        if step.status == "running" {
            step.status = if status == "success" {
                "success".into()
            } else {
                "failed".into()
            };
            step.finished_at = finished_at.clone();
        }
    }
    {
        let mut store = match inner.builds.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(record) = store
            .records
            .iter_mut()
            .find(|record| record.id == build_id)
        {
            record.status = status.to_string();
            record.error = error_text.clone();
            record.duration_ms = duration_ms;
            record.finished_at = finished_at.clone();
            record.steps = steps.clone();
        }
    }
    {
        let mut active = match inner.active_builds.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        active.remove(&build_id);
    }
    // Log em disco é best-effort (bounded pelo maxLines coletado).
    if !lines.is_empty() || status != "success" {
        let _ = tokio::fs::create_dir_all(&log_dir).await;
        let mut content = lines.join("\n");
        if !content.is_empty() {
            content.push('\n');
        }
        let _ = tokio::fs::write(&log_path_buf, content).await;
    }
    let step_count = steps.len();
    Ok(json!({
        "buildId": build_id,
        "subscriptionId": build_id,
        "logPath": log_path,
        "status": status,
        "imageId": image_id,
        "error": error_text,
        "durationMs": duration_ms,
        "steps": step_count,
        "lines": lines,
        "events": events,
        "dropped": dropped,
        "truncated": truncated,
    }))
}

#[allow(clippy::too_many_arguments)]
fn process_build_line(
    raw: &[u8],
    lines: &mut Vec<String>,
    events: &mut Vec<Value>,
    dropped: &mut u64,
    truncated: &mut bool,
    image_id: &mut String,
    error_message: &mut String,
    steps: &mut Vec<BuildStepRecord>,
    build_id: &str,
    log_path: &str,
    max_lines: usize,
    started_at: &str,
    used_bytes: &mut usize,
) {
    let raw_text = String::from_utf8_lossy(raw);
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return;
    }
    let parsed = serde_json::from_str::<Value>(trimmed).ok();
    let mut text = String::new();
    if let Some(Value::Object(object)) = &parsed {
        text = extract_build_text(&Value::Object(object.clone()));
        if let Some(error) = object.get("error").and_then(|v| v.as_str()) {
            if !error.trim().is_empty() {
                *error_message = podstack_core::redact_str(error.trim());
            }
        }
        if let Some(message) = object
            .get("errorDetail")
            .and_then(|v| v.as_object())
            .and_then(|detail| detail.get("message"))
            .and_then(|v| v.as_str())
        {
            if !message.trim().is_empty() {
                *error_message = podstack_core::redact_str(message.trim());
            }
        }
        if let Some(aux_id) = object
            .get("aux")
            .and_then(|v| v.as_object())
            .and_then(|aux| aux.get("ID").or_else(|| aux.get("id")))
            .and_then(|v| v.as_str())
        {
            if !aux_id.is_empty() {
                *image_id = aux_id.to_string();
            }
        }
    }
    if text.is_empty() {
        text = trimmed.to_string();
    }
    let line_text = text.trim().to_string();
    if line_text.is_empty() {
        return;
    }
    if lines.len() >= max_lines {
        *dropped += 1;
        *truncated = true;
        return;
    }
    let line_cost = serde_json::to_vec(&line_text)
        .map(|b| b.len())
        .unwrap_or(line_text.len());
    let event_cost = parsed
        .as_ref()
        .filter(|value| value.is_object() && events.len() < max_lines)
        .map(|value| serde_json::to_vec(value).map(|b| b.len()).unwrap_or(0))
        .unwrap_or(0);
    if used_bytes
        .saturating_add(line_cost)
        .saturating_add(event_cost)
        > crate::logs::MAX_COLLECTED_BYTES
    {
        *dropped += 1;
        *truncated = true;
        return;
    }
    // Cap também os steps (parse antes do push e deduplica por índice) para
    // builds com muitos `STEP` não crescerem além do teto de linhas.
    if steps.len() < max_lines {
        if let Some((index, name)) = parse_step(&line_text) {
            if !steps.iter().any(|step| step.index == index) {
                steps.push(BuildStepRecord {
                    id: format!("{build_id}-step-{index}"),
                    build_id: build_id.to_string(),
                    index,
                    name,
                    status: "running".into(),
                    started_at: started_at.to_string(),
                    finished_at: String::new(),
                    log_path: log_path.to_string(),
                });
            }
        }
    }
    *used_bytes = used_bytes.saturating_add(line_cost + event_cost);
    lines.push(line_text);
    if let Some(value) = parsed {
        if value.is_object() && events.len() < max_lines {
            events.push(value);
        }
    }
}

pub async fn cancel(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "buildId", "build_id"])?;
    let control = {
        let active = match inner.active_builds.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        active.get(&id).cloned()
    };
    let Some(control) = control else {
        return Err(not_found("Build não está em execução.", Some(id)));
    };
    control.cancel();
    Ok(json!({
        "id": id,
        "subscriptionId": id,
        "cancelled": true,
    }))
}

pub async fn list(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let limit = param_i64(params, &["limit"]).unwrap_or(50).clamp(0, 500) as usize;
    let offset = param_i64(params, &["offset"]).unwrap_or(0).max(0) as usize;
    let (records, total) = {
        let store = match inner.builds.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        store.list(if limit == 0 { 500 } else { limit }, offset)
    };
    let items: Vec<Value> = records.iter().map(BuildRecord::to_json).collect();
    Ok(json!({"items": items, "total": total}))
}

pub async fn get(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "buildId", "build_id"])?;
    let store = match inner.builds.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let Some(record) = store.get(&id) else {
        return Err(not_found(format!("Build “{id}” não encontrado."), Some(id)));
    };
    Ok(record.to_json())
}

pub async fn remove(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "buildId", "build_id"])?;
    {
        let active = match inner.active_builds.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(control) = active.get(&id) {
            control.cancel();
        }
    }
    let removed = {
        let mut store = match inner.builds.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        store.remove(&id)
    };
    let Some(record) = removed else {
        return Err(not_found(format!("Build “{id}” não encontrado."), Some(id)));
    };
    if !record.log_path.is_empty() {
        let _ = tokio::fs::remove_file(&record.log_path).await;
    }
    Ok(json!({"id": id, "removed": true}))
}

pub async fn unsubscribe(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let subscription_id = param_str(
        params,
        &["subscriptionId", "subscription_id", "buildId", "id"],
    )
    .unwrap_or_default();
    let mut cancelled = false;
    if !subscription_id.is_empty() {
        let control = {
            let active = match inner.active_builds.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            active.get(&subscription_id).cloned()
        };
        if let Some(control) = control {
            control.cancel();
            cancelled = true;
        }
    }
    Ok(json!({
        "subscriptionId": subscription_id,
        "cancelled": cancelled,
    }))
}

/// `builds.prune`: remove registros/logs de builds já finalizados.
pub async fn prune(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let dry_run =
        crate::util::param_bool(params, &["dryRun", "dry_run", "preview"]).unwrap_or(false);
    let active: std::collections::HashSet<String> = {
        let guard = match inner.active_builds.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.keys().cloned().collect()
    };
    if dry_run {
        let store = match inner.builds.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let (records, _) = store.list(500, 0);
        let removable = records
            .iter()
            .filter(|record| !active.contains(&record.id) && record.status != "running")
            .count();
        return Ok(json!({
            "dryRun": true,
            "reclaimedBytes": 0,
            "removed": removable,
            "builds": removable,
        }));
    }
    let removed: Vec<BuildRecord> = {
        let mut store = match inner.builds.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let removable: Vec<String> = store
            .list(500, 0)
            .0
            .into_iter()
            .filter(|record| !active.contains(&record.id) && record.status != "running")
            .map(|record| record.id)
            .collect();
        removable
            .into_iter()
            .filter_map(|id| store.remove(&id))
            .collect()
    };
    for record in &removed {
        if !record.log_path.is_empty() {
            let _ = tokio::fs::remove_file(&record.log_path).await;
        }
    }
    Ok(json!({
        "dryRun": false,
        "reclaimedBytes": 0,
        "removed": removed.len(),
        "builds": removed.len(),
    }))
}

#[cfg(test)]
mod prune_tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    fn record(id: &str, status: &str, log_path: &str) -> BuildRecord {
        BuildRecord {
            id: id.to_string(),
            image_ref: "local/app:dev".into(),
            status: status.to_string(),
            started_at: String::new(),
            finished_at: String::new(),
            duration_ms: 0,
            trigger: "test".into(),
            context_path: String::new(),
            dockerfile: String::new(),
            log_path: log_path.to_string(),
            error: String::new(),
            platforms: Vec::new(),
            steps: Vec::new(),
        }
    }

    #[tokio::test]
    async fn prune_removes_finished_builds_and_keeps_active() {
        let dir = tempfile::tempdir().expect("tempdir");
        let log = dir.path().join("done.log");
        std::fs::write(&log, b"log").unwrap();
        let mut store = BuildStore::default();
        store.insert(record("done", "succeeded", &log.to_string_lossy()));
        store.insert(record("running", "running", ""));
        let inner = Arc::new(Inner {
            client: crate::client::LibpodClient::new(""),
            builds: Mutex::new(store),
            active_builds: Mutex::new(HashMap::from([(
                "running".to_string(),
                Arc::new(BuildControl::new()),
            )])),
            compose_provider: Mutex::new(None),
            compose_locks: Mutex::new(HashMap::new()),
            next_id: std::sync::atomic::AtomicU64::new(0),
        });

        let dry = prune(&inner, &json!({"dryRun": true})).await.unwrap();
        assert_eq!(dry["dryRun"], true);
        assert_eq!(dry["removed"], 1);
        {
            let guard = inner.builds.lock().unwrap();
            assert!(guard.get("done").is_some(), "dry-run não remove");
        }

        let pruned = prune(&inner, &json!({})).await.unwrap();
        assert_eq!(pruned["removed"], 1);
        assert!(!log.exists(), "log do build removido deve ser apagado");
        let guard = inner.builds.lock().unwrap();
        assert!(guard.get("done").is_none());
        assert!(guard.get("running").is_some());
    }

    #[test]
    fn build_steps_are_capped_before_parsing_beyond_max_lines() {
        let mut lines = Vec::new();
        let mut events = Vec::new();
        let mut dropped = 0u64;
        let mut truncated = false;
        let mut image_id = String::new();
        let mut error_message = String::new();
        let mut steps = Vec::new();
        let mut used_bytes = 0usize;
        for i in 0..10_000 {
            let raw = format!("{{\"stream\":\"STEP {}/1: x\n\"}}", i + 1);
            process_build_line(
                raw.as_bytes(),
                &mut lines,
                &mut events,
                &mut dropped,
                &mut truncated,
                &mut image_id,
                &mut error_message,
                &mut steps,
                "b1",
                "/tmp/b1.log",
                5,
                "2026-01-01T00:00:00Z",
                &mut used_bytes,
            );
        }
        assert!(truncated);
        assert!(dropped > 0);
        assert!(lines.len() <= 5, "lines={}", lines.len());
        assert!(events.len() <= 5, "events={}", events.len());
        assert!(steps.len() <= 5, "steps={}", steps.len());
    }
}
