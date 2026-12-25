// SPDX-License-Identifier: GPL-3.0-or-later
//! View models do backend e parsers tolerantes de respostas JSON-RPC.
//!
//! As respostas do daemon são consumidas como `serde_json::Value` para aceitar
//! tanto a forma camelCase do contrato C++ quanto snake_case do daemon Rust.

use chrono::{DateTime, TimeZone, Utc};
use podstack_core::policy::{ApprovalRequest, PolicyMode, RiskClass};
use podstack_core::Settings;
use rust_i18n::t;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

fn sensitive_name(key: &str) -> bool {
    let lower = key
        .trim_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace())
        .to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    const WORDS: &[&str] = &[
        "password",
        "passwd",
        "passphrase",
        "token",
        "secret",
        "api_key",
        "apikey",
        "authorization",
        "credential",
        "cookie",
        "private_key",
        "identityfile",
    ];
    WORDS.iter().any(|w| lower.contains(w)) || lower == "key" || lower.ends_with("_key")
}

/// Redaction client-side adicional: cobre chaves JSON entre aspas e
/// prefixos (`API_TOKEN=`, `DB_PASSWORD=`) que o `redact_str` do core não vê.
pub fn redact_ui_text(input: &str) -> String {
    let base = podstack_core::redact_str(input);
    redact_extra_assignments(&base)
}

fn redact_extra_assignments(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut copied_until = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let sep = bytes[i];
        if sep != b'=' && sep != b':' {
            i += 1;
            continue;
        }
        let mut start = i;
        while start > copied_until && (bytes[start - 1] == b' ' || bytes[start - 1] == b'\t') {
            start -= 1;
        }
        let key_start = start;
        while start > copied_until
            && (bytes[start - 1].is_ascii_alphanumeric()
                || matches!(bytes[start - 1], b'_' | b'-' | b'.' | b'"' | b'\''))
        {
            start -= 1;
        }
        if start >= key_start {
            i += 1;
            continue;
        }
        let key = &input[start..key_start];
        if !sensitive_name(key) {
            i += 1;
            continue;
        }
        let mut vstart = i + 1;
        while vstart < bytes.len() && (bytes[vstart] == b' ' || bytes[vstart] == b'\t') {
            vstart += 1;
        }
        if vstart >= bytes.len() {
            i += 1;
            continue;
        }
        let key_lower = key
            .trim_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace())
            .to_ascii_lowercase();
        let quote = if matches!(bytes[vstart], b'"' | b'\'') {
            Some(bytes[vstart])
        } else {
            None
        };
        let value_start = if quote.is_some() { vstart + 1 } else { vstart };
        let mut vend = value_start;
        if let Some(q) = quote {
            while vend < bytes.len() && bytes[vend] != q && bytes[vend] != b'\n' {
                vend += 1;
            }
        } else if key_lower.contains("authorization") {
            while vend < bytes.len()
                && !matches!(bytes[vend], b'\n' | b'\r' | b'"' | b'\'' | b'}' | b',')
            {
                vend += 1;
            }
        } else {
            while vend < bytes.len()
                && !matches!(
                    bytes[vend],
                    b' ' | b'\t' | b'\n' | b'\r' | b',' | b';' | b'}' | b')' | b']' | b'"' | b'\''
                )
            {
                vend += 1;
            }
        }
        if vend <= value_start {
            i += 1;
            continue;
        }
        out.push_str(&input[copied_until..start]);
        out.push_str(&input[start..=i]);
        out.push_str(podstack_core::REDACTED);
        copied_until = vend;
        i = vend;
    }
    out.push_str(&input[copied_until..]);
    out
}

fn redact_ui_json_strings(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                if sensitive_name(k) {
                    out.insert(k.clone(), Value::String(podstack_core::REDACTED.into()));
                } else {
                    out.insert(k.clone(), redact_ui_json_strings(v));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(redact_ui_json_strings).collect()),
        Value::String(s) => Value::String(redact_ui_text(s)),
        other => other.clone(),
    }
}

/// Redige um JSON no cliente (core + regras extras para env/quoted keys).
pub fn redact_ui_json(value: &Value) -> Value {
    redact_ui_json_strings(&podstack_core::redact_json(value))
}

// ---------------------------------------------------------------------------
// Helpers de extração JSON
// ---------------------------------------------------------------------------

/// Procura a primeira chave presente em `obj` (ordem de preferência).
pub fn value_field<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    let obj = value.as_object()?;
    for key in keys {
        if let Some(v) = obj.get(*key) {
            if !v.is_null() {
                return Some(v);
            }
        }
    }
    // fallback case-insensitive
    for key in keys {
        for (k, v) in obj {
            if k.eq_ignore_ascii_case(key) && !v.is_null() {
                return Some(v);
            }
        }
    }
    None
}

pub fn str_field(value: &Value, keys: &[&str]) -> Option<String> {
    let v = value_field(value, keys)?;
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

pub fn u64_field(value: &Value, keys: &[&str]) -> Option<u64> {
    let v = value_field(value, keys)?;
    match v {
        Value::Number(n) => n.as_u64().or_else(|| n.as_f64().map(|f| f.max(0.0) as u64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

pub fn f32_field(value: &Value, keys: &[&str]) -> Option<f32> {
    let v = value_field(value, keys)?;
    match v {
        Value::Number(n) => n.as_f64().map(|f| f as f32),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

pub fn bool_field(value: &Value, keys: &[&str]) -> Option<bool> {
    let v = value_field(value, keys)?;
    match v {
        Value::Bool(b) => Some(*b),
        Value::String(s) => match s.as_str() {
            "true" | "1" | "yes" => Some(true),
            "false" | "0" | "no" => Some(false),
            _ => None,
        },
        Value::Number(n) => Some(n.as_u64().unwrap_or(0) != 0),
        _ => None,
    }
}

pub fn array_field<'a>(value: &'a Value, keys: &[&str]) -> Vec<&'a Value> {
    match value_field(value, keys) {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(Value::Object(map)) => map.values().collect(),
        _ => Vec::new(),
    }
}

fn strings_of(value: &Value, keys: &[&str]) -> Vec<String> {
    match value_field(value, keys) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(s) => Some(s.clone()),
                Value::Object(_) => str_field(item, &["name", "Name", "id"]),
                _ => None,
            })
            .collect(),
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Object(map)) => map.keys().cloned().collect(),
        _ => Vec::new(),
    }
}

/// Extrai a lista de itens de uma resposta de lista (array direto ou objeto
/// com chaves conhecidas, inclusive `data` aninhado).
pub fn extract_items<'a>(result: &'a Value, keys: &[&str]) -> Vec<&'a Value> {
    if let Some(arr) = result.as_array() {
        return arr.iter().collect();
    }
    for key in keys {
        if let Some(v) = value_field(result, &[key]) {
            if let Some(arr) = v.as_array() {
                return arr.iter().collect();
            }
        }
    }
    for key in ["items", "data", "list", "results"] {
        if let Some(v) = value_field(result, &[key]) {
            if let Some(arr) = v.as_array() {
                return arr.iter().collect();
            }
            if let Some(obj) = v.as_object() {
                if let Some(arr) = obj.get("items").and_then(Value::as_array) {
                    return arr.iter().collect();
                }
            }
        }
    }
    Vec::new()
}

pub fn parse_time(value: Option<&Value>) -> Option<DateTime<Utc>> {
    let value = value?;
    match value {
        Value::String(s) => {
            if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
                return Some(dt.with_timezone(&Utc));
            }
            if let Ok(dt) = DateTime::parse_from_rfc2822(s) {
                return Some(dt.with_timezone(&Utc));
            }
            if let Ok(epoch) = s.trim().parse::<i64>() {
                return epoch_to_time(epoch);
            }
            // Formatos comuns do `podman ps`/`Created`: "2026-12-24 12:00:00 +0000 UTC"
            for fmt in ["%Y-%m-%d %H:%M:%S %z", "%Y-%m-%dT%H:%M:%S%.f%z"] {
                if let Ok(dt) = chrono::DateTime::parse_from_str(s, fmt) {
                    return Some(dt.with_timezone(&Utc));
                }
            }
            None
        }
        Value::Number(n) => {
            if let Some(secs) = n.as_i64() {
                if secs > 10_000_000_000 {
                    return Utc.timestamp_millis_opt(secs).single();
                }
                return epoch_to_time(secs);
            }
            n.as_f64().and_then(|f| epoch_to_time(f as i64))
        }
        _ => None,
    }
}

fn epoch_to_time(epoch: i64) -> Option<DateTime<Utc>> {
    if epoch > 10_000_000_000 {
        Utc.timestamp_millis_opt(epoch).single()
    } else {
        Utc.timestamp_opt(epoch, 0).single()
    }
}

fn parse_time_field(value: &Value, keys: &[&str]) -> Option<DateTime<Utc>> {
    parse_time(value_field(value, keys))
}

fn parse_bytes_field(value: &Value, keys: &[&str]) -> Option<u64> {
    let v = value_field(value, keys)?;
    match v {
        Value::Number(n) => n.as_u64().or_else(|| n.as_f64().map(|f| f.max(0.0) as u64)),
        Value::String(s) => parse_human_bytes(s),
        _ => None,
    }
}

/// Interpreta `"4 GiB"`, `"40G"`, `"512 MiB"`, `"1024"`.
pub fn parse_human_bytes(text: &str) -> Option<u64> {
    let raw = text.trim();
    if raw.is_empty() {
        return None;
    }
    let split = raw
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .unwrap_or(raw.len());
    let (num, unit) = raw.split_at(split);
    let number: f64 = num.trim().replace(',', ".").parse().ok()?;
    let unit = unit.trim().to_ascii_lowercase();
    let factor = match unit.as_str() {
        "" | "b" => 1.0,
        "k" | "kb" => 1000.0,
        "ki" | "kib" => 1024.0,
        "m" | "mb" => 1000.0 * 1000.0,
        "mi" | "mib" => 1024.0 * 1024.0,
        "g" | "gb" => 1000.0 * 1000.0 * 1000.0,
        "gi" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" => 1000.0_f64.powi(4),
        "ti" | "tib" => 1024.0_f64.powi(4),
        _ => return None,
    };
    Some((number * factor).max(0.0) as u64)
}

// ---------------------------------------------------------------------------
// Containers
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerState {
    Running,
    Stopped,
    Paused,
    Restarting,
    Starting,
    Stopping,
    Created,
    Error,
    Unknown,
}

impl ContainerState {
    pub fn is_running(self) -> bool {
        matches!(self, ContainerState::Running)
    }

    pub fn is_active(self) -> bool {
        matches!(
            self,
            ContainerState::Running
                | ContainerState::Paused
                | ContainerState::Restarting
                | ContainerState::Starting
                | ContainerState::Stopping
        )
    }

    pub fn label_key(self) -> &'static str {
        match self {
            ContainerState::Running => "Em execução",
            ContainerState::Stopped => "Parado",
            ContainerState::Paused => "Pausado",
            ContainerState::Restarting => "Reiniciando",
            ContainerState::Starting => "Iniciando",
            ContainerState::Stopping => "Parando…",
            ContainerState::Created => "Criado",
            ContainerState::Error => "Erro",
            ContainerState::Unknown => "Desconhecido",
        }
    }

    pub fn from_parts(raw_state: &str, raw_status: &str, exit_code: Option<i32>) -> Self {
        let state = raw_state.trim().to_ascii_lowercase();
        let status = raw_status.trim().to_ascii_lowercase();
        let combined = format!("{state} {status}");
        if combined.contains("error")
            || combined.contains("failed")
            || exit_code.map(|c| c != 0).unwrap_or(false)
        {
            return ContainerState::Error;
        }
        if state.starts_with("paus") || status.contains("paused") {
            return ContainerState::Paused;
        }
        if state.starts_with("restart") || status.contains("restart") {
            return ContainerState::Restarting;
        }
        if state == "running" || state == "up" || status.starts_with("up") {
            return ContainerState::Running;
        }
        if state == "exited" || state == "stopped" || state == "dead" || status.contains("exited") {
            return ContainerState::Stopped;
        }
        if state == "created" || state == "configured" {
            return ContainerState::Created;
        }
        if state.starts_with("stop") || status.contains("stopping") {
            return ContainerState::Stopping;
        }
        if state.starts_with("start") || status.contains("starting") {
            return ContainerState::Starting;
        }
        ContainerState::Unknown
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortMappingVm {
    pub host_ip: String,
    pub host_port: Option<u16>,
    pub container_port: Option<u16>,
    pub protocol: String,
}

impl PortMappingVm {
    pub fn display(&self) -> String {
        let proto = if self.protocol.eq_ignore_ascii_case("udp") {
            "/udp"
        } else {
            ""
        };
        match self.host_port {
            Some(host) => match self.container_port {
                Some(container) => format!("{host}:{container}{proto}"),
                None => format!("{host}{proto}"),
            },
            None => match self.container_port {
                Some(container) => format!("{container}{proto}"),
                None => "—".to_string(),
            },
        }
    }
}

fn parse_protocol(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("udp") {
        "udp".to_string()
    } else {
        "tcp".to_string()
    }
}

fn parse_port_number(raw: &str) -> Option<u16> {
    let trimmed = raw.trim().split('-').next().unwrap_or(raw);
    trimmed.parse::<u16>().ok()
}

fn parse_port_string(raw: &str) -> Option<PortMappingVm> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "—" {
        return None;
    }
    let protocol = parse_protocol(raw);
    let cleaned = raw.split('/').next().unwrap_or(raw);
    if let Some((left, right)) = cleaned.split_once("->") {
        let host_part = left.trim();
        let container_port = parse_port_number(right);
        let host_port = host_part.rsplit(':').next().and_then(parse_port_number);
        let host_ip = host_part
            .rsplit_once(':')
            .map(|(ip, _)| ip.to_string())
            .unwrap_or_default();
        return Some(PortMappingVm {
            host_ip,
            host_port,
            container_port,
            protocol,
        });
    }
    if let Some((host, container)) = cleaned.split_once(':') {
        return Some(PortMappingVm {
            host_ip: String::new(),
            host_port: parse_port_number(host),
            container_port: parse_port_number(container),
            protocol,
        });
    }
    let port = parse_port_number(cleaned)?;
    Some(PortMappingVm {
        host_ip: String::new(),
        host_port: None,
        container_port: Some(port),
        protocol,
    })
}

