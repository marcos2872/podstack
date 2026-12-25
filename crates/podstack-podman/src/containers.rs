// SPDX-License-Identifier: GPL-3.0-or-later
//! Handlers de containers: list/get/inspect, create/duplicate, ciclo de vida,
//! top/changes, export/commit e exposeLan (modo sem helper).

use crate::util::{
    coded_error, conflict, enc, env_from_params, has_traversal, internal_error, invalid_params,
    invalid_params_detail, json_bool_any, json_int_any, json_str_any, labels_from_inspect,
    labels_from_params, not_found, param_bool, param_f64, param_i64, param_str, param_value,
    require_id, require_str, split_command, string_list_from_value, suggest_name,
    timestamp_from_value, unsupported, validate_container_name, value_to_string, HandlerResult,
};
use crate::Inner;
use podstack_protocol::codes;
use reqwest::Method;
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub async fn list_raw(inner: &Arc<Inner>, all: bool) -> HandlerResult<Vec<Value>> {
    let value = inner
        .client
        .get_json(
            "/containers/json",
            &[("all", if all { "true" } else { "false" })],
        )
        .await?;
    match value {
        Value::Array(items) => Ok(items),
        Value::Null => Ok(Vec::new()),
        _ => Err(internal_error(
            "Resposta inválida ao listar containers.",
            None,
        )),
    }
}

pub fn normalize_container(item: &Value) -> Value {
    let id = json_str_any(item, &["Id", "ID", "id"], "");
    let mut name = String::new();
    if let Some(names) = item.get("Names").and_then(|v| v.as_array()) {
        if let Some(first) = names.first().and_then(value_to_string) {
            name = first.trim_start_matches('/').to_string();
        }
    }
    if name.is_empty() {
        name = json_str_any(item, &["Name", "name"], "");
    }
    if name.is_empty() && !id.is_empty() {
        name = id.chars().take(12).collect();
    }
    let image = json_str_any(item, &["Image", "image"], "");
    let state = json_str_any(item, &["State", "state"], "");
    let status = json_str_any(item, &["Status", "status"], "");
    let created = timestamp_from_value(item.get("Created").or_else(|| item.get("created")));
    let mut health = json_str_any(item, &["Health", "health"], "");
    if health.is_empty() {
        if status.contains("(unhealthy)") {
            health = "unhealthy".into();
        } else if status.contains("(health: starting)") {
            health = "starting".into();
        } else if status.contains("(healthy)") {
            health = "healthy".into();
        }
    }
    let mut ports = Vec::new();
    if let Some(entries) = item.get("Ports").and_then(|v| v.as_array()) {
        for port in entries {
            if let Some(text) = port.as_str() {
                if !text.is_empty() {
                    ports.push(Value::String(text.to_string()));
                }
                continue;
            }
            let host_ip = json_str_any(port, &["HostIp", "host_ip", "HostIP"], "");
            let host_port = json_int_any(port, &["HostPort", "host_port"], 0);
            let container_port = json_int_any(port, &["ContainerPort", "container_port"], 0);
            let protocol = json_str_any(port, &["Protocol", "protocol"], "tcp");
            let text = if host_port > 0 {
                if !host_ip.is_empty() && host_ip != "0.0.0.0" {
                    format!("{host_ip}:{host_port}->{container_port}/{protocol}")
                } else {
                    format!("{host_port}->{container_port}/{protocol}")
                }
            } else if container_port > 0 {
                format!("{container_port}/{protocol}")
            } else {
                String::new()
            };
            if !text.is_empty() {
                ports.push(Value::String(text));
            }
        }
    }
    let labels = labels_from_inspect(item);
    json!({
        "id": id,
        "name": name,
        "image": image,
        "state": state,
        "status": status,
        "created": created,
        "health": health,
        "ports": ports,
        "labels": labels,
    })
}

