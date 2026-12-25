// SPDX-License-Identifier: GPL-3.0-or-later
//! Orquestração do domínio de machines (ciclo de vida, SSH, portas, snapshots,
//! clone, export/import, stats e reconciliação).

use crate::archive::{self, Manifest};
use crate::cloudinit::{self, CloudInitOptions, CloudMount};
use crate::distro;
use crate::error::{
    conflict, conflict_hint, invalid_params, invalid_params_hint, io_error, permission_denied,
};
use crate::model::{
    is_ssh_port, norm_proto, MachineMeta, MachineMount, MachinePort, MachineSnapshot,
    MachineUsbDevice,
};
use crate::qemu::{self, QemuSpec};
use crate::ssh::{self, SshConfig, StatsState};
use crate::store::Store;
use crate::util::{
    atomic_write, ensure_private_dir, fresh_id, new_uuid_v7, normalize_arch, now_iso,
    valid_machine_name, valid_snapshot_name,
};
use crate::virtiofs;
use podstack_protocol::RpcError;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const MIN_MEMORY: i64 = 1024 * 1024 * 1024;
const MIN_DISK: i64 = 1024 * 1024 * 1024;
const MAX_CPUS: u32 = 256;
const DEFAULT_SSH_PORT_START: u16 = 32222;

#[derive(Debug, Clone, Default)]
pub struct CreateRequest {
    pub name: String,
    pub distro: String,
    pub version: String,
    pub arch: String,
    pub cpus: Option<u32>,
    pub memory_bytes: Option<i64>,
    pub disk_bytes: Option<i64>,
    pub user: String,
    pub password: String,
    pub user_data: String,
    pub isolate_network: bool,
    pub forward_ssh_agent: bool,
    pub mounts: Vec<MachineMount>,
    pub isolated: bool,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateRequest {
    pub cpus: Option<u32>,
    pub memory_bytes: Option<i64>,
    pub disk_bytes: Option<i64>,
    pub forward_ssh_agent: Option<bool>,
}

struct LockGuard {
    locks: Arc<MachineLocks>,
    id: String,
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        self.locks.release(&self.id);
    }
}

#[derive(Default)]
struct MachineLocks {
    busy: Mutex<HashSet<String>>,
}

impl MachineLocks {
    fn acquire(self: &Arc<Self>, id: &str) -> Result<LockGuard, RpcError> {
        let mut busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        if busy.contains(id) {
            return Err(conflict_hint(
                "A machine está em outra operação.",
                id,
                "Aguarde a operação atual terminar.",
            ));
        }
        busy.insert(id.to_string());
        Ok(LockGuard {
            locks: Arc::clone(self),
            id: id.to_string(),
        })
    }

    fn release(&self, id: &str) {
        let mut busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        busy.remove(id);
    }
}

#[derive(Clone)]
pub struct Manager {
    data_dir: PathBuf,
    store: Store,
    locks: Arc<MachineLocks>,
    state_lock: Arc<Mutex<()>>,
    last_reconcile: Arc<Mutex<Option<std::time::Instant>>>,
    archive_lock: Arc<Mutex<()>>,
    stats: Arc<Mutex<StatsState>>,
}

fn err_text(err: &RpcError) -> String {
    let detail = err
        .data
        .as_ref()
        .and_then(|d| d.get("detail"))
        .and_then(|d| d.as_str())
        .unwrap_or("");
    if detail.is_empty() {
        err.message.clone()
    } else {
        format!("{}: {detail}", err.message)
    }
}

fn cleanup_dir(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
}

fn validate_machine_name_or_err(name: &str) -> Result<(), RpcError> {
    if !valid_machine_name(name) {
        return Err(invalid_params_hint(
            "Nome de machine inválido.",
            name,
            "Use 1..63 caracteres [a-z0-9-], começando e terminando por letra ou número.",
        ));
    }
    Ok(())
}

fn validate_snapshot_name_or_err(name: &str) -> Result<(), RpcError> {
    if !valid_snapshot_name(name) {
        return Err(invalid_params_hint(
            "Nome de snapshot inválido.",
            name,
            "Use 1..64 caracteres [A-Za-z0-9._-], começando por letra ou número.",
        ));
    }
    Ok(())
}

fn clean_abs_target(target: &str) -> Result<String, RpcError> {
    if target.is_empty() || !target.starts_with('/') || target.chars().any(|c| c.is_control()) {
        return Err(invalid_params("Destino de mount inválido.", target));
    }
    let mut components: Vec<&str> = Vec::new();
    for c in target.split('/') {
        if c.is_empty() || c == "." {
            continue;
        }
        if c == ".." {
            return Err(invalid_params(
                "O destino do mount não pode conter '..'.",
                target,
            ));
        }
        components.push(c);
    }
    if components.is_empty() {
        return Err(invalid_params("Destino de mount inválido.", target));
    }
    Ok(format!("/{}", components.join("/")))
}

fn normalize_mounts(input: &[MachineMount]) -> Result<Vec<MachineMount>, RpcError> {
    if input.len() > qemu::MAX_MOUNTS {
        return Err(invalid_params(
            "Número de mounts acima do limite (8).",
            input.len().to_string(),
        ));
    }
    let mut out: Vec<MachineMount> = Vec::new();
    let mut tags: HashSet<String> = HashSet::new();
    let mut ids: HashSet<String> = HashSet::new();
    for (index, mount) in input.iter().enumerate() {
        let source = mount.source.trim();
        if source.is_empty() || !Path::new(source).is_absolute() {
            return Err(invalid_params(
                "O diretório compartilhado do mount deve ser absoluto.",
                source,
            ));
        }
        let meta = fs::metadata(source).map_err(|_| {
            invalid_params("O diretório compartilhado do mount não existe.", source)
        })?;
        if !meta.is_dir() {
            return Err(invalid_params(
                "O diretório compartilhado do mount precisa ser um diretório.",
                source,
            ));
        }
        let canonical = fs::canonicalize(source)
            .map_err(|e| invalid_params("Não foi possível resolver o mount.", e.to_string()))?;
        let target = clean_abs_target(&mount.target)?;
        let mut tag = mount.tag.trim().to_ascii_lowercase();
        if tag.is_empty() {
            tag = format!("host{index}");
        }
        if !crate::util::valid_mount_tag(&tag) {
            return Err(invalid_params_hint(
                "Tag de mount inválida.",
                tag,
                "Use 1..32 caracteres [a-z0-9-].",
            ));
        }
        if !tags.insert(tag.clone()) {
            return Err(invalid_params("Tag de mount duplicada.", tag));
        }
        let mut id = mount.id.trim().to_string();
        if id.is_empty() {
            id = new_uuid_v7();
        }
        if !ids.insert(id.clone()) {
            return Err(invalid_params("Id de mount duplicado.", id));
        }
        out.push(MachineMount {
            id,
            source: canonical.to_string_lossy().into_owned(),
            target,
            read_only: mount.read_only,
            tag,
        });
    }
    Ok(out)
}

fn same_port_spec(a: &MachinePort, b: &MachinePort) -> bool {
    a.host_port == b.host_port
        && a.guest_port == b.guest_port
        && norm_proto(&a.protocol) == norm_proto(&b.protocol)
        && a.expose_lan == b.expose_lan
        && a.label == b.label
}

fn same_port(a: &MachinePort, b: &MachinePort) -> bool {
    a.id == b.id && same_port_spec(a, b)
}

fn validate_port_fields(port: &MachinePort) -> Result<(), RpcError> {
    if port.host_port == 0 || port.guest_port == 0 {
        return Err(invalid_params(
            "Porta fora do intervalo 1..65535.",
            format!("{}/{}", port.host_port, port.guest_port),
        ));
    }
    let proto = norm_proto(&port.protocol);
    if proto != "tcp" && proto != "udp" {
        return Err(invalid_params(
            "Protocolo de porta inválido.",
            format!("{} (use tcp ou udp)", port.protocol),
        ));
    }
    if port.label.len() > 64 || port.label.chars().any(|c| c.is_control()) {
        return Err(invalid_params(
            "Rótulo de porta inválido (máx. 64 caracteres sem controles).",
            &port.label,
        ));
    }
    Ok(())
}

fn ensure_ports_available(
    existing: &[MachineMeta],
    own_id: &str,
    ports: &[MachinePort],
) -> Result<(), RpcError> {
    for input in ports {
        let protocol = norm_proto(&input.protocol);
        for other in existing {
            if other.id == own_id {
                continue;
            }
            let mut occupied = false;
            if other.ssh_port == input.host_port && protocol == "tcp" {
                occupied = true;
            }
            for op in &other.ports {
                if op.host_port == input.host_port && norm_proto(&op.protocol) == protocol {
                    occupied = true;
                }
            }
            if occupied {
                return Err(conflict_hint(
                    "A porta do host já está em uso por outra machine.",
                    format!("{}/{} ({})", input.host_port, protocol, other.name),
                    "Escolha outra porta do host.",
                ));
            }
        }
    }
    Ok(())
}
impl Manager {
    pub fn new(data_dir: PathBuf) -> Self {
        let store = Store::new(&data_dir);
        Self {
            data_dir,
            store,
            locks: Arc::new(MachineLocks::default()),
            state_lock: Arc::new(Mutex::new(())),
            last_reconcile: Arc::new(Mutex::new(None)),
            archive_lock: Arc::new(Mutex::new(())),
            stats: Arc::new(Mutex::new(StatsState::default())),
        }
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    #[cfg(test)]
    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn load(&self, id_or_name: &str) -> Result<MachineMeta, RpcError> {
        self.store.get(id_or_name)
    }

    pub fn existing(&self) -> Result<Vec<MachineMeta>, RpcError> {
        self.store.list()
    }

    fn probe_spec(&self, meta: &MachineMeta, dir: &Path) -> QemuSpec {
        QemuSpec::from_meta(meta, dir, String::new(), String::new(), Vec::new())
    }

    fn machine_dir(&self, id: &str) -> Result<PathBuf, RpcError> {
        self.store.machine_dir(id)
    }

    pub fn reconcile(&self) -> Result<(), RpcError> {
        let _state = self.state_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.reconcile_locked()
    }

    fn reconcile_locked(&self) -> Result<(), RpcError> {
        self.store.ensure_root()?;
        let machines = self.store.load_all()?;
        let running = qemu::scan_running_machines();
        let mut known_ids: HashSet<String> = HashSet::new();
        for snapshot in machines {
            known_ids.insert(snapshot.id.clone());
            // Adquire o lock por-machine para não disputar com start/stop/update
            // (que podem estar entre a leitura e a gravação) e relê o estado atual.
            let Ok(_machine_guard) = self.locks.acquire(&snapshot.id) else {
                continue;
            };
            let Ok(mut meta) = self.store.get(&snapshot.id) else {
                continue;
            };
            // Não mexe em machine em operação nem em transição persistida
            // (ex.: `starting` durante o start antes de o QEMU aparecer).
            if matches!(
                meta.state.as_str(),
                "provisioning" | "starting" | "stopping" | "deleting" | "deleted"
            ) {
                continue;
            }
            let pid = running.get(&meta.id).copied().unwrap_or(0);
            if pid > 0 {
                if meta.state != "running" || meta.last_boot_at.is_empty() {
                    meta.state = "running".into();
                    meta.error.clear();
                    if meta.last_boot_at.is_empty() {
                        meta.last_boot_at = now_iso();
                    }
                    let _ = self.store.persist(&meta);
                }
                continue;
            }
            if meta.state == "running" {
                meta.state = "stopped".into();
                meta.error.clear();
                let _ = self.store.persist(&meta);
            }
            if matches!(meta.state.as_str(), "stopped" | "error") {
                if let Ok(dir) = self.machine_dir(&meta.id) {
                    let _ = virtiofs::stop_machine_virtiofs(&dir);
                }
            }
        }
        // Órfãos: processos com marcador podstack:<id> sem machine conhecida e
        // que referenciam um diretório/arquivo desta instalação.
        let root_prefix = self
            .data_dir
            .canonicalize()
            .unwrap_or_else(|_| self.data_dir.clone());
        for (id, pid) in running {
            if known_ids.contains(&id) {
                continue;
            }
            let dir = self.machine_dir(&id).ok();
            let owns_dir = dir.as_ref().map(|d| d.is_dir()).unwrap_or(false);
            let refs_root = std::fs::read(format!("/proc/{pid}/cmdline"))
                .map(|bytes| {
                    let needle = root_prefix.to_string_lossy().into_owned();
                    String::from_utf8_lossy(&bytes).contains(&needle)
                })
                .unwrap_or(false);
            if owns_dir || refs_root {
                let _ = qemu::terminate_orphan(&id, pid);
            }
        }
        if let Ok(mut guard) = self.last_reconcile.lock() {
            *guard = Some(std::time::Instant::now());
        }
        Ok(())
    }

    fn reconcile_if_due(&self) {
        const INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);
        let due = match self.last_reconcile.lock() {
            Ok(guard) => guard.map(|at| at.elapsed() >= INTERVAL).unwrap_or(true),
            Err(poisoned) => poisoned
                .into_inner()
                .map(|at| at.elapsed() >= INTERVAL)
                .unwrap_or(true),
        };
        if due {
            let _ = self.reconcile();
        }
    }

