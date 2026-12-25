// SPDX-License-Identifier: GPL-3.0-or-later
//! Domínio de máquinas virtuais Linux (QEMU/KVM) do PodStack.
//!
//! [`MachinesService`] implementa [`RpcService`] sobre [`manager::Manager`]
//! preservando a interface congelada (`new`, `with_data_dir`, `RpcService`,
//! [`METHODS`]).
mod archive;
mod cloudinit;
mod distro;
mod error;
mod manager;
mod model;
mod qemu;
mod qmp;
mod ssh;
mod store;
mod util;
mod virtiofs;

pub use model::{DistroImage, MachineMeta, MachineMount, MachinePort, MachineSnapshot};

use manager::{CreateRequest, Manager, UpdateRequest};
use podstack_protocol::{CallContext, RpcError, RpcService};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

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
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct JobRecord {
    job_id: String,
    operation_id: String,
    kind: String,
    status: String,
    stage: String,
    progress: i32,
    result: Option<Value>,
    machine: Option<Value>,
    error: Option<Value>,
}

struct Inner {
    manager: Manager,
    jobs: Mutex<HashMap<String, Arc<AtomicBool>>>,
    job_records: Mutex<HashMap<String, JobRecord>>,
}

impl Inner {
    fn new(manager: Manager) -> Self {
        let _ = manager.reconcile();
        Self {
            manager,
            jobs: Mutex::new(HashMap::new()),
            job_records: Mutex::new(HashMap::new()),
        }
    }
}

/// Serviço de máquinas do daemon.
#[derive(Clone)]
pub struct MachinesService {
    data_dir: Option<String>,
    inner: Arc<Inner>,
}

impl std::fmt::Debug for MachinesService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MachinesService")
            .field("data_dir", &self.data_dir)
            .finish()
    }
}

impl Default for MachinesService {
    fn default() -> Self {
        Self::new()
    }
}

impl MachinesService {
    /// Cria o serviço usando `paths::data_dir().join("machines")`.
    pub fn new() -> Self {
        let dir = podstack_core::paths::data_dir().join("machines");
        Self::with_dir(dir)
    }

    /// Cria o serviço com diretório de dados explícito.
    pub fn with_data_dir(data_dir: impl Into<String>) -> Self {
        let data_dir = data_dir.into();
        Self::with_dir(PathBuf::from(&data_dir))
    }

    fn with_dir(dir: PathBuf) -> Self {
        let manager = Manager::new(dir.clone());
        Self {
            data_dir: Some(dir.to_string_lossy().into_owned()),
            inner: Arc::new(Inner::new(manager)),
        }
    }

    pub fn data_dir(&self) -> Option<&str> {
        self.data_dir.as_deref()
    }

    fn manager(&self) -> &Manager {
        &self.inner.manager
    }
}

struct BlockingJoin<T> {
    state: Arc<Mutex<BlockingJoinState<T>>>,
}

struct BlockingJoinState<T> {
    result: Option<Result<T, String>>,
    waker: Option<Waker>,
}

impl<T> Future for BlockingJoin<T> {
    type Output = Result<T, String>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(result) = state.result.take() {
            return Poll::Ready(result);
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

/// Executa trabalho síncrono de máquina (SSH/SCP/QEMU/qemu-img) em thread
/// dedicada, devolvendo um Future que acorda o executor Tokio ao terminar.
fn spawn_machine_blocking<F, T>(job: F) -> BlockingJoin<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let state = Arc::new(Mutex::new(BlockingJoinState {
        result: None,
        waker: None,
    }));
    let thread_state = Arc::clone(&state);
    let spawned = std::thread::Builder::new()
        .name("podstack-machine-op".into())
        .spawn(move || {
            let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)) {
                Ok(value) => Ok(value),
                Err(payload) => {
                    let detail = payload
                        .downcast_ref::<&str>()
                        .map(|s| (*s).to_string())
                        .or_else(|| payload.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "panic".to_string());
                    Err(format!("panic na operação de máquina: {detail}"))
                }
            };
            let waker = {
                let mut guard = match thread_state.lock() {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
                guard.result = Some(result);
                guard.waker.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        });
    if let Err(err) = spawned {
        let mut guard = match state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.result = Some(Err(format!("falha ao criar thread de máquina: {err}")));
    }
    BlockingJoin { state }
}

fn json_value_matches(value: &Value, needle: &str) -> bool {
    match value {
        Value::String(text) => text.to_lowercase().contains(needle),
        Value::Number(number) => number.to_string().contains(needle),
        Value::Array(items) => items.iter().any(|item| json_value_matches(item, needle)),
        Value::Object(map) => map.values().any(|item| json_value_matches(item, needle)),
        _ => false,
    }
}

fn parse_obj(params: &Value) -> Result<Map<String, Value>, RpcError> {
    match params {
        Value::Object(map) => Ok(map.clone()),
        Value::Null => Ok(Map::new()),
        _ => Err(error::invalid_params(
            "Os parâmetros devem ser um objeto JSON.",
            "",
        )),
    }
}

fn req_str(map: &Map<String, Value>, key: &str, message: &str) -> Result<String, RpcError> {
    match map.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.trim().to_string()),
        Some(Value::String(_)) | None | Some(Value::Null) => {
            Err(error::invalid_params(message, key))
        }
        _ => Err(error::invalid_params(message, key)),
    }
}

fn opt_str(map: &Map<String, Value>, key: &str) -> Result<Option<String>, RpcError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        _ => Err(error::invalid_params(
            format!("O campo {key} deve ser uma string."),
            key,
        )),
    }
}

fn opt_bool(map: &Map<String, Value>, key: &str, default: bool) -> Result<bool, RpcError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(error::invalid_params(
            format!("O campo {key} deve ser booleano."),
            key,
        )),
    }
}

fn req_bool(map: &Map<String, Value>, key: &str) -> Result<bool, RpcError> {
    match map.get(key) {
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(error::invalid_params(
            format!("O campo {key} deve ser booleano."),
            key,
        )),
    }
}

fn opt_i64(map: &Map<String, Value>, key: &str) -> Result<Option<i64>, RpcError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .or_else(|| v.as_u64().and_then(|n| i64::try_from(n).ok()))
            .map(Some)
            .ok_or_else(|| {
                error::invalid_params(format!("O campo {key} deve ser um inteiro."), key)
            }),
    }
}

fn opt_u32(map: &Map<String, Value>, key: &str) -> Result<Option<u32>, RpcError> {
    let Some(n) = opt_i64(map, key)? else {
        return Ok(None);
    };
    if n < 0 || n > u32::MAX as i64 {
        return Err(error::invalid_params(
            format!("O campo {key} deve ser um inteiro positivo."),
            key,
        ));
    }
    Ok(Some(n as u32))
}

fn req_u16_num(map: &Map<String, Value>, key: &str) -> Result<u16, RpcError> {
    let n = opt_i64(map, key)?
        .ok_or_else(|| error::invalid_params(format!("Informe o campo {key}."), key))?;
    if !(1..=65535).contains(&n) {
        return Err(error::invalid_params(
            format!("O campo {key} deve estar entre 1 e 65535."),
            n.to_string(),
        ));
    }
    Ok(n as u16)
}

fn parse_ports(value: Option<&Value>) -> Result<Vec<MachinePort>, RpcError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let array = value
        .as_array()
        .ok_or_else(|| error::invalid_params("ports deve ser um array de objetos.", "ports"))?;
    let mut ports = Vec::new();
    for item in array {
        let obj = item
            .as_object()
            .ok_or_else(|| error::invalid_params("Cada porta deve ser um objeto.", "ports"))?;
        let id = match obj.get("id") {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => s.clone(),
            _ => return Err(error::invalid_params("id de porta inválido.", "id")),
        };
        let host_port = req_u16_num(obj, "hostPort")?;
        let guest_port = req_u16_num(obj, "guestPort")?;
        let protocol = match obj.get("protocol") {
            None | Some(Value::Null) => "tcp".to_string(),
            Some(Value::String(s)) => s.clone(),
            _ => {
                return Err(error::invalid_params(
                    "protocolo de porta inválido.",
                    "protocol",
                ))
            }
        };
        let expose_lan = opt_bool(obj, "exposeLan", false)?;
        let label = match obj.get("label") {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => s.clone(),
            _ => return Err(error::invalid_params("label de porta inválido.", "label")),
        };
        ports.push(MachinePort {
            id,
            host_port,
            guest_port,
            protocol,
            expose_lan,
            label,
        });
    }
    Ok(ports)
}

fn parse_mounts(value: Option<&Value>) -> Result<Vec<MachineMount>, RpcError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let array = value
        .as_array()
        .ok_or_else(|| error::invalid_params("mounts deve ser um array de objetos.", "mounts"))?;
    let mut mounts = Vec::new();
    for item in array {
        let obj = item
            .as_object()
            .ok_or_else(|| error::invalid_params("Cada mount deve ser um objeto.", "mounts"))?;
        let source = req_str(obj, "source", "Informe o source do mount.")?;
        let target = req_str(obj, "target", "Informe o target do mount.")?;
        let read_only = opt_bool(obj, "readOnly", false)?;
        let tag = opt_str(obj, "tag")?.unwrap_or_default();
        let id = opt_str(obj, "id")?.unwrap_or_default();
        mounts.push(MachineMount {
            id,
            source,
            target,
            read_only,
            tag,
        });
    }
    Ok(mounts)
}

fn config_machine_defaults() -> Map<String, Value> {
    let path = podstack_core::paths::config_file();
    let Ok(bytes) = fs::read(path) else {
        return Map::new();
    };
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

impl Inner {
    fn update_job(&self, job_id: &str, f: impl FnOnce(&mut JobRecord)) {
        let mut records = self.job_records.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(record) = records.get_mut(job_id) {
            f(record);
        }
    }

    fn finish_job(&self, job_id: &str, result: Result<Value, RpcError>) {
        {
            let mut active = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            active.remove(job_id);
        }
        self.update_job(job_id, |record| match result {
            Ok(value) => {
                record.status = "succeeded".into();
                record.stage = "done".into();
                record.progress = 100;
                record.machine = value.get("machine").cloned();
                record.result = Some(value);
                record.error = None;
            }
            Err(err) => {
                let cancelled = err.code == podstack_protocol::codes::PODSTACK_CANCELLED;
                record.status = if cancelled {
                    "cancelled".into()
                } else {
                    "failed".into()
                };
                record.error = Some(json!({
                    "code": err.error_code(),
                    "message": err.message,
                    "data": err.data,
                }));
            }
        });
    }
}

fn start_job(
    inner: &Arc<Inner>,
    kind: &str,
    run: impl FnOnce(&Manager, &AtomicBool, &dyn Fn(&str, i32)) -> Result<Value, RpcError>
        + Send
        + 'static,
) -> Result<Value, RpcError> {
    let job_id = util::fresh_id(&format!("machine-{kind}"));
    let subscription_id = util::fresh_id("sub");
    let operation_id = util::fresh_id("op");
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut active = inner.jobs.lock().unwrap_or_else(|e| e.into_inner());
        active.insert(job_id.clone(), Arc::clone(&cancel));
    }
    {
        let mut records = inner.job_records.lock().unwrap_or_else(|e| e.into_inner());
        records.insert(
            job_id.clone(),
            JobRecord {
                job_id: job_id.clone(),
                operation_id: operation_id.clone(),
                kind: kind.to_string(),
                status: "queued".into(),
                stage: "queued".into(),
                progress: 0,
                result: None,
                machine: None,
                error: None,
            },
        );
    }
    let thread_inner = Arc::clone(inner);
    let thread_job = job_id.clone();
    let thread_cancel = Arc::clone(&cancel);
    std::thread::spawn(move || {
        thread_inner.update_job(&thread_job, |r| {
            r.status = "running".into();
        });
        let progress_inner = Arc::clone(&thread_inner);
        let progress_job = thread_job.clone();
        let progress = move |stage: &str, value: i32| {
            progress_inner.update_job(&progress_job, |r| {
                r.stage = stage.to_string();
                r.progress = value.clamp(0, 100);
            });
        };
        let manager = thread_inner.manager.clone();
        let result = run(&manager, &thread_cancel, &progress);
        thread_inner.finish_job(&thread_job, result);
    });
    Ok(json!({
        "jobId": job_id,
        "subscriptionId": subscription_id,
        "operationId": operation_id,
        "status": "queued",
    }))
}

impl MachinesService {
    fn dispatch(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let map = parse_obj(&params)?;
        self.dispatch_inner(method, &map)
    }

