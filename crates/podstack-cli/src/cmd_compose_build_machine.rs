// SPDX-License-Identifier: GPL-3.0-or-later
//! Compose, builds, máquinas virtuais e port-forward.

use crate::app::{
    duration_ceil_seconds, normalize_lines_output, parse_kv_pairs, parse_mount, parse_size_flag,
    parse_u64, App,
};
use crate::errors::CliFailure;
use crate::output::{line_events_from_value, stats_events_from_value, CommandOutput, StreamEvent};
use podstack_core::path_guard::{allowed_roots, check_allowed_host_path};
use podstack_core::settings::Settings;
use serde_json::{json, Map, Value};
use std::io::IsTerminal;

fn parse_machine_port_spec(spec: &str, lang: crate::globals::Lang) -> Result<Value, CliFailure> {
    let (base, expose_lan) = match spec.split_once('@') {
        Some((base, flag)) => (base, flag.eq_ignore_ascii_case("lan")),
        None => (spec, false),
    };
    let (spec, proto) = match base.split_once('/') {
        Some((spec, proto)) => (spec, proto.to_ascii_lowercase()),
        None => (base, "tcp".to_string()),
    };
    let (host, guest) = spec.split_once(':').ok_or_else(|| {
        CliFailure::usage(
            crate::globals::t(
                lang,
                &format!("porta inválida '{spec}' (use host:guest[/proto][@lan])"),
                &format!("invalid port '{spec}' (use host:guest[/proto][@lan])"),
            ),
            lang,
        )
    })?;
    let host_port = parse_u64(host, "--port", lang)?;
    let guest_port = parse_u64(guest, "--port", lang)?;
    Ok(json!({
        "hostPort": host_port,
        "guestPort": guest_port,
        "protocol": proto,
        "exposeLan": expose_lan,
    }))
}

fn read_user_data_file(raw: &str, lang: crate::globals::Lang) -> Result<String, CliFailure> {
    const MAX_USER_DATA_BYTES: u64 = 1024 * 1024;
    let agent_mode = std::env::var("PODSTACK_CAPABILITY")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);
    let path = if agent_mode {
        let paths = podstack_core::Paths::from_env();
        let settings =
            Settings::load(&paths.config_file).unwrap_or_else(|_| Settings::defaults_for(&paths));
        let roots = allowed_roots(&settings);
        check_allowed_host_path(raw, &roots, false).map_err(|err| {
            CliFailure::from_rpc(podstack_protocol::RpcError::with_data(
                podstack_protocol::codes::PODSTACK_PERMISSION_DENIED,
                format!("Arquivo user-data não permitido: {}", err.message()),
                json!({
                    "field": "userDataPath",
                    "remediation": "Adicione o diretório canônico em agent.allowedLocalPaths.",
                }),
            ))
        })?
    } else {
        std::path::PathBuf::from(raw)
    };
    let metadata = std::fs::metadata(&path).map_err(|_| {
        CliFailure::invalid_params(
            crate::globals::t(
                lang,
                &format!("arquivo user-data não encontrado: '{raw}'"),
                &format!("user-data file not found: '{raw}'"),
            ),
            lang,
        )
    })?;
    if !metadata.is_file() {
        return Err(CliFailure::invalid_params(
            crate::globals::t(
                lang,
                &format!("user-data precisa ser um arquivo: '{raw}'"),
                &format!("user-data must be a regular file: '{raw}'"),
            ),
            lang,
        ));
    }
    if metadata.len() > MAX_USER_DATA_BYTES {
        return Err(CliFailure::invalid_params(
            crate::globals::t(
                lang,
                "user-data excede o limite de 1 MiB.",
                "user-data exceeds the 1 MiB limit.",
            ),
            lang,
        ));
    }
    std::fs::read_to_string(&path).map_err(|err| {
        CliFailure::invalid_params(
            crate::globals::t(
                lang,
                &format!("não foi possível ler user-data: {err}"),
                &format!("could not read user-data: {err}"),
            ),
            lang,
        )
    })
}

fn compose_project_dir(raw: &str) -> String {
    let path = std::path::Path::new(raw);
    if path.is_file() {
        return path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| parent.to_string_lossy().into_owned())
            .unwrap_or_else(|| ".".to_string());
    }
    raw.to_string()
}

