// SPDX-License-Identifier: GPL-3.0-or-later
//! Configuração do daemon.

use podstack_core::Paths;
use std::path::PathBuf;

/// Configuração de sockets e diretórios do daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonConfig {
    /// Socket de controle humano (`$XDG_RUNTIME_DIR/podstack/control.sock`).
    pub control_socket: PathBuf,
    /// Socket de agentes (`agent.sock`); `None` desliga (`--no-agent`).
    pub agent_socket: Option<PathBuf>,
    /// Socket do Podman/Libpod repassado ao `EngineService`.
    pub engine_socket: String,
    /// Diretório de dados das VMs (opcional; default do agente de machines).
    pub machines_data_dir: Option<PathBuf>,
}

impl DaemonConfig {
    /// Configuração derivada dos paths XDG/ambiente atuais.
    pub fn from_paths(paths: &Paths) -> Self {
        Self {
            control_socket: paths.control_socket.clone(),
            agent_socket: Some(paths.agent_socket.clone()),
            engine_socket: paths.podman_socket.to_string_lossy().into_owned(),
            machines_data_dir: Some(paths.data_dir.join("machines")),
        }
    }

    /// Desliga o `agent.sock` (`--no-agent`).
    pub fn with_no_agent(mut self) -> Self {
        self.agent_socket = None;
        self
    }

    /// Sobrescreve o socket de controle (`--socket`).
    pub fn with_control_socket(mut self, socket: impl Into<PathBuf>) -> Self {
        self.control_socket = socket.into();
        self
    }

    /// Sobrescreve o socket de agentes (`--agent-socket`).
    pub fn with_agent_socket(mut self, socket: Option<impl Into<PathBuf>>) -> Self {
        self.agent_socket = socket.map(Into::into);
        self
    }
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self::from_paths(&Paths::from_env())
    }
}
