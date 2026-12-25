// SPDX-License-Identifier: GPL-3.0-or-later
//! Contrato JSON-RPC 2.0 sobre NDJSON do PodStack.
//!
//! Este crate é a interface congelada entre daemon, CLI, GUI, MCP e agente.
//! Mudanças de API aqui exigem atualização de `docs/port/09-workspace.md` e
//! `docs/port/07-agentic-cli.md`.
//!
//! - [`error`]: códigos estáveis (`PODSTACK_*`) e [`error::RpcError`].
//! - [`request`]: [`request::RpcRequest`], [`request::RpcResponse`] e [`request::CallContext`].
//! - [`framing`]: leitura/escrita de frames NDJSON com limite de 8 MiB.
//! - [`service`]: trait [`service::RpcService`] implementado por cada domínio.
//! - [`client`]: [`client::RpcClient`] sobre Unix socket.
//! - [`envelope`]: envelope JSON estável para CLI/agentes (`{"api":1,"ok":...}`).

pub mod client;
pub mod envelope;
pub mod error;
pub mod framing;
pub mod request;
pub mod service;
pub mod timeout;

/// Versão do contrato RPC (`apiVersion` do daemon).
pub const API_VERSION: u32 = 1;

pub use client::RpcClient;
pub use envelope::{
    error_envelope, exit_code_for, exit_code_for_error, exit_code_for_name, success_envelope,
    ENVELOPE_API,
};
pub use error::{
    code_name, codes, exit_code_for_code, RpcError, PODSTACK_CANCELLED, PODSTACK_CONFLICT,
    PODSTACK_CONSENT_REQUIRED, PODSTACK_DAEMON_UNAVAILABLE, PODSTACK_ENGINE_UNAVAILABLE,
    PODSTACK_INTERNAL, PODSTACK_INVALID_PARAMS, PODSTACK_INVALID_REQUEST,
    PODSTACK_METHOD_NOT_FOUND, PODSTACK_NOT_FOUND, PODSTACK_NOT_IMPLEMENTED, PODSTACK_PARSE_ERROR,
    PODSTACK_PERMISSION_DENIED, PODSTACK_TIMEOUT, PODSTACK_VALIDATION,
};
pub use framing::{read_frame, read_line_frame, write_frame, write_frame_bytes, MAX_FRAME_BYTES};
pub use request::{new_trace_id, CallContext, RpcRequest, RpcResponse};
pub use service::RpcService;
pub use timeout::operation_timeout;
