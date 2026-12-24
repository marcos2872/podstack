// SPDX-License-Identifier: GPL-3.0-or-later
//! Erros do CLI e envelope de erro estável.

use crate::globals::{t, Lang};
use podstack_core::redact::{redact_json, redact_str};
use podstack_protocol::{codes, error_envelope, exit_code_for_error, RpcError};
use serde_json::{json, Map, Value};

#[derive(Debug, Clone)]
pub struct CliFailure {
    pub err: RpcError,
    pub exit: i32,
    pub code_name: Option<&'static str>,
    pub hint: Option<&'static str>,
}

impl CliFailure {
    pub fn from_rpc(err: RpcError) -> Self {
        let exit = exit_code_for_error(&err);
        let hint = default_hint_for_code(err.error_code());
        Self {
            err,
            exit,
            code_name: None,
            hint: Some(hint),
        }
    }

    pub fn with_map(mut self, exit: i32, code_name: &'static str) -> Self {
        self.exit = exit;
        self.code_name = Some(code_name);
        self
    }

    pub fn usage(message: impl Into<String>, lang: Lang) -> Self {
        let _ = lang;
        Self {
            err: RpcError::invalid_params(message),
            exit: 2,
            code_name: None,
            hint: Some("Check the command arguments with --help."),
        }
    }

    pub fn confirmation(lang: Lang) -> Self {
        let message = t(
            lang,
            "Confirmação necessária para operação destrutiva (use --yes).",
            "Confirmation required for destructive operation (use --yes).",
        );
        Self {
            err: RpcError::new(codes::JSONRPC_INVALID_PARAMS, message),
            exit: 2,
            code_name: Some("PODSTACK_CONFIRMATION_REQUIRED"),
            hint: Some("Re-run with --yes to confirm a destructive operation."),
        }
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::from_rpc(RpcError::not_found(message))
    }

    pub fn invalid_params(message: impl Into<String>, lang: Lang) -> Self {
        let _ = lang;
        Self::from_rpc(RpcError::invalid_params(message))
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::from_rpc(RpcError::internal(message))
    }

    pub fn cancelled(message: impl Into<String>) -> Self {
        Self::from_rpc(RpcError::cancelled(message))
    }

    pub fn timeout(message: impl Into<String>) -> Self {
        Self::from_rpc(RpcError::timeout(message))
    }

    pub fn not_implemented(method: &str) -> Self {
        Self::from_rpc(RpcError::not_implemented(method))
    }
}

impl From<RpcError> for CliFailure {
    fn from(err: RpcError) -> Self {
        Self::from_rpc(err)
    }
}

pub fn default_hint_for_code(code: &str) -> &'static str {
    match code {
        "PODSTACK_NOT_FOUND" => "Run the matching list command to find valid IDs.",
        "PODSTACK_CONFLICT" => "Choose a different name or inspect the existing resource.",
        "PODSTACK_PERMISSION_DENIED" => {
            "This action requires permission or an approved agent policy."
        }
        "PODSTACK_CONSENT_REQUIRED" => {
            "Approve the operation in PodStack or run the CLI interactively."
        }
        "PODSTACK_CONFIRMATION_REQUIRED" => "Re-run with --yes to confirm a destructive operation.",
        "PODSTACK_ENGINE_UNAVAILABLE" | "PODSTACK_DAEMON_UNAVAILABLE" => {
            "Start podstackd and the Podman engine, then retry."
        }
        "PODSTACK_TIMEOUT" => "Retry or increase --timeout.",
        "PODSTACK_CANCELLED" => "The operation was cancelled.",
        "PODSTACK_INVALID_PARAMS" | "PODSTACK_VALIDATION" => {
            "Check the command arguments with --help."
        }
        "PODSTACK_METHOD_NOT_FOUND" | "PODSTACK_NOT_IMPLEMENTED" => {
            "The connected daemon does not implement the required method."
        }
        _ => "See --help for usage.",
    }
}

