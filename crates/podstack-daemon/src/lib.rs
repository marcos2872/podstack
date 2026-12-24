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
//! O caminho do `agent.sock` hoje compartilha os mesmos serviços; o agente de
//! MCP/agente adiciona política, aprovação e auditoria ali sem mudar as
//! assinaturas abaixo.

pub mod builtin;
pub mod config;
pub mod server;

pub use builtin::BuiltinService;
pub use config::DaemonConfig;
pub use server::{run_until, wait_for_socket, Daemon, DaemonError, ServiceSet};
