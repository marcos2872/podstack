// SPDX-License-Identifier: GPL-3.0-or-later
//! Erros estáveis do domínio de machines.

use podstack_protocol::RpcError;
use serde_json::json;

pub fn invalid_params(message: impl Into<String>, detail: impl Into<String>) -> RpcError {
    invalid_params_hint(message, detail, "")
}

pub fn invalid_params_hint(
    message: impl Into<String>,
    detail: impl Into<String>,
    remediation: impl Into<String>,
) -> RpcError {
    let detail = detail.into();
    let remediation = remediation.into();
    let mut data = serde_json::Map::new();
    if !detail.is_empty() {
        data.insert("detail".into(), json!(detail));
    }
    if !remediation.is_empty() {
        data.insert("remediation".into(), json!(remediation));
    }
    RpcError::with_data(
        podstack_protocol::codes::PODSTACK_INVALID_PARAMS,
        message.into(),
        serde_json::Value::Object(data),
    )
}

pub fn not_found(message: impl Into<String>, detail: impl Into<String>) -> RpcError {
    RpcError::with_data(
        podstack_protocol::codes::PODSTACK_NOT_FOUND,
        message.into(),
        json!({ "detail": detail.into() }),
    )
}

pub fn conflict(message: impl Into<String>, detail: impl Into<String>) -> RpcError {
    RpcError::with_data(
        podstack_protocol::codes::PODSTACK_CONFLICT,
        message.into(),
        json!({ "detail": detail.into() }),
    )
}

pub fn conflict_hint(
    message: impl Into<String>,
    detail: impl Into<String>,
    remediation: impl Into<String>,
) -> RpcError {
    RpcError::with_data(
        podstack_protocol::codes::PODSTACK_CONFLICT,
        message.into(),
        json!({ "detail": detail.into(), "remediation": remediation.into() }),
    )
}

pub fn io_error(message: impl Into<String>, detail: impl Into<String>) -> RpcError {
    RpcError::with_data(
        podstack_protocol::codes::JSONRPC_INTERNAL_ERROR,
        message.into(),
        json!({ "detail": detail.into() }),
    )
}

pub fn permission_denied(message: impl Into<String>, detail: impl Into<String>) -> RpcError {
    RpcError::with_data(
        podstack_protocol::codes::PODSTACK_PERMISSION_DENIED,
        message.into(),
        json!({ "detail": detail.into() }),
    )
}

pub fn unsupported(
    message: impl Into<String>,
    detail: impl Into<String>,
    remediation: impl Into<String>,
) -> RpcError {
    RpcError::with_data(
        podstack_protocol::codes::PODSTACK_UNSUPPORTED,
        message.into(),
        json!({ "detail": detail.into(), "remediation": remediation.into() }),
    )
}

pub fn timeout(message: impl Into<String>, detail: impl Into<String>) -> RpcError {
    RpcError::with_data(
        podstack_protocol::codes::PODSTACK_TIMEOUT,
        message.into(),
        json!({ "detail": detail.into() }),
    )
}

pub fn cancelled(message: impl Into<String>) -> RpcError {
    RpcError::new(podstack_protocol::codes::PODSTACK_CANCELLED, message.into())
}

pub fn engine_unavailable(message: impl Into<String>, detail: impl Into<String>) -> RpcError {
    RpcError::with_data(
        podstack_protocol::codes::PODSTACK_ENGINE_UNAVAILABLE,
        message.into(),
        json!({ "detail": detail.into() }),
    )
}

pub fn internal(message: impl Into<String>, detail: impl Into<String>) -> RpcError {
    RpcError::with_data(
        podstack_protocol::codes::PODSTACK_INTERNAL,
        message.into(),
        json!({ "detail": detail.into() }),
    )
}
