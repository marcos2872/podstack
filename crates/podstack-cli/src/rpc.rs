// SPDX-License-Identifier: GPL-3.0-or-later
//! Sessão RPC do CLI (socket, `_meta`, retries e timeout).

use crate::context::resolve_socket;
use crate::errors::CliFailure;
use crate::globals::Globals;
use podstack_protocol::{codes, RpcClient, RpcError, API_VERSION};
use serde_json::{json, Value};
use std::fs;
use std::time::Duration;

pub struct RpcSession {
    globals: Globals,
    socket_override: Option<std::path::PathBuf>,
    client: Option<RpcClient>,
    meta: Value,
}

impl RpcSession {
    pub fn new(globals: Globals, trace_id: String) -> Self {
        let meta = build_meta(&trace_id);
        Self {
            globals,
            socket_override: None,
            client: None,
            meta,
        }
    }

    pub fn set_socket_override(
        &mut self,
        socket: Option<std::path::PathBuf>,
    ) -> Option<std::path::PathBuf> {
        let old = self.socket_override.take();
        self.socket_override = socket;
        self.client = None;
        old
    }

    async fn connect(&mut self) -> Result<(), CliFailure> {
        if self.client.is_some() {
            return Ok(());
        }
        let socket = match &self.socket_override {
            Some(socket) => socket.clone(),
            None => resolve_socket(&self.globals)?,
        };
        let mut client = RpcClient::connect(&socket).await?;
        if let Some(timeout) = self.globals.timeout {
            client = client.with_timeout(Some(timeout));
        }
        // Em `agent.sock`, a sessão é autenticada por conexão via `agent.hello`.
        // Sem token (ou em socket de controle sem o método), apenas seguimos.
        if let Some(token) = self
            .meta
            .get("agentToken")
            .and_then(Value::as_str)
            .map(str::to_owned)
        {
            let client_label = client_label();
            let outcome = client
                .call_with_meta(
                    "agent.hello",
                    json!({
                        "token": token,
                        "client": client_label,
                        "version": env!("CARGO_PKG_VERSION"),
                        "pid": std::process::id(),
                    }),
                    Some(self.meta.clone()),
                )
                .await;
            if let Err(err) = outcome {
                if err.code != codes::JSONRPC_METHOD_NOT_FOUND {
                    return Err(CliFailure::from_rpc(err));
                }
            }
        }
        self.client = Some(client);
        Ok(())
    }

    /// Chamada unária com retry (somente erros retryable; mutações exigem idempotency key).
    pub async fn call(
        &mut self,
        method: &str,
        params: Value,
        mutating: bool,
    ) -> Result<Value, CliFailure> {
        let max_attempts = if mutating && self.globals.idempotency_key.is_none() {
            1
        } else {
            1 + self.globals.retries
        };
        let mut attempt = 0u32;
        loop {
            self.connect().await?;
            let meta = self.meta.clone();
            let timeout = self
                .globals
                .timeout
                .or_else(|| podstack_protocol::operation_timeout(method, &params))
                .unwrap_or(podstack_protocol::client::DEFAULT_TIMEOUT);
            let client = self.client.as_mut().expect("cliente conectado");
            client.set_timeout(Some(timeout));
            let outcome = client
                .call_with_meta(method, params.clone(), Some(meta))
                .await;
            match outcome {
                Ok(value) => return Ok(value),
                Err(err) => {
                    let retryable = err.retryable();
                    let transport_broken = matches!(
                        err.code,
                        codes::PODSTACK_TIMEOUT
                            | codes::PODSTACK_DAEMON_UNAVAILABLE
                            | codes::JSONRPC_PARSE_ERROR
                            | codes::JSONRPC_INTERNAL_ERROR
                    );
                    if transport_broken {
                        self.client = None;
                    }
                    attempt += 1;
                    if retryable && attempt < max_attempts {
                        tokio::time::sleep(Duration::from_millis(25 * u64::from(attempt))).await;
                        continue;
                    }
                    return Err(CliFailure::from_rpc(err));
                }
            }
        }
    }

    /// Tenta métodos em ordem enquanto o daemon responder `METHOD_NOT_FOUND`.
    pub async fn call_fallback(
        &mut self,
        methods: &[&str],
        params: Value,
        mutating: bool,
    ) -> Result<Value, CliFailure> {
        let mut last: Option<CliFailure> = None;
        for method in methods {
            match self.call(method, params.clone(), mutating).await {
                Ok(value) => return Ok(value),
                Err(failure) if failure.err.code == codes::JSONRPC_METHOD_NOT_FOUND => {
                    last = Some(failure);
                    continue;
                }
                Err(failure) => return Err(failure),
            }
        }
        Err(last.unwrap_or_else(|| {
            CliFailure::from_rpc(RpcError::method_not_found(
                methods.first().copied().unwrap_or("unknown"),
            ))
        }))
    }

    /// Chamada de handshake `system.hello` para `context test`.
    pub async fn hello(&mut self) -> Result<Value, CliFailure> {
        self.call(
            "system.hello",
            json!({"client": client_label(), "version": env!("CARGO_PKG_VERSION"), "api": API_VERSION}),
            false,
        )
        .await
    }
}

/// Rótulo do cliente (`--client` do MCP chega via `PODSTACK_MCP_CLIENT`).
/// É apenas identidade de auditoria; autorização continua sendo o token.
fn client_label() -> String {
    std::env::var("PODSTACK_MCP_CLIENT")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty() && value.len() <= 128)
        .unwrap_or_else(|| "podstack-cli".to_string())
}

fn build_meta(trace_id: &str) -> Value {
    let label = client_label();
    let mut meta = json!({
        "client": label,
        "clientInfo": {
            "name": label,
            "version": env!("CARGO_PKG_VERSION"),
        },
        "traceId": trace_id,
    });
    if let Ok(capability) = std::env::var("PODSTACK_CAPABILITY") {
        let trimmed = capability.trim();
        if !trimmed.is_empty() {
            meta["capability"] = json!(trimmed);
        }
    }
    if let Some(token) = agent_token() {
        meta["agentToken"] = json!(token);
    }
    meta
}

pub(crate) fn agent_token() -> Option<String> {
    let mut token: Option<String> = None;
    if let Ok(path) = std::env::var("PODSTACK_AGENT_TOKEN_FILE") {
        if !path.trim().is_empty() {
            if let Ok(content) = fs::read_to_string(path.trim()) {
                let trimmed = content.trim();
                if !trimmed.is_empty() && trimmed.len() <= 8192 {
                    token = Some(trimmed.to_string());
                }
            }
        }
    }
    if token.is_none() {
        if let Ok(value) = std::env::var("PODSTACK_AGENT_TOKEN") {
            let trimmed = value.trim();
            if !trimmed.is_empty() && trimmed.len() <= 8192 {
                token = Some(trimmed.to_string());
            }
        }
    }
    token
}

/// Injeta `idempotencyKey` em mutações quando a flag foi fornecida.
pub fn with_idempotency(params: Value, key: Option<&str>) -> Value {
    let Some(key) = key else {
        return params;
    };
    let mut obj = match params {
        Value::Object(map) => map,
        other => {
            let mut map = serde_json::Map::new();
            map.insert("value".into(), other);
            map
        }
    };
    obj.entry("idempotencyKey".to_string())
        .or_insert_with(|| json!(key));
    Value::Object(obj)
}