pub async fn list(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let all = param_bool(params, &["all"]).unwrap_or(false);
    let state_filter = param_str(params, &["state"]).unwrap_or_default();
    let filter = param_str(params, &["filter"]).unwrap_or_default();
    let filter = filter.trim().to_lowercase();
    let labels_filter = labels_from_params(params, &["labels"]);
    let limit = param_i64(params, &["limit"]).unwrap_or(0).max(0) as usize;
    let offset = param_i64(params, &["offset"]).unwrap_or(0).max(0) as usize;

    let raw = list_raw(inner, all).await?;
    let mut matched = Vec::new();
    for item in raw {
        let container = normalize_container(&item);
        let state = container
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !state_filter.is_empty() && state_filter != "all" {
            let wanted = state_filter.to_ascii_lowercase();
            match wanted.as_str() {
                "running" if state != "running" => continue,
                "paused" if state != "paused" => continue,
                "stopped" if state == "running" => continue,
                "running" | "paused" | "stopped" => {}
                other => {
                    let status = container
                        .get("status")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let matches_state = state.eq_ignore_ascii_case(other)
                        || status.split_whitespace().next() == Some(other)
                        || status.contains(other);
                    if !matches_state {
                        continue;
                    }
                }
            }
        }
        if !filter.is_empty() {
            let haystack = format!(
                "{} {} {}",
                container.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                container
                    .get("image")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
                container.get("id").and_then(|v| v.as_str()).unwrap_or(""),
            )
            .to_lowercase();
            if !haystack.contains(&filter) {
                continue;
            }
        }
        if !labels_filter.is_empty() {
            let labels = container
                .get("labels")
                .and_then(|v| v.as_object())
                .cloned()
                .unwrap_or_default();
            let mut ok = true;
            for (key, expected) in &labels_filter {
                let expected = expected.as_str().unwrap_or("");
                if labels.get(key).and_then(|v| v.as_str()) != Some(expected) {
                    ok = false;
                    break;
                }
            }
            if !ok {
                continue;
            }
        }
        matched.push(container);
    }
    let total = matched.len();
    let items: Vec<Value> = matched
        .into_iter()
        .skip(offset)
        .take(if limit == 0 {
            usize::MAX
        } else {
            limit.min(1000)
        })
        .collect();
    Ok(json!({"items": items, "total": total}))
}

pub async fn inspect_value(inner: &Arc<Inner>, id: &str) -> HandlerResult<Value> {
    inner
        .client
        .get_json(&format!("/containers/{}/json", enc(id)), &[])
        .await
}

pub async fn inspect(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let value = inspect_value(inner, &id).await?;
    Ok(json!({"id": id, "json": value}))
}

pub async fn get(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let raw = list_raw(inner, true).await?;
    for item in raw {
        let container = normalize_container(&item);
        let cid = container.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let name = container.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if cid == id || name == id || cid.starts_with(&id) {
            return Ok(container);
        }
    }
    Err(not_found(
        format!("Container “{id}” não encontrado."),
        Some(id),
    ))
}

async fn image_exists(inner: &Arc<Inner>, reference: &str) -> HandlerResult<bool> {
    let response = inner
        .client
        .get(&format!("/images/{}/json", enc(reference)), &[])
        .await?;
    match response.status {
        200 => Ok(true),
        404 => Ok(false),
        _ => Err(inner
            .client
            .map_http_error(&response, "Falha ao verificar a imagem.")),
    }
}

async fn check_name_conflict(inner: &Arc<Inner>, name: &str) -> HandlerResult<()> {
    if name.is_empty() {
        return Ok(());
    }
    let raw = list_raw(inner, true).await?;
    let taken: Vec<String> = raw
        .iter()
        .filter_map(|item| {
            let container = normalize_container(item);
            container
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        })
        .collect();
    if taken.iter().any(|existing| existing == name) {
        let suggestion = suggest_name(name, &taken);
        let remediation = if suggestion.is_empty() {
            "Escolha outro nome.".to_string()
        } else {
            format!("Tente o nome “{suggestion}”.")
        };
        return Err(conflict(
            format!("Já existe um container chamado “{name}”."),
            Some(name.to_string()),
            Some(remediation),
        ));
    }
    Ok(())
}

fn firewall_instructions(ports: &[(i64, String)], open: bool) -> Vec<String> {
    let mut instructions = Vec::new();
    for (port, protocol) in ports {
        if open {
            instructions.push(format!(
                "firewalld: sudo firewall-cmd --add-port={port}/{protocol} --permanent && sudo firewall-cmd --reload"
            ));
            instructions.push(format!("ufw: sudo ufw allow {port}/{protocol}"));
        } else {
            instructions.push(format!(
                "firewalld: sudo firewall-cmd --remove-port={port}/{protocol} --permanent && sudo firewall-cmd --reload"
            ));
            instructions.push(format!("ufw: sudo ufw delete allow {port}/{protocol}"));
        }
    }
    instructions
}

/// Mapeamentos prontos para o payload do Libpod e pares (porta, protocolo) expostos.
type ParsedPorts = (Vec<Value>, Vec<(i64, String)>);