fn parse_ports(value: &Value, keys: &[&str]) -> Vec<PortMappingVm> {
    let Some(v) = value_field(value, keys) else {
        return Vec::new();
    };
    match v {
        Value::Array(items) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(s) => parse_port_string(s),
                Value::Object(_) => {
                    let container_port = u64_field(
                        item,
                        &[
                            "containerPort",
                            "container_port",
                            "ContainerPort",
                            "guestPort",
                        ],
                    )
                    .map(|n| n as u16);
                    let host_port = u64_field(item, &["hostPort", "host_port", "HostPort", "host"])
                        .map(|n| n as u16);
                    let protocol = str_field(item, &["protocol", "Protocol", "proto"])
                        .map(|p| parse_protocol(&p))
                        .unwrap_or_else(|| "tcp".to_string());
                    if container_port.is_none() && host_port.is_none() {
                        return None;
                    }
                    Some(PortMappingVm {
                        host_ip: str_field(item, &["hostIp", "host_ip", "HostIp", "hostIP"])
                            .unwrap_or_default(),
                        host_port,
                        container_port,
                        protocol,
                    })
                }
                _ => None,
            })
            .collect(),
        Value::String(s) => s
            .split(',')
            .filter_map(|part| parse_port_string(part.trim()))
            .collect(),
        _ => Vec::new(),
    }
}

#[derive(Clone, Debug)]
pub struct ContainerVm {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: ContainerState,
    pub raw_status: String,
    pub exit_code: Option<i32>,
    pub health: Option<String>,
    pub ports: Vec<PortMappingVm>,
    pub project: Option<String>,
    pub networks: Vec<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub command: Option<String>,
    pub labels: BTreeMap<String, String>,
}

impl ContainerVm {
    pub fn short_id(&self) -> String {
        crate::format::short_id(&self.id)
    }

    pub fn ports_summary(&self) -> String {
        if self.ports.is_empty() {
            return "—".to_string();
        }
        self.ports
            .iter()
            .filter_map(|p| {
                p.host_port
                    .map(|host| format!("{host}:{}", p.container_port.unwrap_or_default()))
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn status_label(&self) -> String {
        match self.state {
            ContainerState::Error => match self.exit_code {
                Some(code) if code != 0 => t!("Erro (%{code})", code = code).to_string(),
                _ => t!("Erro").to_string(),
            },
            other => t!(other.label_key()).to_string(),
        }
    }
}

fn extract_exit_code(value: &Value, status: &str) -> Option<i32> {
    if let Some(code) =
        value_field(value, &["exitCode", "ExitCode", "exit_code"]).and_then(|v| v.as_i64())
    {
        return Some(code as i32);
    }
    // "Exited (137) 2 minutes ago"
    let mut rest = status;
    if let Some(idx) = rest.find('(') {
        rest = &rest[idx + 1..];
        if let Some(end) = rest.find(')') {
            if let Ok(code) = rest[..end].trim().parse::<i32>() {
                return Some(code);
            }
        }
    }
    None
}

pub fn parse_container(item: &Value) -> ContainerVm {
    let id = str_field(item, &["id", "Id", "ID", "containerId"]).unwrap_or_default();
    let mut name = str_field(item, &["name", "Name"]).unwrap_or_default();
    if name.is_empty() {
        if let Some(names) = value_field(item, &["names", "Names"]) {
            if let Some(arr) = names.as_array() {
                name = arr
                    .first()
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
            } else if let Some(s) = names.as_str() {
                name = s.to_string();
            }
        }
    }
    name = name.trim_start_matches('/').to_string();
    let image = str_field(item, &["image", "Image", "imageName", "repository"]).unwrap_or_default();
    let raw_status = str_field(item, &["status", "Status", "statusText"]).unwrap_or_default();
    let raw_state = str_field(item, &["state", "State", "status", "Status"]).unwrap_or_default();
    let exit_code = extract_exit_code(item, &raw_status);
    let state = ContainerState::from_parts(&raw_state, &raw_status, exit_code);
    let health = str_field(item, &["health", "Health", "healthStatus"]).or_else(|| {
        let lower = raw_status.to_ascii_lowercase();
        if lower.contains("unhealthy") {
            Some("unhealthy".to_string())
        } else if lower.contains("healthy") {
            Some("healthy".to_string())
        } else if lower.contains("health: starting") {
            Some("starting".to_string())
        } else {
            None
        }
    });
    let mut labels = BTreeMap::new();
    if let Some(Value::Object(map)) = value_field(item, &["labels", "Labels"]) {
        for (k, v) in map {
            labels.insert(k.clone(), v.as_str().unwrap_or_default().to_string());
        }
    }
    let project = str_field(item, &["project", "composeProject", "pod"])
        .or_else(|| labels.get("com.docker.compose.project").cloned())
        .or_else(|| labels.get("io.podman.compose.project").cloned())
        .filter(|p| !p.is_empty());
    let ports = parse_ports(item, &["ports", "Ports", "portMappings"]);
    let networks = strings_of(item, &["networks", "Networks"]);
    let created_at = parse_time_field(
        item,
        &["created", "Created", "createdAt", "created_at", "CreatedAt"],
    );
    let command = match value_field(item, &["command", "Command", "cmd"]) {
        Some(Value::Array(items)) => Some(
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" "),
        ),
        Some(Value::String(s)) => Some(s.clone()),
        _ => None,
    };
    ContainerVm {
        id,
        name,
        image,
        state,
        raw_status,
        exit_code,
        health,
        ports,
        project,
        networks,
        created_at,
        command,
        labels,
    }
}

pub fn parse_containers(result: &Value) -> Vec<ContainerVm> {
    extract_items(result, &["containers", "items", "data"])
        .into_iter()
        .map(parse_container)
        .collect()
}

// ---------------------------------------------------------------------------
// Images
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct ImageVm {
    pub id: String,
    pub repository: String,
    pub tag: String,
    pub tags: Vec<String>,
    pub size_bytes: u64,
    pub containers: usize,
    pub used_by: Vec<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub digest: Option<String>,
}

impl ImageVm {
    pub fn repo_tag(&self) -> String {
        if self.repository.is_empty() {
            return crate::format::short_id(&self.id);
        }
        if self.tag.is_empty() || self.tag == "<none>" {
            self.repository.clone()
        } else {
            format!("{}:{}", self.repository, self.tag)
        }
    }

    pub fn in_use(&self) -> bool {
        self.containers > 0 || !self.used_by.is_empty()
    }
}

fn split_repo_tag(raw: &str) -> (String, String) {
    if raw.starts_with("sha256:") {
        return (raw.to_string(), String::new());
    }
    if let Some((repo, tag)) = raw.rsplit_once(':') {
        if !repo.contains('/') || !tag.contains('/') {
            return (repo.to_string(), tag.to_string());
        }
    }
    (raw.to_string(), "latest".to_string())
}

pub fn parse_image(item: &Value) -> ImageVm {
    let id = str_field(item, &["id", "Id", "ID", "imageId"]).unwrap_or_default();
    let mut tags = strings_of(
        item,
        &["repoTags", "RepoTags", "tags", "Tags", "names", "Names"],
    );
    if tags.is_empty() {
        if let Some(reference) = str_field(item, &["repository", "reference", "repoTag", "name"]) {
            let tag_field = str_field(item, &["tag", "Tag"]).unwrap_or_default();
            if !tag_field.is_empty() && !reference.contains(':') {
                tags.push(format!("{reference}:{tag_field}"));
            } else {
                tags.push(reference);
            }
        }
    }
    let primary = tags.first().cloned().unwrap_or_default();
    let (repository, tag) = split_repo_tag(&primary);
    let used_by = strings_of(item, &["containers", "UsedBy", "usedBy", "Containers"]);
    let containers = u64_field(
        item,
        &[
            "containersCount",
            "containers_count",
            "usage",
            "useCount",
            "Containers",
            "containers",
        ],
    )
    .map(|n| n as usize)
    .unwrap_or(used_by.len());
    let size_bytes =
        parse_bytes_field(item, &["sizeBytes", "size", "Size", "virtualSize"]).unwrap_or(0);
    let created_at = parse_time_field(item, &["created", "Created", "createdAt", "created_at"]);
    let digest = str_field(item, &["digest", "Digest", "digestId"]);
    ImageVm {
        id,
        repository,
        tag,
        tags,
        size_bytes,
        containers,
        used_by,
        created_at,
        digest,
    }
}

pub fn parse_images(result: &Value) -> Vec<ImageVm> {
    extract_items(result, &["images", "items", "data"])
        .into_iter()
        .map(parse_image)
        .collect()
}

// ---------------------------------------------------------------------------
// Volumes e redes
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct VolumeVm {
    pub name: String,
    pub driver: String,
    pub size_bytes: Option<u64>,
    pub mountpoint: Option<String>,
    pub containers: Vec<String>,
    pub links: usize,
    /// `false` quando o engine não conseguiu consultar `/system/df` (links null);
    /// uso desconhecido não pode ser tratado como "sem uso".
    pub usage_known: bool,
    pub created_at: Option<DateTime<Utc>>,
}

impl VolumeVm {
    pub fn in_use(&self) -> bool {
        !self.containers.is_empty() || self.links > 0
    }

    /// Só é seguro considerar o volume sem uso quando o uso é conhecido.
    pub fn is_unused(&self) -> bool {
        self.usage_known && !self.in_use()
    }

    pub fn container_count(&self) -> usize {
        self.containers.len().max(self.links)
    }
}

pub fn parse_volume(item: &Value) -> VolumeVm {
    let name = str_field(item, &["name", "Name", "id", "Id"]).unwrap_or_default();
    let driver = str_field(item, &["driver", "Driver"]).unwrap_or_else(|| "local".to_string());
    let size_bytes =
        parse_bytes_field(item, &["sizeBytes", "size", "Size", "usageData"]).or_else(|| {
            value_field(item, &["usageData", "UsageData"])
                .and_then(|u| parse_bytes_field(u, &["size", "Size"]))
        });
    let mountpoint = str_field(item, &["mountpoint", "Mountpoint", "path"]);
    let containers = strings_of(item, &["containers", "Containers", "usedBy", "UsedBy"]);
    let links = u64_field(item, &["links", "Links"]).unwrap_or(0) as usize;
    let usage_known = match item.get("usageKnown").and_then(Value::as_bool) {
        Some(known) => known,
        // Payloads legados sem usageKnown: links:null sinaliza desconhecido.
        None => !matches!(
            item.get("links").or_else(|| item.get("Links")),
            Some(Value::Null)
        ),
    };
    let created_at = parse_time_field(item, &["created", "Created", "createdAt", "created_at"]);
    VolumeVm {
        name,
        driver,
        size_bytes,
        mountpoint,
        containers,
        links,
        usage_known,
        created_at,
    }
}

pub fn parse_volumes(result: &Value) -> Vec<VolumeVm> {
    extract_items(result, &["volumes", "items", "data"])
        .into_iter()
        .map(parse_volume)
        .collect()
}

#[derive(Clone, Debug)]
pub struct NetworkVm {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub subnet: Option<String>,
    pub gateway: Option<String>,
    pub containers: Vec<String>,
    pub container_count: usize,
    pub created_at: Option<DateTime<Utc>>,
    pub is_default: bool,
}

impl NetworkVm {
    pub fn in_use(&self) -> bool {
        !self.containers.is_empty() || self.container_count > 0
    }

    pub fn connected_count(&self) -> usize {
        self.containers.len().max(self.container_count)
    }
}

fn extract_subnet(item: &Value) -> Option<String> {
    if let Some(s) = str_field(item, &["subnet", "Subnet", "cidr"]) {
        if !s.is_empty() {
            return Some(s);
        }
    }
    if let Some(subnets) = value_field(item, &["subnets", "Subnets"]) {
        if let Some(arr) = subnets.as_array() {
            if let Some(first) = arr.first() {
                if let Some(s) = first
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| str_field(first, &["subnet", "Subnet", "cidr"]))
                {
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
        }
    }
    if let Some(ipam) = value_field(item, &["ipam", "IPAM"]) {
        if let Some(configs) = value_field(ipam, &["config", "Config", "subnets"]) {
            if let Some(arr) = configs.as_array() {
                if let Some(first) = arr.first() {
                    if let Some(s) = str_field(first, &["subnet", "Subnet"]) {
                        if !s.is_empty() {
                            return Some(s);
                        }
                    }
                }
            }
        }
    }
    None
}

pub fn parse_network(item: &Value) -> NetworkVm {
    let id = str_field(item, &["id", "Id", "ID"]).unwrap_or_default();
    let name = str_field(item, &["name", "Name"]).unwrap_or_else(|| id.clone());
    let driver = str_field(item, &["driver", "Driver"]).unwrap_or_else(|| "bridge".to_string());
    let subnet = extract_subnet(item);
    let gateway = str_field(item, &["gateway", "Gateway"]).or_else(|| {
        value_field(item, &["ipam", "IPAM"])
            .and_then(|ipam| value_field(ipam, &["config", "Config"]))
            .and_then(|cfg| cfg.as_array())
            .and_then(|arr| arr.first())
            .and_then(|first| str_field(first, &["gateway", "Gateway"]))
    });
    let containers = strings_of(item, &["containers", "Containers", "usedBy"]);
    let container_count = containers
        .len()
        .max(u64_field(item, &["containers", "Containers"]).unwrap_or(0) as usize);
    let created_at = parse_time_field(item, &["created", "Created", "createdAt", "created_at"]);
    let is_default = bool_field(item, &["default", "isDefault", "IsDefault"]).unwrap_or(false)
        || matches!(name.as_str(), "podman" | "host" | "none");
    NetworkVm {
        id,
        name,
        driver,
        subnet,
        gateway,
        containers,
        container_count,
        created_at,
        is_default,
    }
}

pub fn parse_networks(result: &Value) -> Vec<NetworkVm> {
    extract_items(result, &["networks", "items", "data"])
        .into_iter()
        .map(parse_network)
        .collect()
}

// ---------------------------------------------------------------------------
// Máquinas
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineState {
    Running,
    Stopped,
    Starting,
    Stopping,
    Provisioning,
    Error,
    Unknown,
}

impl MachineState {
    pub fn is_running(self) -> bool {
        self == MachineState::Running
    }

    pub fn is_transitional(self) -> bool {
        matches!(
            self,
            MachineState::Starting | MachineState::Stopping | MachineState::Provisioning
        )
    }

    pub fn label_key(self) -> &'static str {
        match self {
            MachineState::Running => "Em execução",
            MachineState::Stopped => "Parada",
            MachineState::Starting => "Iniciando",
            MachineState::Stopping => "Parando…",
            MachineState::Provisioning => "Provisionando",
            MachineState::Error => "Erro",
            MachineState::Unknown => "Desconhecido",
        }
    }

    pub fn from_parts(raw: &str, running: Option<bool>) -> Self {
        if let Some(true) = running {
            return MachineState::Running;
        }
        if let Some(false) = running {
            return MachineState::Stopped;
        }
        let s = raw.trim().to_ascii_lowercase();
        if s.contains("error") || s.contains("failed") {
            MachineState::Error
        } else if s.starts_with("provision") || s == "creating" {
            MachineState::Provisioning
        } else if s == "running" || s == "up" || s == "ready" {
            MachineState::Running
        } else if s == "stopped" || s == "shutdown" || s == "exited" || s == "created" {
            MachineState::Stopped
        } else if s.starts_with("start") || s.contains("booting") {
            MachineState::Starting
        } else if s.starts_with("stop") || s.contains("shutting") {
            MachineState::Stopping
        } else {
            MachineState::Unknown
        }
    }
}

#[derive(Clone, Debug)]
pub struct MachineVm {
    pub id: String,
    pub name: String,
    pub distro: String,
    pub distro_version: String,
    pub state: MachineState,
    pub raw_status: String,
    pub ssh_host: String,
    pub ssh_port: u16,
    pub user: String,
    pub cpus: u32,
    pub memory_mib: u64,
    pub disk_gib: u64,
    pub disk_used_bytes: Option<u64>,
    pub isolated: bool,
    pub forward_ssh_agent: bool,
    pub created_at: Option<DateTime<Utc>>,
    pub ip: Option<String>,
    pub ssh_agent_running: Option<bool>,
}

impl Default for MachineVm {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            distro: String::new(),
            distro_version: String::new(),
            state: MachineState::Unknown,
            raw_status: String::new(),
            ssh_host: "127.0.0.1".to_string(),
            ssh_port: 2222,
            user: "dev".to_string(),
            cpus: 2,
            memory_mib: 4096,
            disk_gib: 40,
            disk_used_bytes: None,
            isolated: false,
            forward_ssh_agent: false,
            created_at: None,
            ip: None,
            ssh_agent_running: None,
        }
    }
}

