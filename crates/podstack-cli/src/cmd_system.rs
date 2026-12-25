// SPDX-License-Identifier: GPL-3.0-or-later
//! Sistema, configurações, contextos, eventos, jobs, auditoria, kube, setup e update.

use crate::app::{duration_ceil_seconds, parse_size_flag, parse_u64, App};
use crate::context::ContextFile;
use crate::errors::CliFailure;
use crate::output::{stats_events_from_value, CommandOutput, StreamEvent};
use serde_json::{json, Map, Value};

fn parse_cli_value(text: &str) -> Value {
    let trimmed = text.trim();
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        value
    } else {
        Value::String(text.to_string())
    }
}

impl App<'_> {
    pub async fn cmd_system(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("system <verbo> (use --help)"));
        };
        let verb = verb_raw.to_ascii_lowercase();
        let rest = &tail[1..];
        match verb.as_str() {
            "status" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let data = self.call("system.status", json!({}), false).await?;
                Ok(CommandOutput::new(data))
            }
            "capabilities" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let data = self.call("system.capabilities", json!({}), false).await?;
                Ok(CommandOutput::new(data))
            }
            "df" => {
                let parsed = self.parse(rest, &[], &["detailed"], &[])?;
                let mut params = Map::new();
                if parsed.has("detailed") {
                    params.insert("detailed".into(), json!(true));
                }
                let data = self.call("system.df", Value::Object(params), false).await?;
                Ok(CommandOutput::new(data))
            }
            "doctor" => {
                let parsed = self.parse(rest, &[], &["deep"], &[])?;
                let mut params = Map::new();
                if parsed.has("deep") {
                    params.insert("deep".into(), json!(true));
                }
                let data = self
                    .call("system.doctor", Value::Object(params), false)
                    .await?;
                let mut out = CommandOutput::new(data);
                if out.data.get("ok") == Some(&json!(false)) {
                    out.exit_code = 1;
                }
                Ok(out)
            }
            "report" => {
                let parsed = self.parse(rest, &[], &["include-logs"], &[])?;
                let mut params = Map::new();
                if parsed.has("include-logs") {
                    params.insert("includeLogs".into(), json!(true));
                }
                let data = self
                    .call("system.report", Value::Object(params), false)
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "prune" => self.cmd_system_prune(rest).await,
            "logs" => {
                let parsed = self.parse(
                    rest,
                    &["since", "level", "component", "tail"],
                    &["follow"],
                    &[("-f", "follow")],
                )?;
                let mut params = Map::new();
                if let Some(since) = parsed.value("since") {
                    params.insert("since".into(), json!(since));
                }
                if let Some(level) = parsed.value("level") {
                    params.insert("level".into(), json!(level));
                }
                if let Some(component) = parsed.value("component") {
                    params.insert("component".into(), json!(component));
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
                    .call("system.logs", Value::Object(params), false)
                    .await?;
                Ok(crate::app::normalize_lines_output(data, "system", "stdout").0)
            }
            "stats" => {
                let parsed = self.parse(rest, &["interval"], &["once"], &[])?;
                let mut params = Map::new();
                if let Some(interval) = parsed.value("interval") {
                    let duration = crate::globals::parse_duration(interval).ok_or_else(|| {
                        self.usage(self.tr("intervalo inválido", "invalid interval"))
                    })?;
                    params.insert(
                        "intervalSeconds".into(),
                        json!(duration_ceil_seconds(duration)),
                    );
                }
                if parsed.has("once") {
                    params.insert("once".into(), json!(true));
                }
                let data = self
                    .call("system.stats.subscribe", Value::Object(params), false)
                    .await?;
                let events = stats_events_from_value(&data, "system");
                Ok(CommandOutput::new(data).with_events(events))
            }
            "disk" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let data = self.call("system.disk", json!({}), false).await?;
                Ok(CommandOutput::new(data))
            }
            "emulation" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let data = self.call("system.emulation", json!({}), false).await?;
                Ok(CommandOutput::new(data))
            }
            "engine" => {
                let sub = rest.first().map(|s| s.to_ascii_lowercase());
                match sub.as_deref() {
                    Some("start") => {
                        let data = self.mutate("system.engineStart", json!({})).await?;
                        Ok(CommandOutput::new(data))
                    }
                    _ => Err(self.usage("system engine start")),
                }
            }
            _ => Err(self.usage(format!(
                "{}: system {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }

    async fn cmd_system_prune(&mut self, rest: &[String]) -> Result<CommandOutput, CliFailure> {
        let parsed = self.parse(rest, &[], &["images", "volumes", "build-cache"], &[])?;
        let images = parsed.has("images");
        let volumes = parsed.has("volumes");
        let build_cache = parsed.has("build-cache");
        let default_all = !images && !volumes && !build_cache;
        let do_images = images || default_all;
        let do_volumes = volumes || default_all;
        if self.globals.dry_run {
            let mut plans = Vec::new();
            if do_images {
                plans.push(self.crate_dry_run("images.prune", &json!({"all": true})));
            }
            if do_volumes {
                plans.push(self.crate_dry_run("volumes.prune", &json!({})));
            }
            if build_cache {
                plans.push(self.crate_dry_run("builds.prune", &json!({})));
            }
            return Ok(CommandOutput::new(json!({
                "dryRun": true,
                "wouldChange": true,
                "plans": plans,
            })));
        }
        self.confirm_destructive("Remove recursos não usados?", "Prune unused resources?")?;
        let mut data = Map::new();
        if do_images {
            data.insert(
                "images".into(),
                self.mutate("images.prune", json!({"all": true})).await?,
            );
        }
        if do_volumes {
            data.insert(
                "volumes".into(),
                self.mutate("volumes.prune", json!({})).await?,
            );
        }
        if build_cache {
            data.insert(
                "buildCache".into(),
                self.mutate("builds.prune", json!({})).await?,
            );
        }
        Ok(CommandOutput::new(Value::Object(data)))
    }

    pub async fn cmd_config(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("config <verbo> (use --help)"));
        };
        let verb = verb_raw.to_ascii_lowercase();
        let rest = &tail[1..];
        match verb.as_str() {
            "show" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let data = self.call("settings.get", json!({}), false).await?;
                Ok(CommandOutput::new(data).preserve_keys())
            }
            "get" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let mut params = Map::new();
                if let Some(key) = parsed.positional(0) {
                    params.insert("key".into(), json!(key));
                }
                let data = self
                    .call("settings.get", Value::Object(params), false)
                    .await?;
                Ok(CommandOutput::new(data).preserve_keys())
            }
            "set" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let key = self.require_positional(&parsed, 0, "key", "config set <key> <value>")?;
                let value_text =
                    self.require_positional(&parsed, 1, "value", "config set <key> <value>")?;
                let value = parse_cli_value(&value_text);
                let data = self
                    .mutate("settings.set", json!({"key": key, "value": value}))
                    .await?;
                Ok(CommandOutput::new(data).preserve_keys())
            }
            "add" | "remove" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let key = self.require_positional(
                    &parsed,
                    0,
                    "key",
                    &format!("config {verb} <key> <value>"),
                )?;
                let value_text = self.require_positional(
                    &parsed,
                    1,
                    "value",
                    &format!("config {verb} <key> <value>"),
                )?;
                let item = parse_cli_value(&value_text);
                let current = self
                    .call("settings.get", json!({"key": key}), false)
                    .await?;
                let mut list = current
                    .get("values")
                    .and_then(|values| values.get(&key))
                    .or_else(|| current.get("value"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if verb == "add" {
                    list.push(item);
                } else {
                    list.retain(|existing| existing != &item);
                }
                let new_value = Value::Array(list);
                let data = if self.globals.dry_run {
                    self.crate_dry_run("settings.set", &json!({"key": key, "value": new_value}))
                } else {
                    self.mutate("settings.set", json!({"key": key, "value": new_value}))
                        .await?
                };
                Ok(CommandOutput::new(data).preserve_keys())
            }
            "reset" => {
                let parsed = self.parse(rest, &[], &["all"], &[])?;
                let key = if parsed.has("all") {
                    None
                } else {
                    parsed.positional(0).map(ToString::to_string)
                };
                self.confirm_destructive(
                    "Restaurar configurações padrão?",
                    "Reset configuration to defaults?",
                )?;
                let mut params = Map::new();
                if let Some(key) = key {
                    params.insert("key".into(), json!(key));
                }
                let data = self.mutate("settings.reset", Value::Object(params)).await?;
                Ok(CommandOutput::new(data).preserve_keys())
            }
            "schema" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let data = self.call("settings.schema", json!({}), false).await?;
                Ok(CommandOutput::new(data).preserve_keys())
            }
            _ => Err(self.usage(format!(
                "{}: config {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }

    pub async fn cmd_context(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("context <ls|get|use|test>"));
        };
        let verb = match verb_raw.to_ascii_lowercase().as_str() {
            "list" => "ls".to_string(),
            other => other.to_string(),
        };
        let rest = &tail[1..];
        match verb.as_str() {
            "ls" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let file = ContextFile::load()?;
                let data = json!({
                    "items": file.entries(),
                    "current": file.effective_current(),
                });
                let mut out = CommandOutput::new(data).preserve_keys();
                out.quiet_values = Some(crate::dispatch::derive_ids(&out.data));
                Ok(out)
            }
            "get" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let file = ContextFile::load()?;
                let name = parsed
                    .positional(0)
                    .map(ToString::to_string)
                    .unwrap_or_else(|| file.effective_current());
                let entries = file.entries();
                let item = entries
                    .into_iter()
                    .find(|item| item.get("name").and_then(Value::as_str) == Some(name.as_str()));
                match item {
                    Some(item) => Ok(CommandOutput::new(item).preserve_keys()),
                    None => Err(CliFailure::not_found(format!(
                        "contexto '{name}' não encontrado"
                    ))),
                }
            }
            "use" => {
                let parsed = self.parse(rest, &["socket"], &[], &[])?;
                let name = self.require_positional(
                    &parsed,
                    0,
                    "name",
                    "context use <name> [--socket PATH]",
                )?;
                let socket = parsed.value("socket").map(ToString::to_string).or_else(|| {
                    self.globals
                        .socket
                        .as_ref()
                        .map(|path| path.to_string_lossy().into_owned())
                });
                if self.globals.dry_run {
                    return Ok(CommandOutput::new(self.crate_dry_run(
                        "context.use",
                        &json!({"name": name, "socket": socket}),
                    )));
                }
                let mut file = ContextFile::load()?;
                if let Some(socket) = &socket {
                    file.contexts
                        .insert(name.clone(), json!({"socket": socket}));
                } else if name != "default" && !file.contexts.contains_key(&name) {
                    return Err(CliFailure::not_found(format!(
                        "contexto '{name}' não encontrado"
                    )));
                }
                file.current = Some(name.clone());
                let socket_value = file
                    .socket_for(&name)
                    .map(|p| p.to_string_lossy().into_owned());
                file.save()?;
                Ok(CommandOutput::new(json!({
                    "current": name,
                    "name": name,
                    "socket": socket_value,
                }))
                .preserve_keys())
            }
            "test" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let file = ContextFile::load()?;
                let raw_name = parsed
                    .positional(0)
                    .map(ToString::to_string)
                    .or_else(|| self.globals.context.clone());
                let socket = match raw_name {
                    Some(name) => file.socket_for(&name).ok_or_else(|| {
                        CliFailure::not_found(format!("contexto '{name}' não encontrado"))
                    })?,
                    None => crate::context::resolve_socket(&self.globals)?,
                };
                let old = self.rpc.set_socket_override(Some(socket));
                let result = self.rpc.hello().await;
                self.rpc.set_socket_override(old);
                let data = result?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage(format!(
                "{}: context {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }

    pub async fn cmd_event(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("event subscribe"));
        };
        if !matches!(verb_raw.to_ascii_lowercase().as_str(), "subscribe" | "sub") {
            return Err(self.usage("event subscribe [--types T] [--for 10s]"));
        }
        let parsed = self.parse(&tail[1..], &["types", "since"], &[], &[])?;
        let mut types = Vec::new();
        for raw in parsed.values("types") {
            for item in raw.split(',') {
                let trimmed = item.trim();
                if !trimmed.is_empty() {
                    types.push(trimmed.to_string());
                }
            }
        }
        let mut params = Map::new();
        if !types.is_empty() {
            params.insert("types".into(), json!(types));
        }
        if let Some(since) = parsed.value("since") {
            params.insert("since".into(), json!(since));
        }
        let duration = self
            .globals
            .for_duration
            .unwrap_or_else(|| std::time::Duration::from_secs(10));
        params.insert(
            "followSeconds".into(),
            json!(duration_ceil_seconds(duration)),
        );
        let data = self
            .call("events.subscribe", Value::Object(params), false)
            .await?;
        let events = extract_event_stream(&data);
        let human = if events.is_empty() {
            None
        } else {
            Some(
                events
                    .iter()
                    .map(|event| serde_json::to_string(&event.data).unwrap_or_else(|_| "{}".into()))
                    .collect::<Vec<_>>()
                    .join("\n")
                    + "\n",
            )
        };
        let mut out = CommandOutput::new(data).with_events(events);
        out.human = human;
        Ok(out)
    }

    pub async fn cmd_job(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("job <ls|get|wait|cancel>"));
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
                let data = self
                    .call_with_fallback(&["operations.list", "jobs.list"], params, false)
                    .await?;
                let mut out = CommandOutput::new(data.clone());
                out.quiet_values = Some(crate::dispatch::derive_ids(&data));
                Ok(out)
            }
            "get" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "job get <id>")?;
                let data = self
                    .call_with_fallback(&["operations.get", "jobs.get"], json!({"id": id}), false)
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "wait" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "job wait <id>")?;
                let data = self.wait_for_job(&id).await?;
                Ok(CommandOutput::new(data))
            }
            "cancel" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "job cancel <id>")?;
                if self.globals.dry_run {
                    return Ok(CommandOutput::new(
                        self.crate_dry_run("operations.cancel", &json!({"id": id})),
                    ));
                }
                let data = self
                    .call_with_fallback(
                        &["operations.cancel", "jobs.cancel"],
                        json!({"id": id}),
                        true,
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage(format!(
                "{}: job {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }

    pub async fn cmd_audit(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("audit <ls|export>"));
        };
        let verb = match verb_raw.to_ascii_lowercase().as_str() {
            "list" => "ls".to_string(),
            other => other.to_string(),
        };
        let rest = &tail[1..];
        match verb.as_str() {
            "ls" => {
                let parsed = self.parse(rest, &["since", "actor", "result"], &[], &[])?;
                let mut params = Map::new();
                if let Some(since) = parsed.value("since") {
                    params.insert("since".into(), json!(since));
                }
                if let Some(actor) = parsed.value("actor") {
                    params.insert("actor".into(), json!(actor));
                }
                if let Some(result) = parsed.value("result") {
                    params.insert("result".into(), json!(result));
                }
                let params = self.list_params(Value::Object(params));
                let data = self.call("audit.query", params, false).await?;
                Ok(CommandOutput::new(data))
            }
            "export" => {
                let parsed = self.parse(
                    rest,
                    &["output", "path", "since", "actor", "result"],
                    &[],
                    &[("-o", "output")],
                )?;
                let path = parsed
                    .value("output")
                    .or_else(|| parsed.value("path"))
                    .map(ToString::to_string)
                    .or_else(|| parsed.positional(0).map(ToString::to_string));
                let mut params = Map::new();
                if let Some(path) = path {
                    params.insert("path".into(), json!(path));
                }
                if let Some(since) = parsed.value("since") {
                    params.insert("since".into(), json!(since));
                }
                if let Some(actor) = parsed.value("actor") {
                    params.insert("actor".into(), json!(actor));
                }
                if let Some(result) = parsed.value("result") {
                    params.insert("result".into(), json!(result));
                }
                let data = self
                    .call("audit.export", Value::Object(params), false)
                    .await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage(format!(
                "{}: audit {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }

    pub async fn cmd_capabilities(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let _ = self.parse(tail, &[], &[], &[])?;
        let data = crate::catalog::catalog();
        let human = crate::help::catalog_summary(&data);
        Ok(CommandOutput::new(data).preserve_keys().with_human(human))
    }

    pub async fn cmd_schema(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let parsed = self.parse(tail, &["command"], &[], &[])?;
        if let Some(query) = parsed.value("command") {
            match crate::catalog::command_spec(query) {
                Some(spec) => Ok(CommandOutput::new(spec).preserve_keys()),
                None => Err(CliFailure::not_found(format!(
                    "comando '{query}' não encontrado no catálogo"
                ))),
            }
        } else {
            let data = crate::catalog::catalog();
            let human = crate::help::catalog_summary(&data);
            Ok(CommandOutput::new(data).preserve_keys().with_human(human))
        }
    }

    pub async fn cmd_kube(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage(
                "kube <status|env|context|enable|disable|reset|cancel|pods|services|logs|delete>",
            ));
        };
        let verb = match verb_raw.to_ascii_lowercase().as_str() {
            "start" => "enable".to_string(),
            "stop" => "disable".to_string(),
            other => other.to_string(),
        };
        let rest = &tail[1..];
        match verb.as_str() {
            "status" => {
                let parsed = self.parse(rest, &["cluster"], &[], &[])?;
                let mut params = Map::new();
                if let Some(cluster) = parsed.value("cluster") {
                    params.insert("cluster".into(), json!(cluster));
                }
                let data = self
                    .call("k8s.status", Value::Object(params), false)
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "env" => {
                let parsed = self.parse(rest, &["cluster"], &[], &[])?;
                let mut params = Map::new();
                if let Some(cluster) = parsed.value("cluster") {
                    params.insert("cluster".into(), json!(cluster));
                }
                let data = self
                    .call("k8s.status", Value::Object(params), false)
                    .await?;
                let kubeconfig = data
                    .get("kubeconfigPath")
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
                let human = kubeconfig
                    .as_ref()
                    .map(|path| format!("export KUBECONFIG={path}\n"));
                let mut out = CommandOutput::new(data);
                if let Some(human) = human {
                    out.human = Some(human);
                }
                Ok(out)
            }
            "context" => {
                let parsed = self.parse(rest, &["use"], &[], &[])?;
                let context = parsed
                    .value("use")
                    .map(ToString::to_string)
                    .or_else(|| match parsed.positional(0) {
                        Some("use") => parsed.positional(1).map(ToString::to_string),
                        Some(other) => Some(other.to_string()),
                        None => None,
                    });
                match context {
                    Some(context) => {
                        let data = self
                            .mutate("k8s.context.use", json!({"context": context}))
                            .await?;
                        Ok(CommandOutput::new(data))
                    }
                    None => {
                        let data = self.call("k8s.status", json!({}), false).await?;
                        Ok(CommandOutput::new(data))
                    }
                }
            }
            "enable" => {
                let parsed = self.parse(rest, &["cpus", "memory", "disk"], &[], &[])?;
                let mut params = Map::new();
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
                let data = self.mutate("k8s.enable", Value::Object(params)).await?;
                Ok(CommandOutput::new(data))
            }
            "disable" => {
                let parsed = self.parse(rest, &[], &["force"], &[("-f", "force")])?;
                self.confirm_destructive("Desabilitar cluster k3s?", "Disable k3s cluster?")?;
                let data = self
                    .mutate("k8s.disable", json!({"force": parsed.has("force")}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "reset" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                self.confirm_destructive("Resetar cluster k3s?", "Reset k3s cluster?")?;
                let data = self.mutate("k8s.reset", json!({})).await?;
                Ok(CommandOutput::new(data))
            }
            "cancel" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let job_id = self.require_positional(&parsed, 0, "jobId", "kube cancel <jobId>")?;
                let data = self.mutate("k8s.cancel", json!({"jobId": job_id})).await?;
                Ok(CommandOutput::new(data))
            }
            "pods" | "services" => {
                let parsed = self.parse(rest, &["namespace"], &[], &[])?;
                let mut params = Map::new();
                if let Some(namespace) = parsed.value("namespace") {
                    params.insert("namespace".into(), json!(namespace));
                }
                let params = self.list_params(Value::Object(params));
                let method = if verb == "pods" {
                    "k8s.pods.list"
                } else {
                    "k8s.services.list"
                };
                let data = self.call(method, params, false).await?;
                let mut out = CommandOutput::new(data.clone());
                out.quiet_values = Some(crate::dispatch::derive_ids(&data));
                Ok(out)
            }
            "logs" => {
                let parsed = self.parse(
                    rest,
                    &["namespace", "pod", "container", "tail"],
                    &["follow"],
                    &[("-f", "follow")],
                )?;
                let pod = parsed
                    .value("pod")
                    .map(ToString::to_string)
                    .or_else(|| parsed.positional(0).map(ToString::to_string))
                    .ok_or_else(|| self.usage("kube logs <pod> [--namespace N]"))?;
                let mut params = Map::new();
                params.insert(
                    "namespace".into(),
                    json!(parsed.value("namespace").unwrap_or("default")),
                );
                params.insert("pod".into(), json!(pod));
                if let Some(container) = parsed.value("container") {
                    params.insert("container".into(), json!(container));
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
                    .call("k8s.logs.subscribe", Value::Object(params), false)
                    .await?;
                Ok(crate::app::normalize_lines_output(data, "kube", "stdout").0)
            }
            "delete" => {
                let parsed = self.parse(rest, &["namespace"], &[], &[])?;
                let resource = self.require_positional(
                    &parsed,
                    0,
                    "resource",
                    "kube delete <pod|service> <name>",
                )?;
                let name = self.require_positional(
                    &parsed,
                    1,
                    "name",
                    "kube delete <pod|service> <name>",
                )?;
                let namespace = parsed.value("namespace").unwrap_or("default");
                let method = match resource.to_ascii_lowercase().as_str() {
                    "pod" | "pods" => "k8s.pod.delete",
                    "service" | "services" | "svc" => "k8s.service.delete",
                    _ => return Err(self.usage("kube delete <pod|service> <name>")),
                };
                self.confirm_destructive(
                    "Remover recurso Kubernetes?",
                    "Delete Kubernetes resource?",
                )?;
                let data = self
                    .mutate(method, json!({"namespace": namespace, "name": name}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage(format!(
                "{}: kube {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }

    pub async fn cmd_setup(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(
                self.usage("setup <status|check|validate|apply|remove-docker|complete|cancel>")
            );
        };
        let verb = verb_raw.to_ascii_lowercase();
        let rest = &tail[1..];
        match verb.as_str() {
            "status" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let data = self.call("setup.status", json!({}), false).await?;
                Ok(CommandOutput::new(data))
            }
            "check" => {
                let parsed = self.parse(rest, &[], &["deep"], &[])?;
                let mut params = Map::new();
                if parsed.has("deep") {
                    params.insert("deep".into(), json!(true));
                }
                let data = self
                    .call("setup.check", Value::Object(params), false)
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "validate" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let data = self.call("setup.validate", json!({}), false).await?;
                Ok(CommandOutput::new(data))
            }
            "docker-impact" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let data = self.call("setup.dockerImpact", json!({}), false).await?;
                Ok(CommandOutput::new(data))
            }
            "apply" => {
                let parsed = self.parse(rest, &["components"], &[], &[])?;
                let action =
                    self.require_positional(&parsed, 0, "action", "setup apply <action>")?;
                let mut params = Map::new();
                params.insert("action".into(), json!(action));
                let components = parsed.values("components");
                if !components.is_empty() {
                    params.insert("components".into(), json!(components));
                }
                let data = self.mutate("setup.apply", Value::Object(params)).await?;
                Ok(CommandOutput::new(data))
            }
            "remove-docker" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                self.confirm_destructive(
                    "Remover Docker do sistema?",
                    "Remove Docker from system?",
                )?;
                let data = self
                    .mutate("setup.removeDocker", json!({"confirm": true}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "complete" => {
                let parsed = self.parse(rest, &[], &["skipped"], &[])?;
                let data = self
                    .mutate("setup.complete", json!({"skipped": parsed.has("skipped")}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "cancel" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let job_id =
                    self.require_positional(&parsed, 0, "jobId", "setup cancel <jobId>")?;
                let data = self
                    .mutate("setup.cancel", json!({"jobId": job_id}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage(format!(
                "{}: setup {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }

    pub async fn cmd_update(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("update <check|status>"));
        };
        let verb = verb_raw.to_ascii_lowercase();
        let rest = &tail[1..];
        match verb.as_str() {
            "check" => {
                let parsed = self.parse(rest, &["channel"], &[], &[])?;
                let mut params = Map::new();
                params.insert("force".into(), json!(true));
                if let Some(channel) = parsed.value("channel") {
                    params.insert("channel".into(), json!(channel));
                }
                let data = self
                    .call("updates.check", Value::Object(params), false)
                    .await?;
                let outdated = data
                    .get("updateAvailable")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let mut out = CommandOutput::new(data);
                if outdated {
                    out.exit_code = 3;
                }
                Ok(out)
            }
            "status" => {
                let parsed = self.parse(rest, &["channel"], &[], &[])?;
                let mut params = Map::new();
                params.insert("force".into(), json!(false));
                if let Some(channel) = parsed.value("channel") {
                    params.insert("channel".into(), json!(channel));
                }
                let data = self
                    .call("updates.check", Value::Object(params), false)
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "install" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                self.confirm_destructive("Instalar atualização?", "Install update?")?;
                let data = self.mutate("updates.install", json!({})).await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage(format!(
                "{}: update {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }
}

fn extract_event_stream(data: &Value) -> Vec<StreamEvent> {
    let mut events = Vec::new();
    match data {
        Value::Array(items) => {
            for item in items {
                events.push(StreamEvent::event(item.clone()));
            }
        }
        Value::Object(map) => {
            if let Some(Value::Array(items)) = map
                .get("events")
                .or_else(|| map.get("items"))
                .or_else(|| map.get("lines"))
            {
                for item in items {
                    events.push(StreamEvent::event(item.clone()));
                }
            } else if map.contains_key("type") || map.contains_key("event") {
                events.push(StreamEvent::event(data.clone()));
            }
        }
        _ => {}
    }
    events
}
