// SPDX-License-Identifier: GPL-3.0-or-later
//! Estado da execução de um comando e helpers compartilhados.

use crate::args::parse_args;
use crate::errors::{failure_from_job_error, CliFailure};
use crate::globals::{env_ci, t, Globals, Lang};
use crate::output::{redact_data, CommandOutput, StreamEvent};
use crate::rpc::{with_idempotency, RpcSession};
use podstack_protocol::codes;
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};

pub struct App<'a> {
    pub globals: Globals,
    pub lang: Lang,
    pub rpc: RpcSession,
    pub io: &'a mut dyn crate::CliIo,
}

impl<'a> App<'a> {
    pub fn new(globals: Globals, io: &'a mut dyn crate::CliIo) -> Self {
        let trace_id = globals.trace_id.clone();
        let rpc = RpcSession::new(globals.clone(), trace_id.clone());
        let lang = globals.lang;
        Self {
            globals,
            lang,
            rpc,
            io,
        }
    }

    pub fn usage(&self, message: impl Into<String>) -> CliFailure {
        CliFailure::usage(message, self.lang)
    }

    pub fn tr(&self, pt: &str, en: &str) -> String {
        t(self.lang, pt, en)
    }

    pub fn json_mode(&self) -> bool {
        self.globals.format.is_json()
    }

    pub fn parse(
        &self,
        tokens: &[String],
        value_flags: &[&str],
        bool_flags: &[&str],
        aliases: &[(&str, &str)],
    ) -> Result<crate::args::Parsed, CliFailure> {
        parse_args(tokens, value_flags, bool_flags, aliases)
            .map_err(|err| CliFailure::usage(err, self.lang))
    }

    pub fn require_positional(
        &self,
        parsed: &crate::args::Parsed,
        index: usize,
        label: &str,
        usage: &str,
    ) -> Result<String, CliFailure> {
        parsed
            .positional(index)
            .map(ToString::to_string)
            .ok_or_else(|| {
                self.usage(format!(
                    "{}: <{label}> ({usage})",
                    self.tr("argumento obrigatório ausente", "missing required argument")
                ))
            })
    }

    pub async fn call(
        &mut self,
        method: &str,
        params: Value,
        mutating: bool,
    ) -> Result<Value, CliFailure> {
        let params = if mutating {
            with_idempotency(params, self.globals.idempotency_key.as_deref())
        } else {
            params
        };
        if self.globals.verbose || self.globals.trace {
            self.io.write_stderr(&format!("[podstack] rpc {method}\n"));
        }
        self.rpc.call(method, params, mutating).await
    }

    pub async fn call_with_fallback(
        &mut self,
        methods: &[&str],
        params: Value,
        mutating: bool,
    ) -> Result<Value, CliFailure> {
        let params = if mutating {
            with_idempotency(params, self.globals.idempotency_key.as_deref())
        } else {
            params
        };
        self.rpc.call_fallback(methods, params, mutating).await
    }

    fn dry_run_plan(&self, method: &str, params: &Value) -> Value {
        json!({
            "dryRun": true,
            "wouldChange": true,
            "method": method,
            "params": redact_data(params, false),
            "warnings": [],
        })
    }

    pub async fn mutate(&mut self, method: &str, params: Value) -> Result<Value, CliFailure> {
        if self.globals.dry_run {
            return Ok(self.dry_run_plan(method, &params));
        }
        let data = self.call(method, params, true).await?;
        self.maybe_wait(data).await
    }

    pub async fn maybe_wait(&mut self, data: Value) -> Result<Value, CliFailure> {
        if self.globals.wait != Some(true) {
            return Ok(data);
        }
        let Some(job_id) = extract_job_id(&data) else {
            return Ok(data);
        };
        match self.wait_for_job(&job_id).await {
            Ok(value) => Ok(value),
            Err(failure) if failure.err.code == codes::JSONRPC_METHOD_NOT_FOUND => Ok(data),
            Err(failure) => Err(failure),
        }
    }

