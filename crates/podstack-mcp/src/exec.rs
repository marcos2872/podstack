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
    pub agent_token: Option<String>,
    pub socket: Option<PathBuf>,
    /// Timeout derivado da operação/RPC (alinhado a `operation_timeout`),
    /// usado pelo modo subprocesso para não matar builds/pull/compose em 60 s.
    pub operation_timeout: Option<std::time::Duration>,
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
    "PODSTACK_MCP_CLIENT",
];

fn is_allowed_inherited_key(key: &str) -> bool {
    key.starts_with("XDG_") || ALLOWED_ENV_KEYS.contains(&key)
}

static IN_PROCESS_LOCK: AsyncMutex<()> = AsyncMutex::const_new(());

pub(crate) fn env_token_file() -> Option<PathBuf> {
    std::env::var_os("PODSTACK_AGENT_TOKEN_FILE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn env_inline_token() -> Option<String> {
    std::env::var("PODSTACK_AGENT_TOKEN")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn resolve_token_file(ctx: &ExecContext) -> Option<PathBuf> {
    ctx.agent_token_file.clone().or_else(env_token_file)
}

fn resolve_inline_token(ctx: &ExecContext) -> Option<String> {
    ctx.agent_token.clone().or_else(env_inline_token)
}

/// Socket de agente configurado (PODSTACK_AGENT_SOCKET ou default por usuário).
pub(crate) fn agent_socket_target() -> PathBuf {
    std::env::var_os("PODSTACK_AGENT_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|| podstack_core::Paths::from_env().agent_socket)
}

fn select_socket(
    token_mode: bool,
    ctx_socket: Option<&std::path::Path>,
    env_socket: Option<PathBuf>,
    env_agent_socket: Option<PathBuf>,
    default_agent_socket: PathBuf,
) -> Option<PathBuf> {
    if token_mode {
        // Modo agente autenticado: nunca aceita PODSTACK_SOCKET/ctx como
        // control.sock; política, aprovação e auditoria vivem no agent.sock.
        return Some(env_agent_socket.unwrap_or(default_agent_socket));
    }
    ctx_socket
        .map(PathBuf::from)
        .or(env_socket)
        .or(env_agent_socket)
}

fn resolve_socket(ctx: &ExecContext) -> Option<PathBuf> {
    let env_socket = std::env::var_os("PODSTACK_SOCKET").map(PathBuf::from);
    let env_agent_socket = std::env::var_os("PODSTACK_AGENT_SOCKET").map(PathBuf::from);
    let token_mode = resolve_token_file(ctx).is_some() || resolve_inline_token(ctx).is_some();
    let selected = select_socket(
        token_mode,
        ctx.socket.as_deref(),
        env_socket,
        env_agent_socket,
        podstack_core::Paths::from_env().agent_socket,
    );
    if selected.is_some() {
        return selected;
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

/// Rótulo de cliente normalizado; vazio/whitespace significa "nenhum" (não herda).
fn client_label(value: &str) -> Option<&str> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then_some(trimmed)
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
        "PODSTACK_AGENT_TOKEN",
        "PODSTACK_SOCKET",
        "PODSTACK_MCP_CLIENT",
    ]);
    // Env exports para o runner da CLI; não logar token.
    std::env::set_var("PODSTACK_CAPABILITY", &ctx.capability);
    std::env::set_var("PODSTACK_OUTPUT", "json");
    std::env::set_var("PODSTACK_NO_INPUT", "1");
    // Sempre define/remove o rótulo: um `--client` vazio não pode herdar
    // PODSTACK_MCP_CLIENT do processo pai.
    match client_label(&ctx.client) {
        Some(label) => std::env::set_var("PODSTACK_MCP_CLIENT", label),
        None => std::env::remove_var("PODSTACK_MCP_CLIENT"),
    }
    if let Some(token_file) = resolve_token_file(ctx) {
        std::env::set_var("PODSTACK_AGENT_TOKEN_FILE", &token_file);
    }
    if let Some(token) = resolve_inline_token(ctx) {
        std::env::set_var("PODSTACK_AGENT_TOKEN", token);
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
    if let Some(token) = resolve_inline_token(ctx) {
        cmd.env("PODSTACK_AGENT_TOKEN", token);
    }
    if let Some(socket) = resolve_socket(ctx) {
        cmd.env("PODSTACK_SOCKET", socket);
    }
    cmd.env("PODSTACK_CAPABILITY", &ctx.capability);
    cmd.env("PODSTACK_OUTPUT", "json");
    cmd.env("PODSTACK_NO_INPUT", "1");
    match client_label(&ctx.client) {
        Some(label) => {
            cmd.env("PODSTACK_MCP_CLIENT", label);
        }
        None => {
            cmd.env_remove("PODSTACK_MCP_CLIENT");
        }
    }
    cmd.kill_on_drop(true);
    cmd
}

/// Timeout do subprocesso: override explícito por env (testes/diagnóstico),
/// senão o timeout derivado da operação/RPC (pull/build/compose/etc.), senão 60 s.
fn resolve_subprocess_timeout(
    env_override_secs: Option<u64>,
    operation_timeout: Option<std::time::Duration>,
) -> std::time::Duration {
    if let Some(secs) = env_override_secs.filter(|value| *value > 0) {
        return std::time::Duration::from_secs(secs);
    }
    operation_timeout.unwrap_or_else(|| std::time::Duration::from_secs(60))
}

fn subprocess_timeout(ctx: &ExecContext) -> std::time::Duration {
    let env_override = std::env::var("PODSTACK_MCP_SUBPROCESS_TIMEOUT")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok());
    resolve_subprocess_timeout(env_override, ctx.operation_timeout)
}

async fn run_subprocess(argv: Vec<String>, ctx: &ExecContext) -> Result<ExecOutcome, String> {
    let program = std::env::var_os("PODSTACK_MCP_BIN")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
        .ok_or_else(|| "não foi possível resolver o binário atual".to_string())?;
    let mut cmd = subprocess_command(&program, &argv, ctx);
    let timeout = subprocess_timeout(ctx);
    let output = {
        match tokio::time::timeout(timeout, cmd.output()).await {
            Ok(Ok(output)) => output,
            Ok(Err(err)) => return Err(format!("falha ao executar CLI em subprocesso: {err}")),
            Err(_) => {
                return Err(format!(
                    "timeout executando CLI em subprocesso após {}s",
                    timeout.as_secs()
                ))
            }
        }
    };
    Ok(ExecOutcome {
        exit_code: output.status.code().unwrap_or(1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_mode_never_routes_to_control_socket() {
        let control = PathBuf::from("/tmp/control.sock");
        let agent = PathBuf::from("/tmp/agent.sock");
        let default_agent = PathBuf::from("/tmp/default-agent.sock");
        assert_eq!(
            select_socket(
                true,
                Some(control.as_path()),
                Some(control.clone()),
                Some(agent.clone()),
                default_agent.clone(),
            ),
            Some(agent.clone())
        );
        assert_eq!(
            select_socket(
                true,
                Some(control.as_path()),
                Some(control.clone()),
                None,
                default_agent.clone(),
            ),
            Some(default_agent.clone())
        );
        // Sem token, o override explícito continua valendo.
        assert_eq!(
            select_socket(
                false,
                Some(control.as_path()),
                Some(agent.clone()),
                None,
                default_agent,
            ),
            Some(control)
        );
    }

    #[test]
    fn env_token_combinations_force_agent_socket() {
        use std::sync::Mutex;
        static ENV_MUTEX: Mutex<()> = Mutex::new(());
        let _guard = ENV_MUTEX.lock().unwrap();
        let keys = [
            "PODSTACK_AGENT_TOKEN_FILE",
            "PODSTACK_AGENT_TOKEN",
            "PODSTACK_SOCKET",
            "PODSTACK_AGENT_SOCKET",
            "PODSTACK_CONTROL_SOCKET",
        ];
        let saved: Vec<(&str, Option<std::ffi::OsString>)> = keys
            .iter()
            .map(|key| (*key, std::env::var_os(key)))
            .collect();
        let restore = || {
            for (key, value) in &saved {
                match value {
                    Some(value) => std::env::set_var(key, value),
                    None => std::env::remove_var(key),
                }
            }
        };
        let ctx = ExecContext::default();
        let control = PathBuf::from("/tmp/control.sock");
        let agent = PathBuf::from("/tmp/agent.sock");
        std::env::set_var("PODSTACK_SOCKET", &control);
        std::env::set_var("PODSTACK_AGENT_SOCKET", &agent);
        std::env::remove_var("PODSTACK_CONTROL_SOCKET");

        // Nenhum token → respeita PODSTACK_SOCKET (control).
        std::env::remove_var("PODSTACK_AGENT_TOKEN_FILE");
        std::env::remove_var("PODSTACK_AGENT_TOKEN");
        assert_eq!(resolve_socket(&ctx), Some(control.clone()));

        // Só arquivo → agent.sock.
        std::env::set_var("PODSTACK_AGENT_TOKEN_FILE", "/tmp/client.token");
        assert_eq!(resolve_socket(&ctx), Some(agent.clone()));

        // Só token inline → agent.sock.
        std::env::remove_var("PODSTACK_AGENT_TOKEN_FILE");
        std::env::set_var("PODSTACK_AGENT_TOKEN", "tok-inline");
        assert_eq!(resolve_socket(&ctx), Some(agent.clone()));

        // Inline vazio não conta como token.
        std::env::set_var("PODSTACK_AGENT_TOKEN", "   ");
        assert_eq!(resolve_socket(&ctx), Some(control.clone()));

        // Ambos definidos → agent.sock.
        std::env::set_var("PODSTACK_AGENT_TOKEN", "tok-inline");
        std::env::set_var("PODSTACK_AGENT_TOKEN_FILE", "/tmp/client.token");
        assert_eq!(resolve_socket(&ctx), Some(agent));
        restore();
    }
    #[test]
    fn subprocess_timeout_uses_operation_timeout_and_env_override() {
        let long = std::time::Duration::from_secs(690);
        assert_eq!(
            resolve_subprocess_timeout(None, Some(long)),
            std::time::Duration::from_secs(690)
        );
        assert_eq!(
            resolve_subprocess_timeout(None, None),
            std::time::Duration::from_secs(60)
        );
        assert_eq!(
            resolve_subprocess_timeout(Some(2), Some(long)),
            std::time::Duration::from_secs(2)
        );
        // Operações longas do catálogo ficam bem acima de 60 s por padrão.
        let ctx = ExecContext {
            client: "claude-code".into(),
            capability: "images.pull".into(),
            operation_timeout: Some(long),
            ..ExecContext::default()
        };
        assert!(subprocess_timeout(&ctx) > std::time::Duration::from_secs(60));
    }

    #[test]
    fn subprocess_command_propagates_client_label_and_sets_env() {
        let ctx = ExecContext {
            client: "claude-code".into(),
            capability: "containers.list".into(),
            ..ExecContext::default()
        };
        let program = PathBuf::from("/bin/true");
        let argv = vec![
            "podstack".to_string(),
            "container".to_string(),
            "ls".to_string(),
        ];
        let cmd = subprocess_command(&program, &argv, &ctx);
        let envs: Vec<(String, String)> = cmd
            .as_std()
            .get_envs()
            .filter_map(|(k, v)| {
                Some((
                    k.to_string_lossy().into_owned(),
                    v?.to_string_lossy().into_owned(),
                ))
            })
            .collect();
        assert!(envs
            .iter()
            .any(|(k, v)| k == "PODSTACK_MCP_CLIENT" && v == "claude-code"));
    }

    #[test]
    fn empty_client_label_removes_inherited_env_in_subprocess_command() {
        use std::sync::Mutex;
        static ENV_MUTEX: Mutex<()> = Mutex::new(());
        let _guard = ENV_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let previous = std::env::var_os("PODSTACK_MCP_CLIENT");
        std::env::set_var("PODSTACK_MCP_CLIENT", "old-client");
        let program = PathBuf::from("/bin/true");
        let argv = vec![
            "podstack".to_string(),
            "container".to_string(),
            "ls".to_string(),
        ];
        for client in ["", "   "] {
            let ctx = ExecContext {
                client: client.to_string(),
                capability: "containers.list".into(),
                ..ExecContext::default()
            };
            let cmd = subprocess_command(&program, &argv, &ctx);
            assert!(
                cmd.as_std()
                    .get_envs()
                    .all(|(k, _)| k != "PODSTACK_MCP_CLIENT"),
                "cliente vazio '{client}' não pode herdar PODSTACK_MCP_CLIENT"
            );
        }
        // Cliente explícito sobrescreve o valor herdado.
        let ctx = ExecContext {
            client: "claude-code".into(),
            capability: "containers.list".into(),
            ..ExecContext::default()
        };
        let cmd = subprocess_command(&program, &argv, &ctx);
        assert!(cmd
            .as_std()
            .get_envs()
            .any(|(k, v)| k == "PODSTACK_MCP_CLIENT"
                && v == Some(std::ffi::OsStr::new("claude-code"))));
        match previous {
            Some(v) => std::env::set_var("PODSTACK_MCP_CLIENT", v),
            None => std::env::remove_var("PODSTACK_MCP_CLIENT"),
        }
    }

    #[test]
    fn client_label_normalizes_empty_and_whitespace() {
        assert_eq!(client_label(""), None);
        assert_eq!(client_label("  \t"), None);
        assert_eq!(client_label("  claude-code "), Some("claude-code"));
    }
}
