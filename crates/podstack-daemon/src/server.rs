// SPDX-License-Identifier: GPL-3.0-or-later
//! Servidor NDJSON sobre Unix sockets.

use crate::admin::{
    current_runtime, runtime_handle, AgentAdminService, OperationsService, RuntimeHandle,
};
use crate::agent::{
    args_hash, classify_method, evaluate_call, extract_target, is_agent_admin_method,
    settings_key_allowed, AgentRuntime, ClientIdentity,
};
use crate::builtin::BuiltinService;
use crate::config::DaemonConfig;
use crate::settings::SettingsService;
use podstack_core::policy::{ApprovalDecision, PolicyOutcome, RiskClass};
use podstack_core::redact::redact_json;
use podstack_machines::MachinesService;
use podstack_podman::EngineService;
use podstack_protocol::{
    read_line_frame, write_frame, write_frame_bytes, CallContext, RpcError, RpcRequest,
    RpcResponse, RpcService, MAX_FRAME_BYTES,
};
use serde_json::{json, Value};
use std::future::Future;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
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
    runtime: RuntimeHandle,
}

impl Daemon {
    /// Monta o daemon com `BuiltinService`, `EngineService`, `MachinesService`,
    /// `AgentAdminService` e `OperationsService`.
    pub fn new(config: DaemonConfig) -> Self {
        let runtime =
            runtime_handle(AgentRuntime::from_env().with_engine_mode(config.engine_mode.clone()));
        let mut capabilities: Vec<String> = crate::builtin::METHODS
            .iter()
            .chain(podstack_podman::METHODS.iter())
            .chain(podstack_machines::METHODS.iter())
            .chain(crate::admin::ADMIN_METHODS.iter())
            .chain(crate::admin::OPERATIONS_METHODS.iter())
            .chain(crate::settings::METHODS.iter())
            .map(|method| (*method).to_string())
            .collect();
        capabilities.push("agent.hello".to_string());
        let machines = match &config.machines_data_dir {
            Some(dir) => MachinesService::with_data_dir(dir.to_string_lossy().into_owned()),
            None => MachinesService::new(),
        };
        let mut services = ServiceSet::new();
        services.register(Arc::new(
            BuiltinService::new(config.engine_socket.clone())
                .with_engine_mode(config.engine_mode.clone())
                .with_runtime(Arc::clone(&runtime))
                .with_capabilities(capabilities),
        ));
        services.register(Arc::new(EngineService::new(config.engine_socket.clone())));
        services.register(Arc::new(machines));
        services.register(Arc::new(AgentAdminService::new(Arc::clone(&runtime))));
        services.register(Arc::new(OperationsService::new(Arc::clone(&runtime))));
        services.register(Arc::new(SettingsService::new(Arc::clone(&runtime))));
        Self {
            config,
            services: Arc::new(services),
            runtime,
        }
    }

    /// Monta o daemon com um [`ServiceSet`] explícito (testes/extensões),
    /// acrescentando os serviços administrativos, de operações e settings.
    pub fn with_services(config: DaemonConfig, mut services: ServiceSet) -> Self {
        let runtime =
            runtime_handle(AgentRuntime::from_env().with_engine_mode(config.engine_mode.clone()));
        services.register(Arc::new(AgentAdminService::new(Arc::clone(&runtime))));
        services.register(Arc::new(OperationsService::new(Arc::clone(&runtime))));
        services.register(Arc::new(SettingsService::new(Arc::clone(&runtime))));
        Self {
            config,
            services: Arc::new(services),
            runtime,
        }
    }

    /// Substitui o runtime de agente (paths/tokens/auditoria em testes).
    pub fn with_agent_runtime(self, runtime: AgentRuntime) -> Self {
        let runtime = runtime.with_engine_mode_if_unset(self.config.engine_mode.clone());
        if let Ok(mut guard) = self.runtime.write() {
            *guard = Arc::new(runtime);
        }
        self
    }