impl App<'_> {
    async fn resolve_compose_project_path(&mut self, raw: &str) -> Result<String, CliFailure> {
        let path = std::path::Path::new(raw);
        if path.is_dir() {
            return Ok(raw.to_string());
        }
        if path.is_file() {
            return Ok(compose_project_dir(raw));
        }
        // Caminhos explícitos continuam passando como antes (o engine valida);
        // apenas nomes simples de projeto são resolvidos via compose.list.
        if raw.contains('/') || raw.starts_with('.') || raw.starts_with('~') {
            return Ok(raw.to_string());
        }
        let data = self.call("compose.projects.list", json!({}), false).await?;
        if let Some(items) = data.get("items").and_then(Value::as_array) {
            for item in items {
                let name = item.get("name").and_then(Value::as_str).unwrap_or("");
                let working_dir = item.get("workingDir").and_then(Value::as_str).unwrap_or("");
                if (name == raw || working_dir == raw) && !working_dir.trim().is_empty() {
                    return Ok(working_dir.to_string());
                }
            }
        }
        Err(self.usage(format!(
            "{}: '{raw}' ({} )",
            self.tr(
                "projeto Compose não encontrado",
                "Compose project not found"
            ),
            self.tr(
                "informe um diretório ou nome listado",
                "use a directory or listed name"
            )
        )))
    }

    pub async fn cmd_compose(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("compose <verbo> (use --help)"));
        };
        let verb = match verb_raw.to_ascii_lowercase().as_str() {
            "list" => "ls".to_string(),
            other => other.to_string(),
        };
        let rest = &tail[1..];
        match verb.as_str() {
            "ls" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let params = self.list_params(json!({}));
                let data = self.call("compose.projects.list", params, false).await?;
                let mut out = CommandOutput::new(data.clone());
                out.quiet_values = Some(crate::dispatch::derive_ids(&data));
                Ok(out)
            }
            "up" => {
                let parsed = self.parse(
                    rest,
                    &["file", "service"],
                    &["detach", "no-detach"],
                    &[("-d", "detach"), ("-f", "file"), ("-s", "service")],
                )?;
                let file = parsed.value("file").map(ToString::to_string);
                let raw_project = parsed
                    .positional(0)
                    .map(ToString::to_string)
                    .or_else(|| file.clone())
                    .ok_or_else(|| self.usage("compose up <projectPath>"))?;
                let project = compose_project_dir(&raw_project);
                let detach = !parsed.has("no-detach");
                let mut params = Map::new();
                params.insert("projectPath".into(), json!(project));
                params.insert("detach".into(), json!(detach));
                if let Some(file) = file {
                    params.insert("file".into(), json!(file));
                }
                let services = parsed.values("service");
                if services.len() == 1 {
                    params.insert("service".into(), json!(services[0]));
                } else if !services.is_empty() {
                    params.insert("services".into(), json!(services));
                }
                let data = self.mutate("compose.up", Value::Object(params)).await?;
                Ok(CommandOutput::new(data))
            }
            "down" => {
                let parsed = self.parse(rest, &[], &["volumes"], &[("-v", "volumes")])?;
                let project = self.require_positional(
                    &parsed,
                    0,
                    "projectPath",
                    "compose down <projectPath>",
                )?;
                let project = self.resolve_compose_project_path(&project).await?;
                self.confirm_destructive(
                    "Derrubar projeto Compose?",
                    "Bring down Compose project?",
                )?;
                let data = self
                    .mutate(
                        "compose.down",
                        json!({"projectPath": project, "volumes": parsed.has("volumes")}),
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "restart" | "stop" | "start" => {
                let parsed = self.parse(rest, &["service"], &[], &[("-s", "service")])?;
                let project = self.require_positional(
                    &parsed,
                    0,
                    "projectPath",
                    &format!("compose {verb} <projectPath> [--service S]"),
                )?;
                let project = self.resolve_compose_project_path(&project).await?;
                let mut params = Map::new();
                params.insert("projectPath".into(), json!(project));
                if let Some(service) = parsed.value("service") {
                    params.insert("service".into(), json!(service));
                }
                let data = self
                    .mutate(&format!("compose.{verb}"), Value::Object(params))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "logs" => {
                let parsed =
                    self.parse(rest, &["service", "tail"], &["follow"], &[("-f", "follow")])?;
                let project =
                    self.require_positional(&parsed, 0, "project", "compose logs <project>")?;
                let mut params = Map::new();
                params.insert("project".into(), json!(project));
                if let Some(service) = parsed.value("service") {
                    params.insert("service".into(), json!(service));
                }
                if let Some(tail) = parsed.value("tail") {
                    params.insert("tail".into(), json!(parse_u64(tail, "--tail", self.lang)?));
                }
                let follow = parsed.has("follow");
                params.insert("follow".into(), json!(follow));
                if let Some(duration) = self.globals.for_duration {
                    params.insert(
                        "followSeconds".into(),
                        json!(duration_ceil_seconds(duration)),
                    );
                } else if follow {
                    params.insert("followSeconds".into(), json!(10));
                }
                let data = self
                    .call("compose.logs.subscribe", Value::Object(params), false)
                    .await?;
                let source = format!("compose:{}", parsed.positional(0).unwrap_or(""));
                Ok(normalize_lines_output(data, &source, "stdout").0)
            }
            _ => Err(self.usage(format!(
                "{}: compose {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }

    pub async fn cmd_build(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("build <verbo> (use --help)"));
        };
        let verb = match verb_raw.to_ascii_lowercase().as_str() {
            "list" => "ls".to_string(),
            "remove" => "rm".to_string(),
            other => other.to_string(),
        };
        let rest = &tail[1..];
        match verb.as_str() {
            "create" => {
                let parsed = self.parse(
                    rest,
                    &["tag", "file", "build-arg", "platform", "trigger"],
                    &[],
                    &[("-t", "tag"), ("-f", "file")],
                )?;
                let context = self.require_positional(
                    &parsed,
                    0,
                    "context",
                    "build create <context> -t <tag>",
                )?;
                let tag = parsed
                    .value("tag")
                    .map(ToString::to_string)
                    .or_else(|| parsed.positional(1).map(ToString::to_string))
                    .ok_or_else(|| self.usage("build create exige --tag/-t <tag>"))?;
                let mut params = Map::new();
                params.insert("contextPath".into(), json!(context));
                params.insert("tag".into(), json!(tag));
                if let Some(file) = parsed.value("file") {
                    params.insert("dockerfile".into(), json!(file));
                }
                if let Some(trigger) = parsed.value("trigger") {
                    params.insert("trigger".into(), json!(trigger));
                }
                let build_args =
                    parse_kv_pairs(&parsed.values("build-arg"), "--build-arg", self.lang)?;
                if !build_args.is_empty() {
                    params.insert("buildArgs".into(), Value::Object(build_args));
                }
                let mut platforms = Vec::new();
                for raw in parsed.values("platform") {
                    for item in raw.split(',') {
                        let trimmed = item.trim();
                        if !trimmed.is_empty() {
                            platforms.push(trimmed.to_string());
                        }
                    }
                }
                if platforms.len() == 1 {
                    params.insert("platform".into(), json!(platforms[0]));
                } else if platforms.len() > 1 {
                    params.insert("platforms".into(), json!(platforms));
                }
                let data = self.mutate("builds.start", Value::Object(params)).await?;
                let events = line_events_from_value(&data, "build", "stdout");
                Ok(CommandOutput::new(data).with_events(events))
            }
            "ls" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let params = self.list_params(json!({}));
                let data = self.call("builds.list", params, false).await?;
                let mut out = CommandOutput::new(data.clone());
                out.quiet_values = Some(crate::dispatch::derive_ids(&data));
                Ok(out)
            }
            "get" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "build get <id>")?;
                let data = self.call("builds.get", json!({"id": id}), false).await?;
                Ok(CommandOutput::new(data))
            }
            "logs" => {
                let parsed = self.parse(rest, &["tail"], &["follow"], &[("-f", "follow")])?;
                let id = self.require_positional(&parsed, 0, "id", "build logs <id>")?;
                let mut params = Map::new();
                params.insert("id".into(), json!(id));
                if let Some(tail) = parsed.value("tail") {
                    params.insert("tail".into(), json!(parse_u64(tail, "--tail", self.lang)?));
                }
                let follow = parsed.has("follow");
                params.insert("follow".into(), json!(follow));
                if let Some(duration) = self.globals.for_duration {
                    params.insert(
                        "followSeconds".into(),
                        json!(duration_ceil_seconds(duration)),
                    );
                } else if follow {
                    params.insert("followSeconds".into(), json!(10));
                }
                let data = match self
                    .call("builds.logs", Value::Object(params.clone()), false)
                    .await
                {
                    Ok(data) => data,
                    Err(failure)
                        if failure.err.code
                            == podstack_protocol::codes::JSONRPC_METHOD_NOT_FOUND =>
                    {
                        self.call("builds.get", json!({"id": params["id"]}), false)
                            .await?
                    }
                    Err(failure) => return Err(failure),
                };
                let source = format!("build:{}", params["id"].as_str().unwrap_or(""));
                let mut out = normalize_lines_output(data.clone(), &source, "stdout").0;
                if out.jsonl_events.is_empty() {
                    if let Some(steps) = data.get("steps").and_then(Value::as_array) {
                        let mut events = Vec::new();
                        for step in steps {
                            for key in ["output", "log", "line"] {
                                if let Some(text) = step.get(key).and_then(Value::as_str) {
                                    for line in text.split('\n') {
                                        if !line.is_empty() {
                                            events.push(StreamEvent::line(
                                                line.to_string(),
                                                Some("stdout".into()),
                                                Some(source.clone()),
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                        let human = events
                            .iter()
                            .filter_map(|e| e.data.get("line").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                            .join("\n");
                        if !human.is_empty() {
                            out.human = Some(format!("{human}\n"));
                        }
                        out.jsonl_events = events;
                    }
                }
                Ok(out)
            }
            "cancel" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "build cancel <id>")?;
                let data = self.mutate("builds.cancel", json!({"id": id})).await?;
                Ok(CommandOutput::new(data))
            }
            "rm" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "build rm <id>")?;
                self.confirm_destructive("Remover build?", "Remove build?")?;
                let data = self.mutate("builds.remove", json!({"id": id})).await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage(format!(
                "{}: build {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }

    pub async fn cmd_machine(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("machine <verbo> (use --help)"));
        };
        let verb = match verb_raw.to_ascii_lowercase().as_str() {
            "list" => "ls".to_string(),
            "info" | "inspect" => "get".to_string(),
            "remove" => "delete".to_string(),
            other => other.to_string(),
        };
        let rest = &tail[1..];
        match verb.as_str() {
            "distros" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let params = self.list_params(json!({}));
                let data = self.call("machines.distros", params, false).await?;
                Ok(CommandOutput::new(data))
            }
            "ls" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let params = self.list_params(json!({}));
                let data = self.call("machines.list", params, false).await?;
                let mut out = CommandOutput::new(data.clone());
                out.quiet_values = Some(crate::dispatch::derive_ids(&data));
                Ok(out)
            }
            "get" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "machine get <id>")?;
                let data = self.call("machines.get", json!({"id": id}), false).await?;
                Ok(CommandOutput::new(data))
            }
            "create" => self.cmd_machine_create(rest).await,
            "start" | "stop" | "restart" => {
                let parsed = self.parse(rest, &[], &["force"], &[("-f", "force")])?;
                let id =
                    self.require_positional(&parsed, 0, "id", &format!("machine {verb} <id>"))?;
                let mut params = Map::new();
                params.insert("id".into(), json!(id));
                if matches!(verb.as_str(), "stop" | "restart") && parsed.has("force") {
                    params.insert("force".into(), json!(true));
                }
                let data = self
                    .mutate(&format!("machines.{verb}"), Value::Object(params))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "delete" => {
                let parsed = self.parse(rest, &[], &["force"], &[("-f", "force")])?;
                let id = self.require_positional(&parsed, 0, "id", "machine delete <id>")?;
                self.confirm_destructive("Remover máquina virtual?", "Delete virtual machine?")?;
                let data = self
                    .mutate(
                        "machines.delete",
                        json!({"id": id, "force": parsed.has("force")}),
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "rename" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "machine rename <id> <name>")?;
                let name =
                    self.require_positional(&parsed, 1, "name", "machine rename <id> <name>")?;
                let data = self
                    .mutate("machines.rename", json!({"id": id, "name": name}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "clone" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "machine clone <id> <name>")?;
                let name =
                    self.require_positional(&parsed, 1, "name", "machine clone <id> <name>")?;
                let data = self
                    .mutate("machines.clone", json!({"id": id, "name": name}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "update" => {
                let parsed = self.parse(
                    rest,
                    &["cpus", "memory", "disk"],
                    &["forward-agent", "no-forward-agent"],
                    &[],
                )?;
                let id =
                    self.require_positional(&parsed, 0, "id", "machine update <id> [flags]")?;
                let mut params = Map::new();
                params.insert("id".into(), json!(id));
                if let Some(cpus) = parsed.value("cpus") {
                    params.insert("cpus".into(), json!(parse_u64(cpus, "--cpus", self.lang)?));
                }
                if let Some(memory) = parsed.value("memory") {
                    params.insert(
                        "memoryBytes".into(),
                        json!(parse_size_flag(memory, "--memory", self.lang)?),
                    );
                }
                if let Some(disk) = parsed.value("disk") {
                    params.insert(
                        "diskBytes".into(),
                        json!(parse_size_flag(disk, "--disk", self.lang)?),
                    );
                }
                if parsed.has("forward-agent") {
                    params.insert("forwardSshAgent".into(), json!(true));
                }
                if parsed.has("no-forward-agent") {
                    params.insert("forwardSshAgent".into(), json!(false));
                }
                if params.len() <= 1 {
                    return Err(self.usage("machine update exige ao menos uma flag de alteração"));
                }
                let data = self
                    .mutate("machines.update", Value::Object(params))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "default" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let mut params = Map::new();
                if let Some(name) = parsed.positional(0) {
                    params.insert("name".into(), json!(name));
                }
                let data = if params.is_empty() {
                    self.call("machines.default", Value::Object(params), false)
                        .await?
                } else {
                    self.mutate("machines.default", Value::Object(params))
                        .await?
                };
                Ok(CommandOutput::new(data))
            }
            "logs" => {
                let parsed = self.parse(rest, &["tail"], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "machine logs <id>")?;
                let mut params = Map::new();
                params.insert("id".into(), json!(id));
                if let Some(tail) = parsed.value("tail") {
                    params.insert("tail".into(), json!(parse_u64(tail, "--tail", self.lang)?));
                }
                let data = self
                    .call("machines.logs", Value::Object(params), false)
                    .await?;
                let source = format!("machine:{}", parsed.positional(0).unwrap_or(""));
                Ok(normalize_lines_output(data, &source, "stdout").0)
            }
            "console" => {
                let parsed = self.parse(
                    rest,
                    &["tail-bytes"],
                    &["no-follow", "follow"],
                    &[("-f", "follow")],
                )?;
                let id = self.require_positional(
                    &parsed,
                    0,
                    "id",
                    "machine console <id> [--no-follow]",
                )?;
                let mut params = Map::new();
                params.insert("id".into(), json!(id.clone()));
                if let Some(tail) = parsed.value("tail-bytes") {
                    params.insert(
                        "tailBytes".into(),
                        json!(parse_u64(tail, "--tail-bytes", self.lang)?),
                    );
                }
                let data = if parsed.has("no-follow") {
                    self.call("machines.console.read", Value::Object(params), false)
                        .await?
                } else {
                    if let Some(duration) = self.globals.for_duration {
                        params.insert(
                            "followSeconds".into(),
                            json!(duration_ceil_seconds(duration)),
                        );
                    } else if parsed.has("follow") {
                        params.insert("followSeconds".into(), json!(10));
                    }
                    self.call("machines.console", Value::Object(params), false)
                        .await?
                };
                let source = format!("machine:{id}");
                if let Some(text) = data.get("data").and_then(Value::as_str) {
                    let events = line_events_from_value(&data, &source, "stdout");
                    let human = if text.ends_with('\n') {
                        text.to_string()
                    } else {
                        format!("{text}\n")
                    };
                    Ok(CommandOutput::new(data)
                        .with_human(human)
                        .with_events(events))
                } else {
                    Ok(normalize_lines_output(data, &source, "stdout").0)
                }
            }
            "ssh" => self.cmd_machine_ssh(rest).await,
            "exec" | "run" => self.cmd_machine_exec(rest).await,
            "files" => self.cmd_machine_files(rest).await,
            "pull" | "push" => {
                let parsed =
                    self.parse(rest, &["output", "destination"], &[], &[("-o", "output")])?;
                let id = self.require_positional(
                    &parsed,
                    0,
                    "id",
                    &format!("machine {verb} <id> <origem> <destino>"),
                )?;
                let first = self.require_positional(
                    &parsed,
                    1,
                    "path",
                    &format!("machine {verb} <id> <origem> <destino>"),
                )?;
                let second = self.require_positional(
                    &parsed,
                    2,
                    "destination",
                    &format!("machine {verb} <id> <origem> <destino>"),
                )?;
                let data = if verb == "pull" {
                    self.mutate(
                        "machines.files.download",
                        json!({"id": id, "path": first, "destination": second}),
                    )
                    .await?
                } else {
                    self.mutate(
                        "machines.files.upload",
                        json!({"id": id, "path": second, "sourcePath": first}),
                    )
                    .await?
                };
                Ok(CommandOutput::new(data))
            }
            "stats" => {
                let parsed = self.parse(rest, &["interval"], &["once"], &[])?;
                let id = self.require_positional(
                    &parsed,
                    0,
                    "id",
                    "machine stats <id> [--once|--interval]",
                )?;
                if let Some(interval) = parsed.value("interval") {
                    crate::globals::parse_duration(interval).ok_or_else(|| {
                        self.usage(self.tr("intervalo inválido", "invalid interval"))
                    })?;
                }
                let _ = parsed.has("once");
                // Sem canal de notificações no transporte atual: uma amostra.
                let data = self
                    .call("machines.stats", json!({"id": id}), false)
                    .await?;
                let events = stats_events_from_value(&data, "machine");
                Ok(CommandOutput::new(data).with_events(events))
            }
            "port" => self.cmd_machine_port(rest).await,
            "snapshot" => self.cmd_machine_snapshot(rest).await,
            "export" => {
                let parsed = self.parse(rest, &[], &["force"], &[("-f", "force")])?;
                let id = self.require_positional(&parsed, 0, "id", "machine export <id> <path>")?;
                let path =
                    self.require_positional(&parsed, 1, "path", "machine export <id> <path>")?;
                let data = self
                    .mutate(
                        "machines.export",
                        json!({"id": id, "path": path, "force": parsed.has("force")}),
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "import" => {
                let parsed = self.parse(rest, &["name"], &["force"], &[("-f", "force")])?;
                let path = self.require_positional(&parsed, 0, "path", "machine import <path>")?;
                if parsed.has("force") {
                    self.confirm_destructive(
                        "Importar substituindo máquina existente?",
                        "Import replacing existing machine?",
                    )?;
                }
                let mut params = Map::new();
                params.insert("path".into(), json!(path));
                if let Some(name) = parsed.value("name") {
                    params.insert("name".into(), json!(name));
                }
                params.insert("force".into(), json!(parsed.has("force")));
                let data = self
                    .mutate("machines.import", Value::Object(params))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "serial" | "usb" | "audio" => self.cmd_machine_devices(&verb, rest).await,
            _ => Err(self.usage(format!(
                "{}: machine {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }

    async fn cmd_machine_create(&mut self, rest: &[String]) -> Result<CommandOutput, CliFailure> {
        let parsed = self.parse(
            rest,
            &[
                "version",
                "arch",
                "cpus",
                "memory",
                "disk",
                "user",
                "user-data",
                "mount",
            ],
            &[
                "isolate-network",
                "forward-ssh-agent",
                "isolated",
                "password-stdin",
            ],
            &[],
        )?;
        let distro_raw =
            self.require_positional(&parsed, 0, "distro", "machine create <distro> <name>")?;
        let name = self.require_positional(&parsed, 1, "name", "machine create <distro> <name>")?;
        let mut params = Map::new();
        params.insert("name".into(), json!(name));
        let mut distro = distro_raw.clone();
        let mut version = parsed.value("version").map(ToString::to_string);
        if version.is_none() {
            if let Some((d, v)) = distro_raw.split_once(':') {
                if !d.is_empty() && !v.is_empty() {
                    distro = d.to_string();
                    version = Some(v.to_string());
                }
            }
        }
        params.insert("distro".into(), json!(distro));
        if let Some(version) = version {
            params.insert("version".into(), json!(version));
        }
        if let Some(arch) = parsed.value("arch") {
            params.insert("arch".into(), json!(arch));
        }
        if let Some(cpus) = parsed.value("cpus") {
            params.insert("cpus".into(), json!(parse_u64(cpus, "--cpus", self.lang)?));
        }
        if let Some(memory) = parsed.value("memory") {
            params.insert(
                "memoryBytes".into(),
                json!(parse_size_flag(memory, "--memory", self.lang)?),
            );
        }
        if let Some(disk) = parsed.value("disk") {
            params.insert(
                "diskBytes".into(),
                json!(parse_size_flag(disk, "--disk", self.lang)?),
            );
        }
        if let Some(user) = parsed.value("user") {
            params.insert("user".into(), json!(user));
        }
        if let Some(user_data_path) = parsed.value("user-data") {
            let content = read_user_data_file(user_data_path, self.lang)?;
            params.insert("userData".into(), json!(content));
        }
        if parsed.has("isolate-network") {
            params.insert("isolateNetwork".into(), json!(true));
        }
        if parsed.has("forward-ssh-agent") {
            params.insert("forwardSshAgent".into(), json!(true));
        }
        if parsed.has("isolated") {
            params.insert("isolated".into(), json!(true));
        }
        let mut mounts = Vec::new();
        for spec in parsed.values("mount") {
            mounts.push(parse_mount(&spec, self.lang)?);
        }
        if !mounts.is_empty() {
            params.insert("mounts".into(), json!(mounts));
        }
        if parsed.has("password-stdin") {
            let password = self.read_stdin_line().ok_or_else(|| {
                self.usage(self.tr(
                    "senha ausente no stdin (--password-stdin)",
                    "missing password on stdin (--password-stdin)",
                ))
            })?;
            params.insert("password".into(), json!(password));
        }
        let data = self
            .mutate("machines.create", Value::Object(params))
            .await?;
        Ok(CommandOutput::new(data))
    }

    async fn cmd_machine_exec(&mut self, rest: &[String]) -> Result<CommandOutput, CliFailure> {
        let parsed = self.parse(rest, &["user", "workdir", "stdin-text"], &["stdin"], &[])?;
        let id = self.require_positional(&parsed, 0, "id", "machine exec <id> -- <cmd...>")?;
        let command: Vec<String> = if !parsed.rest.is_empty() {
            parsed.rest.clone()
        } else if parsed.positionals.len() > 1 {
            parsed.positionals[1..].to_vec()
        } else {
            return Err(self.usage("machine exec exige -- <cmd...>"));
        };
        let mut params = Map::new();
        params.insert("id".into(), json!(id));
        params.insert("command".into(), json!(command));
        if let Some(user) = parsed.value("user") {
            params.insert("user".into(), json!(user));
        }
        if let Some(workdir) = parsed.value("workdir") {
            params.insert("workDir".into(), json!(workdir));
        }
        if let Some(timeout) = self.globals.timeout {
            params.insert(
                "timeoutSeconds".into(),
                json!(duration_ceil_seconds(timeout)),
            );
        }
        if let Some(text) = parsed.value("stdin-text") {
            params.insert("stdin".into(), json!(text));
        } else if parsed.has("stdin") {
            let stdin = self.read_stdin_all();
            params.insert("stdin".into(), json!(stdin));
        }
        if self.globals.dry_run {
            return Ok(CommandOutput::new(
                self.crate_dry_run("machines.exec", &Value::Object(params)),
            ));
        }
        let data = self
            .call("machines.exec", Value::Object(params), true)
            .await?;
        Ok(self.exec_output(data))
    }

    async fn cmd_machine_ssh(&mut self, rest: &[String]) -> Result<CommandOutput, CliFailure> {
        let parsed = self.parse(rest, &[], &[], &[])?;
        let explicit_id = parsed.positional(0).map(ToString::to_string);
        let id = match explicit_id {
            Some(id) => id,
            None => {
                let default = self.call("machines.default", json!({}), false).await?;
                default
                    .get("name")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
                    .ok_or_else(|| self.usage("machine ssh sem <id> e sem máquina padrão"))?
            }
        };
        let command: Vec<String> = if !parsed.rest.is_empty() {
            parsed.rest.clone()
        } else if parsed.positionals.len() > 1 {
            parsed.positionals[1..].to_vec()
        } else {
            Vec::new()
        };
        if !command.is_empty() {
            let mut params = Map::new();
            params.insert("id".into(), json!(id));
            params.insert("command".into(), json!(command));
            if let Some(timeout) = self.globals.timeout {
                params.insert(
                    "timeoutSeconds".into(),
                    json!(duration_ceil_seconds(timeout)),
                );
            }
            if self.globals.dry_run {
                return Ok(CommandOutput::new(
                    self.crate_dry_run("machines.exec", &Value::Object(params)),
                ));
            }
            let data = self
                .call("machines.exec", Value::Object(params), true)
                .await?;
            return Ok(self.exec_output(data));
        }
        let data = self.call("machines.ssh", json!({"id": id}), false).await?;
        if !self.json_mode() && std::io::stdin().is_terminal() {
            let host = data
                .get("host")
                .and_then(Value::as_str)
                .unwrap_or("127.0.0.1");
            let port = data.get("port").and_then(Value::as_u64).unwrap_or(22);
            let user = data.get("user").and_then(Value::as_str).unwrap_or("root");
            let identity = data.get("identityFile").and_then(Value::as_str);
            let forward_agent = data
                .get("forwardAgent")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut cmd = std::process::Command::new("ssh");
            cmd.arg("-p")
                .arg(port.to_string())
                .arg("-o")
                .arg("StrictHostKeyChecking=accept-new")
                .arg("-o")
                .arg("IdentitiesOnly=yes");
            if let Some(identity) = identity {
                cmd.arg("-i").arg(identity);
            }
            if forward_agent {
                cmd.arg("-A");
            }
            cmd.arg(format!("{user}@{host}"));
            if let Ok(status) = cmd.status() {
                let mut out = CommandOutput::new(Value::Null);
                out.exit_code = status.code().unwrap_or(1);
                return Ok(out);
            }
        }
        Ok(CommandOutput::new(data))
    }

    async fn cmd_machine_files(&mut self, rest: &[String]) -> Result<CommandOutput, CliFailure> {
        let sub = rest
            .first()
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let tail = if rest.is_empty() { &[][..] } else { &rest[1..] };
        match sub.as_str() {
            "ls" | "list" => {
                let parsed = self.parse(tail, &["path"], &[], &[])?;
                let id =
                    self.require_positional(&parsed, 0, "id", "machine files ls <id> [--path P]")?;
                let mut params = Map::new();
                params.insert("id".into(), json!(id));
                if let Some(path) = parsed.value("path") {
                    params.insert("path".into(), json!(path));
                }
                let data = self
                    .call("machines.files.list", Value::Object(params), false)
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "download" => {
                let parsed =
                    self.parse(tail, &["output", "destination"], &[], &[("-o", "output")])?;
                let id = self.require_positional(
                    &parsed,
                    0,
                    "id",
                    "machine files download <id> <path> -o <destino>",
                )?;
                let path = self.require_positional(
                    &parsed,
                    1,
                    "path",
                    "machine files download <id> <path> -o <destino>",
                )?;
                let destination = parsed
                    .value("output")
                    .or_else(|| parsed.value("destination"))
                    .map(ToString::to_string)
                    .or_else(|| parsed.positional(2).map(ToString::to_string))
                    .ok_or_else(|| self.usage("download exige destino (-o <arquivo>)"))?;
                let data = self
                    .mutate(
                        "machines.files.download",
                        json!({"id": id, "path": path, "destination": destination}),
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "upload" => {
                let parsed = self.parse(tail, &["source", "path"], &[], &[])?;
                let id = self.require_positional(
                    &parsed,
                    0,
                    "id",
                    "machine files upload <id> <origem> <destino>",
                )?;
                let source = parsed
                    .value("source")
                    .map(ToString::to_string)
                    .or_else(|| parsed.positional(1).map(ToString::to_string))
                    .ok_or_else(|| self.usage("upload exige origem local"))?;
                let path = parsed
                    .value("path")
                    .map(ToString::to_string)
                    .or_else(|| parsed.positional(2).map(ToString::to_string))
                    .ok_or_else(|| self.usage("upload exige caminho remoto"))?;
                let data = self
                    .mutate(
                        "machines.files.upload",
                        json!({"id": id, "path": path, "sourcePath": source}),
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage("machine files <ls|download|upload>")),
        }
    }

    async fn cmd_machine_port(&mut self, rest: &[String]) -> Result<CommandOutput, CliFailure> {
        let sub = rest
            .first()
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let tail = if rest.is_empty() { &[][..] } else { &rest[1..] };
        match sub.as_str() {
            "ls" | "list" => {
                let parsed = self.parse(tail, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "machine port ls <id>")?;
                let data = self
                    .call("machines.ports.list", json!({"id": id}), false)
                    .await?;
                let mut out = CommandOutput::new(data.clone());
                out.quiet_values = Some(crate::dispatch::derive_ids(&data));
                Ok(out)
            }
            "add" => {
                let parsed = self.parse(tail, &["host", "guest", "label"], &["udp", "lan"], &[])?;
                let id = self.require_positional(
                    &parsed,
                    0,
                    "id",
                    "machine port add <id> --host H --guest G",
                )?;
                let host = parsed
                    .value("host")
                    .ok_or_else(|| self.usage("machine port add exige --host <porta>"))?;
                let guest = parsed
                    .value("guest")
                    .ok_or_else(|| self.usage("machine port add exige --guest <porta>"))?;
                let host_port = parse_u64(host, "--host", self.lang)?;
                let guest_port = parse_u64(guest, "--guest", self.lang)?;
                let mut port = json!({
                    "hostPort": host_port,
                    "guestPort": guest_port,
                    "protocol": if parsed.has("udp") { "udp" } else { "tcp" },
                    "exposeLan": parsed.has("lan"),
                });
                if let Some(label) = parsed.value("label") {
                    port["label"] = json!(label);
                }
                if self.globals.dry_run {
                    return Ok(CommandOutput::new(self.crate_dry_run(
                        "machines.ports.set",
                        &json!({"id": id, "add": port}),
                    )));
                }
                let current = self
                    .call("machines.ports.list", json!({"id": id}), false)
                    .await?;
                let mut ports = current
                    .get("items")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                ports.push(port);
                let data = self
                    .mutate("machines.ports.set", json!({"id": id, "ports": ports}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "rm" | "remove" => {
                let parsed = self.parse(tail, &[], &[], &[])?;
                let id =
                    self.require_positional(&parsed, 0, "id", "machine port rm <id> <porta|id>")?;
                let target =
                    self.require_positional(&parsed, 1, "port", "machine port rm <id> <porta|id>")?;
                if self.globals.dry_run {
                    return Ok(CommandOutput::new(self.crate_dry_run(
                        "machines.ports.set",
                        &json!({"id": id, "remove": target}),
                    )));
                }
                let current = self
                    .call("machines.ports.list", json!({"id": id}), false)
                    .await?;
                let ports: Vec<Value> = current
                    .get("items")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter(|item| {
                                let id_match = item
                                    .get("id")
                                    .and_then(Value::as_str)
                                    .map(|v| v == target)
                                    .unwrap_or(false);
                                let port_match = item
                                    .get("hostPort")
                                    .and_then(Value::as_u64)
                                    .map(|p| p.to_string() == target)
                                    .unwrap_or(false)
                                    || item
                                        .get("guestPort")
                                        .and_then(Value::as_u64)
                                        .map(|p| p.to_string() == target)
                                        .unwrap_or(false);
                                !(id_match || port_match)
                            })
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                let data = self
                    .mutate("machines.ports.set", json!({"id": id, "ports": ports}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "set" => {
                let parsed = self.parse(tail, &["port", "label"], &[], &[])?;
                let id =
                    self.require_positional(&parsed, 0, "id", "machine port set <id> --port H:G")?;
                let labels = parsed.values("label");
                let specs = parsed.values("port");
                if labels.len() > specs.len() {
                    return Err(self.usage(self.tr(
                        "cada --label corresponde a um --port na mesma ordem",
                        "each --label corresponds to one --port in order",
                    )));
                }
                let mut ports = Vec::new();
                for (index, spec) in specs.iter().enumerate() {
                    let mut port = parse_machine_port_spec(spec, self.lang)?;
                    if let Some(label) = labels.get(index) {
                        if !label.is_empty() {
                            port["label"] = json!(label);
                        }
                    }
                    ports.push(port);
                }
                let data = self
                    .mutate("machines.ports.set", json!({"id": id, "ports": ports}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage("machine port <ls|add|rm|set>")),
        }
    }

    async fn cmd_machine_snapshot(&mut self, rest: &[String]) -> Result<CommandOutput, CliFailure> {
        let sub = rest
            .first()
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let tail = if rest.is_empty() { &[][..] } else { &rest[1..] };
        match sub.as_str() {
            "ls" | "list" => {
                let parsed = self.parse(tail, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "machine snapshot ls <id>")?;
                let data = self
                    .call("machines.snapshots.list", json!({"id": id}), false)
                    .await?;
                let mut out = CommandOutput::new(data.clone());
                out.quiet_values = Some(crate::dispatch::derive_ids(&data));
                Ok(out)
            }
            "create" => {
                let parsed = self.parse(tail, &[], &[], &[])?;
                let id = self.require_positional(
                    &parsed,
                    0,
                    "id",
                    "machine snapshot create <id> <name>",
                )?;
                let name = self.require_positional(
                    &parsed,
                    1,
                    "name",
                    "machine snapshot create <id> <name>",
                )?;
                let data = self
                    .mutate("machines.snapshots.create", json!({"id": id, "name": name}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "restore" => {
                let parsed = self.parse(tail, &[], &[], &[])?;
                let id = self.require_positional(
                    &parsed,
                    0,
                    "id",
                    "machine snapshot restore <id> <name>",
                )?;
                let name = self.require_positional(
                    &parsed,
                    1,
                    "name",
                    "machine snapshot restore <id> <name>",
                )?;
                self.confirm_destructive(
                    "Restaurar snapshot (descarta o disco atual)?",
                    "Restore snapshot (discards current disk)?",
                )?;
                let data = self
                    .mutate(
                        "machines.snapshots.restore",
                        json!({"id": id, "name": name}),
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "rm" | "remove" => {
                let parsed = self.parse(tail, &[], &[], &[])?;
                let id =
                    self.require_positional(&parsed, 0, "id", "machine snapshot rm <id> <name>")?;
                let name =
                    self.require_positional(&parsed, 1, "name", "machine snapshot rm <id> <name>")?;
                self.confirm_destructive("Remover snapshot?", "Remove snapshot?")?;
                let data = self
                    .mutate("machines.snapshots.remove", json!({"id": id, "name": name}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage("machine snapshot <ls|create|restore|rm>")),
        }
    }

    async fn cmd_machine_devices(
        &mut self,
        kind: &str,
        rest: &[String],
    ) -> Result<CommandOutput, CliFailure> {
        let sub = rest
            .first()
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let tail = if rest.is_empty() { &[][..] } else { &rest[1..] };
        let parsed = self.parse(tail, &[], &[], &[])?;
        let id =
            self.require_positional(&parsed, 0, "id", &format!("machine {kind} <verbo> <id>"))?;
        match (kind, sub.as_str()) {
            ("audio", "on") | ("audio", "off") => {
                let data = self
                    .mutate(
                        "machines.audio.set",
                        json!({"id": id, "enabled": sub == "on"}),
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            (_, "ls") | (_, "list") => {
                let method = format!("machines.{kind}.list");
                let data = self.call(&method, json!({"id": id}), false).await?;
                Ok(CommandOutput::new(data))
            }
            ("serial", "attach") | ("serial", "detach") => {
                let path = self.require_positional(
                    &parsed,
                    1,
                    "path",
                    "machine serial attach <id> <path>",
                )?;
                let data = self
                    .mutate(
                        &format!("machines.serial.{sub}"),
                        json!({"id": id, "path": path}),
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            ("usb", "attach") | ("usb", "detach") => {
                let bus = self.require_positional(
                    &parsed,
                    1,
                    "bus",
                    "machine usb attach <id> <bus> <address>",
                )?;
                let address = self.require_positional(
                    &parsed,
                    2,
                    "address",
                    "machine usb attach <id> <bus> <address>",
                )?;
                let data = self
                    .mutate(
                        &format!("machines.usb.{sub}"),
                        json!({"id": id, "bus": parse_u64(&bus, "bus", self.lang)?, "address": parse_u64(&address, "address", self.lang)?}),
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage(format!("machine {kind} <verbo> inválido"))),
        }
    }

    pub async fn cmd_port_forward(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("port-forward <start|ls|stop>"));
        };
        let verb = match verb_raw.to_ascii_lowercase().as_str() {
            "list" => "ls".to_string(),
            other => other.to_string(),
        };
        let rest = &tail[1..];
        match verb.as_str() {
            "start" => {
                let parsed =
                    self.parse(rest, &["resource", "local-port", "remote-port"], &[], &[])?;
                let namespace = self.require_positional(
                    &parsed,
                    0,
                    "namespace",
                    "port-forward start <namespace> <pod> <local:remote>",
                )?;
                let pod = self.require_positional(
                    &parsed,
                    1,
                    "pod",
                    "port-forward start <namespace> <pod> <local:remote>",
                )?;
                let mut local_port = parsed
                    .value("local-port")
                    .map(|v| parse_u64(v, "--local-port", self.lang))
                    .transpose()?;
                let mut remote_port = parsed
                    .value("remote-port")
                    .map(|v| parse_u64(v, "--remote-port", self.lang))
                    .transpose()?;
                if let Some(spec) = parsed.positional(2) {
                    let (l, r) = spec
                        .split_once(':')
                        .ok_or_else(|| self.usage("port-forward start espera <local>:<remote>"))?;
                    if local_port.is_none() {
                        local_port = Some(parse_u64(l, "local", self.lang)?);
                    }
                    if remote_port.is_none() {
                        remote_port = Some(parse_u64(r, "remote", self.lang)?);
                    }
                }
                let local_port =
                    local_port.ok_or_else(|| self.usage("port-forward start exige porta local"))?;
                let remote_port = remote_port
                    .ok_or_else(|| self.usage("port-forward start exige porta remota"))?;
                let mut params = Map::new();
                params.insert("namespace".into(), json!(namespace));
                params.insert("pod".into(), json!(pod));
                params.insert("localPort".into(), json!(local_port));
                params.insert("remotePort".into(), json!(remote_port));
                params.insert(
                    "resource".into(),
                    json!(parsed.value("resource").unwrap_or("pod")),
                );
                let data = self
                    .mutate("k8s.portforward.start", Value::Object(params))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "ls" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let params = self.list_params(json!({}));
                let data = self.call("k8s.portforward.list", params, false).await?;
                Ok(CommandOutput::new(data))
            }
            "stop" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "port-forward stop <id>")?;
                let data = self
                    .mutate("k8s.portforward.stop", json!({"id": id}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage(format!(
                "{}: port-forward {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }
}