    fn dispatch_inner(&self, method: &str, map: &Map<String, Value>) -> Result<Value, RpcError> {
        let manager = self.manager();
        match method {
            "machines.distros" => {
                let items = distro::list(manager.data_dir());
                Ok(json!({ "items": items }))
            }
            "machines.list" => {
                let filter = map
                    .get("filter")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_lowercase();
                let limit = map.get("limit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
                let offset = map
                    .get("offset")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .max(0) as usize;
                let mut items: Vec<Value> = manager.list()?.iter().map(|m| m.to_json()).collect();
                if !filter.is_empty() {
                    items.retain(|item| json_value_matches(item, &filter));
                }
                let total = items.len();
                let items: Vec<Value> = items
                    .into_iter()
                    .skip(offset)
                    .take(if limit == 0 {
                        usize::MAX
                    } else {
                        limit.min(1000)
                    })
                    .collect();
                Ok(json!({ "items": items, "total": total }))
            }
            "machines.get" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                match manager.get(&id) {
                    Ok(meta) => Ok(meta.to_json()),
                    Err(err) if err.code == podstack_protocol::codes::PODSTACK_NOT_FOUND => {
                        let records = self
                            .inner
                            .job_records
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        if let Some(record) = records.get(&id) {
                            return Ok(serde_json::to_value(record).unwrap_or_else(|_| json!({})));
                        }
                        Err(err)
                    }
                    Err(err) => Err(err),
                }
            }
            "machines.create" => self.handle_create(map),
            "machines.cancel" => {
                let job_id = req_str(map, "jobId", "Informe o job da machine.")?;
                let active = self.inner.jobs.lock().unwrap_or_else(|e| e.into_inner());
                let Some(flag) = active.get(&job_id) else {
                    return Err(error::not_found(
                        "Job de machine não está em execução.",
                        job_id,
                    ));
                };
                flag.store(true, Ordering::Relaxed);
                Ok(json!({ "jobId": job_id, "cancelled": true }))
            }
            "machines.export" => self.handle_export(map),
            "machines.import" => self.handle_import(map),
            "machines.clone" => self.handle_clone(map),
            "machines.rename" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let name = req_str(map, "name", "Informe o novo nome da machine.")?;
                Ok(manager.rename(&id, &name)?.to_json())
            }
            "machines.delete" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let force = opt_bool(map, "force", false)?;
                manager.delete(&id, force)?;
                Ok(json!({ "deleted": true }))
            }
            "machines.start" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                Ok(manager.start(&id)?.to_json())
            }
            "machines.stop" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let force = opt_bool(map, "force", false)?;
                Ok(manager.stop(&id, force)?.to_json())
            }
            "machines.restart" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let force = opt_bool(map, "force", false)?;
                Ok(manager.restart(&id, force)?.to_json())
            }
            "machines.update" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let req = UpdateRequest {
                    cpus: opt_u32(map, "cpus")?,
                    memory_bytes: opt_i64(map, "memoryBytes")?,
                    disk_bytes: opt_i64(map, "diskBytes")?,
                    forward_ssh_agent: match map.get("forwardSshAgent") {
                        None | Some(Value::Null) => None,
                        Some(Value::Bool(b)) => Some(*b),
                        _ => {
                            return Err(error::invalid_params(
                                "O campo forwardSshAgent deve ser booleano.",
                                "forwardSshAgent",
                            ))
                        }
                    },
                };
                Ok(manager.update(&id, &req)?.to_json())
            }
            "machines.default" => {
                if let Some(value) = map.get("name") {
                    if !value.is_null() {
                        let name = match value {
                            Value::String(s) if !s.trim().is_empty() => s.trim().to_string(),
                            _ => {
                                return Err(error::invalid_params(
                                    "O nome da machine default é inválido.",
                                    "name",
                                ))
                            }
                        };
                        manager.set_default_machine(Some(&name))?;
                    }
                }
                let name = manager.default_machine()?;
                Ok(json!({ "name": name }))
            }
            "machines.logs" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let tail = opt_i64(map, "tail")?;
                let lines = manager.logs(&id, tail)?;
                Ok(json!({ "lines": lines }))
            }
            "machines.console.read" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let tail_bytes = opt_i64(map, "tailBytes")?;
                let (id, data) = manager.console_read(&id, tail_bytes)?;
                Ok(json!({ "id": id, "data": data }))
            }
            "machines.console" => {
                // Sem canal de notificações no transporte atual: leitura limitada
                // one-shot ou follow curto delimitado por `followSeconds`.
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let tail_bytes = opt_i64(map, "tailBytes")?;
                let follow = opt_bool(map, "follow", false)?;
                let follow_seconds = match map.get("followSeconds") {
                    None | Some(Value::Null) => {
                        if follow {
                            10.0
                        } else {
                            0.0
                        }
                    }
                    Some(value) => value
                        .as_f64()
                        .or_else(|| value.as_u64().map(|n| n as f64))
                        .ok_or_else(|| {
                            error::invalid_params(
                                "O campo followSeconds deve ser numérico.",
                                "followSeconds",
                            )
                        })?,
                };
                if !follow_seconds.is_finite() || follow_seconds < 0.0 {
                    return Err(error::invalid_params(
                        "followSeconds deve ser um número não negativo.",
                        "followSeconds",
                    ));
                }
                let (id, data) = if follow_seconds > 0.0 {
                    manager.console_read_follow(&id, tail_bytes, follow_seconds)?
                } else {
                    manager.console_read(&id, tail_bytes)?
                };
                Ok(json!({ "id": id, "data": data }))
            }
            "machines.ssh" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                Ok(manager.ssh_info(&id)?.to_json())
            }
            "machines.exec" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let command_value = map.get("command").ok_or_else(|| {
                    error::invalid_params("Informe o comando a executar na machine.", "command[]")
                })?;
                let array = command_value.as_array().ok_or_else(|| {
                    error::invalid_params("command deve ser um array de strings.", "command[]")
                })?;
                let mut command = Vec::new();
                for item in array {
                    let Some(s) = item.as_str() else {
                        return Err(error::invalid_params(
                            "command deve ser um array de strings.",
                            "command[]",
                        ));
                    };
                    command.push(s.to_string());
                }
                let user = opt_str(map, "user")?;
                let workdir = opt_str(map, "workDir")?;
                let timeout_seconds = match opt_i64(map, "timeoutSeconds")? {
                    None => 30u64,
                    Some(n) if (1..=120).contains(&n) => n as u64,
                    Some(n) => {
                        return Err(error::invalid_params(
                            "timeoutSeconds deve estar entre 1 e 120.",
                            n.to_string(),
                        ))
                    }
                };
                let meta = manager.get(&id)?;
                ssh::exec_remote(
                    &meta,
                    &command,
                    user.as_deref(),
                    workdir.as_deref(),
                    timeout_seconds,
                )
            }
            "machines.files.list" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let path = opt_str(map, "path")?.unwrap_or_else(|| "/".into());
                let meta = manager.get(&id)?;
                ssh::files_list(&meta, &path)
            }
            "machines.files.download" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let path = req_str(map, "path", "Informe o caminho remoto.")?;
                let destination =
                    req_str(map, "destination", "Informe o caminho local de destino.")?;
                let meta = manager.get(&id)?;
                ssh::files_download(&meta, &path, &destination)
            }
            "machines.files.upload" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let path = req_str(map, "path", "Informe o caminho remoto.")?;
                let source_path = req_str(map, "sourcePath", "Informe o caminho local de origem.")?;
                let meta = manager.get(&id)?;
                ssh::files_upload(&meta, &path, &source_path)
            }
            "machines.ports.list" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let meta = manager.get(&id)?;
                let items = manager.ports_list(&meta);
                Ok(json!({ "items": items }))
            }
            "machines.ports.set" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let ports_value = map.get("ports").ok_or_else(|| {
                    error::invalid_params("Informe a lista completa de portas em ports.", "ports")
                })?;
                let ports = parse_ports(Some(ports_value))?;
                Ok(manager.set_ports(&id, &ports)?.to_json())
            }
            "machines.serial.list" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                manager.serial_list(&id)
            }
            "machines.serial.attach" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let path = req_str(map, "path", "Informe o caminho da porta serial.")?;
                let meta = manager.get(&id)?;
                let mut paths = meta.serial_ports.clone();
                if !paths.contains(&path) {
                    paths.push(path);
                }
                Ok(manager.set_serial_ports(&id, paths)?.to_json())
            }
            "machines.serial.detach" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let path = req_str(map, "path", "Informe o caminho da porta serial.")?;
                let meta = manager.get(&id)?;
                let paths: Vec<String> = meta
                    .serial_ports
                    .into_iter()
                    .filter(|p| p != &path)
                    .collect();
                Ok(manager.set_serial_ports(&id, paths)?.to_json())
            }
            "machines.usb.list" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                manager.usb_list(&id)
            }
            "machines.usb.attach" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let bus = opt_i64(map, "bus")?.unwrap_or(0) as i32;
                let address = opt_i64(map, "address")?.unwrap_or(0) as i32;
                let meta = manager.get(&id)?;
                let mut devices: Vec<(i32, i32)> = meta
                    .usb_devices
                    .iter()
                    .map(|d| (d.bus, d.address))
                    .collect();
                if !devices.contains(&(bus, address)) {
                    devices.push((bus, address));
                }
                Ok(manager.set_usb_devices(&id, devices)?.to_json())
            }
            "machines.usb.detach" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let bus = opt_i64(map, "bus")?.unwrap_or(0) as i32;
                let address = opt_i64(map, "address")?.unwrap_or(0) as i32;
                let meta = manager.get(&id)?;
                let devices: Vec<(i32, i32)> = meta
                    .usb_devices
                    .iter()
                    .filter(|d| d.bus != bus || d.address != address)
                    .map(|d| (d.bus, d.address))
                    .collect();
                Ok(manager.set_usb_devices(&id, devices)?.to_json())
            }
            "machines.audio.set" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let enabled = req_bool(map, "enabled")?;
                Ok(manager.set_audio_enabled(&id, enabled)?.to_json())
            }
            "machines.snapshots.list" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let items = manager.snapshots_list(&id)?;
                Ok(json!({ "items": items }))
            }
            "machines.snapshots.create" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let name = req_str(map, "name", "Informe o nome do snapshot.")?;
                Ok(serde_json::to_value(manager.snapshot_create(&id, &name)?)
                    .unwrap_or_else(|_| json!({})))
            }
            "machines.snapshots.restore" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let name = req_str(map, "name", "Informe o nome do snapshot.")?;
                Ok(manager.snapshot_restore(&id, &name)?.to_json())
            }
            "machines.snapshots.remove" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                let name = req_str(map, "name", "Informe o nome do snapshot.")?;
                manager.snapshot_remove(&id, &name)?;
                Ok(json!({ "removed": true }))
            }
            "machines.stats" => {
                let id = req_str(map, "id", "Informe o identificador da machine.")?;
                manager.stats_once(&id)
            }
            other => Err(RpcError::not_implemented(other)),
        }
    }

    fn handle_create(&self, map: &Map<String, Value>) -> Result<Value, RpcError> {
        let cfg = config_machine_defaults();
        let name = req_str(map, "name", "Informe o nome da machine.")?;
        let distro_name = req_str(map, "distro", "Informe a distro da machine.")?;
        let version = opt_str(map, "version")?.unwrap_or_default();
        let arch = opt_str(map, "arch")?.unwrap_or_default();
        let cpus = match opt_u32(map, "cpus")? {
            Some(v) => Some(v),
            None => cfg
                .get("machines.cpus")
                .and_then(|v| v.as_u64())
                .map(|v| v as u32),
        };
        let memory_bytes = match opt_i64(map, "memoryBytes")? {
            Some(v) => Some(v),
            None => cfg.get("machines.memoryBytes").and_then(|v| v.as_i64()),
        };
        let disk_bytes = match opt_i64(map, "diskBytes")? {
            Some(v) => Some(v),
            None => cfg.get("machines.diskBytes").and_then(|v| v.as_i64()),
        };
        let user = opt_str(map, "user")?.unwrap_or_default();
        let password = opt_str(map, "password")?.unwrap_or_default();
        let user_data = opt_str(map, "userData")?.unwrap_or_default();
        let isolate_network = opt_bool(map, "isolateNetwork", false)?;
        let forward_ssh_agent = match map.get("forwardSshAgent") {
            None | Some(Value::Null) => cfg
                .get("machines.forwardSshAgent")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            Some(Value::Bool(b)) => *b,
            _ => {
                return Err(error::invalid_params(
                    "O campo forwardSshAgent deve ser booleano.",
                    "forwardSshAgent",
                ))
            }
        };
        let isolated = match map.get("isolated") {
            None | Some(Value::Null) => cfg
                .get("machines.isolated")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            Some(Value::Bool(b)) => *b,
            _ => {
                return Err(error::invalid_params(
                    "O campo isolated deve ser booleano.",
                    "isolated",
                ))
            }
        };
        let mounts = parse_mounts(map.get("mounts"))?;
        let req = CreateRequest {
            name,
            distro: distro_name,
            version,
            arch,
            cpus,
            memory_bytes,
            disk_bytes,
            user,
            password,
            user_data,
            isolate_network,
            forward_ssh_agent,
            mounts,
            isolated,
        };
        let manager = self.manager();
        let (arch, _) = manager.validate_create(&req)?;
        let mut spec = req.distro.clone();
        if !req.version.trim().is_empty() && !spec.contains(':') {
            spec = format!("{spec}:{}", req.version.trim());
        }
        distro::resolve(manager.data_dir(), &spec, &arch)?;
        let existing = manager.existing()?;
        if existing.iter().any(|m| m.name == req.name) {
            return Err(error::conflict_hint(
                "Já existe uma machine com esse nome.",
                &req.name,
                "Escolha outro nome.",
            ));
        }
        let inner = Arc::clone(&self.inner);
        start_job(&inner, "create", move |mgr, cancel, progress| {
            let meta = mgr.create(&req, progress, Some(cancel))?;
            Ok(json!({ "machine": meta.to_json() }))
        })
    }

    fn handle_export(&self, map: &Map<String, Value>) -> Result<Value, RpcError> {
        let id = req_str(map, "id", "Informe o identificador da machine.")?;
        let path = req_str(map, "path", "Informe o arquivo de destino do export.")?;
        if !Path::new(&path).is_absolute() {
            return Err(error::invalid_params(
                "O arquivo de export precisa ser absoluto.",
                path,
            ));
        }
        let force = opt_bool(map, "force", false)?;
        let _ = self.manager().get(&id)?;
        let inner = Arc::clone(&self.inner);
        start_job(&inner, "export", move |mgr, cancel, progress| {
            let meta = mgr.export(&id, &path, force, progress, Some(cancel))?;
            Ok(json!({ "path": path, "machine": meta.to_json() }))
        })
    }

    fn handle_clone(&self, map: &Map<String, Value>) -> Result<Value, RpcError> {
        let id = req_str(map, "id", "Informe o identificador da machine.")?;
        let name = req_str(map, "name", "Informe o nome da machine clonada.")?;
        if !util::valid_machine_name(&name) {
            return Err(error::invalid_params_hint(
                "Nome de machine inválido.",
                &name,
                "Use 1..63 caracteres [a-z0-9-].",
            ));
        }
        let manager = self.manager();
        let source = manager.get(&id)?;
        if source.is_transition() {
            return Err(error::conflict(
                "A machine está em transição; tente novamente.",
                &source.id,
            ));
        }
        if manager.list()?.iter().any(|m| m.name == name) {
            return Err(error::conflict_hint(
                "Já existe uma machine com esse nome.",
                &name,
                "Escolha outro nome.",
            ));
        }
        let inner = Arc::clone(&self.inner);
        let job_name = name.clone();
        start_job(&inner, "clone", move |mgr, cancel, progress| {
            let meta = mgr.clone_machine(&id, &name, progress, Some(cancel))?;
            Ok(json!({ "name": job_name, "machine": meta.to_json() }))
        })
    }

    fn handle_import(&self, map: &Map<String, Value>) -> Result<Value, RpcError> {
        let path = req_str(map, "path", "Informe o arquivo de machine existente.")?;
        let path_obj = Path::new(&path);
        if !path_obj.is_absolute() {
            return Err(error::invalid_params(
                "Informe um arquivo de machine existente.",
                path,
            ));
        }
        let lm = path_obj.symlink_metadata().map_err(|_| {
            error::invalid_params("Informe um arquivo de machine existente.", &path)
        })?;
        if lm.file_type().is_symlink() || !lm.is_file() {
            return Err(error::invalid_params(
                "Informe um arquivo de machine existente.",
                path,
            ));
        }
        let name = opt_str(map, "name")?.unwrap_or_default();
        if !name.trim().is_empty() && !util::valid_machine_name(name.trim()) {
            return Err(error::invalid_params_hint(
                "Nome de machine inválido.",
                name.trim(),
                "Use 1..63 caracteres [a-z0-9-].",
            ));
        }
        let force = opt_bool(map, "force", false)?;
        let inner = Arc::clone(&self.inner);
        start_job(&inner, "import", move |mgr, cancel, progress| {
            let meta = mgr.import(&path, &name, force, progress, Some(cancel))?;
            Ok(json!({ "machine": meta.to_json() }))
        })
    }
}

