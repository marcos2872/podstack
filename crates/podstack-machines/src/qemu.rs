// SPDX-License-Identifier: GPL-3.0-or-later
//! Builder de linha de comando QEMU, firmware, runtime de processos e helpers
//! `qemu-img`.

use crate::error::{conflict, invalid_params, io_error, timeout, unsupported};
use crate::model::MachineMeta;
use crate::qmp::QmpClient;
use crate::util::{is_executable, resolve_binary, set_mode};
use podstack_protocol::RpcError;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const MIN_MEMORY_BYTES: i64 = 1024 * 1024 * 1024;
pub const MIN_DISK_BYTES: i64 = 1024 * 1024 * 1024;
pub const MAX_CPUS: u32 = 256;
pub const MAX_MOUNTS: usize = 8;

#[derive(Debug, Clone)]
pub struct QemuPortSpec {
    pub protocol: String,
    pub host_port: u16,
    pub guest_port: u16,
    pub host_address: String,
}

#[derive(Debug, Clone)]
pub struct QemuMountSpec {
    pub tag: String,
    pub source: String,
    /// `Some(socket)` => virtiofs (`vhost-user-fs-pci`); `None` => fallback 9p.
    pub socket_path: Option<String>,
    pub read_only: bool,
}

#[derive(Debug, Clone)]
pub struct QemuSpec {
    pub machine_id: String,
    pub name: String,
    pub arch: String,
    pub cpus: u32,
    pub memory_bytes: i64,
    pub disk_path: String,
    pub seed_path: String,
    pub qmp_socket_path: String,
    pub console_log_path: String,
    pub pid_file: String,
    pub ssh_port: u16,
    pub kvm: bool,
    pub isolate_network: bool,
    pub ovmf_code_path: String,
    pub ovmf_vars_path: String,
    pub mounts: Vec<QemuMountSpec>,
    pub ports: Vec<QemuPortSpec>,
    pub serial_ports: Vec<String>,
    pub usb_devices: Vec<(i32, i32)>,
    pub audio_enabled: bool,
}

impl QemuSpec {
    pub fn from_meta(
        meta: &MachineMeta,
        dir: &Path,
        ovmf_code: String,
        ovmf_vars: String,
        mounts: Vec<QemuMountSpec>,
    ) -> Self {
        let mut ports: Vec<QemuPortSpec> = Vec::new();
        let mut entries: Vec<_> = meta.ports.clone();
        if !entries.iter().any(crate::model::is_ssh_port) && meta.ssh_port > 0 {
            entries.insert(
                0,
                crate::model::MachinePort {
                    id: "ssh".into(),
                    host_port: meta.ssh_port,
                    guest_port: 22,
                    protocol: "tcp".into(),
                    expose_lan: false,
                    label: "ssh".into(),
                },
            );
        }
        for p in entries {
            ports.push(QemuPortSpec {
                protocol: crate::model::norm_proto(&p.protocol),
                host_port: p.host_port,
                guest_port: p.guest_port,
                host_address: if p.expose_lan {
                    "0.0.0.0".into()
                } else {
                    "127.0.0.1".into()
                },
            });
        }
        Self {
            machine_id: meta.id.clone(),
            name: meta.name.clone(),
            arch: meta.arch.clone(),
            cpus: meta.cpus,
            memory_bytes: meta.memory_bytes,
            disk_path: meta.disk_path.clone(),
            seed_path: meta.seed_path.clone(),
            qmp_socket_path: dir.join("qmp.sock").to_string_lossy().into_owned(),
            console_log_path: dir.join("console.log").to_string_lossy().into_owned(),
            pid_file: dir.join("qemu.pid").to_string_lossy().into_owned(),
            ssh_port: meta.ssh_port,
            kvm: kvm_available(),
            isolate_network: meta.isolate_network || meta.isolated,
            ovmf_code_path: ovmf_code,
            ovmf_vars_path: ovmf_vars,
            mounts,
            ports,
            serial_ports: meta.serial_ports.clone(),
            usb_devices: meta
                .usb_devices
                .iter()
                .map(|d| (d.bus, d.address))
                .collect(),
            audio_enabled: meta.audio_enabled,
        }
    }
}

pub fn qemu_binary(arch: &str) -> Result<String, RpcError> {
    if let Ok(v) = std::env::var("PODSTACK_QEMU_BIN") {
        if !v.trim().is_empty() {
            return Ok(v.trim().to_string());
        }
    }
    match arch {
        "amd64" => Ok("qemu-system-x86_64".into()),
        "arm64" => Ok("qemu-system-aarch64".into()),
        other => Err(invalid_params(
            "Arquitetura inválida para a máquina.",
            format!("esperado amd64 ou arm64, recebido '{other}'"),
        )),
    }
}

