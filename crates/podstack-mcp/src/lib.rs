// SPDX-License-Identifier: GPL-3.0-or-later
//! Servidor MCP (Model Context Protocol) do PodStack sobre stdio.
//!
//! **STUB da fundação:** [`run_stdio`] já lê JSON-RPC NDJSON do stdin e
//! responde `server/discover`, `initialize`, `tools/list` (vazio) e `ping`;
//! o restante retorna `METHOD_NOT_FOUND`. O agente de MCP implementa o catálogo
//! de tools, a tradução schema→argv e a execução in-process do CLI em
//! [`crate::catalog`] / [`crate::server`].

pub mod catalog;
pub mod server;

/// Roda o servidor MCP em stdio até o EOF do stdin.
///
/// `client` é o rótulo do cliente (ex.: `claude-code`, `codex`, `pi`) e
/// `exec_mode` seleciona `in-process` (default) ou `subprocess` (diagnóstico).
/// stdout é reservado ao JSON-RPC; logs/diagnóstico vão para stderr.
pub async fn run_stdio(client: &str, exec_mode: Option<&str>) -> anyhow::Result<()> {
    server::run_stdio(client, exec_mode).await
}
