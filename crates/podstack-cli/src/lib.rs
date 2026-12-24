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
//! 0 ok, 2 uso/params, 4 not found, 5 conflito, 6 permissão/consentimento,
//! 7 daemon/engine indisponível, 8 timeout, 9 cancelado, 1 genérico.
//!
//! **STUB da fundação:** apenas `system status`, `system capabilities` e
//! `capabilities` falam com o daemon via [`RpcClient`]; os demais recursos
//! (`container`, `image`, `volume`, `network`, `pod`, `compose`, `build`,
//! `machine`, `port-forward`, `config`, `context`, `event`, `job`, `audit`,
//! `schema`) têm parsing/help e respondem `PODSTACK_NOT_IMPLEMENTED`.

use clap::{Args, Parser, Subcommand};
use podstack_protocol::{
    error_envelope, exit_code_for_error, success_envelope, CallContext, RpcClient, RpcError,
    API_VERSION,
};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::Write;
use std::path::PathBuf;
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

/// Argumentos livres de recursos ainda stub (verbos/flags preservados).
#[derive(Args, Debug, Clone, Default)]
pub struct StubArgs {
    /// Argumentos do recurso (verbos e flags)
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub args: Vec<String>,
}

/// Subcomandos de `system`.
#[derive(Subcommand, Debug, Clone)]
pub enum SystemCommand {
    /// Estado do daemon/engine (`system.status`)
    Status,
    /// Métodos/capabilities disponíveis (`system.capabilities`)
    Capabilities,
    /// Outros subcomandos ainda não implementados
    #[command(external_subcommand)]
    Other(Vec<String>),
}

/// Árvore de comandos do `podstack`.
#[derive(Subcommand, Debug, Clone)]
pub enum Command {
    /// Containers
    Container(StubArgs),
    /// Imagens
    Image(StubArgs),
    /// Volumes
    Volume(StubArgs),
    /// Redes
    Network(StubArgs),
    /// Pods do Podman
    Pod(StubArgs),
    /// Compose
    Compose(StubArgs),
    /// Builds de imagem
    Build(StubArgs),
    /// Máquinas virtuais
    Machine(StubArgs),
    /// Port forwards
    PortForward(StubArgs),
    /// Sistema (status, capabilities, df, ...)
    System(SystemArgs),
    /// Configurações (`config show/get/set/schema`; alias `settings`)
    #[command(alias = "settings")]
    Config(StubArgs),
    /// Contextos
    Context(StubArgs),
    /// Eventos do engine
    Event(StubArgs),
    /// Operações longas
    Job(StubArgs),
    /// Auditoria de agentes
    Audit(StubArgs),
    /// Capacidades do daemon (atalho para `system capabilities`)
    Capabilities,
    /// Schema do catálogo/CLI
    Schema(StubArgs),
}

#[derive(Args, Debug, Clone)]
pub struct SystemArgs {
    #[command(subcommand)]
    pub cmd: SystemCommand,
}

impl Command {
    /// Nome canônico para mensagens de erro de stub.
    pub fn label(&self) -> String {
        match self {
            Command::Container(args) => format!("container {}", args.args.join(" ")),
            Command::Image(args) => format!("image {}", args.args.join(" ")),
            Command::Volume(args) => format!("volume {}", args.args.join(" ")),
            Command::Network(args) => format!("network {}", args.args.join(" ")),
            Command::Pod(args) => format!("pod {}", args.args.join(" ")),
            Command::Compose(args) => format!("compose {}", args.args.join(" ")),
            Command::Build(args) => format!("build {}", args.args.join(" ")),
            Command::Machine(args) => format!("machine {}", args.args.join(" ")),
            Command::PortForward(args) => format!("port-forward {}", args.args.join(" ")),
            Command::Config(args) => format!("config {}", args.args.join(" ")),
            Command::Context(args) => format!("context {}", args.args.join(" ")),
            Command::Event(args) => format!("event {}", args.args.join(" ")),
            Command::Job(args) => format!("job {}", args.args.join(" ")),
            Command::Audit(args) => format!("audit {}", args.args.join(" ")),
            Command::Schema(args) => format!("schema {}", args.args.join(" ")),
            Command::Capabilities => "capabilities".to_string(),
            Command::System(args) => match &args.cmd {
                SystemCommand::Status => "system status".to_string(),
                SystemCommand::Capabilities => "system capabilities".to_string(),
                SystemCommand::Other(args) => format!("system {}", args.join(" ")),
            },
        }
    }
}