fn parse_ports(params: &Value, expose_lan: bool) -> HandlerResult<ParsedPorts> {
    let mut mappings = Vec::new();
    let mut exposed = Vec::new();
    let Some(value) = params.get("ports") else {
        return Ok((mappings, exposed));
    };
    if value.is_null() {
        return Ok((mappings, exposed));
    }
    let entries = value
        .as_array()
        .ok_or_else(|| invalid_params("ports deve ser uma lista."))?;
    let mut seen = std::collections::HashSet::new();
    for entry in entries {
        if !entry.is_object() {
            return Err(invalid_params("Porta inválida em ports."));
        }
        let host_port = json_int_any(entry, &["hostPort", "host_port"], 0);
        let container_port = json_int_any(entry, &["containerPort", "container_port"], 0);
        if !(1..=65535).contains(&host_port) {
            return Err(invalid_params(format!(
                "Porta do host inválida: {host_port} (use 1–65535)."
            )));
        }
        if !(1..=65535).contains(&container_port) {
            return Err(invalid_params(format!(
                "Porta do container inválida: {container_port} (use 1–65535)."
            )));
        }
        let protocol = json_str_any(entry, &["protocol"], "tcp")
            .trim()
            .to_lowercase();
        if !matches!(protocol.as_str(), "tcp" | "udp" | "sctp") {
            return Err(invalid_params(format!("Protocolo inválido: {protocol}")));
        }
        if expose_lan && !matches!(protocol.as_str(), "tcp" | "udp") {
            return Err(invalid_params(
                "Expor na LAN aceita apenas portas tcp ou udp.",
            ));
        }
        let key = format!("{host_port}/{protocol}");
        if !seen.insert(key.clone()) {
            return Err(invalid_params(format!("A porta {key} está repetida.")));
        }
        let explicit_ip = json_str_any(entry, &["hostIp", "host_ip"], "");
        let host_ip = if expose_lan {
            "0.0.0.0".to_string()
        } else if explicit_ip.is_empty() {
            "127.0.0.1".to_string()
        } else {
            explicit_ip
        };
        mappings.push(json!({
            "host_ip": host_ip,
            "host_port": host_port,
            "container_port": container_port,
            "protocol": protocol,
        }));
        if expose_lan {
            exposed.push((host_port, protocol));
        }
    }
    Ok((mappings, exposed))
}

fn parse_mounts(params: &Value) -> HandlerResult<Vec<Value>> {
    let Some(value) = params.get("mounts") else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    let entries = value
        .as_array()
        .ok_or_else(|| invalid_params("mounts deve ser uma lista."))?;
    let mut mounts = Vec::new();
    for entry in entries {
        if !entry.is_object() {
            return Err(invalid_params("Mount inválido em mounts."));
        }
        let source = json_str_any(entry, &["source", "src"], "");
        let destination = json_str_any(entry, &["destination", "target", "dst"], "");
        if source.is_empty() || destination.is_empty() {
            continue;
        }
        if !source.starts_with('/') || has_traversal(&source) {
            return Err(invalid_params(format!(
                "Origem do volume inválida: “{source}”. Use um caminho absoluto, sem “..”."
            )));
        }
        if !destination.starts_with('/') || has_traversal(&destination) {
            return Err(invalid_params(format!(
                "Destino do volume inválido: “{destination}”. Use um caminho absoluto, sem “..”."
            )));
        }
        if !Path::new(&source).exists() {
            return Err(invalid_params(format!(
                "O caminho “{source}” não existe no host."
            )));
        }
        let read_only = json_bool_any(entry, &["readOnly", "read_only", "ro"], false);
        let options = if read_only {
            vec![json!("rbind"), json!("ro")]
        } else {
            vec![json!("rbind"), json!("rw")]
        };
        mounts.push(json!({
            "type": "bind",
            "source": source,
            "destination": destination,
            "options": options,
        }));
    }
    Ok(mounts)
}

fn parse_command(params: &Value) -> Vec<String> {
    let Some(value) = param_value(params, &["command", "cmd"]) else {
        return Vec::new();
    };
    match value {
        Value::Array(items) => items
            .iter()
            .filter_map(value_to_string)
            .filter(|part| !part.is_empty())
            .collect(),
        Value::String(text) => split_command(text),
        _ => Vec::new(),
    }
}

fn strings_map(map: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, value) in map {
        if let Some(text) = value_to_string(value) {
            out.insert(key.clone(), Value::String(text));
        }
    }
    out
}