pub fn numeric_for_symbol(name: &str) -> i32 {
    match name {
        "PODSTACK_PARSE_ERROR" => codes::JSONRPC_PARSE_ERROR,
        "PODSTACK_INVALID_REQUEST" => codes::JSONRPC_INVALID_REQUEST,
        "PODSTACK_METHOD_NOT_FOUND" => codes::JSONRPC_METHOD_NOT_FOUND,
        "PODSTACK_INVALID_PARAMS" => codes::JSONRPC_INVALID_PARAMS,
        "PODSTACK_INTERNAL" => codes::JSONRPC_INTERNAL_ERROR,
        "PODSTACK_DAEMON_UNAVAILABLE" => codes::PODSTACK_DAEMON_UNAVAILABLE,
        "PODSTACK_ENGINE_UNAVAILABLE" => codes::PODSTACK_ENGINE_UNAVAILABLE,
        "PODSTACK_NOT_FOUND" | "PODSTACK_IMAGE_NOT_FOUND" => codes::PODSTACK_NOT_FOUND,
        "PODSTACK_CONFLICT" => codes::PODSTACK_CONFLICT,
        "PODSTACK_PERMISSION_DENIED" | "PODSTACK_HELPER_UNAVAILABLE" => {
            codes::PODSTACK_PERMISSION_DENIED
        }
        "PODSTACK_HELPER_REQUIRED" => codes::PODSTACK_HELPER_REQUIRED,
        "PODSTACK_TIMEOUT" => codes::PODSTACK_TIMEOUT,
        "PODSTACK_CANCELLED" => codes::PODSTACK_CANCELLED,
        "PODSTACK_VALIDATION" => codes::PODSTACK_VALIDATION,
        "PODSTACK_API_MISMATCH" => codes::PODSTACK_API_MISMATCH,
        "PODSTACK_CONSENT_REQUIRED" => codes::PODSTACK_CONSENT_REQUIRED,
        "PODSTACK_UNSUPPORTED" => codes::PODSTACK_UNSUPPORTED,
        "PODSTACK_NOT_IMPLEMENTED" => codes::PODSTACK_NOT_IMPLEMENTED,
        _ => codes::PODSTACK_INTERNAL,
    }
}

/// Sanitiza um erro (redaction) e gera o envelope canônico `{"api":1,"ok":false,"error":{...}}`.
pub fn render_error_envelope(failure: &CliFailure, trace_id: &str) -> Value {
    let mut details = match &failure.err.data {
        Some(Value::Object(map)) => Value::Object(map.clone()),
        Some(other) => json!({"detail": other}),
        None => json!({}),
    };
    if let Value::Object(map) = &mut details {
        map.insert("rpcCode".into(), json!(failure.err.code));
    }
    let existing_hint = details
        .get("hint")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let hint = existing_hint
        .or_else(|| failure.hint.map(ToString::to_string))
        .unwrap_or_else(|| default_hint_for_code(failure.err.error_code()).to_string());
    if let Value::Object(map) = &mut details {
        map.entry("hint").or_insert_with(|| json!(hint));
    }
    let details = redact_json(&details);
    let mut err_data = details;
    if let Value::Object(map) = &mut err_data {
        map.entry("traceId").or_insert_with(|| json!(trace_id));
    }
    let sanitized = RpcError {
        code: failure.err.code,
        message: redact_str(&failure.err.message),
        data: Some(err_data),
    };
    let mut envelope = error_envelope(&sanitized, failure.exit);
    if let Some(code_name) = failure.code_name {
        envelope["error"]["code"] = json!(code_name);
    }
    if let Some(obj) = envelope["error"].as_object_mut() {
        obj.entry("hint").or_insert_with(|| json!(hint));
        obj.entry("traceId").or_insert_with(|| json!(trace_id));
        obj.insert("exitCode".into(), json!(failure.exit));
        obj.entry("details").or_insert_with(|| json!({}));
        obj.entry("retryable")
            .or_insert_with(|| json!(failure.err.retryable()));
    }
    envelope
}

/// Extrai um CliFailure a partir de um campo `error` (objeto/string) de jobs.
pub fn failure_from_job_error(error: &Value, fallback: &str) -> CliFailure {
    match error {
        Value::Object(map) => {
            let code_field = map.get("code");
            let numeric = code_field
                .and_then(Value::as_i64)
                .map(|n| n as i32)
                .or_else(|| code_field.and_then(Value::as_str).map(numeric_for_symbol))
                .unwrap_or(codes::PODSTACK_INTERNAL);
            let message = map
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or(fallback)
                .to_string();
            let data = map.get("data").cloned().or_else(|| {
                map.get("details").cloned().map(|details| {
                    let mut out = Map::new();
                    out.insert("detail".into(), details);
                    Value::Object(out)
                })
            });
            let mut err = RpcError::new(numeric, message);
            err.data = data;
            CliFailure::from_rpc(err)
        }
        Value::String(message) => CliFailure::from_rpc(RpcError::internal(message.clone())),
        _ => CliFailure::from_rpc(RpcError::internal(fallback)),
    }
}
