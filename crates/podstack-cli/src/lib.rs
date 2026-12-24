// SPDX-License-Identifier: GPL-3.0-or-later
//! CLI agent-first do PodStack.
//!
//! Interfaces congeladas para execução in-process (MCP):
//! - [`CliIo`]: abstração de stdout/stderr/stdin usada por [`run`]/[`run_async`];
//!   [`StdIo`] liga ao processo e [`BufferIo`] captura saída em memória.
//! - [`run`]`(argv, io) -> i32`: entrada síncrona (cria runtime tokio próprio;
//!   **não** chamar de dentro de um runtime tokio ativo).
//! - [`run_async`]`(argv, io) -> i32`: entrada assíncrona para chamar de dentro
//!   do `podstack mcp serve` sem bloquear o runtime.
//!
//! `argv` inclui o nome do programa (`argv[0] = "podstack"`). Exit codes:
//! 0 ok, 2 uso/params/confirmação, 4 not found, 5 conflito,
//! 6 permissão/consentimento, 7 daemon/engine indisponível, 8 timeout,
//! 9 cancelado, 3 desatualizado (update check), 1 genérico.
//!
//! O catálogo local legível por máquina está em [`catalog`]/[`command_argv_for`].

mod app;
mod args;
mod catalog;
mod cmd_compose_build_machine;
mod cmd_system;
mod context;
mod dispatch;
mod errors;
mod globals;
mod help;
mod output;
mod rpc;

pub use catalog::{catalog, command_argv_for, command_spec};
use chrono::{SecondsFormat, Utc};
use errors::CliFailure;
use globals::{extract_globals, Globals, OutputFormat};
use output::{emit_error, emit_success};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::Write;
use std::time::Instant;

/// Saída/entrada abstrata do CLI (congelada para o MCP executar in-process).
pub trait CliIo {
    /// Escreve texto no stdout (o chamador cuida de `\n`).
    fn write_stdout(&mut self, text: &str);
    /// Escreve texto no stderr (o chamador cuida de `\n`).
    fn write_stderr(&mut self, text: &str);
    /// Lê uma linha do stdin (sem `\n`); `None` em EOF.
    fn read_line(&mut self) -> Option<String>;
}

/// Implementação ligada aos streams do processo.
#[derive(Debug, Default)]
pub struct StdIo;

impl CliIo for StdIo {
    fn write_stdout(&mut self, text: &str) {
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(text.as_bytes());
        let _ = out.flush();
    }

    fn write_stderr(&mut self, text: &str) {
        let mut err = std::io::stderr().lock();
        let _ = err.write_all(text.as_bytes());
        let _ = err.flush();
    }

    fn read_line(&mut self) -> Option<String> {
        let mut line = String::new();
        match std::io::stdin().read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => {
                while line.ends_with('\n') || line.ends_with('\r') {
                    line.pop();
                }
                Some(line)
            }
        }
    }
}

/// Implementação em memória para testes e execução in-process pelo MCP.
#[derive(Debug, Default, Clone)]
pub struct BufferIo {
    pub stdout: String,
    pub stderr: String,
    input: VecDeque<String>,
}

impl BufferIo {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_input(lines: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            stdout: String::new(),
            stderr: String::new(),
            input: lines.into_iter().map(Into::into).collect(),
        }
    }

    pub fn stdout_json(&self) -> Option<Value> {
        serde_json::from_str(self.stdout.trim()).ok()
    }

    pub fn stdout_jsonl(&self) -> Vec<Value> {
        self.stdout
            .lines()
            .filter(|line| !line.trim().is_empty())
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }
}

impl CliIo for BufferIo {
    fn write_stdout(&mut self, text: &str) {
        self.stdout.push_str(text);
    }

    fn write_stderr(&mut self, text: &str) {
        self.stderr.push_str(text);
    }

    fn read_line(&mut self) -> Option<String> {
        self.input.pop_front()
    }
}

/// Executa o CLI de forma síncrona, criando um runtime tokio atual.
///
/// Retorna o exit code CLI. Não chamar de dentro de um runtime tokio ativo;
/// nesse caso use [`run_async`].
pub fn run(argv: Vec<String>, io: &mut dyn CliIo) -> i32 {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            io.write_stderr(&format!("podstack: falha ao iniciar runtime: {err}\n"));
            return 1;
        }
    };
    runtime.block_on(run_async(argv, io))
}

/// Executa o CLI de forma assíncrona (usado pelo MCP in-process).
pub async fn run_async(argv: Vec<String>, io: &mut dyn CliIo) -> i32 {
    let started = Instant::now();
    let (globals, tokens, want_help) = match extract_globals(argv) {
        Ok(value) => value,
        Err(failure) => {
            let globals = Globals::default_with_env();
            let trace_id = globals.trace_id.clone();
            emit_error(&globals, &trace_id, &failure, io);
            return failure.exit;
        }
    };
    let trace_id = globals.trace_id.clone();
    let raw_args: Vec<String> = tokens.iter().skip(1).cloned().collect();

    if want_help {
        let text = if raw_args.is_empty() {
            help::general_help()
        } else {
            help::command_help(&raw_args)
        };
        io.write_stdout(&text);
        return 0;
    }
    if raw_args.len() == 1 && matches!(raw_args[0].as_str(), "--version" | "-V" | "version") {
        io.write_stdout(&format!("podstack {}\n", env!("CARGO_PKG_VERSION")));
        return 0;
    }
    if raw_args.first().map(|s| s == "help").unwrap_or(false) {
        let text = if raw_args.len() > 1 {
            help::command_help(&raw_args[1..])
        } else {
            help::general_help()
        };
        io.write_stdout(&text);
        return 0;
    }

    match dispatch::execute(globals.clone(), tokens, io).await {
        Ok(out) => emit_success(&globals, &trace_id, started, out, io),
        Err(failure) => {
            emit_error(&globals, &trace_id, &failure, io);
            failure.exit
        }
    }
}

/// Timestamp RFC3339 UTC (usado por extensões e testes).
pub fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Evita warning de import não usado em builds sem a flag `--json`.
pub fn parse_format_for_test(text: &str) -> Option<OutputFormat> {
    OutputFormat::parse(text)
}

pub fn cli_failure_message(failure: &CliFailure) -> String {
    failure.err.message.clone()
}
