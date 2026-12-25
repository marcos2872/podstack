// SPDX-License-Identifier: GPL-3.0-or-later
//! Roteamento de comandos e recursos básicos (containers, imagens, volumes,
//! redes e pods).

use crate::app::{
    duration_ceil_seconds, parse_container_port, parse_f64, parse_kv_pairs, parse_mount,
    parse_size_flag, parse_u64, split_repo_tag, App,
};
use crate::errors::CliFailure;
use crate::globals::Globals;
use crate::output::{line_events_from_value, stats_events_from_value, CommandOutput};
use crate::CliIo;
use serde_json::{json, Map, Value};

pub async fn execute(
    globals: Globals,
    tokens: Vec<String>,
    io: &mut dyn CliIo,
) -> Result<CommandOutput, CliFailure> {
    let mut app = App::new(globals, io);
    let args: Vec<String> = tokens.into_iter().skip(1).collect();
    if args.is_empty() {
        return Err(app.usage("nenhum comando informado (use --help)"));
    }
    let resource = args[0].to_ascii_lowercase();
    let tail = &args[1..];
    match resource.as_str() {
        "container" | "containers" => app.cmd_container(tail).await,
        "image" | "images" => app.cmd_image(tail).await,
        "volume" | "volumes" => app.cmd_volume(tail).await,
        "network" | "networks" => app.cmd_network(tail).await,
        "pod" | "pods" => app.cmd_pod(tail).await,
        "compose" => app.cmd_compose(tail).await,
        "build" | "builds" => {
            let mut adjusted = tail.to_vec();
            let first = adjusted.first().map(|s| s.to_ascii_lowercase());
            let is_verb = first.as_deref().map(|v| {
                matches!(
                    v,
                    "create" | "ls" | "list" | "get" | "logs" | "cancel" | "rm" | "remove"
                )
            });
            if is_verb != Some(true) {
                adjusted.insert(0, "create".to_string());
            }
            app.cmd_build(&adjusted).await
        }
        "machine" | "machines" => app.cmd_machine(tail).await,
        "port-forward" | "portforward" | "port_forward" => app.cmd_port_forward(tail).await,
        "system" => app.cmd_system(tail).await,
        "config" | "settings" => app.cmd_config(tail).await,
        "context" | "contexts" => app.cmd_context(tail).await,
        "event" | "events" => app.cmd_event(tail).await,
        "job" | "jobs" | "operation" | "operations" => app.cmd_job(tail).await,
        "audit" => app.cmd_audit(tail).await,
        "capabilities" => app.cmd_capabilities(tail).await,
        "schema" => app.cmd_schema(tail).await,
        "status" => {
            let mut adjusted = vec!["status".to_string()];
            adjusted.extend_from_slice(tail);
            app.cmd_system(&adjusted).await
        }
        "doctor" | "report" | "top" => {
            let verb = if resource == "top" {
                "stats"
            } else {
                resource.as_str()
            };
            let mut adjusted = vec![verb.to_string()];
            adjusted.extend_from_slice(tail);
            app.cmd_system(&adjusted).await
        }
        "ps" => {
            let mut adjusted = vec!["ls".to_string()];
            adjusted.extend_from_slice(tail);
            app.cmd_container(&adjusted).await
        }
        "inspect" | "exec" | "pause" | "unpause" | "kill" | "checkpoint" | "restore" => {
            let mut adjusted = vec![resource.clone()];
            adjusted.extend_from_slice(tail);
            app.cmd_container(&adjusted).await
        }
        "ssh" => {
            let mut adjusted = vec!["ssh".to_string()];
            adjusted.extend_from_slice(tail);
            app.cmd_machine(&adjusted).await
        }
        "kube" | "kubernetes" | "k8s" => app.cmd_kube(tail).await,
        "setup" => app.cmd_setup(tail).await,
        "update" | "updates" => app.cmd_update(tail).await,
        "version" => Ok(
            CommandOutput::new(json!({"version": env!("CARGO_PKG_VERSION")}))
                .with_human(format!("podstack {}\n", env!("CARGO_PKG_VERSION"))),
        ),
        "help" => {
            Ok(CommandOutput::new(crate::catalog::catalog())
                .with_human(crate::help::general_help()))
        }
        _ => Err(app.usage(format!(
            "{}: '{resource}' (use --help)",
            app.tr("comando desconhecido", "unknown command")
        ))),
    }
}

fn memory_mb(value: &str, lang: crate::globals::Lang) -> Result<u64, CliFailure> {
    if value.chars().all(|c| c.is_ascii_digit()) {
        return value.parse::<u64>().map_err(|_| {
            CliFailure::usage(
                crate::globals::t(lang, "memória inválida", "invalid memory"),
                lang,
            )
        });
    }
    let bytes = parse_size_flag(value, "--memory", lang)?;
    Ok((bytes / (1024 * 1024)).max(1))
}