impl MachineVm {
    pub fn ssh_target(&self) -> String {
        format!("{}@{}:{}", self.user, self.ssh_host, self.ssh_port)
    }

    pub fn resources_summary(&self) -> String {
        crate::format::format_machine_resources(self.cpus, self.memory_mib, crate::i18n::is_pt_br())
    }

    /// Distro amigável com versão (ex.: `Ubuntu 24.04`).
    pub fn distro_display(&self) -> String {
        crate::format::format_distro(&self.distro, &self.distro_version)
    }

    pub fn effective_id(&self) -> &str {
        if self.id.is_empty() {
            &self.name
        } else {
            &self.id
        }
    }
}

fn parse_distro(item: &Value) -> (String, String) {
    if let Some(distro) = str_field(item, &["distro", "Distro", "os", "image", "release"]) {
        if let Some((name, version)) = distro.split_once(':') {
            return (name.to_string(), version.to_string());
        }
        let version = str_field(item, &["distroVersion", "version", "Version"]).unwrap_or_default();
        return (distro, version);
    }
    (String::new(), String::new())
}

fn parse_machine(item: &Value) -> MachineVm {
    let name = str_field(item, &["name", "Name"]).unwrap_or_default();
    let id = str_field(item, &["id", "Id", "ID"]).unwrap_or_else(|| name.clone());
    let (distro, distro_version) = parse_distro(item);
    let raw_status = str_field(item, &["state", "State", "status", "Status"]).unwrap_or_default();
    let running = bool_field(item, &["running", "isRunning"]);
    let state = MachineState::from_parts(&raw_status, running);
    let ssh = value_field(item, &["ssh", "Ssh", "SSH"]);
    let ssh_host = ssh
        .and_then(|s| str_field(s, &["host", "Host", "bind", "address"]))
        .or_else(|| str_field(item, &["sshHost", "host", "ipAddress"]))
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let ssh_port = ssh
        .and_then(|s| u64_field(s, &["port", "Port"]))
        .or_else(|| u64_field(item, &["sshPort", "port"]))
        .unwrap_or(2222) as u16;
    let user = ssh
        .and_then(|s| str_field(s, &["user", "User", "username"]))
        .or_else(|| str_field(item, &["user", "User", "username", "sshUser", "ssh_user"]))
        .unwrap_or_else(|| "dev".to_string());
    let cpus = u64_field(item, &["cpus", "Cpus", "vcpus", "cpu"])
        .or_else(|| {
            value_field(item, &["resources", "Resources"])
                .and_then(|r| u64_field(r, &["cpus", "Cpus", "vcpus"]))
        })
        .unwrap_or(2) as u32;
    let memory_mib = parse_bytes_field(item, &["memoryBytes", "memory", "Memory"])
        .map(|bytes| {
            if bytes > 1024 * 1024 {
                (bytes / (1024 * 1024)).max(1024)
            } else if let Some(mib) = u64_field(item, &["memoryMiB", "memoryMib", "memMiB"]) {
                mib
            } else {
                bytes.max(1024)
            }
        })
        .or_else(|| u64_field(item, &["memoryMib", "memoryMiB"]))
        .unwrap_or(4096);
    let disk_gib = parse_bytes_field(item, &["diskBytes", "disk", "Disk"])
        .map(|bytes| {
            if bytes > 1024 * 1024 * 1024 {
                (bytes / (1024 * 1024 * 1024)).max(1)
            } else if let Some(gib) = u64_field(item, &["diskGiB", "diskGib"]) {
                gib
            } else {
                bytes.max(1)
            }
        })
        .or_else(|| u64_field(item, &["diskGib", "diskGiB"]))
        .unwrap_or(40);
    let disk_used_bytes = parse_bytes_field(item, &["diskUsedBytes", "diskUsed"]);
    let isolated = bool_field(item, &["isolated", "Isolated", "isolatedNetwork"]).unwrap_or(false);
    let forward_ssh_agent = bool_field(
        item,
        &["forwardSshAgent", "forwardAgent", "ForwardSshAgent"],
    )
    .unwrap_or(false);
    let created_at = parse_time_field(item, &["created", "Created", "createdAt", "created_at"]);
    let ip = str_field(item, &["ip", "ipAddress", "IpAddress"]);
    let ssh_agent_running = bool_field(item, &["sshAgentRunning", "agentRunning"]);
    MachineVm {
        id,
        name,
        distro,
        distro_version,
        state,
        raw_status,
        ssh_host,
        ssh_port,
        user,
        cpus,
        memory_mib,
        disk_gib,
        disk_used_bytes,
        isolated,
        forward_ssh_agent,
        created_at,
        ip,
        ssh_agent_running,
    }
}

/// Constrói uma máquina a partir de `machines/get` (objeto direto ou `{machine}`).
pub fn parse_machine_from_get(value: &Value, id: &str) -> MachineVm {
    let obj = value_field(value, &["machine", "data"]).unwrap_or(value);
    let mut machine = parse_machine(obj);
    if machine.id.is_empty() {
        machine.id = id.to_string();
    }
    if machine.name.is_empty() {
        machine.name = id.to_string();
    }
    machine
}

pub fn parse_machines(result: &Value) -> Vec<MachineVm> {
    extract_items(result, &["machines", "items", "data"])
        .into_iter()
        .map(parse_machine)
        .collect()
}

// ---------------------------------------------------------------------------
// Stats, logs, arquivos, portas e snapshots
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct StatsVm {
    pub cpu_percent: f32,
    pub mem_used_bytes: u64,
    pub mem_limit_bytes: u64,
    pub net_rx_bytes: u64,
    pub net_tx_bytes: u64,
    pub disk_read_bytes: u64,
    pub disk_write_bytes: u64,
    pub cpu_samples: Vec<f32>,
    pub mem_samples: Vec<f32>,
    pub net_samples: Vec<f32>,
    pub disk_samples: Vec<f32>,
    pub paused: bool,
}

impl StatsVm {
    pub fn push_cpu_sample(&mut self, value: f32) {
        push_sample(&mut self.cpu_samples, value);
    }

    pub fn push_mem_percent(&mut self) {
        let pct = self.mem_percent();
        push_sample(&mut self.mem_samples, pct);
    }

    pub fn mem_percent(&self) -> f32 {
        if self.mem_limit_bytes == 0 {
            0.0
        } else {
            (self.mem_used_bytes as f32 / self.mem_limit_bytes as f32) * 100.0
        }
    }
}

fn push_sample(samples: &mut Vec<f32>, value: f32) {
    if !value.is_finite() {
        return;
    }
    samples.push(value.max(0.0));
    if samples.len() > 60 {
        let excess = samples.len() - 60;
        samples.drain(0..excess);
    }
}

fn network_io_totals(item: &Value) -> (u64, u64) {
    let mut rx = 0u64;
    let mut tx = 0u64;
    let Some(network) = value_field(item, &["Network", "network"]) else {
        return (0, 0);
    };
    let interfaces: Vec<&Value> = match network {
        Value::Object(map) => map.values().collect(),
        Value::Array(items) => items.iter().collect(),
        _ => Vec::new(),
    };
    for iface in interfaces {
        let Some(obj) = iface.as_object() else {
            continue;
        };
        for key in ["RxBytes", "rxBytes", "rx_bytes"] {
            if let Some(value) = obj.get(key) {
                rx = rx.saturating_add(
                    value
                        .as_u64()
                        .or_else(|| value.as_f64().map(|v| v.max(0.0) as u64))
                        .unwrap_or(0),
                );
            }
        }
        for key in ["TxBytes", "txBytes", "tx_bytes"] {
            if let Some(value) = obj.get(key) {
                tx = tx.saturating_add(
                    value
                        .as_u64()
                        .or_else(|| value.as_f64().map(|v| v.max(0.0) as u64))
                        .unwrap_or(0),
                );
            }
        }
    }
    (rx, tx)
}

fn unwrap_stats_item(item: &Value) -> &Value {
    if let Some(arr) = item.as_array() {
        if let Some(first) = arr.first() {
            return unwrap_stats_item(first);
        }
        return item;
    }
    if let Some(value) = value_field(item, &["Stats", "stats"]) {
        match value {
            Value::Array(arr) => {
                if let Some(first) = arr.first() {
                    return first;
                }
            }
            Value::Object(_) => return value,
            _ => {}
        }
    }
    item
}