    pub fn list(&self) -> Result<Vec<MachineMeta>, RpcError> {
        self.reconcile_if_due();
        self.store.load_all()
    }

    pub fn get(&self, id_or_name: &str) -> Result<MachineMeta, RpcError> {
        self.reconcile_if_due();
        self.store.get(id_or_name)
    }

    fn find_free_port(&self, existing: &[MachineMeta]) -> Result<u16, RpcError> {
        let start = std::env::var("PODSTACK_MACHINE_SSH_PORT_START")
            .ok()
            .and_then(|v| v.trim().parse::<u16>().ok())
            .unwrap_or(DEFAULT_SSH_PORT_START);
        if start == 0 {
            return Err(invalid_params(
                "Porta SSH inicial inválida.",
                start.to_string(),
            ));
        }
        let mut used: HashSet<u16> = HashSet::new();
        for meta in existing {
            if meta.ssh_port > 0 {
                used.insert(meta.ssh_port);
            }
            for port in &meta.ports {
                if port.host_port > 0 && norm_proto(&port.protocol) == "tcp" {
                    used.insert(port.host_port);
                }
            }
        }
        for offset in 0..20u32 {
            let candidate = start as u32 + offset;
            if candidate > 65535 {
                break;
            }
            let port = candidate as u16;
            if used.contains(&port) {
                continue;
            }
            if TcpListener::bind(("127.0.0.1", port)).is_err() {
                continue;
            }
            return Ok(port);
        }
        Err(conflict_hint(
            "Nenhuma porta SSH livre na faixa configurada.",
            format!("{}..{}", start, start.saturating_add(19)),
            "Libere uma porta ou ajuste machine.sshPortStart.",
        ))
    }

    pub fn validate_create(
        &self,
        req: &CreateRequest,
    ) -> Result<(String, Vec<MachineMount>), RpcError> {
        validate_machine_name_or_err(req.name.trim())?;
        let cpus = req.cpus.unwrap_or(2);
        if !(1..=MAX_CPUS).contains(&cpus) {
            return Err(invalid_params(
                format!("Número de CPUs fora do intervalo 1..{MAX_CPUS}."),
                cpus.to_string(),
            ));
        }
        let mem = req.memory_bytes.unwrap_or(4 * 1024 * 1024 * 1024);
        if mem < MIN_MEMORY {
            return Err(invalid_params(
                "Memória insuficiente (mínimo 1 GiB).",
                mem.to_string(),
            ));
        }
        let disk = req.disk_bytes.unwrap_or(20 * 1024 * 1024 * 1024);
        if disk < MIN_DISK {
            return Err(invalid_params(
                "Disco insuficiente (mínimo 1 GiB).",
                disk.to_string(),
            ));
        }
        let arch = normalize_arch(&req.arch);
        if arch != "amd64" && arch != "arm64" {
            return Err(invalid_params("Arquitetura inválida para a machine.", arch));
        }
        if req.distro.trim().is_empty() {
            return Err(invalid_params("Informe a distro da machine.", ""));
        }
        if req.isolated {
            if !req.mounts.is_empty() {
                return Err(invalid_params_hint(
                    "O modo isolado não permite mounts do host.",
                    req.mounts.len().to_string(),
                    "Remova os mounts ou desative o modo isolado.",
                ));
            }
            if req.forward_ssh_agent {
                return Err(invalid_params_hint(
                    "O modo isolado não permite encaminhar o SSH agent.",
                    "",
                    "Desative o encaminhamento do agent ou o modo isolado.",
                ));
            }
        }
        let mounts = normalize_mounts(&req.mounts)?;
        Ok((arch, mounts))
    }

    pub fn create(
        &self,
        req: &CreateRequest,
        progress: impl Fn(&str, i32),
        cancelled: Option<&AtomicBool>,
    ) -> Result<MachineMeta, RpcError> {
        let name = req.name.trim().to_string();
        let mut req = req.clone();
        req.name = name;
        let (arch, mounts) = self.validate_create(&req)?;
        self.store.ensure_root()?;
        let existing = self.existing()?;
        if existing.iter().any(|m| m.name == req.name) {
            return Err(conflict_hint(
                "Já existe uma machine com esse nome.",
                &req.name,
                "Escolha outro nome.",
            ));
        }
        let mut spec = req.distro.trim().to_string();
        if !req.version.trim().is_empty() && !spec.contains(':') {
            spec = format!("{spec}:{}", req.version.trim());
        }
        let image = distro::resolve(&self.data_dir, &spec, &arch)?;
        let is_cancelled = || {
            cancelled
                .map(|c| c.load(Ordering::Relaxed))
                .unwrap_or(false)
        };
        if is_cancelled() {
            return Err(crate::error::cancelled("Criação da machine cancelada."));
        }
        progress("image", 5);
        let backing = distro::ensure(&self.data_dir, &image, cancelled)?;
        progress("image", 70);
        if is_cancelled() {
            return Err(crate::error::cancelled("Criação da machine cancelada."));
        }
        let id = new_uuid_v7();
        let dir = self.machine_dir(&id)?;
        ensure_private_dir(&self.data_dir).map_err(|e| {
            io_error(
                "Não foi possível criar o diretório de machines.",
                e.to_string(),
            )
        })?;
        ensure_private_dir(&dir).map_err(|e| {
            io_error(
                "Não foi possível criar o diretório da machine.",
                e.to_string(),
            )
        })?;
        let cleanup = || {
            cleanup_dir(&dir);
            let _ = self.store.remove_from_index(&id);
        };
        if let Err(e) = qemu::resolve_firmware(&arch, &dir) {
            cleanup();
            return Err(e);
        }
        let (ssh_key_path, ssh_public) = match ssh::ensure_ssh_key(&dir, &req.name) {
            Ok(v) => v,
            Err(e) => {
                cleanup();
                return Err(e);
            }
        };
        progress("disk", 75);
        let disk_path = dir.join("disk.qcow2");
        if let Err(e) = qemu::create_disk(
            &disk_path,
            Path::new(&backing),
            req.disk_bytes.unwrap_or(20 * 1024 * 1024 * 1024),
        ) {
            cleanup();
            return Err(e);
        }
        progress("seed", 85);
        let seed_path = dir.join("seed.iso");
        let user = if req.user.trim().is_empty() {
            "podstack".to_string()
        } else {
            req.user.trim().to_string()
        };
        let cloud_mounts: Vec<CloudMount> = if req.isolated {
            Vec::new()
        } else {
            mounts
                .iter()
                .map(|m| CloudMount {
                    source_tag: m.tag.clone(),
                    target: m.target.clone(),
                    read_only: m.read_only,
                })
                .collect()
        };
        let seed_opts = CloudInitOptions {
            machine_id: id.clone(),
            hostname: req.name.clone(),
            user: user.clone(),
            password: req.password.clone(),
            user_data: req.user_data.clone(),
            ssh_authorized_keys: vec![ssh_public],
            environment: BTreeMap::new(),
            mounts: cloud_mounts,
        };
        if let Err(e) = cloudinit::write_seed_iso(&seed_path, &seed_opts) {
            cleanup();
            return Err(e);
        }
        if is_cancelled() {
            cleanup();
            return Err(crate::error::cancelled("Criação da machine cancelada."));
        }
        let mut meta = {
            let _state = self.state_lock.lock().unwrap_or_else(|e| e.into_inner());
            let existing = self.existing()?;
            if existing.iter().any(|m| m.name == req.name) {
                cleanup();
                return Err(conflict_hint(
                    "Já existe uma machine com esse nome.",
                    &req.name,
                    "Escolha outro nome.",
                ));
            }
            let ssh_port = match self.find_free_port(&existing) {
                Ok(p) => p,
                Err(e) => {
                    cleanup();
                    return Err(e);
                }
            };
            let now = now_iso();
            let meta = MachineMeta {
                id: id.clone(),
                name: req.name.clone(),
                distro: image.distro.clone(),
                distro_version: image.version.clone(),
                arch: arch.clone(),
                cpus: req.cpus.unwrap_or(2),
                memory_bytes: req.memory_bytes.unwrap_or(4 * 1024 * 1024 * 1024),
                disk_bytes: req.disk_bytes.unwrap_or(20 * 1024 * 1024 * 1024),
                disk_path: disk_path.to_string_lossy().into_owned(),
                seed_path: seed_path.to_string_lossy().into_owned(),
                ssh_key_path: ssh_key_path.clone(),
                ssh_port,
                ssh_user: user,
                state: "provisioning".into(),
                isolated: req.isolated,
                isolate_network: req.isolate_network || req.isolated,
                forward_ssh_agent: if req.isolated {
                    false
                } else {
                    req.forward_ssh_agent
                },
                last_boot_at: String::new(),
                created_at: now.clone(),
                updated_at: now,
                error: String::new(),
                ports: vec![MachinePort {
                    id: new_uuid_v7(),
                    host_port: ssh_port,
                    guest_port: 22,
                    protocol: "tcp".into(),
                    expose_lan: false,
                    label: "ssh".into(),
                }],
                mounts: if req.isolated { Vec::new() } else { mounts },
                serial_ports: Vec::new(),
                usb_devices: Vec::new(),
                audio_enabled: false,
            };
            if let Err(e) = self.store.persist(&meta) {
                cleanup();
                return Err(e);
            }
            meta
        };
        let ssh_config = SshConfig::from_env();
        if let Err(e) = ssh_config.sync(&meta, meta.forward_ssh_agent) {
            let _ = ssh_config.remove(&meta.name);
            cleanup();
            return Err(e);
        }
        progress("starting", 90);
        meta.state = "starting".into();
        if let Err(e) = self.store.persist(&meta) {
            cleanup();
            return Err(e);
        }
        match self.start_vm(&mut meta) {
            Ok(()) => {
                progress("running", 100);
                Ok(meta)
            }
            Err(e) => {
                // Falha ao iniciar: remove artefatos e índice para não deixar VM quebrada.
                let _ = ssh_config.remove(&meta.name);
                cleanup();
                Err(e)
            }
        }
    }

