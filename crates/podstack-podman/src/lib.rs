// SPDX-License-Identifier: GPL-3.0-or-later
//! Domínio de engine (containers, imagens, volumes, redes, pods, Compose,
//! builds, eventos) do daemon.
//!
//! [`EngineService`] fala diretamente com a API Libpod do Podman sobre Unix
//! socket (rootless/rootful local, sem TCP) e implementa o contrato JSON-RPC
//! documentado em `docs/port/10-engine.md` e `docs/port/12-cli.md`, com duas
//! adaptações descritas em `docs/port/10-engine.md`:
//!
//! - o daemon atual responde **uma** resposta por requisição; métodos
//!   `*.subscribe`/streams (`logs`, `stats`, `events`, `pull`, `push`,
//!   `builds.start`, `compose.logs`) fazem coleta limitada por tempo/linhas e
//!   devolvem um resultado estruturado em vez de notificações;
//! - a exposição LAN funciona em modo "sem helper": valida, força
//!   `0.0.0.0` quando pedido e devolve instruções de firewall, sem executar
//!   operações privilegiadas.

mod archive;
mod builds;
mod client;
mod compose;
mod containers;
mod events;
mod exec;
mod files;
mod images;
mod logs;
mod networks;
mod pods;
mod system;
mod util;
mod volumes;

use builds::{BuildControl, BuildStore};
use client::LibpodClient;
use compose::ComposeProvider;
use podstack_protocol::{CallContext, RpcError, RpcService};
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use util::params_object;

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
    "builds.prune",
    "builds.unsubscribe",
    // system
    "system.df",
    "system.stats.subscribe",
    "system.stats.unsubscribe",
    // events
    "events.subscribe",
    "events.unsubscribe",
];

/// Estado compartilhado do serviço de engine.
pub(crate) struct Inner {
    pub(crate) client: LibpodClient,
    pub(crate) builds: Mutex<BuildStore>,
    pub(crate) active_builds: Mutex<HashMap<String, Arc<BuildControl>>>,
    pub(crate) compose_provider: Mutex<Option<ComposeProvider>>,
    pub(crate) compose_locks: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
    pub(crate) next_id: AtomicU64,
}

impl Inner {
    pub(crate) fn next_subscription_id(&self, prefix: &str) -> String {
        let seq = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        format!("{prefix}-{}-{seq}", util::unix_seconds())
    }

    pub(crate) fn compose_lock(&self, project_path: &str) -> Arc<tokio::sync::Mutex<()>> {
        let key = PathBuf::from(project_path);
        let mut locks = match self.compose_locks.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        locks
            .entry(key)
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }
}

/// Serviço de engine do daemon.
#[derive(Clone)]
pub struct EngineService {
    socket_path: String,
    inner: Arc<Inner>,
}

impl std::fmt::Debug for EngineService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineService")
            .field("socket_path", &self.socket_path)
            .finish()
    }
}

impl EngineService {
    /// Cria o serviço apontando para o socket do Podman (sem conectar ainda).
    pub fn new(socket_path: impl Into<String>) -> Self {
        let socket_path = socket_path.into();
        Self {
            inner: Arc::new(Inner {
                client: LibpodClient::new(socket_path.clone()),
                builds: Mutex::new(BuildStore::default()),
                active_builds: Mutex::new(HashMap::new()),
                compose_provider: Mutex::new(None),
                compose_locks: Mutex::new(HashMap::new()),
                next_id: AtomicU64::new(0),
            }),
            socket_path,
        }
    }

    /// Socket Libpod configurado.
    pub fn socket_path(&self) -> &str {
        &self.socket_path
    }
}

