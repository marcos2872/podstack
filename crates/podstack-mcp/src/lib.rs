// SPDX-License-Identifier: GPL-3.0-or-later
//! Servidor MCP (Model Context Protocol) do PodStack sobre stdio.
//!
//! Implementa JSON-RPC NDJSON em stdin/stdout nas eras `2026-07-28`
//! (`server/discover`, stateless) e legado (`initialize` 2025-11-25/2025-06-18),
//! expõe as 69 tools do catálogo ([`crate::catalog`]) e executa cada uma pelo
//! runner do CLI in-process ([`crate::exec`]) ou em subprocesso com ambiente
//! mínimo. stdout é reservado ao protocolo; diagnóstico vai para stderr.

pub mod catalog;
pub mod exec;
pub mod server;

/// Roda o servidor MCP em stdio até o EOF do stdin.
///
/// `client` é o rótulo do cliente (ex.: `claude-code`, `codex`, `pi`) e
/// `exec_mode` seleciona `in-process` (default) ou `subprocess` (diagnóstico).
/// stdout é reservado ao JSON-RPC; logs/diagnóstico vão para stderr.
pub async fn run_stdio(client: &str, exec_mode: Option<&str>) -> anyhow::Result<()> {
    server::run_stdio(client, exec_mode).await
}
