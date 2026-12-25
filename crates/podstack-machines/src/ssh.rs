// SPDX-License-Identifier: GPL-3.0-or-later
//! SSH: chave ed25519, bloco gerenciado em `~/.ssh/config`, arquivos, exec
//! one-shot e métricas do guest.

use crate::error::{conflict, internal, invalid_params, io_error, timeout, unsupported};
use crate::model::MachineMeta;
use crate::util::{
    atomic_write, ensure_private_dir, has_control_chars, set_mode, valid_machine_name,
    valid_ssh_user,
};
use podstack_protocol::RpcError;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct SshInfo {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub identity_file: String,
    pub forward_agent: bool,
}

impl SshInfo {
    pub fn to_json(&self) -> Value {
        json!({
            "host": self.host,
            "port": self.port,
            "user": self.user,
            "identityFile": self.identity_file,
            "forwardAgent": self.forward_agent,
        })
    }
}

use crate::util::resolve_binary_aliases;
pub fn ssh_binary() -> Option<String> {
    resolve_binary_aliases("PODSTACK_SSH_BIN", "PODSTACK_SSH_BINARY", "ssh")
}

pub fn scp_binary() -> Option<String> {
    resolve_binary_aliases("PODSTACK_SCP_BIN", "PODSTACK_SCP_BINARY", "scp")
}

pub fn ssh_keygen_binary() -> Option<String> {
    resolve_binary_aliases(
        "PODSTACK_SSH_KEYGEN_BIN",
        "PODSTACK_SSH_KEYGEN_BINARY",
        "ssh-keygen",
    )
}