pub async fn create(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let image = require_str(
        params,
        &["image", "reference"],
        "Informe a imagem do container.",
    )?;
    let name = param_str(params, &["name"])
        .unwrap_or_default()
        .trim()
        .to_string();
    validate_container_name(&name)?;

    let restart_policy = param_str(params, &["restartPolicy", "restart_policy"])
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if !restart_policy.is_empty()
        && !matches!(
            restart_policy.as_str(),
            "no" | "always" | "unless-stopped" | "on-failure"
        )
    {
        return Err(invalid_params(format!(
            "Política de restart inválida: “{restart_policy}” (use no, always, unless-stopped ou on-failure)."
        )));
    }
    let restart_tries = param_i64(params, &["restartTries", "restart_tries"])
        .unwrap_or(0)
        .max(0);
    let cpus = param_f64(params, &["cpus"]).unwrap_or(0.0);
    if !(0.0..=1024.0).contains(&cpus) {
        return Err(invalid_params("Limite de CPU inválido (use até 1024)."));
    }
    let memory_mb = param_i64(params, &["memoryMb", "memory_mb", "memory"]).unwrap_or(0);
    if !(0..=1_048_576).contains(&memory_mb) {
        return Err(invalid_params(
            "Limite de memória inválido (use MB, até 1 TiB).",
        ));
    }
    let expose_lan = param_bool(params, &["exposeLan", "expose_lan"]).unwrap_or(false);

    if !image_exists(inner, &image).await? {
        return Err(coded_error(
            codes::PODSTACK_NOT_FOUND,
            "PODSTACK_IMAGE_NOT_FOUND",
            format!("A imagem “{image}” não está disponível localmente."),
            Some(image.clone()),
            Some("Baixe a imagem (images.pull) e tente de novo.".into()),
            false,
        ));
    }

    let (portmappings, exposed_ports) = parse_ports(params, expose_lan)?;
    if expose_lan {
        if exposed_ports.is_empty() {
            return Err(invalid_params(
                "Informe ao menos uma porta publicada para expor na LAN.",
            ));
        }
        if exposed_ports.len() > 32 {
            return Err(invalid_params(
                "No máximo 32 portas podem ser expostas por container.",
            ));
        }
    }
    let mounts = parse_mounts(params)?;
    check_name_conflict(inner, &name).await?;

    let mut body = Map::new();
    body.insert("image".into(), json!(image));
    if !name.is_empty() {
        body.insert("name".into(), json!(name));
    }
    let command = parse_command(params);
    if !command.is_empty() {
        body.insert("command".into(), json!(command));
    }
    let env = strings_map(&env_from_params(params, &["env"]));
    if !env.is_empty() {
        body.insert("env".into(), Value::Object(env));
    }
    if !portmappings.is_empty() {
        body.insert("portmappings".into(), Value::Array(portmappings));
    }
    if !mounts.is_empty() {
        body.insert("mounts".into(), Value::Array(mounts));
    }
    let labels = strings_map(&labels_from_params(params, &["labels"]));
    if !labels.is_empty() {
        body.insert("labels".into(), Value::Object(labels));
    }
    let work_dir = param_str(params, &["workDir", "work_dir"]).unwrap_or_default();
    if !work_dir.is_empty() {
        body.insert("work_dir".into(), json!(work_dir));
    }
    let user = param_str(params, &["user"]).unwrap_or_default();
    if !user.is_empty() {
        body.insert("user".into(), json!(user));
    }
    if !restart_policy.is_empty() {
        body.insert("restart_policy".into(), json!(restart_policy));
        if restart_policy == "on-failure" && restart_tries > 0 {
            body.insert("restart_tries".into(), json!(restart_tries));
        }
    }
    let network = param_str(params, &["network"]).unwrap_or_default();
    if !network.trim().is_empty() {
        let network = network.trim().to_string();
        body.insert("netns".into(), json!({"nsmode": "bridge"}));
        let mut networks = Map::new();
        networks.insert(network, json!({}));
        body.insert("networks".into(), Value::Object(networks));
    }
    if cpus > 0.0 || memory_mb > 0 {
        let mut limits = Map::new();
        if cpus > 0.0 {
            let cpus_milli = (cpus * 1000.0).round() as i64;
            limits.insert(
                "cpu".into(),
                json!({"quota": cpus_milli * 100, "period": 100_000}),
            );
        }
        if memory_mb > 0 {
            limits.insert("memory".into(), json!({"limit": memory_mb * 1024 * 1024}));
        }
        body.insert("resource_limits".into(), Value::Object(limits));
    }
    if param_bool(params, &["readOnly", "read_only"]).unwrap_or(false) {
        body.insert("read_only_filesystem".into(), json!(true));
    }
    if param_bool(params, &["remove"]).unwrap_or(false) {
        body.insert("remove".into(), json!(true));
    }
    if param_bool(params, &["init"]).unwrap_or(false) {
        body.insert("init".into(), json!(true));
    }
    if param_bool(params, &["privileged"]).unwrap_or(false) {
        body.insert("privileged".into(), json!(true));
    }

    let created = post_create(inner, &Value::Object(body)).await?;
    let start = param_bool(params, &["start"]).unwrap_or(true);
    if start {
        start_container(inner, &created).await?;
    }
    let warnings = if expose_lan {
        vec![
            "Exposição LAN em modo sem helper: as portas foram publicadas em 0.0.0.0, mas o firewall não foi alterado automaticamente.".to_string(),
        ]
    } else {
        Vec::new()
    };
    let instructions = if expose_lan {
        firewall_instructions(&exposed_ports, true)
    } else {
        Vec::new()
    };
    Ok(json!({
        "id": created,
        "started": start,
        "exposeLan": expose_lan,
        "warnings": warnings,
        "firewallInstructions": instructions,
    }))
}

