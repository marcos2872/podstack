// SPDX-License-Identifier: GPL-3.0-or-later
//! Daemon Rust do PodStack: servidor JSON-RPC NDJSON em Unix sockets
//! (`control.sock` para usuários/CLI/GUI e `agent.sock` para agentes/MCP).
//!
//! Interface congelada:
//! - [`DaemonConfig`]: paths/sockets e opção de desligar o `agent.sock`;
//! - [`ServiceSet`]: registro de [`podstack_protocol::RpcService`]s;
//! - [`Daemon`]/[`run_until`]: bind dos sockets (dir `0700`, socket `0600`,
//!   `SO_PEERCRED` mesmo uid), uma task por conexão, despacho por método.
//!
//! O `control.sock` atende usuário/CLI/GUI sem política de agente; o
//! `agent.sock` exige `agent.hello` com token (`0600`) e aplica política por
//! classe de risco, aprovação explícita, limites e auditoria hash-chain
//! redigida (ver [`crate::agent`] e [`crate::admin`]).

pub mod admin;
pub mod agent;
pub mod builtin;
pub mod config;
pub mod server;
pub mod settings;

pub use admin::{AgentAdminService, OperationsService, RuntimeHandle};
pub use agent::{AgentRuntime, ClientIdentity};
pub use builtin::BuiltinService;
pub use config::DaemonConfig;
pub use server::{run_until, wait_for_socket, Daemon, DaemonError, ServiceSet};
pub use settings::SettingsService;