/// Parser raiz do CLI.
#[derive(Parser, Debug, Clone)]
#[command(
    name = "podstack",
    version,
    about = "PodStack — containers Podman e máquinas Linux (CLI agent-first)"
)]
pub struct Cli {
    /// Envelope JSON estável (`--format json`)
    #[arg(long, global = true)]
    pub json: bool,
    /// Formato de saída: table, json ou jsonl
    #[arg(long, global = true, value_name = "FORMAT")]
    pub format: Option<String>,
    /// Socket de controle (default: $PODSTACK_CONTROL_SOCKET ou XDG runtime)
    #[arg(long, global = true, value_name = "PATH")]
    pub socket: Option<PathBuf>,
    /// Nunca pede confirmação/input interativo
    #[arg(long, global = true)]
    pub no_input: bool,
    /// Tempo limite em segundos para chamadas unárias
    #[arg(long, global = true, value_name = "SECONDS")]
    pub timeout: Option<u64>,
    #[command(subcommand)]
    pub command: Command,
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
    let argv = hoist_global_flags(argv);
    let cli = match Cli::try_parse_from(argv) {
        Ok(cli) => cli,
        Err(err) => {
            let text = err.to_string();
            if err.use_stderr() {
                io.write_stderr(&text);
                return 2;
            }
            io.write_stdout(&text);
            return 0;
        }
    };
    let json_mode = cli.json || matches!(cli.format.as_deref(), Some("json"));
    match &cli.command {
        Command::Capabilities => system_call(&cli, "system.capabilities", json_mode, io).await,
        Command::System(args) => match &args.cmd {
            SystemCommand::Status => system_call(&cli, "system.status", json_mode, io).await,
            SystemCommand::Capabilities => {
                system_call(&cli, "system.capabilities", json_mode, io).await
            }
            SystemCommand::Other(args) => {
                not_implemented(&format!("system {}", args.join(" ")), json_mode, io)
            }
        },
        other => not_implemented(&other.label(), json_mode, io),
    }
}

/// Move flags globais (`--json`, `--no-input`, `--format`, `--socket`,
/// `--timeout`) para antes do subcomando, para que funcionem mesmo depois de
/// argumentos livres de recursos stub (`container ls --json`).
fn hoist_global_flags(argv: Vec<String>) -> Vec<String> {
    let Some(program) = argv.first().cloned() else {
        return argv;
    };
    let mut rest = Vec::new();
    let mut globals = Vec::new();
    let mut iter = argv.into_iter().skip(1).peekable();
    let mut after_double_dash = false;
    while let Some(arg) = iter.next() {
        if after_double_dash {
            rest.push(arg);
            continue;
        }
        if arg == "--" {
            after_double_dash = true;
            rest.push(arg);
            continue;
        }
        match arg.as_str() {
            "--json" | "--no-input" => globals.push(arg),
            "--format" | "--socket" | "--timeout" => {
                globals.push(arg);
                if let Some(value) = iter.next() {
                    globals.push(value);
                }
            }
            _ if arg.starts_with("--format=")
                || arg.starts_with("--socket=")
                || arg.starts_with("--timeout=") =>
            {
                globals.push(arg)
            }
            _ => rest.push(arg),
        }
    }
    let mut out = Vec::with_capacity(1 + globals.len() + rest.len());
    out.push(program);
    out.extend(globals);
    out.extend(rest);
    out
}

async fn system_call(cli: &Cli, method: &str, json_mode: bool, io: &mut dyn CliIo) -> i32 {
    let started = Instant::now();
    let trace_id = CallContext::default().trace_id;
    let params = match method {
        "system.hello" => {
            json!({"client": "podstack-cli", "version": env!("CARGO_PKG_VERSION"), "api": API_VERSION})
        }
        _ => json!({}),
    };
    let outcome = call_daemon(cli, method, params).await;
    match outcome {
        Ok(data) => {
            if json_mode {
                let meta = json!({
                    "traceId": trace_id,
                    "daemonApi": API_VERSION,
                    "durationMs": started.elapsed().as_millis() as u64,
                    "warnings": [],
                });
                let envelope = success_envelope(data, meta);
                emit_json(io, &envelope);
                0
            } else {
                match serde_json::to_string_pretty(&data) {
                    Ok(text) => {
                        io.write_stdout(&format!("{text}\n"));
                        0
                    }
                    Err(err) => {
                        io.write_stderr(&format!("podstack: falha ao serializar: {err}\n"));
                        1
                    }
                }
            }
        }
        Err(err) => {
            let code = exit_code_for_error(&err);
            if json_mode {
                let envelope = error_envelope(&err, code);
                emit_json(io, &envelope);
            } else {
                io.write_stderr(&format!("podstack: {err}\n"));
            }
            code
        }
    }
}

async fn call_daemon(cli: &Cli, method: &str, params: Value) -> Result<Value, RpcError> {
    let socket = cli
        .socket
        .clone()
        .unwrap_or_else(podstack_core::paths::control_socket);
    let mut client = RpcClient::connect(&socket).await?;
    if let Some(seconds) = cli.timeout {
        client = client.with_timeout(Some(std::time::Duration::from_secs(seconds)));
    }
    let meta = json!({
        "client": "podstack-cli",
        "traceId": CallContext::default().trace_id,
    });
    client.call_with_meta(method, params, Some(meta)).await
}

fn emit_json(io: &mut dyn CliIo, value: &Value) {
    match serde_json::to_string(value) {
        Ok(text) => io.write_stdout(&format!("{text}\n")),
        Err(err) => io.write_stderr(&format!("podstack: falha ao serializar envelope: {err}\n")),
    }
}

fn not_implemented(label: &str, json_mode: bool, io: &mut dyn CliIo) -> i32 {
    let err = RpcError::not_implemented(label);
    let code = exit_code_for_error(&err);
    if json_mode {
        let envelope = error_envelope(&err, code);
        emit_json(io, &envelope);
    } else {
        io.write_stderr(&format!("podstack: {err}\n"));
    }
    code
}