pub(crate) async fn post_create(inner: &Arc<Inner>, body: &Value) -> HandlerResult<String> {
    let response = inner
        .client
        .send_json_body(
            Method::POST,
            "/containers/create",
            &[],
            body,
            Duration::from_secs(60),
        )
        .await?;
    if !matches!(response.status, 200 | 201) {
        return Err(inner
            .client
            .map_http_error(&response, "Falha ao criar o container."));
    }
    let value = response.json()?;
    let id = json_str_any(&value, &["Id", "id"], "");
    if id.is_empty() {
        return Err(internal_error(
            "O Podman não retornou o ID do container.",
            None,
        ));
    }
    Ok(id)
}

pub(crate) async fn start_container(inner: &Arc<Inner>, id: &str) -> HandlerResult<()> {
    let response = inner
        .client
        .post_empty(
            &format!("/containers/{}/start", enc(id)),
            &[],
            Duration::from_secs(60),
        )
        .await?;
    if matches!(response.status, 200 | 204 | 304) {
        Ok(())
    } else {
        Err(inner
            .client
            .map_http_error(&response, "Falha ao iniciar o container."))
    }
}

pub async fn duplicate(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let inspect = inspect_value(inner, &id).await?;
    let config = inspect.get("Config").cloned().unwrap_or(Value::Null);
    let image = json_str_any(&config, &["Image", "image"], "");
    if image.is_empty() {
        return Err(internal_error(
            "Inspect sem imagem para duplicar.",
            Some(id.clone()),
        ));
    }
    let mut new_name = param_str(params, &["name"])
        .unwrap_or_default()
        .trim()
        .to_string();
    if new_name.is_empty() {
        new_name = format!("{}-copy", id.chars().take(12).collect::<String>());
    }
    validate_container_name(&new_name)?;
    check_name_conflict(inner, &new_name).await?;

    let mut body = Map::new();
    body.insert("image".into(), json!(image));
    body.insert("name".into(), json!(new_name));
    let work_dir = json_str_any(&config, &["WorkingDir", "work_dir"], "");
    if !work_dir.is_empty() {
        body.insert("work_dir".into(), json!(work_dir));
    }
    let user = json_str_any(&config, &["User", "user"], "");
    if !user.is_empty() {
        body.insert("user".into(), json!(user));
    }
    let command = string_list_from_value(config.get("Cmd").or_else(|| config.get("cmd")));
    if !command.is_empty() {
        body.insert("command".into(), json!(command));
    }
    let mut env = Map::new();
    if let Some(entries) = config.get("Env").and_then(|v| v.as_array()) {
        for entry in entries {
            if let Some(text) = entry.as_str() {
                if let Some((key, value)) = text.split_once('=') {
                    if !key.is_empty() {
                        env.insert(key.to_string(), Value::String(value.to_string()));
                    }
                }
            }
        }
    }
    if !env.is_empty() {
        body.insert("env".into(), Value::Object(env));
    }
    let mut ports = Vec::new();
    if let Some(bindings) = inspect
        .get("HostConfig")
        .and_then(|v| v.get("PortBindings"))
        .and_then(|v| v.as_object())
    {
        for (key, hosts) in bindings {
            let Some((port_part, protocol)) = key.split_once('/') else {
                continue;
            };
            let container_port: i64 = port_part.parse().unwrap_or(0);
            if container_port <= 0 {
                continue;
            }
            let Some(hosts) = hosts.as_array() else {
                continue;
            };
            for host in hosts {
                let host_port = json_int_any(host, &["HostPort", "host_port"], 0);
                if host_port <= 0 {
                    continue;
                }
                let host_ip = json_str_any(host, &["HostIp", "host_ip"], "0.0.0.0");
                ports.push(json!({
                    "host_ip": if host_ip.is_empty() { "0.0.0.0".to_string() } else { host_ip },
                    "host_port": host_port,
                    "container_port": container_port,
                    "protocol": protocol.to_lowercase(),
                }));
            }
        }
    }
    if !ports.is_empty() {
        body.insert("portmappings".into(), Value::Array(ports));
    }
    let mut mounts = Vec::new();
    if let Some(entries) = inspect.get("Mounts").and_then(|v| v.as_array()) {
        for mount in entries {
            let source = json_str_any(mount, &["Source", "source"], "");
            let destination = json_str_any(mount, &["Destination", "destination"], "");
            if source.is_empty() || destination.is_empty() {
                continue;
            }
            let read_only = !json_bool_any(mount, &["RW", "rw"], true);
            let options = if read_only {
                vec![json!("rbind"), json!("ro")]
            } else {
                vec![json!("rbind"), json!("rw")]
            };
            mounts.push(json!({
                "type": "bind",
                "source": source,
                "destination": destination,
                "options": options,
            }));
        }
    }
    if !mounts.is_empty() {
        body.insert("mounts".into(), Value::Array(mounts));
    }
    let labels = labels_from_inspect(&config);
    if !labels.is_empty() {
        body.insert("labels".into(), Value::Object(strings_map(&labels)));
    }

    let created = post_create(inner, &Value::Object(body)).await?;
    start_container(inner, &created).await?;
    Ok(json!({"id": created, "source": id, "started": true}))
}

