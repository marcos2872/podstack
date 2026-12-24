// SPDX-License-Identifier: GPL-3.0-or-later
//! Execução das tools: roda o mesmo runner da CLI in-process (default) ou,
//! para diagnóstico/paridade, em subprocesso com `env_clear()` + allowlist.
//! Nunca usa shell (`sh -c`).

use podstack_cli::BufferIo;
use std::path::PathBuf;
use tokio::sync::Mutex as AsyncMutex;

/// Modo de execução da CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecMode {
    InProcess,
    Subprocess,
}

impl ExecMode {
    pub fn parse(raw: Option<&str>) -> Self {
        let value = raw
            .map(str::to_owned)
            .or_else(|| std::env::var("PODSTACK_MCP_EXEC").ok());
        match value.as_deref().map(str::trim) {
            Some("subprocess") | Some("sub") | Some("process") => ExecMode::Subprocess,
            _ => ExecMode::InProcess,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ExecMode::InProcess => "in-process",
            ExecMode::Subprocess => "subprocess",
        }
    }
}

/// Contexto de execução (capability, cliente, token e socket).
#[derive(Debug, Clone, Default)]
pub struct ExecContext {
    pub client: String,
    pub capability: String,
    pub agent_token_file: Option<PathBuf>,
    pub socket: Option<PathBuf>,
}

