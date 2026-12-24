// SPDX-License-Identifier: GPL-3.0-or-later
//! Ciclo de vida de processos `virtiofsd` por mount, com socket 0700/0600,
//! limpeza de órfãos e rollback; fallback para 9p quando o binário falta.

use crate::error::{invalid_params, io_error, timeout, unsupported};
use crate::model::{MachineMeta, MachineMount};
use crate::qemu::QemuMountSpec;
use crate::util::{ensure_private_dir, resolve_binary_aliases, set_mode, valid_mount_tag};
use podstack_protocol::RpcError;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub fn resolve_virtiofsd() -> Option<String> {
    resolve_binary_aliases(
        "PODSTACK_VIRTIOFSD_BIN",
        "PODSTACK_VIRTIOFSD_BINARY",
        "virtiofsd",
    )
    .or_else(|| {
        let fallback = "/usr/libexec/virtiofsd";
        if fs::metadata(fallback)
            .map(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
            .unwrap_or(false)
        {
            Some(fallback.to_string())
        } else {
            None
        }
    })
}

fn process_exists(pid: i64) -> bool {
    if pid <= 0 {
        return false;
    }
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let Some(close) = stat.rfind(')') else {
        return false;
    };
    let Some(state) = stat[close + 1..].split_whitespace().next() else {
        return false;
    };
    if state == "Z" || state == "X" {
        return false;
    }
    // Confirma mesmo uid.
    let path = format!("/proc/{pid}");
    let Ok(cpath) = std::ffi::CString::new(path) else {
        return false;
    };
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    unsafe { libc::stat(cpath.as_ptr(), &mut st) == 0 && st.st_uid == libc::getuid() }
}

fn process_matches_socket(pid: i64, socket_path: &str) -> bool {
    if !process_exists(pid) {
        return false;
    }
    let Ok(cmdline) = fs::read(format!("/proc/{pid}/cmdline")) else {
        return false;
    };
    if cmdline.is_empty() || cmdline.len() > 64 * 1024 {
        return false;
    }
    cmdline
        .split(|b| *b == 0)
        .any(|arg| arg == socket_path.as_bytes())
}

fn wait_for_socket(pid: i64, socket_path: &Path, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    loop {
        if socket_path.exists() && process_matches_socket(pid, &socket_path.to_string_lossy()) {
            return true;
        }
        if !process_exists(pid) {
            return false;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_for_exit(pid: i64, socket_path: &str, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    loop {
        if !process_matches_socket(pid, socket_path) {
            return true;
        }
        if Instant::now() >= deadline {
            return !process_matches_socket(pid, socket_path);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn terminate_socket_process(pid: i64, socket_path: &str) {
    if !process_matches_socket(pid, socket_path) {
        return;
    }
    unsafe {
        libc::kill(pid as libc::pid_t, libc::SIGTERM);
    }
    if !wait_for_exit(pid, socket_path, Duration::from_millis(2000)) {
        if process_matches_socket(pid, socket_path) {
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGKILL);
            }
        }
        let _ = wait_for_exit(pid, socket_path, Duration::from_millis(2000));
    }
}

pub fn socket_path_for(machine_dir: &Path, tag: &str) -> Result<PathBuf, RpcError> {
    if !valid_mount_tag(tag) {
        return Err(invalid_params("Tag de mount inválida.", tag));
    }
    let path = machine_dir.join(format!("virtiofs-{tag}.sock"));
    let text = path.to_string_lossy();
    if text.len() >= 108 {
        return Err(invalid_params(
            "O caminho do socket do virtiofsd é longo demais.",
            text,
        ));
    }
    Ok(path)
}

fn pid_path_for(socket: &Path) -> PathBuf {
    PathBuf::from(format!("{}.pid", socket.to_string_lossy()))
}

fn split_mount_error(mount: &MachineMount, mut err: RpcError) -> RpcError {
    let detail = format!(
        "mount {} ({}): {}",
        mount.tag,
        mount.source,
        err.data
            .as_ref()
            .and_then(|d| d.get("detail"))
            .and_then(|d| d.as_str())
            .unwrap_or("")
    );
    err.data = Some(serde_json::json!({ "detail": detail }));
    err
}

fn start_one(binary: &str, mount: &MachineMount, socket_path: &Path) -> Result<(), RpcError> {
    if !valid_mount_tag(&mount.tag) {
        return Err(invalid_params("Tag de mount inválida.", &mount.tag));
    }
    let source = Path::new(&mount.source);
    if !source.is_absolute() || !source.is_dir() {
        return Err(invalid_params(
            "O diretório compartilhado do mount não existe.",
            &mount.source,
        ));
    }
    let canonical = fs::canonicalize(source).map_err(|e| {
        invalid_params(
            "Não foi possível resolver o diretório compartilhado do mount.",
            format!("{}: {e}", mount.source),
        )
    })?;
    if let Some(parent) = socket_path.parent() {
        if !parent.is_dir() {
            return Err(io_error(
                "O diretório do socket do virtiofsd não existe.",
                parent.to_string_lossy(),
            ));
        }
    }
    if socket_path.exists() {
        let meta = socket_path.symlink_metadata().map_err(|e| {
            io_error(
                "Não foi possível inspecionar o socket do virtiofsd.",
                e.to_string(),
            )
        })?;
        if meta.is_dir() {
            return Err(io_error(
                "O caminho do socket é um diretório.",
                socket_path.to_string_lossy(),
            ));
        }
        let _ = fs::remove_file(socket_path);
    }
    let euid = unsafe { libc::geteuid() };
    let sandbox = if euid == 0 { "chroot" } else { "namespace" };
    let mut args: Vec<String> = vec![
        "--shared-dir".into(),
        canonical.to_string_lossy().into_owned(),
        "--socket-path".into(),
        socket_path.to_string_lossy().into_owned(),
        "--tag".into(),
        mount.tag.clone(),
        "--cache=auto".into(),
        format!("--sandbox={sandbox}"),
        "--xattr".into(),
    ];
    if mount.read_only {
        args.push("--readonly".into());
    }
    let mut child = Command::new(binary)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            unsupported(
                "Não foi possível iniciar o virtiofsd.",
                format!("{binary}: {e}"),
                "Verifique a instalação do virtiofsd e o diretório compartilhado.",
            )
        })?;
    let pid = child.id() as i64;
    // Reap assíncrono para não deixar zumbis no daemon.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    let wait = std::env::var("PODSTACK_VIRTIOFSD_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or_else(|| Duration::from_secs(5));
    if !wait_for_socket(pid, socket_path, wait) {
        let alive = process_exists(pid);
        terminate_socket_process(pid, &socket_path.to_string_lossy());
        let _ = fs::remove_file(socket_path);
        return Err(if alive {
            timeout(
                "O virtiofsd não criou o socket a tempo.",
                format!("pid {pid}, socket {}", socket_path.display()),
            )
        } else {
            io_error(
                "O virtiofsd encerrou antes de criar o socket.",
                format!("pid {pid}, socket {}", socket_path.display()),
            )
        });
    }
    set_mode(socket_path, 0o600);
    let pid_text = format!("{pid}\n");
    let _ = crate::util::atomic_write(&pid_path_for(socket_path), pid_text.as_bytes(), 0o600);
    Ok(())
}

/// Encerra todos os virtiofsd gerenciados no diretório da machine.
pub fn stop_machine_virtiofs(machine_dir: &Path) -> Result<(), RpcError> {
    let Ok(entries) = fs::read_dir(machine_dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !name.starts_with("virtiofs-") || !name.ends_with(".sock") {
            continue;
        }
        let socket_str = path.to_string_lossy().into_owned();
        let pid_file = pid_path_for(&path);
        if let Ok(text) = fs::read_to_string(&pid_file) {
            if let Ok(pid) = text.trim().parse::<i64>() {
                terminate_socket_process(pid, &socket_str);
            }
        }
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(&pid_file);
    }
    Ok(())
}

/// Limpa sockets/processos órfãos em todos os diretórios de machines.
pub fn cleanup_orphans(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let _ = stop_machine_virtiofs(&path);
        }
    }
}

/// Inicia um virtiofsd por mount e devolve as especificações para o QEMU.
/// Sem o binário `virtiofsd`, usa fallback 9p (`socket_path: None`).
pub fn start_mounts(
    meta: &MachineMeta,
    machine_dir: &Path,
) -> Result<Vec<QemuMountSpec>, RpcError> {
    let _ = stop_machine_virtiofs(machine_dir);
    if meta.mounts.is_empty() {
        return Ok(Vec::new());
    }
    let Some(binary) = resolve_virtiofsd() else {
        // Fallback 9p: o QEMU recebe `-virtfs local,...`.
        return Ok(meta
            .mounts
            .iter()
            .map(|mount| QemuMountSpec {
                tag: mount.tag.clone(),
                source: mount.source.clone(),
                socket_path: None,
                read_only: mount.read_only,
            })
            .collect());
    };
    ensure_private_dir(machine_dir).map_err(|e| {
        io_error(
            "Não foi possível preparar o diretório da machine.",
            e.to_string(),
        )
    })?;
    let mut specs = Vec::new();
    for mount in &meta.mounts {
        let socket = match socket_path_for(machine_dir, &mount.tag) {
            Ok(s) => s,
            Err(err) => {
                let _ = stop_machine_virtiofs(machine_dir);
                return Err(split_mount_error(mount, err));
            }
        };
        if let Err(err) = start_one(&binary, mount, &socket) {
            let _ = stop_machine_virtiofs(machine_dir);
            return Err(split_mount_error(mount, err));
        }
        specs.push(QemuMountSpec {
            tag: mount.tag.clone(),
            source: mount.source.clone(),
            socket_path: Some(socket.to_string_lossy().into_owned()),
            read_only: mount.read_only,
        });
    }
    Ok(specs)
}

pub fn fallback_9p_specs(machine_dir: &Path, _meta: &MachineMeta) -> Vec<QemuMountSpec> {
    let _ = machine_dir;
    Vec::new()
}