    /// Runtime de agente ativo.
    pub fn agent_runtime(&self) -> Arc<AgentRuntime> {
        current_runtime(&self.runtime)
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
                            spawn_connection(
                                stream,
                                Arc::clone(&self.services),
                                false,
                                Arc::clone(&self.runtime),
                            );
                        }
                        Err(err) => tracing::warn!(error = %err, "falha ao aceitar em control.sock"),
                    }
                }
                accepted = accept_optional(agent.as_ref()) => {
                    match accepted {
                        Ok(Some((stream, _))) => {
                            spawn_connection(
                                stream,
                                Arc::clone(&self.services),
                                true,
                                Arc::clone(&self.runtime),
                            );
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

fn spawn_connection(
    stream: UnixStream,
    services: Arc<ServiceSet>,
    is_agent: bool,
    runtime: RuntimeHandle,
) {
    tokio::spawn(async move {
        if let Err(err) = handle_connection(stream, services, is_agent, runtime).await {
            tracing::debug!(error = %err, is_agent, "conexão encerrada com erro");
        }
    });
}

async fn handle_connection(
    stream: UnixStream,
    services: Arc<ServiceSet>,
    is_agent: bool,
    runtime: RuntimeHandle,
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
    let mut agent_session: Option<ClientIdentity> = None;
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
        let is_notification = request.id.is_none();
        let id = request.id.clone().unwrap_or(Value::Null);
        let result = if is_agent {
            handle_agent_request(&services, &runtime, &mut agent_session, &request).await
        } else {
            let ctx = CallContext::from_request(&request);
            dispatch_with_operations(
                &services,
                &runtime,
                &request.method,
                request.params.clone(),
                &ctx,
            )
            .await
        };
        if is_notification {
            continue;
        }
        let response = match result {
            Ok(value) => RpcResponse::ok(id, value),
            Err(err) => RpcResponse::err(id, err),
        };
        write_response_bounded(&mut write_half, &response).await?;
    }
    Ok(())
}

struct BoundedJsonWriter {
    buf: Vec<u8>,
    limit: usize,
}

impl std::io::Write for BoundedJsonWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.buf.len().saturating_add(data.len()) > self.limit {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "limite do frame excedido",
            ));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Serializa um valor limitando a alocação ao teto do frame: aborta assim que
/// o próximo write ultrapassaria `limit` (não materializa payloads gigantes).
fn serialize_bounded<T: serde::Serialize>(value: &T, limit: usize) -> Option<Vec<u8>> {
    let mut writer = BoundedJsonWriter {
        buf: Vec::new(),
        limit,
    };
    serde_json::to_writer(&mut writer, value).ok()?;
    Some(writer.buf)
}

/// Grava a resposta serializando uma única vez; se exceder o frame NDJSON,
/// envia um erro compacto em vez de fechar a conexão sem resposta.
async fn write_response_bounded(
    writer: &mut tokio::net::unix::OwnedWriteHalf,
    response: &RpcResponse,
) -> Result<(), RpcError> {
    if let Some(bytes) = serialize_bounded(response, MAX_FRAME_BYTES) {
        return write_frame_bytes(writer, bytes).await;
    }
    let fallback = RpcResponse::err(
        response.id.clone(),
        RpcError::with_data(
            podstack_protocol::codes::JSONRPC_INTERNAL_ERROR,
            format!("Resposta excede o limite de {MAX_FRAME_BYTES} bytes do protocolo NDJSON."),
            json!({
                "code": "PODSTACK_RESPONSE_TOO_LARGE",
                "truncated": true,
                "maxFrameBytes": MAX_FRAME_BYTES,
                "retryable": false,
                "remediation": "Reduza maxLines/tail ou use filtros para limitar a resposta.",
            }),
        ),
    );
    let bytes = serialize_bounded(&fallback, MAX_FRAME_BYTES)
        .ok_or_else(|| RpcError::internal("resposta de fallback excedeu o limite"))?;
    write_frame_bytes(writer, bytes).await
}

async fn handle_agent_request(
    services: &ServiceSet,
    runtime_handle: &RuntimeHandle,
    session: &mut Option<ClientIdentity>,
    request: &RpcRequest,
) -> Result<Value, RpcError> {
    let runtime = current_runtime(runtime_handle);
    let method = request.method.as_str();
    let params = request.params.clone();
    let meta = request.meta.clone().unwrap_or(Value::Null);

    if method == "agent.hello" {
        let token = params
            .get("token")
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::permission_denied("token de cliente ausente"))?;
        let canonical = runtime
            .authenticate(token)
            .ok_or_else(|| RpcError::permission_denied("token de cliente inválido"))?;
        let token_fingerprint = AgentRuntime::token_fingerprint(token);
        let name = params
            .get("client")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(&canonical)
            .to_string();
        let version = params
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let pid = params.get("pid").and_then(Value::as_u64);
        let identity = ClientIdentity {
            id: canonical.clone(),
            name,
            version,
            pid,
            token_fingerprint,
        };
        *session = Some(identity.clone());
        runtime.append_audit(json!({
            "client": {
                "id": identity.id,
                "name": identity.name,
                "version": identity.version,
                "pid": identity.pid,
            },
            "tool": "agent.hello",
            "capability": "internal",
            "method": "agent.hello",
            "risk": 0,
            "args": redact_json(&params),
            "target": canonical,
            "decision": "auto-allow",
            "approvalId": Value::Null,
            "result": {"status": "ok"},
            "durationMs": 0,
            "traceId": CallContext::from_request(request).trace_id,
            "protocolVersion": meta
                .get("io.modelcontextprotocol/protocolVersion")
                .or_else(|| meta.get("protocolVersion"))
                .and_then(Value::as_str),
        }));
        let policy = runtime.policy_json();
        return Ok(json!({
            "clientId": identity.id,
            "client": {
                "id": identity.id,
                "name": identity.name,
                "version": identity.version,
                "pid": identity.pid,
            },
            "policy": policy,
            "profile": policy.get("mode").cloned().unwrap_or(json!("trusted")),
            "capabilitiesDigest": podstack_core::capabilities::catalog_digest(),
            "expiresAt": Value::Null,
        }));
    }

    let Some(identity) = session.clone() else {
        return Err(RpcError::with_data(
            podstack_protocol::codes::PODSTACK_PERMISSION_DENIED,
            "conexão de agente exige agent.hello com token válido",
            json!({"remediation": "instale o cliente com `podstack agent install --client <id>`"}),
        ));
    };
    if !runtime.token_matches(&identity.id, &identity.token_fingerprint) {
        *session = None;
        return Err(RpcError::with_data(
            podstack_protocol::codes::PODSTACK_PERMISSION_DENIED,
            "sessão de agente revogada; refaça agent.hello com um token válido",
            json!({"remediation": "reinstale o cliente com `podstack agent install --client <id>`"}),
        ));
    }

    let started = Instant::now();
    let trace_id = CallContext::from_request(request).trace_id;
    let protocol_version = meta
        .get("io.modelcontextprotocol/protocolVersion")
        .or_else(|| meta.get("protocolVersion"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let target = extract_target(&params);
    let redacted_args = redact_json(&params);

    let audit = |runtime: &AgentRuntime,
                 method: &str,
                 capability: &str,
                 tool: &str,
                 risk: RiskClass,
                 decision: &str,
                 approval_id: Option<&str>,
                 result: Value,
                 duration_ms: u64| {
        runtime.append_audit(json!({
            "client": {
                "id": identity.id,
                "name": identity.name,
                "version": identity.version,
                "pid": identity.pid,
            },
            "tool": tool,
            "capability": capability,
            "method": method,
            "risk": risk as u8,
            "args": redacted_args,
            "target": target,
            "decision": decision,
            "approvalId": approval_id,
            "result": result,
            "durationMs": duration_ms,
            "traceId": trace_id,
            "protocolVersion": protocol_version,
        }));
    };

    let rate_limit = runtime
        .settings()
        .u64_value("agent.rateLimitPerMinute")
        .unwrap_or(60);
    if let Err(err) = runtime.check_rate_limit(&identity.id, rate_limit) {
        audit(
            &runtime,
            method,
            method,
            method,
            RiskClass::Read,
            "denied-rate-limit",
            None,
            json!({"status": "error", "code": "PODSTACK_RATE_LIMITED"}),
            started.elapsed().as_millis() as u64,
        );
        return Err(err);
    }

    if is_agent_admin_method(method) {
        audit(
            &runtime,
            method,
            method,
            method,
            RiskClass::Privileged,
            "denied-policy",
            None,
            json!({"status": "error", "code": "PODSTACK_PERMISSION_DENIED"}),
            started.elapsed().as_millis() as u64,
        );
        return Err(RpcError::with_data(
            podstack_protocol::codes::PODSTACK_PERMISSION_DENIED,
            format!("método '{method}' não é exposto a agentes"),
            json!({"remediation": "use a CLI/UI humana (control.sock) para aprovar ou auditar"}),
        ));
    }

    let Some((risk, capability_id, tool)) = classify_method(method) else {
        audit(
            &runtime,
            method,
            method,
            method,
            RiskClass::Privileged,
            "denied-policy",
            None,
            json!({"status": "error", "code": "PODSTACK_PERMISSION_DENIED"}),
            started.elapsed().as_millis() as u64,
        );
        return Err(RpcError::with_data(
            podstack_protocol::codes::PODSTACK_PERMISSION_DENIED,
            format!("método '{method}' fora do catálogo de agentes"),
            json!({"remediation": "consulte `podstack capabilities --json`"}),
        ));
    };

    if method == "settings.set" {
        let key = params.get("key").and_then(Value::as_str).unwrap_or("");
        if !settings_key_allowed(key) {
            audit(
                &runtime,
                method,
                capability_id,
                tool,
                risk,
                "denied-policy",
                None,
                json!({"status": "error", "code": "PODSTACK_PERMISSION_DENIED"}),
                started.elapsed().as_millis() as u64,
            );
            return Err(RpcError::with_data(
                podstack_protocol::codes::PODSTACK_PERMISSION_DENIED,
                format!("chave '{key}' não pode ser alterada por agentes"),
                json!({"remediation": "use a UI/CLI humana em Configurações"}),
            ));
        }
    }

    // Feature gates `agent.exec.enabled`/`agent.files.enabled` usam o id canônico.
    let settings = runtime.settings();
    if let Err(err) = crate::agent::validate_local_paths(&settings, method, &params) {
        audit(
            &runtime,
            method,
            capability_id,
            tool,
            risk,
            "denied-policy",
            None,
            json!({"status": "error", "code": err.error_code(), "message": err.message}),
            started.elapsed().as_millis() as u64,
        );
        return Err(err);
    }
    let policy = runtime.policy_config(&settings);
    let outcome = evaluate_call(&policy, risk, capability_id);

    let mut decision_label = "auto-allow";
    let mut approval_id: Option<String> = None;

    match outcome {
        PolicyOutcome::Allow => {}
        PolicyOutcome::Deny => {
            audit(
                &runtime,
                method,
                capability_id,
                tool,
                risk,
                "denied-policy",
                None,
                json!({"status": "error", "code": "PODSTACK_PERMISSION_DENIED"}),
                started.elapsed().as_millis() as u64,
            );
            return Err(RpcError::with_data(
                podstack_protocol::codes::PODSTACK_PERMISSION_DENIED,
                format!(
                    "política de agente negou '{capability_id}' (classe {})",
                    risk as u8
                ),
                json!({
                    "capability": capability_id,
                    "risk": risk as u8,
                    "goal": "policy",
                    "remediation": "ajuste a política em Configurações › Agentes & MCP ou use a CLI humana"
                }),
            ));
        }
        PolicyOutcome::RequireApproval => {
            let hash = args_hash(&params);
            if let Some(session_approval) =
                runtime.has_session_approval(&identity.id, capability_id, &hash)
            {
                decision_label = "approved-session";
                approval_id = Some(session_approval);
            } else {
                let target_text = if target.is_null() {
                    "?".to_string()
                } else {
                    target.to_string()
                };
                let summary = format!("{tool} ({capability_id}) em {target_text}");
                let wait = runtime.request_approval(
                    &identity,
                    capability_id,
                    tool,
                    risk,
                    &params,
                    summary,
                );
                let wait_id = wait.id().to_string();
                let timeout = runtime.approval_timeout();
                match wait.wait(timeout).await {
                    None => {
                        runtime.cancel_pending(&wait_id);
                        audit(
                            &runtime,
                            method,
                            capability_id,
                            tool,
                            risk,
                            "timeout",
                            Some(&wait_id),
                            json!({"status": "error", "code": "PODSTACK_CONSENT_REQUIRED"}),
                            started.elapsed().as_millis() as u64,
                        );
                        return Err(RpcError::with_data(
                            podstack_protocol::codes::PODSTACK_CONSENT_REQUIRED,
                            format!("tempo esgotado aguardando aprovação para '{tool}'"),
                            json!({
                                "approvalId": wait_id,
                                "remediation": "peça ao usuário para aprovar no app PodStack (ou `podstack agent approvals approve <id>`)"
                            }),
                        ));
                    }
                    Some(decision) => {
                        if !decision.is_allow() {
                            audit(
                                &runtime,
                                method,
                                capability_id,
                                tool,
                                risk,
                                "denied-user",
                                Some(&wait_id),
                                json!({"status": "error", "code": "PODSTACK_CONSENT_REQUIRED"}),
                                started.elapsed().as_millis() as u64,
                            );
                            return Err(RpcError::with_data(
                                podstack_protocol::codes::PODSTACK_CONSENT_REQUIRED,
                                format!("usuário negou aprovação para '{tool}'"),
                                json!({
                                    "approvalId": wait_id,
                                    "remediation": "não repita a ação sem novo pedido explícito ao usuário"
                                }),
                            ));
                        }
                        approval_id = Some(wait_id.clone());
                        decision_label = match decision {
                            ApprovalDecision::AllowSession if risk <= RiskClass::Destructive => {
                                "approved-session"
                            }
                            _ => "approved-once",
                        };
                    }
                }
            }
        }
    }

    if !runtime.token_matches(&identity.id, &identity.token_fingerprint) {
        *session = None;
        let duration_ms = started.elapsed().as_millis() as u64;
        audit(
            &runtime,
            method,
            capability_id,
            tool,
            risk,
            "denied-policy",
            approval_id.as_deref(),
            json!({"status": "error", "code": "PODSTACK_PERMISSION_DENIED"}),
            duration_ms,
        );
        return Err(RpcError::with_data(
            podstack_protocol::codes::PODSTACK_PERMISSION_DENIED,
            "sessão de agente revogada; refaça agent.hello com um token válido",
            json!({"remediation": "reinstale o cliente com `podstack agent install --client <id>`"}),
        ));
    }

    let mut ctx = CallContext::from_request(request);
    // Identidade autenticada isola o cache de idempotência por cliente.
    ctx.client = Some(identity.id.clone());
    let call_timeout = runtime.call_timeout();
    // Operações longas síncronas (pull/push/build/compose/export/import) têm
    // timeout próprio no handler; não aplicar o `callTimeoutSeconds` curto do
    // agente para não cancelar o trabalho no meio.
    let effective_timeout = podstack_protocol::operation_timeout(method, &params)
        .map(|long| long.max(call_timeout) + Duration::from_secs(60))
        .unwrap_or(call_timeout);
    let result = match tokio::time::timeout(
        effective_timeout,
        dispatch_with_operations(services, runtime_handle, method, params, &ctx),
    )
    .await
    {
        Ok(result) => result,
        Err(_) => Err(RpcError::with_data(
            podstack_protocol::codes::PODSTACK_TIMEOUT,
            format!(
                "Chamada '{method}' excedeu o timeout de {}s.",
                effective_timeout.as_secs().max(1)
            ),
            json!({
                "retryable": true,
                "timeoutSeconds": effective_timeout.as_secs(),
                "remediation": "Aumente agent.callTimeoutSeconds ou use operações longas/assíncronas.",
            }),
        )),
    };
    let duration_ms = started.elapsed().as_millis() as u64;
    let result_field = match &result {
        // `bytes` é opcional no contrato; omitir evita serializar a resposta
        // inteira só para medir tamanho antes do envio único.
        Ok(_) => json!({"status": "ok"}),
        Err(err) => json!({
            "status": "error",
            "code": err.error_code(),
            "message": err.message,
        }),
    };
    audit(
        &runtime,
        method,
        capability_id,
        tool,
        risk,
        decision_label,
        approval_id.as_deref(),
        result_field,
        duration_ms,
    );
    result
}

/// Despacha e registra/acompanha operações duráveis de jobs de máquina.
pub(crate) async fn dispatch_with_operations(
    services: &ServiceSet,
    runtime_handle: &RuntimeHandle,
    method: &str,
    params: Value,
    ctx: &CallContext,
) -> Result<Value, RpcError> {
    let runtime = current_runtime(runtime_handle);
    let client_scope = ctx.client.as_deref().unwrap_or("control");
    let cache_key = params
        .get("idempotencyKey")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(|key| format!("{method}:{client_scope}:{key}"));
    let fingerprint = if cache_key.is_some() {
        let mut params_for_hash = params.clone();
        if let Some(object) = params_for_hash.as_object_mut() {
            object.remove("idempotencyKey");
        }
        args_hash(&params_for_hash)
    } else {
        String::new()
    };
    let mut reservation = None;
    if let Some(key) = &cache_key {
        loop {
            match runtime.idempotency_reserve(key, &fingerprint)? {
                crate::agent::IdempotencyReservation::Cached(value) => return Ok(value),
                crate::agent::IdempotencyReservation::Acquired => {
                    reservation = Some(IdempotencyGuard {
                        runtime: Arc::clone(&runtime),
                        key: key.clone(),
                        active: true,
                    });
                    break;
                }
                crate::agent::IdempotencyReservation::Wait(mut receiver) => {
                    let _ = receiver.changed().await;
                }
            }
        }
    }
    let result = services.dispatch(method, params, ctx).await?;
    if let Some(key) = &cache_key {
        runtime.idempotency_complete(key, &result);
    }
    if let Some(guard) = reservation.as_mut() {
        guard.active = false;
    }
    maybe_track_operation(services, runtime_handle, method, &result);
    Ok(result)
}

/// Garante que uma reserva de idempotência seja liberada em erro/cancelamento.
struct IdempotencyGuard {
    runtime: Arc<AgentRuntime>,
    key: String,
    active: bool,
}

impl Drop for IdempotencyGuard {
    fn drop(&mut self) {
        if self.active {
            self.runtime.idempotency_release(&self.key);
        }
    }
}

fn maybe_track_operation(
    services: &ServiceSet,
    runtime_handle: &RuntimeHandle,
    method: &str,
    result: &Value,
) {
    let Some(obj) = result.as_object() else {
        return;
    };
    let Some(job_id) = obj.get("jobId").and_then(Value::as_str) else {
        return;
    };
    let Some(operation_id) = obj.get("operationId").and_then(Value::as_str) else {
        return;
    };
    if !method.starts_with("machines.") {
        return;
    }
    let runtime = current_runtime(runtime_handle);
    if runtime.ops_peek(operation_id).is_some() {
        return;
    }
    let capability = podstack_core::capabilities::by_rpc(method)
        .map(|cap| cap.id)
        .unwrap_or(method)
        .to_string();
    let initial_state = match obj.get("status").and_then(Value::as_str) {
        Some("running") => podstack_core::operations::OperationState::Running,
        _ => podstack_core::operations::OperationState::Queued,
    };
    let _ = runtime.ops_register(operation_id, &capability, initial_state);
    let services = services_clone_for_task(services);
    let runtime_handle = Arc::clone(runtime_handle);
    let operation_id = operation_id.to_string();
    let job_id = job_id.to_string();
    tokio::spawn(async move {
        let ctx = CallContext::default();
        let mut cancel_sent = false;
        let mut last_progress_key = String::new();
        loop {
            let runtime = current_runtime(&runtime_handle);
            let store_state = runtime
                .ops_peek(&operation_id)
                .and_then(|op| op.get("state").and_then(Value::as_str).map(str::to_owned));
            let cancel_requested = store_state.as_deref() == Some("cancelled");
            if cancel_requested && !cancel_sent {
                cancel_sent = true;
                let _ = services
                    .dispatch("machines.cancel", json!({"jobId": job_id}), &ctx)
                    .await;
            }
            let job = services
                .dispatch("machines.get", json!({"id": job_id}), &ctx)
                .await;
            let Ok(job) = job else {
                let _ = runtime.ops_update(
                    &operation_id,
                    podstack_core::operations::OperationState::Failed,
                    None,
                    None,
                    Some(json!({"code": "PODSTACK_NOT_FOUND", "message": "job não encontrado"})),
                );
                break;
            };
            let status = job
                .get("status")
                .or_else(|| job.get("state"))
                .and_then(Value::as_str)
                .unwrap_or("running");
            let progress = json!({
                "stage": job.get("stage").cloned().unwrap_or(Value::Null),
                "percent": job.get("progress").cloned().unwrap_or(Value::Null),
            });
            if matches!(status, "queued" | "running") {
                if cancel_requested {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
                let progress_key = format!("{status}:{progress}");
                if progress_key != last_progress_key {
                    let state = if status == "queued" {
                        podstack_core::operations::OperationState::Queued
                    } else {
                        podstack_core::operations::OperationState::Running
                    };
                    let _ = runtime.ops_update(&operation_id, state, Some(progress), None, None);
                    last_progress_key = progress_key;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
            match status {
                "succeeded" => {
                    let result = job
                        .get("result")
                        .cloned()
                        .or_else(|| job.get("machine").cloned())
                        .unwrap_or(Value::Null);
                    let _ = runtime.ops_update(
                        &operation_id,
                        podstack_core::operations::OperationState::Succeeded,
                        Some(json!({"percent": 100})),
                        Some(result),
                        None,
                    );
                    break;
                }
                "failed" => {
                    let error = job.get("error").cloned().unwrap_or_else(
                        || json!({"code": "PODSTACK_INTERNAL", "message": "job falhou"}),
                    );
                    let _ = runtime.ops_update(
                        &operation_id,
                        podstack_core::operations::OperationState::Failed,
                        Some(progress),
                        None,
                        Some(error),
                    );
                    break;
                }
                "cancelled" => {
                    let _ = runtime.ops_update(
                        &operation_id,
                        podstack_core::operations::OperationState::Cancelled,
                        Some(progress),
                        None,
                        None,
                    );
                    break;
                }
                _ => {
                    let _ = runtime.ops_update(
                        &operation_id,
                        podstack_core::operations::OperationState::Running,
                        Some(progress),
                        None,
                        None,
                    );
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
}

fn services_clone_for_task(services: &ServiceSet) -> Arc<ServiceSet> {
    // ServiceSet é Clone com Arc internos nos serviços; recriamos um handle barato.
    Arc::new(services.clone())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialize_bounded_accepts_exact_limit_and_stops_before_exceeding() {
        let limit = 64;
        let exact = json!("a".repeat(limit - 2));
        let bytes = serialize_bounded(&exact, limit).expect("no limite cabe");
        assert_eq!(bytes.len(), limit);
        let over = json!("a".repeat(limit - 1));
        assert!(
            serialize_bounded(&over, limit).is_none(),
            "um byte acima do limite deve abortar a serialização"
        );
    }
}
