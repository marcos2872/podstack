// SPDX-License-Identifier: GPL-3.0-or-later
//! Códigos de erro estáveis e o tipo [`RpcError`].
//!
//! Há duas formas complementares de identificar um erro:
//! - **numérica** (`codes::*`, `i32`), usada no campo `error.code` do JSON-RPC;
//! - **simbólica** (`PODSTACK_*`, `&str`), usada no envelope CLI/agente
//!   (`{"error":{"code":"PODSTACK_NOT_FOUND",...}}`).
//!
//! Use [`RpcError::error_code`] para converter a numérica na simbólica.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Códigos numéricos do JSON-RPC 2.0 e do PodStack.
pub mod codes {
    // JSON-RPC 2.0 padrão
    pub const JSONRPC_PARSE_ERROR: i32 = -32700;
    pub const JSONRPC_INVALID_REQUEST: i32 = -32600;
    pub const JSONRPC_METHOD_NOT_FOUND: i32 = -32601;
    pub const JSONRPC_INVALID_PARAMS: i32 = -32602;
    pub const JSONRPC_INTERNAL_ERROR: i32 = -32603;

    // Extensões PodStack (faixa -32000..-32099)
    pub const PODSTACK_DAEMON_UNAVAILABLE: i32 = -32000;
    pub const PODSTACK_ENGINE_UNAVAILABLE: i32 = -32001;
    pub const PODSTACK_NOT_FOUND: i32 = -32002;
    pub const PODSTACK_CONFLICT: i32 = -32003;
    pub const PODSTACK_PERMISSION_DENIED: i32 = -32004;
    pub const PODSTACK_TIMEOUT: i32 = -32005;
    pub const PODSTACK_CANCELLED: i32 = -32006;
    pub const PODSTACK_VALIDATION: i32 = -32007;
    pub const PODSTACK_API_MISMATCH: i32 = -32008;
    pub const PODSTACK_HELPER_REQUIRED: i32 = -32009;
    pub const PODSTACK_UNSUPPORTED: i32 = -32010;
    pub const PODSTACK_CONSENT_REQUIRED: i32 = -32011;
    pub const PODSTACK_NOT_IMPLEMENTED: i32 = -32012;

    // Aliases nominais pedidos pelo contrato do porte.
    pub const PODSTACK_INVALID_PARAMS: i32 = JSONRPC_INVALID_PARAMS;
    pub const PODSTACK_INTERNAL: i32 = JSONRPC_INTERNAL_ERROR;
}

/// Nomes simbólicos usados no envelope CLI/agente.
pub const PODSTACK_PARSE_ERROR: &str = "PODSTACK_PARSE_ERROR";
pub const PODSTACK_INVALID_REQUEST: &str = "PODSTACK_INVALID_REQUEST";
pub const PODSTACK_METHOD_NOT_FOUND: &str = "PODSTACK_METHOD_NOT_FOUND";
pub const PODSTACK_INVALID_PARAMS: &str = "PODSTACK_INVALID_PARAMS";
pub const PODSTACK_INTERNAL: &str = "PODSTACK_INTERNAL";
pub const PODSTACK_DAEMON_UNAVAILABLE: &str = "PODSTACK_DAEMON_UNAVAILABLE";
pub const PODSTACK_ENGINE_UNAVAILABLE: &str = "PODSTACK_ENGINE_UNAVAILABLE";
pub const PODSTACK_NOT_FOUND: &str = "PODSTACK_NOT_FOUND";
pub const PODSTACK_CONFLICT: &str = "PODSTACK_CONFLICT";
pub const PODSTACK_PERMISSION_DENIED: &str = "PODSTACK_PERMISSION_DENIED";
pub const PODSTACK_TIMEOUT: &str = "PODSTACK_TIMEOUT";
pub const PODSTACK_CANCELLED: &str = "PODSTACK_CANCELLED";
pub const PODSTACK_VALIDATION: &str = "PODSTACK_VALIDATION";
pub const PODSTACK_CONSENT_REQUIRED: &str = "PODSTACK_CONSENT_REQUIRED";
pub const PODSTACK_NOT_IMPLEMENTED: &str = "PODSTACK_NOT_IMPLEMENTED";