async fn dispatch(inner: &Arc<Inner>, method: &str, params: &Value) -> Result<Value, RpcError> {
    match method {
        // containers
        "containers.list" => containers::list(inner, params).await,
        "containers.get" => containers::get(inner, params).await,
        "containers.inspect" => containers::inspect(inner, params).await,
        "containers.create" => containers::create(inner, params).await,
        "containers.duplicate" => containers::duplicate(inner, params).await,
        "containers.exposeLan" => containers::expose_lan(inner, params).await,
        "containers.start" => containers::lifecycle(inner, "start", params).await,
        "containers.stop" => containers::lifecycle(inner, "stop", params).await,
        "containers.restart" => containers::lifecycle(inner, "restart", params).await,
        "containers.pause" => containers::lifecycle(inner, "pause", params).await,
        "containers.unpause" => containers::lifecycle(inner, "unpause", params).await,
        "containers.kill" => containers::lifecycle(inner, "kill", params).await,
        "containers.remove" => containers::lifecycle(inner, "remove", params).await,
        "containers.rename" => containers::rename(inner, params).await,
        "containers.checkpoint" => containers::lifecycle(inner, "checkpoint", params).await,
        "containers.restore" => containers::lifecycle(inner, "restore", params).await,
        "containers.top" => containers::top(inner, params).await,
        "containers.changes" => containers::changes(inner, params).await,
        "containers.export" => containers::export(inner, params).await,
        "containers.commit" => containers::commit(inner, params).await,
        "containers.exec" => exec::exec(inner, params).await,
        "containers.files.list" => files::list(inner, params).await,
        "containers.files.download" => files::download(inner, params).await,
        "containers.files.upload" => files::upload(inner, params).await,
        "containers.logs.subscribe" => logs::logs_subscribe(inner, params).await,
        "containers.logs.unsubscribe" => logs::unsubscribe(inner, params, "logs").await,
        "containers.stats.subscribe" => logs::stats_subscribe(inner, params).await,
        "containers.stats.unsubscribe" => logs::unsubscribe(inner, params, "stats").await,
        // images
        "images.list" => images::list(inner, params).await,
        "images.get" | "images.inspect" => images::inspect(inner, params).await,
        "images.history" => images::history(inner, params).await,
        "images.remove" => images::remove(inner, params).await,
        "images.prune" => images::prune(inner, params).await,
        "images.tag" => images::tag(inner, params, true).await,
        "images.untag" => images::tag(inner, params, false).await,
        "images.pull" => images::pull(inner, params).await,
        "images.push" => images::push(inner, params).await,
        "images.export" => images::export(inner, params).await,
        "images.load" => images::load(inner, params).await,
        "images.pull.unsubscribe" | "images.push.unsubscribe" => {
            images::unsubscribe(inner, params, method).await
        }
        // volumes
        "volumes.list" => volumes::list(inner, params).await,
        "volumes.create" => volumes::create(inner, params).await,
        "volumes.remove" => volumes::remove(inner, params).await,
        "volumes.prune" => volumes::prune(inner, params).await,
        "volumes.clone" => volumes::clone(inner, params).await,
        "volumes.export" => volumes::export(inner, params).await,
        "volumes.import" => volumes::import(inner, params).await,
        "volumes.importHostPath" => volumes::import_host_path(inner, params).await,
        // networks
        "networks.list" => networks::list(inner, params).await,
        "networks.create" => networks::create(inner, params).await,
        "networks.remove" => networks::remove(inner, params).await,
        "networks.connect" => networks::connect(inner, params).await,
        "networks.disconnect" => networks::disconnect(inner, params).await,
        // pods
        "pods.list" => pods::list(inner, params).await,
        "pods.create" => pods::create(inner, params).await,
        "pods.start" => pods::action(inner, "start", params).await,
        "pods.stop" => pods::action(inner, "stop", params).await,
        "pods.restart" => pods::action(inner, "restart", params).await,
        "pods.remove" => pods::remove(inner, params).await,
        // compose
        "compose.projects.list" => compose::projects_list(inner, params).await,
        "compose.up" => compose::action(inner, "up", params).await,
        "compose.down" => compose::action(inner, "down", params).await,
        "compose.restart" => compose::action(inner, "restart", params).await,
        "compose.stop" => compose::action(inner, "stop", params).await,
        "compose.start" => compose::action(inner, "start", params).await,
        "compose.logs.subscribe" => compose::logs_subscribe(inner, params).await,
        "compose.logs.unsubscribe" => logs::unsubscribe(inner, params, "compose-logs").await,
        // builds
        "builds.start" => builds::start(inner, params).await,
        "builds.cancel" => builds::cancel(inner, params).await,
        "builds.list" => builds::list(inner, params).await,
        "builds.get" => builds::get(inner, params).await,
        "builds.remove" => builds::remove(inner, params).await,
        "builds.prune" => builds::prune(inner, params).await,
        "builds.unsubscribe" => builds::unsubscribe(inner, params).await,
        // system
        "system.df" => system::df(inner, params).await,
        "system.stats.subscribe" => system::stats_subscribe(inner, params).await,
        "system.stats.unsubscribe" => system::stats_unsubscribe(inner, params).await,
        // events
        "events.subscribe" => events::subscribe(inner, params).await,
        "events.unsubscribe" => logs::unsubscribe(inner, params, "events").await,
        _ => Err(RpcError::not_implemented(method)),
    }
}

impl RpcService for EngineService {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        _ctx: &'a CallContext,
    ) -> Pin<Box<dyn Future<Output = Option<Result<Value, RpcError>>> + Send + 'a>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            if !METHODS.contains(&method) {
                return None;
            }
            let params = params_object(&params);
            Some(dispatch(&inner, method, &params).await)
        })
    }

    fn methods(&self) -> &'static [&'static str] {
        METHODS
    }
}