pub fn qemu_img_bin() -> Result<String, RpcError> {
    resolve_binary("PODSTACK_QEMU_IMG_BIN", "qemu-img").ok_or_else(|| {
        unsupported(
            "O binário qemu-img não foi encontrado.",
            "qemu-img",
            "Instale o QEMU/KVM (qemu-kvm no Fedora ou qemu-utils no Debian/Ubuntu).",
        )
    })
}

pub fn kvm_available() -> bool {
    let p = Path::new("/dev/kvm");
    if !p.exists() {
        return false;
    }
    // access(2) verifica leitura/escrita para o uid atual sem abrir o device.
    unsafe { libc::access(c"/dev/kvm".as_ptr(), libc::R_OK | libc::W_OK) == 0 }
}

fn absolute_nonempty(path: &str, message: &str) -> Result<(), RpcError> {
    if path.is_empty() || !Path::new(path).is_absolute() {
        return Err(invalid_params(message, path));
    }
    Ok(())
}

pub fn qemu_arguments(spec: &QemuSpec) -> Result<Vec<String>, RpcError> {
    if spec.machine_id.is_empty() {
        return Err(invalid_params(
            "O identificador da máquina é obrigatório.",
            "",
        ));
    }
    if spec.name.is_empty() {
        return Err(invalid_params("O nome da máquina é obrigatório.", ""));
    }
    if spec.arch != "amd64" && spec.arch != "arm64" {
        return Err(invalid_params(
            "Arquitetura inválida para a máquina.",
            format!("esperado amd64 ou arm64, recebido '{}'", spec.arch),
        ));
    }
    if spec.cpus < 1 || spec.cpus > MAX_CPUS {
        return Err(invalid_params(
            format!("Número de CPUs fora do intervalo permitido (1..{MAX_CPUS})."),
            spec.cpus.to_string(),
        ));
    }
    if spec.memory_bytes < MIN_MEMORY_BYTES {
        return Err(invalid_params(
            "Memória insuficiente para a máquina (mínimo 1 GiB).",
            spec.memory_bytes.to_string(),
        ));
    }
    absolute_nonempty(&spec.disk_path, "O caminho do disco deve ser absoluto.")?;
    absolute_nonempty(&spec.seed_path, "O caminho do seed deve ser absoluto.")?;
    absolute_nonempty(
        &spec.qmp_socket_path,
        "O caminho do socket QMP deve ser absoluto.",
    )?;
    absolute_nonempty(
        &spec.console_log_path,
        "O caminho do console deve ser absoluto.",
    )?;
    absolute_nonempty(&spec.pid_file, "O caminho do pidfile deve ser absoluto.")?;
    if spec.ssh_port == 0 {
        return Err(invalid_params("A porta SSH deve ser maior que zero.", ""));
    }
    if spec.ports.is_empty() {
        return Err(invalid_params(
            "A machine precisa de ao menos uma porta encaminhada.",
            "",
        ));
    }
    let mut forwarded = std::collections::BTreeSet::new();
    for port in &spec.ports {
        let protocol = port.protocol.trim().to_ascii_lowercase();
        if protocol != "tcp" && protocol != "udp" {
            return Err(invalid_params(
                "Protocolo de porta inválido.",
                format!("{} (use tcp ou udp)", port.protocol),
            ));
        }
        if port.host_port < 1 {
            return Err(invalid_params(
                "Porta do host fora do intervalo 1..65535.",
                port.host_port.to_string(),
            ));
        }
        if port.guest_port < 1 {
            return Err(invalid_params(
                "Porta do guest fora do intervalo 1..65535.",
                port.guest_port.to_string(),
            ));
        }
        if port.host_address != "127.0.0.1" && port.host_address != "0.0.0.0" {
            return Err(invalid_params(
                "Endereço de bind inválido para a porta.",
                format!("{} (use 127.0.0.1 ou 0.0.0.0)", port.host_address),
            ));
        }
        if !forwarded.insert((protocol.clone(), port.host_port)) {
            return Err(invalid_params(
                "Porta do host duplicada no protocolo.",
                format!("{}/{}", port.host_port, protocol),
            ));
        }
    }
    let has_code = !spec.ovmf_code_path.is_empty();
    let has_vars = !spec.ovmf_vars_path.is_empty();
    if has_code != has_vars {
        return Err(invalid_params(
            "O firmware UEFI exige OVMF code e vars juntos.",
            "",
        ));
    }
    if has_code {
        absolute_nonempty(
            &spec.ovmf_code_path,
            "O caminho do OVMF code deve ser absoluto.",
        )?;
        absolute_nonempty(
            &spec.ovmf_vars_path,
            "O caminho do OVMF vars deve ser absoluto.",
        )?;
    }
    if spec.mounts.len() > MAX_MOUNTS {
        return Err(invalid_params(
            "Número de mounts acima do limite (8).",
            spec.mounts.len().to_string(),
        ));
    }
    let mut tags = std::collections::BTreeSet::new();
    for mount in &spec.mounts {
        if !crate::util::valid_mount_tag(&mount.tag) {
            return Err(invalid_params("Tag de mount inválida.", &mount.tag));
        }
        if !tags.insert(mount.tag.clone()) {
            return Err(invalid_params("Tag de mount duplicada.", &mount.tag));
        }
        if let Some(sock) = &mount.socket_path {
            absolute_nonempty(sock, "O socket do mount deve ser absoluto.")?;
        } else {
            absolute_nonempty(&mount.source, "O source do mount 9p deve ser absoluto.")?;
        }
    }

    let mut args: Vec<String> = Vec::new();
    let push = |args: &mut Vec<String>, s: &str| args.push(s.to_string());
    push(&mut args, "-M");
    push(&mut args, if spec.arch == "amd64" { "q35" } else { "virt" });
    push(&mut args, "-accel");
    push(&mut args, if spec.kvm { "kvm" } else { "tcg" });
    push(&mut args, "-cpu");
    push(&mut args, if spec.kvm { "host" } else { "max" });
    push(&mut args, "-smp");
    push(&mut args, &spec.cpus.to_string());
    push(&mut args, "-m");
    push(&mut args, &(spec.memory_bytes / (1024 * 1024)).to_string());
    push(&mut args, "-name");
    push(&mut args, &format!("podstack:{}", spec.machine_id));
    push(&mut args, "-uuid");
    push(&mut args, &spec.machine_id);

    push(&mut args, "-drive");
    push(
        &mut args,
        &format!(
            "file={},if=virtio,format=qcow2,cache=writeback,discard=unmap",
            spec.disk_path
        ),
    );
    push(&mut args, "-drive");
    push(
        &mut args,
        &format!("file={},format=raw,if=virtio,readonly=on", spec.seed_path),
    );

    let mut netdev = String::from("user,id=net0");
    for port in &spec.ports {
        netdev.push_str(&format!(
            ",hostfwd={}:{}:{}-:{}",
            port.protocol.trim().to_ascii_lowercase(),
            port.host_address,
            port.host_port,
            port.guest_port
        ));
    }
    if spec.isolate_network {
        netdev.push_str(",restrict=on");
    }
    push(&mut args, "-netdev");
    push(&mut args, &netdev);
    push(&mut args, "-device");
    push(&mut args, "virtio-net-pci,netdev=net0");

    for (index, mount) in spec.mounts.iter().enumerate() {
        if let Some(sock) = &mount.socket_path {
            let id = format!("vfs{index}");
            push(&mut args, "-chardev");
            push(&mut args, &format!("socket,id={id},path={sock}"));
            push(&mut args, "-device");
            push(
                &mut args,
                &format!("vhost-user-fs-pci,chardev={id},tag={}", mount.tag),
            );
        } else {
            let mut option = format!(
                "local,path={},mount_tag={},security_model=mapped-xattr",
                mount.source, mount.tag
            );
            if mount.read_only {
                option.push_str(",readonly=on");
            }
            push(&mut args, "-virtfs");
            push(&mut args, &option);
        }
    }

    push(&mut args, "-chardev");
    push(
        &mut args,
        &format!(
            "socket,id=qmp,path={},server=on,wait=off",
            spec.qmp_socket_path
        ),
    );
    push(&mut args, "-mon");
    push(&mut args, "chardev=qmp,mode=control");
    push(&mut args, "-monitor");
    push(&mut args, "none");
    push(&mut args, "-display");
    push(&mut args, "none");
    push(&mut args, "-serial");
    push(&mut args, &format!("file:{}", spec.console_log_path));
    for serial in &spec.serial_ports {
        push(&mut args, "-serial");
        push(&mut args, serial);
    }
    if !spec.usb_devices.is_empty() {
        push(&mut args, "-device");
        push(&mut args, "qemu-xhci,id=usbhost");
        for (bus, address) in &spec.usb_devices {
            push(&mut args, "-device");
            push(
                &mut args,
                &format!("usb-host,hostbus={bus},hostaddr={address}"),
            );
        }
    }
    if spec.audio_enabled {
        push(&mut args, "-audiodev");
        push(&mut args, "pipewire,id=audio0");
        push(&mut args, "-device");
        push(&mut args, "intel-hda");
        push(&mut args, "-device");
        push(&mut args, "hda-duplex,audiodev=audio0");
    }
    push(&mut args, "-daemonize");
    push(&mut args, "-pidfile");
    push(&mut args, &spec.pid_file);
    if has_code {
        push(&mut args, "-drive");
        push(
            &mut args,
            &format!(
                "if=pflash,format=raw,readonly=on,file={}",
                spec.ovmf_code_path
            ),
        );
        push(&mut args, "-drive");
        push(
            &mut args,
            &format!("if=pflash,format=raw,file={}", spec.ovmf_vars_path),
        );
    }
    Ok(args)
}

