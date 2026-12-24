// SPDX-License-Identifier: GPL-3.0-or-later
//! Comandos `podstack agent ...`: instalar/remover a configuração MCP e a
//! skill instalável (Agent Skills) nos clientes suportados.
//!
//! **STUB da fundação:** assinaturas congeladas; o agente de MCP/skill
//! implementa escrita com backup, token `0600`, `doctor`, `uninstall` e
//! geração local da skill (sem download remoto, decisão D19).

use anyhow::bail;

/// Instala a configuração MCP/skill para `client` (`claude-code`, `codex`,
/// `pi`, `cursor`, `opencode`). `project` escreve em `.mcp.json`/`.pi/mcp.json`
/// do diretório atual; `print_only` apenas imprime o que seria feito.
pub fn install(client: &str, project: bool, print_only: bool) -> anyhow::Result<()> {
    let scope = if project { "projeto" } else { "usuário" };
    bail!(
        "PODSTACK_NOT_IMPLEMENTED: agent install ({client}, escopo {scope}, print_only={print_only}) será implementado pelo agente de MCP/skill"
    )
}

/// Remove a configuração/skill instalada para `client`.
pub fn uninstall(client: &str, project: bool) -> anyhow::Result<()> {
    let scope = if project { "projeto" } else { "usuário" };
    bail!(
        "PODSTACK_NOT_IMPLEMENTED: agent uninstall ({client}, escopo {scope}) será implementado pelo agente de MCP/skill"
    )
}

/// Mostra o estado das conexões/tokens/skill instalados.
pub fn status() -> anyhow::Result<()> {
    bail!("PODSTACK_NOT_IMPLEMENTED: agent status será implementado pelo agente de MCP/skill")
}

/// Diagnóstico de instalação (binário, paths, socket, permissões, token).
pub fn doctor() -> anyhow::Result<()> {
    bail!("PODSTACK_NOT_IMPLEMENTED: agent doctor será implementado pelo agente de MCP/skill")
}

/// Imprime o snippet de configuração MCP (stdio) para `client`.
pub fn print_config(client: &str) -> anyhow::Result<()> {
    println!(
        "{}",
        serde_json::json!({
            "mcpServers": {
                "podstack": {
                    "command": "podstack",
                    "args": ["mcp", "serve", "--client", client],
                    "env": {
                        "PODSTACK_AGENT_TOKEN_FILE": "~/.local/share/podstack/agent/tokens/<client>.token"
                    }
                }
            }
        })
    );
    Ok(())
}
