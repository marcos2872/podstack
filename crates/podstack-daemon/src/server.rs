// SPDX-License-Identifier: GPL-3.0-or-later
//! Servidor NDJSON sobre Unix sockets.

use crate::builtin::BuiltinService;
use crate::config::DaemonConfig;
use podstack_machines::MachinesService;
use podstack_podman::EngineService;
use podstack_protocol::{
    read_line_frame, write_frame, CallContext, RpcError, RpcRequest, RpcResponse, RpcService,
};
use serde_json::Value;
use std::future::Future;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use tokio::fs;
use tokio::io::BufReader;
use tokio::net::{UnixListener, UnixStream};

/// Erros fatais do daemon (bind, permissões, IO).
#[derive(Debug, Error)]
pub enum DaemonError {
    #[error("erro de E/S no daemon: {0}")]
    Io(#[from] std::io::Error),
}

/// Registro ordenado de serviços RPC.
#[derive(Default, Clone)]
pub struct ServiceSet {
    services: Vec<Arc<dyn RpcService>>,
}

impl std::fmt::Debug for ServiceSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServiceSet")
            .field("services", &self.services.len())
            .finish()
    }
}

impl ServiceSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, service: Arc<dyn RpcService>) -> &mut Self {
        self.services.push(service);
        self
    }

    /// Lista de métodos declarados (ordenada e sem duplicatas).
    pub fn methods(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .services
            .iter()
            .flat_map(|service| service.methods().iter().map(|m| (*m).to_string()))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Despacha para o primeiro serviço que aceitar o método.
    pub async fn dispatch(
        &self,
        method: &str,
        params: Value,
        ctx: &CallContext,
    ) -> Result<Value, RpcError> {
        for service in &self.services {
            if let Some(result) = service.handle(method, params.clone(), ctx).await {
                return result;
            }
        }
        Err(RpcError::method_not_found(method))
    }
}

/// Daemon configurado (ainda não fez bind).
pub struct Daemon {
    config: DaemonConfig,
    services: Arc<ServiceSet>,
}

impl Daemon {
    /// Monta o daemon com `BuiltinService`, `EngineService` e `MachinesService`.
    pub fn new(config: DaemonConfig) -> Self {
        let capabilities: Vec<String> = crate::builtin::METHODS
            .iter()
            .chain(podstack_podman::METHODS.iter())
            .chain(podstack_machines::METHODS.iter())
            .map(|method| (*method).to_string())
            .collect();
        let machines = match &config.machines_data_dir {
            Some(dir) => MachinesService::with_data_dir(dir.to_string_lossy().into_owned()),
            None => MachinesService::new(),
        };
        let mut services = ServiceSet::new();
        services.register(Arc::new(
            BuiltinService::new(config.engine_socket.clone()).with_capabilities(capabilities),
        ));
        services.register(Arc::new(EngineService::new(config.engine_socket.clone())));
        services.register(Arc::new(machines));
        Self {
            config,
            services: Arc::new(services),
        }
    }

    /// Monta o daemon com um [`ServiceSet`] explícito (testes/extensões).
    pub fn with_services(config: DaemonConfig, services: ServiceSet) -> Self {
        Self {
            config,
            services: Arc::new(services),
        }
    }

    pub fn config(&self) -> &DaemonConfig {
        &self.config
    }

    pub fn services(&self) -> &ServiceSet {
        &self.services
    }

    /// Faz bind dos sockets e atende conexões até `shutdown` resolver.
    ///
    /// Diretório pai `0700`, socket `0600`, `SO_PEERCRED` exige mesmo uid.
    pub async fn run_until<F>(&self, shutdown: F) -> Result<(), DaemonError>
    where
        F: Future<Output = ()>,
    {
        let control = bind_listener(&self.config.control_socket).await?;
        let agent = match &self.config.agent_socket {
            Some(path) => Some(bind_listener(path).await?),
            None => None,
        };
        tracing::info!(
            control = %self.config.control_socket.display(),
            agent = ?self.config.agent_socket.as_ref().map(|p| p.display().to_string()),
            "podstackd ouvindo"
        );

        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                _ = &mut shutdown => break,
                accepted = control.accept() => {
                    match accepted {
                        Ok((stream, _)) => {
                            spawn_connection(stream, Arc::clone(&self.services), false);
                        }
                        Err(err) => tracing::warn!(error = %err, "falha ao aceitar em control.sock"),
                    }
                }
                accepted = accept_optional(agent.as_ref()) => {
                    match accepted {
                        Ok(Some((stream, _))) => {
                            spawn_connection(stream, Arc::clone(&self.services), true);
                        }
                        Ok(None) => {}
                        Err(err) => tracing::warn!(error = %err, "falha ao aceitar em agent.sock"),
                    }
                }
            }
        }
        let _ = fs::remove_file(&self.config.control_socket).await;
        if let Some(path) = &self.config.agent_socket {
            let _ = fs::remove_file(path).await;
        }
        Ok(())
    }
}