    fn start_vm(&self, meta: &mut MachineMeta) -> Result<(), RpcError> {
        let dir = self.machine_dir(&meta.id)?;
        let probe = self.probe_spec(meta, &dir);
        if qemu::is_running(&probe) {
            meta.state = "running".into();
            meta.error.clear();
            if meta.last_boot_at.is_empty() {
                meta.last_boot_at = now_iso();
            }
            let saved = self.store.persist(meta)?;
            *meta = saved;
            return Ok(());
        }
        let (code, vars) = qemu::resolve_firmware(&meta.arch, &dir)?;
        let mount_specs = virtiofs::start_mounts(meta, &dir)?;
        let spec = QemuSpec::from_meta(meta, &dir, code, vars, mount_specs);
        if let Err(e) = qemu::start(&spec) {
            let _ = virtiofs::stop_machine_virtiofs(&dir);
            return Err(e);
        }
        meta.state = "running".into();
        meta.error.clear();
        meta.last_boot_at = now_iso();
        match self.store.persist(meta) {
            Ok(saved) => {
                *meta = saved;
                Ok(())
            }
            Err(e) => {
                let _ = qemu::stop(&spec, true);
                let _ = virtiofs::stop_machine_virtiofs(&dir);
                Err(e)
            }
        }
    }

    fn stop_vm(&self, meta: &mut MachineMeta, force: bool) -> Result<(), RpcError> {
        let dir = self.machine_dir(&meta.id)?;
        let probe = self.probe_spec(meta, &dir);
        if meta.state == "stopped" && !qemu::is_running(&probe) {
            let _ = virtiofs::stop_machine_virtiofs(&dir);
            return Ok(());
        }
        meta.state = "stopping".into();
        let _ = self.store.persist(meta);
        if let Err(e) = qemu::stop(&probe, force) {
            meta.state = "error".into();
            meta.error = err_text(&e);
            let _ = self.store.persist(meta);
            return Err(e);
        }
        if let Err(e) = virtiofs::stop_machine_virtiofs(&dir) {
            meta.state = "error".into();
            meta.error = err_text(&e);
            let _ = self.store.persist(meta);
            return Err(e);
        }
        meta.state = "stopped".into();
        meta.error.clear();
        if let Ok(saved) = self.store.persist(meta) {
            *meta = saved;
        }
        Ok(())
    }

    /// Persiste o estado tentando `persist`; se a gravação de metadados falhar
    /// (ex.: config.json indisponível), tenta ainda atualizar o índice para
    /// que `machines list/get` não fique com o estado antigo.
    fn persist_state_best_effort(&self, meta: &mut MachineMeta) {
        match self.store.persist(meta) {
            Ok(saved) => *meta = saved,
            Err(_) => {
                let _ = self.store.commit_index(None, meta);
            }
        }
    }

    /// Persiste/transiciona para `starting` e inicia a VM; em falha, grava
    /// `state:"error"` e a mensagem para não deixar a VM presa em `starting`.
    fn persist_and_start_restart(&self, meta: &mut MachineMeta) -> Result<(), RpcError> {
        meta.state = "starting".into();
        meta.error.clear();
        match self.store.persist(meta) {
            Ok(saved) => *meta = saved,
            Err(e) => {
                meta.state = "error".into();
                meta.error = err_text(&e);
                self.persist_state_best_effort(meta);
                return Err(e);
            }
        }
        if let Err(e) = self.start_vm(meta) {
            meta.state = "error".into();
            meta.error = err_text(&e);
            self.persist_state_best_effort(meta);
            return Err(e);
        }
        Ok(())
    }

    fn resume_after_stop(&self, meta: &mut MachineMeta, was_running: bool) -> Result<(), RpcError> {
        if !was_running {
            return Ok(());
        }
        self.persist_and_start_restart(meta)
    }

    /// Religa a VM mesmo quando a persistência de metadados está falhando
    /// (ex.: update de disco em que o store recusou a gravação): o processo
    /// volta a rodar e a persistência é melhor esforço.
    fn restart_vm_best_effort(&self, meta: &mut MachineMeta) -> Result<(), RpcError> {
        let dir = self.machine_dir(&meta.id)?;
        let probe = self.probe_spec(meta, &dir);
        if !qemu::is_running(&probe) {
            let (code, vars) = match qemu::resolve_firmware(&meta.arch, &dir) {
                Ok(value) => value,
                Err(e) => {
                    meta.state = "error".into();
                    meta.error = err_text(&e);
                    self.persist_state_best_effort(meta);
                    return Err(e);
                }
            };
            let mount_specs = match virtiofs::start_mounts(meta, &dir) {
                Ok(value) => value,
                Err(e) => {
                    meta.state = "error".into();
                    meta.error = err_text(&e);
                    self.persist_state_best_effort(meta);
                    return Err(e);
                }
            };
            let spec = QemuSpec::from_meta(meta, &dir, code, vars, mount_specs);
            if let Err(e) = qemu::start(&spec) {
                let _ = virtiofs::stop_machine_virtiofs(&dir);
                meta.state = "error".into();
                meta.error = err_text(&e);
                self.persist_state_best_effort(meta);
                return Err(e);
            }
        }
        meta.state = "running".into();
        meta.error.clear();
        if meta.last_boot_at.is_empty() {
            meta.last_boot_at = now_iso();
        }
        self.persist_state_best_effort(meta);
        Ok(())
    }

    pub fn start(&self, id_or_name: &str) -> Result<MachineMeta, RpcError> {
        let mut meta = self.load(id_or_name)?;
        if matches!(meta.state.as_str(), "deleting" | "deleted") {
            return Err(conflict("A machine está sendo removida.", &meta.id));
        }
        let _guard = self.locks.acquire(&meta.id)?;
        if !meta.ssh_key_path.is_empty() {
            let ssh_config = SshConfig::from_env();
            if let Err(e) = ssh_config.sync(&meta, meta.forward_ssh_agent) {
                meta.state = "error".into();
                meta.error = err_text(&e);
                let _ = self.store.persist(&meta);
                return Err(e);
            }
        }
        let dir = self.machine_dir(&meta.id)?;
        let probe = self.probe_spec(&meta, &dir);
        if qemu::is_running(&probe) {
            if meta.state != "running" {
                meta.state = "running".into();
                meta.error.clear();
                if meta.last_boot_at.is_empty() {
                    meta.last_boot_at = now_iso();
                }
                meta = self.store.persist(&meta)?;
            }
            return Ok(meta);
        }
        meta.state = "starting".into();
        meta.error.clear();
        meta = self.store.persist(&meta)?;
        if let Err(e) = self.start_vm(&mut meta) {
            meta.state = "error".into();
            meta.error = err_text(&e);
            let _ = self.store.persist(&meta);
            return Err(e);
        }
        Ok(meta)
    }

    pub fn stop(&self, id_or_name: &str, force: bool) -> Result<MachineMeta, RpcError> {
        let mut meta = self.load(id_or_name)?;
        if matches!(meta.state.as_str(), "deleting" | "deleted") {
            return Err(conflict("A machine está sendo removida.", &meta.id));
        }
        let _guard = self.locks.acquire(&meta.id)?;
        self.stop_vm(&mut meta, force)?;
        Ok(meta)
    }

    pub fn restart(&self, id_or_name: &str, force: bool) -> Result<MachineMeta, RpcError> {
        let mut meta = self.load(id_or_name)?;
        let _guard = self.locks.acquire(&meta.id)?;
        self.stop_vm(&mut meta, force)?;
        meta.state = "starting".into();
        meta = self.store.persist(&meta)?;
        if let Err(e) = self.start_vm(&mut meta) {
            meta.state = "error".into();
            meta.error = err_text(&e);
            let _ = self.store.persist(&meta);
            return Err(e);
        }
        Ok(meta)
    }

    pub fn update(&self, id_or_name: &str, req: &UpdateRequest) -> Result<MachineMeta, RpcError> {
        let mut meta = self.load(id_or_name)?;
        if req.cpus.is_none()
            && req.memory_bytes.is_none()
            && req.disk_bytes.is_none()
            && req.forward_ssh_agent.is_none()
        {
            return Err(invalid_params(
                "Informe ao menos um recurso para atualizar (CPUs, memória, disco ou SSH agent).",
                "",
            ));
        }
        if meta.is_transition() {
            return Err(conflict(
                "A machine está em transição; tente novamente.",
                &meta.id,
            ));
        }
        let _guard = self.locks.acquire(&meta.id)?;
        if let Some(cpus) = req.cpus {
            if !(1..=MAX_CPUS).contains(&cpus) {
                return Err(invalid_params(
                    format!("Número de CPUs fora do intervalo 1..{MAX_CPUS}."),
                    cpus.to_string(),
                ));
            }
        }
        if let Some(mem) = req.memory_bytes {
            if mem < MIN_MEMORY {
                return Err(invalid_params(
                    "Memória insuficiente (mínimo 1 GiB).",
                    mem.to_string(),
                ));
            }
        }
        if let Some(disk) = req.disk_bytes {
            if disk < MIN_DISK {
                return Err(invalid_params(
                    "Disco insuficiente (mínimo 1 GiB).",
                    disk.to_string(),
                ));
            }
            if disk < meta.disk_bytes {
                return Err(invalid_params_hint(
                    "Não é possível encolher o disco da machine.",
                    format!("{disk} < {} bytes", meta.disk_bytes),
                    "Recrie a machine com um disco menor se precisar reduzir.",
                ));
            }
        }
        let changes = req.cpus.map(|c| c != meta.cpus).unwrap_or(false)
            || req
                .memory_bytes
                .map(|m| m != meta.memory_bytes)
                .unwrap_or(false)
            || req.disk_bytes.map(|d| d > meta.disk_bytes).unwrap_or(false);
        let agent_changes = req
            .forward_ssh_agent
            .map(|a| a != meta.forward_ssh_agent)
            .unwrap_or(false);
        if !changes && !agent_changes {
            return Ok(meta);
        }
        let ssh_config = SshConfig::from_env();
        if !changes {
            let previous = meta.forward_ssh_agent;
            meta.forward_ssh_agent = req.forward_ssh_agent.unwrap_or(previous);
            let saved = match self.store.persist(&meta) {
                Ok(m) => m,
                Err(e) => {
                    meta.forward_ssh_agent = previous;
                    return Err(e);
                }
            };
            meta = saved;
            if let Err(e) = ssh_config.sync(&meta, meta.forward_ssh_agent) {
                meta.forward_ssh_agent = previous;
                let _ = self.store.persist(&meta);
                return Err(e);
            }
            return Ok(meta);
        }
        let dir = self.machine_dir(&meta.id)?;
        let probe = self.probe_spec(&meta, &dir);
        let was_running =
            meta.state == "running" || meta.state == "starting" || qemu::is_running(&probe);
        if was_running {
            self.stop_vm(&mut meta, false)?;
        }
        let original = meta.clone();
        let previous_agent = meta.forward_ssh_agent;
        let mut update_error: Option<RpcError> = None;
        let mut resized = false;
        if let Some(cpus) = req.cpus {
            meta.cpus = cpus;
        }
        if let Some(mem) = req.memory_bytes {
            meta.memory_bytes = mem;
        }
        if let Some(disk) = req.disk_bytes {
            if disk > meta.disk_bytes {
                if let Err(e) = qemu::resize_disk(Path::new(&meta.disk_path), disk) {
                    // Rollback: recursos ainda não foram persistidos; religa a VM
                    // anterior se ela estava rodando e propaga o erro.
                    meta.cpus = original.cpus;
                    meta.memory_bytes = original.memory_bytes;
                    meta.forward_ssh_agent = original.forward_ssh_agent;
                    let mut rollback = meta.clone();
                    if let Err(restart_err) = self.resume_after_stop(&mut rollback, was_running) {
                        return Err(conflict_hint(
                            "A alteração do disco falhou e a machine não reiniciou.",
                            format!("{}; {}", err_text(&e), err_text(&restart_err)),
                            "Verifique o disco e inicie a machine manualmente.",
                        ));
                    }
                    return Err(e);
                }
                meta.disk_bytes = disk;
                resized = true;
            }
        }
        if let Some(agent) = req.forward_ssh_agent {
            meta.forward_ssh_agent = agent;
        }
        if let Err(e) = self.store.persist(&meta) {
            if resized {
                // O disco físico já cresceu e não pode ser encolhido com
                // segurança; restaura os recursos anteriores em memória e
                // religa a VM para não deixar parada uma VM que rodava.
                let mut rollback = original.clone();
                let restart = if was_running {
                    self.restart_vm_best_effort(&mut rollback)
                } else {
                    Ok(())
                };
                return match restart {
                    Ok(()) if was_running => Err(io_error(
                        "O disco cresceu, mas não foi possível salvar os metadados da machine; a machine anterior foi religada.",
                        err_text(&e),
                    )),
                    Ok(()) => Err(io_error(
                        "O disco cresceu, mas não foi possível salvar os metadados da machine.",
                        err_text(&e),
                    )),
                    Err(restart_err) => Err(conflict_hint(
                        "O disco cresceu, os metadados falharam e a machine não reiniciou.",
                        format!("{}; {}", err_text(&e), err_text(&restart_err)),
                        "Verifique o disco e inicie a machine manualmente.",
                    )),
                };
            }
            update_error = Some(e);
        }
        if update_error.is_none() && agent_changes {
            if let Err(e) = ssh_config.sync(&meta, meta.forward_ssh_agent) {
                meta.forward_ssh_agent = previous_agent;
                let _ = self.store.persist(&meta);
                update_error = Some(e);
            }
        }
        let mut result = meta.clone();
        if was_running {
            let mut restarted = meta.clone();
            match self.persist_and_start_restart(&mut restarted) {
                Ok(()) => result = restarted,
                Err(e) => {
                    if update_error.is_none() {
                        update_error = Some(conflict_hint(
                            "Os recursos foram atualizados, mas a machine não reiniciou.",
                            err_text(&e),
                            "Inicie a machine manualmente; os metadados já foram salvos.",
                        ));
                    }
                }
            }
        }
        if let Some(e) = update_error {
            return Err(e);
        }
        Ok(result)
    }

