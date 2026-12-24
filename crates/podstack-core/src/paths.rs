// SPDX-License-Identifier: GPL-3.0-or-later
//! Paths XDG do PodStack com overrides de ambiente.
//!
//! Variáveis respeitadas: `XDG_RUNTIME_DIR`, `XDG_DATA_HOME`, `XDG_CONFIG_HOME`,
//! `XDG_STATE_HOME`, `HOME` e `PODSTACK_CONTROL_SOCKET`,
//! `PODSTACK_AGENT_SOCKET`, `PODSTACK_PODMAN_SOCKET`.
//!
//! Estrutura default:
//! - runtime: `$XDG_RUNTIME_DIR/podstack/{control,agent}.sock`
//! - dados:   `$XDG_DATA_HOME/podstack` (tokens em `agent/tokens/<client>.token`)
//! - config:  `$XDG_CONFIG_HOME/podstack/config.json`
//! - estado:  `$XDG_STATE_HOME/podstack` (auditoria em `agent/audit.jsonl`)

use std::path::PathBuf;

/// Conjunto resolvido de paths do PodStack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub runtime_dir: PathBuf,
    pub control_socket: PathBuf,
    pub agent_socket: PathBuf,
    pub data_dir: PathBuf,
    pub config_file: PathBuf,
    pub state_dir: PathBuf,
    pub audit_dir: PathBuf,
    pub token_dir: PathBuf,
    pub podman_socket: PathBuf,
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty())
}

impl Paths {
    /// Resolve a partir do ambiente do processo (lê as variáveis a cada chamada).
    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Resolve a partir de um lookup injetável (testes determinísticos).
    pub fn from_lookup<F>(mut lookup: F) -> Self
    where
        F: FnMut(&str) -> Option<String>,
    {
        let xdg_runtime = non_empty(lookup("XDG_RUNTIME_DIR"));
        let home = non_empty(lookup("HOME"));
        let user = non_empty(lookup("USER")).unwrap_or_else(|| "user".into());
        let runtime_root = xdg_runtime
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(format!("/tmp/podstack-{user}")));

        let runtime_dir = runtime_root.join("podstack");
        let control_socket = non_empty(lookup("PODSTACK_CONTROL_SOCKET"))
            .map(PathBuf::from)
            .unwrap_or_else(|| runtime_dir.join("control.sock"));
        let agent_socket = non_empty(lookup("PODSTACK_AGENT_SOCKET"))
            .map(PathBuf::from)
            .unwrap_or_else(|| runtime_dir.join("agent.sock"));
        let podman_socket = non_empty(lookup("PODSTACK_PODMAN_SOCKET"))
            .map(PathBuf::from)
            .unwrap_or_else(|| runtime_root.join("podman").join("podman.sock"));

        let home_root = home.unwrap_or_else(|| ".".into());
        let data_home = non_empty(lookup("XDG_DATA_HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&home_root).join(".local/share"));
        let config_home = non_empty(lookup("XDG_CONFIG_HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&home_root).join(".config"));
        let state_home = non_empty(lookup("XDG_STATE_HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&home_root).join(".local/state"));

        let data_dir = data_home.join("podstack");
        let config_file = config_home.join("podstack").join("config.json");
        let state_dir = state_home.join("podstack");
        let audit_dir = state_dir.join("agent");
        let token_dir = data_dir.join("agent").join("tokens");

        Self {
            runtime_dir,
            control_socket,
            agent_socket,
            data_dir,
            config_file,
            state_dir,
            audit_dir,
            token_dir,
            podman_socket,
        }
    }

    /// Arquivo JSONL de auditoria (`<state_dir>/agent/audit.jsonl`).
    pub fn audit_file(&self) -> PathBuf {
        self.audit_dir.join("audit.jsonl")
    }

    /// Arquivo de operações (`<state_dir>/operations.json`).
    pub fn operations_file(&self) -> PathBuf {
        self.state_dir.join("operations.json")
    }
}

pub fn runtime_dir() -> PathBuf {
    Paths::from_env().runtime_dir
}

pub fn control_socket() -> PathBuf {
    Paths::from_env().control_socket
}

pub fn agent_socket() -> PathBuf {
    Paths::from_env().agent_socket
}

pub fn data_dir() -> PathBuf {
    Paths::from_env().data_dir
}

pub fn config_file() -> PathBuf {
    Paths::from_env().config_file
}

pub fn state_dir() -> PathBuf {
    Paths::from_env().state_dir
}

pub fn audit_dir() -> PathBuf {
    Paths::from_env().audit_dir
}

pub fn token_dir() -> PathBuf {
    Paths::from_env().token_dir
}

pub fn podman_socket() -> PathBuf {
    Paths::from_env().podman_socket
}
