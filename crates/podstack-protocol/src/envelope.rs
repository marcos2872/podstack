// SPDX-License-Identifier: GPL-3.0-or-later
//! Envelope JSON estável consumido por CLI, MCP e agentes.
//!
//! Sucesso: `{"api":1,"ok":true,"data":...,"meta":...}`
//! Erro:    `{"api":1,"ok":false,"error":{...}}`
//! conforme `docs/port/07-agentic-cli.md` §3.3.

use crate::error::{exit_code_for_code, RpcError};
use serde_json::{json, Value};

/// Versão do envelope (separada de `API_VERSION` do daemon).
pub const ENVELOPE_API: u32 = 1;

/// Monta o envelope de sucesso. `meta` é incluído como veio (use `json!({})`
/// quando não houver metadados).
pub fn success_envelope(data: Value, meta: Value) -> Value {
    json!({
        "api": ENVELOPE_API,
        "ok": true,
        "data": data,
        "meta": meta,
    })
}

/// Monta o envelope de erro a partir de um [`RpcError`] e do exit code CLI.
pub fn error_envelope(err: &RpcError, exit_code: i32) -> Value {
    let details = err.data.clone().unwrap_or_else(|| json!({}));
    let mut error = serde_json::Map::new();
    error.insert("code".into(), json!(err.error_code()));
    error.insert("message".into(), json!(err.message));
    if let Some(hint) = details.get("hint").and_then(|v| v.as_str()) {
        error.insert("hint".into(), json!(hint));
    }
    error.insert("details".into(), details);
    error.insert("retryable".into(), json!(err.retryable()));
    if let Some(trace_id) = err.trace_id() {
        error.insert("traceId".into(), json!(trace_id));
    }
    error.insert("exitCode".into(), json!(exit_code));

    json!({
        "api": ENVELOPE_API,
        "ok": false,
        "error": Value::Object(error),
    })
}

/// Exit code CLI (0–9) para um código numérico de erro.
pub fn exit_code_for(code: i32) -> i32 {
    exit_code_for_code(code)
}

/// Exit code CLI (0–9) para um nome simbólico (`PODSTACK_*`).
pub fn exit_code_for_name(name: &str) -> i32 {
    match name {
        "PODSTACK_INVALID_PARAMS"
        | "PODSTACK_PARSE_ERROR"
        | "PODSTACK_INVALID_REQUEST"
        | "PODSTACK_VALIDATION" => 2,
        "PODSTACK_NOT_FOUND" => 4,
        "PODSTACK_CONFLICT" => 5,
        "PODSTACK_PERMISSION_DENIED" | "PODSTACK_CONSENT_REQUIRED" => 6,
        "PODSTACK_ENGINE_UNAVAILABLE" | "PODSTACK_DAEMON_UNAVAILABLE" => 7,
        "PODSTACK_TIMEOUT" => 8,
        "PODSTACK_CANCELLED" => 9,
        _ => 1,
    }
}

/// Exit code para um [`RpcError`].
pub fn exit_code_for_error(err: &RpcError) -> i32 {
    exit_code_for(err.code)
}