/// Converte um código numérico no nome simbólico estável.
pub fn code_name(code: i32) -> &'static str {
    match code {
        codes::JSONRPC_PARSE_ERROR => PODSTACK_PARSE_ERROR,
        codes::JSONRPC_INVALID_REQUEST => PODSTACK_INVALID_REQUEST,
        codes::JSONRPC_METHOD_NOT_FOUND => PODSTACK_METHOD_NOT_FOUND,
        codes::JSONRPC_INVALID_PARAMS => PODSTACK_INVALID_PARAMS,
        codes::JSONRPC_INTERNAL_ERROR => PODSTACK_INTERNAL,
        codes::PODSTACK_DAEMON_UNAVAILABLE => PODSTACK_DAEMON_UNAVAILABLE,
        codes::PODSTACK_ENGINE_UNAVAILABLE => PODSTACK_ENGINE_UNAVAILABLE,
        codes::PODSTACK_NOT_FOUND => PODSTACK_NOT_FOUND,
        codes::PODSTACK_CONFLICT => PODSTACK_CONFLICT,
        codes::PODSTACK_PERMISSION_DENIED | codes::PODSTACK_HELPER_REQUIRED => {
            PODSTACK_PERMISSION_DENIED
        }
        codes::PODSTACK_TIMEOUT => PODSTACK_TIMEOUT,
        codes::PODSTACK_CANCELLED => PODSTACK_CANCELLED,
        codes::PODSTACK_VALIDATION => PODSTACK_VALIDATION,
        codes::PODSTACK_CONSENT_REQUIRED => PODSTACK_CONSENT_REQUIRED,
        codes::PODSTACK_NOT_IMPLEMENTED | codes::PODSTACK_UNSUPPORTED => PODSTACK_NOT_IMPLEMENTED,
        _ => PODSTACK_INTERNAL,
    }
}

/// Erro JSON-RPC com código numérico, mensagem e dados opcionais.
///
/// `data` costuma carregar `{detail, remediation, retryable, traceId, hint}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

impl RpcError {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn with_data(code: i32, message: impl Into<String>, data: serde_json::Value) -> Self {
        Self {
            code,
            message: message.into(),
            data: Some(data),
        }
    }

    pub fn parse_error(message: impl Into<String>) -> Self {
        Self::new(codes::JSONRPC_PARSE_ERROR, message)
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(codes::JSONRPC_INVALID_REQUEST, message)
    }

    pub fn method_not_found(method: &str) -> Self {
        Self::new(
            codes::JSONRPC_METHOD_NOT_FOUND,
            format!("Método '{method}' não encontrado."),
        )
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(codes::JSONRPC_INVALID_PARAMS, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(codes::JSONRPC_INTERNAL_ERROR, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(codes::PODSTACK_NOT_FOUND, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(codes::PODSTACK_CONFLICT, message)
    }

    pub fn permission_denied(message: impl Into<String>) -> Self {
        Self::new(codes::PODSTACK_PERMISSION_DENIED, message)
    }

    pub fn consent_required(message: impl Into<String>) -> Self {
        Self::new(codes::PODSTACK_CONSENT_REQUIRED, message)
    }

    pub fn engine_unavailable(message: impl Into<String>) -> Self {
        Self::new(codes::PODSTACK_ENGINE_UNAVAILABLE, message)
    }

    pub fn daemon_unavailable(message: impl Into<String>) -> Self {
        Self::new(codes::PODSTACK_DAEMON_UNAVAILABLE, message)
    }

    pub fn timeout(message: impl Into<String>) -> Self {
        Self::new(codes::PODSTACK_TIMEOUT, message)
    }

    pub fn cancelled(message: impl Into<String>) -> Self {
        Self::new(codes::PODSTACK_CANCELLED, message)
    }

    pub fn not_implemented(method: &str) -> Self {
        Self::new(
            codes::PODSTACK_NOT_IMPLEMENTED,
            format!("Método '{method}' ainda não implementado."),
        )
    }

    /// Nome simbólico estável (ex.: `PODSTACK_NOT_FOUND`).
    pub fn error_code(&self) -> &'static str {
        code_name(self.code)
    }

    /// `true` se a operação pode ser repetida com segurança.
    pub fn retryable(&self) -> bool {
        if let Some(value) = self
            .data
            .as_ref()
            .and_then(|data| data.get("retryable"))
            .and_then(|v| v.as_bool())
        {
            return value;
        }
        matches!(
            self.code,
            codes::PODSTACK_TIMEOUT
                | codes::PODSTACK_DAEMON_UNAVAILABLE
                | codes::PODSTACK_ENGINE_UNAVAILABLE
        )
    }

    /// `traceId` embutido em `data`, se presente.
    pub fn trace_id(&self) -> Option<&str> {
        self.data
            .as_ref()
            .and_then(|data| data.get("traceId"))
            .and_then(|v| v.as_str())
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({}): {}", self.error_code(), self.code, self.message)
    }
}

impl std::error::Error for RpcError {}

/// Exit code CLI (0–9) para um código numérico de erro.
pub fn exit_code_for_code(code: i32) -> i32 {
    match code {
        0 => 0,
        codes::JSONRPC_PARSE_ERROR
        | codes::JSONRPC_INVALID_REQUEST
        | codes::JSONRPC_INVALID_PARAMS
        | codes::PODSTACK_VALIDATION => 2,
        codes::PODSTACK_NOT_FOUND => 4,
        codes::PODSTACK_CONFLICT => 5,
        codes::PODSTACK_PERMISSION_DENIED
        | codes::PODSTACK_CONSENT_REQUIRED
        | codes::PODSTACK_HELPER_REQUIRED => 6,
        codes::PODSTACK_ENGINE_UNAVAILABLE | codes::PODSTACK_DAEMON_UNAVAILABLE => 7,
        codes::PODSTACK_TIMEOUT => 8,
        codes::PODSTACK_CANCELLED => 9,
        _ => 1,
    }
}
