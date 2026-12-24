// SPDX-License-Identifier: GPL-3.0-or-later
//! Mensagens JSON-RPC 2.0 e contexto de chamada.

use crate::error::RpcError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Gera um `traceId` local razoavelmente único (timestamp + contador + pid),
/// sem dependência extra. Formato opaco; não é um UUID RFC.
pub fn new_trace_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:x}-{:x}-{:x}", ts, n, std::process::id())
}

/// Requisição JSON-RPC 2.0 (ou notificação quando `id` é `None`).
///
/// `_meta` é opcional e carrega `client`/`capability`/`traceId` (ou o
/// `clientInfo` do MCP) para política e auditoria.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcRequest {
    pub jsonrpc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
}

impl RpcRequest {
    pub fn new(id: Value, method: impl Into<String>, params: Value) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id: Some(id),
            method: method.into(),
            params,
            meta: None,
        }
    }

    pub fn notification(method: impl Into<String>, params: Value) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id: None,
            method: method.into(),
            params,
            meta: None,
        }
    }

    pub fn with_meta(mut self, meta: Value) -> Self {
        self.meta = Some(meta);
        self
    }

    /// Extrai o [`CallContext`] de `_meta` (com `trace_id` novo se ausente).
    pub fn context(&self) -> CallContext {
        CallContext::from_request(self)
    }
}

/// Resposta JSON-RPC 2.0 (`result` ou `error`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

impl RpcResponse {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Value, error: RpcError) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id,
            result: None,
            error: Some(error),
        }
    }

    /// Converte em `Result<Value, RpcError>`.
    pub fn into_result(self) -> Result<Value, RpcError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        Ok(self.result.unwrap_or(Value::Null))
    }
}

/// Contexto de chamada propagado pelo daemon aos serviços.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallContext {
    pub client: Option<String>,
    pub capability: Option<String>,
    /// Token cru do cliente de agente (socket `agent.sock`). Nunca logar.
    pub agent_token: Option<String>,
    pub trace_id: String,
}

impl Default for CallContext {
    fn default() -> Self {
        Self {
            client: None,
            capability: None,
            agent_token: None,
            trace_id: new_trace_id(),
        }
    }
}

impl CallContext {
    pub fn new(client: Option<String>) -> Self {
        Self {
            client,
            ..Self::default()
        }
    }

    /// Extrai campos de `_meta` de uma requisição.
    ///
    /// - `client`: `_meta.client` ou `_meta["io.modelcontextprotocol/clientInfo"].name`
    ///   ou `_meta.clientInfo.name`;
    /// - `capability`: `_meta.capability`;
    /// - `trace_id`: `_meta.traceId`, senão gerado.
    pub fn from_request(req: &RpcRequest) -> Self {
        let meta = req.meta.as_ref();
        let client = meta
            .and_then(|m| {
                m.get("client")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        m.get("io.modelcontextprotocol/clientInfo")
                            .and_then(|ci| ci.get("name"))
                            .and_then(Value::as_str)
                    })
                    .or_else(|| {
                        m.get("clientInfo")
                            .and_then(|ci| ci.get("name"))
                            .and_then(Value::as_str)
                    })
            })
            .map(str::to_owned);
        let capability = meta
            .and_then(|m| m.get("capability"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let trace_id = meta
            .and_then(|m| m.get("traceId"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(new_trace_id);
        Self {
            client,
            capability,
            agent_token: None,
            trace_id,
        }
    }
}
