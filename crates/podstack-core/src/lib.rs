// SPDX-License-Identifier: GPL-3.0-or-later
//! Fundação compartilhada do PodStack em Rust.
//!
//! Interfaces congeladas usadas por daemon, CLI, MCP e GUI:
//! - [`paths`]: diretórios/sockets XDG e overrides `PODSTACK_*`;
//! - [`redact`]: redaction de segredos em strings e JSON;
//! - [`audit`]: log JSONL append-only `0600` com hash-chain SHA-256;
//! - [`policy`]: classes de risco, modos e avaliação de política de agente;
//! - [`settings`]: `Settings` com defaults do V1, load/save `0600` e schema;
//! - [`operations`]: operações longas (`create/get/cancel/list`).

pub mod audit;
pub mod capabilities;
pub mod operations;
pub mod path_guard;
pub mod paths;
pub mod policy;
pub mod redact;
pub mod settings;

use thiserror::Error;

/// Erro da fundação (IO/JSON/validação).
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("erro de E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("erro de JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("chave desconhecida: {0}")]
    UnknownKey(String),
    #[error("valor inválido para '{key}': {message}")]
    InvalidValue { key: String, message: String },
    #[error("operação não encontrada: {0}")]
    OperationNotFound(String),
    #[error("auditoria inválida: {0}")]
    Audit(String),
}

pub use audit::{AuditLog, AuditRecord, CleanupReport, VerifyReport};
pub use capabilities::{by_id, by_rpc, by_tool, catalog_digest, Capability, CAPABILITIES};
pub use operations::{Operation, OperationState, OperationStore};
pub use paths::Paths;
pub use policy::{
    evaluate, ApprovalDecision, ApprovalRequest, PolicyConfig, PolicyMode, PolicyOutcome, RiskClass,
};
pub use redact::{is_sensitive_key, redact_json, redact_str, REDACTED};
pub use settings::Settings;
