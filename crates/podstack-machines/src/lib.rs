// SPDX-License-Identifier: GPL-3.0-or-later
//! Domínio de máquinas virtuais Linux (QEMU/KVM).
//!
//! **STUB da fundação:** [`MachinesService`] já implementa [`RpcService`] e
//! declara [`METHODS`], mas todos os métodos conhecidos respondem
//! `PODSTACK_NOT_IMPLEMENTED`. O agente de machines implementa QMP, QEMU,
//! cloud-init, SSH, arquivos, port forwards, snapshots, export/import e stats
//! preservando a interface congelada.

mod cloudinit;
mod distro;
mod error;
mod model;
mod qmp;
mod qemu;
mod ssh;
mod store;
mod util;

use podstack_protocol::{CallContext, RpcError, RpcService};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;

/// Métodos do domínio `machines.*` (contrato 0.1.8 + `machines.exec`).
pub const METHODS: &[&str] = &[
    "machines.distros",
    "machines.list",
    "machines.get",
    "machines.create",
    "machines.cancel",
    "machines.export",
    "machines.import",
    "machines.clone",
    "machines.rename",
    "machines.delete",
    "machines.start",
    "machines.stop",
    "machines.restart",
    "machines.update",
    "machines.default",
    "machines.logs",
    "machines.console.read",
    "machines.console",
    "machines.console.unsubscribe",
    "machines.ssh",
    "machines.exec",
    "machines.files.list",
    "machines.files.download",
    "machines.files.upload",
    "machines.ports.list",
    "machines.ports.set",
    "machines.serial.list",
    "machines.serial.attach",
    "machines.serial.detach",
    "machines.usb.list",
    "machines.usb.attach",
    "machines.usb.detach",
    "machines.audio.set",
    "machines.snapshots.list",
    "machines.snapshots.create",
    "machines.snapshots.restore",
    "machines.snapshots.remove",
    "machines.stats",
    "machines.stats.subscribe",
    "machines.stats.unsubscribe",
];

/// Serviço de máquinas do daemon.
#[derive(Debug, Clone, Default)]
pub struct MachinesService {
    /// Diretório de dados das VMs (definido pelo agente de machines).
    data_dir: Option<String>,
}

impl MachinesService {
    /// Cria o serviço sem diretório de dados explícito (usa default do core
    /// quando implementado).
    pub fn new() -> Self {
        Self { data_dir: None }
    }

    /// Cria o serviço com diretório de dados explícito.
    pub fn with_data_dir(data_dir: impl Into<String>) -> Self {
        Self {
            data_dir: Some(data_dir.into()),
        }
    }

    pub fn data_dir(&self) -> Option<&str> {
        self.data_dir.as_deref()
    }
}

impl RpcService for MachinesService {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        _params: Value,
        _ctx: &'a CallContext,
    ) -> Pin<Box<dyn Future<Output = Option<Result<Value, RpcError>>> + Send + 'a>> {
        Box::pin(async move {
            if METHODS.contains(&method) {
                Some(Err(RpcError::not_implemented(method)))
            } else {
                None
            }
        })
    }

    fn methods(&self) -> &'static [&'static str] {
        METHODS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_owns_machine_methods_and_reports_not_implemented() {
        let service = MachinesService::new();
        assert!(service.owns("machines.list"));
        assert!(service.owns("machines.snapshots.create"));
        assert!(!service.owns("containers.list"));
        assert_eq!(service.methods().len(), METHODS.len());
    }
}