    pub fn rename(&self, id_or_name: &str, new_name: &str) -> Result<MachineMeta, RpcError> {
        let mut meta = self.load(id_or_name)?;
        if meta.is_transition() {
            return Err(conflict(
                "A machine está em transição; tente novamente.",
                &meta.id,
            ));
        }
        let _guard = self.locks.acquire(&meta.id)?;
        let _state = self.state_lock.lock().unwrap_or_else(|e| e.into_inner());
        let target = new_name.trim().to_string();
        if target == meta.name {
            return Ok(meta);
        }
        validate_machine_name_or_err(&target)?;
        let existing = self.existing()?;
        if existing.iter().any(|m| m.id != meta.id && m.name == target) {
            return Err(conflict_hint(
                "Já existe uma machine com esse nome.",
                &target,
                "Escolha outro nome.",
            ));
        }
        let old_name = meta.name.clone();
        let ssh_config = SshConfig::from_env();
        ssh_config.remove(&old_name)?;
        meta.name = target.clone();
        let saved = match self.store.persist(&meta) {
            Ok(m) => m,
            Err(e) => {
                meta.name = old_name.clone();
                let _ = self.store.persist(&meta);
                let _ = ssh_config.sync(&meta, meta.forward_ssh_agent);
                return Err(e);
            }
        };
        meta = saved;
        if let Err(e) = ssh_config.sync(&meta, meta.forward_ssh_agent) {
            meta.name = old_name.clone();
            let _ = self.store.persist(&meta);
            let _ = ssh_config.remove(&target);
            let _ = ssh_config.sync(&meta, meta.forward_ssh_agent);
            return Err(e);
        }
        if self.default_machine().ok().as_deref() == Some(old_name.as_str()) {
            let _ = self.set_default_machine(Some(&target));
        }
        Ok(meta)
    }