pub fn parse_stats(item: &Value) -> StatsVm {
    let item = unwrap_stats_item(item);
    let cpu_percent =
        f32_field(
            item,
            &[
                "cpuPercent",
                "cpu_percent",
                "CPU",
                "AvgCPU",
                "CPUPerc",
                "cpu",
            ],
        )
        .or_else(|| {
            f32_field(item, &["cpuUsagePercent", "cpuUsage"]).map(|v| {
                if v <= 1.0 {
                    v * 100.0
                } else {
                    v
                }
            })
        })
        .unwrap_or(0.0);
    let mem_used_bytes = parse_bytes_field(
        item,
        &[
            "memUsedBytes",
            "memoryUsedBytes",
            "memUsageBytes",
            "MemUsage",
            "memUsage",
            "memoryUsage",
            "memUsed",
            "usage",
        ],
    )
    .unwrap_or(0);
    let mem_limit_bytes = parse_bytes_field(
        item,
        &[
            "memLimitBytes",
            "memoryLimitBytes",
            "MemLimit",
            "memLimit",
            "MemTotal",
            "limit",
        ],
    )
    .unwrap_or(0);
    let (net_rx_network, net_tx_network) = network_io_totals(item);
    let net_rx_bytes = parse_bytes_field(
        item,
        &[
            "netRxBytes",
            "networkRxBytes",
            "NetInput",
            "netInput",
            "rxBytes",
            "netIn",
        ],
    )
    .unwrap_or(0)
    .max(net_rx_network);
    let net_tx_bytes = parse_bytes_field(
        item,
        &[
            "netTxBytes",
            "networkTxBytes",
            "NetOutput",
            "netOutput",
            "txBytes",
            "netOut",
        ],
    )
    .unwrap_or(0)
    .max(net_tx_network);
    let disk_read_bytes = parse_bytes_field(
        item,
        &[
            "diskReadBytes",
            "blockReadBytes",
            "BlockInput",
            "blockInput",
            "diskRead",
        ],
    )
    .unwrap_or(0);
    let disk_write_bytes = parse_bytes_field(
        item,
        &[
            "diskWriteBytes",
            "blockWriteBytes",
            "BlockOutput",
            "blockOutput",
            "diskWrite",
        ],
    )
    .unwrap_or(0);
    let mut stats = StatsVm {
        cpu_percent,
        mem_used_bytes,
        mem_limit_bytes,
        net_rx_bytes,
        net_tx_bytes,
        disk_read_bytes,
        disk_write_bytes,
        ..StatsVm::default()
    };
    stats.push_cpu_sample(cpu_percent);
    stats.push_mem_percent();
    if stats.net_rx_bytes + stats.net_tx_bytes > 0 {
        push_sample(
            &mut stats.net_samples,
            (stats.net_rx_bytes + stats.net_tx_bytes) as f32,
        );
    }
    if stats.disk_read_bytes + stats.disk_write_bytes > 0 {
        push_sample(
            &mut stats.disk_samples,
            (stats.disk_read_bytes + stats.disk_write_bytes) as f32,
        );
    }
    stats
}