fn published_ports(inspect: &Value) -> PublishedPorts {
    let mut result = PublishedPorts::default();
    let bindings = inspect
        .get("HostConfig")
        .and_then(|v| v.get("PortBindings"))
        .and_then(|v| v.as_object());
    let Some(bindings) = bindings else {
        return result;
    };
    for (key, hosts) in bindings {
        let Some((port_part, protocol)) = key.split_once('/') else {
            continue;
        };
        let protocol = protocol.trim().to_lowercase();
        if protocol != "tcp" && protocol != "udp" {
            result.unsupported_protocol = true;
            continue;
        }
        let Some(hosts) = hosts.as_array() else {
            continue;
        };
        for host in hosts {
            let host_port = json_int_any(host, &["HostPort", "host_port"], 0);
            if host_port <= 0 {
                continue;
            }
            result.any = true;
            let host_ip = json_str_any(host, &["HostIp", "host_ip"], "");
            if !host_ip.is_empty() && host_ip != "0.0.0.0" && host_ip != "::" {
                result.wildcard_only = false;
            }
            result.ports.push((host_port, protocol.clone()));
            let _ = port_part;
        }
    }
    result
}

struct PublishedPorts {
    ports: Vec<(i64, String)>,
    any: bool,
    wildcard_only: bool,
    unsupported_protocol: bool,
}

impl Default for PublishedPorts {
    fn default() -> Self {
        Self {
            ports: Vec::new(),
            any: false,
            wildcard_only: true,
            unsupported_protocol: false,
        }
    }
}

pub async fn expose_lan(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let expose = param_bool(params, &["expose"]).unwrap_or(false);
    let inspect = inspect_value(inner, &id).await?;
    let published = published_ports(&inspect);
    if published.unsupported_protocol {
        return Err(unsupported(
            "O firewall da LAN só gerencia portas tcp e udp.",
            None,
        ));
    }
    if !published.any {
        return Err(crate::util::error_with(
            codes::JSONRPC_INVALID_PARAMS,
            "O container não publica portas.",
            None,
            Some("Publique portas ao criar o container.".into()),
            false,
        ));
    }
    if !published.wildcard_only {
        return Err(unsupported(
            "As portas publicadas não estão em 0.0.0.0. Recrie o container com a opção 'Expor na LAN'.",
            Some(
                "Remova o container e crie-o novamente com 'Expor na LAN'.".into(),
            ),
        ));
    }
    let port_strings: Vec<String> = published
        .ports
        .iter()
        .map(|(port, protocol)| format!("{port}/{protocol}"))
        .collect();
    let instructions = firewall_instructions(&published.ports, expose);
    let warnings = vec![
        "Exposição LAN em modo sem helper: nenhuma regra de firewall foi alterada; execute as instruções manualmente.".to_string(),
    ];
    Ok(json!({
        "id": id,
        "expose": expose,
        "ports": port_strings,
        "applied": false,
        "warnings": warnings,
        "firewallInstructions": instructions,
    }))
}