    pub fn default_machine(&self) -> Result<String, RpcError> {
        let path = podstack_core::paths::config_file();
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
            Err(e) => {
                return Err(io_error(
                    "Não foi possível ler a configuração.",
                    e.to_string(),
                ))
            }
        };
        let value: Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
        Ok(value
            .get("machines.default")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string())
    }

    pub fn set_default_machine(&self, name: Option<&str>) -> Result<String, RpcError> {
        let path = podstack_core::paths::config_file();
        let mut map = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
                .ok()
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default(),
            Err(_) => serde_json::Map::new(),
        };
        let canonical = match name {
            Some(n) => {
                let meta = self.load(n)?;
                map.insert("machines.default".into(), json!(meta.name));
                meta.name
            }
            None => {
                map.remove("machines.default");
                String::new()
            }
        };
        let bytes = serde_json::to_vec_pretty(&Value::Object(map))
            .map_err(|e| io_error("Não foi possível serializar a configuração.", e.to_string()))?;
        atomic_write(&path, &bytes, 0o600).map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                permission_denied(
                    "Não foi possível salvar a machine default.",
                    "Verifique as permissões de ~/.config/podstack.",
                )
            } else {
                io_error("Não foi possível salvar a machine default.", e.to_string())
            }
        })?;
        Ok(canonical)
    }

    pub fn delete(&self, id_or_name: &str, force: bool) -> Result<(), RpcError> {
        let mut meta = self.load(id_or_name)?;
        let _guard = self.locks.acquire(&meta.id)?;
        if let Err(e) = self.stop_vm(&mut meta, force) {
            if !force {
                return Err(e);
            }
            let dir = self.machine_dir(&meta.id)?;
            let _ = virtiofs::stop_machine_virtiofs(&dir);
        }
        meta = self.load(&meta.id)?;
        let dir = self.machine_dir(&meta.id)?;
        if let Ok(lm) = dir.symlink_metadata() {
            if lm.file_type().is_symlink() {
                return Err(permission_denied(
                    "O diretório da machine é um symlink.",
                    dir.to_string_lossy(),
                ));
            }
        }
        let root_canon = self
            .data_dir
            .canonicalize()
            .map_err(|e| io_error("Diretório de machines inválido.", e.to_string()))?;
        if dir.exists() {
            let canon = dir.canonicalize().map_err(|e| {
                permission_denied(
                    "O caminho da machine escapa do diretório permitido.",
                    e.to_string(),
                )
            })?;
            if !canon.starts_with(&root_canon) || canon == root_canon {
                return Err(permission_denied(
                    "O caminho da machine escapa do diretório permitido.",
                    dir.to_string_lossy(),
                ));
            }
        }
        meta.state = "deleting".into();
        meta.error.clear();
        let _ = self.store.persist(&meta);
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| {
                meta.state = "error".into();
                meta.error = "Não foi possível remover o diretório da machine.".into();
                let _ = self.store.persist(&meta);
                io_error(
                    "Não foi possível remover o diretório da machine.",
                    e.to_string(),
                )
            })?;
        }
        self.store.remove_from_index(&meta.id)?;
        let ssh_config = SshConfig::from_env();
        let _ = ssh_config.remove(&meta.name);
        if self.default_machine().ok().as_deref() == Some(meta.name.as_str()) {
            let _ = self.set_default_machine(None);
        }
        Ok(())
    }

    pub fn set_ports(
        &self,
        id_or_name: &str,
        ports: &[MachinePort],
    ) -> Result<MachineMeta, RpcError> {
        let initial = self.load(id_or_name)?;
        if initial.is_transition() {
            return Err(conflict(
                "A machine está em transição; tente novamente.",
                &initial.id,
            ));
        }
        let _guard = self.locks.acquire(&initial.id)?;
        // Seção curta: valida portas/nomes contra o índice atual sem segurar o
        // lock global durante stop/start da VM.
        let (mut meta, next, ssh_port) = {
            let _state = self.state_lock.lock().unwrap_or_else(|e| e.into_inner());
            let meta = self.store.get(&initial.id)?;
            if meta.is_transition() {
                return Err(conflict(
                    "A machine está em transição; tente novamente.",
                    &meta.id,
                ));
            }
            if meta.isolated {
                for p in ports {
                    if p.expose_lan {
                        return Err(invalid_params_hint(
                            "A machine está em modo isolado e não pode expor portas na LAN.",
                            format!("hostPort={}", p.host_port),
                            "Desative exposeLan ou recrie a machine sem o modo isolado.",
                        ));
                    }
                }
            }
            let existing = self.existing()?;
            let ssh_port = meta
                .ports
                .iter()
                .find(|p| is_ssh_port(p))
                .cloned()
                .unwrap_or_else(|| MachinePort {
                    id: new_uuid_v7(),
                    host_port: meta.ssh_port,
                    guest_port: 22,
                    protocol: "tcp".into(),
                    expose_lan: false,
                    label: "ssh".into(),
                });
            if ssh_port.host_port == 0 {
                return Err(invalid_params(
                    "A machine não tem porta SSH para preservar.",
                    &meta.id,
                ));
            }
            let mut normalized: Vec<MachinePort> = Vec::new();
            let mut ids: HashSet<String> = HashSet::new();
            let mut host_keys: HashSet<(String, u16)> = HashSet::new();
            for input in ports {
                validate_port_fields(input)?;
                if is_ssh_port(input) {
                    if input.host_port != ssh_port.host_port {
                        return Err(invalid_params_hint(
                            "A porta SSH é gerenciada pelo daemon e não pode ser alterada.",
                            format!("hostPort={}", input.host_port),
                            format!("Use hostPort={} para a porta SSH.", ssh_port.host_port),
                        ));
                    }
                    continue;
                }
                let protocol = norm_proto(&input.protocol);
                let mut id = input.id.trim().to_string();
                if id.is_empty() {
                    // Reenvio da mesma porta sem id preserva a identidade atual,
                    // evitando restart da VM quando a lista não mudou.
                    let existing_match =
                        meta.ports
                            .iter()
                            .filter(|port| !is_ssh_port(port))
                            .find(|port| {
                                port.host_port == input.host_port
                                    && port.guest_port == input.guest_port
                                    && norm_proto(&port.protocol) == protocol
                                    && port.expose_lan == input.expose_lan
                                    && port.label == input.label
                            });
                    id = existing_match
                        .map(|port| port.id.clone())
                        .unwrap_or_else(new_uuid_v7);
                }
                if !ids.insert(id.clone()) {
                    return Err(invalid_params("Id de porta duplicado.", id));
                }
                let key = (protocol.clone(), input.host_port);
                if !host_keys.insert(key.clone()) {
                    return Err(invalid_params(
                        "Porta do host duplicada no protocolo.",
                        format!("{}/{}", input.host_port, protocol),
                    ));
                }
                normalized.push(MachinePort {
                    id,
                    host_port: input.host_port,
                    guest_port: input.guest_port,
                    protocol,
                    expose_lan: input.expose_lan,
                    label: input.label.clone(),
                });
            }
            // A porta SSH sintetizada também não pode colidir com portas novas.
            if normalized
                .iter()
                .any(|p| p.host_port == ssh_port.host_port && p.protocol == "tcp")
            {
                return Err(conflict_hint(
                    "Porta do host duplicada no protocolo.",
                    format!("{}/tcp", ssh_port.host_port),
                    "A porta SSH ocupa esta porta.",
                ));
            }
            ensure_ports_available(&existing, &meta.id, &normalized)?;
            let mut next = Vec::with_capacity(normalized.len() + 1);
            next.push(ssh_port.clone());
            next.extend(normalized);
            let mut changed = next.len() != meta.ports.len();
            if !changed {
                let mut remaining = meta.ports.clone();
                for port in &next {
                    if let Some(pos) = remaining.iter().position(|p| same_port(p, port)) {
                        remaining.remove(pos);
                    } else {
                        changed = true;
                        break;
                    }
                }
            }
            if !changed {
                return Ok(meta);
            }
            (meta, next, ssh_port)
        };
        let dir = self.machine_dir(&meta.id)?;
        let probe = self.probe_spec(&meta, &dir);
        let was_running =
            meta.state == "running" || meta.state == "starting" || qemu::is_running(&probe);
        if was_running {
            self.stop_vm(&mut meta, false)?;
        }
        // Revalida colisões e persiste numa seção curta; stop/start ficam fora
        // do lock global.
        let mut change_error: Option<RpcError> = None;
        {
            let _state = self.state_lock.lock().unwrap_or_else(|e| e.into_inner());
            let existing = self.existing()?;
            match ensure_ports_available(&existing, &meta.id, &next[1..]) {
                Ok(()) => {
                    // Só troca a meta em memória após persistir com sucesso;
                    // falha de persistência/revalidação mantém as portas antigas.
                    let mut candidate = meta.clone();
                    candidate.ports = next;
                    candidate.ssh_port = ssh_port.host_port;
                    match self.store.persist(&candidate) {
                        Ok(saved) => meta = saved,
                        Err(e) => change_error = Some(e),
                    }
                }
                Err(e) => {
                    change_error = Some(e);
                }
            }
        }
        let mut result = meta.clone();
        if was_running {
            let mut restarted = meta.clone();
            match self.persist_and_start_restart(&mut restarted) {
                Ok(()) => {
                    if change_error.is_none() {
                        result = restarted;
                    }
                }
                Err(e) => {
                    let restart_err = conflict_hint(
                        "As portas foram atualizadas, mas a machine não reiniciou.",
                        err_text(&e),
                        "Inicie a machine manualmente; os metadados já foram salvos.",
                    );
                    match change_error {
                        None => change_error = Some(restart_err),
                        Some(mut previous) => {
                            previous.message = format!(
                                "{}; além disso, a machine não reiniciou: {}",
                                previous.message,
                                err_text(&e)
                            );
                            if let Some(map) = previous
                                .data
                                .as_mut()
                                .and_then(|value| value.as_object_mut())
                            {
                                map.insert("restartError".into(), json!(err_text(&e)));
                            } else {
                                previous.data = Some(json!({"restartError": err_text(&e)}));
                            }
                            change_error = Some(previous);
                        }
                    }
                }
            }
        }
        if let Some(e) = change_error {
            return Err(e);
        }
        Ok(result)
    }

    pub fn ports_list(&self, meta: &MachineMeta) -> Vec<MachinePort> {
        if meta.ports.iter().any(is_ssh_port) {
            meta.ports.clone()
        } else {
            let mut list = vec![MachinePort {
                id: new_uuid_v7(),
                host_port: meta.ssh_port,
                guest_port: 22,
                protocol: "tcp".into(),
                expose_lan: false,
                label: "ssh".into(),
            }];
            list.extend(meta.ports.clone());
            list
        }
    }

    fn apply_change_restart(
        &self,
        id_or_name: &str,
        apply: impl FnOnce(&mut MachineMeta) -> Result<bool, RpcError>,
        message: &str,
    ) -> Result<MachineMeta, RpcError> {
        let mut meta = self.load(id_or_name)?;
        if meta.is_transition() {
            return Err(conflict(
                "A machine está em transição; tente novamente.",
                &meta.id,
            ));
        }
        let _guard = self.locks.acquire(&meta.id)?;
        // Aplica só na cópia: sem mudança real, não para nem reinicia a VM.
        let mut next = meta.clone();
        if !apply(&mut next)? {
            return Ok(meta);
        }
        let dir = self.machine_dir(&meta.id)?;
        let probe = self.probe_spec(&meta, &dir);
        let was_running = matches!(meta.state.as_str(), "running" | "starting" | "stopping")
            || qemu::is_running(&probe);
        if was_running {
            self.stop_vm(&mut meta, true)?;
            next.state = meta.state.clone();
            next.error.clear();
        }
        if let Err(e) = self.store.persist(&next) {
            if was_running {
                let mut restarted = meta;
                let _ = self.persist_and_start_restart(&mut restarted);
            }
            return Err(e);
        }
        let mut result = next.clone();
        if was_running {
            let mut restarted = next;
            if let Err(e) = self.persist_and_start_restart(&mut restarted) {
                return Err(conflict_hint(
                    message,
                    err_text(&e),
                    "Inicie a machine manualmente; os metadados já foram salvos.",
                ));
            }
            result = restarted;
        }
        Ok(result)
    }

    pub fn set_serial_ports(
        &self,
        id_or_name: &str,
        paths: Vec<String>,
    ) -> Result<MachineMeta, RpcError> {
        let existing = self.existing()?;
        let target = self.load(id_or_name)?;
        let mut normalized = Vec::new();
        for path in paths {
            if path.is_empty() || !Path::new(&path).is_absolute() {
                return Err(invalid_params(
                    "O caminho da porta serial deve ser absoluto.",
                    path,
                ));
            }
            if path.chars().any(|c| c.is_control()) {
                return Err(invalid_params("Caminho de porta serial inválido.", path));
            }
            let readable = fs::metadata(&path).is_ok()
                && std::ffi::CString::new(path.as_bytes())
                    .ok()
                    .map(|c| unsafe { libc::access(c.as_ptr(), libc::R_OK) == 0 })
                    .unwrap_or(false);
            if !readable {
                return Err(invalid_params_hint(
                    "A porta serial não existe ou não pode ser lida.",
                    &path,
                    "Verifique o dispositivo e as permissões (grupo dialout).",
                ));
            }
            if normalized.contains(&path) {
                continue;
            }
            for other in &existing {
                if other.id != target.id && other.serial_ports.contains(&path) {
                    return Err(conflict_hint(
                        "A porta serial já está anexada a outra machine.",
                        format!("{path} ({})", other.name),
                        format!("Desanexe a porta da machine {} primeiro.", other.name),
                    ));
                }
            }
            normalized.push(path);
        }
        self.apply_change_restart(
            id_or_name,
            move |meta| {
                if meta.serial_ports == normalized {
                    return Ok(false);
                }
                meta.serial_ports = normalized;
                Ok(true)
            },
            "As portas seriais foram salvas, mas a machine não reiniciou.",
        )
    }

    pub fn set_usb_devices(
        &self,
        id_or_name: &str,
        devices: Vec<(i32, i32)>,
    ) -> Result<MachineMeta, RpcError> {
        let existing = self.existing()?;
        let target = self.load(id_or_name)?;
        let host = list_usb_devices();
        let mut normalized: Vec<MachineUsbDevice> = Vec::new();
        for (bus, address) in devices {
            if bus <= 0 || address <= 0 {
                return Err(invalid_params(
                    "Dispositivo USB inválido ou desconectado.",
                    format!("{bus}:{address}"),
                ));
            }
            let Some(device) = host.iter().find(|d| d.bus == bus && d.address == address) else {
                return Err(invalid_params_hint(
                    "Dispositivo USB inválido ou desconectado.",
                    format!("{bus}:{address}"),
                    "Reconecte o dispositivo e atualize a lista.",
                ));
            };
            for other in &existing {
                if other.id != target.id
                    && other
                        .usb_devices
                        .iter()
                        .any(|d| d.bus == bus && d.address == address)
                {
                    return Err(conflict_hint(
                        "O dispositivo USB já está anexado a outra machine.",
                        format!("{bus}:{address} ({})", other.name),
                        format!("Desanexe o dispositivo da machine {} primeiro.", other.name),
                    ));
                }
            }
            if !normalized
                .iter()
                .any(|d| d.bus == bus && d.address == address)
            {
                normalized.push(device.clone());
            }
        }
        self.apply_change_restart(
            id_or_name,
            move |meta| {
                if meta.usb_devices == normalized {
                    return Ok(false);
                }
                meta.usb_devices = normalized;
                Ok(true)
            },
            "Os dispositivos USB foram salvos, mas a machine não reiniciou.",
        )
    }

    pub fn set_audio_enabled(
        &self,
        id_or_name: &str,
        enabled: bool,
    ) -> Result<MachineMeta, RpcError> {
        self.apply_change_restart(
            id_or_name,
            move |meta| {
                if meta.audio_enabled == enabled {
                    return Ok(false);
                }
                meta.audio_enabled = enabled;
                Ok(true)
            },
            "O áudio foi salvo, mas a machine não reiniciou.",
        )
    }

    // --- snapshots ---------------------------------------------------------

    fn parse_snapshots(&self, meta: &MachineMeta) -> Result<Vec<MachineSnapshot>, RpcError> {
        let disk = Path::new(&meta.disk_path);
        if meta.disk_path.is_empty() || !disk.is_file() {
            return Err(io_error("O disco da machine não existe.", &meta.disk_path));
        }
        let out = qemu::qemu_img(&["info", "-U", "--output=json", &meta.disk_path], 60_000)?;
        let value: Value = serde_json::from_slice(&out).map_err(|e| {
            io_error(
                "Não foi possível interpretar as informações do disco.",
                e.to_string(),
            )
        })?;
        let mut items = Vec::new();
        if let Some(array) = value.get("snapshots").and_then(|v| v.as_array()) {
            for entry in array {
                let name = entry
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if name.is_empty() {
                    continue;
                }
                let id = entry
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let size = entry
                    .get("vm-state-size")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                let mut date = String::new();
                if let Some(sec) = entry.get("date-sec").and_then(|v| v.as_i64()) {
                    let nsec = entry.get("date-nsec").and_then(|v| v.as_i64()).unwrap_or(0);
                    let millis = nsec / 1_000_000;
                    if let Some(dt) = chrono::DateTime::from_timestamp(sec, 0) {
                        let dt = dt + chrono::Duration::milliseconds(millis);
                        date = dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                    }
                }
                items.push(MachineSnapshot {
                    id,
                    name,
                    size_bytes: size,
                    date,
                });
            }
        }
        Ok(items)
    }

    pub fn snapshots_list(&self, id_or_name: &str) -> Result<Vec<MachineSnapshot>, RpcError> {
        let meta = self.load(id_or_name)?;
        let _guard = self.locks.acquire(&meta.id)?;
        self.parse_snapshots(&meta)
    }

    pub fn snapshot_create(
        &self,
        id_or_name: &str,
        name: &str,
    ) -> Result<MachineSnapshot, RpcError> {
        validate_snapshot_name_or_err(name)?;
        let mut meta = self.load(id_or_name)?;
        let _guard = self.locks.acquire(&meta.id)?;
        let existing = self.parse_snapshots(&meta)?;
        if existing.iter().any(|s| s.name == name) {
            return Err(conflict_hint(
                "Já existe um snapshot com esse nome.",
                name,
                "Escolha outro nome ou remova o snapshot existente.",
            ));
        }
        let dir = self.machine_dir(&meta.id)?;
        let probe = self.probe_spec(&meta, &dir);
        let was_running =
            meta.state == "running" || meta.state == "starting" || qemu::is_running(&probe);
        if was_running {
            self.stop_vm(&mut meta, false)?;
        }
        let resume = |manager: &Self, meta: &mut MachineMeta| -> Option<RpcError> {
            if was_running {
                return manager.persist_and_start_restart(meta).err();
            }
            None
        };
        if let Err(e) = qemu::qemu_img(&["snapshot", "-c", name, &meta.disk_path], 60_000) {
            let _ = resume(self, &mut meta);
            return Err(e);
        }
        let created = match self.parse_snapshots(&meta) {
            Ok(list) => list
                .into_iter()
                .find(|s| s.name == name)
                .unwrap_or_else(|| MachineSnapshot {
                    id: String::new(),
                    name: name.to_string(),
                    size_bytes: 0,
                    date: now_iso(),
                }),
            Err(_) => MachineSnapshot {
                id: String::new(),
                name: name.to_string(),
                size_bytes: 0,
                date: now_iso(),
            },
        };
        if let Some(e) = resume(self, &mut meta) {
            return Err(conflict_hint(
                "O snapshot foi criado, mas a machine não reiniciou.",
                err_text(&e),
                "Inicie a machine manualmente; o snapshot já foi gravado no disco.",
            ));
        }
        Ok(created)
    }

    pub fn snapshot_restore(&self, id_or_name: &str, name: &str) -> Result<MachineMeta, RpcError> {
        validate_snapshot_name_or_err(name)?;
        let mut meta = self.load(id_or_name)?;
        let _guard = self.locks.acquire(&meta.id)?;
        let existing = self.parse_snapshots(&meta)?;
        if !existing.iter().any(|s| s.name == name) {
            return Err(crate::error::not_found("Snapshot não encontrado.", name));
        }
        let dir = self.machine_dir(&meta.id)?;
        let probe = self.probe_spec(&meta, &dir);
        let was_running =
            meta.state == "running" || meta.state == "starting" || qemu::is_running(&probe);
        if was_running {
            self.stop_vm(&mut meta, false)?;
        }
        if let Err(e) = qemu::qemu_img(&["snapshot", "-a", name, &meta.disk_path], 60_000) {
            if was_running {
                let _ = self.persist_and_start_restart(&mut meta);
            }
            return Err(e);
        }
        if !was_running {
            return Ok(meta);
        }
        if let Err(e) = self.persist_and_start_restart(&mut meta) {
            return Err(conflict_hint(
                "O snapshot foi restaurado, mas a machine não reiniciou.",
                err_text(&e),
                "Inicie a machine manualmente; o disco já foi restaurado.",
            ));
        }
        Ok(meta)
    }

    pub fn snapshot_remove(&self, id_or_name: &str, name: &str) -> Result<(), RpcError> {
        validate_snapshot_name_or_err(name)?;
        let mut meta = self.load(id_or_name)?;
        let _guard = self.locks.acquire(&meta.id)?;
        let existing = self.parse_snapshots(&meta)?;
        if !existing.iter().any(|s| s.name == name) {
            return Err(crate::error::not_found("Snapshot não encontrado.", name));
        }
        let dir = self.machine_dir(&meta.id)?;
        let probe = self.probe_spec(&meta, &dir);
        let was_running =
            meta.state == "running" || meta.state == "starting" || qemu::is_running(&probe);
        if was_running {
            self.stop_vm(&mut meta, false)?;
        }
        if let Err(e) = qemu::qemu_img(&["snapshot", "-d", name, &meta.disk_path], 60_000) {
            if was_running {
                let _ = self.persist_and_start_restart(&mut meta);
            }
            return Err(e);
        }
        if was_running {
            if let Err(e) = self.persist_and_start_restart(&mut meta) {
                return Err(conflict_hint(
                    "O snapshot foi removido, mas a machine não reiniciou.",
                    err_text(&e),
                    "Inicie a machine manualmente; o snapshot já foi removido do disco.",
                ));
            }
        }
        Ok(())
    }

    // --- clone -------------------------------------------------------------

    pub fn clone_machine(
        &self,
        id_or_name: &str,
        new_name: &str,
        progress: impl Fn(&str, i32),
        cancelled: Option<&AtomicBool>,
    ) -> Result<MachineMeta, RpcError> {
        let target_name = new_name.trim().to_string();
        validate_machine_name_or_err(&target_name)?;
        let is_cancelled = || {
            cancelled
                .map(|c| c.load(Ordering::Relaxed))
                .unwrap_or(false)
        };
        let source = self.load(id_or_name)?;
        if source.is_transition() {
            return Err(conflict(
                "A machine está em transição; tente novamente.",
                &source.id,
            ));
        }
        let _guard = self.locks.acquire(&source.id)?;
        let existing = self.existing()?;
        if existing.iter().any(|m| m.name == target_name) {
            return Err(conflict_hint(
                "Já existe uma machine com esse nome.",
                &target_name,
                "Escolha outro nome.",
            ));
        }
        let mut source = source;
        let dir = self.machine_dir(&source.id)?;
        let probe = self.probe_spec(&source, &dir);
        let was_running =
            source.state == "running" || source.state == "starting" || qemu::is_running(&probe);
        let resume = |manager: &Self, source: &mut MachineMeta| -> Option<RpcError> {
            if was_running {
                return manager.persist_and_start_restart(source).err();
            }
            None
        };
        if was_running {
            progress("stopping", 5);
            self.stop_vm(&mut source, false)?;
        }
        if is_cancelled() {
            let _ = resume(self, &mut source);
            return Err(crate::error::cancelled("Clonagem cancelada."));
        }
        let target_id = new_uuid_v7();
        let target_dir = self.machine_dir(&target_id)?;
        let cleanup = || {
            cleanup_dir(&target_dir);
            let _ = self.store.remove_from_index(&target_id);
            let _ = SshConfig::from_env().remove(&target_name);
        };
        ensure_private_dir(&target_dir).map_err(|e| {
            let _ = resume(self, &mut source);
            io_error(
                "Não foi possível criar o diretório da clonagem.",
                e.to_string(),
            )
        })?;
        progress("disk", 20);
        let flattened = target_dir.join("disk.qcow2");
        if let Err(e) = qemu::flatten_disk(
            Path::new(&source.disk_path),
            &flattened,
            cancelled,
            "Clonagem",
        ) {
            cleanup();
            let _ = resume(self, &mut source);
            return Err(e);
        }
        if is_cancelled() {
            cleanup();
            let _ = resume(self, &mut source);
            return Err(crate::error::cancelled("Clonagem cancelada."));
        }
        progress("copy", 60);
        let (ssh_key_path, ssh_public) = match ssh::ensure_ssh_key(&target_dir, &target_name) {
            Ok(v) => v,
            Err(e) => {
                cleanup();
                let _ = resume(self, &mut source);
                return Err(e);
            }
        };
        let seed_path = target_dir.join("seed.iso");
        let seed_opts = CloudInitOptions {
            machine_id: target_id.clone(),
            hostname: target_name.clone(),
            user: source.ssh_user.clone(),
            password: String::new(),
            user_data: String::new(),
            ssh_authorized_keys: vec![ssh_public],
            environment: BTreeMap::new(),
            mounts: Vec::new(),
        };
        if let Err(e) = cloudinit::write_seed_iso(&seed_path, &seed_opts) {
            cleanup();
            let _ = resume(self, &mut source);
            return Err(e);
        }
        let mut meta = {
            let _state = self.state_lock.lock().unwrap_or_else(|e| e.into_inner());
            let existing = self.existing()?;
            if existing.iter().any(|m| m.name == target_name) {
                cleanup();
                let _ = resume(self, &mut source);
                return Err(conflict_hint(
                    "Já existe uma machine com esse nome.",
                    &target_name,
                    "Escolha outro nome.",
                ));
            }
            let ssh_port = match self.find_free_port(&existing) {
                Ok(p) => p,
                Err(e) => {
                    cleanup();
                    let _ = resume(self, &mut source);
                    return Err(e);
                }
            };
            let now = now_iso();
            let meta = MachineMeta {
                id: target_id.clone(),
                name: target_name.clone(),
                distro: source.distro.clone(),
                distro_version: source.distro_version.clone(),
                arch: source.arch.clone(),
                cpus: source.cpus,
                memory_bytes: source.memory_bytes,
                disk_bytes: source.disk_bytes,
                disk_path: flattened.to_string_lossy().into_owned(),
                seed_path: seed_path.to_string_lossy().into_owned(),
                ssh_key_path,
                ssh_port,
                ssh_user: source.ssh_user.clone(),
                state: "stopped".into(),
                isolated: source.isolated,
                isolate_network: source.isolate_network,
                forward_ssh_agent: if source.isolated {
                    false
                } else {
                    source.forward_ssh_agent
                },
                last_boot_at: String::new(),
                created_at: now.clone(),
                updated_at: now,
                error: String::new(),
                ports: vec![MachinePort {
                    id: new_uuid_v7(),
                    host_port: ssh_port,
                    guest_port: 22,
                    protocol: "tcp".into(),
                    expose_lan: false,
                    label: "ssh".into(),
                }],
                mounts: Vec::new(),
                serial_ports: Vec::new(),
                usb_devices: Vec::new(),
                audio_enabled: false,
            };
            progress("metadata", 80);
            if let Err(e) = self.store.persist(&meta) {
                cleanup();
                let _ = resume(self, &mut source);
                return Err(e);
            }
            meta
        };
        let ssh_config = SshConfig::from_env();
        if let Err(e) = ssh_config.sync(&meta, meta.forward_ssh_agent) {
            cleanup();
            let _ = resume(self, &mut source);
            return Err(e);
        }
        meta = self.store.persist(&meta)?;
        if was_running {
            progress("starting", 95);
            if let Some(e) = resume(self, &mut source) {
                return Err(conflict_hint(
                    "A machine foi clonada, mas a origem não reiniciou.",
                    err_text(&e),
                    "Inicie a machine de origem manualmente; o clone já foi criado.",
                ));
            }
        }
        progress("done", 100);
        Ok(meta)
    }

    // --- export/import -----------------------------------------------------

    pub fn export(
        &self,
        id_or_name: &str,
        archive_path: &str,
        force: bool,
        progress: impl Fn(&str, i32),
        cancelled: Option<&AtomicBool>,
    ) -> Result<MachineMeta, RpcError> {
        let is_cancelled = || {
            cancelled
                .map(|c| c.load(Ordering::Relaxed))
                .unwrap_or(false)
        };
        let path = Path::new(archive_path);
        if archive_path.trim().is_empty() || !path.is_absolute() {
            return Err(invalid_params(
                "Informe um caminho absoluto para o export.",
                archive_path,
            ));
        }
        use podstack_core::path_guard::canonical_write_target;
        let write_path = canonical_write_target(path).map_err(|err| {
            invalid_params(
                "Destino de export inválido (sem '..'/symlink e com diretório existente).",
                format!("{archive_path}: {}", err.message()),
            )
        })?;
        let meta = self.load(id_or_name)?;
        if matches!(
            meta.state.as_str(),
            "provisioning" | "starting" | "stopping" | "deleting"
        ) {
            return Err(conflict(
                "A machine está em transição; tente novamente.",
                &meta.id,
            ));
        }
        let _machine_guard = self.locks.acquire(&meta.id)?;
        let _archive_guard = self.archive_lock.lock().unwrap_or_else(|e| e.into_inner());
        let data_dir_canon = self
            .data_dir
            .canonicalize()
            .unwrap_or_else(|_| self.data_dir.clone());
        if write_path.starts_with(&data_dir_canon) {
            return Err(invalid_params(
                "O export não pode sobrescrever arquivos internos de machines.",
                archive_path,
            ));
        }
        for internal in [&meta.disk_path, &meta.seed_path, &meta.ssh_key_path] {
            let internal_path = Path::new(internal);
            let resolved = internal_path
                .canonicalize()
                .unwrap_or_else(|_| internal_path.to_path_buf());
            if write_path == internal_path || write_path == resolved {
                return Err(invalid_params(
                    "O export não pode sobrescrever um arquivo interno da machine.",
                    archive_path,
                ));
            }
        }
        if write_path.exists() {
            let lm = write_path.symlink_metadata().map_err(|e| {
                io_error(
                    "Não foi possível inspecionar o destino do export.",
                    e.to_string(),
                )
            })?;
            if lm.file_type().is_symlink() {
                return Err(invalid_params(
                    "O destino do export não pode ser um symlink.",
                    archive_path,
                ));
            }
            if lm.is_dir() {
                return Err(invalid_params(
                    "O destino do export não é um arquivo.",
                    archive_path,
                ));
            }
            if !force {
                return Err(conflict_hint(
                    "O arquivo de export já existe.",
                    archive_path,
                    "Escolha outro caminho ou use --force para substituir.",
                ));
            }
        }
        let mut meta = meta;
        let dir = self.machine_dir(&meta.id)?;
        let probe = self.probe_spec(&meta, &dir);
        let was_running =
            meta.state == "running" || meta.state == "starting" || qemu::is_running(&probe);
        if was_running {
            progress("stopping", 2);
            self.stop_vm(&mut meta, false)?;
        }
        let resume = |manager: &Self, meta: &mut MachineMeta| -> Option<RpcError> {
            if was_running {
                return manager.persist_and_start_restart(meta).err();
            }
            None
        };
        let staging = self.data_dir.join(format!(".export-{}", fresh_id("s")));
        let cleanup = |staging: &Path| {
            cleanup_dir(staging);
        };
        if let Err(e) = ensure_private_dir(&staging) {
            let _ = resume(self, &mut meta);
            return Err(io_error(
                "Não foi possível criar o diretório temporário do export.",
                e.to_string(),
            ));
        }
        if is_cancelled() {
            cleanup(&staging);
            let _ = resume(self, &mut meta);
            return Err(crate::error::cancelled("Exportação cancelada."));
        }
        progress("disk", 5);
        let flattened = staging.join("disk.qcow2");
        if let Err(e) = qemu::flatten_disk(
            Path::new(&meta.disk_path),
            &flattened,
            cancelled,
            "Exportação",
        ) {
            cleanup(&staging);
            let _ = resume(self, &mut meta);
            return Err(e);
        }
        if is_cancelled() {
            cleanup(&staging);
            let _ = resume(self, &mut meta);
            return Err(crate::error::cancelled("Exportação cancelada."));
        }
        let manifest = Manifest {
            format: archive::FORMAT_ID.into(),
            created_at: now_iso(),
            name: meta.name.clone(),
            distro: meta.distro.clone(),
            distro_version: meta.distro_version.clone(),
            arch: meta.arch.clone(),
            cpus: meta.cpus,
            memory_bytes: meta.memory_bytes,
            disk_bytes: meta.disk_bytes,
            ssh_user: meta.ssh_user.clone(),
            isolated: meta.isolated,
            isolate_network: meta.isolate_network,
            forward_ssh_agent: meta.forward_ssh_agent,
            artifacts: Vec::new(),
        };
        progress("archive", 55);
        let result = archive::write_archive(
            &write_path,
            manifest,
            &flattened,
            Path::new(&meta.seed_path),
            Path::new(&meta.ssh_key_path),
            Path::new(&format!("{}.pub", meta.ssh_key_path)),
            cancelled,
        );
        cleanup(&staging);
        if let Err(e) = result {
            let _ = resume(self, &mut meta);
            return Err(e);
        }
        progress("archive", 95);
        if was_running {
            progress("starting", 97);
            if let Some(e) = resume(self, &mut meta) {
                return Err(conflict_hint(
                    "O export foi concluído, mas a machine não reiniciou.",
                    err_text(&e),
                    "Inicie a machine manualmente; o arquivo exportado já foi gravado.",
                ));
            }
            meta = self.load(&meta.id).unwrap_or(meta);
        }
        progress("done", 100);
        Ok(meta)
    }

    pub fn import(
        &self,
        archive_path: &str,
        name: &str,
        force: bool,
        progress: impl Fn(&str, i32),
        cancelled: Option<&AtomicBool>,
    ) -> Result<MachineMeta, RpcError> {
        let path = Path::new(archive_path);
        if archive_path.trim().is_empty() || !path.is_absolute() {
            return Err(invalid_params(
                "Informe um arquivo de machine existente.",
                archive_path,
            ));
        }
        let _archive_guard = self.archive_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.store.ensure_root()?;
        let staging = self.data_dir.join(format!(".import-{}", fresh_id("s")));
        ensure_private_dir(&staging).map_err(|e| {
            io_error(
                "Diretório temporário do import indisponível.",
                e.to_string(),
            )
        })?;
        progress("verify", 5);
        let manifest = match archive::extract_archive(path, &staging, cancelled) {
            Ok(v) => v,
            Err(e) => {
                cleanup_dir(&staging);
                return Err(e);
            }
        };
        progress("verify", 60);
        let requested = name.trim();
        let final_name = if requested.is_empty() {
            manifest.name.trim().to_string()
        } else {
            requested.to_string()
        };
        if let Err(e) = validate_machine_name_or_err(&final_name) {
            cleanup_dir(&staging);
            return Err(e);
        }
        // Seção curta: escolhe porta/id e valida conflito sem segurar o lock
        // global durante SSH sync, stop da VM antiga ou rename de diretório.
        let (replaced, ssh_port, new_id) = {
            let _state = self.state_lock.lock().unwrap_or_else(|e| e.into_inner());
            let existing = self.existing()?;
            let replaced = existing.iter().find(|m| m.name == final_name).cloned();
            if replaced.is_some() && !force {
                cleanup_dir(&staging);
                return Err(conflict_hint(
                    "Já existe uma machine com esse nome.",
                    &final_name,
                    "Escolha outro nome ou use --force para substituir.",
                ));
            }
            let ssh_port = match self.find_free_port(&existing) {
                Ok(p) => p,
                Err(e) => {
                    cleanup_dir(&staging);
                    return Err(e);
                }
            };
            (replaced, ssh_port, new_uuid_v7())
        };
        let replaced_guard = match replaced.as_ref() {
            Some(old) => match self.locks.acquire(&old.id) {
                Ok(guard) => Some(guard),
                Err(e) => {
                    cleanup_dir(&staging);
                    return Err(e);
                }
            },
            None => None,
        };
        let final_dir = self.machine_dir(&new_id)?;
        if let Err(e) = fs::rename(&staging, &final_dir) {
            cleanup_dir(&staging);
            return Err(io_error(
                "Não foi possível mover a machine importada.",
                e.to_string(),
            ));
        }
        let cleanup_new = || {
            cleanup_dir(&final_dir);
        };
        let disk_path = final_dir.join("disk.qcow2");
        let seed_path = final_dir.join("seed.iso");
        let ssh_key_path = final_dir.join("id_ed25519");
        let ssh_pub_path = final_dir.join("id_ed25519.pub");
        crate::util::set_mode(&final_dir, 0o700);
        crate::util::set_mode(&disk_path, 0o600);
        crate::util::set_mode(&seed_path, 0o600);
        crate::util::set_mode(&ssh_key_path, 0o600);
        crate::util::set_mode(&ssh_pub_path, 0o644);
        let now = now_iso();
        let isolated = manifest.isolated;
        let meta = MachineMeta {
            id: new_id.clone(),
            name: final_name.clone(),
            distro: manifest.distro.clone(),
            distro_version: manifest.distro_version.clone(),
            arch: manifest.arch.clone(),
            cpus: manifest.cpus,
            memory_bytes: manifest.memory_bytes,
            disk_bytes: manifest.disk_bytes,
            disk_path: disk_path.to_string_lossy().into_owned(),
            seed_path: seed_path.to_string_lossy().into_owned(),
            ssh_key_path: ssh_key_path.to_string_lossy().into_owned(),
            ssh_port,
            ssh_user: manifest.ssh_user.clone(),
            state: "stopped".into(),
            isolated,
            isolate_network: manifest.isolate_network || isolated,
            forward_ssh_agent: if isolated {
                false
            } else {
                manifest.forward_ssh_agent
            },
            last_boot_at: String::new(),
            created_at: now.clone(),
            updated_at: now,
            error: String::new(),
            ports: vec![MachinePort {
                id: new_uuid_v7(),
                host_port: ssh_port,
                guest_port: 22,
                protocol: "tcp".into(),
                expose_lan: false,
                label: "ssh".into(),
            }],
            mounts: Vec::new(),
            serial_ports: Vec::new(),
            usb_devices: Vec::new(),
            audio_enabled: false,
        };
        progress("metadata", 80);
        let meta = match self.store.write_meta_files(&meta) {
            Ok(meta) => meta,
            Err(e) => {
                cleanup_new();
                return Err(e);
            }
        };
        let ssh_config = SshConfig::from_env();
        let restore_old_ssh = |old: Option<&MachineMeta>| {
            if let Some(old) = old {
                let _ = ssh_config.sync(old, old.forward_ssh_agent);
            } else {
                let _ = ssh_config.remove(&final_name);
            }
        };
        if let Err(e) = ssh_config.sync(&meta, meta.forward_ssh_agent) {
            cleanup_new();
            restore_old_ssh(replaced.as_ref());
            return Err(e);
        }
        let mut backup_dir: Option<PathBuf> = None;
        if let Some(old) = replaced.as_ref() {
            let mut old_live = self.store.get(&old.id).unwrap_or_else(|_| old.clone());
            let old_dir = self.machine_dir(&old_live.id)?;
            let probe = self.probe_spec(&old_live, &old_dir);
            let was_running = old_live.state == "running"
                || old_live.state == "starting"
                || qemu::is_running(&probe);
            if was_running {
                if let Err(e) = self.stop_vm(&mut old_live, true) {
                    cleanup_new();
                    restore_old_ssh(Some(old));
                    return Err(e);
                }
            }
            if old_dir.exists() {
                let backup = self
                    .data_dir
                    .join(format!(".backup-{}-{}", old.id, fresh_id("s")));
                if let Err(e) = fs::rename(&old_dir, &backup) {
                    cleanup_new();
                    restore_old_ssh(Some(old));
                    return Err(io_error(
                        "Não foi possível preservar a machine substituída.",
                        e.to_string(),
                    ));
                }
                backup_dir = Some(backup);
            }
        }
        let commit_result = (|| -> Result<(), RpcError> {
            let _state = self.state_lock.lock().unwrap_or_else(|e| e.into_inner());
            let existing = self.existing()?;
            let conflict = existing.iter().any(|m| {
                m.id != meta.id
                    && m.name == final_name
                    && Some(m.id.as_str()) != replaced.as_ref().map(|old| old.id.as_str())
            });
            if conflict {
                return Err(conflict_hint(
                    "Já existe uma machine com esse nome.",
                    &final_name,
                    "Escolha outro nome ou use --force para substituir.",
                ));
            }
            if existing.iter().any(|m| {
                m.id != meta.id
                    && Some(m.id.as_str()) != replaced.as_ref().map(|old| old.id.as_str())
                    && (m.ssh_port == meta.ssh_port
                        || m.ports.iter().any(|p| p.host_port == meta.ssh_port))
            }) {
                return Err(conflict_hint(
                    "A porta SSH reservada para o import foi usada por outra machine.",
                    format!("{}", meta.ssh_port),
                    "Tente importar novamente.",
                ));
            }
            self.store
                .commit_index(replaced.as_ref().map(|old| old.id.as_str()), &meta)
        })();
        if let Err(e) = commit_result {
            if let (Some(old), Some(backup)) = (replaced.as_ref(), backup_dir.as_ref()) {
                let old_dir = self.machine_dir(&old.id)?;
                let _ = fs::rename(backup, &old_dir);
            }
            cleanup_new();
            restore_old_ssh(replaced.as_ref());
            return Err(e);
        }
        if let Some(backup) = backup_dir {
            cleanup_dir(&backup);
        }
        drop(replaced_guard);
        progress("done", 100);
        Ok(meta)
    }

    // --- console/logs ------------------------------------------------------

    fn console_file(&self, meta: &MachineMeta) -> Result<Option<PathBuf>, RpcError> {
        let dir = self.machine_dir(&meta.id)?;
        let dir_canon = dir
            .canonicalize()
            .map_err(|e| io_error("O diretório da machine não existe.", e.to_string()))?;
        let path = dir.join("console.log");
        let lm = match path.symlink_metadata() {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io_error("Não foi possível ler o console.", e.to_string())),
        };
        if lm.file_type().is_symlink() || !lm.is_file() {
            return Err(io_error(
                "O console da machine não é um arquivo regular.",
                &meta.id,
            ));
        }
        let canon = path
            .canonicalize()
            .map_err(|e| io_error("Não foi possível ler o console.", e.to_string()))?;
        if !canon.starts_with(&dir_canon) {
            return Err(io_error(
                "O arquivo de console escapa do diretório da machine.",
                &meta.id,
            ));
        }
        Ok(Some(canon))
    }

    fn read_tail(&self, meta: &MachineMeta, max_bytes: usize) -> Result<Vec<u8>, RpcError> {
        let Some(path) = self.console_file(meta)? else {
            return Ok(Vec::new());
        };
        let mut file = fs::File::open(&path)
            .map_err(|e| io_error("Não foi possível ler o console.", e.to_string()))?;
        let size = file
            .metadata()
            .map_err(|e| io_error("Não foi possível ler o console.", e.to_string()))?
            .len();
        let start = size.saturating_sub(max_bytes as u64);
        file.seek(SeekFrom::Start(start))
            .map_err(|e| io_error("Não foi possível ler o console.", e.to_string()))?;
        let mut buf = Vec::new();
        file.read_to_end(&mut buf)
            .map_err(|e| io_error("Não foi possível ler o console.", e.to_string()))?;
        Ok(buf)
    }

    pub fn logs(&self, id_or_name: &str, tail: Option<i64>) -> Result<Vec<String>, RpcError> {
        let meta = self.load(id_or_name)?;
        let tail = tail.unwrap_or(200).clamp(1, 2000) as usize;
        let data = self.read_tail(&meta, 512 * 1024)?;
        let text = String::from_utf8_lossy(&data);
        let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
        let start = lines.len().saturating_sub(tail);
        Ok(lines[start..].to_vec())
    }

    pub fn console_read(
        &self,
        id_or_name: &str,
        tail_bytes: Option<i64>,
    ) -> Result<(String, String), RpcError> {
        let meta = self.load(id_or_name)?;
        let tail = tail_bytes.unwrap_or(64 * 1024).clamp(1, 512 * 1024) as usize;
        let data = self.read_tail(&meta, tail)?;
        Ok((meta.id, String::from_utf8_lossy(&data).into_owned()))
    }

    /// Leitura do console com janela de follow limitada (sem subscribe),
    /// acumulando bytes anexados ao arquivo até `seconds`.
    pub fn console_read_follow(
        &self,
        id_or_name: &str,
        tail_bytes: Option<i64>,
        seconds: f64,
    ) -> Result<(String, String), RpcError> {
        let meta = self.load(id_or_name)?;
        let tail = tail_bytes.unwrap_or(64 * 1024).clamp(1, 512 * 1024) as usize;
        let max_bytes = 512 * 1024usize;
        let mut buf = self.read_tail(&meta, tail)?;
        if buf.len() > max_bytes {
            let cut = buf.len() - max_bytes;
            buf.drain(..cut);
        }
        let window = if seconds.is_finite() {
            seconds.clamp(0.0, 30.0)
        } else {
            0.0
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs_f64(window);
        let mut offset = self
            .console_file(&meta)?
            .and_then(|path| fs::metadata(path).ok())
            .map(|meta| meta.len())
            .unwrap_or(0);
        while std::time::Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            std::thread::sleep(remaining.min(std::time::Duration::from_millis(50)));
            let Some(path) = self.console_file(&meta)? else {
                break;
            };
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            let len = metadata.len();
            if len < offset {
                offset = 0;
            }
            if len > offset {
                let Ok(mut file) = fs::File::open(&path) else {
                    continue;
                };
                if file.seek(SeekFrom::Start(offset)).is_err() {
                    continue;
                }
                let want = (len - offset).min(max_bytes as u64) as usize;
                let mut chunk = vec![0u8; want];
                let read = file.read(&mut chunk).unwrap_or(0);
                if read > 0 {
                    buf.extend_from_slice(&chunk[..read]);
                    offset = offset.saturating_add(read as u64);
                    if buf.len() > max_bytes {
                        let cut = buf.len() - max_bytes;
                        buf.drain(..cut);
                    }
                }
            }
        }
        Ok((meta.id, String::from_utf8_lossy(&buf).into_owned()))
    }

    // --- stats/files/exec --------------------------------------------------

    pub fn ssh_info(&self, id_or_name: &str) -> Result<ssh::SshInfo, RpcError> {
        let meta = self.load(id_or_name)?;
        let cfg = SshConfig::from_env();
        ssh::ssh_info(&meta, &cfg)
    }

    pub fn stats_once(&self, id_or_name: &str) -> Result<Value, RpcError> {
        let meta = self.load(id_or_name)?;
        let mut state = self.stats.lock().unwrap_or_else(|e| e.into_inner());
        ssh::collect_stats(&meta, &mut state)
    }

    pub fn serial_list(&self, id_or_name: &str) -> Result<Value, RpcError> {
        let meta = self.load(id_or_name)?;
        let ports = list_serial_ports();
        Ok(json!({
            "ports": ports,
            "machine": {
                "id": meta.id,
                "name": meta.name,
                "serialPorts": meta.serial_ports,
            }
        }))
    }

    pub fn usb_list(&self, id_or_name: &str) -> Result<Value, RpcError> {
        let meta = self.load(id_or_name)?;
        let devices: Vec<Value> = list_usb_devices()
            .into_iter()
            .map(|d| {
                json!({
                    "bus": d.bus,
                    "address": d.address,
                    "vendorId": d.vendor_id,
                    "productId": d.product_id,
                    "description": d.description,
                })
            })
            .collect();
        Ok(json!({
            "devices": devices,
            "machine": {
                "id": meta.id,
                "name": meta.name,
                "usbDevices": meta.usb_devices,
            }
        }))
    }
}