/// Resultado bruto da execução CLI.
#[derive(Debug, Clone)]
pub struct ExecOutcome {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Variáveis permitidas no subprocesso (além das `XDG_*` e `PODSTACK_*`
/// explicitamente montadas abaixo).
pub const ALLOWED_ENV_KEYS: &[&str] = &[
    "HOME",
    "USER",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "PATH",
    "PODSTACK_AGENT_TOKEN_FILE",
    "PODSTACK_SOCKET",
    "PODSTACK_CONTROL_SOCKET",
    "PODSTACK_AGENT_SOCKET",
    "PODSTACK_PODMAN_SOCKET",
    "PODSTACK_LOG_LEVEL",
    "PODSTACK_AGENT_TOKEN",
];

fn is_allowed_inherited_key(key: &str) -> bool {
    key.starts_with("XDG_") || ALLOWED_ENV_KEYS.contains(&key)
}

static IN_PROCESS_LOCK: AsyncMutex<()> = AsyncMutex::const_new(());

fn resolve_token_file(ctx: &ExecContext) -> Option<PathBuf> {
    if let Some(path) = &ctx.agent_token_file {
        return Some(path.clone());
    }
    std::env::var_os("PODSTACK_AGENT_TOKEN_FILE").map(PathBuf::from)
}

fn resolve_socket(ctx: &ExecContext) -> Option<PathBuf> {
    if let Some(path) = &ctx.socket {
        return Some(path.clone());
    }
    if let Some(path) = std::env::var_os("PODSTACK_SOCKET") {
        return Some(PathBuf::from(path));
    }
    if let Some(path) = std::env::var_os("PODSTACK_AGENT_SOCKET") {
        return Some(PathBuf::from(path));
    }
    // Modo agente autenticado: o MCP fala com o agent.sock (onde vivem
    // política, aprovação e auditoria), nunca com o control.sock humano.
    if resolve_token_file(ctx).is_some() {
        return Some(podstack_core::Paths::from_env().agent_socket);
    }
    std::env::var_os("PODSTACK_CONTROL_SOCKET").map(PathBuf::from)
}

/// Salva e restaura variáveis de ambiente alteradas durante a execução
/// in-process (evita vazar capability/socket/token entre chamadas ou testes).
struct EnvGuard {
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

impl EnvGuard {
    fn capture(keys: &[&'static str]) -> Self {
        let saved = keys
            .iter()
            .map(|key| (*key, std::env::var_os(key)))
            .collect();
        Self { saved }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in self.saved.drain(..) {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

/// Executa `argv` (incluindo `argv[0] = "podstack"`) no modo escolhido.
pub async fn run_cli(
    argv: Vec<String>,
    mode: ExecMode,
    ctx: &ExecContext,
) -> Result<ExecOutcome, String> {
    if argv.first().map(String::as_str) != Some("podstack") || argv.len() < 2 {
        return Err("argv inválido: esperado ['podstack', ...]".into());
    }
    match mode {
        ExecMode::InProcess => run_in_process(argv, ctx).await,
        ExecMode::Subprocess => run_subprocess(argv, ctx).await,
    }
}

async fn run_in_process(argv: Vec<String>, ctx: &ExecContext) -> Result<ExecOutcome, String> {
    let _guard = IN_PROCESS_LOCK.lock().await;
    let env_guard = EnvGuard::capture(&[
        "PODSTACK_CAPABILITY",
        "PODSTACK_OUTPUT",
        "PODSTACK_NO_INPUT",
        "PODSTACK_AGENT_TOKEN_FILE",
        "PODSTACK_SOCKET",
    ]);
    // Env exports para o runner da CLI; não logar token.
    std::env::set_var("PODSTACK_CAPABILITY", &ctx.capability);
    std::env::set_var("PODSTACK_OUTPUT", "json");
    std::env::set_var("PODSTACK_NO_INPUT", "1");
    if let Some(token_file) = resolve_token_file(ctx) {
        std::env::set_var("PODSTACK_AGENT_TOKEN_FILE", &token_file);
    }
    if let Some(socket) = resolve_socket(ctx) {
        std::env::set_var("PODSTACK_SOCKET", &socket);
    }
    let mut io = BufferIo::new();
    let exit_code = podstack_cli::run_async(argv, &mut io).await;
    drop(env_guard);
    Ok(ExecOutcome {
        exit_code,
        stdout: io.stdout,
        stderr: io.stderr,
    })
}

/// Monta o comando de subprocesso com `env_clear()` e allowlist estrita.
pub fn subprocess_command(
    program: &PathBuf,
    argv: &[String],
    ctx: &ExecContext,
) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(&argv[1..]);
    cmd.env_clear();
    // Herda apenas variáveis permitidas, nunca o ambiente inteiro.
    for (key, value) in std::env::vars_os() {
        let Some(key_str) = key.to_str() else {
            continue;
        };
        if is_allowed_inherited_key(key_str) {
            if key_str == "PODSTACK_AGENT_TOKEN" {
                continue;
            }
            cmd.env(key_str, value);
        }
    }
    let minimal_path = "/usr/local/bin:/usr/bin:/bin";
    cmd.env("PATH", minimal_path);
    if let Some(token_file) = resolve_token_file(ctx) {
        cmd.env("PODSTACK_AGENT_TOKEN_FILE", token_file);
    }
    if let Some(socket) = resolve_socket(ctx) {
        cmd.env("PODSTACK_SOCKET", socket);
    }
    cmd.env("PODSTACK_CAPABILITY", &ctx.capability);
    cmd.env("PODSTACK_OUTPUT", "json");
    cmd.env("PODSTACK_NO_INPUT", "1");
    cmd.kill_on_drop(true);
    cmd
}

async fn run_subprocess(argv: Vec<String>, ctx: &ExecContext) -> Result<ExecOutcome, String> {
    let program = std::env::var_os("PODSTACK_MCP_BIN")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
        .ok_or_else(|| "não foi possível resolver o binário atual".to_string())?;
    let mut cmd = subprocess_command(&program, &argv, ctx);
    let output = {
        match tokio::time::timeout(
            std::time::Duration::from_secs(
                std::env::var("PODSTACK_MCP_SUBPROCESS_TIMEOUT")
                    .ok()
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(60),
            ),
            cmd.output(),
        )
        .await
        {
            Ok(Ok(output)) => output,
            Ok(Err(err)) => return Err(format!("falha ao executar CLI em subprocesso: {err}")),
            Err(_) => return Err("timeout executando CLI em subprocesso".into()),
        }
    };
    Ok(ExecOutcome {
        exit_code: output.status.code().unwrap_or(1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Tenta criar uma operação durável no daemon (`operations.create`) via
/// `agent.sock`, autenticando com `agent.hello`. Best-effort: erros retornam
/// `None` para não mascarar a resposta original da CLI.
pub async fn create_operation_via_daemon(
    ctx: &ExecContext,
    capability: &str,
) -> Option<serde_json::Value> {
    let token_file = resolve_token_file(ctx)?;
    let token = std::fs::read_to_string(token_file).ok()?;
    let token = token.trim().to_string();
    if token.is_empty() {
        return None;
    }
    let socket = resolve_socket(ctx).unwrap_or_else(|| {
        let paths = podstack_core::Paths::from_env();
        paths.agent_socket
    });
    let mut client = podstack_protocol::RpcClient::connect(&socket).await.ok()?;
    let meta = serde_json::json!({"client": "podstack-mcp"});
    client
        .call_with_meta(
            "agent.hello",
            serde_json::json!({
                "token": token,
                "client": "podstack-mcp",
                "version": env!("CARGO_PKG_VERSION"),
                "pid": std::process::id(),
            }),
            Some(meta.clone()),
        )
        .await
        .ok()?;
    client
        .call_with_meta(
            "operations.create",
            serde_json::json!({"capability": capability, "state": "running"}),
            Some(meta),
        )
        .await
        .ok()
}