    pub async fn wait_for_job(&mut self, id: &str) -> Result<Value, CliFailure> {
        let timeout = self
            .globals
            .timeout
            .unwrap_or_else(|| Duration::from_secs(30));
        let started = Instant::now();
        loop {
            let data = self
                .rpc
                .call_fallback(
                    &["operations.get", "jobs.get", "builds.get"],
                    json!({"id": id}),
                    false,
                )
                .await?;
            let state = data
                .get("state")
                .or_else(|| data.get("status"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            if state.is_empty() {
                if let Some(err) = data.get("error") {
                    if !err.is_null() {
                        return Err(failure_from_job_error(err, "operação falhou"));
                    }
                }
                if data.get("ok") == Some(&json!(false)) {
                    return Err(CliFailure::internal("operação falhou"));
                }
                return Ok(data);
            }
            match state.as_str() {
                "succeeded" | "success" | "completed" | "complete" | "done" | "ok" | "finished" => {
                    if let Some(err) = data.get("error") {
                        if !err.is_null() {
                            return Err(failure_from_job_error(err, "operação falhou"));
                        }
                    }
                    if data.get("success") == Some(&json!(false)) {
                        return Err(CliFailure::internal("operação falhou"));
                    }
                    return Ok(data);
                }
                "failed" | "failure" | "error" => {
                    let err = data
                        .get("error")
                        .cloned()
                        .unwrap_or_else(|| json!("operação falhou"));
                    return Err(failure_from_job_error(&err, "operação falhou"));
                }
                "cancelled" | "canceled" => {
                    return Err(CliFailure::cancelled("operação cancelada"));
                }
                _ => {}
            }
            if started.elapsed() >= timeout {
                return Err(CliFailure::timeout(format!(
                    "timeout aguardando operação '{id}'"
                )));
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    fn trusted_agent_path(&self) -> bool {
        if std::env::var("PODSTACK_CAPABILITY")
            .map(|v| v.trim().is_empty())
            .unwrap_or(true)
        {
            return false;
        }
        if crate::rpc::agent_token().is_none() {
            return false;
        }
        let agent_socket = podstack_core::Paths::from_env().agent_socket;
        crate::context::resolve_socket(&self.globals)
            .map(|socket| socket == agent_socket)
            .unwrap_or(false)
    }

    pub fn confirm_destructive(
        &mut self,
        prompt_pt: &str,
        prompt_en: &str,
    ) -> Result<(), CliFailure> {
        if self.globals.dry_run || self.globals.yes {
            return Ok(());
        }
        // Em modo agente (MCP), a confirmação destrutiva é feita pela política
        // e pelo modal de aprovação do daemon em agent.sock — nunca só aqui.
        // O bypass exige token válido e socket de agente; `PODSTACK_CAPABILITY`
        // isolado em control.sock não desliga o prompt humano.
        if self.trusted_agent_path() {
            return Ok(());
        }
        if self.globals.no_input || env_ci() {
            return Err(CliFailure::confirmation(self.lang));
        }
        let prompt = t(self.lang, prompt_pt, prompt_en);
        self.io.write_stderr(&format!("{prompt} [y/N] "));
        match self.io.read_line() {
            Some(line) => {
                let answer = line.trim().to_ascii_lowercase();
                if matches!(answer.as_str(), "y" | "yes" | "s" | "sim") {
                    Ok(())
                } else {
                    Err(CliFailure::confirmation(self.lang))
                }
            }
            None => Err(CliFailure::confirmation(self.lang)),
        }
    }

    pub fn list_params(&self, base: Value) -> Value {
        let mut obj = match base {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        if let Some(limit) = self.globals.limit {
            obj.insert("limit".into(), json!(limit));
        }
        if let Some(filter) = &self.globals.filter {
            obj.insert("filter".into(), json!(filter));
        }
        if let Some(cursor) = &self.globals.cursor {
            if let Ok(offset) = cursor.parse::<u64>() {
                obj.insert("offset".into(), json!(offset));
            } else {
                obj.insert("cursor".into(), json!(cursor));
            }
        }
        Value::Object(obj)
    }

    pub fn read_stdin_all(&mut self) -> String {
        let mut lines = Vec::new();
        while let Some(line) = self.io.read_line() {
            lines.push(line);
        }
        lines.join("\n")
    }

    pub fn read_stdin_line(&mut self) -> Option<String> {
        self.io.read_line()
    }

    /// Constrói saída de exec/run one-shot com stdout/stderr/exitCode remoto.
    pub fn exec_output(&mut self, mut data: Value) -> CommandOutput {
        let mut remote_exit = 0i64;
        let mut stdout = String::new();
        let mut stderr = String::new();
        if let Some(obj) = data.as_object_mut() {
            if let Some(code) = obj
                .get("exitCode")
                .or_else(|| obj.get("exit_code"))
                .and_then(Value::as_i64)
            {
                remote_exit = code;
                obj.entry("exitCode".to_string()).or_insert(json!(code));
            } else {
                obj.entry("exitCode".to_string()).or_insert(json!(0));
            }
            if let Some(out) = obj
                .get("stdout")
                .or_else(|| obj.get("output"))
                .and_then(Value::as_str)
            {
                stdout = out.to_string();
            } else {
                obj.entry("stdout".to_string()).or_insert(json!(""));
            }
            if let Some(err) = obj.get("stderr").and_then(Value::as_str) {
                stderr = err.to_string();
            } else {
                obj.entry("stderr".to_string()).or_insert(json!(""));
            }
        }
        let human = stdout.clone();
        let mut out = CommandOutput::new(data);
        if !self.json_mode() {
            if !human.is_empty() {
                out.human = Some(human);
            }
            if !stderr.is_empty() {
                let redacted = podstack_core::redact::redact_str(&stderr);
                self.io.write_stderr(&redacted);
                if !redacted.ends_with('\n') {
                    self.io.write_stderr("\n");
                }
            }
            out.exit_code = remote_exit.clamp(0, 255) as i32;
        } else {
            out.exit_code = 0;
        }
        out
    }
}

pub fn extract_job_id(data: &Value) -> Option<String> {
    let obj = data.as_object()?;
    for key in ["jobId", "operationId", "operation_id", "buildId"] {
        if let Some(value) = obj.get(key) {
            match value {
                Value::String(text) if !text.is_empty() => return Some(text.clone()),
                Value::Number(n) => return Some(n.to_string()),
                _ => {}
            }
        }
    }
    None
}

pub fn parse_u64(value: &str, flag: &str, lang: Lang) -> Result<u64, CliFailure> {
    value.parse::<u64>().map_err(|_| {
        CliFailure::usage(
            t(
                lang,
                &format!("valor inválido para {flag}: '{value}'"),
                &format!("invalid value for {flag}: '{value}'"),
            ),
            lang,
        )
    })
}

pub fn parse_f64(value: &str, flag: &str, lang: Lang) -> Result<f64, CliFailure> {
    value.parse::<f64>().map_err(|_| {
        CliFailure::usage(
            t(
                lang,
                &format!("valor inválido para {flag}: '{value}'"),
                &format!("invalid value for {flag}: '{value}'"),
            ),
            lang,
        )
    })
}

pub fn duration_ceil_seconds(value: Duration) -> u64 {
    if value.subsec_nanos() == 0 {
        value.as_secs()
    } else {
        value.as_secs() + 1
    }
}

pub fn parse_size_flag(value: &str, flag: &str, lang: Lang) -> Result<u64, CliFailure> {
    crate::globals::parse_size_bytes(value).ok_or_else(|| {
        CliFailure::usage(
            t(
                lang,
                &format!("tamanho inválido para {flag}: '{value}'"),
                &format!("invalid size for {flag}: '{value}'"),
            ),
            lang,
        )
    })
}

pub fn parse_kv_pairs(
    values: &[String],
    flag: &str,
    lang: Lang,
) -> Result<Map<String, Value>, CliFailure> {
    let mut map = Map::new();
    for item in values {
        let Some((key, value)) = item.split_once('=') else {
            return Err(CliFailure::usage(
                t(
                    lang,
                    &format!("{flag} espera K=V (recebido '{item}')"),
                    &format!("{flag} expects K=V (got '{item}')"),
                ),
                lang,
            ));
        };
        map.insert(key.to_string(), json!(value));
    }
    Ok(map)
}

pub fn parse_mount(value: &str, lang: Lang) -> Result<Value, CliFailure> {
    let parts: Vec<&str> = value.split(':').collect();
    if parts.len() < 2 || parts[0].is_empty() || parts[1].is_empty() {
        return Err(CliFailure::usage(
            t(
                lang,
                &format!("mount inválido '{value}' (use origem:destino[:ro])"),
                &format!("invalid mount '{value}' (use source:target[:ro])"),
            ),
            lang,
        ));
    }
    let read_only = parts
        .get(2)
        .map(|mode| mode.eq_ignore_ascii_case("ro"))
        .unwrap_or(false);
    Ok(json!({
        "source": parts[0],
        "target": parts[1],
        "readOnly": read_only,
    }))
}

pub fn parse_container_port(value: &str, lang: Lang) -> Result<Value, CliFailure> {
    let (spec, proto) = match value.split_once('/') {
        Some((spec, proto)) => (spec, proto.to_ascii_lowercase()),
        None => (value, "tcp".to_string()),
    };
    if !matches!(proto.as_str(), "tcp" | "udp") {
        return Err(CliFailure::usage(
            t(
                lang,
                &format!("protocolo inválido em '{value}'"),
                &format!("invalid protocol in '{value}'"),
            ),
            lang,
        ));
    }
    let (host, container) = spec.split_once(':').ok_or_else(|| {
        CliFailure::usage(
            t(
                lang,
                &format!("porta inválida '{value}' (use host:container[/proto])"),
                &format!("invalid port '{value}' (use host:container[/proto])"),
            ),
            lang,
        )
    })?;
    let host_port = parse_u64(host, "--port", lang)?;
    let container_port = parse_u64(container, "--port", lang)?;
    Ok(json!({
        "hostIp": "127.0.0.1",
        "hostPort": host_port,
        "containerPort": container_port,
        "protocol": proto,
    }))
}

pub fn split_repo_tag(repo: &str, tag: Option<&str>) -> (String, Option<String>) {
    if tag.is_some() {
        return (repo.to_string(), tag.map(ToString::to_string));
    }
    let last_slash = repo.rfind('/').map(|i| i + 1).unwrap_or(0);
    match repo[last_slash..].rfind(':') {
        Some(rel) => {
            let idx = last_slash + rel;
            (repo[..idx].to_string(), Some(repo[idx + 1..].to_string()))
        }
        None => (repo.to_string(), None),
    }
}

pub fn normalize_lines_output(
    data: Value,
    source: &str,
    default_stream: &str,
) -> (CommandOutput, Vec<StreamEvent>) {
    let events = crate::output::line_events_from_value(&data, source, default_stream);
    let mut out = CommandOutput::new(data).with_events(events.clone());
    let mut human = String::new();
    for event in &events {
        if let Some(line) = event.data.get("line").and_then(Value::as_str) {
            human.push_str(line);
            human.push('\n');
        }
    }
    if !human.is_empty() {
        out.human = Some(human);
    }
    (out, events)
}