pub async fn lifecycle(inner: &Arc<Inner>, action: &str, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let encoded = enc(&id);
    match action {
        "start" => {
            start_container(inner, &id).await?;
        }
        "stop" | "restart" => {
            let timeout = param_i64(params, &["timeoutSeconds", "timeout_seconds", "timeout"])
                .unwrap_or(10)
                .clamp(0, 3600)
                .to_string();
            let response = inner
                .client
                .post_empty(
                    &format!("/containers/{encoded}/{action}"),
                    &[("t", timeout.as_str())],
                    Duration::from_secs(120),
                )
                .await?;
            if !matches!(response.status, 200 | 204 | 304) {
                return Err(inner
                    .client
                    .map_http_error(&response, &format!("Falha ao {action} o container.")));
            }
        }
        "pause" | "unpause" => {
            let response = inner
                .client
                .post_empty(
                    &format!("/containers/{encoded}/{action}"),
                    &[],
                    Duration::from_secs(60),
                )
                .await?;
            if !matches!(response.status, 200 | 204) {
                return Err(inner
                    .client
                    .map_http_error(&response, &format!("Falha ao {action} o container.")));
            }
        }
        "kill" => {
            let signal = param_str(params, &["signal"]).unwrap_or_default();
            let response = if signal.trim().is_empty() {
                inner
                    .client
                    .post_empty(
                        &format!("/containers/{encoded}/kill"),
                        &[],
                        Duration::from_secs(60),
                    )
                    .await?
            } else {
                inner
                    .client
                    .post_empty(
                        &format!("/containers/{encoded}/kill"),
                        &[("signal", signal.as_str())],
                        Duration::from_secs(60),
                    )
                    .await?
            };
            if !matches!(response.status, 200 | 204 | 304) {
                return Err(inner
                    .client
                    .map_http_error(&response, "Falha ao enviar sinal ao container."));
            }
        }
        "remove" => {
            let force = param_bool(params, &["force"]).unwrap_or(false);
            let volumes = param_bool(params, &["volumes"]).unwrap_or(false);
            let response = inner
                .client
                .send(
                    Method::DELETE,
                    &format!("/containers/{encoded}"),
                    &[
                        ("force", if force { "true" } else { "false" }),
                        ("volumes", if volumes { "true" } else { "false" }),
                    ],
                    None,
                    Duration::from_secs(120),
                    32 * 1024 * 1024,
                )
                .await?;
            if !matches!(response.status, 200 | 204) {
                return Err(inner
                    .client
                    .map_http_error(&response, "Falha ao remover o container."));
            }
        }
        "checkpoint" => {
            let leave_running =
                param_bool(params, &["leaveRunning", "leave_running"]).unwrap_or(false);
            let tcp_established =
                param_bool(params, &["tcpEstablished", "tcp_established"]).unwrap_or(false);
            let response = inner
                .client
                .post_empty(
                    &format!("/containers/{encoded}/checkpoint"),
                    &[
                        ("keep", "false"),
                        ("leaveRunning", if leave_running { "true" } else { "false" }),
                        (
                            "tcpEstablished",
                            if tcp_established { "true" } else { "false" },
                        ),
                    ],
                    Duration::from_secs(120),
                )
                .await?;
            if !matches!(response.status, 200 | 204) {
                return Err(inner
                    .client
                    .map_http_error(&response, "Falha ao criar o checkpoint do container."));
            }
        }
        "restore" => {
            let tcp_established =
                param_bool(params, &["tcpEstablished", "tcp_established"]).unwrap_or(false);
            let response = inner
                .client
                .post_empty(
                    &format!("/containers/{encoded}/restore"),
                    &[(
                        "tcpEstablished",
                        if tcp_established { "true" } else { "false" },
                    )],
                    Duration::from_secs(120),
                )
                .await?;
            if !matches!(response.status, 200 | 204) {
                return Err(inner
                    .client
                    .map_http_error(&response, "Falha ao restaurar o checkpoint do container."));
            }
        }
        other => {
            return Err(invalid_params(format!("Ação inválida: {other}")));
        }
    }
    Ok(json!({"id": id, "ok": true}))
}

pub async fn rename(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let new_name = require_str(
        params,
        &["name", "newName", "new_name"],
        "Informe o novo nome do container.",
    )?;
    validate_container_name(&new_name)?;
    let response = inner
        .client
        .post_empty(
            &format!("/containers/{}/rename", enc(&id)),
            &[("name", new_name.as_str())],
            Duration::from_secs(60),
        )
        .await?;
    if !matches!(response.status, 200 | 204) {
        return Err(inner
            .client
            .map_http_error(&response, "Falha ao renomear o container."));
    }
    Ok(json!({"id": id, "ok": true}))
}

pub async fn top(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let value = inner
        .client
        .get_json(&format!("/containers/{}/top", enc(&id)), &[])
        .await?;
    let titles = value
        .get("Titles")
        .or_else(|| value.get("titles"))
        .cloned()
        .unwrap_or_else(|| json!([]));
    let processes = value
        .get("Processes")
        .or_else(|| value.get("processes"))
        .cloned()
        .unwrap_or_else(|| json!([]));
    Ok(json!({"id": id, "titles": titles, "processes": processes}))
}