fn list_serial_ports() -> Vec<Value> {
    let dev = Path::new("/dev");
    let sys = Path::new("/sys/class/tty");
    let mut ports = Vec::new();
    let Ok(entries) = fs::read_dir(dev) else {
        return ports;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with("ttyUSB") || n.starts_with("ttyACM") || n.starts_with("ttyS"))
        .collect();
    names.sort();
    for name in names {
        let path = dev.join(&name);
        let (kind, mut description, present): (&str, String, bool) = if name.starts_with("ttyUSB") {
            (
                "usb",
                read_usb_serial_description(sys, &name, "Adaptador USB serial"),
                true,
            )
        } else if name.starts_with("ttyACM") {
            (
                "acm",
                read_usb_serial_description(sys, &name, "Dispositivo CDC-ACM"),
                true,
            )
        } else {
            let sys_path = sys.join(&name).join("type");
            let type_val = fs::read_to_string(&sys_path)
                .ok()
                .and_then(|v| v.trim().parse::<i32>().ok())
                .unwrap_or(0);
            if type_val <= 0 {
                ("uart", String::new(), false)
            } else {
                let type_name = match type_val {
                    1 => "8250",
                    2 => "16450",
                    3 => "16550",
                    4 => "16550A",
                    5 => "16650",
                    6 => "16750",
                    7 => "16850",
                    8 => "16950",
                    _ => "",
                };
                (
                    "uart",
                    if type_name.is_empty() {
                        "UART".into()
                    } else {
                        format!("UART {type_name}")
                    },
                    true,
                )
            }
        };
        if !present {
            continue;
        }
        if description.is_empty() {
            description = "UART".into();
        }
        let readable = std::ffi::CString::new(path.to_string_lossy().as_bytes())
            .ok()
            .map(|c| unsafe { libc::access(c.as_ptr(), libc::R_OK) == 0 })
            .unwrap_or(false);
        let canonical = path.canonicalize().unwrap_or(path.clone());
        ports.push(json!({
            "path": canonical.to_string_lossy(),
            "kind": kind,
            "description": description,
            "readable": readable,
        }));
    }
    ports
}