pub fn resolve_firmware(arch: &str, machine_dir: &Path) -> Result<(String, String), RpcError> {
    let env_code = std::env::var("PODSTACK_OVMF_CODE")
        .ok()
        .filter(|v| !v.trim().is_empty());
    let env_vars = std::env::var("PODSTACK_OVMF_VARS")
        .ok()
        .filter(|v| !v.trim().is_empty());
    if env_code.is_some() != env_vars.is_some() {
        return Err(invalid_params(
            "O firmware UEFI exige OVMF code e vars juntos.",
            "",
        ));
    }
    let (code, vars) = if let (Some(c), Some(v)) = (env_code, env_vars) {
        (c, v)
    } else if arch == "arm64" {
        (
            "/usr/share/AAVMF/AAVMF_CODE.fd".to_string(),
            "/usr/share/AAVMF/AAVMF_VARS.fd".to_string(),
        )
    } else if arch == "amd64" {
        let candidates = [
            (
                "/usr/share/edk2/ovmf/OVMF_CODE.fd",
                "/usr/share/edk2/ovmf/OVMF_VARS.fd",
            ),
            (
                "/usr/share/OVMF/OVMF_CODE_4M.fd",
                "/usr/share/OVMF/OVMF_VARS_4M.fd",
            ),
            (
                "/usr/share/OVMF/OVMF_CODE.fd",
                "/usr/share/OVMF/OVMF_VARS.fd",
            ),
        ];
        let mut chosen = (candidates[0].0.to_string(), candidates[0].1.to_string());
        for (c, v) in candidates {
            if Path::new(c).exists() && Path::new(v).exists() {
                chosen = (c.to_string(), v.to_string());
                break;
            }
        }
        chosen
    } else {
        return Err(invalid_params("Arquitetura inválida para firmware.", arch));
    };
    let code_path = Path::new(&code);
    if !code_path.is_file() {
        let remediation = if arch == "arm64" {
            "Instale edk2-aarch64 (Fedora) ou qemu-efi-aarch64 (Debian/Ubuntu)."
        } else {
            "Instale edk2-ovmf (Fedora) ou ovmf (Debian/Ubuntu)."
        };
        return Err(unsupported(
            "Firmware UEFI (OVMF) não encontrado.",
            &code,
            remediation,
        ));
    }
    let target = machine_dir.join("OVMF_VARS.fd");
    if !target.is_file() {
        let vars_path = Path::new(&vars);
        if !vars_path.is_file() {
            let remediation = if arch == "arm64" {
                "Instale edk2-aarch64 (Fedora) ou qemu-efi-aarch64 (Debian/Ubuntu)."
            } else {
                "Instale edk2-ovmf (Fedora) ou ovmf (Debian/Ubuntu)."
            };
            return Err(unsupported(
                "Template OVMF_VARS não encontrado.",
                &vars,
                remediation,
            ));
        }
        fs::copy(vars_path, &target)
            .map_err(|e| io_error("Não foi possível copiar o OVMF_VARS.", e.to_string()))?;
    }
    set_mode(&target, 0o600);
    Ok((code, target.to_string_lossy().into_owned()))
}