pub fn ensure_ssh_key(dir: &Path, name: &str) -> Result<(String, String), RpcError> {
    let private = dir.join("id_ed25519");
    let public = dir.join("id_ed25519.pub");
    let private_str = private.to_string_lossy().into_owned();
    let public_str = public.to_string_lossy().into_owned();
    if private.symlink_metadata().is_ok() {
        let lm = private
            .symlink_metadata()
            .map_err(|e| io_error("Não foi possível inspecionar a chave SSH.", e.to_string()))?;
        if lm.file_type().is_symlink() || !lm.is_file() {
            return Err(io_error(
                "A chave SSH da machine não é um arquivo regular.",
                private_str,
            ));
        }
        let pub_meta = public.symlink_metadata().map_err(|_| {
            io_error(
                "O par de chaves SSH da machine está incompleto.",
                &private_str,
            )
        })?;
        if pub_meta.file_type().is_symlink() || !pub_meta.is_file() {
            return Err(io_error(
                "A chave pública SSH da machine não é um arquivo regular.",
                public_str,
            ));
        }
        set_mode(&private, 0o600);
        set_mode(&public, 0o644);
        let pub_content = fs::read_to_string(&public)
            .map_err(|e| io_error("Não foi possível ler a chave pública SSH.", e.to_string()))?;
        return Ok((private_str, pub_content.trim().to_string()));
    }
    if public.exists() {
        return Err(io_error(
            "A chave pública SSH existe sem a chave privada.",
            public_str,
        ));
    }
    let binary = ssh_keygen_binary().ok_or_else(|| {
        unsupported(
            "O binário ssh-keygen não foi encontrado.",
            "ssh-keygen",
            "Instale o OpenSSH client (openssh-clients no Fedora ou openssh-client no Debian/Ubuntu).",
        )
    })?;
    let args = vec![
        "-q".to_string(),
        "-t".into(),
        "ed25519".into(),
        "-N".into(),
        String::new(),
        "-C".into(),
        format!("podstack:{name}"),
        "-f".into(),
        private_str.clone(),
    ];
    let output = Command::new(&binary)
        .args(&args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| io_error("Não foi possível executar o ssh-keygen.", e.to_string()))?;
    if !output.status.success() {
        return Err(io_error(
            "O ssh-keygen falhou ao gerar a chave SSH.",
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    if !private.is_file() || !public.is_file() {
        return Err(io_error(
            "O ssh-keygen não gerou o par de chaves.",
            &private_str,
        ));
    }
    set_mode(&private, 0o600);
    set_mode(&public, 0o644);
    let pub_content = fs::read_to_string(&public)
        .map_err(|e| io_error("Não foi possível ler a chave pública SSH.", e.to_string()))?;
    Ok((private_str, pub_content.trim().to_string()))
}

pub struct SshConfig {
    path: PathBuf,
}

impl SshConfig {
    pub fn from_env() -> Self {
        let mut path = std::env::var("PODSTACK_SSH_CONFIG")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from);
        if path.is_none() {
            let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
            path = Some(PathBuf::from(home).join(".ssh").join("config"));
        }
        Self {
            path: path.unwrap_or_else(|| PathBuf::from(".ssh/config")),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read_existing(&self) -> Result<String, RpcError> {
        let meta = match self.path.symlink_metadata() {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
            Err(e) => {
                return Err(io_error(
                    "Não foi possível inspecionar o ssh config.",
                    e.to_string(),
                ))
            }
        };
        if meta.is_dir() {
            return Err(io_error(
                "O caminho do ssh config é um diretório.",
                self.path.to_string_lossy(),
            ));
        }
        fs::read_to_string(&self.path)
            .map_err(|e| io_error("Não foi possível ler o ssh config.", e.to_string()))
    }

    fn write_content(&self, content: &str) -> Result<(), RpcError> {
        if let Some(parent) = self.path.parent() {
            ensure_private_dir(parent).map_err(|e| {
                io_error("Não foi possível criar o diretório ~/.ssh.", e.to_string())
            })?;
        }
        atomic_write(&self.path, content.as_bytes(), 0o600)
            .map_err(|e| io_error("Não foi possível gravar o ssh config.", e.to_string()))
    }

    pub fn sync(&self, machine: &MachineMeta, forward_agent: bool) -> Result<(), RpcError> {
        if !valid_machine_name(&machine.name) {
            return Err(invalid_params(
                "Nome inválido para o ssh config.",
                &machine.name,
            ));
        }
        if machine.ssh_port == 0 {
            return Err(invalid_params(
                "Porta SSH inválida.",
                machine.ssh_port.to_string(),
            ));
        }
        if !valid_ssh_user(&machine.ssh_user) {
            return Err(invalid_params("Usuário SSH inválido.", &machine.ssh_user));
        }
        if machine.ssh_key_path.is_empty() || has_control_chars(&machine.ssh_key_path) {
            return Err(invalid_params(
                "Caminho da chave SSH inválido.",
                &machine.ssh_key_path,
            ));
        }
        if machine.ssh_key_path.chars().any(|c| c.is_whitespace()) {
            return Err(invalid_params(
                "Caminho da chave SSH contém espaços.",
                &machine.ssh_key_path,
            ));
        }
        let content = self.read_existing()?;
        let block = block_for(machine, forward_agent || machine.forward_ssh_agent);
        let found = find_block(&content, &machine.name)?;
        let next = if let Some((start, end)) = found {
            if content[start..end] == block {
                if let Some(parent) = self.path.parent() {
                    ensure_private_dir(parent).map_err(|e| {
                        io_error("Não foi possível restringir ~/.ssh a 0700.", e.to_string())
                    })?;
                }
                set_mode(&self.path, 0o600);
                return Ok(());
            }
            let mut next = String::new();
            next.push_str(&content[..start]);
            next.push_str(&block);
            next.push_str(&content[end..]);
            next
        } else {
            let mut next = content;
            if !next.is_empty() && !next.ends_with('\n') {
                next.push('\n');
            }
            next.push_str(&block);
            next
        };
        self.write_content(&next)
    }

    pub fn remove(&self, name: &str) -> Result<(), RpcError> {
        if !valid_machine_name(name) {
            return Err(invalid_params("Nome inválido para o ssh config.", name));
        }
        if !self.path.exists() {
            return Ok(());
        }
        let content = self.read_existing()?;
        if let Some((start, end)) = find_block(&content, name)? {
            let mut next = String::new();
            next.push_str(&content[..start]);
            next.push_str(&content[end..]);
            self.write_content(&next)?;
        }
        Ok(())
    }
}

fn start_marker(name: &str) -> String {
    format!("# >>> podstack: {name}")
}

fn end_marker(name: &str) -> String {
    format!("# <<< podstack: {name}")
}

fn block_for(machine: &MachineMeta, forward_agent: bool) -> String {
    let known_hosts = Path::new(&machine.ssh_key_path)
        .parent()
        .map(|p| p.join("known_hosts"))
        .unwrap_or_else(|| PathBuf::from("known_hosts"));
    let mut block = String::new();
    block.push_str(&format!("{}\n", start_marker(&machine.name)));
    block.push_str(&format!("Host {0}.podstack {0}\n", machine.name));
    block.push_str("  HostName 127.0.0.1\n");
    block.push_str(&format!("  Port {}\n", machine.ssh_port));
    block.push_str(&format!("  User {}\n", machine.ssh_user));
    block.push_str(&format!("  IdentityFile {}\n", machine.ssh_key_path));
    block.push_str("  IdentitiesOnly yes\n");
    block.push_str(&format!(
        "  UserKnownHostsFile {}\n",
        known_hosts.to_string_lossy()
    ));
    if forward_agent {
        block.push_str("  ForwardAgent yes\n");
    }
    block.push_str(&format!("{}\n", end_marker(&machine.name)));
    block
}

fn line_start(text: &str, pos: usize) -> bool {
    pos == 0 || text.as_bytes().get(pos - 1) == Some(&b'\n')
}

fn find_block(content: &str, name: &str) -> Result<Option<(usize, usize)>, RpcError> {
    let start_text = start_marker(name);
    let end_text = end_marker(name);
    let mut search = 0usize;
    while let Some(rel) = content[search..].find(&start_text) {
        let pos = search + rel;
        if !line_start(content, pos) {
            search = pos + start_text.len();
            continue;
        }
        let name_end = pos + start_text.len();
        if content.as_bytes().get(name_end).copied() != Some(b'\n') && name_end < content.len() {
            search = name_end;
            continue;
        }
        let Some(erel) = content[name_end..].find(&end_text) else {
            return Err(io_error("O bloco do ssh config está incompleto.", name));
        };
        let epos = name_end + erel;
        if !line_start(content, epos) {
            search = pos + start_text.len();
            continue;
        }
        let end_name_end = epos + end_text.len();
        if content.as_bytes().get(end_name_end).copied() != Some(b'\n')
            && end_name_end < content.len()
        {
            search = end_name_end;
            continue;
        }
        let mut end = end_name_end;
        if content.as_bytes().get(end).copied() == Some(b'\n') {
            end += 1;
        }
        return Ok(Some((pos, end)));
    }
    Ok(None)
}

pub fn ssh_info(machine: &MachineMeta, ssh_config: &SshConfig) -> Result<SshInfo, RpcError> {
    let key = Path::new(&machine.ssh_key_path);
    if machine.ssh_key_path.is_empty() {
        return Err(io_error("A chave SSH da machine não existe.", &machine.id));
    }
    let meta = key
        .symlink_metadata()
        .map_err(|_| io_error("A chave SSH da machine não existe.", &machine.id))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(io_error("A chave SSH da machine não existe.", &machine.id));
    }
    set_mode(key, 0o600);
    ssh_config.sync(machine, machine.forward_ssh_agent)?;
    Ok(SshInfo {
        host: "127.0.0.1".into(),
        port: machine.ssh_port,
        user: machine.ssh_user.clone(),
        identity_file: machine.ssh_key_path.clone(),
        forward_agent: machine.forward_ssh_agent,
    })
}

fn ssh_options(identity: &str) -> Vec<String> {
    let known_hosts = Path::new(identity)
        .parent()
        .map(|p| p.join("known_hosts"))
        .unwrap_or_else(|| PathBuf::from("known_hosts"));
    vec![
        "-o".into(),
        "IdentitiesOnly=yes".into(),
        "-o".into(),
        "StrictHostKeyChecking=accept-new".into(),
        "-o".into(),
        format!("UserKnownHostsFile={}", known_hosts.to_string_lossy()),
        "-o".into(),
        "BatchMode=yes".into(),
        "-o".into(),
        "ConnectTimeout=5".into(),
    ]
}

pub struct Captured {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub truncated: bool,
}

fn run_capture(
    program: &str,
    args: &[String],
    wait: Duration,
    cancel: Option<&AtomicBool>,
    max_bytes: usize,
) -> Result<Captured, RpcError> {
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
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let limit = max_bytes + 1;
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut truncated = false;
        if let Some(pipe) = stdout_pipe.as_mut() {
            let mut chunk = [0u8; 8192];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        if buf.len() < limit {
                            let take = (limit - buf.len()).min(n);
                            buf.extend_from_slice(&chunk[..take]);
                            if take < n {
                                truncated = true;
                            }
                        } else {
                            truncated = true;
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        (buf, truncated)
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut truncated = false;
        if let Some(pipe) = stderr_pipe.as_mut() {
            let mut chunk = [0u8; 8192];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        if buf.len() < limit {
                            let take = (limit - buf.len()).min(n);
                            buf.extend_from_slice(&chunk[..take]);
                            if take < n {
                                truncated = true;
                            }
                        } else {
                            truncated = true;
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        (buf, truncated)
    });
    let start = Instant::now();
    let status = loop {
        if let Some(c) = cancel {
            if c.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(crate::error::cancelled("Operação cancelada."));
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() > wait {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(timeout("A operação SSH excedeu o tempo limite.", program));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(io_error("Falha ao aguardar processo SSH.", e.to_string()));
            }
        }
    };
    let (stdout, out_trunc) = out_handle.join().unwrap_or_default();
    let (stderr, err_trunc) = err_handle.join().unwrap_or_default();
    Ok(Captured {
        success: status.success(),
        code: status.code(),
        stdout,
        stderr,
        truncated: out_trunc || err_trunc,
    })
}

fn detail_text(stderr: &[u8], stdout: &[u8]) -> String {
    let mut text = String::from_utf8_lossy(stderr).trim().to_string();
    if text.is_empty() {
        text = String::from_utf8_lossy(stdout).trim().to_string();
    }
    if text.len() > 4096 {
        text.truncate(4096);
    }
    text
}

fn validate_remote_path(path: &str) -> Result<(), RpcError> {
    if path.is_empty() || has_control_chars(path) {
        return Err(invalid_params(
            "O caminho remoto contém caracteres inválidos.",
            path,
        ));
    }
    Ok(())
}

fn has_parent_component(path: &str) -> bool {
    path.split('/').any(|c| c == "..")
}

fn validate_local_abs(path: &str, label: &str) -> Result<(), RpcError> {
    if path.is_empty() || !Path::new(path).is_absolute() {
        return Err(invalid_params(
            format!("{label} precisa ser um caminho absoluto."),
            path,
        ));
    }
    if has_control_chars(path) || has_parent_component(path) {
        return Err(invalid_params(
            format!("{label} contém um caminho inválido."),
            path,
        ));
    }
    Ok(())
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn files_list(machine: &MachineMeta, path: &str) -> Result<Value, RpcError> {
    let ssh = ssh_config_for(machine)?;
    validate_remote_path(path)?;
    let binary = ssh_binary().ok_or_else(|| {
        unsupported(
            "O cliente SSH não foi encontrado.",
            "ssh",
            "Instale o OpenSSH client (openssh-clients no Fedora ou openssh-client no Debian/Ubuntu).",
        )
    })?;
    let mut args = vec![
        "-i".to_string(),
        ssh.identity_file.clone(),
        "-p".into(),
        ssh.port.to_string(),
    ];
    args.extend(ssh_options(&ssh.identity_file));
    args.push(format!("{}@{}", ssh.user, ssh.host));
    args.push(format!(
        "ls -la --time-style=long-iso -- {}",
        shell_quote(path)
    ));
    let result = run_capture(
        &binary,
        &args,
        Duration::from_secs(15),
        None,
        2 * 1024 * 1024,
    )?;
    if !result.success {
        return Err(io_error(
            "A operação de arquivos da machine falhou.",
            detail_text(&result.stderr, &result.stdout),
        ));
    }
    if result.stdout.len() > 2 * 1024 * 1024 {
        return Err(io_error("A listagem da machine é grande demais.", ""));
    }
    let listing = String::from_utf8_lossy(&result.stdout);
    let base = if path.ends_with('/') {
        path.to_string()
    } else {
        format!("{path}/")
    };
    let mut items = Vec::new();
    for line in listing.lines() {
        if let Some(item) = parse_ls_line(line, &base) {
            items.push(item);
        }
    }
    Ok(json!({ "path": path, "items": items }))
}

fn ssh_config_for(machine: &MachineMeta) -> Result<SshInfo, RpcError> {
    let cfg = SshConfig::from_env();
    ssh_info(machine, &cfg)
}

fn parse_ls_line(line: &str, base: &str) -> Option<Value> {
    let line = line.trim_end_matches('\r');
    let mut fields = Vec::new();
    let bytes = line.as_bytes();
    let mut idx = 0usize;
    while fields.len() < 7 {
        while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }
        if idx >= bytes.len() {
            return None;
        }
        let start = idx;
        while idx < bytes.len() && !bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }
        fields.push(&line[start..idx]);
    }
    while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
        idx += 1;
    }
    let name_part = line[idx..].trim();
    if name_part.is_empty() || fields.len() < 7 {
        return None;
    }
    let mode = fields[0];
    let kind = mode.as_bytes().first().copied()? as char;
    if !"bcdlps-".contains(kind) {
        return None;
    }
    if fields[5].len() != 10 || fields[6].len() < 5 {
        return None;
    }
    let size: u64 = fields[4].parse().ok()?;
    let mut name = name_part.to_string();
    if kind == 'l' {
        if let Some(pos) = name.find(" -> ") {
            name.truncate(pos);
        }
    }
    if name == "." || name == ".." {
        return None;
    }
    Some(json!({
        "name": name,
        "path": format!("{base}{name}"),
        "directory": kind == 'd',
        "size": size,
        "modified": format!("{} {}", fields[5], fields[6]),
    }))
}

pub fn files_download(
    machine: &MachineMeta,
    remote_path: &str,
    destination: &str,
) -> Result<Value, RpcError> {
    let ssh = ssh_config_for(machine)?;
    validate_remote_path(remote_path)?;
    validate_local_abs(destination, "O destino local")?;
    if destination.ends_with('/') || Path::new(destination).file_name().is_none() {
        return Err(invalid_params(
            "Informe um arquivo de destino local.",
            destination,
        ));
    }
    let dest_path = Path::new(destination);
    let parent = dest_path
        .parent()
        .ok_or_else(|| invalid_params("O diretório de destino local não existe.", destination))?;
    if !parent.is_dir() {
        return Err(io_error(
            "O diretório de destino local não existe.",
            parent.to_string_lossy(),
        ));
    }
    if dest_path.is_dir() {
        return Err(invalid_params(
            "O destino local é um diretório.",
            destination,
        ));
    }
    let binary = scp_binary().ok_or_else(|| {
        unsupported(
            "O cliente SCP não foi encontrado.",
            "scp",
            "Instale o OpenSSH client (openssh-clients no Fedora ou openssh-client no Debian/Ubuntu).",
        )
    })?;
    let mut args = vec![
        "-r".to_string(),
        "-P".into(),
        ssh.port.to_string(),
        "-i".into(),
        ssh.identity_file.clone(),
    ];
    args.extend(ssh_options(&ssh.identity_file));
    args.push(format!("{}@{}:{}", ssh.user, ssh.host, remote_path));
    args.push(destination.to_string());
    let result = run_capture(
        &binary,
        &args,
        Duration::from_secs(600),
        None,
        8 * 1024 * 1024,
    )?;
    if !result.success {
        return Err(io_error(
            "A operação de arquivos da machine falhou.",
            detail_text(&result.stderr, &result.stdout),
        ));
    }
    Ok(json!({ "path": remote_path, "destination": destination }))
}

pub fn files_upload(
    machine: &MachineMeta,
    remote_path: &str,
    source_path: &str,
) -> Result<Value, RpcError> {
    let ssh = ssh_config_for(machine)?;
    validate_remote_path(remote_path)?;
    validate_local_abs(source_path, "A origem local")?;
    let src = Path::new(source_path);
    if !src.exists() {
        return Err(io_error(
            "O arquivo local de origem não existe.",
            source_path,
        ));
    }
    let binary = scp_binary().ok_or_else(|| {
        unsupported(
            "O cliente SCP não foi encontrado.",
            "scp",
            "Instale o OpenSSH client (openssh-clients no Fedora ou openssh-client no Debian/Ubuntu).",
        )
    })?;
    let mut args = vec![
        "-r".to_string(),
        "-P".into(),
        ssh.port.to_string(),
        "-i".into(),
        ssh.identity_file.clone(),
    ];
    args.extend(ssh_options(&ssh.identity_file));
    args.push(source_path.to_string());
    args.push(format!("{}@{}:{}", ssh.user, ssh.host, remote_path));
    let result = run_capture(
        &binary,
        &args,
        Duration::from_secs(600),
        None,
        8 * 1024 * 1024,
    )?;
    if !result.success {
        return Err(io_error(
            "A operação de arquivos da machine falhou.",
            detail_text(&result.stderr, &result.stdout),
        ));
    }
    Ok(json!({ "path": remote_path, "sourcePath": source_path, "ok": true }))
}

pub fn exec_remote(
    machine: &MachineMeta,
    command: &[String],
    user: Option<&str>,
    workdir: Option<&str>,
    timeout_seconds: u64,
) -> Result<Value, RpcError> {
    if command.is_empty() {
        return Err(invalid_params(
            "Informe o comando a executar na machine.",
            "command[]",
        ));
    }
    for arg in command {
        if arg.contains('\0') {
            return Err(invalid_params("Argumento de comando contém byte NUL.", ""));
        }
    }
    if timeout_seconds == 0 || timeout_seconds > 120 {
        return Err(invalid_params(
            "timeoutSeconds deve estar entre 1 e 120.",
            timeout_seconds.to_string(),
        ));
    }
    if let Some(wd) = workdir {
        validate_local_abs(wd, "O diretório de trabalho")?;
    }
    if let Some(u) = user {
        if !valid_ssh_user(u) {
            return Err(invalid_params("Usuário inválido para exec.", u));
        }
    }
    let ssh = ssh_config_for(machine)?;
    let binary = ssh_binary().ok_or_else(|| {
        unsupported(
            "O cliente SSH não foi encontrado.",
            "ssh",
            "Instale o OpenSSH client (openssh-clients no Fedora ou openssh-client no Debian/Ubuntu).",
        )
    })?;
    let mut remote = String::new();
    if let Some(wd) = workdir {
        remote.push_str(&format!("cd -- {} && ", shell_quote(wd)));
    }
    remote.push_str("exec");
    for arg in command {
        remote.push(' ');
        remote.push_str(&shell_quote(arg));
    }
    let mut args = vec![
        "-i".to_string(),
        ssh.identity_file.clone(),
        "-p".into(),
        ssh.port.to_string(),
    ];
    args.extend(ssh_options(&ssh.identity_file));
    let target_user = user.unwrap_or(&ssh.user);
    args.push(format!("{target_user}@{}", ssh.host));
    args.push(remote);
    let cap = 1024 * 1024;
    let result = run_capture(
        &binary,
        &args,
        Duration::from_secs(timeout_seconds),
        None,
        cap,
    )?;
    let truncated = result.truncated;
    let mut stdout = result.stdout;
    let mut stderr = result.stderr;
    if stdout.len() > cap {
        stdout.truncate(cap);
    }
    if stderr.len() > cap {
        stderr.truncate(cap);
    }
    Ok(json!({
        "exitCode": result.code.unwrap_or(-1),
        "stdout": String::from_utf8_lossy(&stdout),
        "stderr": String::from_utf8_lossy(&stderr),
        "truncated": truncated,
    }))
}

// --- stats -----------------------------------------------------------------

const REMOTE_STATS_COMMAND: &str = "cat /proc/stat; echo __PODSTACK_MEM__; cat /proc/meminfo; \
echo __PODSTACK_NET__; cat /proc/net/dev; echo __PODSTACK_DISK__; cat /proc/diskstats; \
echo __PODSTACK_DF__; df -B1 -P /";

#[derive(Debug, Clone, Default)]
pub struct StatsPrevious {
    timestamp_ms: i64,
    cpu_total: u64,
    cpu_idle: u64,
    net_rx: u64,
    net_tx: u64,
    disk_read: u64,
    disk_write: u64,
}

#[derive(Debug, Default)]
pub struct StatsState {
    previous: BTreeMap<String, StatsPrevious>,
}

impl StatsState {
    pub fn reset(&mut self) {
        self.previous.clear();
    }
}

pub fn parse_proc_stat(data: &str) -> (u64, u64) {
    let line = data.lines().next().unwrap_or("");
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() < 8 || fields[0] != "cpu" {
        return (0, 0);
    }
    let mut sum = 0u64;
    for field in &fields[1..8] {
        sum += field.parse::<u64>().unwrap_or(0);
    }
    let idle = fields[4].parse::<u64>().unwrap_or(0) + fields[5].parse::<u64>().unwrap_or(0);
    (sum, idle)
}

pub fn parse_mem_info(data: &str) -> (i64, i64) {
    let mut total = 0i64;
    let mut available = 0i64;
    for line in data.lines() {
        let Some(sep) = line.find(':') else { continue };
        let key = line[..sep].trim();
        let value = line[sep + 1..]
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0)
            * 1024;
        if key == "MemTotal" {
            total = value;
        } else if key == "MemAvailable" {
            available = value;
        }
    }
    let used = if total > available {
        total - available
    } else {
        0
    };
    (used, total)
}

pub fn parse_net_dev(data: &str) -> (u64, u64) {
    let mut rx = 0u64;
    let mut tx = 0u64;
    for line in data.lines() {
        let Some(colon) = line.find(':') else {
            continue;
        };
        let name = line[..colon].trim();
        if name.is_empty() || name == "lo" || name.starts_with("lo:") {
            continue;
        }
        let fields: Vec<&str> = line[colon + 1..].split_whitespace().collect();
        if fields.len() < 9 {
            continue;
        }
        rx += fields[0].parse::<u64>().unwrap_or(0);
        tx += fields[8].parse::<u64>().unwrap_or(0);
    }
    (rx, tx)
}

pub fn parse_disk_stats(data: &str) -> (u64, u64) {
    let mut read = 0u64;
    let mut write = 0u64;
    for line in data.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 {
            continue;
        }
        let name = fields[2];
        if name.starts_with("loop") || name.starts_with("ram") {
            continue;
        }
        read += fields[5].parse::<u64>().unwrap_or(0) * 512;
        write += fields[9].parse::<u64>().unwrap_or(0) * 512;
    }
    (read, write)
}

pub fn parse_df(data: &str) -> Option<(u64, u64)> {
    for line in data.lines().rev() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 4 {
            return None;
        }
        let total = fields[1].parse::<u64>().ok()?;
        let used = fields[2].parse::<u64>().ok()?;
        return Some((used, total));
    }
    None
}