pub fn parse_stats_result(result: &Value, previous: Option<&StatsVm>) -> StatsVm {
    let item = extract_items(result, &["stats", "samples", "items"])
        .into_iter()
        .last()
        .unwrap_or(result);
    let mut stats = parse_stats(item);
    if let Some(prev) = previous {
        stats.cpu_samples = prev.cpu_samples.clone();
        stats.mem_samples = prev.mem_samples.clone();
        stats.net_samples = prev.net_samples.clone();
        stats.disk_samples = prev.disk_samples.clone();
        stats.push_cpu_sample(stats.cpu_percent);
        stats.push_mem_percent();
        if stats.net_rx_bytes + stats.net_tx_bytes > 0 {
            push_sample(
                &mut stats.net_samples,
                (stats.net_rx_bytes + stats.net_tx_bytes) as f32,
            );
        }
        if stats.disk_read_bytes + stats.disk_write_bytes > 0 {
            push_sample(
                &mut stats.disk_samples,
                (stats.disk_read_bytes + stats.disk_write_bytes) as f32,
            );
        }
    }
    stats
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogStream {
    Stdout,
    Stderr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    pub stream: LogStream,
    pub text: String,
    pub timestamp: Option<DateTime<Utc>>,
}

pub fn parse_log_line_text(line: &str) -> LogLine {
    let lower = line.to_ascii_lowercase();
    let _ = lower;
    LogLine {
        stream: LogStream::Stdout,
        text: redact_ui_text(line),
        timestamp: None,
    }
}

pub fn parse_logs(result: &Value) -> Vec<LogLine> {
    let mut lines = Vec::new();
    if let Some(s) = result.as_str() {
        for line in s.lines() {
            lines.push(LogLine {
                stream: LogStream::Stdout,
                text: redact_ui_text(line),
                timestamp: None,
            });
        }
    } else if let Some(v) = value_field(result, &["logs", "lines", "entries", "items", "data"]) {
        match v {
            Value::String(s) => {
                for line in s.lines() {
                    lines.push(LogLine {
                        stream: LogStream::Stdout,
                        text: redact_ui_text(line),
                        timestamp: None,
                    });
                }
            }
            Value::Array(items) => {
                for item in items {
                    match item {
                        Value::String(s) => lines.push(LogLine {
                            stream: LogStream::Stdout,
                            text: redact_ui_text(s),
                            timestamp: None,
                        }),
                        Value::Object(_) => {
                            let text = redact_ui_text(
                                &str_field(item, &["line", "text", "message", "msg"])
                                    .unwrap_or_default(),
                            );
                            let stream = if str_field(item, &["stream", "source"])
                                .map(|s| s.to_ascii_lowercase().contains("err"))
                                .unwrap_or(false)
                            {
                                LogStream::Stderr
                            } else {
                                LogStream::Stdout
                            };
                            let timestamp =
                                parse_time_field(item, &["ts", "timestamp", "time", "at"]);
                            lines.push(LogLine {
                                stream,
                                text,
                                timestamp,
                            });
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    } else if let Some(arr) = result.as_array() {
        for item in arr {
            match item {
                Value::String(s) => lines.push(LogLine {
                    stream: LogStream::Stdout,
                    text: redact_ui_text(s),
                    timestamp: None,
                }),
                Value::Object(_) => {
                    let text = redact_ui_text(
                        &str_field(item, &["line", "text", "message", "msg"]).unwrap_or_default(),
                    );
                    let stream = if str_field(item, &["stream", "source"])
                        .map(|s| s.to_ascii_lowercase().contains("err"))
                        .unwrap_or(false)
                    {
                        LogStream::Stderr
                    } else {
                        LogStream::Stdout
                    };
                    let timestamp = parse_time_field(item, &["ts", "timestamp", "time", "at"]);
                    lines.push(LogLine {
                        stream,
                        text,
                        timestamp,
                    });
                }
                _ => {}
            }
        }
    } else if let Some(s) = str_field(result, &["delta", "output"]) {
        for line in s.lines() {
            lines.push(LogLine {
                stream: LogStream::Stdout,
                text: redact_ui_text(line),
                timestamp: None,
            });
        }
    }
    const MAX_LINES: usize = 10_000;
    if lines.len() > MAX_LINES {
        let excess = lines.len() - MAX_LINES;
        lines.drain(0..excess);
    }
    lines
}

#[derive(Clone, Debug, Default)]
pub struct ContainerInspectVm {
    pub raw_pretty: String,
    pub env: Vec<String>,
    pub mounts: Vec<String>,
    pub network_mode: Option<String>,
    pub restart_policy: Option<String>,
    pub created: Option<DateTime<Utc>>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub command: Option<String>,
    pub entrypoint: Option<String>,
    pub workdir: Option<String>,
    pub user: Option<String>,
    pub ip_address: Option<String>,
    pub health: Option<String>,
}

pub fn parse_container_inspect(result: &Value) -> ContainerInspectVm {
    let obj = value_field(result, &["json", "inspect", "container", "data"]).unwrap_or(result);
    let config = value_field(obj, &["Config", "config"]).unwrap_or(obj);
    let state = value_field(obj, &["State", "state"]).unwrap_or(obj);
    let mut env = Vec::new();
    if let Some(Value::Array(items)) = value_field(config, &["Env", "env"]) {
        for item in items {
            if let Some(s) = item.as_str() {
                // Redige segredos óbvios na exibição de env.
                env.push(redact_env_line(s));
            }
        }
    }
    let mut mounts = Vec::new();
    if let Some(Value::Array(items)) = value_field(obj, &["Mounts", "mounts"]) {
        for item in items {
            let src = str_field(item, &["Source", "source"]).unwrap_or_default();
            let dst =
                str_field(item, &["Destination", "destination", "Target"]).unwrap_or_default();
            let ro = bool_field(item, &["RW", "rw"])
                .map(|rw| !rw)
                .unwrap_or(false);
            if !dst.is_empty() {
                mounts.push(if ro {
                    format!("{src}:{dst}:ro")
                } else {
                    format!("{src}:{dst}")
                });
            }
        }
    }
    let ip_address = value_field(obj, &["NetworkSettings", "networkSettings"])
        .and_then(|ns| value_field(ns, &["IPAddress", "ipAddress"]))
        .and_then(Value::as_str)
        .map(str::to_string);
    let redacted = redact_ui_json(obj);
    ContainerInspectVm {
        raw_pretty: serde_json::to_string_pretty(&redacted).unwrap_or_default(),
        env,
        mounts,
        network_mode: str_field(obj, &["NetworkMode", "networkMode"])
            .or_else(|| str_field(config, &["NetworkMode"])),
        restart_policy: value_field(config, &["RestartPolicy", "restartPolicy"])
            .and_then(|rp| str_field(rp, &["Name", "name"])),
        created: parse_time_field(obj, &["Created", "created"]),
        started_at: parse_time_field(state, &["StartedAt", "startedAt"]),
        finished_at: parse_time_field(state, &["FinishedAt", "finishedAt"]),
        command: match value_field(config, &["Cmd", "cmd", "Command"]) {
            Some(Value::Array(items)) => Some(
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            Some(Value::String(s)) => Some(s.clone()),
            _ => None,
        },
        entrypoint: value_field(config, &["Entrypoint", "entrypoint"]).map(|v| match v {
            Value::Array(items) => items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" "),
            Value::String(s) => s.clone(),
            _ => String::new(),
        }),
        workdir: str_field(config, &["WorkingDir", "workingDir", "workdir"]),
        user: str_field(config, &["User", "user"]),
        ip_address,
        health: value_field(state, &["Health", "health"])
            .and_then(|h| str_field(h, &["Status", "status"])),
    }
}

fn redact_env_line(line: &str) -> String {
    let key = line.split('=').next().unwrap_or("");
    let sensitive = ["PASSWORD", "SECRET", "TOKEN", "KEY", "AUTH", "CREDENTIAL"];
    let upper = key.to_ascii_uppercase();
    if sensitive.iter().any(|needle| upper.contains(needle)) {
        if let Some((key, _)) = line.split_once('=') {
            return format!("{key}=••••");
        }
    }
    line.to_string()
}

#[derive(Clone, Debug, Default)]
pub struct FileEntryVm {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: Option<u64>,
    pub modified: Option<DateTime<Utc>>,
}

pub fn parse_files(result: &Value, current_path: &str) -> Vec<FileEntryVm> {
    extract_items(result, &["files", "entries", "items"])
        .into_iter()
        .map(|item| {
            let name = str_field(item, &["name", "Name"]).unwrap_or_default();
            let kind = str_field(item, &["type", "Type", "kind"]).unwrap_or_default();
            let is_dir = bool_field(item, &["isDir", "is_dir", "directory", "IsDir"])
                .unwrap_or_else(|| kind.eq_ignore_ascii_case("dir") || name.ends_with('/'));
            let path = str_field(item, &["path", "Path"]).unwrap_or_else(|| {
                if current_path.is_empty() || current_path == "/" {
                    format!("/{name}")
                } else {
                    format!("{}/{}", current_path.trim_end_matches('/'), name)
                }
            });
            let size_bytes = parse_bytes_field(item, &["size", "Size", "sizeBytes"]);
            let modified = parse_time_field(item, &["modified", "mtime", "ModTime", "modifiedAt"]);
            FileEntryVm {
                name: name.trim_end_matches('/').to_string(),
                path,
                is_dir,
                size_bytes,
                modified,
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachinePortVm {
    pub host_port: u16,
    pub guest_port: u16,
    pub protocol: String,
    pub bind_lan: bool,
    pub label: String,
}

impl MachinePortVm {
    pub fn bind_label(&self) -> &'static str {
        if self.bind_lan {
            "LAN"
        } else {
            "localhost"
        }
    }
}

pub fn parse_machine_ports(result: &Value) -> Vec<MachinePortVm> {
    extract_items(result, &["ports", "items", "data"])
        .into_iter()
        .filter_map(|item| {
            let host_port = u64_field(item, &["hostPort", "host_port", "host"])? as u16;
            let guest_port = u64_field(item, &["guestPort", "guest_port", "guest", "machinePort"])
                .unwrap_or(host_port as u64) as u16;
            let protocol =
                str_field(item, &["protocol", "proto"]).unwrap_or_else(|| "tcp".to_string());
            let bind_lan = bool_field(item, &["bindLan", "lan", "exposeLan"]).unwrap_or(false);
            let label = str_field(item, &["label", "name"]).unwrap_or_default();
            Some(MachinePortVm {
                host_port,
                guest_port,
                protocol,
                bind_lan,
                label,
            })
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct SnapshotVm {
    pub id: String,
    pub name: String,
    pub created_at: Option<DateTime<Utc>>,
    pub size_bytes: Option<u64>,
    pub current: bool,
}

pub fn parse_snapshots(result: &Value) -> Vec<SnapshotVm> {
    extract_items(result, &["snapshots", "items", "data"])
        .into_iter()
        .map(|item| {
            let name = str_field(item, &["name", "Name"]).unwrap_or_default();
            let id = str_field(item, &["id", "Id", "ID"]).unwrap_or_else(|| name.clone());
            SnapshotVm {
                id,
                name,
                created_at: parse_time_field(item, &["created", "createdAt", "date", "ts", "time"]),
                size_bytes: parse_bytes_field(item, &["sizeBytes", "size"]),
                current: bool_field(item, &["current", "isCurrent", "active"]).unwrap_or(false),
            }
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
pub struct MachineDetailVm {
    pub machine: MachineVm,
    pub stats: Option<StatsVm>,
    pub ports: Vec<MachinePortVm>,
    pub snapshots: Vec<SnapshotVm>,
    pub console_logs: Vec<LogLine>,
    pub files: Vec<FileEntryVm>,
    pub files_path: String,
    pub ssh_command: String,
}

pub fn parse_machine_detail(machine: MachineVm, result: &Value) -> MachineDetailVm {
    let obj = value_field(result, &["machine", "detail", "data"]).unwrap_or(result);
    let mut updated = parse_machine(obj);
    // Preserva campos da lista quando o detalhe não os repete.
    if updated.name.is_empty() {
        updated.name = machine.name.clone();
    }
    if updated.id.is_empty() {
        updated.id = machine.id.clone();
    }
    if updated.distro.is_empty() {
        updated.distro = machine.distro.clone();
    }
    if updated.distro_version.is_empty() {
        updated.distro_version = machine.distro_version.clone();
    }
    if updated.created_at.is_none() {
        updated.created_at = machine.created_at;
    }
    if updated.disk_used_bytes.is_none() {
        updated.disk_used_bytes = machine.disk_used_bytes;
    }
    let stats = value_field(result, &["stats", "Stats"]).map(parse_stats);
    let ports = parse_machine_ports(result);
    let snapshots = parse_snapshots(result);
    let console_logs = value_field(result, &["console", "logs", "consoleLogs"])
        .map(parse_logs)
        .unwrap_or_default();
    let files = value_field(result, &["files", "Files"])
        .map(|f| parse_files(f, "/"))
        .unwrap_or_default();
    let files_path = str_field(result, &["filesPath", "path"]).unwrap_or_else(|| "/".to_string());
    let ssh_command = str_field(result, &["sshCommand", "ssh"]).unwrap_or_else(|| {
        format!(
            "ssh -p {} {}@{}",
            updated.ssh_port, updated.user, updated.ssh_host
        )
    });
    MachineDetailVm {
        machine: updated,
        stats,
        ports,
        snapshots,
        console_logs,
        files,
        files_path,
        ssh_command,
    }
}

// ---------------------------------------------------------------------------
// Agentes, política, aprovações, conexões e auditoria
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct PolicyVm {
    pub mode: PolicyMode,
    pub trust_destructive: bool,
    pub exec_enabled: bool,
    pub files_enabled: bool,
    pub server_enabled: bool,
    pub server_running: bool,
    pub approval_timeout_secs: u64,
    pub retention_days: u64,
    pub allow_rootful: bool,
    pub rootful: bool,
}

impl Default for PolicyVm {
    fn default() -> Self {
        Self {
            mode: PolicyMode::Trusted,
            trust_destructive: false,
            exec_enabled: true,
            files_enabled: true,
            server_enabled: false,
            server_running: false,
            approval_timeout_secs: 120,
            retention_days: 30,
            allow_rootful: false,
            rootful: false,
        }
    }
}

impl PolicyVm {
    pub fn is_full_access(&self) -> bool {
        self.mode == PolicyMode::Trusted
    }

    pub fn is_read_only(&self) -> bool {
        self.mode == PolicyMode::ReadOnly
    }

    pub fn mode_label_key(&self) -> &'static str {
        match self.mode {
            PolicyMode::ReadOnly => "Somente leitura",
            PolicyMode::Ask => "Confirmar mutações",
            PolicyMode::Trusted => "Liberar tudo",
        }
    }

    pub fn mode_key(&self) -> &'static str {
        match self.mode {
            PolicyMode::ReadOnly => "read-only",
            PolicyMode::Ask => "ask",
            PolicyMode::Trusted => "trusted",
        }
    }
}

pub fn policy_from_settings(values: &Map<String, Value>) -> PolicyVm {
    let string = |key: &str| values.get(key).and_then(Value::as_str).map(str::to_string);
    let boolean = |key: &str| values.get(key).and_then(Value::as_bool);
    let number = |key: &str| values.get(key).and_then(Value::as_u64);
    let mode = match string("agent.policy").as_deref() {
        Some("read-only") => PolicyMode::ReadOnly,
        Some("ask") => PolicyMode::Ask,
        Some("trusted") => PolicyMode::Trusted,
        _ => PolicyMode::Trusted,
    };
    let server_enabled = boolean("agent.mcp.enabled").unwrap_or(false);
    PolicyVm {
        mode,
        trust_destructive: boolean("agent.trustDestructive").unwrap_or(false),
        exec_enabled: boolean("agent.exec.enabled").unwrap_or(true),
        files_enabled: boolean("agent.files.enabled").unwrap_or(true),
        server_enabled,
        server_running: server_enabled,
        approval_timeout_secs: number("agent.approval.timeoutSeconds").unwrap_or(120),
        retention_days: number("agent.audit.retentionDays").unwrap_or(30),
        allow_rootful: boolean("agent.allowRootful").unwrap_or(false),
        rootful: string("engine.mode").as_deref() == Some("rootful"),
    }
}

#[derive(Clone, Debug)]
pub struct ApprovalVm {
    pub id: String,
    pub client: String,
    pub session: String,
    pub capability: String,
    pub action_label: String,
    pub target: String,
    pub risk: RiskClass,
    pub summary: String,
    pub args_preview: String,
    pub command: Option<String>,
    pub expires_at: DateTime<Utc>,
    pub created_at: Option<DateTime<Utc>>,
}

impl ApprovalVm {
    pub fn remaining_secs(&self, now: DateTime<Utc>) -> i64 {
        (self.expires_at - now).num_seconds().max(0)
    }

    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        now >= self.expires_at
    }

    /// Class 2+ exige diálogo modal; classe 1 usa cartão persistente.
    pub fn is_destructive(&self) -> bool {
        self.risk >= RiskClass::Destructive
    }

    pub fn agent_identity(&self) -> String {
        if self.session.is_empty() {
            self.client.clone()
        } else {
            format!("{} · {}", self.client, self.session)
        }
    }

    pub fn allow_label_key(&self) -> &'static str {
        if self.is_destructive() {
            "Permitir remoção"
        } else {
            "Permitir"
        }
    }

    pub fn title(&self) -> String {
        if self.target.trim().is_empty() {
            t!(
                "O agente “%{client}” quer %{action}",
                client = self.client,
                action = self.action_label
            )
            .to_string()
        } else {
            t!(
                "O agente “%{client}” quer %{action} %{target}",
                client = self.client,
                action = self.action_label,
                target = self.target
            )
            .to_string()
        }
    }

    pub fn from_request(request: &ApprovalRequest, now: DateTime<Utc>) -> Self {
        let expires_at = parse_time(Some(&Value::String(request.expires_at.clone())))
            .unwrap_or(now + chrono::Duration::seconds(120));
        let args_preview = request
            .args
            .get("preview")
            .and_then(Value::as_str)
            .map(redact_ui_text)
            .unwrap_or_else(|| redact_ui_json(&request.args).to_string());
        ApprovalVm {
            id: request.id.clone(),
            client: request.client.clone(),
            session: String::new(),
            capability: request.capability.clone(),
            action_label: human_action_label(&request.capability, &request.summary),
            target: request.summary.clone(),
            risk: request.risk,
            summary: request.summary.clone(),
            args_preview,
            command: None,
            expires_at,
            created_at: None,
        }
    }
}

pub fn parse_risk(value: Option<&Value>) -> RiskClass {
    match value {
        Some(Value::Number(n)) => match n.as_u64().unwrap_or(2) {
            0 => RiskClass::Read,
            1 => RiskClass::Mutate,
            2 => RiskClass::Destructive,
            3 => RiskClass::HighRisk,
            _ => RiskClass::Privileged,
        },
        Some(Value::String(s)) => match s.to_ascii_lowercase().replace('-', "_").as_str() {
            "read" | "read_only" | "readonly" => RiskClass::Read,
            "mutate" | "mutation" | "reversible" => RiskClass::Mutate,
            "destructive" => RiskClass::Destructive,
            "high_risk" | "highrisk" => RiskClass::HighRisk,
            "privileged" | "admin" | "administration" => RiskClass::Privileged,
            // Desconhecido: trata como destrutivo (seguro: exige diálogo).
            _ => RiskClass::Destructive,
        },
        _ => RiskClass::Destructive,
    }
}

/// Rótulo humano derivado da capability (fallback para a própria string).
pub fn human_action_label(capability: &str, fallback: &str) -> String {
    let cap = capability.to_ascii_lowercase();
    let label = match cap.as_str() {
        "containers.remove" | "container.remove" | "containers.rm" => {
            t!("remover um container").to_string()
        }
        "containers.start" | "container.start" => t!("iniciar um container").to_string(),
        "containers.stop" | "container.stop" => t!("parar um container").to_string(),
        "containers.restart" | "container.restart" => t!("reiniciar um container").to_string(),
        "containers.create" | "container.create" => t!("criar um container").to_string(),
        "containers.exec" | "container.exec" => t!("executar um comando no container").to_string(),
        "images.pull" | "image.pull" => t!("puxar uma imagem").to_string(),
        "images.remove" | "image.remove" | "images.rm" => t!("remover uma imagem").to_string(),
        "images.prune" | "image.prune" => t!("limpar imagens sem uso").to_string(),
        "volumes.remove" | "volume.remove" | "volumes.rm" => t!("remover um volume").to_string(),
        "volumes.prune" | "volume.prune" => t!("limpar volumes sem uso").to_string(),
        "networks.remove" | "network.remove" | "networks.rm" => t!("remover uma rede").to_string(),
        "machines.delete" | "machine.delete" => t!("excluir uma máquina").to_string(),
        "machines.start" | "machine.start" => t!("iniciar uma máquina").to_string(),
        "machines.stop" | "machine.stop" => t!("parar uma máquina").to_string(),
        "machines.create" | "machine.create" => t!("criar uma máquina").to_string(),
        "machines.exec" | "machine.exec" => t!("executar um comando na máquina").to_string(),
        "machines.files.upload" | "machines.files.download" => {
            t!("transferir um arquivo").to_string()
        }
        "machines.ports.set" => t!("alterar portas encaminhadas").to_string(),
        "machines.snapshots.restore" => t!("restaurar um snapshot").to_string(),
        "machines.snapshots.remove" => t!("remover um snapshot").to_string(),
        _ => {
            if fallback.trim().is_empty() {
                capability.to_string()
            } else {
                fallback.to_string()
            }
        }
    };
    label
}

pub fn parse_approvals(result: &Value, now: DateTime<Utc>) -> Vec<ApprovalVm> {
    extract_items(result, &["approvals", "pending", "items", "data"])
        .into_iter()
        .filter_map(|item| parse_approval(item, now))
        .collect()
}

pub fn parse_approval(item: &Value, now: DateTime<Utc>) -> Option<ApprovalVm> {
    let id = str_field(item, &["id", "approvalId", "requestId"])?;
    let client = str_field(item, &["client", "clientName", "agent", "tool"])
        .unwrap_or_else(|| "Agente".to_string());
    let session = str_field(item, &["session", "sessionId", "sessionShort"]).unwrap_or_default();
    let session = if session.len() == 36 && session.contains('-') {
        session.chars().take(4).collect()
    } else {
        session
    };
    let capability =
        str_field(item, &["capability", "tool", "action", "method"]).unwrap_or_default();
    let risk = parse_risk(value_field(item, &["risk", "riskClass"]));
    let target = str_field(item, &["target", "resource", "targetLabel"]).unwrap_or_default();
    let summary = str_field(item, &["summary", "description", "title"]).unwrap_or_default();
    let action_label = str_field(item, &["actionLabel", "action_label", "label"])
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| human_action_label(&capability, &summary));
    let action_label = if action_label.starts_with("O agente") || action_label.starts_with("Agent")
    {
        human_action_label(&capability, &summary)
    } else {
        action_label
    };
    let args_preview =
        match value_field(item, &["argsPreview", "args_preview", "args", "arguments"]) {
            Some(Value::String(s)) => redact_ui_text(s),
            Some(v) => redact_ui_json(v).to_string(),
            None => "{}".to_string(),
        };
    let command = str_field(item, &["command", "cli", "cliCommand"]).map(|c| redact_ui_text(&c));
    let expires_at = parse_time_field(item, &["expiresAt", "expires_at", "deadline"])
        .unwrap_or_else(|| now + chrono::Duration::seconds(120));
    let created_at = parse_time_field(item, &["createdAt", "created_at", "requestedAt"]);
    Some(ApprovalVm {
        id,
        client,
        session,
        capability,
        action_label,
        target,
        risk,
        summary,
        args_preview,
        command,
        expires_at,
        created_at,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionScope {
    Read,
    Confirm,
    Full,
}

impl ConnectionScope {
    pub fn parse_scope(raw: &str) -> Self {
        match raw.to_ascii_lowercase().as_str() {
            "read" | "read-only" | "readonly" | "read_only" => ConnectionScope::Read,
            "full" | "trusted" | "admin" => ConnectionScope::Full,
            _ => ConnectionScope::Confirm,
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            ConnectionScope::Read => "Leitura",
            ConnectionScope::Confirm => "Confirmar",
            ConnectionScope::Full => "Total",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ConnectionVm {
    pub id: String,
    pub client: String,
    pub session: String,
    pub since: Option<DateTime<Utc>>,
    pub last_action: String,
    pub last_activity_at: Option<DateTime<Utc>>,
    pub scope: ConnectionScope,
    pub calls_allowed: u64,
    pub calls_denied: u64,
    pub pid: Option<u32>,
}

impl ConnectionVm {
    pub fn short_session(&self) -> String {
        if self.session.is_empty() {
            "—".to_string()
        } else {
            self.session.chars().take(4).collect()
        }
    }

    pub fn identity(&self) -> String {
        format!("{} · {}", self.client, self.short_session())
    }
}

pub fn parse_connections(result: &Value) -> Vec<ConnectionVm> {
    extract_items(result, &["connections", "sessions", "items", "data"])
        .into_iter()
        .map(|item| {
            let session =
                str_field(item, &["session", "sessionId", "token", "id"]).unwrap_or_default();
            let id = str_field(item, &["id", "connectionId", "sessionId"])
                .unwrap_or_else(|| session.clone());
            let client = str_field(item, &["client", "clientName", "agent"])
                .unwrap_or_else(|| "Agente".to_string());
            let scope = ConnectionScope::parse_scope(
                &str_field(item, &["scope", "policy", "mode"]).unwrap_or_default(),
            );
            ConnectionVm {
                id,
                client,
                session,
                since: parse_time_field(item, &["since", "connectedAt", "createdAt", "openedAt"]),
                last_action: str_field(item, &["lastAction", "last_action", "lastTool"])
                    .unwrap_or_else(|| "—".to_string()),
                last_activity_at: parse_time_field(
                    item,
                    &["lastActivityAt", "lastActivity", "lastSeenAt"],
                ),
                scope,
                calls_allowed: u64_field(item, &["callsAllowed", "allowedCalls", "calls_ok"])
                    .unwrap_or(0),
                calls_denied: u64_field(item, &["callsDenied", "deniedCalls"]).unwrap_or(0),
                pid: u64_field(item, &["pid", "processId"]).map(|n| n as u32),
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditResult {
    AllowedAuto,
    AllowedUser,
    DeniedUser,
    DeniedTimeout,
    DeniedPolicy,
    Error,
}

impl AuditResult {
    pub fn label_key(self) -> &'static str {
        match self {
            AuditResult::AllowedAuto => "Permitida · automática",
            AuditResult::AllowedUser => "Permitida por você",
            AuditResult::DeniedUser => "Negada · você",
            AuditResult::DeniedTimeout => "Negada · tempo esgotado",
            AuditResult::DeniedPolicy => "Negada · política",
            AuditResult::Error => "Erro",
        }
    }

    pub fn is_allowed(self) -> bool {
        matches!(self, AuditResult::AllowedAuto | AuditResult::AllowedUser)
    }

    pub fn is_denied(self) -> bool {
        matches!(
            self,
            AuditResult::DeniedUser | AuditResult::DeniedTimeout | AuditResult::DeniedPolicy
        )
    }

    pub fn is_error(self) -> bool {
        self == AuditResult::Error
    }
}

#[derive(Clone, Debug)]
pub struct AuditEventVm {
    pub id: String,
    pub seq: u64,
    pub ts: Option<DateTime<Utc>>,
    pub client: String,
    pub session: String,
    pub origin: String,
    pub capability: String,
    pub action_label: String,
    pub resource: String,
    pub result: AuditResult,
    pub policy: String,
    pub decision: String,
    pub command: Option<String>,
    pub args_redacted: String,
    pub duration_ms: Option<u64>,
    pub exit_code: Option<i32>,
    pub trace_id: Option<String>,
    pub approval_id: Option<String>,
}

impl AuditEventVm {
    pub fn agent_identity(&self) -> String {
        if self.session.is_empty() {
            self.client.clone()
        } else {
            format!("{} · {}", self.client, self.session)
        }
    }
}

fn audit_client_label(entry: &Value) -> Option<String> {
    match value_field(entry, &["client", "clientName", "agent"])? {
        Value::String(text) if !text.trim().is_empty() => Some(text.clone()),
        Value::Object(object) => object
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .or_else(|| {
                object
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|id| !id.trim().is_empty())
            })
            .map(str::to_string),
        _ => None,
    }
}

fn parse_audit_result(item: &Value) -> AuditResult {
    let result_value = value_field(item, &["result", "outcome"]);
    let mut parts: Vec<String> = Vec::new();
    match result_value {
        Some(Value::String(text)) => parts.push(text.clone()),
        Some(Value::Object(object)) => {
            for key in ["status", "code", "message"] {
                if let Some(text) = object.get(key).and_then(Value::as_str) {
                    parts.push(text.to_string());
                }
            }
        }
        _ => {}
    }
    for key in ["status", "code", "decision"] {
        if let Some(text) = item.get(key).and_then(Value::as_str) {
            parts.push(text.to_string());
        }
    }
    let combined = parts.join(" ").to_ascii_lowercase();
    if combined.contains("timeout") || combined.contains("expired") || combined.contains("esgotado")
    {
        return AuditResult::DeniedTimeout;
    }
    if combined.contains("policy") || combined.contains("politica") || combined.contains("política")
    {
        return AuditResult::DeniedPolicy;
    }
    if combined.contains("denied") || combined.contains("deny") || combined.contains("negad") {
        return AuditResult::DeniedUser;
    }
    if combined.contains("error") || combined.contains("failed") || combined.contains("erro") {
        return AuditResult::Error;
    }
    if combined.contains("approved-once")
        || combined.contains("approved-session")
        || combined.contains("approved")
        || combined.contains("user")
        || combined.contains("você")
    {
        return AuditResult::AllowedUser;
    }
    if combined.contains("allow")
        || combined.contains("permit")
        || combined.contains("ok")
        || combined.contains("auto")
    {
        return AuditResult::AllowedAuto;
    }
    AuditResult::Error
}

pub fn parse_audit_events(result: &Value) -> Vec<AuditEventVm> {
    let items = extract_items(result, &["events", "records", "audit", "items", "data"]);
    items
        .into_iter()
        .map(|record| {
            let entry = value_field(record, &["entry"]).unwrap_or(record);
            let ts = parse_time_field(entry, &["ts", "timestamp", "time", "at"])
                .or_else(|| parse_time_field(record, &["ts", "timestamp"]));
            let seq = u64_field(record, &["seq"])
                .or_else(|| u64_field(entry, &["seq"]))
                .unwrap_or(0);
            let id = str_field(entry, &["id", "eventId", "event_id"])
                .or_else(|| str_field(record, &["id"]))
                .unwrap_or_else(|| format!("ev_{seq:06}"));
            let client = audit_client_label(entry).unwrap_or_else(|| "—".to_string());
            let session = str_field(entry, &["session", "sessionId"]).unwrap_or_default();
            let session = if session.len() == 36 && session.contains('-') {
                session.chars().take(4).collect()
            } else {
                session
            };
            let capability =
                str_field(entry, &["capability", "tool", "action", "method"]).unwrap_or_default();
            let action_label = str_field(entry, &["actionLabel", "label"])
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| human_action_label(&capability, &capability));
            let resource = str_field(entry, &["resource", "target", "targetLabel"])
                .unwrap_or_else(|| "—".to_string());
            let result = parse_audit_result(entry);
            let policy = str_field(entry, &["policy", "policyMode", "mode"])
                .unwrap_or_else(|| "—".to_string());
            let decision = str_field(entry, &["decision", "decidedBy", "reason"])
                .unwrap_or_else(|| result.label_key().to_string());
            let command =
                str_field(entry, &["command", "cli", "cliCommand"]).map(|c| redact_ui_text(&c));
            let args_redacted = match value_field(entry, &["args", "arguments", "params"]) {
                Some(Value::String(s)) => redact_ui_text(s),
                Some(v) => {
                    serde_json::to_string(&redact_ui_json(v)).unwrap_or_else(|_| "{}".to_string())
                }
                None => "{}".to_string(),
            };
            let origin =
                str_field(entry, &["origin", "source"]).unwrap_or_else(|| "MCP".to_string());
            let duration_ms = u64_field(entry, &["durationMs", "duration_ms", "duration"]);
            let exit_code = value_field(entry, &["exitCode", "exit_code"])
                .and_then(Value::as_i64)
                .map(|n| n as i32);
            AuditEventVm {
                id,
                seq,
                ts,
                client,
                session,
                origin,
                capability,
                action_label,
                resource,
                result,
                policy,
                decision,
                command,
                args_redacted,
                duration_ms,
                exit_code,
                trace_id: str_field(entry, &["traceId", "trace_id"]),
                approval_id: str_field(entry, &["approvalId", "approval_id"]),
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsCategory {
    General,
    Appearance,
    Engine,
    Containers,
    Machines,
    Agents,
    Shortcuts,
    Advanced,
}

impl SettingsCategory {
    pub const ALL: [SettingsCategory; 8] = [
        SettingsCategory::General,
        SettingsCategory::Appearance,
        SettingsCategory::Engine,
        SettingsCategory::Containers,
        SettingsCategory::Machines,
        SettingsCategory::Agents,
        SettingsCategory::Shortcuts,
        SettingsCategory::Advanced,
    ];

    pub fn key(self) -> &'static str {
        match self {
            SettingsCategory::General => "general",
            SettingsCategory::Appearance => "appearance",
            SettingsCategory::Engine => "engine",
            SettingsCategory::Containers => "containers",
            SettingsCategory::Machines => "machines",
            SettingsCategory::Agents => "agents",
            SettingsCategory::Shortcuts => "shortcuts",
            SettingsCategory::Advanced => "advanced",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            SettingsCategory::General => "Geral",
            SettingsCategory::Appearance => "Aparência",
            SettingsCategory::Engine => "Engine",
            SettingsCategory::Containers => "Containers",
            SettingsCategory::Machines => "Máquinas",
            SettingsCategory::Agents => "Agentes e MCP",
            SettingsCategory::Shortcuts => "Atalhos",
            SettingsCategory::Advanced => "Avançado",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "general" => SettingsCategory::General,
            "appearance" => SettingsCategory::Appearance,
            "engine" => SettingsCategory::Engine,
            "containers" => SettingsCategory::Containers,
            "machines" => SettingsCategory::Machines,
            "agent" | "agents" => SettingsCategory::Agents,
            "shortcuts" => SettingsCategory::Shortcuts,
            "advanced" => SettingsCategory::Advanced,
            _ => SettingsCategory::Advanced,
        }
    }

    pub fn from_setting_key(key: &str) -> Self {
        let prefix = key.split('.').next().unwrap_or("");
        Self::from_key(prefix)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SettingKind {
    Bool,
    Int { min: Option<i64>, max: Option<i64> },
    String,
    Enum(Vec<String>),
    Array,
    Object,
}

impl SettingKind {
    pub fn type_name(&self) -> &'static str {
        match self {
            SettingKind::Bool => "bool",
            SettingKind::Int { .. } => "int",
            SettingKind::String => "string",
            SettingKind::Enum(_) => "enum",
            SettingKind::Array => "array",
            SettingKind::Object => "object",
        }
    }
}

#[derive(Clone, Debug)]
pub struct SettingVm {
    pub key: String,
    pub category: SettingsCategory,
    pub kind: SettingKind,
    pub value: Value,
    pub default: Value,
    pub description: String,
    pub restart_required: bool,
    pub secret: bool,
}

impl SettingVm {
    pub fn bool_value(&self) -> bool {
        self.value.as_bool().unwrap_or(false)
    }

    pub fn display_value(&self) -> String {
        if self.secret {
            return "••••".to_string();
        }
        match &self.value {
            Value::String(s) => s.clone(),
            Value::Bool(b) => b.to_string(),
            Value::Array(items) => items
                .iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            other => other.to_string(),
        }
    }
}

fn kind_from_schema(item: &Value) -> SettingKind {
    if let Some(Value::Array(values)) = value_field(item, &["enum", "options"]) {
        let options: Vec<String> = values
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        if !options.is_empty() {
            return SettingKind::Enum(options);
        }
    }
    let type_name = str_field(item, &["type", "kind"]).unwrap_or_else(|| "string".to_string());
    match type_name.as_str() {
        "bool" | "boolean" => SettingKind::Bool,
        "int" | "integer" | "number" => SettingKind::Int {
            min: value_field(item, &["min"]).and_then(Value::as_i64),
            max: value_field(item, &["max"]).and_then(Value::as_i64),
        },
        "array" => SettingKind::Array,
        "object" => SettingKind::Object,
        "enum" => SettingKind::Enum(Vec::new()),
        _ => SettingKind::String,
    }
}

/// Mescla schema + valores em `SettingVm`s ordenados por categoria/chave.
pub fn parse_settings(
    schema_result: Option<&Value>,
    values_result: Option<&Value>,
) -> Vec<SettingVm> {
    let mut schema_items: Vec<Value> = Vec::new();
    if let Some(schema) = schema_result {
        if let Some(Value::Array(items)) = value_field(schema, &["schema"]) {
            schema_items = items.clone();
        } else if let Some(arr) = schema.as_array() {
            schema_items = arr.clone();
        }
    }
    if schema_items.is_empty() {
        if let Value::Array(items) = Settings::schema() {
            schema_items = items;
        }
    }
    let mut values: Map<String, Value> = Map::new();
    if let Value::Object(map) = Settings::defaults().to_json() {
        values = map;
    }
    if let Some(result) = values_result {
        if let Some(Value::Object(map)) = value_field(result, &["values"]) {
            for (k, v) in map {
                values.insert(k.clone(), v.clone());
            }
        } else if let Some(map) = result.as_object() {
            if let Some(inner) = map.get("values").and_then(Value::as_object) {
                for (k, v) in inner {
                    values.insert(k.clone(), v.clone());
                }
            } else {
                for (k, v) in map {
                    values.insert(k.clone(), v.clone());
                }
            }
        }
    }
    let mut out: Vec<SettingVm> = schema_items
        .iter()
        .map(|item| {
            let key = str_field(item, &["key", "name"]).unwrap_or_default();
            let default = value_field(item, &["default"])
                .cloned()
                .unwrap_or(Value::Null);
            let value = values.get(&key).cloned().unwrap_or(default.clone());
            let category = str_field(item, &["category"])
                .map(|c| SettingsCategory::from_key(&c))
                .unwrap_or_else(|| SettingsCategory::from_setting_key(&key));
            let mut kind = kind_from_schema(item);
            // Heurística para enums conhecidos quando o schema não traz `enum`.
            if key == "agent.policy" && matches!(kind, SettingKind::String) {
                kind = SettingKind::Enum(vec![
                    "read-only".to_string(),
                    "ask".to_string(),
                    "trusted".to_string(),
                ]);
            }
            if key == "appearance.theme" && matches!(kind, SettingKind::String) {
                kind = SettingKind::Enum(vec![
                    "system".to_string(),
                    "dark".to_string(),
                    "light".to_string(),
                ]);
            }
            if key == "engine.mode" && matches!(kind, SettingKind::String) {
                kind = SettingKind::Enum(vec!["rootless".to_string(), "rootful".to_string()]);
            }
            if key == "general.language" && matches!(kind, SettingKind::String) {
                kind = SettingKind::Enum(vec!["pt-BR".to_string(), "en-US".to_string()]);
            }
            SettingVm {
                key,
                category,
                kind,
                value,
                default,
                description: str_field(item, &["description"]).unwrap_or_default(),
                restart_required: bool_field(item, &["restartRequired", "restart_required"])
                    .unwrap_or(false),
                secret: bool_field(item, &["secret", "sensitive"]).unwrap_or(false),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        let ca = SettingsCategory::ALL
            .iter()
            .position(|c| *c == a.category)
            .unwrap_or(99);
        let cb = SettingsCategory::ALL
            .iter()
            .position(|c| *c == b.category)
            .unwrap_or(99);
        ca.cmp(&cb).then_with(|| a.key.cmp(&b.key))
    });
    out
}

/// Extrai o mapa de valores `settings.get` em `Settings`-like `Map`.
pub fn parse_settings_values(result: &Value) -> Map<String, Value> {
    if let Some(map) = result.as_object() {
        if let Some(Value::Object(values)) = map.get("values") {
            return values.clone();
        }
        return map.clone();
    }
    Map::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_containers_with_compose_project_and_ports() {
        let payload = json!({
            "containers": [
                {
                    "Id": "3f9a2c1b9e4d",
                    "Names": ["/api"],
                    "Image": "nginx:1.27",
                    "State": "running",
                    "Status": "Up 15 minutes",
                    "Ports": [{"hostPort": 8080, "containerPort": 80, "protocol": "tcp"}],
                    "Labels": {"com.docker.compose.project": "shop"},
                    "Created": "2026-12-24T11:45:00Z",
                    "Networks": ["podstack"]
                },
                {
                    "id": "db-2",
                    "name": "migrate",
                    "image": "alpine",
                    "state": "exited",
                    "status": "Exited (137) 2 minutes ago",
                    "exitCode": 137
                }
            ]
        });
        let containers = parse_containers(&payload);
        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].name, "api");
        assert_eq!(containers[0].state, ContainerState::Running);
        assert_eq!(containers[0].project.as_deref(), Some("shop"));
        assert_eq!(containers[0].ports_summary(), "8080:80");
        assert_eq!(containers[0].short_id(), "3f9a…9e4d");
        assert_eq!(containers[1].state, ContainerState::Error);
        assert_eq!(containers[1].exit_code, Some(137));
        assert_eq!(containers[1].status_label(), "Erro (137)");
        assert!(parse_containers(&json!({"containers": []})).is_empty());
        assert!(parse_containers(&Value::Null).is_empty());
    }

    #[test]
    fn parses_exit_code_from_status_text() {
        assert_eq!(
            extract_exit_code(&json!({}), "Exited (0) 1 minute ago"),
            Some(0)
        );
        assert_eq!(
            extract_exit_code(&json!({}), "Exited (137) 1 minute ago"),
            Some(137)
        );
        assert_eq!(
            extract_exit_code(&json!({"ExitCode": 3}), "whatever"),
            Some(3)
        );
        assert_eq!(extract_exit_code(&json!({}), "Up 2 hours"), None);
        assert_eq!(
            ContainerState::from_parts("exited", "Exited (0)", Some(0)),
            ContainerState::Stopped
        );
        assert_eq!(
            ContainerState::from_parts("running", "Up 1 min", None),
            ContainerState::Running
        );
    }

    #[test]
    fn parses_images_volumes_networks() {
        let images = parse_images(&json!({
            "images": [
                {"Id": "9c1d", "RepoTags": ["nginx:1.27"], "Size": 44040192, "Containers": 2},
                {"id": "a1b2", "repository": "postgres", "tag": "17", "sizeBytes": 398458880, "usedBy": ["db"]}
            ]
        }));
        assert_eq!(images[0].repo_tag(), "nginx:1.27");
        assert_eq!(images[0].size_bytes, 42 * 1024 * 1024);
        assert!(images[0].in_use());
        assert_eq!(images[1].repo_tag(), "postgres:17");
        assert!(images[1].in_use());

        let volumes = parse_volumes(&json!({
            "volumes": [
                {"Name": "pgdata", "Driver": "local", "size": "128 MiB", "Containers": ["db"]},
                {"Name": "app_cache", "Driver": "local", "sizeBytes": 12582912, "containers": []}
            ]
        }));
        assert_eq!(volumes[0].size_bytes, Some(128 * 1024 * 1024));
        assert!(volumes[0].in_use());
        assert!(!volumes[1].in_use());
        assert!(volumes[1].usage_known);
        assert!(volumes[1].is_unused());

        let networks = parse_networks(&json!({
            "networks": [
                {"id": "n1", "name": "podstack", "driver": "bridge", "subnet": "10.88.0.0/24", "containers": ["api", "db"]},
                {"name": "host", "driver": "host", "subnets": [{"subnet": "10.0.0.0/8"}]}
            ]
        }));
        assert_eq!(networks[0].subnet.as_deref(), Some("10.88.0.0/24"));
        assert!(networks[0].in_use());
        assert!(networks[1].is_default);
    }

    #[test]
    fn parses_machines_and_detail() {
        let machines = parse_machines(&json!({
            "machines": [
                {"name": "web-01", "id": "m-web-01", "distro": "ubuntu:24.04", "state": "running",
                 "ssh": {"host": "127.0.0.1", "port": 2222, "user": "dev"},
                 "cpus": 2, "memoryBytes": 4294967296u64, "diskBytes": 42949672960u64},
                {"name": "build", "distro": "fedora:42", "state": "stopped", "memoryMiB": 8192, "diskGiB": 80}
            ]
        }));
        assert_eq!(machines.len(), 2);
        assert_eq!(machines[0].distro, "ubuntu");
        assert_eq!(machines[0].distro_version, "24.04");
        assert_eq!(machines[0].state, MachineState::Running);
        assert_eq!(machines[0].memory_mib, 4096);
        assert_eq!(machines[0].disk_gib, 40);
        assert_eq!(machines[0].ssh_target(), "dev@127.0.0.1:2222");
        assert_eq!(machines[1].state, MachineState::Stopped);
        assert_eq!(machines[1].resources_summary(), "2 vCPU · 8 GiB");
        assert_eq!(machines[0].distro_display(), "Ubuntu 24.04");

        let detail = parse_machine_detail(
            machines[0].clone(),
            &json!({
                "machine": {"name": "web-01", "id": "m-web-01", "state": "running"},
                "stats": {"cpuPercent": 12.5, "memUsedBytes": 1073741824u64, "memLimitBytes": 4294967296u64},
                "ports": [{"hostPort": 8080, "guestPort": 80, "protocol": "tcp", "bindLan": true}],
                "snapshots": [{"name": "clean"}],
                "console": [{"line": "boot ok", "stream": "stdout"}]
            }),
        );
        assert_eq!(detail.machine.name, "web-01");
        assert_eq!(detail.stats.as_ref().unwrap().cpu_percent, 12.5);
        assert_eq!(detail.ports[0].bind_label(), "LAN");
        assert_eq!(detail.snapshots[0].name, "clean");
        assert_eq!(detail.console_logs[0].text, "boot ok");
    }

    #[test]
    fn parses_stats_logs_files_and_inspect_redaction() {
        let mut stats = parse_stats(&json!({
            "cpuPercent": 10.0, "memUsedBytes": 1024u64, "memLimitBytes": 2048u64,
            "netRxBytes": 100u64, "netTxBytes": 50u64
        }));
        stats.push_cpu_sample(20.0);
        assert_eq!(stats.cpu_samples, vec![10.0, 20.0]);
        assert_eq!(stats.mem_percent(), 50.0);

        let logs = parse_logs(
            &json!({"lines": ["oi", {"line": "erro", "stream": "stderr", "ts": "2026-12-24T12:00:00Z"}]}),
        );
        assert_eq!(logs.len(), 2);
        assert_eq!(logs[1].stream, LogStream::Stderr);
        assert!(logs[1].timestamp.is_some());
        let secrets = parse_logs(&json!({"lines": ["API_TOKEN=segredo123 ok"]}));
        assert!(!secrets[0].text.contains("segredo123"));

        let files = parse_files(
            &json!({"files": [{"name": "src", "type": "dir"}, {"name": "app.log", "size": 2048}]}),
            "/home/dev",
        );
        assert!(files[0].is_dir);
        assert_eq!(files[0].path, "/home/dev/src");
        assert_eq!(files[1].size_bytes, Some(2048));

        let inspect = parse_container_inspect(&json!({
            "Config": {"Env": ["APP_ENV=prod", "API_TOKEN=segredo"], "Cmd": ["nginx", "-g", "daemon off;"], "WorkingDir": "/app"},
            "State": {"StartedAt": "2026-12-24T12:00:00Z"},
            "Mounts": [{"Source": "/data", "Destination": "/var/lib/data", "RW": false}]
        }));
        assert!(inspect.env.iter().any(|e| e == "API_TOKEN=••••"));
        assert!(inspect
            .mounts
            .contains(&"/data:/var/lib/data:ro".to_string()));
        assert_eq!(inspect.command.as_deref(), Some("nginx -g daemon off;"));
    }

    #[test]
    fn parses_real_daemon_and_engine_shapes() {
        // containers.inspect: {id, json}
        let inspect = parse_container_inspect(&json!({
            "id": "web",
            "json": {
                "Config": {
                    "Env": ["APP_ENV=prod", "API_TOKEN=segredo"],
                    "Cmd": ["nginx", "-g", "daemon off;"],
                    "WorkingDir": "/app",
                    "User": "101"
                },
                "State": {"StartedAt": "2026-12-24T12:00:00Z"},
                "Mounts": [{"Source": "/data", "Destination": "/var/lib/data", "RW": false}]
            }
        }));
        assert_eq!(inspect.command.as_deref(), Some("nginx -g daemon off;"));
        assert_eq!(inspect.workdir.as_deref(), Some("/app"));
        assert!(inspect.env.iter().any(|e| e == "API_TOKEN=••••"));
        assert!(inspect.mounts.iter().any(|m| m == "/data:/var/lib/data:ro"));
        assert!(inspect.raw_pretty.contains("\"Config\""));
        assert!(!inspect.raw_pretty.contains("segredo"));

        // machines.get: MachineMeta camelCase (sshUser, ports)
        let machine = parse_machine_from_get(
            &json!({
                "id": "m1",
                "name": "dev",
                "distro": "ubuntu",
                "distroVersion": "24.04",
                "state": "running",
                "sshUser": "alice",
                "sshPort": 32230,
                "ports": [
                    {"id": "p1", "hostPort": 32230, "guestPort": 22, "protocol": "tcp", "label": "ssh"},
                    {"id": "p2", "hostPort": 8080, "guestPort": 80, "protocol": "tcp", "exposeLan": true}
                ],
                "cpus": 4,
                "memoryBytes": 8589934592i64,
                "diskBytes": 42949672960i64
            }),
            "m1",
        );
        assert_eq!(machine.user, "alice");
        assert_eq!(machine.ssh_port, 32230);
        assert_eq!(machine.cpus, 4);
        assert_eq!(machine.memory_mib, 8192);
        assert_eq!(machine.disk_gib, 40);

        // networks.list: containers numérico; volumes.list: links numérico/null.
        let networks = parse_networks(&json!({
            "items": [
                {"id": "n1", "name": "appnet", "driver": "bridge", "subnet": "10.88.0.0/24", "containers": 3},
                {"id": "n2", "name": "host", "driver": "host", "containers": 0}
            ],
            "total": 2
        }));
        assert!(networks[0].in_use());
        assert_eq!(networks[0].connected_count(), 3);
        assert!(!networks[1].in_use());

        let volumes = parse_volumes(&json!({
            "items": [
                {"name": "pgdata", "driver": "local", "size": 1024, "links": 2, "usageKnown": true},
                {"name": "cache", "driver": "local", "size": null, "links": null, "usageKnown": false}
            ],
            "total": 2
        }));
        assert!(volumes[0].in_use());
        assert_eq!(volumes[0].container_count(), 2);
        assert!(!volumes[1].in_use());
        assert!(!volumes[1].usage_known);
        assert!(
            !volumes[1].is_unused(),
            "uso desconhecido não pode virar 'sem uso'"
        );
        assert_eq!(volumes[1].container_count(), 0);

        // containers.stats.subscribe: samples[].Stats[0] do endpoint raw.
        let sample = json!({
            "Error": null,
            "Stats": [{
                "ContainerID": "c1",
                "CPU": 1.5,
                "MemUsage": 1048576,
                "MemLimit": 10485760,
                "MemPerc": 10.0,
                "Network": {"eth0": {"RxBytes": 1000, "TxBytes": 2000}},
                "BlockInput": 100,
                "BlockOutput": 200
            }]
        });
        let result = json!({"samples": [sample.clone()], "samplesCount": 1});
        let stats = parse_stats_result(&result, None);
        assert_eq!(stats.cpu_percent, 1.5);
        assert_eq!(stats.mem_used_bytes, 1048576);
        assert_eq!(stats.mem_limit_bytes, 10485760);
        assert_eq!(stats.mem_percent(), 10.0);
        assert_eq!(stats.net_rx_bytes, 1000);
        assert_eq!(stats.net_tx_bytes, 2000);
        assert_eq!(stats.disk_read_bytes, 100);
        assert_eq!(stats.disk_write_bytes, 200);
        // Também aceita o objeto direto e a forma {Stats:[...]}.
        assert_eq!(parse_stats(&sample).cpu_percent, 1.5);
        assert_eq!(parse_stats(&json!([sample])).mem_used_bytes, 1048576);
        // E os pares NetInput/NetOutput do daemon system.
        let flat = parse_stats(
            &json!({"CPU": 2.0, "MemUsage": 10, "MemLimit": 20, "NetInput": 7, "NetOutput": 8}),
        );
        assert_eq!(flat.cpu_percent, 2.0);
        assert_eq!(flat.net_rx_bytes, 7);
        assert_eq!(flat.net_tx_bytes, 8);

        // machines.snapshots.list: {id, name, sizeBytes, date}
        let snapshots = parse_snapshots(&json!({
            "items": [{
                "id": "s1",
                "name": "before",
                "sizeBytes": 1024,
                "date": "2026-12-24T12:00:00.000Z"
            }]
        }));
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0].name, "before");
        assert_eq!(snapshots[0].size_bytes, Some(1024));
        assert!(snapshots[0].created_at.is_some());

        // machines.console.read: {id, data} vira linhas de log.
        let lines = parse_logs(&json!({"id": "m1", "data": "boot ok\nlogin ready\n"}));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "boot ok");
        assert_eq!(lines[1].text, "login ready");
    }

    #[test]
    fn policy_and_approval_view_models() {
        let mut settings = Settings::defaults();
        let values = settings.to_json();
        let policy = policy_from_settings(values.as_object().unwrap());
        assert_eq!(policy.mode, PolicyMode::Trusted);
        assert!(!policy.trust_destructive);
        assert!(!policy.server_enabled);
        assert!(policy.exec_enabled);
        assert_eq!(policy.approval_timeout_secs, 120);
        assert!(policy.is_full_access());

        settings.set("agent.policy", json!("read-only")).unwrap();
        let policy = policy_from_settings(settings.to_json().as_object().unwrap());
        assert!(policy.is_read_only());

        let now = DateTime::parse_from_rfc3339("2026-12-24T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let approvals = parse_approvals(
            &json!({
                "approvals": [{
                    "id": "apr_1",
                    "client": "Claude Code",
                    "session": "7f3a9c0f-1111-2222-3333-444455556666",
                    "capability": "containers.remove",
                    "risk": "destructive",
                    "target": "api",
                    "summary": "remover container api",
                    "args": {"id": "api", "volumes": false},
                    "expiresAt": "2026-12-24T12:01:48Z"
                }]
            }),
            now,
        );
        assert_eq!(approvals.len(), 1);
        let a = &approvals[0];
        assert_eq!(a.session, "7f3a");
        assert!(a.is_destructive());
        assert_eq!(a.remaining_secs(now), 108);
        assert_eq!(
            crate::format::format_countdown(a.remaining_secs(now)),
            "1:48"
        );
        assert_eq!(a.agent_identity(), "Claude Code · 7f3a");
        assert_eq!(a.allow_label_key(), "Permitir remoção");
        assert!(a.title().contains("Claude Code"));
        assert!(!a.is_expired(now));
        assert!(a.is_expired(now + chrono::Duration::seconds(120)));

        let reversible = parse_approval(
            &json!({"id": "apr_2", "client": "Codex", "capability": "machines.start", "risk": 1, "target": "dev"}),
            now,
        )
        .unwrap();
        assert!(!reversible.is_destructive());
        assert_eq!(reversible.allow_label_key(), "Permitir");
    }

    #[test]
    fn connections_and_audit_parsing() {
        let conns = parse_connections(&json!({
            "connections": [{
                "sessionId": "7f3a9c0f-1111",
                "client": "Claude Code",
                "scope": "confirm",
                "since": "2026-12-24T11:00:00Z",
                "lastAction": "list containers",
                "callsAllowed": 12,
                "callsDenied": 1
            }]
        }));
        assert_eq!(conns.len(), 1);
        assert_eq!(conns[0].identity(), "Claude Code · 7f3a");
        assert_eq!(conns[0].scope, ConnectionScope::Confirm);
        assert_eq!(conns[0].calls_allowed, 12);

        let events = parse_audit_events(&json!({
            "records": [{
                "seq": 12,
                "ts": "2026-12-24T14:02:11Z",
                "entry": {
                    "id": "ev_01",
                    "client": "Claude Code",
                    "session": "7f3a",
                    "capability": "containers.remove",
                    "resource": "api",
                    "result": "allowed-user",
                    "decision": "approved-once",
                    "policy": "Confirmar mutações",
                    "command": "podstack container rm api",
                    "args": {"id": "api", "token": "••••"},
                    "durationMs": 412
                }
            }]
        }));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].result, AuditResult::AllowedUser);
        assert!(events[0].result.is_allowed());
        assert_eq!(events[0].action_label, "remover um container");
        assert!(events[0].args_redacted.contains("[REDACTED]"));
        assert_eq!(events[0].duration_ms, Some(412));
        assert_eq!(
            parse_audit_result(&json!({"result": "denied-timeout"})),
            AuditResult::DeniedTimeout
        );
        assert_eq!(
            parse_audit_result(&json!({"result": "error"})),
            AuditResult::Error
        );
        // "denied" tem prioridade sobre "user" (negada por você continua negada).
        assert_eq!(
            parse_audit_result(&json!({"result": "denied", "decision": "user"})),
            AuditResult::DeniedUser
        );
        assert_eq!(
            parse_audit_result(&json!({"result": "allow", "decision": "user"})),
            AuditResult::AllowedUser
        );
        assert_eq!(
            parse_audit_result(&json!({"result": "denied-policy"})),
            AuditResult::DeniedPolicy
        );
        // Formato real do daemon: client/result como objetos.
        let real = parse_audit_events(&json!({
            "items": [{
                "seq": 7,
                "ts": "2026-12-25T10:00:00Z",
                "client": {"id": "claude-code", "name": "Claude Code", "version": "2.1.0", "pid": 42},
                "tool": "podstack_containers_list",
                "capability": "containers.list",
                "risk": 0,
                "decision": "auto-allow",
                "result": {"status": "ok", "bytes": 10},
                "target": "web",
                "durationMs": 15
            }],
            "total": 1
        }));
        assert_eq!(real.len(), 1);
        assert_eq!(real[0].client, "Claude Code");
        assert_eq!(real[0].result, AuditResult::AllowedAuto);
        assert_eq!(
            parse_audit_result(&json!({
                "result": {"status": "error", "code": "PODSTACK_PERMISSION_DENIED"},
                "decision": "denied-policy"
            })),
            AuditResult::DeniedPolicy
        );
        assert_eq!(
            parse_audit_result(&json!({
                "result": {"status": "error", "code": "PODSTACK_CONSENT_REQUIRED"},
                "decision": "timeout"
            })),
            AuditResult::DeniedTimeout
        );
        assert_eq!(
            parse_audit_result(&json!({
                "result": {"status": "error", "code": "PODSTACK_CONSENT_REQUIRED"},
                "decision": "denied-user"
            })),
            AuditResult::DeniedUser
        );
        assert_eq!(
            parse_audit_result(&json!({
                "result": {"status": "ok"},
                "decision": "approved-once"
            })),
            AuditResult::AllowedUser
        );
        assert_eq!(
            parse_audit_result(&json!({
                "result": {"status": "error"},
                "decision": "auto-allow"
            })),
            AuditResult::Error
        );

        // Formato retornado por agent.connections.list (token + auditoria).
        let server_conns = parse_connections(&json!({
            "items": [{
                "id": "claude-code",
                "session": "a1b2c3d4",
                "client": "Claude Code",
                "scope": "trusted",
                "since": "2026-12-25T09:00:00Z",
                "lastAction": "podstack_containers_list",
                "callsAllowed": 2,
                "callsDenied": 1,
                "pid": 42
            }],
            "total": 1
        }));
        assert_eq!(server_conns.len(), 1);
        assert_eq!(server_conns[0].id, "claude-code");
        assert_eq!(server_conns[0].client, "Claude Code");
        assert_eq!(server_conns[0].short_session(), "a1b2");
        assert_eq!(server_conns[0].scope, ConnectionScope::Full);
        assert_eq!(server_conns[0].calls_allowed, 2);
        assert_eq!(server_conns[0].calls_denied, 1);
        assert_eq!(server_conns[0].pid, Some(42));

        // Redaction no inspect: raw_pretty não expõe segredo de Env.
        let inspect = parse_container_inspect(&json!({
            "Config": {"Env": ["DB_PASSWORD=super-secreto"]}
        }));
        assert!(inspect.env.iter().all(|e| !e.contains("super-secreto")));
        assert!(!inspect.raw_pretty.contains("super-secreto"));
        assert!(inspect.raw_pretty.contains("[REDACTED]"));
        let vm = ApprovalVm::from_request(
            &ApprovalRequest {
                id: "a".into(),
                client: "c".into(),
                capability: "containers.remove".into(),
                args_hash: "sha256:abc".into(),
                risk: RiskClass::Destructive,
                summary: "s".into(),
                args: json!({"token": "segredo123"}),
                expires_at: "2026-12-24T12:02:00Z".into(),
            },
            Utc::now(),
        );
        assert!(!vm.args_preview.contains("segredo123"));
        assert!(vm.args_preview.contains("[REDACTED]"));
    }

    #[test]
    fn settings_parse_and_merge() {
        let schema = Settings::schema();
        let now_values =
            json!({"values": {"agent.policy": "ask", "agent.approval.timeoutSeconds": 180}});
        let settings = parse_settings(Some(&schema), Some(&now_values));
        assert!(!settings.is_empty());
        let policy = settings.iter().find(|s| s.key == "agent.policy").unwrap();
        assert_eq!(policy.category, SettingsCategory::Agents);
        assert_eq!(policy.value, json!("ask"));
        assert!(matches!(policy.kind, SettingKind::Enum(_)));
        let timeout = settings
            .iter()
            .find(|s| s.key == "agent.approval.timeoutSeconds")
            .unwrap();
        assert_eq!(timeout.value, json!(180));
        assert!(!timeout.restart_required);
        // Categorias ordenadas (Geral antes de Aparência/Engine/Agentes).
        let cats: Vec<_> = settings.iter().map(|s| s.category).collect();
        let mut sorted = cats.clone();
        sorted.sort_by_key(|c| {
            SettingsCategory::ALL
                .iter()
                .position(|x| x == c)
                .unwrap_or(99)
        });
        assert_eq!(cats, sorted);
    }

    #[test]
    fn human_bytes_parser() {
        assert_eq!(parse_human_bytes("4 GiB"), Some(4 * 1024 * 1024 * 1024));
        assert_eq!(parse_human_bytes("42 MB"), Some(42_000_000));
        assert_eq!(parse_human_bytes("1,5 GB"), Some(1_500_000_000));
        assert_eq!(parse_human_bytes("abc"), None);
    }
}