fn aggregate_results(results: Vec<Value>) -> Value {
    if results.len() == 1 {
        return results.into_iter().next().unwrap_or(Value::Null);
    }
    json!({"items": results, "total": results.len()})
}

impl App<'_> {
    pub async fn cmd_container(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("container <verbo> (use --help)"));
        };
        let verb = match verb_raw.to_ascii_lowercase().as_str() {
            "list" | "ps" => "ls".to_string(),
            "remove" => "rm".to_string(),
            other => other.to_string(),
        };
        let rest = &tail[1..];
        match verb.as_str() {
            "ls" => {
                let parsed = self.parse(
                    rest,
                    &["state", "label", "offset"],
                    &["all", "running", "stopped"],
                    &[
                        ("-a", "all"),
                        ("-r", "running"),
                        ("-s", "stopped"),
                        ("-l", "label"),
                    ],
                )?;
                let mut params = Map::new();
                if parsed.has("all") {
                    params.insert("all".into(), json!(true));
                }
                let labels = parse_kv_pairs(&parsed.values("label"), "--label", self.lang)?;
                if !labels.is_empty() {
                    params.insert("labels".into(), Value::Object(labels));
                }
                if let Some(offset) = parsed.value("offset") {
                    params.insert(
                        "offset".into(),
                        json!(parse_u64(offset, "--offset", self.lang)?),
                    );
                }
                if let Some(state) = parsed.value("state") {
                    params.insert("state".into(), json!(state));
                } else if parsed.has("running") {
                    params.insert("state".into(), json!("running"));
                } else if parsed.has("stopped") {
                    params.insert("state".into(), json!("stopped"));
                }
                let params = self.list_params(Value::Object(params));
                let data = self.call("containers.list", params, false).await?;
                let quiet = derive_ids(&data);
                let mut out = CommandOutput::new(data);
                out.quiet_values = Some(quiet);
                Ok(out)
            }
            "get" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "container get <id>")?;
                let data = self
                    .call("containers.get", json!({"id": id}), false)
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "inspect" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "container inspect <id>")?;
                let data = self
                    .call("containers.inspect", json!({"id": id}), false)
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "create" => {
                let parsed = self.parse(
                    rest,
                    &[
                        "image", "name", "port", "env", "env-file", "mount", "label", "restart",
                        "cpus", "memory", "network", "workdir", "user",
                    ],
                    &[
                        "rm",
                        "init",
                        "privileged",
                        "read-only",
                        "expose-lan",
                        "start",
                        "pull-if-missing",
                    ],
                    &[
                        ("-p", "port"),
                        ("-e", "env"),
                        ("-v", "mount"),
                        ("-l", "label"),
                    ],
                )?;
                let mut params = Map::new();
                let image = parsed
                    .value("image")
                    .map(ToString::to_string)
                    .or_else(|| parsed.positional(0).map(ToString::to_string))
                    .ok_or_else(|| self.usage("container create exige --image <imagem>"))?;
                params.insert("image".into(), json!(image));
                let command: Vec<String> = if !parsed.rest.is_empty() {
                    parsed.rest.clone()
                } else if parsed.value("image").is_some() {
                    parsed.positionals.clone()
                } else if parsed.positionals.len() > 1 {
                    parsed.positionals[1..].to_vec()
                } else {
                    Vec::new()
                };
                if !command.is_empty() {
                    params.insert("command".into(), json!(command));
                }
                if let Some(name) = parsed.value("name") {
                    params.insert("name".into(), json!(name));
                }
                if let Some(restart) = parsed.value("restart") {
                    params.insert("restartPolicy".into(), json!(restart));
                }
                if let Some(cpus) = parsed.value("cpus") {
                    params.insert("cpus".into(), json!(parse_f64(cpus, "--cpus", self.lang)?));
                }
                if let Some(memory) = parsed.value("memory") {
                    params.insert("memoryMb".into(), json!(memory_mb(memory, self.lang)?));
                }
                if let Some(network) = parsed.value("network") {
                    params.insert("network".into(), json!(network));
                }
                if let Some(workdir) = parsed.value("workdir") {
                    params.insert("workDir".into(), json!(workdir));
                }
                if let Some(user) = parsed.value("user") {
                    params.insert("user".into(), json!(user));
                }
                if parsed.has("rm") {
                    params.insert("remove".into(), json!(true));
                }
                if parsed.has("init") {
                    params.insert("init".into(), json!(true));
                }
                if parsed.has("privileged") {
                    params.insert("privileged".into(), json!(true));
                }
                if parsed.has("read-only") {
                    params.insert("readOnly".into(), json!(true));
                }
                if parsed.has("expose-lan") {
                    params.insert("exposeLan".into(), json!(true));
                }
                if parsed.has("start") {
                    params.insert("start".into(), json!(true));
                }
                let mut env_map = Map::new();
                for file in parsed.values("env-file") {
                    match std::fs::read_to_string(&file) {
                        Ok(contents) => {
                            for line in contents.lines() {
                                let trimmed = line.trim();
                                if trimmed.is_empty() || trimmed.starts_with('#') {
                                    continue;
                                }
                                if let Some((key, value)) = trimmed.split_once('=') {
                                    env_map.insert(key.to_string(), json!(value));
                                }
                            }
                        }
                        Err(err) => {
                            return Err(CliFailure::internal(format!(
                                "falha ao ler env-file: {err}"
                            )));
                        }
                    }
                }
                for (key, value) in parse_kv_pairs(&parsed.values("env"), "--env", self.lang)? {
                    env_map.insert(key, value);
                }
                if !env_map.is_empty() {
                    params.insert("env".into(), Value::Object(env_map));
                }
                let mut labels = parse_kv_pairs(&parsed.values("label"), "--label", self.lang)?;
                if !labels.is_empty() {
                    params.insert("labels".into(), Value::Object(std::mem::take(&mut labels)));
                }
                let mut ports = Vec::new();
                for spec in parsed.values("port") {
                    ports.push(parse_container_port(&spec, self.lang)?);
                }
                if !ports.is_empty() {
                    params.insert("ports".into(), json!(ports));
                }
                let mut mounts = Vec::new();
                for spec in parsed.values("mount") {
                    mounts.push(parse_mount(&spec, self.lang)?);
                }
                if !mounts.is_empty() {
                    params.insert("mounts".into(), json!(mounts));
                }
                if parsed.has("pull-if-missing") && !self.globals.dry_run {
                    let image_ref = params
                        .get("image")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let _ = self
                        .call("images.pull", json!({"reference": image_ref}), true)
                        .await;
                }
                let data = self
                    .mutate("containers.create", Value::Object(params))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "start" | "stop" | "restart" | "pause" | "unpause" | "kill" => {
                let (value_flags, bool_flags, aliases): (&[&str], &[&str], &[(&str, &str)]) =
                    if verb == "kill" {
                        (&["signal"], &[], &[("-s", "signal")])
                    } else {
                        (&[], &[], &[])
                    };
                let parsed = self.parse(rest, value_flags, bool_flags, aliases)?;
                let ids: Vec<String> = if !parsed.positionals.is_empty() {
                    parsed.positionals.clone()
                } else {
                    return Err(self.usage(format!("container {verb} exige <id>")));
                };
                let method = format!("containers.{verb}");
                let mut results = Vec::new();
                for id in ids {
                    let mut params = Map::new();
                    params.insert("id".into(), json!(id));
                    if verb == "kill" {
                        if let Some(signal) = parsed.value("signal") {
                            params.insert("signal".into(), json!(signal));
                        }
                    }
                    if matches!(verb.as_str(), "stop" | "restart") {
                        if let Some(timeout) = self.globals.timeout {
                            params.insert(
                                "timeoutSeconds".into(),
                                json!(duration_ceil_seconds(timeout)),
                            );
                        }
                    }
                    results.push(self.mutate(&method, Value::Object(params)).await?);
                }
                Ok(CommandOutput::new(aggregate_results(results)))
            }
            "rm" => {
                let parsed = self.parse(
                    rest,
                    &[],
                    &["force", "volumes"],
                    &[("-f", "force"), ("-v", "volumes")],
                )?;
                if parsed.positionals.is_empty() {
                    return Err(self.usage("container rm exige <id>"));
                }
                self.confirm_destructive("Remover container(s)?", "Remove container(s)?")?;
                let force = parsed.has("force");
                let volumes = parsed.has("volumes");
                let mut results = Vec::new();
                for id in parsed.positionals {
                    let data = self
                        .mutate(
                            "containers.remove",
                            json!({"id": id, "force": force, "volumes": volumes}),
                        )
                        .await?;
                    results.push(data);
                }
                Ok(CommandOutput::new(aggregate_results(results)))
            }
            "rename" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id =
                    self.require_positional(&parsed, 0, "id", "container rename <id> <name>")?;
                let name =
                    self.require_positional(&parsed, 1, "name", "container rename <id> <name>")?;
                let data = self
                    .mutate("containers.rename", json!({"id": id, "name": name}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "duplicate" => {
                let parsed = self.parse(rest, &["name"], &[], &[])?;
                let id = self.require_positional(
                    &parsed,
                    0,
                    "id",
                    "container duplicate <id> [--name N]",
                )?;
                let mut params = Map::new();
                params.insert("id".into(), json!(id));
                if let Some(name) = parsed.value("name") {
                    params.insert("name".into(), json!(name));
                }
                let data = self
                    .mutate("containers.duplicate", Value::Object(params))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "logs" => {
                let parsed = self.parse(
                    rest,
                    &["tail", "since", "for"],
                    &["follow", "timestamps"],
                    &[("-f", "follow")],
                )?;
                let id = self.require_positional(&parsed, 0, "id", "container logs <id>")?;
                let mut params = Map::new();
                params.insert("id".into(), json!(id));
                if let Some(tail) = parsed.value("tail") {
                    params.insert("tail".into(), json!(parse_u64(tail, "--tail", self.lang)?));
                }
                if let Some(since) = parsed.value("since") {
                    params.insert("since".into(), json!(since));
                }
                if parsed.has("timestamps") {
                    params.insert("timestamps".into(), json!(true));
                }
                let follow = parsed.has("follow");
                params.insert("follow".into(), json!(follow));
                if let Some(duration) = self
                    .globals
                    .for_duration
                    .or_else(|| parsed.value("for").and_then(crate::globals::parse_duration))
                {
                    params.insert(
                        "followSeconds".into(),
                        json!(duration_ceil_seconds(duration)),
                    );
                } else if follow {
                    params.insert("followSeconds".into(), json!(10));
                }
                let data = self
                    .call("containers.logs.subscribe", Value::Object(params), false)
                    .await?;
                let source = format!("container:{}", parsed.positional(0).unwrap_or(""));
                let (out, _events) = crate::app::normalize_lines_output(data, &source, "stdout");
                Ok(out)
            }
            "stats" => {
                let parsed = self.parse(rest, &["interval"], &["once"], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "container stats <id>")?;
                let mut params = Map::new();
                params.insert("id".into(), json!(id));
                if parsed.has("once") {
                    params.insert("once".into(), json!(true));
                }
                if let Some(interval) = parsed.value("interval") {
                    let duration = crate::globals::parse_duration(interval).ok_or_else(|| {
                        self.usage(self.tr("intervalo inválido", "invalid interval"))
                    })?;
                    params.insert(
                        "intervalSeconds".into(),
                        json!(duration_ceil_seconds(duration)),
                    );
                }
                let data = self
                    .call("containers.stats.subscribe", Value::Object(params), false)
                    .await?;
                let events = stats_events_from_value(&data, "container");
                Ok(CommandOutput::new(data).with_events(events))
            }
            "exec" => self.cmd_container_exec(rest).await,
            "files" => {
                let sub = rest
                    .first()
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                let tail = if rest.is_empty() { &[][..] } else { &rest[1..] };
                match sub.as_str() {
                    "ls" | "list" => {
                        let parsed = self.parse(tail, &["path"], &[], &[])?;
                        let id =
                            self.require_positional(&parsed, 0, "id", "container files ls <id>")?;
                        let path = parsed.value("path").unwrap_or("/");
                        let data = self
                            .call(
                                "containers.files.list",
                                json!({"id": id, "path": path}),
                                false,
                            )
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
                            "container files download <id> <path> -o <destino>",
                        )?;
                        let path = self.require_positional(
                            &parsed,
                            1,
                            "path",
                            "container files download <id> <path> -o <destino>",
                        )?;
                        let destination = parsed
                            .value("output")
                            .or_else(|| parsed.value("destination"))
                            .map(ToString::to_string)
                            .or_else(|| parsed.positional(2).map(ToString::to_string))
                            .ok_or_else(|| self.usage("download exige destino (-o <arquivo>)"))?;
                        let data = self
                            .mutate(
                                "containers.files.download",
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
                            "container files upload <id> <origem> <destino>",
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
                                "containers.files.upload",
                                json!({"id": id, "path": path, "sourcePath": source}),
                            )
                            .await?;
                        Ok(CommandOutput::new(data))
                    }
                    _ => Err(self.usage("container files <ls|download|upload>")),
                }
            }
            "top" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "container top <id>")?;
                let data = self
                    .call("containers.top", json!({"id": id}), false)
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "changes" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "container changes <id>")?;
                let data = self
                    .call("containers.changes", json!({"id": id}), false)
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "export" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id =
                    self.require_positional(&parsed, 0, "id", "container export <id> <path>")?;
                let path =
                    self.require_positional(&parsed, 1, "path", "container export <id> <path>")?;
                let data = self
                    .mutate("containers.export", json!({"id": id, "path": path}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "commit" => {
                let parsed =
                    self.parse(rest, &["repo", "tag", "message"], &[], &[("-m", "message")])?;
                let id =
                    self.require_positional(&parsed, 0, "id", "container commit <id> --repo R")?;
                let repo = parsed
                    .value("repo")
                    .map(ToString::to_string)
                    .or_else(|| parsed.positional(1).map(ToString::to_string))
                    .ok_or_else(|| self.usage("container commit exige --repo <repo>"))?;
                let mut params = Map::new();
                params.insert("id".into(), json!(id));
                params.insert("repo".into(), json!(repo));
                if let Some(tag) = parsed.value("tag") {
                    params.insert("tag".into(), json!(tag));
                }
                if let Some(message) = parsed.value("message") {
                    params.insert("message".into(), json!(message));
                }
                let data = self
                    .mutate("containers.commit", Value::Object(params))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "expose-lan" => {
                let parsed = self.parse(rest, &[], &["on", "off"], &[])?;
                let id =
                    self.require_positional(&parsed, 0, "id", "container expose-lan <id> on|off")?;
                let expose = if parsed.has("on") {
                    true
                } else if parsed.has("off") {
                    false
                } else if let Some(mode) = parsed.positional(1) {
                    match mode.to_ascii_lowercase().as_str() {
                        "on" | "true" | "1" | "yes" => true,
                        "off" | "false" | "0" | "no" => false,
                        _ => return Err(self.usage("expose-lan espera on ou off")),
                    }
                } else {
                    return Err(self.usage("container expose-lan <id> on|off"));
                };
                let data = self
                    .mutate("containers.exposeLan", json!({"id": id, "expose": expose}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "checkpoint" | "restore" => {
                let parsed = self.parse(rest, &[], &["leave-running", "tcp-established"], &[])?;
                let id =
                    self.require_positional(&parsed, 0, "id", &format!("container {verb} <id>"))?;
                let mut params = Map::new();
                params.insert("id".into(), json!(id));
                if parsed.has("leave-running") {
                    params.insert("leaveRunning".into(), json!(true));
                }
                if parsed.has("tcp-established") {
                    params.insert("tcpEstablished".into(), json!(true));
                }
                let method = format!("containers.{verb}");
                let data = self.mutate(&method, Value::Object(params)).await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage(format!(
                "{}: container {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }

    async fn cmd_container_exec(&mut self, rest: &[String]) -> Result<CommandOutput, CliFailure> {
        let parsed = self.parse(rest, &["user", "workdir", "shell"], &["stdin"], &[])?;
        let id = self.require_positional(&parsed, 0, "id", "container exec <id> -- <cmd...>")?;
        let command: Vec<String> = if !parsed.rest.is_empty() {
            parsed.rest.clone()
        } else if parsed.positionals.len() > 1 {
            parsed.positionals[1..].to_vec()
        } else {
            return Err(self.usage("container exec exige -- <cmd...>"));
        };
        let mut params = Map::new();
        params.insert("id".into(), json!(id));
        params.insert("cmd".into(), json!(command));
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
        if parsed.has("stdin") {
            let stdin = self.read_stdin_all();
            params.insert("stdin".into(), json!(stdin));
        }
        if self.globals.dry_run {
            let plan = self.crate_dry_run("containers.exec", &Value::Object(params.clone()));
            return Ok(CommandOutput::new(plan));
        }
        let data = self
            .call("containers.exec", Value::Object(params), true)
            .await?;
        Ok(self.exec_output(data))
    }

    pub fn crate_dry_run(&self, method: &str, params: &Value) -> Value {
        json!({
            "dryRun": true,
            "wouldChange": true,
            "method": method,
            "params": crate::output::redact_data(params, false),
            "warnings": [],
        })
    }

    pub async fn cmd_image(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("image <verbo> (use --help)"));
        };
        let verb = match verb_raw.to_ascii_lowercase().as_str() {
            "list" => "ls".to_string(),
            "remove" => "rm".to_string(),
            other => other.to_string(),
        };
        let rest = &tail[1..];
        match verb.as_str() {
            "ls" => {
                let parsed = self.parse(rest, &[], &["all"], &[("-a", "all")])?;
                let mut params = Map::new();
                if parsed.has("all") {
                    params.insert("all".into(), json!(true));
                }
                let params = self.list_params(Value::Object(params));
                let data = self.call("images.list", params, false).await?;
                let mut out = CommandOutput::new(data.clone());
                out.quiet_values = Some(derive_ids(&data));
                Ok(out)
            }
            "get" | "inspect" | "history" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id =
                    self.require_positional(&parsed, 0, "id", &format!("image {verb} <id>"))?;
                let method = format!("images.{verb}");
                let data = self.call(&method, json!({"id": id}), false).await?;
                Ok(CommandOutput::new(data))
            }
            "pull" => {
                let parsed = self.parse(rest, &["platform"], &[], &[])?;
                let reference =
                    self.require_positional(&parsed, 0, "reference", "image pull <reference>")?;
                let mut params = Map::new();
                params.insert("reference".into(), json!(reference));
                if let Some(platform) = parsed.value("platform") {
                    params.insert("platform".into(), json!(platform));
                }
                let data = self.mutate("images.pull", Value::Object(params)).await?;
                let events = line_events_from_value(&data, "image", "stdout");
                Ok(CommandOutput::new(data).with_events(events))
            }
            "push" => {
                let parsed = self.parse(rest, &["destination"], &[], &[])?;
                let id =
                    self.require_positional(&parsed, 0, "id", "image push <id> <destination>")?;
                let destination = parsed
                    .value("destination")
                    .map(ToString::to_string)
                    .or_else(|| parsed.positional(1).map(ToString::to_string))
                    .ok_or_else(|| self.usage("image push exige <destination>"))?;
                let data = self
                    .mutate("images.push", json!({"id": id, "destination": destination}))
                    .await?;
                let events = line_events_from_value(&data, "image", "stdout");
                Ok(CommandOutput::new(data).with_events(events))
            }
            "tag" | "untag" => {
                let parsed = self.parse(rest, &["repo", "tag"], &[], &[])?;
                let id = self.require_positional(
                    &parsed,
                    0,
                    "id",
                    &format!("image {verb} <id> <repo>"),
                )?;
                let repo_raw = parsed
                    .value("repo")
                    .map(ToString::to_string)
                    .or_else(|| parsed.positional(1).map(ToString::to_string))
                    .ok_or_else(|| self.usage(format!("image {verb} exige <repo>")))?;
                let tag = parsed
                    .value("tag")
                    .map(ToString::to_string)
                    .or_else(|| parsed.positional(2).map(ToString::to_string));
                let (repo, tag) = split_repo_tag(&repo_raw, tag.as_deref());
                let mut params = Map::new();
                params.insert("id".into(), json!(id));
                params.insert("repo".into(), json!(repo));
                if let Some(tag) = tag {
                    params.insert("tag".into(), json!(tag));
                }
                let method = format!("images.{verb}");
                let data = self.mutate(&method, Value::Object(params)).await?;
                Ok(CommandOutput::new(data))
            }
            "rm" => {
                let parsed = self.parse(rest, &[], &["force"], &[("-f", "force")])?;
                if parsed.positionals.is_empty() {
                    return Err(self.usage("image rm exige <id>"));
                }
                self.confirm_destructive("Remover imagem(ns)?", "Remove image(s)?")?;
                let force = parsed.has("force");
                let mut results = Vec::new();
                for id in parsed.positionals {
                    results.push(
                        self.mutate("images.remove", json!({"id": id, "force": force}))
                            .await?,
                    );
                }
                Ok(CommandOutput::new(aggregate_results(results)))
            }
            "prune" => {
                let parsed = self.parse(rest, &[], &["all"], &[("-a", "all")])?;
                self.confirm_destructive("Remover imagens não usadas?", "Prune unused images?")?;
                let data = self
                    .mutate("images.prune", json!({"all": parsed.has("all")}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "export" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", "image export <id> <path>")?;
                let path =
                    self.require_positional(&parsed, 1, "path", "image export <id> <path>")?;
                let data = self
                    .mutate("images.export", json!({"id": id, "path": path}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "load" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let path = self.require_positional(&parsed, 0, "path", "image load <path>")?;
                let data = self.mutate("images.load", json!({"path": path})).await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage(format!(
                "{}: image {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }

    pub async fn cmd_volume(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("volume <verbo> (use --help)"));
        };
        let verb = match verb_raw.to_ascii_lowercase().as_str() {
            "list" => "ls".to_string(),
            "remove" => "rm".to_string(),
            other => other.to_string(),
        };
        let rest = &tail[1..];
        match verb.as_str() {
            "ls" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let params = self.list_params(json!({}));
                let data = self.call("volumes.list", params, false).await?;
                let mut out = CommandOutput::new(data.clone());
                out.quiet_values = Some(derive_ids(&data));
                Ok(out)
            }
            "create" => {
                let parsed = self.parse(
                    rest,
                    &["driver", "label", "option"],
                    &[],
                    &[("-d", "driver"), ("-l", "label"), ("-o", "option")],
                )?;
                let mut params = Map::new();
                if let Some(name) = parsed.positional(0) {
                    params.insert("name".into(), json!(name));
                }
                if let Some(driver) = parsed.value("driver") {
                    params.insert("driver".into(), json!(driver));
                }
                let labels = parse_kv_pairs(&parsed.values("label"), "--label", self.lang)?;
                if !labels.is_empty() {
                    params.insert("labels".into(), Value::Object(labels));
                }
                if let Some(offset) = parsed.value("offset") {
                    params.insert(
                        "offset".into(),
                        json!(parse_u64(offset, "--offset", self.lang)?),
                    );
                }
                let options = parse_kv_pairs(&parsed.values("option"), "--option", self.lang)?;
                if !options.is_empty() {
                    params.insert("options".into(), Value::Object(options));
                }
                let data = self.mutate("volumes.create", Value::Object(params)).await?;
                Ok(CommandOutput::new(data))
            }
            "rm" => {
                let parsed = self.parse(rest, &[], &["force"], &[("-f", "force")])?;
                if parsed.positionals.is_empty() {
                    return Err(self.usage("volume rm exige <name>"));
                }
                self.confirm_destructive("Remover volume(s)?", "Remove volume(s)?")?;
                let force = parsed.has("force");
                let mut results = Vec::new();
                for name in parsed.positionals {
                    results.push(
                        self.mutate("volumes.remove", json!({"name": name, "force": force}))
                            .await?,
                    );
                }
                Ok(CommandOutput::new(aggregate_results(results)))
            }
            "prune" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                self.confirm_destructive("Remover volumes não usados?", "Prune unused volumes?")?;
                let data = self.mutate("volumes.prune", json!({})).await?;
                Ok(CommandOutput::new(data))
            }
            "clone" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let source = self.require_positional(
                    &parsed,
                    0,
                    "source",
                    "volume clone <source> <destination>",
                )?;
                let destination = self.require_positional(
                    &parsed,
                    1,
                    "destination",
                    "volume clone <source> <destination>",
                )?;
                let data = self
                    .mutate(
                        "volumes.clone",
                        json!({"source": source, "destination": destination}),
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "export" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let name =
                    self.require_positional(&parsed, 0, "name", "volume export <name> <path>")?;
                let path =
                    self.require_positional(&parsed, 1, "path", "volume export <name> <path>")?;
                let data = self
                    .mutate("volumes.export", json!({"name": name, "path": path}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "import" => {
                let parsed = self.parse(rest, &[], &["force"], &[("-f", "force")])?;
                let name =
                    self.require_positional(&parsed, 0, "name", "volume import <name> <path>")?;
                let path =
                    self.require_positional(&parsed, 1, "path", "volume import <name> <path>")?;
                let data = self
                    .mutate(
                        "volumes.import",
                        json!({"name": name, "path": path, "force": parsed.has("force")}),
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "import-host" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let name = self.require_positional(
                    &parsed,
                    0,
                    "name",
                    "volume import-host <name> <sourcePath>",
                )?;
                let source = self.require_positional(
                    &parsed,
                    1,
                    "sourcePath",
                    "volume import-host <name> <sourcePath>",
                )?;
                let data = self
                    .mutate(
                        "volumes.importHostPath",
                        json!({"name": name, "sourcePath": source}),
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage(format!(
                "{}: volume {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }

    pub async fn cmd_network(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("network <verbo> (use --help)"));
        };
        let verb = match verb_raw.to_ascii_lowercase().as_str() {
            "list" => "ls".to_string(),
            "remove" => "rm".to_string(),
            other => other.to_string(),
        };
        let rest = &tail[1..];
        match verb.as_str() {
            "ls" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let params = self.list_params(json!({}));
                let data = self.call("networks.list", params, false).await?;
                let mut out = CommandOutput::new(data.clone());
                out.quiet_values = Some(derive_ids(&data));
                Ok(out)
            }
            "create" => {
                let parsed = self.parse(
                    rest,
                    &["driver", "subnet", "gateway", "label"],
                    &["ipv6"],
                    &[("-d", "driver"), ("-l", "label")],
                )?;
                let name = self.require_positional(&parsed, 0, "name", "network create <name>")?;
                let mut params = Map::new();
                params.insert("name".into(), json!(name));
                if let Some(driver) = parsed.value("driver") {
                    params.insert("driver".into(), json!(driver));
                }
                if let Some(subnet) = parsed.value("subnet") {
                    params.insert("subnet".into(), json!(subnet));
                }
                if let Some(gateway) = parsed.value("gateway") {
                    params.insert("gateway".into(), json!(gateway));
                }
                if parsed.has("ipv6") {
                    params.insert("ipv6".into(), json!(true));
                }
                let labels = parse_kv_pairs(&parsed.values("label"), "--label", self.lang)?;
                if !labels.is_empty() {
                    params.insert("labels".into(), Value::Object(labels));
                }
                if let Some(offset) = parsed.value("offset") {
                    params.insert(
                        "offset".into(),
                        json!(parse_u64(offset, "--offset", self.lang)?),
                    );
                }
                let data = self
                    .mutate("networks.create", Value::Object(params))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "rm" => {
                let parsed = self.parse(rest, &[], &["force"], &[("-f", "force")])?;
                if parsed.positionals.is_empty() {
                    return Err(self.usage("network rm exige <name>"));
                }
                self.confirm_destructive("Remover rede(s)?", "Remove network(s)?")?;
                let force = parsed.has("force");
                let mut results = Vec::new();
                for name in parsed.positionals {
                    results.push(
                        self.mutate("networks.remove", json!({"name": name, "force": force}))
                            .await?,
                    );
                }
                Ok(CommandOutput::new(aggregate_results(results)))
            }
            "connect" => {
                let parsed = self.parse(rest, &["alias"], &[], &[("-a", "alias")])?;
                let network = self.require_positional(
                    &parsed,
                    0,
                    "network",
                    "network connect <network> <container>",
                )?;
                let container = self.require_positional(
                    &parsed,
                    1,
                    "container",
                    "network connect <network> <container>",
                )?;
                let mut params = Map::new();
                params.insert("name".into(), json!(network));
                params.insert("containerId".into(), json!(container));
                let aliases = parsed.values("alias");
                if !aliases.is_empty() {
                    params.insert("aliases".into(), json!(aliases));
                }
                let data = self
                    .mutate("networks.connect", Value::Object(params))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "disconnect" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let network = self.require_positional(
                    &parsed,
                    0,
                    "network",
                    "network disconnect <network> <container>",
                )?;
                let container = self.require_positional(
                    &parsed,
                    1,
                    "container",
                    "network disconnect <network> <container>",
                )?;
                let data = self
                    .mutate(
                        "networks.disconnect",
                        json!({"name": network, "containerId": container}),
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage(format!(
                "{}: network {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }

    pub async fn cmd_pod(&mut self, tail: &[String]) -> Result<CommandOutput, CliFailure> {
        let Some(verb_raw) = tail.first() else {
            return Err(self.usage("pod <verbo> (use --help)"));
        };
        let verb = match verb_raw.to_ascii_lowercase().as_str() {
            "list" => "ls".to_string(),
            "remove" => "rm".to_string(),
            other => other.to_string(),
        };
        let rest = &tail[1..];
        match verb.as_str() {
            "ls" => {
                let _ = self.parse(rest, &[], &[], &[])?;
                let params = self.list_params(json!({}));
                let data = self.call("pods.list", params, false).await?;
                let mut out = CommandOutput::new(data.clone());
                out.quiet_values = Some(derive_ids(&data));
                Ok(out)
            }
            "create" => {
                let parsed = self.parse(rest, &["label"], &[], &[("-l", "label")])?;
                let name = self.require_positional(&parsed, 0, "name", "pod create <name>")?;
                let mut params = Map::new();
                params.insert("name".into(), json!(name));
                let labels = parse_kv_pairs(&parsed.values("label"), "--label", self.lang)?;
                if !labels.is_empty() {
                    params.insert("labels".into(), Value::Object(labels));
                }
                if let Some(offset) = parsed.value("offset") {
                    params.insert(
                        "offset".into(),
                        json!(parse_u64(offset, "--offset", self.lang)?),
                    );
                }
                let data = self.mutate("pods.create", Value::Object(params)).await?;
                Ok(CommandOutput::new(data))
            }
            "start" | "stop" | "restart" => {
                let parsed = self.parse(rest, &[], &[], &[])?;
                let id = self.require_positional(&parsed, 0, "id", &format!("pod {verb} <id>"))?;
                let data = self
                    .mutate(&format!("pods.{verb}"), json!({"id": id}))
                    .await?;
                Ok(CommandOutput::new(data))
            }
            "rm" => {
                let parsed = self.parse(rest, &[], &["force"], &[("-f", "force")])?;
                let id = self.require_positional(&parsed, 0, "id", "pod rm <id>")?;
                self.confirm_destructive("Remover pod?", "Remove pod?")?;
                let data = self
                    .mutate(
                        "pods.remove",
                        json!({"id": id, "force": parsed.has("force")}),
                    )
                    .await?;
                Ok(CommandOutput::new(data))
            }
            _ => Err(self.usage(format!(
                "{}: pod {verb}",
                self.tr("verbo desconhecido", "unknown verb")
            ))),
        }
    }
}

pub fn derive_ids(data: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let items: Vec<&Value> = match data {
        Value::Array(items) => items.iter().collect(),
        Value::Object(map) => match map.get("items") {
            Some(Value::Array(items)) => items.iter().collect(),
            _ => vec![data],
        },
        _ => vec![data],
    };
    for item in items {
        if let Value::Object(map) = item {
            if let Some(id) = map
                .get("id")
                .or_else(|| map.get("name"))
                .or_else(|| map.get("hostname"))
                .and_then(Value::as_str)
            {
                out.push(id.to_string());
            }
        } else if let Value::String(text) = item {
            out.push(text.clone());
        }
    }
    out
}