pub async fn changes(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let value = inner
        .client
        .get_json(&format!("/containers/{}/changes", enc(&id)), &[])
        .await?;
    let raw_entries = value
        .as_array()
        .cloned()
        .or_else(|| value.get("changes").and_then(|v| v.as_array()).cloned())
        .unwrap_or_default();
    let changes: Vec<Value> = raw_entries
        .iter()
        .map(|entry| {
            json!({
                "path": json_str_any(entry, &["Path", "path"], ""),
                "kind": json_int_any(entry, &["Kind", "kind"], 0),
            })
        })
        .collect();
    Ok(json!({"id": id, "changes": changes}))
}

pub async fn export(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let path = require_str(
        params,
        &["path", "destination"],
        "Informe o arquivo de destino.",
    )?;
    if has_traversal(&path) {
        return Err(invalid_params_detail("Caminho de destino inválido.", path));
    }
    let size = inner
        .client
        .download_to_file(
            &format!("/containers/{}/export", enc(&id)),
            &[],
            &path,
            Duration::from_secs(600),
            8 * 1024 * 1024 * 1024,
        )
        .await?;
    Ok(json!({"id": id, "path": path, "size": size}))
}

pub async fn commit(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let repo = require_str(params, &["repo"], "Informe o repositório da imagem.")?;
    let tag = param_str(params, &["tag"]).unwrap_or_default();
    let message = param_str(params, &["message", "comment"]).unwrap_or_default();
    let mut query: Vec<(&str, &str)> = vec![("repo", repo.trim())];
    if !tag.trim().is_empty() {
        query.push(("tag", tag.trim()));
    }
    if !message.is_empty() {
        query.push(("comment", message.as_str()));
    }
    let response = inner
        .client
        .post_empty(
            &format!("/containers/{}/commit", enc(&id)),
            &query,
            Duration::from_secs(120),
        )
        .await?;
    if !matches!(response.status, 200 | 201) {
        return Err(inner
            .client
            .map_http_error(&response, "Falha ao criar a imagem."));
    }
    let value = response.json()?;
    let image_id = json_str_any(&value, &["Id", "id"], "");
    if image_id.is_empty() {
        return Err(internal_error(
            "O Podman não retornou o ID da imagem.",
            None,
        ));
    }
    Ok(json!({"id": id, "imageId": image_id}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mount(source: &str, target: &str) -> Value {
        json!({"source": source, "target": target, "readOnly": true})
    }

    #[test]
    fn parse_mounts_matches_gui_volume_rules_for_files_dirs_and_root() {
        let dir = tempfile::tempdir().unwrap();
        let dir_source = dir.path().to_string_lossy().into_owned();
        let file_source = dir.path().join("hosts");
        std::fs::write(&file_source, b"127.0.0.1 localhost").unwrap();
        let file_source = file_source.to_string_lossy().into_owned();
        let missing = dir
            .path()
            .join("missing-source")
            .to_string_lossy()
            .into_owned();

        // Diretório existente, arquivo existente, origem/destino raiz `/` e
        // origem `/` são aceitos pelo engine, como no parse_volume_spec da GUI.
        for source in [&dir_source, &file_source, "/"] {
            let mounts = parse_mounts(&json!({
                "mounts": [mount(source, "/")]
            }))
            .unwrap_or_else(|err| panic!("origem {source} deveria ser aceita: {err}"));
            assert_eq!(mounts.len(), 1);
            assert_eq!(mounts[0]["type"], "bind");
            assert_eq!(mounts[0]["source"].as_str(), Some(source));
            assert_eq!(mounts[0]["destination"], "/");
            assert_eq!(mounts[0]["options"], json!(["rbind", "ro"]));
        }

        // Caminho inexistente, relativo, volume nomeado e `..` são rejeitados.
        for source in [&missing, "pgdata", "/tmp/../etc"] {
            let err = parse_mounts(&json!({
                "mounts": [mount(source, "/data")]
            }))
            .unwrap_err();
            assert_eq!(
                err.code,
                podstack_protocol::codes::JSONRPC_INVALID_PARAMS,
                "origem {source} deveria ser rejeitada"
            );
        }
        let err = parse_mounts(&json!({
            "mounts": [mount(&dir_source, "relative")]
        }))
        .expect_err("destino relativo deveria ser rejeitado");
        assert_eq!(err.code, podstack_protocol::codes::JSONRPC_INVALID_PARAMS);
    }
}