fn env_ms(name: &str, default: u64) -> Duration {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or_else(|| Duration::from_millis(default))
}

fn read_pid_file(path: &Path) -> Option<i64> {
    let bytes = fs::read(path).ok()?;
    if bytes.len() > 64 {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    let pid: i64 = text.trim().parse().ok()?;
    if pid > 0 {
        Some(pid)
    } else {
        None
    }
}

fn read_cmdline(pid: i64) -> Option<Vec<u8>> {
    let bytes = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    if bytes.is_empty() || bytes.len() > 1024 * 1024 {
        return None;
    }
    Some(bytes)
}

fn process_uid_matches(pid: i64) -> bool {
    let path = format!("/proc/{pid}");
    let Ok(cpath) = std::ffi::CString::new(path) else {
        return false;
    };
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::stat(cpath.as_ptr(), &mut st) == 0 };
    ok && st.st_uid == unsafe { libc::getuid() }
}

fn process_not_zombie(pid: i64) -> bool {
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let Some(close) = stat.rfind(')') else {
        return false;
    };
    let rest = &stat[close + 1..];
    let Some(state) = rest.split_whitespace().next() else {
        return false;
    };
    state != "Z" && state != "X"
}

fn process_machine_id(pid: i64) -> Option<String> {
    if pid <= 0 || !process_uid_matches(pid) || !process_not_zombie(pid) {
        return None;
    }
    let payload = read_cmdline(pid)?;
    let tokens: Vec<&[u8]> = payload.split(|b| *b == 0).collect();
    let mut ids: Vec<String> = Vec::new();
    // Só o valor de `-name` identifica a VM (`-name podstack:<id>` em
    // `qemu_arguments`); outros processos podem carregar `podstack:<nome>`
    // em argumentos próprios (ex.: o comentário `-C` do `ssh-keygen`).
    for pair in tokens.windows(2) {
        if pair[0] != b"-name" {
            continue;
        }
        let Ok(text) = std::str::from_utf8(pair[1]) else {
            continue;
        };
        for part in text.split(',') {
            if let Some(rest) = part.strip_prefix("podstack:") {
                let id = rest.trim();
                if crate::util::valid_machine_id(id) && !ids.iter().any(|x| x == id) {
                    ids.push(id.to_string());
                }
            }
        }
    }
    if ids.len() == 1 {
        Some(ids.remove(0))
    } else {
        None
    }
}

