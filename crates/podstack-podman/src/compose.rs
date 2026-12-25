// SPDX-License-Identifier: GPL-3.0-or-later
//! Compose básico via provider externo (`docker-compose`, `podman-compose`,
//! `podman compose`, `docker compose` ou plugin), com `DOCKER_HOST` apontando
//! para o socket do Podman, timeout e locks por diretório de projeto.

use crate::containers::{list_raw, normalize_container};
use crate::logs::{collect_logs, LogLine};
use crate::util::{
    coded_error, conflict, invalid_params_detail, not_found, param_bool, param_f64, param_i64,
    param_str, require_str, timeout_error, HandlerResult,
};
use crate::Inner;
use podstack_protocol::codes;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Command;

#[derive(Debug, Clone)]
pub struct ComposeProvider {
    pub program: String,
    pub prefix_args: Vec<String>,
}

fn is_executable(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(metadata) => metadata.is_file() && (metadata.permissions().mode() & 0o111 != 0),
        Err(_) => false,
    }
}

fn find_in_path(name: &str) -> Option<String> {
    if name.contains('/') {
        let path = Path::new(name);
        return is_executable(path).then(|| name.to_string());
    }
    let path_var = std::env::var("PATH").ok()?;
    for dir in path_var.split(':') {
        if dir.is_empty() {
            continue;
        }
        let candidate = Path::new(dir).join(name);
        if is_executable(&candidate) {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

fn compose_provider_missing() -> podstack_protocol::RpcError {
    let remediation = if Path::new("/etc/debian_version").exists() {
        "sudo apt install podman-compose"
    } else {
        "sudo dnf install docker-compose"
    };
    coded_error(
        codes::PODSTACK_UNSUPPORTED,
        "PODSTACK_COMPOSE_PROVIDER_MISSING",
        "Nenhum provider Compose encontrado.",
        Some("Instale podman-compose ou docker-compose-v2.".into()),
        Some(remediation.into()),
        false,
    )
}

async fn command_available(program: &str, args: &[&str]) -> bool {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    match tokio::time::timeout(Duration::from_secs(15), command.status()).await {
        Ok(Ok(status)) => status.success(),
        _ => false,
    }
}

async fn resolve_provider(inner: &Arc<Inner>) -> HandlerResult<ComposeProvider> {
    {
        let cache = match inner.compose_provider.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(provider) = cache.as_ref() {
            return Ok(provider.clone());
        }
    }

    let provider = if let Ok(override_name) = std::env::var("PODSTACK_COMPOSE_PROVIDER") {
        let trimmed = override_name.trim().to_string();
        if !trimmed.is_empty() {
            let resolved = find_in_path(&trimmed).unwrap_or(trimmed);
            Some(ComposeProvider {
                program: resolved,
                prefix_args: Vec::new(),
            })
        } else {
            None
        }
    } else {
        None
    };

    let provider = if provider.is_some() {
        provider
    } else if let Some(standalone) = find_in_path("docker-compose") {
        Some(ComposeProvider {
            program: standalone,
            prefix_args: Vec::new(),
        })
    } else if let Some(standalone) = find_in_path("podman-compose") {
        Some(ComposeProvider {
            program: standalone,
            prefix_args: Vec::new(),
        })
    } else if command_available("podman", &["compose", "version"]).await {
        Some(ComposeProvider {
            program: "podman".into(),
            prefix_args: vec!["compose".into()],
        })
    } else if command_available("docker", &["compose", "version"]).await {
        Some(ComposeProvider {
            program: "docker".into(),
            prefix_args: vec!["compose".into()],
        })
    } else {
        None
    };

    let provider = if provider.is_some() {
        provider
    } else {
        let mut found = None;
        match std::env::var("PODSTACK_DOCKER_COMPOSE_PLUGIN") {
            Ok(value) => {
                if !value.trim().is_empty() && is_executable(Path::new(value.trim())) {
                    found = Some(value.trim().to_string());
                }
            }
            Err(_) => {
                for candidate in [
                    "/usr/libexec/docker/cli-plugins/docker-compose",
                    "/usr/lib/docker/cli-plugins/docker-compose",
                    "/usr/local/lib/docker/cli-plugins/docker-compose",
                ] {
                    if is_executable(Path::new(candidate)) {
                        found = Some(candidate.to_string());
                        break;
                    }
                }
            }
        }
        found.map(|program| ComposeProvider {
            program,
            prefix_args: Vec::new(),
        })
    };

    let Some(provider) = provider else {
        return Err(compose_provider_missing());
    };
    let mut cache = match inner.compose_provider.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    *cache = Some(provider.clone());
    Ok(provider)
}

fn compose_error_detail(stderr_text: &str, stdout_text: &str) -> String {
    let source = if stderr_text.trim().is_empty() {
        stdout_text
    } else {
        stderr_text
    };
    let mut kept = Vec::new();
    for raw in source.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.contains("Emulate Docker CLI using podman")
            || line.contains("Executing external compose provider")
        {
            continue;
        }
        kept.push(line.to_string());
    }
    if kept.is_empty() {
        return source.trim().chars().take(400).collect();
    }
    let errors: Vec<&String> = kept
        .iter()
        .filter(|line| {
            let lower = line.to_lowercase();
            lower.starts_with("error") || lower.starts_with("erro")
        })
        .collect();
    let chosen: Vec<String> = if errors.is_empty() {
        let start = kept.len().saturating_sub(3);
        kept[start..].to_vec()
    } else {
        errors.into_iter().cloned().collect()
    };
    chosen.join(" ").chars().take(400).collect()
}

async fn run_compose(
    inner: &Arc<Inner>,
    project_path: &str,
    compose_file: Option<&str>,
    args: &[String],
    timeout_seconds: i64,
) -> HandlerResult<()> {
    let provider = resolve_provider(inner).await?;
    let mut command = Command::new(&provider.program);
    command.args(&provider.prefix_args);
    command.arg("--project-directory").arg(project_path);
    if let Some(file) = compose_file {
        command.arg("-f").arg(file);
    }
    command.args(args);
    command
        .env(
            "DOCKER_HOST",
            format!("unix://{}", inner.client.socket_path()),
        )
        .env("COMPOSE_ANSI", "never")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let child = command.spawn().map_err(|err| {
        coded_error(
            codes::JSONRPC_INTERNAL_ERROR,
            "PODSTACK_COMPOSE_ERROR",
            "Falha ao iniciar o provider Compose.",
            Some(err.to_string()),
            None,
            false,
        )
    })?;
    let timeout = Duration::from_secs(timeout_seconds.clamp(1, 600) as u64);
    let output = match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(err)) => {
            return Err(coded_error(
                codes::JSONRPC_INTERNAL_ERROR,
                "PODSTACK_COMPOSE_ERROR",
                "Falha ao aguardar o provider Compose.",
                Some(err.to_string()),
                None,
                false,
            ))
        }
        Err(_) => {
            return Err(timeout_error(
                "O Compose excedeu o tempo limite.",
                Some(format!("diretório: {project_path}")),
            ))
        }
    };
    let stdout_text = String::from_utf8_lossy(&output.stdout);
    let stderr_text = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        let detail = compose_error_detail(&stderr_text, &stdout_text);
        return Err(coded_error(
            codes::JSONRPC_INTERNAL_ERROR,
            "PODSTACK_COMPOSE_ERROR",
            "O Compose falhou.",
            Some(detail),
            None,
            false,
        ));
    }
    Ok(())
}

