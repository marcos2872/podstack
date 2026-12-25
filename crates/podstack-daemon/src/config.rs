// SPDX-License-Identifier: GPL-3.0-or-later
//! Configuração do daemon.

use podstack_core::settings::Settings;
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
    /// Modo do engine (`rootless`/`rootful`) refletido em `system.status`.
    pub engine_mode: String,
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
            engine_mode: "rootless".to_string(),
            machines_data_dir: Some(paths.data_dir.join("machines")),
        }
    }

    /// Aplica `engine.socket`/`engine.mode` dos settings (config.json).
    pub fn apply_settings(&mut self, settings: &Settings) {
        if let Some(socket) = settings
            .get("engine.socket")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|socket| !socket.is_empty())
        {
            self.engine_socket = socket.to_string();
        }
        if let Some(mode) = settings
            .get("engine.mode")
            .and_then(serde_json::Value::as_str)
        {
            self.engine_mode = match mode {
                "rootful" => "rootful".to_string(),
                _ => "rootless".to_string(),
            };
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn apply_settings_reads_engine_socket_and_mode() {
        let paths = Paths::from_lookup(|key| match key {
            "HOME" => Some("/home/test".to_string()),
            "XDG_RUNTIME_DIR" => Some("/run/user/1000".to_string()),
            _ => None,
        });
        let mut config = DaemonConfig::from_paths(&paths);
        assert_eq!(config.engine_mode, "rootless");
        assert_eq!(config.engine_socket, paths.podman_socket.to_string_lossy());
        let mut settings = Settings::defaults_for(&paths);
        settings.set("engine.mode", json!("rootful")).expect("mode");
        settings
            .set("engine.socket", json!("/run/podman/podman.sock"))
            .expect("socket");
        config.apply_settings(&settings);
        assert_eq!(config.engine_mode, "rootful");
        assert_eq!(config.engine_socket, "/run/podman/podman.sock");
    }
}