fn read_usb_serial_description(sys_tty: &Path, name: &str, fallback: &str) -> String {
    let mut dir = sys_tty.join(name).join("device");
    for _ in 0..4 {
        let manufacturer = fs::read_to_string(dir.join("manufacturer"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let product = fs::read_to_string(dir.join("product"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if !manufacturer.is_empty() || !product.is_empty() {
            return format!("{} {}", manufacturer, product).trim().to_string();
        }
        let vid = fs::read_to_string(dir.join("idVendor"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let pid = fs::read_to_string(dir.join("idProduct"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if !vid.is_empty() && !pid.is_empty() {
            return format!("{vid}:{pid}");
        }
        dir = dir.join("..");
    }
    fallback.to_string()
}

pub fn list_usb_devices() -> Vec<MachineUsbDevice> {
    let root = std::env::var("PODSTACK_SYSFS_USB")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/sys/bus/usb/devices"));
    let mut devices = Vec::new();
    let Ok(entries) = fs::read_dir(&root) else {
        return devices;
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        let bus = fs::read_to_string(dir.join("busnum"))
            .ok()
            .and_then(|v| v.trim().parse::<i32>().ok())
            .unwrap_or(0);
        let address = fs::read_to_string(dir.join("devnum"))
            .ok()
            .and_then(|v| v.trim().parse::<i32>().ok())
            .unwrap_or(0);
        if bus <= 0 || address <= 0 {
            continue;
        }
        let class = fs::read_to_string(dir.join("bDeviceClass"))
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        if class == "09" {
            continue;
        }
        let vendor_id = fs::read_to_string(dir.join("idVendor"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let product_id = fs::read_to_string(dir.join("idProduct"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if vendor_id.is_empty() || product_id.is_empty() {
            continue;
        }
        let manufacturer = fs::read_to_string(dir.join("manufacturer"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let product = fs::read_to_string(dir.join("product"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let description = if !manufacturer.is_empty() || !product.is_empty() {
            format!("{manufacturer} {product}").trim().to_string()
        } else {
            format!(
                "{}:{}",
                vendor_id.to_ascii_uppercase(),
                product_id.to_ascii_uppercase()
            )
        };
        devices.push(MachineUsbDevice {
            bus,
            address,
            vendor_id,
            product_id,
            description,
        });
    }
    devices
}