pub fn process_matches(pid: i64, machine_id: &str) -> bool {
    process_machine_id(pid).as_deref() == Some(machine_id)
}

pub fn scan_running_machines() -> BTreeMap<String, i64> {
    let mut result = BTreeMap::new();
    let self_pid = std::process::id() as i64;
    let Ok(entries) = fs::read_dir("/proc") else {
        return result;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Ok(pid) = name.parse::<i64>() else {
            continue;
        };
        if pid <= 0 || pid == self_pid {
            continue;
        }
        if let Some(id) = process_machine_id(pid) {
            result.entry(id).or_insert(pid);
        }
    }
    result
}

pub fn known_pid(spec: &QemuSpec) -> i64 {
    if let Some(pid) = read_pid_file(Path::new(&spec.pid_file)) {
        if process_matches(pid, &spec.machine_id) {
            return pid;
        }
    }
    scan_running_machines()
        .get(&spec.machine_id)
        .copied()
        .unwrap_or(0)
}

pub fn is_running(spec: &QemuSpec) -> bool {
    known_pid(spec) > 0
}

fn env_flag(name: &str) -> bool {
    std::env::var(name)
        .map(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

fn scope_command(unit: &str, program: &str, args: &[String]) -> Option<Command> {
    let disabled = env_flag("PODSTACK_DISABLE_SCOPE");
    let explicit = env_flag("PODSTACK_USE_SCOPE")
        || std::env::var("PODSTACK_SYSTEMD_RUN_BINARY")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);
    if disabled || !explicit {
        return None;
    }
    let runner = resolve_binary("PODSTACK_SYSTEMD_RUN_BINARY", "systemd-run")?;
    let sanitized: String = unit
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '.' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let mut cmd = Command::new(runner);
    cmd.args([
        "--user",
        "--scope",
        "--collect",
        "--quiet",
        &format!("--unit={sanitized}"),
        "--",
        program,
    ]);
    cmd.args(args);
    Some(cmd)
}

fn spawn_detached(
    unit: &str,
    program: &str,
    args: &[String],
    err_log: &Path,
) -> Result<Child, RpcError> {
    let err_file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(err_log)
        .ok();
    let build = |mut cmd: Command| {
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(match &err_file {
                Some(f) => match f.try_clone() {
                    Ok(clone) => Stdio::from(clone),
                    Err(_) => Stdio::null(),
                },
                None => Stdio::null(),
            });
        cmd
    };
    if let Some(cmd) = scope_command(unit, program, args) {
        match build(cmd).spawn() {
            Ok(child) => return Ok(child),
            Err(_) => { /* fallback para spawn direto */ }
        }
    }
    let mut cmd = Command::new(program);
    cmd.args(args);
    build(cmd).spawn().map_err(|e| {
        io_error(
            "Não foi possível iniciar o QEMU.",
            format!("{program}: {e}"),
        )
    })
}

fn wait_for_pid(spec: &QemuSpec, wait: Duration) -> Result<i64, RpcError> {
    let deadline = Instant::now() + wait;
    let mut detail = format!("pidfile ausente: {}", spec.pid_file);
    loop {
        if let Some(pid) = read_pid_file(Path::new(&spec.pid_file)) {
            if process_matches(pid, &spec.machine_id) {
                return Ok(pid);
            }
            detail = format!("PID {pid} não corresponde a podstack:{}", spec.machine_id);
        }
        if Instant::now() >= deadline {
            return Err(timeout(
                "O QEMU não publicou um pidfile válido a tempo.",
                detail,
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn wait_for_qmp(spec: &QemuSpec, wait: Duration) -> Result<(), RpcError> {
    let deadline = Instant::now() + wait;
    let mut last = format!("socket QMP não apareceu: {}", spec.qmp_socket_path);
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .unwrap_or_default();
        if remaining.is_zero() {
            return Err(timeout(
                "O QMP não respondeu dentro do tempo esperado.",
                last,
            ));
        }
        let per_try = remaining.min(Duration::from_millis(500));
        match QmpClient::connect(Path::new(&spec.qmp_socket_path), per_try) {
            Ok(mut client) => match client.query_status() {
                Ok(status) if !status.is_empty() => return Ok(()),
                Ok(_) => last = "query-status retornou vazio".into(),
                Err(e) => last = e.message,
            },
            Err(e) => last = e.message,
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub fn start(spec: &QemuSpec) -> Result<(), RpcError> {
    if is_running(spec) {
        return Err(conflict("A machine já está em execução.", &spec.machine_id));
    }
    let binary_name = qemu_binary(&spec.arch)?;
    let executable = if Path::new(&binary_name).is_absolute() {
        if is_executable(Path::new(&binary_name)) {
            binary_name.clone()
        } else {
            String::new()
        }
    } else {
        resolve_binary("PODSTACK_QEMU_BIN", &binary_name).unwrap_or_default()
    };
    if executable.is_empty() {
        return Err(unsupported(
            format!("O binário {binary_name} não foi encontrado."),
            &binary_name,
            "Instale o QEMU/KVM (qemu-kvm no Fedora ou qemu-system-x86 no Debian/Ubuntu).",
        ));
    }
    let args = qemu_arguments(spec)?;
    let _ = fs::remove_file(&spec.pid_file);
    let _ = fs::remove_file(&spec.qmp_socket_path);
    let err_log = PathBuf::from(format!("{}.stderr.log", spec.pid_file));
    let unit = format!("podstack-machine-{}.scope", spec.machine_id);
    let mut child = spawn_detached(&unit, &executable, &args, &err_log)?;

    // O QEMU com -daemonize encerra o processo pai rapidamente; aguarda um pouco
    // para detectar falhas imediatas de linha de comando/execução.
    let wait_started = Instant::now();
    let mut exit_status = None;
    while wait_started.elapsed() < Duration::from_secs(2) {
        match child.try_wait() {
            Ok(Some(status)) => {
                exit_status = Some(status);
                break;
            }
            Ok(None) => {
                if Path::new(&spec.pid_file).exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break,
        }
    }
    if let Some(status) = exit_status {
        if !status.success() {
            let detail = fs::read_to_string(&err_log).unwrap_or_default();
            let detail = detail.trim();
            let detail = if detail.len() > 4096 {
                &detail[..4096]
            } else {
                detail
            };
            let _ = fs::remove_file(&err_log);
            return Err(io_error(
                "Não foi possível iniciar o QEMU.",
                if detail.is_empty() {
                    format!("{executable} encerrou com {status}")
                } else {
                    detail.to_string()
                },
            ));
        }
    }

    let pid_timeout = env_ms("PODSTACK_MACHINE_START_TIMEOUT_MS", 5000);
    let pid = match wait_for_pid(spec, pid_timeout) {
        Ok(pid) => pid,
        Err(err) => {
            let detail = fs::read_to_string(&err_log).unwrap_or_default();
            let _ = fs::remove_file(&err_log);
            let error = if detail.trim().is_empty() {
                err
            } else {
                timeout(
                    "O QEMU não publicou um pidfile válido a tempo.",
                    detail.trim().to_string(),
                )
            };
            return Err(error);
        }
    };
    if let Err(err) = wait_for_qmp(spec, pid_timeout) {
        if process_matches(pid, &spec.machine_id) {
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGTERM);
            }
            let _ = wait_for_exit(pid, &spec.machine_id, Duration::from_millis(1000));
            if process_matches(pid, &spec.machine_id) {
                unsafe {
                    libc::kill(pid as libc::pid_t, libc::SIGKILL);
                }
            }
        }
        let _ = fs::remove_file(&err_log);
        return Err(err);
    }
    let _ = fs::remove_file(&err_log);
    // Reap the QEMU parent (with -daemonize ele encerra logo) sem deixar zumbi.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn wait_for_exit(pid: i64, machine_id: &str, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if !process_matches(pid, machine_id) {
            return true;
        }
        if Instant::now() >= deadline {
            return !process_matches(pid, machine_id);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn terminate_process(pid: i64, machine_id: &str, term: Duration, kill: Duration) -> bool {
    if !process_matches(pid, machine_id) {
        return true;
    }
    unsafe {
        libc::kill(pid as libc::pid_t, libc::SIGTERM);
    }
    if wait_for_exit(pid, machine_id, term) {
        return true;
    }
    if process_matches(pid, machine_id) {
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGKILL);
        }
    }
    wait_for_exit(pid, machine_id, kill)
}

pub fn stop(spec: &QemuSpec, force: bool) -> Result<(), RpcError> {
    let pid = known_pid(spec);
    if pid <= 0 {
        let _ = fs::remove_file(&spec.pid_file);
        return Ok(());
    }
    let powerdown_timeout = env_ms("PODSTACK_MACHINE_POWERDOWN_TIMEOUT_MS", 60_000);
    let quit_timeout = env_ms("PODSTACK_MACHINE_QUIT_TIMEOUT_MS", 5_000);
    let term_timeout = env_ms("PODSTACK_MACHINE_TERM_TIMEOUT_MS", 2_000);
    let kill_timeout = env_ms("PODSTACK_MACHINE_KILL_TIMEOUT_MS", 2_000);

    if !force {
        if let Ok(mut client) =
            QmpClient::connect(Path::new(&spec.qmp_socket_path), Duration::from_millis(500))
        {
            let _ = client.system_powerdown();
        }
        if wait_for_exit(pid, &spec.machine_id, powerdown_timeout) {
            let _ = fs::remove_file(&spec.pid_file);
            let _ = fs::remove_file(&spec.qmp_socket_path);
            return Ok(());
        }
    }
    if let Ok(mut client) =
        QmpClient::connect(Path::new(&spec.qmp_socket_path), Duration::from_millis(500))
    {
        let _ = client.quit();
    }
    if wait_for_exit(pid, &spec.machine_id, quit_timeout) {
        let _ = fs::remove_file(&spec.pid_file);
        let _ = fs::remove_file(&spec.qmp_socket_path);
        return Ok(());
    }
    if !process_matches(pid, &spec.machine_id) {
        let _ = fs::remove_file(&spec.pid_file);
        let _ = fs::remove_file(&spec.qmp_socket_path);
        return Ok(());
    }
    if terminate_process(pid, &spec.machine_id, term_timeout, kill_timeout) {
        let _ = fs::remove_file(&spec.pid_file);
        let _ = fs::remove_file(&spec.qmp_socket_path);
        return Ok(());
    }
    Err(io_error(
        "Não foi possível encerrar o processo do QEMU.",
        format!("pid {pid}"),
    ))
}

pub fn status(spec: &QemuSpec) -> Result<String, RpcError> {
    if known_pid(spec) <= 0 {
        return Err(crate::error::not_found(
            "A machine não está em execução.",
            &spec.machine_id,
        ));
    }
    let mut client = QmpClient::connect(Path::new(&spec.qmp_socket_path), Duration::from_secs(1))?;
    client.query_status()
}

pub fn terminate_orphan(machine_id: &str, pid: i64) -> Result<(), RpcError> {
    if machine_id.is_empty() || pid <= 0 {
        return Ok(());
    }
    if terminate_process(
        pid,
        machine_id,
        Duration::from_secs(1),
        Duration::from_secs(1),
    ) {
        Ok(())
    } else {
        Err(io_error(
            "Não foi possível encerrar o processo órfão.",
            format!("pid {pid}"),
        ))
    }
}

pub fn pid(spec: &QemuSpec) -> Option<i64> {
    let p = known_pid(spec);
    if p > 0 {
        Some(p)
    } else {
        None
    }
}

// --- qemu-img ---------------------------------------------------------------

pub struct ProcessOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

fn run_command_cancellable(
    program: &str,
    args: &[String],
    wait: Duration,
    cancelled: Option<&AtomicBool>,
) -> Result<ProcessOutput, RpcError> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            io_error(
                "Não foi possível executar o processo.",
                format!("{program}: {e}"),
            )
        })?;
    let start = Instant::now();
    let status = loop {
        if let Some(c) = cancelled {
            if c.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(crate::error::cancelled("Operação cancelada."));
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() > wait {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(timeout("O processo excedeu o tempo limite.", program));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(io_error("Falha ao aguardar processo.", e.to_string()));
            }
        }
    };
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_end(&mut stdout);
    }
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_end(&mut stderr);
    }
    if !status.success() {
        let detail = String::from_utf8_lossy(&stderr).trim().to_string();
        let detail = if detail.len() > 4096 {
            detail[..4096].to_string()
        } else {
            detail
        };
        return Err(io_error(
            "O comando qemu-img falhou.",
            if detail.is_empty() {
                format!("{program} {status}")
            } else {
                detail
            },
        ));
    }
    Ok(ProcessOutput { stdout, stderr })
}

pub fn create_disk(disk: &Path, backing: &Path, bytes: i64) -> Result<(), RpcError> {
    let binary = qemu_img_bin()?;
    let args = vec![
        "create".to_string(),
        "-f".into(),
        "qcow2".into(),
        "-F".into(),
        "qcow2".into(),
        "-b".into(),
        backing.to_string_lossy().into_owned(),
        disk.to_string_lossy().into_owned(),
        bytes.to_string(),
    ];
    run_command_cancellable(&binary, &args, Duration::from_secs(60), None)?;
    if !disk.is_file() {
        return Err(io_error(
            "O disco qcow2 não foi criado.",
            disk.to_string_lossy(),
        ));
    }
    set_mode(disk, 0o600);
    Ok(())
}

pub fn flatten_disk(
    disk: &Path,
    target: &Path,
    cancelled: Option<&AtomicBool>,
    operation: &str,
) -> Result<(), RpcError> {
    let binary = qemu_img_bin()?;
    let args = vec![
        "convert".to_string(),
        "-O".into(),
        "qcow2".into(),
        disk.to_string_lossy().into_owned(),
        target.to_string_lossy().into_owned(),
    ];
    let result = run_command_cancellable(&binary, &args, Duration::from_secs(30 * 60), cancelled);
    if let Err(err) = result {
        let _ = fs::remove_file(target);
        if err.code == podstack_protocol::codes::PODSTACK_CANCELLED {
            return Err(crate::error::cancelled(format!("{operation} cancelada.")));
        }
        return Err(err);
    }
    if !target.is_file() {
        return Err(io_error(
            "O disco convertido não foi gerado.",
            target.to_string_lossy(),
        ));
    }
    set_mode(target, 0o600);
    Ok(())
}

pub fn resize_disk(disk: &Path, bytes: i64) -> Result<(), RpcError> {
    if bytes <= 0 {
        return Err(invalid_params(
            "Destino de resize inválido.",
            disk.to_string_lossy(),
        ));
    }
    let binary = qemu_img_bin()?;
    let args = vec![
        "resize".to_string(),
        disk.to_string_lossy().into_owned(),
        bytes.to_string(),
    ];
    run_command_cancellable(&binary, &args, Duration::from_secs(60), None)?;
    Ok(())
}

pub fn qemu_img(args: &[&str], timeout_ms: u64) -> Result<Vec<u8>, RpcError> {
    let binary = qemu_img_bin()?;
    let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let out = run_command_cancellable(&binary, &owned, Duration::from_millis(timeout_ms), None)?;
    let _ = out.stderr;
    Ok(out.stdout)
}

/// Grava bytes em arquivo 0600 de forma atômica (usado em testes/sidecars).
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(bytes)?;
    f.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_spec() -> QemuSpec {
        QemuSpec {
            machine_id: "0190b1c2-0000-7000-8000-000000000001".into(),
            name: "dev".into(),
            arch: "amd64".into(),
            cpus: 2,
            memory_bytes: 4 * 1024 * 1024 * 1024,
            disk_path: "/tmp/m/disk.qcow2".into(),
            seed_path: "/tmp/m/seed.iso".into(),
            qmp_socket_path: "/tmp/m/qmp.sock".into(),
            console_log_path: "/tmp/m/console.log".into(),
            pid_file: "/tmp/m/qemu.pid".into(),
            ssh_port: 32222,
            kvm: false,
            isolate_network: false,
            ovmf_code_path: "/usr/share/OVMF/OVMF_CODE.fd".into(),
            ovmf_vars_path: "/tmp/m/OVMF_VARS.fd".into(),
            mounts: vec![
                QemuMountSpec {
                    tag: "host0".into(),
                    source: "/tmp/share".into(),
                    socket_path: Some("/tmp/m/virtiofs-host0.sock".into()),
                    read_only: true,
                },
                QemuMountSpec {
                    tag: "host1".into(),
                    source: "/tmp/share2".into(),
                    socket_path: None,
                    read_only: false,
                },
            ],
            ports: vec![
                QemuPortSpec {
                    protocol: "tcp".into(),
                    host_port: 32222,
                    guest_port: 22,
                    host_address: "127.0.0.1".into(),
                },
                QemuPortSpec {
                    protocol: "udp".into(),
                    host_port: 5353,
                    guest_port: 53,
                    host_address: "0.0.0.0".into(),
                },
            ],
            serial_ports: vec!["/dev/ttyUSB0".into()],
            usb_devices: vec![(1, 2)],
            audio_enabled: true,
        }
    }

    #[test]
    fn arguments_include_expected_devices_and_network() {
        let spec = sample_spec();
        let args = qemu_arguments(&spec).unwrap();
        let joined = args.join(" ");
        assert!(args.contains(&"-accel".to_string()));
        assert!(joined.contains("-accel tcg"));
        assert!(joined.contains("-smp 2"));
        assert!(joined.contains("-name podstack:0190b1c2-0000-7000-8000-000000000001"));
        assert!(joined.contains("hostfwd=tcp:127.0.0.1:32222-:22"));
        assert!(joined.contains("hostfwd=udp:0.0.0.0:5353-:53"));
        assert!(joined.contains("vhost-user-fs-pci,chardev=vfs0,tag=host0"));
        assert!(joined.contains(
            "-virtfs local,path=/tmp/share2,mount_tag=host1,security_model=mapped-xattr"
        ));
        assert!(joined.contains("-serial file:/tmp/m/console.log"));
        assert!(joined.contains("-serial /dev/ttyUSB0"));
        assert!(joined.contains("usb-host,hostbus=1,hostaddr=2"));
        assert!(joined.contains("hda-duplex,audiodev=audio0"));
        assert!(joined.contains("-daemonize"));
        assert!(joined.contains("-pidfile /tmp/m/qemu.pid"));
    }

    #[test]
    fn arguments_reject_isolated_invalid_and_duplicate_ports() {
        let mut spec = sample_spec();
        spec.ports.push(QemuPortSpec {
            protocol: "tcp".into(),
            host_port: 32222,
            guest_port: 23,
            host_address: "127.0.0.1".into(),
        });
        assert_eq!(
            qemu_arguments(&spec).unwrap_err().code,
            podstack_protocol::codes::JSONRPC_INVALID_PARAMS
        );
        let mut spec = sample_spec();
        spec.isolate_network = true;
        let args = qemu_arguments(&spec).unwrap();
        assert!(args.join(" ").contains("restrict=on"));
    }
}
