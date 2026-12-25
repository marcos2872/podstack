// SPDX-License-Identifier: GPL-3.0-or-later
//! Ajuda humana gerada a partir do catálogo local.

use crate::catalog;
use serde_json::Value;

pub fn general_help() -> String {
    let cat = catalog::catalog();
    let mut out = String::new();
    out.push_str("podstack — CLI agent-first (containers Podman e máquinas Linux)\n\n");
    out.push_str("Uso: podstack <recurso> <verbo> [argumentos] [flags globais]\n\n");
    out.push_str("Recursos: container, image, volume, network, pod, compose, build, machine,\n");
    out.push_str("  port-forward, system, config/settings, context, event, job/operations,\n");
    out.push_str("  audit, capabilities, schema, kube, setup, update\n\n");
    out.push_str("Flags globais:\n");
    if let Some(flags) = cat.get("globalFlags").and_then(Value::as_array) {
        for flag in flags {
            let name = flag.get("name").and_then(Value::as_str).unwrap_or("");
            let short = flag.get("short").and_then(Value::as_str).unwrap_or("");
            let desc = flag
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("");
            let short_part = if short.is_empty() {
                String::new()
            } else {
                format!(", {short}")
            };
            out.push_str(&format!("  {name}{short_part}  {desc}\n"));
        }
    }
    out.push_str(
        "\nComandos (use `podstack <comando> --help` ou `podstack schema --command <id>`):\n",
    );
    out.push_str(&catalog_summary(&cat));
    out
}

pub fn command_help(tokens: &[String]) -> String {
    let joined = tokens.join(" ");
    let query = joined.trim().to_string();
    if let Some(spec) = catalog::command_spec(&query) {
        return format_spec(&spec);
    }
    // Tenta o prefixo mais longo (ex.: `container ls --help` com tokens extras).
    for end in (1..=tokens.len()).rev() {
        let candidate = tokens[..end].join(" ");
        if let Some(spec) = catalog::command_spec(&candidate) {
            return format_spec(&spec);
        }
    }
    general_help()
}

fn format_spec(spec: &Value) -> String {
    let id = spec.get("id").and_then(Value::as_str).unwrap_or("");
    let command = spec.get("command").and_then(Value::as_str).unwrap_or("");
    let summary = spec.get("summary").and_then(Value::as_str).unwrap_or("");
    let risk = spec.get("risk").and_then(Value::as_str).unwrap_or("R");
    let rpc = spec
        .get("rpc")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let mut out = String::new();
    out.push_str(&format!("podstack {command} — {summary}\n\n"));
    out.push_str(&format!("id: {id}\nrisco: {risk}\n"));
    if !rpc.is_empty() {
        out.push_str(&format!("rpc: {rpc}\n"));
    }
    if let Some(argv) = spec.get("canonicalArgv").and_then(Value::as_array) {
        let argv_text = argv
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        out.push_str(&format!("argv canônico: {argv_text}\n"));
    }
    if let Some(args) = spec.get("positional").and_then(Value::as_array) {
        if !args.is_empty() {
            out.push_str("\nArgumentos:\n");
            for arg in args {
                let name = arg.get("name").and_then(Value::as_str).unwrap_or("");
                let required = arg
                    .get("required")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let variadic = arg
                    .get("variadic")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let suffix = match (required, variadic) {
                    (true, true) => " (variádico, obrigatório)".to_string(),
                    (true, false) => " (obrigatório)".to_string(),
                    (false, true) => " (variádico)".to_string(),
                    (false, false) => " (opcional)".to_string(),
                };
                out.push_str(&format!("  <{name}>{suffix}\n"));
            }
        }
    }
    if let Some(flags) = spec.get("flags").and_then(Value::as_array) {
        if !flags.is_empty() {
            out.push_str("\nFlags do comando:\n");
            for flag in flags {
                let name = flag.get("name").and_then(Value::as_str).unwrap_or("");
                let short = flag.get("short").and_then(Value::as_str).unwrap_or("");
                let desc = flag
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let short_part = if short.is_empty() {
                    String::new()
                } else {
                    format!(", {short}")
                };
                out.push_str(&format!("  {name}{short_part}  {desc}\n"));
            }
        }
    }
    out
}

pub fn catalog_summary(cat: &Value) -> String {
    let mut out = String::new();
    if let Some(commands) = cat.get("commands").and_then(Value::as_array) {
        for command in commands {
            let id = command.get("id").and_then(Value::as_str).unwrap_or("");
            let path = command.get("command").and_then(Value::as_str).unwrap_or("");
            let risk = command.get("risk").and_then(Value::as_str).unwrap_or("");
            let rpc = command
                .get("rpc")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            out.push_str(&format!("  {path:<32} {risk:<2} {id:<28} {rpc}\n"));
        }
    }
    out
}