pub async fn action(inner: &Arc<Inner>, action: &str, params: &Value) -> HandlerResult<Value> {
    let project_path = require_str(
        params,
        &["projectPath", "projectDir", "project_dir", "path", "dir"],
        "Informe o diretório do projeto Compose.",
    )?;
    let project_dir = Path::new(&project_path);
    if !project_dir.is_dir() {
        return Err(crate::util::invalid_params_detail(
            "Diretório do projeto inválido.",
            project_path,
        ));
    }
    let services: Vec<String> = match params.get("services").and_then(Value::as_array) {
        Some(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .collect(),
        None => {
            let service = param_str(params, &["service"]).unwrap_or_default();
            if service.trim().is_empty() {
                Vec::new()
            } else {
                vec![service.trim().to_string()]
            }
        }
    };
    let service = services.first().cloned().unwrap_or_default();
    let compose_file = param_str(params, &["file", "composeFile", "compose_file"])
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(|value| {
            let raw = Path::new(&value);
            let resolved = if raw.is_absolute() {
                raw.to_path_buf()
            } else {
                project_dir.join(raw)
            };
            if !resolved.is_file() {
                return Err(invalid_params_detail(
                    "Arquivo Compose inválido ou não encontrado.",
                    resolved.to_string_lossy().into_owned(),
                ));
            }
            Ok(resolved.to_string_lossy().into_owned())
        })
        .transpose()?;
    let timeout_seconds = param_i64(params, &["timeoutSeconds", "timeout_seconds", "timeout"])
        .unwrap_or(600)
        .clamp(1, 600);

    let lock = inner.compose_lock(&project_path);
    let _guard = match lock.try_lock() {
        Ok(guard) => guard,
        Err(_) => {
            return Err(conflict(
                "Já existe uma operação Compose em andamento para este projeto.",
                Some(project_path.clone()),
                Some("Aguarde a operação atual terminar e tente de novo.".into()),
            ))
        }
    };

    let mut args: Vec<String> = Vec::new();
    match action {
        "up" => {
            args.push("up".into());
            let detach = param_bool(params, &["detach"]).unwrap_or(true);
            if detach {
                args.push("-d".into());
            }
            for name in &services {
                args.push(name.clone());
            }
        }
        "down" => {
            args.push("down".into());
            if param_bool(params, &["volumes"]).unwrap_or(false) {
                args.push("--volumes".into());
            }
        }
        "restart" | "stop" | "start" => {
            args.push(action.to_string());
            for name in &services {
                args.push(name.clone());
            }
        }
        other => {
            return Err(crate::util::invalid_params(format!(
                "Ação Compose inválida: {other}"
            )))
        }
    }

    run_compose(
        inner,
        &project_path,
        compose_file.as_deref(),
        &args,
        timeout_seconds,
    )
    .await?;
    Ok(json!({
        "projectPath": project_path,
        "service": service,
        "services": services,
        "action": action,
        "ok": true,
    }))
}

fn find_config_file(working_dir: &str) -> Option<String> {
    if working_dir.trim().is_empty() {
        return None;
    }
    for candidate in [
        "compose.yaml",
        "compose.yml",
        "docker-compose.yaml",
        "docker-compose.yml",
    ] {
        let path = Path::new(working_dir).join(candidate);
        if path.is_file() {
            return Some(path.to_string_lossy().into_owned());
        }
    }
    None
}

pub async fn projects_list(inner: &Arc<Inner>, _params: &Value) -> HandlerResult<Value> {
    let raw = list_raw(inner, true).await?;
    struct ServiceAgg {
        container_ids: Vec<String>,
        status: String,
    }
    struct ProjectAgg {
        working_dir: String,
        config_files: Vec<String>,
        services: BTreeMap<String, ServiceAgg>,
    }
    let mut projects: BTreeMap<String, ProjectAgg> = BTreeMap::new();
    for item in raw {
        let container = normalize_container(&item);
        let labels = container
            .get("labels")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let project = labels
            .get("com.docker.compose.project")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if project.is_empty() {
            continue;
        }
        let service = labels
            .get("com.docker.compose.service")
            .and_then(|v| v.as_str())
            .unwrap_or("default")
            .to_string();
        let working_dir = labels
            .get("com.docker.compose.project.working_dir")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let config_files_raw = labels
            .get("com.docker.compose.project.config_files")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let state = container
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();
        let running = state == "running";
        let entry = projects.entry(project).or_insert_with(|| ProjectAgg {
            working_dir: String::new(),
            config_files: Vec::new(),
            services: BTreeMap::new(),
        });
        if entry.working_dir.is_empty() && !working_dir.is_empty() {
            entry.working_dir = working_dir;
        }
        if entry.config_files.is_empty() && !config_files_raw.is_empty() {
            entry.config_files = config_files_raw
                .split(',')
                .map(|part| part.trim().to_string())
                .filter(|part| !part.is_empty())
                .collect();
        }
        let service_entry = entry.services.entry(service).or_insert_with(|| ServiceAgg {
            container_ids: Vec::new(),
            status: if running {
                "running".into()
            } else {
                "stopped".into()
            },
        });
        if let Some(id) = container.get("id").and_then(|v| v.as_str()) {
            service_entry.container_ids.push(id.to_string());
        }
        let new_status = if running { "running" } else { "stopped" };
        if service_entry.status != new_status {
            service_entry.status = "partial".into();
        }
    }
    let mut items = Vec::new();
    for (name, project) in projects {
        let mut any_running = false;
        let mut any_stopped = false;
        let mut services = Vec::new();
        for (service_name, service) in &project.services {
            match service.status.as_str() {
                "running" => any_running = true,
                "stopped" => any_stopped = true,
                _ => {
                    any_running = true;
                    any_stopped = true;
                }
            }
            services.push(json!({
                "name": service_name,
                "containerIds": service.container_ids,
                "status": service.status,
            }));
        }
        let status = if any_running && any_stopped {
            "partial"
        } else if any_running {
            "running"
        } else {
            "stopped"
        };
        let mut config_files = project.config_files.clone();
        if config_files.is_empty() {
            if let Some(found) = find_config_file(&project.working_dir) {
                config_files.push(found);
            }
        }
        items.push(json!({
            "name": name,
            "workingDir": project.working_dir,
            "configFiles": config_files,
            "services": services,
            "status": status,
        }));
    }
    let total = items.len();
    Ok(json!({"items": items, "total": total}))
}

pub async fn logs_subscribe(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let project = require_str(
        params,
        &["project", "projectName", "name"],
        "Informe o projeto Compose.",
    )?;
    let service_filter = param_str(params, &["service"]).unwrap_or_default();
    let tail = param_i64(params, &["tail"])
        .unwrap_or(200)
        .clamp(0, 100_000);
    let follow_param = param_bool(params, &["follow"]);
    let window_raw = param_f64(
        params,
        &[
            "followSeconds",
            "follow_seconds",
            "forSeconds",
            "durationSeconds",
        ],
    );
    let window = window_raw.unwrap_or(1.0).clamp(0.0, 10.0);
    let follow = follow_param.unwrap_or(true) && window > 0.0;
    let max_lines = param_i64(params, &["maxLines", "max_lines", "limit"])
        .unwrap_or(500)
        .clamp(1, 10_000) as usize;

    let raw = list_raw(inner, true).await?;
    let mut targets: Vec<(String, String)> = Vec::new();
    for item in raw {
        let container = normalize_container(&item);
        let labels = container
            .get("labels")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        if labels
            .get("com.docker.compose.project")
            .and_then(|v| v.as_str())
            != Some(project.as_str())
        {
            continue;
        }
        let service = labels
            .get("com.docker.compose.service")
            .and_then(|v| v.as_str())
            .unwrap_or("default")
            .to_string();
        if !service_filter.is_empty() && service != service_filter {
            continue;
        }
        if let Some(id) = container.get("id").and_then(|v| v.as_str()) {
            targets.push((service, id.to_string()));
        }
    }
    if targets.is_empty() {
        return Err(not_found(
            "Nenhum container do projeto encontrado.",
            Some(project),
        ));
    }
    targets.sort();

    let mut set = tokio::task::JoinSet::new();
    for (service, container_id) in targets {
        let inner_clone = Arc::clone(inner);
        set.spawn(async move {
            let result = collect_logs(
                &inner_clone,
                &container_id,
                tail,
                follow,
                window,
                max_lines,
                true,
                None,
            )
            .await;
            (service, container_id, result)
        });
    }
    let mut results = Vec::new();
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok((service, container_id, Ok(collection))) => {
                results.push((service, container_id, collection));
            }
            Ok((_, _, Err(err))) => return Err(err),
            Err(err) => {
                return Err(crate::util::internal_error(
                    "Falha ao coletar logs do Compose.",
                    Some(err.to_string()),
                ))
            }
        }
    }
    results.sort_by(|a, b| (a.0.as_str(), a.1.as_str()).cmp(&(b.0.as_str(), b.1.as_str())));

    let mut lines: Vec<Value> = Vec::new();
    let mut dropped = 0u64;
    let mut truncated = false;
    for (service, container_id, collection) in results {
        dropped = dropped.saturating_add(collection.dropped);
        truncated |= collection.truncated;
        for line in collection.lines {
            let LogLine {
                stream,
                ts,
                line: text,
            } = line;
            if lines.len() >= max_lines {
                dropped = dropped.saturating_add(1);
                truncated = true;
                continue;
            }
            lines.push(json!({
                "project": project,
                "service": service,
                "containerId": container_id,
                "stream": stream,
                "ts": ts,
                "line": text,
            }));
        }
    }
    let subscription_id = inner.next_subscription_id("compose-logs");
    Ok(json!({
        "subscriptionId": subscription_id,
        "project": project,
        "lines": lines,
        "events": [],
        "dropped": dropped,
        "truncated": truncated,
    }))
}