fn rounded(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn rate(current: u64, previous: u64, seconds: f64) -> i64 {
    if seconds <= 0.0 || current < previous {
        return 0;
    }
    ((current - previous) as f64 / seconds) as i64
}

pub fn collect_stats(machine: &MachineMeta, state: &mut StatsState) -> Result<Value, RpcError> {
    if machine.state != "running" {
        return Err(conflict(
            "A machine não está em execução.",
            format!("{}: {}", machine.id, machine.state),
        ));
    }
    let key = Path::new(&machine.ssh_key_path);
    if machine.ssh_key_path.is_empty() {
        return Err(io_error("A chave SSH da machine não existe.", &machine.id));
    }
    let key_meta = key
        .symlink_metadata()
        .map_err(|_| io_error("A chave SSH da machine não existe.", &machine.id))?;
    if key_meta.file_type().is_symlink() || !key_meta.is_file() {
        return Err(io_error("A chave SSH da machine não existe.", &machine.id));
    }
    let ssh = ssh_config_for(machine)?;
    if ssh.host.is_empty() || ssh.user.is_empty() || ssh.port == 0 {
        return Err(io_error(
            "O destino SSH da machine é inválido.",
            &machine.id,
        ));
    }
    let binary = ssh_binary().ok_or_else(|| {
        unsupported(
            "O cliente SSH não foi encontrado.",
            "ssh",
            "Instale o OpenSSH client (openssh-clients no Fedora ou openssh-client no Debian/Ubuntu).",
        )
    })?;
    let mut args = vec![
        "-i".to_string(),
        ssh.identity_file.clone(),
        "-p".into(),
        ssh.port.to_string(),
    ];
    let known_hosts = Path::new(&ssh.identity_file)
        .parent()
        .map(|p| p.join("known_hosts"))
        .unwrap_or_else(|| PathBuf::from("known_hosts"));
    args.extend([
        "-o".into(),
        "IdentitiesOnly=yes".into(),
        "-o".into(),
        "StrictHostKeyChecking=accept-new".into(),
        "-o".into(),
        format!("UserKnownHostsFile={}", known_hosts.to_string_lossy()),
        "-o".into(),
        "BatchMode=yes".into(),
        "-o".into(),
        "ConnectTimeout=3".into(),
    ]);
    args.push(format!("{}@{}", ssh.user, ssh.host));
    args.push(REMOTE_STATS_COMMAND.into());
    let result = run_capture(
        &binary,
        &args,
        Duration::from_secs(6),
        None,
        2 * 1024 * 1024,
    )?;
    if !result.success {
        let detail = detail_text(&result.stderr, &result.stdout);
        return Err(io_error(
            "Não foi possível coletar as métricas da machine.",
            if detail.is_empty() {
                machine.id.clone()
            } else {
                detail
            },
        ));
    }
    if result.stdout.len() > 2 * 1024 * 1024 {
        return Err(io_error(
            "A resposta de métricas da machine é grande demais.",
            &machine.id,
        ));
    }
    let output = String::from_utf8_lossy(&result.stdout);
    let mem_pos = output.find("__PODSTACK_MEM__");
    let net_pos = mem_pos.and_then(|p| {
        output[p + "__PODSTACK_MEM__".len()..]
            .find("__PODSTACK_NET__")
            .map(|x| p + "__PODSTACK_MEM__".len() + x)
    });
    let disk_pos = net_pos.and_then(|p| {
        output[p + "__PODSTACK_NET__".len()..]
            .find("__PODSTACK_DISK__")
            .map(|x| p + "__PODSTACK_NET__".len() + x)
    });
    let df_pos = disk_pos.and_then(|p| {
        output[p + "__PODSTACK_DISK__".len()..]
            .find("__PODSTACK_DF__")
            .map(|x| p + "__PODSTACK_DISK__".len() + x)
    });
    let (Some(mem_pos), Some(net_pos), Some(disk_pos), Some(df_pos)) =
        (mem_pos, net_pos, disk_pos, df_pos)
    else {
        return Err(io_error(
            "Resposta SSH incompleta para as métricas da machine.",
            &machine.id,
        ));
    };
    let cpu_data = &output[..mem_pos];
    let mem_data = &output[mem_pos + "__PODSTACK_MEM__".len()..net_pos];
    let net_data = &output[net_pos + "__PODSTACK_NET__".len()..disk_pos];
    let disk_data = &output[disk_pos + "__PODSTACK_DISK__".len()..df_pos];
    let df_data = &output[df_pos + "__PODSTACK_DF__".len()..];

    let (cpu_total, cpu_idle) = parse_proc_stat(cpu_data);
    let (mem_used, mem_total) = parse_mem_info(mem_data);
    let (net_rx, net_tx) = parse_net_dev(net_data);
    let (disk_read, disk_write) = parse_disk_stats(disk_data);
    let (disk_used, disk_total) = parse_df(df_data).ok_or_else(|| {
        io_error(
            "Não foi possível interpretar o uso de disco da machine.",
            &machine.id,
        )
    })?;

    let now = chrono::Utc::now().timestamp_millis();
    let prev_key = if machine.id.is_empty() {
        format!("{}:{}", ssh.host, ssh.port)
    } else {
        machine.id.clone()
    };
    let previous = state.previous.get(&prev_key).cloned().unwrap_or_default();
    let seconds = if previous.timestamp_ms > 0 {
        ((now - previous.timestamp_ms) as f64 / 1000.0).max(0.001)
    } else {
        0.0
    };
    let mut cpu_percent = 0.0;
    if previous.cpu_total > 0 && cpu_total >= previous.cpu_total && cpu_idle >= previous.cpu_idle {
        let delta_total = (cpu_total - previous.cpu_total) as f64;
        let delta_idle = (cpu_idle - previous.cpu_idle) as f64;
        if delta_total > 0.0 {
            cpu_percent = 100.0 * (delta_total - delta_idle) / delta_total;
        }
    }
    let stats = json!({
        "ts": now,
        "cpuPercent": rounded(cpu_percent),
        "memUsed": mem_used,
        "memTotal": mem_total,
        "memPercent": if mem_total > 0 { rounded(100.0 * mem_used as f64 / mem_total as f64) } else { 0.0 },
        "netRx": rate(net_rx, previous.net_rx, seconds),
        "netTx": rate(net_tx, previous.net_tx, seconds),
        "diskRead": rate(disk_read, previous.disk_read, seconds),
        "diskWrite": rate(disk_write, previous.disk_write, seconds),
        "diskUsed": disk_used as i64,
        "diskTotal": disk_total as i64,
        "diskPercent": if disk_total > 0 { rounded(100.0 * disk_used as f64 / disk_total as f64) } else { 0.0 },
    });
    state.previous.insert(
        prev_key,
        StatsPrevious {
            timestamp_ms: now,
            cpu_total,
            cpu_idle,
            net_rx,
            net_tx,
            disk_read,
            disk_write,
        },
    );
    Ok(stats)
}

/// Estatísticas brutas de uma VM: `(cpu_total, cpu_idle, mem_used, mem_total,
/// net_rx, net_tx, disk_read, disk_write, disk_used, disk_total)`.
pub type RawStats = (u64, u64, i64, i64, u64, u64, u64, u64, u64, u64);

pub fn parse_stats_output(output: &str) -> Result<RawStats, RpcError> {
    let mem_marker = "__PODSTACK_MEM__";
    let net_marker = "__PODSTACK_NET__";
    let disk_marker = "__PODSTACK_DISK__";
    let df_marker = "__PODSTACK_DF__";
    let mem_pos = output
        .find(mem_marker)
        .ok_or_else(|| internal("Resposta de stats inválida.", ""))?;
    let net_pos = output[mem_pos + mem_marker.len()..]
        .find(net_marker)
        .map(|x| mem_pos + mem_marker.len() + x)
        .ok_or_else(|| internal("Resposta de stats inválida.", ""))?;
    let disk_pos = output[net_pos + net_marker.len()..]
        .find(disk_marker)
        .map(|x| net_pos + net_marker.len() + x)
        .ok_or_else(|| internal("Resposta de stats inválida.", ""))?;
    let df_pos = output[disk_pos + disk_marker.len()..]
        .find(df_marker)
        .map(|x| disk_pos + disk_marker.len() + x)
        .ok_or_else(|| internal("Resposta de stats inválida.", ""))?;
    let (cpu_total, cpu_idle) = parse_proc_stat(&output[..mem_pos]);
    let (mem_used, mem_total) = parse_mem_info(&output[mem_pos + mem_marker.len()..net_pos]);
    let (net_rx, net_tx) = parse_net_dev(&output[net_pos + net_marker.len()..disk_pos]);
    let (disk_read, disk_write) = parse_disk_stats(&output[disk_pos + disk_marker.len()..df_pos]);
    let (disk_used, disk_total) = parse_df(&output[df_pos + df_marker.len()..])
        .ok_or_else(|| internal("df inválido.", ""))?;
    Ok((
        cpu_total, cpu_idle, mem_used, mem_total, net_rx, net_tx, disk_read, disk_write, disk_used,
        disk_total,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_config_block_is_idempotent_and_preserves_third_party() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("ssh_config");
        fs::write(&cfg_path, "Host other\n  HostName 10.0.0.1\n").unwrap();
        let cfg = SshConfig {
            path: cfg_path.clone(),
        };
        let mut meta = MachineMeta {
            id: "id1".into(),
            name: "dev".into(),
            ssh_port: 32222,
            ssh_user: "podstack".into(),
            ssh_key_path: dir.path().join("id_ed25519").to_string_lossy().into_owned(),
            forward_ssh_agent: false,
            ..Default::default()
        };
        cfg.sync(&meta, false).unwrap();
        let first = fs::read_to_string(&cfg_path).unwrap();
        assert!(first.contains("Host other"));
        assert!(first.contains("# >>> podstack: dev"));
        assert!(first.contains("Host dev.podstack dev"));
        assert!(!first.contains("ForwardAgent"));
        cfg.sync(&meta, false).unwrap();
        assert_eq!(fs::read_to_string(&cfg_path).unwrap(), first);
        meta.forward_ssh_agent = true;
        cfg.sync(&meta, true).unwrap();
        let updated = fs::read_to_string(&cfg_path).unwrap();
        assert!(updated.contains("ForwardAgent yes"));
        cfg.remove("dev").unwrap();
        let removed = fs::read_to_string(&cfg_path).unwrap();
        assert!(!removed.contains("podstack: dev"));
        assert!(removed.contains("Host other"));
        // Não confunde prefixo.
        assert!(find_block(
            "# >>> podstack: teste02\nx\n# <<< podstack: teste02\n",
            "teste"
        )
        .unwrap()
        .is_none());
    }

    #[test]
    fn parse_ls_listing_items() {
        let base = "/var/";
        let line = "-rw-r--r-- 1 root root 1234 2026-01-02 03:04 app log.txt";
        let item = parse_ls_line(line, base).unwrap();
        assert_eq!(item["name"], "app log.txt");
        assert_eq!(item["path"], "/var/app log.txt");
        assert_eq!(item["directory"], false);
        assert_eq!(item["size"], 1234);
        assert_eq!(item["modified"], "2026-01-02 03:04");
        let link = "lrwxrwxrwx 1 root root 4 2026-01-02 03:04 latest -> app";
        let item = parse_ls_line(link, base).unwrap();
        assert_eq!(item["name"], "latest");
        assert_eq!(parse_ls_line("total 8", base), None);
    }

    #[test]
    fn parse_proc_metrics_and_rates() {
        let stat = "cpu  10 2 3 100 5 1 0 0 0 0\ncpu0 1 2 3 4";
        let (total, idle) = parse_proc_stat(stat);
        assert_eq!(total, 10 + 2 + 3 + 100 + 5 + 1);
        assert_eq!(idle, 105);
        let mem = "MemTotal:       2048 kB\nMemAvailable:    1024 kB\n";
        assert_eq!(parse_mem_info(mem), (1024 * 1024, 2048 * 1024));
        let net = "Inter-|   Receive\n face |bytes\n  eth0: 100 1 0 0 0 0 0 0 200 0 0 0 0 0 0 0\n    lo: 999 0 0 0 0 0 0 0 999 0 0 0 0 0 0 0\n";
        assert_eq!(parse_net_dev(net), (100, 200));
        let disk =
            "   8       0 sda 1 0 2 0 3 0 4 0 0 0 0\n   7       0 loop0 1 0 2 0 3 0 4 0 0 0 0\n";
        assert_eq!(parse_disk_stats(disk), (2 * 512, 4 * 512));
        let df = "Filesystem 1B-blocks Used Available Capacity Mounted on\n/dev/sda 1000 400 600 40% /\n";
        assert_eq!(parse_df(df), Some((400, 1000)));
    }

    #[test]
    fn local_path_and_remote_validation() {
        assert!(validate_remote_path("/tmp/a").is_ok());
        assert!(validate_remote_path("/tmp/a\nb").is_err());
        assert!(validate_local_abs("/tmp/a", "x").is_ok());
        assert!(validate_local_abs("rel", "x").is_err());
        assert!(validate_local_abs("/tmp/../etc", "x").is_err());
    }
}
