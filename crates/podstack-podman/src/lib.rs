// SPDX-License-Identifier: GPL-3.0-or-later
//! Domínio de engine (containers, imagens, volumes, redes, pods, Compose,
//! builds, eventos) do daemon.
//!
//! **STUB da fundação:** [`EngineService`] já implementa [`RpcService`] e
//! declara [`METHODS`], mas todos os métodos conhecidos respondem
//! `PODSTACK_NOT_IMPLEMENTED` (`None` para métodos fora do domínio). O agente
//! de engine substitui os handlers por chamadas Libpod (`reqwest`/`hyper` sobre
//! Unix socket) mantendo a assinatura congelada de [`RpcService`].

use podstack_protocol::{CallContext, RpcError, RpcService};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;

/// Métodos pertencentes ao domínio de engine (contrato 0.1.8).
pub const METHODS: &[&str] = &[
    // containers
    "containers.list",
    "containers.get",
    "containers.inspect",
    "containers.create",
    "containers.duplicate",
    "containers.exposeLan",
    "containers.start",
    "containers.stop",
    "containers.restart",
    "containers.pause",
    "containers.unpause",
    "containers.kill",
    "containers.remove",
    "containers.rename",
    "containers.checkpoint",
    "containers.restore",
    "containers.top",
    "containers.changes",
    "containers.exec",
    "containers.export",
    "containers.commit",
    "containers.files.list",
    "containers.files.download",
    "containers.files.upload",
    "containers.logs.subscribe",
    "containers.logs.unsubscribe",
    "containers.stats.subscribe",
    "containers.stats.unsubscribe",
    // images
    "images.list",
    "images.get",
    "images.inspect",
    "images.history",
    "images.remove",
    "images.prune",
    "images.tag",
    "images.untag",
    "images.pull",
    "images.push",
    "images.export",
    "images.load",
    "images.pull.unsubscribe",
    "images.push.unsubscribe",
    // volumes
    "volumes.list",
    "volumes.create",
    "volumes.remove",
    "volumes.prune",
    "volumes.clone",
    "volumes.export",
    "volumes.import",
    "volumes.importHostPath",
    // networks
    "networks.list",
    "networks.create",
    "networks.remove",
    "networks.connect",
    "networks.disconnect",
    // pods
    "pods.list",
    "pods.create",
    "pods.start",
    "pods.stop",
    "pods.restart",
    "pods.remove",
    // compose
    "compose.projects.list",
    "compose.up",
    "compose.down",
    "compose.restart",
    "compose.stop",
    "compose.start",
    "compose.logs.subscribe",
    "compose.logs.unsubscribe",
    // builds
    "builds.start",
    "builds.cancel",
    "builds.list",
    "builds.get",
    "builds.remove",
    "builds.unsubscribe",
    // events
    "events.subscribe",
    "events.unsubscribe",
];

/// Serviço de engine do daemon.
#[derive(Debug, Clone)]
pub struct EngineService {
    socket_path: String,
}

impl EngineService {
    /// Cria o serviço apontando para o socket do Podman (sem conectar ainda).
    pub fn new(socket_path: impl Into<String>) -> Self {
        Self {
            socket_path: socket_path.into(),
        }
    }

    /// Socket Libpod configurado.
    pub fn socket_path(&self) -> &str {
        &self.socket_path
    }
}

impl RpcService for EngineService {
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
    fn stub_owns_engine_methods_and_reports_not_implemented() {
        let service = EngineService::new("/run/user/1000/podman/podman.sock");
        assert_eq!(service.socket_path(), "/run/user/1000/podman/podman.sock");
        assert!(service.owns("containers.list"));
        assert!(service.owns("images.pull"));
        assert!(service.owns("events.subscribe"));
        assert!(!service.owns("machines.list"));
        let ctx = CallContext::default();
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("rt");
        rt.block_on(async {
            let result = service.handle("containers.list", Value::Null, &ctx).await;
            assert!(
                matches!(result, Some(Err(err)) if err.error_code() == "PODSTACK_NOT_IMPLEMENTED")
            );
            let result = service.handle("machines.list", Value::Null, &ctx).await;
            assert!(result.is_none());
        });
    }
}