impl RpcService for MachinesService {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        _ctx: &'a CallContext,
    ) -> Pin<Box<dyn Future<Output = Option<Result<Value, RpcError>>> + Send + 'a>> {
        if !METHODS.contains(&method) {
            return Box::pin(async { None });
        }
        let service = self.clone();
        let method_owned = method.to_string();
        Box::pin(async move {
            // Operações de máquina (SSH/SCP/QEMU/qemu-img) podem bloquear por
            // minutos; executar em thread dedicada para não travar workers Tokio.
            match spawn_machine_blocking(move || service.dispatch(&method_owned, params)).await {
                Ok(result) => Some(result),
                Err(err) => Some(Err(RpcError::internal(err))),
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
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvGuard {
        saved: Vec<(String, Option<String>)>,
    }

    impl EnvGuard {
        fn new() -> Self {
            Self { saved: Vec::new() }
        }
        fn set(&mut self, key: &str, value: &str) {
            if !self.saved.iter().any(|(k, _)| k == key) {
                self.saved.push((key.to_string(), std::env::var(key).ok()));
            }
            std::env::set_var(key, value);
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (key, value) in self.saved.drain(..) {
                match value {
                    Some(v) => std::env::set_var(&key, v),
                    None => std::env::remove_var(&key),
                }
            }
        }
    }

    fn write_exec(path: &Path, content: &str) {
        fs::write(path, content).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    const FAKE_QEMU: &str = r#"#!/usr/bin/env python3
import os, sys, json, socket, threading, signal, time
args = sys.argv[1:]
def arg(flag):
    return args[args.index(flag) + 1]
name = arg("-name")
mid = name.split("podstack:", 1)[1]
pidfile = arg("-pidfile")
qmp = None
for i, a in enumerate(args):
    if a == "-chardev" and i + 1 < len(args) and "id=qmp" in args[i + 1]:
        for part in args[i + 1].split(","):
            if part.startswith("path="):
                qmp = part.split("=", 1)[1]
serial = arg("-serial")
console = serial[len("file:"):] if serial.startswith("file:") else None
powerdown_flag = os.environ.get("FAKE_QEMU_POWERDOWN_FLAG")
if console:
    with open(console, "a") as f:
        f.write("fake qemu boot " + mid + "\n")
if qmp and os.path.exists(qmp):
    try: os.unlink(qmp)
    except OSError: pass
srv = None
if qmp:
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(qmp)
    srv.listen(8)
with open(pidfile, "w") as f:
    f.write(str(os.getpid()))
def cleanup():
    try:
        if srv: srv.close()
    except Exception: pass
    for p in (qmp, pidfile):
        if p and os.path.exists(p):
            try: os.unlink(p)
            except OSError: pass
def on_signal(signum, frame):
    cleanup()
    os._exit(0)
signal.signal(signal.SIGTERM, on_signal)
signal.signal(signal.SIGINT, on_signal)
def handle(conn):
    f = conn.makefile("rwb")
    try:
        f.write(b'{"QMP":{"version":{},"capabilities":[]}}\n'); f.flush()
        while True:
            line = f.readline()
            if not line: break
            try: req = json.loads(line.decode())
            except Exception: continue
            cmd = req.get("execute"); rid = req.get("id")
            resp = {"return": {}, "id": rid}
            if cmd == "query-status":
                resp = {"return": {"status": "running", "running": True}, "id": rid}
            elif cmd == "system_powerdown":
                if powerdown_flag and os.path.exists(powerdown_flag):
                    time.sleep(1.0)
                f.write((json.dumps(resp) + "\n").encode()); f.flush()
                cleanup(); os._exit(0)
            elif cmd == "quit":
                f.write((json.dumps(resp) + "\n").encode()); f.flush()
                cleanup(); os._exit(0)
            try:
                f.write((json.dumps(resp) + "\n").encode()); f.flush()
            except Exception:
                break
    finally:
        try: conn.close()
        except Exception: pass
while True:
    try:
        conn, _ = srv.accept()
        threading.Thread(target=handle, args=(conn,), daemon=True).start()
    except Exception:
        time.sleep(0.05)
"#;

    const FAKE_QEMU_IMG: &str = r#"#!/usr/bin/env python3
import os, sys, json, time, shutil
args = sys.argv[1:]
cmd = args[0] if args else ""
if cmd == "create":
    disk = args[-2]
    with open(disk, "wb") as f:
        f.write(b"fake-qcow2")
elif cmd == "convert":
    src, dst = args[-2], args[-1]
    shutil.copyfile(src, dst)
elif cmd == "resize":
    pass
elif cmd == "info":
    disk = args[-1]
    state = disk + ".snap.json"
    snaps = []
    if os.path.exists(state):
        try: snaps = json.load(open(state))
        except Exception: snaps = []
    print(json.dumps({"snapshots": snaps}))
elif cmd == "snapshot":
    action, name, disk = args[1], args[2], args[-1]
    state = disk + ".snap.json"
    snaps = []
    if os.path.exists(state):
        try: snaps = json.load(open(state))
        except Exception: snaps = []
    if action == "-c":
        snaps.append({"id": str(len(snaps)+1), "name": name, "vm-state-size": 0,
                      "date-sec": int(time.time()), "date-nsec": 0})
    elif action == "-d":
        snaps = [s for s in snaps if s.get("name") != name]
    json.dump(snaps, open(state, "w"))
"#;

    const FAKE_KEYGEN: &str = r#"#!/usr/bin/env python3
import os, sys
args = sys.argv[1:]
f = args[args.index("-f") + 1]
tag = os.path.basename(os.path.dirname(f))
with open(f, "w") as out:
    out.write("FAKE PRIVATE " + tag + "\n")
os.chmod(f, 0o600)
with open(f + ".pub", "w") as out:
    out.write("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFake " + tag + "\n")
os.chmod(f + ".pub", 0o644)
"#;

    const FAKE_SSH: &str = r#"#!/usr/bin/env python3
import sys
last = sys.argv[-1]
if "__PODSTACK_MEM__" in last:
    sys.stdout.write("cpu  10 2 3 100 5 1 0 0 0 0\n__PODSTACK_MEM__\nMemTotal: 2048 kB\nMemAvailable: 1024 kB\n__PODSTACK_NET__\n  eth0: 100 1 0 0 0 0 0 0 200 0 0 0 0 0 0 0\n__PODSTACK_DISK__\n   8 0 sda 1 0 2 0 3 0 4 0 0 0 0\n__PODSTACK_DF__\nFilesystem 1B-blocks Used Available Capacity Mounted on\n/dev/sda 1000 400 600 40% /\n")
elif last.startswith("ls "):
    print("total 4")
    print("drwxr-xr-x 2 root root 4096 2026-01-02 03:04 .")
    print("-rw-r--r-- 1 root root 12 2026-01-02 03:04 hello.txt")
else:
    print("RAN:" + last)
"#;

    const FAKE_SCP: &str = r#"#!/usr/bin/env python3
import os, sys
log = os.environ.get("FAKE_SCP_LOG")
if log:
    with open(log, "a") as f:
        f.write("|".join(sys.argv[1:]) + "\n")
"#;

    const FAKE_VIRTIOFSD: &str = r#"#!/usr/bin/env python3
import os, sys, socket, signal, time
args = sys.argv[1:]
sock_path = args[args.index("--socket-path") + 1]
if os.path.exists(sock_path):
    os.unlink(sock_path)
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.bind(sock_path)
s.listen(1)
def stop(signum, frame):
    try: s.close()
    except Exception: pass
    try: os.unlink(sock_path)
    except OSError: pass
    os._exit(0)
signal.signal(signal.SIGTERM, stop)
signal.signal(signal.SIGINT, stop)
while True:
    time.sleep(0.1)
"#;

    struct FakeSetup {
        root: tempfile::TempDir,
        data_dir: PathBuf,
        scp_log: PathBuf,
    }

    fn fake_process_alive(pid: i32) -> bool {
        let mut status = 0;
        // SAFETY: waitpid/kill sem ponteiros inválidos.
        let rc = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };
        if rc == pid {
            return false; // filho terminou e foi colhido
        }
        if rc == 0 {
            return true; // filho ainda vivo
        }
        let kill_rc = unsafe { libc::kill(pid, 0) };
        kill_rc == 0
    }

    fn fake_process_matches(pid: i32) -> bool {
        let Ok(cmdline) = fs::read(format!("/proc/{pid}/cmdline")) else {
            return false;
        };
        let text = String::from_utf8_lossy(&cmdline);
        text.contains("fake-qemu") || text.contains("fake-virtiofsd")
    }

    fn fake_pids_under_root(root: &Path) -> Vec<i32> {
        let marker = root.to_string_lossy();
        let Ok(entries) = fs::read_dir("/proc") else {
            return Vec::new();
        };
        let mut pids = Vec::new();
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<i32>().ok())
            else {
                continue;
            };
            if pid <= 1 || pid == std::process::id() as i32 {
                continue;
            }
            let Ok(cmdline) = fs::read(entry.path().join("cmdline")) else {
                continue;
            };
            let text = String::from_utf8_lossy(&cmdline);
            if text.contains(marker.as_ref())
                && (text.contains("fake-qemu") || text.contains("fake-virtiofsd"))
            {
                pids.push(pid);
            }
        }
        pids
    }

    impl Drop for FakeSetup {
        fn drop(&mut self) {
            let mut pids: Vec<i32> = Vec::new();
            if let Ok(entries) = fs::read_dir(&self.data_dir) {
                for entry in entries.flatten() {
                    let dir = entry.path();
                    if !dir.is_dir() {
                        continue;
                    }
                    if let Ok(files) = fs::read_dir(&dir) {
                        for file in files.flatten() {
                            let path = file.path();
                            if path.extension().and_then(|ext| ext.to_str()) != Some("pid") {
                                continue;
                            }
                            if let Ok(text) = fs::read_to_string(&path) {
                                if let Ok(pid) = text.trim().parse::<i32>() {
                                    if pid > 0 {
                                        pids.push(pid);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            // Cobre processos fake sem pidfile sob data_dir (ex.: mounts em
            // diretório externo ou pidfile removido antes do teardown).
            pids.extend(fake_pids_under_root(self.root.path()));
            pids.sort_unstable();
            pids.dedup();
            pids.retain(|pid| fake_process_matches(*pid));
            for pid in &pids {
                // SAFETY: sinal para PID validado como processo fake dos testes.
                unsafe {
                    libc::kill(*pid, libc::SIGTERM);
                }
            }
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(800);
            while std::time::Instant::now() < deadline {
                if !pids.iter().any(|pid| fake_process_alive(*pid)) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            for pid in &pids {
                if fake_process_alive(*pid) {
                    unsafe {
                        libc::kill(*pid, libc::SIGKILL);
                    }
                }
            }
            for _ in 0..20 {
                if !pids.iter().any(|pid| fake_process_alive(*pid)) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    }

    fn setup_fakes(env: &mut EnvGuard) -> FakeSetup {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        fs::create_dir_all(&home).unwrap();
        env.set("HOME", &home.to_string_lossy());
        env.set(
            "XDG_CONFIG_HOME",
            &root.path().join("config").to_string_lossy(),
        );
        env.set("XDG_DATA_HOME", &root.path().join("data").to_string_lossy());
        env.set(
            "XDG_STATE_HOME",
            &root.path().join("state").to_string_lossy(),
        );
        let bin = root.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        let qemu = bin.join("fake-qemu");
        let qemu_img = bin.join("fake-qemu-img");
        let keygen = bin.join("fake-keygen");
        let ssh = bin.join("fake-ssh");
        let scp = bin.join("fake-scp");
        let virtiofsd = bin.join("fake-virtiofsd");
        write_exec(&qemu, FAKE_QEMU);
        write_exec(&qemu_img, FAKE_QEMU_IMG);
        write_exec(&keygen, FAKE_KEYGEN);
        write_exec(&ssh, FAKE_SSH);
        write_exec(&scp, FAKE_SCP);
        write_exec(&virtiofsd, FAKE_VIRTIOFSD);
        let ovmf_code = root.path().join("OVMF_CODE.fd");
        let ovmf_vars = root.path().join("OVMF_VARS.fd");
        fs::write(&ovmf_code, b"fake-code").unwrap();
        fs::write(&ovmf_vars, b"fake-vars").unwrap();
        let data_dir = root.path().join("machines");
        fs::create_dir_all(&data_dir).unwrap();
        let scp_log = root.path().join("scp.log");
        env.set("PODSTACK_QEMU_BIN", &qemu.to_string_lossy());
        env.set("PODSTACK_QEMU_IMG_BIN", &qemu_img.to_string_lossy());
        env.set("PODSTACK_SSH_KEYGEN_BIN", &keygen.to_string_lossy());
        env.set("PODSTACK_SSH_BIN", &ssh.to_string_lossy());
        env.set("PODSTACK_SCP_BIN", &scp.to_string_lossy());
        env.set("PODSTACK_VIRTIOFSD_BIN", &virtiofsd.to_string_lossy());
        env.set("PODSTACK_OVMF_CODE", &ovmf_code.to_string_lossy());
        env.set("PODSTACK_OVMF_VARS", &ovmf_vars.to_string_lossy());
        env.set(
            "PODSTACK_SSH_CONFIG",
            &root.path().join("ssh_config").to_string_lossy(),
        );
        env.set(
            "PODSTACK_MACHINE_IMAGE_CACHE",
            &root.path().join("cache").to_string_lossy(),
        );
        env.set("FAKE_SCP_LOG", &scp_log.to_string_lossy());
        env.set("PODSTACK_MACHINE_POWERDOWN_TIMEOUT_MS", "1000");
        env.set("PODSTACK_MACHINE_START_TIMEOUT_MS", "5000");
        env.set("PODSTACK_VIRTIOFSD_TIMEOUT_MS", "3000");
        FakeSetup {
            root,
            data_dir,
            scp_log,
        }
    }

    fn seed_image(data_dir: &Path) {
        let image = distro::resolve(data_dir, "ubuntu:24.04", "amd64").unwrap();
        distro::seed_cached_image(data_dir, &image, b"fake-qcow2-image").unwrap();
    }

    fn poll_job(service: &MachinesService, job_id: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let value = service
                .dispatch("machines.get", json!({ "id": job_id }))
                .unwrap_or_else(|e| panic!("poll job {job_id} falhou: {e}"));
            let status = value.get("status").and_then(|v| v.as_str()).unwrap_or("");
            if matches!(status, "succeeded" | "failed" | "cancelled") {
                return value;
            }
            if Instant::now() > deadline {
                panic!("timeout aguardando job {job_id}: {value}");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn create_machine(service: &MachinesService, name: &str, isolated: bool) -> Value {
        let created = service
            .dispatch(
                "machines.create",
                json!({
                    "name": name,
                    "distro": "ubuntu",
                    "version": "24.04",
                    "arch": "amd64",
                    "cpus": 2,
                    "memoryBytes": 2i64 * 1024 * 1024 * 1024,
                    "diskBytes": 2i64 * 1024 * 1024 * 1024,
                    "user": "podstack",
                    "password": "Senha-Muito-Secreta-42",
                    "isolated": isolated,
                }),
            )
            .unwrap();
        let job_id = created["jobId"].as_str().unwrap().to_string();
        let done = poll_job(service, &job_id);
        assert_eq!(done["status"], "succeeded", "job falhou: {done}");
        done["result"]["machine"].clone()
    }

    #[test]
    fn owns_machine_methods_and_rejects_unknown() {
        let service = MachinesService::new();
        assert!(service.owns("machines.list"));
        assert!(service.owns("machines.snapshots.create"));
        assert!(!service.owns("containers.list"));
        assert_eq!(service.methods().len(), METHODS.len());
        let err = service.dispatch("machines.nope", json!({})).unwrap_err();
        assert_eq!(err.code, podstack_protocol::codes::PODSTACK_NOT_IMPLEMENTED);
    }

    #[test]
    fn store_migration_discovers_legacy_meta_json_tolerantly() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("machines");
        let vm_dir = data_dir.join("0190-legacy");
        fs::create_dir_all(&vm_dir).unwrap();
        fs::write(vm_dir.join("disk.qcow2"), b"fake-qcow2").unwrap();
        let legacy = json!({
            "name": "legado",
            "distro": "debian",
            "distroVersion": "12",
            "arch": "amd64",
            "cpus": 2,
            "memoryBytes": 2147483648i64,
            "diskBytes": 2147483648i64,
            "diskPath": vm_dir.join("disk.qcow2").to_string_lossy(),
            "seedPath": vm_dir.join("seed.iso").to_string_lossy(),
            "sshKeyPath": vm_dir.join("id_ed25519").to_string_lossy(),
            "sshPort": 32230,
            "sshUser": "podstack",
            "state": "stopped",
            "createdAt": "2026-01-01T00:00:00.000Z",
            "updatedAt": "2026-01-01T00:00:00.000Z"
        });
        fs::write(
            vm_dir.join("meta.json"),
            serde_json::to_vec(&legacy).unwrap(),
        )
        .unwrap();
        let broken = data_dir.join("broken-dir");
        fs::create_dir_all(&broken).unwrap();
        fs::write(broken.join("meta.json"), b"not-json").unwrap();
        let service = MachinesService::with_data_dir(data_dir.to_string_lossy());
        let list = service.dispatch("machines.list", json!({})).unwrap();
        let items = list["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["id"], "0190-legacy");
        assert_eq!(items[0]["name"], "legado");
        assert_eq!(items[0]["ports"][0]["hostPort"], 32230);
        assert_eq!(items[0]["ports"][0]["guestPort"], 22);
        assert_eq!(items[0]["ports"][0]["label"], "ssh");
        let got = service
            .dispatch("machines.get", json!({ "id": "legado" }))
            .unwrap();
        assert_eq!(got["id"], "0190-legacy");
        let missing = service
            .dispatch("machines.get", json!({ "id": "nao-existe" }))
            .unwrap_err();
        assert_eq!(missing.code, podstack_protocol::codes::PODSTACK_NOT_FOUND);
    }

    #[test]
    fn lifecycle_ports_ssh_files_stats_and_delete_with_fakes() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let fakes = setup_fakes(&mut env);
        seed_image(&fakes.data_dir);
        let service = MachinesService::with_data_dir(fakes.data_dir.to_string_lossy());

        // Validação síncrona de nome/isolado antes de job.
        let bad_name = service
            .dispatch(
                "machines.create",
                json!({ "name": "Bad_Name", "distro": "ubuntu" }),
            )
            .unwrap_err();
        assert_eq!(
            bad_name.code,
            podstack_protocol::codes::JSONRPC_INVALID_PARAMS
        );
        let bad_iso = service
            .dispatch(
                "machines.create",
                json!({ "name": "iso-bad", "distro": "ubuntu", "isolated": true, "forwardSshAgent": true }),
            )
            .unwrap_err();
        assert_eq!(
            bad_iso.code,
            podstack_protocol::codes::JSONRPC_INVALID_PARAMS
        );

        let machine = create_machine(&service, "dev", false);
        let id = machine["id"].as_str().unwrap().to_string();
        assert_eq!(machine["state"], "running");
        assert!(machine["sshPort"].as_u64().unwrap() >= 32222);
        assert!(!machine.to_string().contains("Senha-Muito-Secreta-42"));
        let meta_dir = fakes.data_dir.join(&id);
        assert!(meta_dir.join("meta.json").is_file());
        assert!(meta_dir.join("config.json").is_file());
        assert!(meta_dir.join("seed.iso").is_file());
        assert!(meta_dir.join("id_ed25519").is_file());

        let logs = service
            .dispatch("machines.logs", json!({ "id": "dev", "tail": 10 }))
            .unwrap();
        let lines = logs["lines"].as_array().unwrap();
        assert!(!lines.is_empty());
        assert!(logs.to_string().contains("fake qemu boot"));
        let console = service
            .dispatch(
                "machines.console.read",
                json!({ "id": "dev", "tailBytes": 1024 }),
            )
            .unwrap();
        assert!(console["data"].as_str().unwrap().contains("fake qemu boot"));
        let console_stream = service
            .dispatch(
                "machines.console",
                json!({ "id": "dev", "tailBytes": 1024 }),
            )
            .unwrap();
        assert!(console_stream["data"]
            .as_str()
            .unwrap()
            .contains("fake qemu boot"));

        // Reenviar a mesma lista de portas sem ids não deve reiniciar a VM.
        let ports_spec = json!([
            { "hostPort": 38080, "guestPort": 80, "protocol": "tcp", "label": "web" },
            { "hostPort": 38553, "guestPort": 53, "protocol": "udp" }
        ]);
        let first_ports = service
            .dispatch(
                "machines.ports.set",
                json!({ "id": "dev", "ports": ports_spec }),
            )
            .unwrap();
        let meta_before = service
            .dispatch("machines.get", json!({ "id": "dev" }))
            .unwrap();
        let second_ports = service
            .dispatch(
                "machines.ports.set",
                json!({ "id": "dev", "ports": ports_spec }),
            )
            .unwrap();
        let meta_after = service
            .dispatch("machines.get", json!({ "id": "dev" }))
            .unwrap();
        assert_eq!(second_ports["ports"], first_ports["ports"]);
        assert_eq!(meta_after["updatedAt"], meta_before["updatedAt"]);
        assert_eq!(meta_after["state"], "running");

        let ssh = service
            .dispatch("machines.ssh", json!({ "id": "dev" }))
            .unwrap();
        assert_eq!(ssh["host"], "127.0.0.1");
        assert_eq!(ssh["user"], "podstack");
        assert_eq!(ssh["forwardAgent"], false);
        assert!(Path::new(ssh["identityFile"].as_str().unwrap()).is_file());
        assert!(fakes.ssh_config_path().is_file());

        // Stats, exec e files via SSH falso.
        let stats = service
            .dispatch("machines.stats", json!({ "id": "dev" }))
            .unwrap();
        assert_eq!(stats["memTotal"], 2048 * 1024);
        assert_eq!(stats["memUsed"], 1024 * 1024);
        assert_eq!(stats["diskUsed"], 400);
        let exec = service
            .dispatch(
                "machines.exec",
                json!({ "id": "dev", "command": ["echo", "oi mundo"], "timeoutSeconds": 5 }),
            )
            .unwrap();
        assert_eq!(exec["exitCode"], 0);
        assert!(exec["stdout"]
            .as_str()
            .unwrap()
            .contains("RAN:exec 'echo' 'oi mundo'"));
        let list = service
            .dispatch(
                "machines.files.list",
                json!({ "id": "dev", "path": "/var/log" }),
            )
            .unwrap();
        assert_eq!(list["items"][0]["name"], "hello.txt");
        assert_eq!(list["items"][0]["path"], "/var/log/hello.txt");
        let local = fakes.root.path().join("local.txt");
        fs::write(&local, b"abc").unwrap();
        let download = service
            .dispatch(
                "machines.files.download",
                json!({ "id": "dev", "path": "/var/log/hello.txt", "destination": local.to_string_lossy() }),
            )
            .unwrap();
        assert!(download["destination"]
            .as_str()
            .unwrap()
            .ends_with("local.txt"));
        let upload = service
            .dispatch(
                "machines.files.upload",
                json!({ "id": "dev", "path": "/tmp/hello.txt", "sourcePath": local.to_string_lossy() }),
            )
            .unwrap();
        assert_eq!(upload["ok"], true);
        let scp_log = fs::read_to_string(&fakes.scp_log).unwrap();
        assert!(scp_log.contains("IdentitiesOnly=yes"));
        assert!(scp_log.contains("StrictHostKeyChecking=accept-new"));
        assert!(scp_log.contains("BatchMode=yes"));

        // Stop/start.
        let stopped = service
            .dispatch("machines.stop", json!({ "id": "dev" }))
            .unwrap();
        assert_eq!(stopped["state"], "stopped");
        let started = service
            .dispatch("machines.start", json!({ "id": "dev" }))
            .unwrap();
        assert_eq!(started["state"], "running");
        let restarted = service
            .dispatch("machines.restart", json!({ "id": "dev" }))
            .unwrap();
        assert_eq!(restarted["state"], "running");
        service
            .dispatch("machines.stop", json!({ "id": "dev" }))
            .unwrap();

        // Portas: SSH preservada, validação e conflito com outra machine.
        let ports = service
            .dispatch(
                "machines.ports.set",
                json!({ "id": "dev", "ports": [
                    { "hostPort": 38080, "guestPort": 80, "protocol": "tcp", "label": "web" },
                    { "hostPort": 38553, "guestPort": 53, "protocol": "udp" }
                ] }),
            )
            .unwrap();
        assert_eq!(ports["ports"].as_array().unwrap().len(), 3);
        assert_eq!(ports["ports"][0]["guestPort"], 22);
        assert_eq!(ports["ports"][1]["hostPort"], 38080);
        let dup = service.dispatch(
            "machines.ports.set",
            json!({ "id": "dev", "ports": [{ "hostPort": ports["sshPort"], "guestPort": 80 }] }),
        );
        assert!(dup.is_err());
        let ssh_attempt = service
            .dispatch(
                "machines.ports.set",
                json!({ "id": "dev", "ports": [{ "hostPort": 39999, "guestPort": 22, "protocol": "tcp" }] }),
            )
            .unwrap_err();
        assert_eq!(
            ssh_attempt.code,
            podstack_protocol::codes::JSONRPC_INVALID_PARAMS
        );
        let ports_list = service
            .dispatch("machines.ports.list", json!({ "id": "dev" }))
            .unwrap();
        assert_eq!(ports_list["items"].as_array().unwrap().len(), 3);

        // Update de recursos e agent.
        let updated = service
            .dispatch(
                "machines.update",
                json!({ "id": "dev", "cpus": 4, "memoryBytes": 3i64 * 1024 * 1024 * 1024,
                        "diskBytes": 4i64 * 1024 * 1024 * 1024, "forwardSshAgent": true }),
            )
            .unwrap();
        assert_eq!(updated["cpus"], 4);
        assert_eq!(updated["forwardSshAgent"], true);
        let ssh_cfg = fs::read_to_string(fakes.ssh_config_path()).unwrap();
        assert!(ssh_cfg.contains("ForwardAgent yes"));
        let shrink = service
            .dispatch(
                "machines.update",
                json!({ "id": "dev", "diskBytes": 1024i64 * 1024 * 1024 }),
            )
            .unwrap_err();
        assert_eq!(
            shrink.code,
            podstack_protocol::codes::JSONRPC_INVALID_PARAMS
        );

        // Default + rename.
        service
            .dispatch("machines.default", json!({ "name": "dev" }))
            .unwrap();
        let renamed = service
            .dispatch("machines.rename", json!({ "id": "dev", "name": "dev2" }))
            .unwrap();
        assert_eq!(renamed["name"], "dev2");
        let default = service.dispatch("machines.default", json!({})).unwrap();
        assert_eq!(default["name"], "dev2");
        let cfg_after = fs::read_to_string(fakes.ssh_config_path()).unwrap();
        assert!(cfg_after.contains("Host dev2.podstack dev2"));
        assert!(!cfg_after.contains("# >>> podstack: dev\n"));

        // Delete.
        let deleted = service
            .dispatch("machines.delete", json!({ "id": "dev2" }))
            .unwrap();
        assert_eq!(deleted["deleted"], true);
        assert!(!meta_dir.exists());
        let default_after = service.dispatch("machines.default", json!({})).unwrap();
        assert_eq!(default_after["name"], "");
        let empty = service.dispatch("machines.list", json!({})).unwrap();
        assert_eq!(empty["items"].as_array().unwrap().len(), 0);

        // Cancel de job inexistente.
        let cancel = service
            .dispatch("machines.cancel", json!({ "jobId": "machine-nope" }))
            .unwrap_err();
        assert_eq!(cancel.code, podstack_protocol::codes::PODSTACK_NOT_FOUND);
    }

    #[test]
    fn snapshots_export_import_clone_with_fakes() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let fakes = setup_fakes(&mut env);
        seed_image(&fakes.data_dir);
        let service = MachinesService::with_data_dir(fakes.data_dir.to_string_lossy());
        let machine = create_machine(&service, "dev", false);
        let id = machine["id"].as_str().unwrap().to_string();
        service
            .dispatch("machines.stop", json!({ "id": "dev" }))
            .unwrap();

        // Snapshots.
        let snap = service
            .dispatch(
                "machines.snapshots.create",
                json!({ "id": "dev", "name": "snap1" }),
            )
            .unwrap();
        assert_eq!(snap["name"], "snap1");
        let list = service
            .dispatch("machines.snapshots.list", json!({ "id": "dev" }))
            .unwrap();
        assert_eq!(list["items"].as_array().unwrap().len(), 1);
        let dup = service
            .dispatch(
                "machines.snapshots.create",
                json!({ "id": "dev", "name": "snap1" }),
            )
            .unwrap_err();
        assert_eq!(dup.code, podstack_protocol::codes::PODSTACK_CONFLICT);
        let bad = service
            .dispatch(
                "machines.snapshots.create",
                json!({ "id": "dev", "name": "-bad" }),
            )
            .unwrap_err();
        assert_eq!(bad.code, podstack_protocol::codes::JSONRPC_INVALID_PARAMS);
        let restored = service
            .dispatch(
                "machines.snapshots.restore",
                json!({ "id": "dev", "name": "snap1" }),
            )
            .unwrap();
        assert_eq!(restored["id"], id);
        let removed = service
            .dispatch(
                "machines.snapshots.remove",
                json!({ "id": "dev", "name": "snap1" }),
            )
            .unwrap();
        assert_eq!(removed["removed"], true);
        let missing = service
            .dispatch(
                "machines.snapshots.restore",
                json!({ "id": "dev", "name": "snap1" }),
            )
            .unwrap_err();
        assert_eq!(missing.code, podstack_protocol::codes::PODSTACK_NOT_FOUND);

        // Export/import/clone.
        let archive = fakes.root.path().join("dev.tar.zst");
        let export = service
            .dispatch(
                "machines.export",
                json!({ "id": "dev", "path": archive.to_string_lossy(), "force": true }),
            )
            .unwrap();
        let done = poll_job(&service, export["jobId"].as_str().unwrap());
        assert_eq!(done["status"], "succeeded", "export falhou: {done}");
        assert!(archive.is_file());
        assert_eq!(
            fs::metadata(&archive).unwrap().permissions().mode() & 0o777,
            0o600
        );

        let imported = service
            .dispatch(
                "machines.import",
                json!({ "path": archive.to_string_lossy(), "name": "restored" }),
            )
            .unwrap();
        let done = poll_job(&service, imported["jobId"].as_str().unwrap());
        assert_eq!(done["status"], "succeeded", "import falhou: {done}");
        let restored_machine = done["result"]["machine"].clone();
        assert_eq!(restored_machine["state"], "stopped");
        assert_eq!(restored_machine["name"], "restored");
        assert_ne!(restored_machine["id"], id);
        let original_key = fs::read(fakes.data_dir.join(&id).join("id_ed25519")).unwrap();
        let restored_id = restored_machine["id"].as_str().unwrap();
        let restored_key = fs::read(fakes.data_dir.join(restored_id).join("id_ed25519")).unwrap();
        assert_eq!(original_key, restored_key);

        // Import duplicado sem force falha no job com CONFLICT.
        let dup_import = service
            .dispatch(
                "machines.import",
                json!({ "path": archive.to_string_lossy(), "name": "restored" }),
            )
            .unwrap();
        let done = poll_job(&service, dup_import["jobId"].as_str().unwrap());
        assert_eq!(done["status"], "failed");
        assert!(done["error"]["code"].as_str().unwrap().contains("CONFLICT"));

        // Clone com novo id/chave/porta e chave diferente.
        let clone = service
            .dispatch(
                "machines.clone",
                json!({ "id": "restored", "name": "cloned" }),
            )
            .unwrap();
        let done = poll_job(&service, clone["jobId"].as_str().unwrap());
        assert_eq!(done["status"], "succeeded", "clone falhou: {done}");
        let cloned = done["result"]["machine"].clone();
        assert_eq!(cloned["state"], "stopped");
        assert_eq!(cloned["ports"].as_array().unwrap().len(), 1);
        assert!(cloned["mounts"].as_array().unwrap().is_empty());
        let cloned_id = cloned["id"].as_str().unwrap();
        let cloned_key = fs::read(fakes.data_dir.join(cloned_id).join("id_ed25519")).unwrap();
        assert_ne!(restored_key, cloned_key);

        // Isolated: ports exposeLan refused; create isolated rejects mounts/agent sync.
        let iso = create_machine(&service, "iso", true);
        let iso_id = iso["id"].as_str().unwrap().to_string();
        service
            .dispatch("machines.stop", json!({ "id": "iso" }))
            .unwrap();
        let err = service
            .dispatch(
                "machines.ports.set",
                json!({ "id": "iso", "ports": [{ "hostPort": 39000, "guestPort": 80, "exposeLan": true }] }),
            )
            .unwrap_err();
        assert_eq!(err.code, podstack_protocol::codes::JSONRPC_INVALID_PARAMS);
        let meta = service.manager().get(&iso_id).unwrap();
        assert!(meta.isolate_network);
        assert!(!meta.forward_ssh_agent);
        let mount_dir = fakes.root.path().join("share");
        fs::create_dir_all(&mount_dir).unwrap();
        let err = service
            .dispatch(
                "machines.create",
                json!({ "name": "iso2", "distro": "ubuntu", "isolated": true,
                        "mounts": [{ "source": mount_dir.to_string_lossy(), "target": "/mnt/x" }] }),
            )
            .unwrap_err();
        assert_eq!(
            err.code,
            podstack_protocol::codes::JSONRPC_INVALID_PARAMS,
            "{}",
            err
        );
    }

    #[test]
    fn list_filters_paginates_and_reports_total() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("machines");
        let service = MachinesService::with_data_dir(data_dir.to_string_lossy());
        for (id, name) in [("m1", "dev"), ("m2", "web")] {
            let meta = MachineMeta {
                id: id.into(),
                name: name.into(),
                distro: "ubuntu".into(),
                distro_version: "24.04".into(),
                arch: "amd64".into(),
                ssh_port: 32222,
                ssh_user: "podstack".into(),
                state: "stopped".into(),
                ..Default::default()
            };
            fs::create_dir_all(data_dir.join(id)).unwrap();
            service.manager().store().persist(&meta).unwrap();
        }
        let filtered = service
            .dispatch("machines.list", json!({"filter": "DEV"}))
            .unwrap();
        assert_eq!(filtered["total"], json!(1));
        assert_eq!(filtered["items"].as_array().unwrap().len(), 1);
        assert_eq!(filtered["items"][0]["name"], json!("dev"));
        let paged = service
            .dispatch("machines.list", json!({"limit": 1, "offset": 1}))
            .unwrap();
        assert_eq!(paged["total"], json!(2));
        assert_eq!(paged["items"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn console_security_and_logs_tail() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("machines");
        let svc = MachinesService::with_data_dir(data_dir.to_string_lossy());
        let meta = MachineMeta {
            id: "m1".into(),
            name: "m1".into(),
            distro: "ubuntu".into(),
            distro_version: "24.04".into(),
            arch: "amd64".into(),
            cpus: 2,
            memory_bytes: 2 * 1024 * 1024 * 1024,
            disk_bytes: 2 * 1024 * 1024 * 1024,
            disk_path: data_dir
                .join("m1/disk.qcow2")
                .to_string_lossy()
                .into_owned(),
            seed_path: data_dir.join("m1/seed.iso").to_string_lossy().into_owned(),
            ssh_key_path: data_dir
                .join("m1/id_ed25519")
                .to_string_lossy()
                .into_owned(),
            ssh_port: 32222,
            ssh_user: "podstack".into(),
            state: "stopped".into(),
            ports: vec![MachinePort {
                id: "ssh".into(),
                host_port: 32222,
                guest_port: 22,
                protocol: "tcp".into(),
                expose_lan: false,
                label: "ssh".into(),
            }],
            ..Default::default()
        };
        fs::create_dir_all(data_dir.join("m1")).unwrap();
        svc.manager().store().persist(&meta).unwrap();
        fs::write(data_dir.join("m1/console.log"), b"linha1\nlinha2\nlinha3\n").unwrap();
        let logs = svc
            .dispatch("machines.logs", json!({ "id": "m1", "tail": 2 }))
            .unwrap();
        assert_eq!(logs["lines"], json!(["linha2", "linha3"]));
        let read = svc
            .dispatch(
                "machines.console.read",
                json!({ "id": "m1", "tailBytes": 6 }),
            )
            .unwrap();
        assert_eq!(read["data"], "inha3\n");
        // Follow limitado por followSeconds captura bytes anexados.
        let console_path = data_dir.join("m1/console.log");
        let writer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(80));
            use std::io::Write;
            let mut f = fs::OpenOptions::new()
                .append(true)
                .open(&console_path)
                .unwrap();
            f.write_all(b"linha4\n").unwrap();
        });
        let followed = svc
            .dispatch(
                "machines.console",
                json!({ "id": "m1", "tailBytes": 64, "followSeconds": 0.35 }),
            )
            .unwrap();
        writer.join().unwrap();
        let text = followed["data"].as_str().unwrap();
        assert!(text.contains("linha1") && text.contains("linha4"), "{text}");
        // Symlink deve ser rejeitado.
        fs::remove_file(data_dir.join("m1/console.log")).unwrap();
        let target = dir.path().join("evil.log");
        fs::write(&target, b"evil").unwrap();
        std::os::unix::fs::symlink(&target, data_dir.join("m1/console.log")).unwrap();
        let err = svc
            .dispatch("machines.logs", json!({ "id": "m1" }))
            .unwrap_err();
        assert!(
            err.message.contains("regular") || err.message.contains("console"),
            "{err}"
        );
        // Stats de machine parada -> CONFLICT.
        let err = svc
            .dispatch("machines.stats", json!({ "id": "m1" }))
            .unwrap_err();
        assert_eq!(err.code, podstack_protocol::codes::PODSTACK_CONFLICT);
    }

    struct ThreadWaker(std::thread::Thread);

    impl std::task::Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.unpark();
        }
    }

    #[test]
    fn handle_returns_pending_instead_of_blocking_caller_on_console_follow() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("machines");
        let service = MachinesService::with_data_dir(data_dir.to_string_lossy());
        let meta = MachineMeta {
            id: "m1".into(),
            name: "m1".into(),
            distro: "ubuntu".into(),
            distro_version: "24.04".into(),
            arch: "amd64".into(),
            ssh_port: 32222,
            ssh_user: "podstack".into(),
            state: "stopped".into(),
            ..Default::default()
        };
        fs::create_dir_all(data_dir.join("m1")).unwrap();
        service.manager().store().persist(&meta).unwrap();
        fs::write(data_dir.join("m1/console.log"), b"boot\n").unwrap();
        let ctx = CallContext::default();
        let mut fut = service.handle(
            "machines.console",
            json!({ "id": "m1", "followSeconds": 0.25 }),
            &ctx,
        );
        let waker = Arc::new(ThreadWaker(std::thread::current())).into();
        let mut cx = Context::from_waker(&waker);
        let started = Instant::now();
        assert!(
            matches!(fut.as_mut().poll(&mut cx), Poll::Pending),
            "handle deveria devolver Pending enquanto a thread de máquina trabalha"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_millis(150),
            "poll bloqueou o chamador"
        );
        let result = loop {
            match fut.as_mut().poll(&mut cx) {
                Poll::Ready(Some(Ok(value))) => break value,
                Poll::Ready(other) => panic!("resultado inesperado: {other:?}"),
                Poll::Pending => std::thread::sleep(std::time::Duration::from_millis(10)),
            }
        };
        assert!(result["data"].as_str().unwrap().contains("boot"));
    }

    #[test]
    fn machine_blocking_panic_returns_error_instead_of_hanging() {
        let mut fut = Box::pin(spawn_machine_blocking(|| -> u32 { panic!("boom no job") }));
        let waker = Arc::new(ThreadWaker(std::thread::current())).into();
        let mut cx = Context::from_waker(&waker);
        let result = loop {
            match fut.as_mut().poll(&mut cx) {
                Poll::Ready(result) => break result,
                Poll::Pending => std::thread::sleep(std::time::Duration::from_millis(5)),
            }
        };
        let err = result.expect_err("panic deve virar erro");
        assert!(
            err.contains("panic") && err.contains("boom no job"),
            "{err}"
        );
    }

    #[test]
    fn virtiofs_process_lifecycle_with_fake_binary() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let _fakes = setup_fakes(&mut env);
        let dir = tempfile::tempdir().unwrap();
        let machine_dir = dir.path().join("vm");
        fs::create_dir_all(&machine_dir).unwrap();
        let shared = dir.path().join("share");
        fs::create_dir_all(&shared).unwrap();
        let meta = MachineMeta {
            id: "vm".into(),
            name: "vm".into(),
            mounts: vec![MachineMount {
                id: "m".into(),
                source: shared.to_string_lossy().into_owned(),
                target: "/mnt/share".into(),
                read_only: true,
                tag: "host0".into(),
            }],
            ..Default::default()
        };
        let specs = virtiofs::start_mounts(&meta, &machine_dir).unwrap();
        assert_eq!(specs.len(), 1);
        let sock = specs[0].socket_path.clone().unwrap();
        assert!(Path::new(&sock).exists());
        virtiofs::stop_machine_virtiofs(&machine_dir).unwrap();
        assert!(!Path::new(&sock).exists());
        assert!(!machine_dir.join("virtiofs-host0.sock.pid").exists());
    }

    impl FakeSetup {
        fn ssh_config_path(&self) -> PathBuf {
            self.root.path().join("ssh_config")
        }
    }

    #[test]
    fn fake_setup_drop_kills_fake_process_without_data_dir_pidfile() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let fakes = setup_fakes(&mut env);
        let script = fakes.root.path().join("bin/fake-qemu");
        let pidfile = fakes.root.path().join("orphan.pid");
        let console = fakes.root.path().join("orphan.log");
        let mut child = Command::new(&script)
            .arg("-name")
            .arg("podstack:orphan")
            .arg("-pidfile")
            .arg(&pidfile)
            .arg("-serial")
            .arg(format!("file:{}", console.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn fake-qemu");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !pidfile.exists() {
            assert!(Instant::now() < deadline, "fake-qemu não escreveu pidfile");
            std::thread::sleep(Duration::from_millis(10));
        }
        let pid = child.id() as i32;
        assert!(fake_process_matches(pid));
        drop(fakes);
        let deadline = Instant::now() + Duration::from_secs(3);
        while fake_process_matches(pid) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        // Drop pode ter colhido o filho; nunca deixamos o teste pendurado.
        if fake_process_matches(pid) {
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
        let _ = child.try_wait();
        assert!(
            !fake_process_matches(pid),
            "FakeSetup::drop deixou fake-qemu sem pidfile no data_dir vivo"
        );
    }

    #[test]
    fn gui_contract_machine_create_update_and_ports_with_fakes() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let fakes = setup_fakes(&mut env);
        seed_image(&fakes.data_dir);
        let service = MachinesService::with_data_dir(fakes.data_dir.to_string_lossy());
        let created = service
            .dispatch(
                "machines.create",
                json!({
                    "name": "contract",
                    "distro": "ubuntu",
                    "version": "24.04",
                    "cpus": 2,
                    "memoryBytes": 8i64 * 1024 * 1024 * 1024,
                    "diskBytes": 40i64 * 1024 * 1024 * 1024,
                    "user": "dev",
                    "userData": "#cloud-config\npackages: []\n",
                    "isolated": false
                }),
            )
            .unwrap();
        let job_id = created["jobId"].as_str().unwrap().to_string();
        let done = poll_job(&service, &job_id);
        assert_eq!(done["status"], "succeeded", "{done}");
        let meta = done["result"]["machine"].clone();
        assert_eq!(meta["memoryBytes"], json!(8i64 * 1024 * 1024 * 1024));
        assert_eq!(meta["diskBytes"], json!(40i64 * 1024 * 1024 * 1024));
        let id = meta["id"].as_str().unwrap().to_string();
        let seed = fs::read(fakes.data_dir.join(&id).join("seed.iso")).unwrap();
        assert!(
            String::from_utf8_lossy(&seed).contains("#cloud-config"),
            "userData não entrou no seed"
        );
        service
            .dispatch("machines.stop", json!({ "id": id }))
            .unwrap();
        let updated = service
            .dispatch(
                "machines.update",
                json!({
                    "id": id,
                    "cpus": 4,
                    "memoryBytes": 12i64 * 1024 * 1024 * 1024,
                    "diskBytes": 50i64 * 1024 * 1024 * 1024
                }),
            )
            .unwrap();
        assert_eq!(updated["memoryBytes"], json!(12i64 * 1024 * 1024 * 1024));
        assert_eq!(updated["diskBytes"], json!(50i64 * 1024 * 1024 * 1024));
        let ports = service
            .dispatch(
                "machines.ports.set",
                json!({
                    "id": id,
                    "ports": [{
                        "hostPort": 38090,
                        "guestPort": 90,
                        "protocol": "tcp",
                        "exposeLan": true,
                        "label": "web"
                    }]
                }),
            )
            .unwrap();
        let web = ports["ports"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["guestPort"] == json!(90))
            .expect("porta web");
        assert_eq!(web["exposeLan"], json!(true));

        // Plano de dry-run do CLI (`machines.ports.list` + nova porta) precisa
        // ser aceito pelo handler real de `machines.ports.set`.
        let listed = service
            .dispatch("machines.ports.list", json!({ "id": id }))
            .unwrap();
        let mut planned = listed["items"].as_array().unwrap().clone();
        planned.push(json!({
            "hostPort": 38091,
            "guestPort": 91,
            "protocol": "tcp",
            "exposeLan": false
        }));
        let applied = service
            .dispatch("machines.ports.set", json!({ "id": id, "ports": planned }))
            .unwrap();
        assert!(
            applied["ports"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["guestPort"] == json!(91)),
            "porta do plano aplicada: {applied}"
        );
    }

    #[test]
    fn import_force_preserves_old_machine_on_mid_failure() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let fakes = setup_fakes(&mut env);
        seed_image(&fakes.data_dir);
        let service = MachinesService::with_data_dir(fakes.data_dir.to_string_lossy());
        let old = create_machine(&service, "dev", false);
        let old_id = old["id"].as_str().unwrap().to_string();
        service
            .dispatch("machines.stop", json!({ "id": "dev" }))
            .unwrap();
        let old_key = fs::read(fakes.data_dir.join(&old_id).join("id_ed25519")).unwrap();
        let old_disk = fs::read(fakes.data_dir.join(&old_id).join("disk.qcow2")).unwrap();
        let archive = fakes.root.path().join("dev.tar.zst");
        let exported = service
            .dispatch(
                "machines.export",
                json!({"id": "dev", "path": archive.to_string_lossy()}),
            )
            .unwrap();
        let done = poll_job(&service, exported["jobId"].as_str().unwrap());
        assert_eq!(done["status"], "succeeded", "{done}");
        // Força falha no meio do import (sync do ssh config) após extrair/staging.
        let blocked = fakes.root.path().join("blocked");
        fs::write(&blocked, b"nao-e-dir").unwrap();
        env.set(
            "PODSTACK_SSH_CONFIG",
            &blocked.join("ssh_config").to_string_lossy(),
        );
        let imported = service
            .dispatch(
                "machines.import",
                json!({
                    "path": archive.to_string_lossy(),
                    "name": "dev",
                    "force": true
                }),
            )
            .unwrap();
        let done = poll_job(&service, imported["jobId"].as_str().unwrap());
        assert_eq!(done["status"], "failed", "{done}");
        // A machine antiga continua no índice/diretório com os mesmos artefatos.
        let listed = service.dispatch("machines.list", json!({})).unwrap();
        let items = listed["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{listed}");
        assert_eq!(items[0]["id"], json!(old_id));
        assert_eq!(items[0]["name"], json!("dev"));
        assert_eq!(
            fs::read(fakes.data_dir.join(&old_id).join("id_ed25519")).unwrap(),
            old_key
        );
        assert_eq!(
            fs::read(fakes.data_dir.join(&old_id).join("disk.qcow2")).unwrap(),
            old_disk
        );
        // Nenhum diretório novo vazou.
        let dirs: Vec<String> = fs::read_dir(&fakes.data_dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !dirs
                .iter()
                .any(|d| d.starts_with(".import") || d.starts_with(".backup")),
            "temporários vazaram: {dirs:?}"
        );
    }

    #[test]
    fn export_rejects_traversal_symlink_and_internal_paths() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let fakes = setup_fakes(&mut env);
        seed_image(&fakes.data_dir);
        let service = MachinesService::with_data_dir(fakes.data_dir.to_string_lossy());
        let machine = create_machine(&service, "dev", false);
        let id = machine["id"].as_str().unwrap().to_string();
        service
            .dispatch("machines.stop", json!({ "id": "dev" }))
            .unwrap();
        let disk_path = fakes.data_dir.join(&id).join("disk.qcow2");
        let original_disk = fs::read(&disk_path).unwrap();
        let traversal = format!(
            "{}/../{}/disk.qcow2",
            fakes.data_dir.join(&id).to_string_lossy(),
            id
        );
        for bad_path in [
            traversal,
            disk_path.to_string_lossy().into_owned(),
            fakes
                .data_dir
                .join("export.tar.zst")
                .to_string_lossy()
                .into_owned(),
        ] {
            let job = service
                .dispatch(
                    "machines.export",
                    json!({"id": "dev", "path": bad_path, "force": true}),
                )
                .unwrap();
            let done = poll_job(&service, job["jobId"].as_str().unwrap());
            assert_eq!(done["status"], "failed", "path={bad_path}: {done}");
            assert_eq!(
                fs::read(&disk_path).unwrap(),
                original_disk,
                "disk alterado por {bad_path}"
            );
        }
        let victim = fakes.root.path().join("victim.tar.zst");
        fs::write(&victim, b"old-victim").unwrap();
        let link = fakes.root.path().join("alias.tar.zst");
        std::os::unix::fs::symlink(&victim, &link).unwrap();
        let job = service
            .dispatch(
                "machines.export",
                json!({"id": "dev", "path": link.to_string_lossy(), "force": true}),
            )
            .unwrap();
        let done = poll_job(&service, job["jobId"].as_str().unwrap());
        assert_eq!(done["status"], "failed", "{done}");
        assert_eq!(fs::read(&victim).unwrap(), b"old-victim");
    }

    #[test]
    fn cloud_images_require_and_verify_pinned_checksum_and_size() {
        use sha2::{Digest, Sha256};
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("data");
        env.set(
            "PODSTACK_MACHINE_IMAGE_CACHE",
            &root.path().join("cache").to_string_lossy(),
        );
        let list = distro::list(&data_dir);
        assert_eq!(list.len(), 6);
        for image in &list {
            assert!(
                !image.checksum.is_empty() && image.size > 0,
                "imagem sem pin de integridade: {} {} {}",
                image.distro,
                image.version,
                image.arch
            );
        }
        let arm = distro::resolve(&data_dir, "ubuntu:24.04", "arm64").unwrap();
        assert_eq!(arm.checksum.len(), 64);
        assert!(arm.size > 0);
        assert_eq!(
            distro::resolve(&data_dir, "debian:12", "arm64")
                .unwrap()
                .checksum
                .len(),
            128
        );

        let payload = b"cloud-image-payload-verified";
        let digest = {
            let mut hasher = Sha256::new();
            hasher.update(payload);
            let bytes = hasher.finalize();
            bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
        };
        let base = DistroImage {
            distro: "ubuntu".into(),
            version: "24.04".into(),
            arch: "amd64".into(),
            is_default: true,
            url: "https://example.invalid/image.qcow2".into(),
            checksum: digest.clone(),
            algorithm: "sha256".into(),
            size: payload.len() as i64,
            cached: false,
        };

        let mut no_checksum = base.clone();
        no_checksum.checksum.clear();
        let err = distro::ensure(&data_dir, &no_checksum, None).unwrap_err();
        assert_eq!(err.code, podstack_protocol::codes::PODSTACK_INVALID_PARAMS);

        let mut no_size = base.clone();
        no_size.size = 0;
        let err = distro::ensure(&data_dir, &no_size, None).unwrap_err();
        assert_eq!(err.code, podstack_protocol::codes::PODSTACK_INVALID_PARAMS);

        let fixture = root.path().join("fixture.img");
        fs::write(&fixture, b"tampered-bytes-wrong-size").unwrap();
        env.set("PODSTACK_MACHINE_IMAGE_FIXTURE", &fixture.to_string_lossy());
        let err = distro::ensure(&data_dir, &base, None).unwrap_err();
        assert!(err.message.contains("tamanho inesperado"), "{err:?}");

        // Mesmo tamanho, checksum errado -> rejeita e não deixa cache publicado.
        let wrong_same_size = vec![b'x'; payload.len()];
        fs::write(&fixture, &wrong_same_size).unwrap();
        let err = distro::ensure(&data_dir, &base, None).unwrap_err();
        assert!(err.message.contains("checksum"), "{err:?}");
        assert!(!distro::cache_path(&data_dir, &base).exists());

        // Bytes corretos -> publica e o cache é reutilizado/verificado.
        fs::write(&fixture, payload).unwrap();
        let path = distro::ensure(&data_dir, &base, None).unwrap();
        assert_eq!(fs::read(&path).unwrap(), payload);
        assert!(distro::is_cached(&data_dir, &base));
        // Cache adulterado (mesmo tamanho) não é mais reportado como cached.
        std::thread::sleep(std::time::Duration::from_millis(5));
        let mut tampered = payload.to_vec();
        tampered[0] ^= 0xff;
        fs::write(&path, &tampered).unwrap();
        assert!(
            !distro::is_cached(&data_dir, &base),
            "is_cached aceitou arquivo adulterado com mesmo tamanho"
        );
        // Cache adulterado não é reutilizado: ensure revalida e recria do fixture.
        fs::write(&path, b"corrupted-cache-bytes").unwrap();
        let cleaned = distro::ensure(&data_dir, &base, None).unwrap();
        assert_eq!(fs::read(&cleaned).unwrap(), payload);
    }

    #[test]
    fn failed_restart_and_resize_leave_consistent_state() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let fakes = setup_fakes(&mut env);
        seed_image(&fakes.data_dir);
        let service = MachinesService::with_data_dir(fakes.data_dir.to_string_lossy());
        let _machine = create_machine(&service, "dev", false);
        let good_qemu = fakes.root.path().join("bin").join("fake-qemu");
        let bad_qemu = fakes.root.path().join("bin").join("bad-qemu");
        write_exec(&bad_qemu, "#!/bin/sh\nexit 1\n");

        // set_ports: falha ao reiniciar persiste state=error e propaga erro.
        env.set("PODSTACK_QEMU_BIN", &bad_qemu.to_string_lossy());
        let err = service
            .dispatch(
                "machines.ports.set",
                json!({"id": "dev", "ports": [{"hostPort": 8080, "guestPort": 80, "protocol": "tcp"}]}),
            )
            .unwrap_err();
        assert!(
            err.message.contains("não reiniciou") || err.message.contains("reiniciou"),
            "{err:?}"
        );
        let meta = service
            .dispatch("machines.get", json!({"id": "dev"}))
            .unwrap();
        assert_eq!(meta["state"], "error");
        assert!(!meta["error"].as_str().unwrap_or("").is_empty());
        assert_ne!(meta["state"], "starting");

        // Volta a máquina para running com o binário bom para o próximo caso.
        env.set("PODSTACK_QEMU_BIN", &good_qemu.to_string_lossy());
        service
            .dispatch("machines.start", json!({"id": "dev"}))
            .unwrap();

        // update com falha de resize: VM volta a rodar com recursos antigos.
        let disk_before = meta["diskBytes"].as_i64().unwrap();
        let bad_img = fakes.root.path().join("bin").join("bad-qemu-img");
        write_exec(&bad_img, "#!/bin/sh\necho resize-falhou >&2\nexit 1\n");
        let good_img = fakes.root.path().join("bin").join("fake-qemu-img");
        env.set("PODSTACK_QEMU_IMG_BIN", &bad_img.to_string_lossy());
        let err = service
            .dispatch(
                "machines.update",
                json!({"id": "dev", "diskBytes": disk_before + 1024 * 1024 * 1024}),
            )
            .unwrap_err();
        assert!(err.message.contains("resize") || !err.message.is_empty());
        let after_resize_err = service
            .dispatch("machines.get", json!({"id": "dev"}))
            .unwrap();
        assert_eq!(after_resize_err["state"], "running", "{after_resize_err}");
        assert_eq!(after_resize_err["diskBytes"].as_i64(), Some(disk_before));
        env.set("PODSTACK_QEMU_IMG_BIN", &good_img.to_string_lossy());

        // update com falha de start: persiste error (nunca starting).
        env.set("PODSTACK_QEMU_BIN", &bad_qemu.to_string_lossy());
        let err = service
            .dispatch("machines.update", json!({"id": "dev", "cpus": 4}))
            .unwrap_err();
        assert!(
            err.message.contains("não reiniciou") || err.message.contains("reiniciou"),
            "{err:?}"
        );
        let meta = service
            .dispatch("machines.get", json!({"id": "dev"}))
            .unwrap();
        assert_eq!(meta["state"], "error");
        assert!(!meta["error"].as_str().unwrap_or("").is_empty());
        assert_ne!(meta["state"], "starting");

        // export: falha ao reiniciar origem após export bem-sucedido -> erro e state=error.
        env.set("PODSTACK_QEMU_BIN", &good_qemu.to_string_lossy());
        service
            .dispatch("machines.start", json!({"id": "dev"}))
            .unwrap();
        let archive = fakes.root.path().join("dev-export.tar.zst");
        env.set("PODSTACK_QEMU_BIN", &bad_qemu.to_string_lossy());
        let job = service
            .dispatch(
                "machines.export",
                json!({"id": "dev", "path": archive.to_string_lossy(), "force": true}),
            )
            .unwrap();
        let done = poll_job(&service, job["jobId"].as_str().unwrap());
        assert_eq!(done["status"], "failed", "{done}");
        assert!(
            done["error"]["message"]
                .as_str()
                .unwrap_or("")
                .contains("reiniciou"),
            "{done}"
        );
        let meta = service
            .dispatch("machines.get", json!({"id": "dev"}))
            .unwrap();
        assert_eq!(meta["state"], "error");
        assert!(!meta["error"].as_str().unwrap_or("").is_empty());
        assert_ne!(meta["state"], "starting");
    }

    #[test]
    fn persist_failure_after_disk_resize_restarts_running_vm() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let fakes = setup_fakes(&mut env);
        seed_image(&fakes.data_dir);
        let service = MachinesService::with_data_dir(fakes.data_dir.to_string_lossy());
        let machine = create_machine(&service, "dev", false);
        let id = machine["id"].as_str().unwrap().to_string();
        let disk_before = machine["diskBytes"].as_i64().unwrap();
        let dir = fakes.data_dir.join(&id);
        // Torna config.json um diretório: resize tem sucesso, persist falha.
        let config_path = dir.join("config.json");
        fs::remove_file(&config_path).unwrap();
        fs::create_dir_all(&config_path).unwrap();

        let err = service
            .dispatch(
                "machines.update",
                json!({"id": "dev", "diskBytes": disk_before + 1024 * 1024 * 1024}),
            )
            .unwrap_err();
        assert!(
            err.message.contains("metadados"),
            "erro inesperado: {err:?}"
        );
        assert!(
            err.message.contains("religada") || err.message.contains("não reiniciou"),
            "erro deveria informar estado da VM: {err:?}"
        );

        // Stop removeu o pidfile; a recuperação precisa ter iniciado o QEMU.
        let pid_path = dir.join("qemu.pid");
        assert!(
            pid_path.is_file(),
            "VM que estava rodando não foi religada após falha de persistência"
        );
        let pid: i64 = fs::read_to_string(&pid_path)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(
            qemu::process_matches(pid, &id),
            "processo fake-qemu da recuperação não está vivo (pid {pid})"
        );

        // O estado recuperado em memória não deve ter ficado em transição; o
        // índice preserva os metadados anteriores (disco antigo).
        let after = service
            .dispatch("machines.get", json!({"id": "dev"}))
            .unwrap();
        assert_ne!(after["state"], "starting");
        assert_ne!(after["state"], "stopping");
        assert_eq!(after["state"], "running");
    }

    #[test]
    fn persist_failure_and_restart_failure_after_resize_marks_index_error() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let fakes = setup_fakes(&mut env);
        seed_image(&fakes.data_dir);
        let service = MachinesService::with_data_dir(fakes.data_dir.to_string_lossy());
        let machine = create_machine(&service, "dev", false);
        let id = machine["id"].as_str().unwrap().to_string();
        let disk_before = machine["diskBytes"].as_i64().unwrap();
        let dir = fakes.data_dir.join(&id);
        let config_path = dir.join("config.json");
        // persist falha ao gravar config.json (diretório).
        fs::remove_file(&config_path).unwrap();
        fs::create_dir_all(&config_path).unwrap();
        // e o restart também falha (binário QEMU recusa iniciar).
        let bad_qemu = fakes.root.path().join("bin").join("bad-qemu");
        write_exec(&bad_qemu, "#!/bin/sh\nexit 1\n");
        env.set("PODSTACK_QEMU_BIN", &bad_qemu.to_string_lossy());

        let err = service
            .dispatch(
                "machines.update",
                json!({"id": "dev", "diskBytes": disk_before + 1024 * 1024 * 1024}),
            )
            .unwrap_err();
        assert!(
            err.message.contains("não reiniciou") || err.message.contains("metadados"),
            "erro inesperado: {err:?}"
        );

        // A VM não está mais rodando.
        let pid_path = dir.join("qemu.pid");
        assert!(
            !pid_path.exists(),
            "restart falhou mas o pidfile ainda existe"
        );

        // Índice e get devem refletir estado de erro, não o running antigo.
        let after = service
            .dispatch("machines.get", json!({"id": "dev"}))
            .unwrap();
        assert_eq!(after["state"], "error", "{after}");
        assert!(!after["error"].as_str().unwrap_or("").is_empty());
        assert_eq!(after["diskBytes"].as_i64(), Some(disk_before));
        assert_ne!(after["state"], "running");
        assert_ne!(after["state"], "starting");
        assert_ne!(after["state"], "stopping");

        let index: Value = serde_json::from_str(
            &fs::read_to_string(fakes.data_dir.join("machines.json")).unwrap(),
        )
        .unwrap();
        let entry = index["machines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id)
            .expect("machine no índice");
        assert_eq!(entry["state"], "error", "índice stale: {entry}");
        assert_ne!(entry["state"], "running");
    }

    #[test]
    fn ports_set_persist_failure_keeps_old_ports_and_surfaces_restart_error() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let fakes = setup_fakes(&mut env);
        seed_image(&fakes.data_dir);
        let service = MachinesService::with_data_dir(fakes.data_dir.to_string_lossy());
        let machine = create_machine(&service, "dev", false);
        let id = machine["id"].as_str().unwrap().to_string();
        let before_ports = machine["ports"].clone();
        let bad_qemu = fakes.root.path().join("bin").join("bad-qemu");
        write_exec(&bad_qemu, "#!/bin/sh\nexit 1\n");
        env.set("PODSTACK_QEMU_BIN", &bad_qemu.to_string_lossy());

        // Torna config.json impossível de sobrescrever (diretório) para forçar
        // falha de persistência após parar a VM.
        let config_path = fakes.data_dir.join(&id).join("config.json");
        fs::remove_file(&config_path).unwrap();
        fs::create_dir_all(&config_path).unwrap();

        let err = service
            .dispatch(
                "machines.ports.set",
                json!({"id": "dev", "ports": [{"hostPort": 8080, "guestPort": 80, "protocol": "tcp"}]}),
            )
            .unwrap_err();
        assert!(
            err.message.contains("não reiniciou"),
            "erro de restart deveria ficar visível: {err:?}"
        );
        let meta = service
            .dispatch("machines.get", json!({"id": "dev"}))
            .unwrap();
        assert_eq!(
            meta["ports"], before_ports,
            "portas antigas deveriam permanecer após falha de persistência"
        );
        assert!(
            !meta["ports"]
                .as_array()
                .map(|items| items.iter().any(|p| p["hostPort"] == json!(8080)))
                .unwrap_or(false),
            "porta nova não pode ter sido salva: {meta}"
        );
    }

    #[test]
    fn audio_noop_keeps_running_vm_and_restart_failure_returns_error() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let fakes = setup_fakes(&mut env);
        seed_image(&fakes.data_dir);
        let service = MachinesService::with_data_dir(fakes.data_dir.to_string_lossy());
        let machine = create_machine(&service, "dev", false);
        let id = machine["id"].as_str().unwrap().to_string();
        let pid_path = fakes.data_dir.join(&id).join("qemu.pid");
        let pid_before = fs::read_to_string(&pid_path).unwrap();

        // `audio.set false` quando já está desligado não muda nada: não reinicia.
        let noop = service
            .dispatch("machines.audio.set", json!({"id": "dev", "enabled": false}))
            .unwrap();
        assert_eq!(noop["state"], "running");
        assert_eq!(noop["audioEnabled"], false);
        assert_eq!(fs::read_to_string(&pid_path).unwrap(), pid_before);

        // Falha ao reiniciar deve propagar erro e persistir estado de erro.
        let bad = fakes.root.path().join("bin").join("bad-qemu");
        write_exec(&bad, "#!/bin/sh\nexit 1\n");
        env.set("PODSTACK_QEMU_BIN", &bad.to_string_lossy());
        let err = service
            .dispatch("machines.audio.set", json!({"id": "dev", "enabled": true}))
            .unwrap_err();
        assert!(
            err.message.contains("não reiniciou") || err.message.contains("reiniciou"),
            "{err:?}"
        );
        let meta = service
            .dispatch("machines.get", json!({"id": "dev"}))
            .unwrap();
        assert_eq!(meta["state"], "error");
        assert_eq!(meta["audioEnabled"], true);
    }

    #[test]
    fn concurrent_create_serializes_names_and_ports_and_reconcile_is_idempotent() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let fakes = setup_fakes(&mut env);
        seed_image(&fakes.data_dir);
        let service = MachinesService::with_data_dir(fakes.data_dir.to_string_lossy());
        let manager = service.manager().clone();
        let request = |name: &str| CreateRequest {
            name: name.to_string(),
            distro: "ubuntu".into(),
            version: "24.04".into(),
            arch: "amd64".into(),
            cpus: Some(2),
            memory_bytes: Some(2 * 1024 * 1024 * 1024),
            disk_bytes: Some(2 * 1024 * 1024 * 1024),
            user: "podstack".into(),
            ..Default::default()
        };

        // Duas criações concorrentes com o mesmo nome: apenas uma vence.
        let same_name = std::thread::scope(|scope| {
            let m1 = manager.clone();
            let m2 = manager.clone();
            let h1 = scope.spawn(move || m1.create(&request("dup"), |_, _| {}, None));
            let h2 = scope.spawn(move || m2.create(&request("dup"), |_, _| {}, None));
            vec![h1.join().unwrap(), h2.join().unwrap()]
        });
        let ok = same_name.iter().filter(|r| r.is_ok()).count();
        assert_eq!(
            ok, 1,
            "exatamente uma criação deveria vencer: {same_name:?}"
        );
        let err = same_name
            .iter()
            .find(|r| r.is_err())
            .unwrap()
            .as_ref()
            .expect_err("conflito");
        assert_eq!(err.error_code(), "PODSTACK_CONFLICT");

        // Nomes diferentes em paralelo: portas SSH distintas, sem colisão.
        let different = std::thread::scope(|scope| {
            let m1 = manager.clone();
            let m2 = manager.clone();
            let h1 = scope.spawn(move || m1.create(&request("par-a"), |_, _| {}, None));
            let h2 = scope.spawn(move || m2.create(&request("par-b"), |_, _| {}, None));
            vec![
                h1.join().unwrap().expect("par-a"),
                h2.join().unwrap().expect("par-b"),
            ]
        });
        assert_ne!(different[0].ssh_port, different[1].ssh_port);

        // Reconcile é idempotente e não mexe em machine em transição.
        let running = manager.list().unwrap();
        assert_eq!(running.len(), 3);
        manager.reconcile().unwrap();
        manager.reconcile().unwrap();
        let after = manager.list().unwrap();
        assert_eq!(after.len(), 3);
        let mut meta = manager.get("par-a").unwrap();
        manager.stop(&meta.id, true).unwrap();
        meta = manager.get(&meta.id).unwrap();
        meta.state = "starting".into();
        manager.store().persist(&meta).unwrap();
        manager.reconcile().unwrap();
        assert_eq!(manager.get(&meta.id).unwrap().state, "starting");
    }

    #[test]
    fn store_persist_serializes_concurrent_updates() {
        use std::sync::{Arc, Barrier};
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("machines");
        let service = MachinesService::with_data_dir(data_dir.to_string_lossy());
        let manager = service.manager().clone();
        let store = manager.store().clone();
        let meta = |id: &str| MachineMeta {
            id: id.into(),
            name: id.into(),
            distro: "ubuntu".into(),
            distro_version: "24.04".into(),
            arch: "amd64".into(),
            cpus: 2,
            memory_bytes: 2 * 1024 * 1024 * 1024,
            disk_bytes: 2 * 1024 * 1024 * 1024,
            disk_path: data_dir
                .join(id)
                .join("disk.qcow2")
                .to_string_lossy()
                .into_owned(),
            seed_path: data_dir
                .join(id)
                .join("seed.iso")
                .to_string_lossy()
                .into_owned(),
            ssh_key_path: data_dir
                .join(id)
                .join("id_ed25519")
                .to_string_lossy()
                .into_owned(),
            ssh_port: if id == "vm-a" { 32230 } else { 32231 },
            ssh_user: "podstack".into(),
            state: "stopped".into(),
            ..Default::default()
        };
        for id in ["vm-a", "vm-b"] {
            fs::create_dir_all(data_dir.join(id)).unwrap();
            store.persist(&meta(id)).unwrap();
        }
        let threads = 2;
        let barrier = Arc::new(Barrier::new(threads));
        let mut handles = Vec::new();
        for id in ["vm-a", "vm-b"] {
            let store = store.clone();
            let barrier = Arc::clone(&barrier);
            let mut item = meta(id);
            handles.push(std::thread::spawn(move || {
                for round in 0..40 {
                    item.error = format!("{id}-{round}");
                    barrier.wait();
                    store.persist(&item).expect("persist concorrente");
                }
            }));
        }
        for handle in handles {
            handle.join().expect("join persist");
        }
        let items = store.load_all().expect("load_all");
        let a = items.iter().find(|m| m.id == "vm-a").expect("vm-a");
        let b = items.iter().find(|m| m.id == "vm-b").expect("vm-b");
        assert_eq!(a.error, "vm-a-39");
        assert_eq!(b.error, "vm-b-39");
    }

    #[test]
    fn ports_restart_does_not_block_other_machine_and_serializes_same_vm() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = EnvGuard::new();
        let fakes = setup_fakes(&mut env);
        seed_image(&fakes.data_dir);
        env.set("PODSTACK_MACHINE_POWERDOWN_TIMEOUT_MS", "3000");
        let flag = fakes.root.path().join("slow-powerdown");
        env.set("FAKE_QEMU_POWERDOWN_FLAG", &flag.to_string_lossy());
        let service = MachinesService::with_data_dir(fakes.data_dir.to_string_lossy());
        let manager = service.manager().clone();
        let a = create_machine(&service, "vm-a", false);
        let a_id = a["id"].as_str().unwrap().to_string();
        let b = create_machine(&service, "vm-b", false);
        let b_id = b["id"].as_str().unwrap().to_string();
        service
            .dispatch("machines.stop", json!({ "id": "vm-b" }))
            .unwrap();
        fs::write(&flag, b"1").unwrap();

        let manager_a = manager.clone();
        let a_id_thread = a_id.clone();
        let handle_a = std::thread::spawn(move || {
            manager_a.set_ports(
                &a_id_thread,
                &[MachinePort {
                    id: String::new(),
                    host_port: 38111,
                    guest_port: 80,
                    protocol: "tcp".into(),
                    expose_lan: false,
                    label: "web".into(),
                }],
            )
        });
        // Espera a VM A entrar em `stopping` (segurando o lock por-VM, não o global).
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let state = manager
                .store()
                .get(&a_id)
                .map(|m| m.state)
                .unwrap_or_default();
            if state == "stopping" || state == "stopped" {
                break;
            }
            assert!(Instant::now() < deadline, "vm-a não entrou em stopping");
            std::thread::sleep(Duration::from_millis(10));
        }
        // Operação em outra VM não deve esperar o stop lento de A.
        let started = Instant::now();
        let b_ports = manager
            .set_ports(
                &b_id,
                &[MachinePort {
                    id: String::new(),
                    host_port: 38112,
                    guest_port: 80,
                    protocol: "tcp".into(),
                    expose_lan: false,
                    label: "web".into(),
                }],
            )
            .expect("ports em vm-b");
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(450),
            "vm-b bloqueada pelo restart de vm-a: {elapsed:?}"
        );
        assert!(b_ports.ports.iter().any(|p| p.host_port == 38112));
        // Mesma VM em operação continua serializada (conflito imediato).
        let same = manager.set_ports(&a_id, &[]).expect_err("vm-a ocupada");
        assert_eq!(same.error_code(), "PODSTACK_CONFLICT");
        let a_ports = handle_a.join().expect("join vm-a").expect("ports em vm-a");
        assert_eq!(a_ports.state, "running");
        assert!(a_ports.ports.iter().any(|p| p.host_port == 38111));
    }
}