/// Conveniência: monta e roda o daemon até `shutdown`.
pub async fn run_until<F>(config: DaemonConfig, shutdown: F) -> Result<(), DaemonError>
where
    F: Future<Output = ()>,
{
    Daemon::new(config).run_until(shutdown).await
}

async fn bind_listener(path: &Path) -> Result<UnixListener, DaemonError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).await?;
            fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700)).await?;
        }
    }
    if path.exists() {
        match fs::remove_file(path).await {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
    }
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).await?;
    Ok(listener)
}

async fn accept_optional(
    listener: Option<&UnixListener>,
) -> std::io::Result<Option<(UnixStream, tokio::net::unix::SocketAddr)>> {
    match listener {
        Some(listener) => listener.accept().await.map(Some),
        None => {
            let never: std::future::Pending<
                std::io::Result<Option<(UnixStream, tokio::net::unix::SocketAddr)>>,
            > = std::future::pending();
            never.await
        }
    }
}

fn spawn_connection(stream: UnixStream, services: Arc<ServiceSet>, is_agent: bool) {
    tokio::spawn(async move {
        if let Err(err) = handle_connection(stream, services, is_agent).await {
            tracing::debug!(error = %err, is_agent, "conexão encerrada com erro");
        }
    });
}

async fn handle_connection(
    stream: UnixStream,
    services: Arc<ServiceSet>,
    is_agent: bool,
) -> Result<(), RpcError> {
    // SO_PEERCRED: mesmo UID apenas (sem TCP/TLS).
    if let Ok(cred) = stream.peer_cred() {
        // SAFETY: getuid() não tem pré-condições.
        let self_uid = unsafe { libc::getuid() };
        if cred.uid() != self_uid {
            tracing::warn!(
                peer_uid = cred.uid(),
                self_uid,
                "peer com uid diferente rejeitado"
            );
            return Err(RpcError::permission_denied(
                "uid do cliente difere do daemon",
            ));
        }
        tracing::debug!(peer_pid = cred.pid(), is_agent, "conexão aceita");
    }

    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    loop {
        let line = match read_line_frame(&mut reader).await {
            Ok(None) => break,
            Ok(Some(line)) => line,
            Err(err) => {
                let response = RpcResponse::err(Value::Null, err.clone());
                let _ = write_frame(&mut write_half, &response).await;
                return Err(err);
            }
        };
        let request: RpcRequest = match serde_json::from_str(&line) {
            Ok(request) => request,
            Err(err) => {
                let response = RpcResponse::err(
                    Value::Null,
                    RpcError::parse_error(format!("JSON-RPC inválido: {err}")),
                );
                write_frame(&mut write_half, &response).await?;
                continue;
            }
        };
        let ctx = CallContext::from_request(&request);
        let is_notification = request.id.is_none();
        let id = request.id.clone().unwrap_or(Value::Null);
        let result = services
            .dispatch(&request.method, request.params.clone(), &ctx)
            .await;
        if is_notification {
            continue;
        }
        let response = match result {
            Ok(value) => RpcResponse::ok(id, value),
            Err(err) => RpcResponse::err(id, err),
        };
        write_frame(&mut write_half, &response).await?;
    }
    Ok(())
}

/// Espera (com timeout) o socket ficar pronto — usado em testes e bootstrap.
pub async fn wait_for_socket(path: &Path, timeout: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if UnixStream::connect(path).await.is_ok() {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Lista de paths auxiliares para testes.
pub fn default_socket_paths(paths: &podstack_core::Paths) -> (PathBuf, PathBuf) {
    (paths.control_socket.clone(), paths.agent_socket.clone())
}
