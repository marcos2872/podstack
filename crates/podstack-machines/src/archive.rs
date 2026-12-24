// SPDX-License-Identifier: GPL-3.0-or-later
//! Export/import `.tar.zst` com manifesto `podstack.machine/1`, checksums
//! SHA-256, tar mínimo próprio e compressão via zstd (sem dep externa).

use crate::error::{invalid_params, io_error, unsupported};
use crate::util::{
    atomic_write, ensure_private_dir, has_control_chars, now_iso, resolve_binary_aliases,
    valid_machine_name, valid_ssh_user,
};
use podstack_protocol::RpcError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

pub const FORMAT_ID: &str = "podstack.machine/1";
const MAX_ARTIFACT_BYTES: u64 = 1024 * 1024 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024 * 1024;
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_ENTRIES: usize = 8;
const CHUNK: usize = 256 * 1024;

pub const DISK_NAME: &str = "disk.qcow2";
pub const SEED_NAME: &str = "seed.iso";
pub const KEY_NAME: &str = "id_ed25519";
pub const PUBKEY_NAME: &str = "id_ed25519.pub";
pub const MANIFEST_NAME: &str = "manifest.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveArtifact {
    pub path: String,
    pub size: i64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub distro: String,
    #[serde(default)]
    pub distro_version: String,
    #[serde(default)]
    pub arch: String,
    #[serde(default)]
    pub cpus: u32,
    #[serde(default)]
    pub memory_bytes: i64,
    #[serde(default)]
    pub disk_bytes: i64,
    #[serde(default)]
    pub ssh_user: String,
    #[serde(default)]
    pub isolated: bool,
    #[serde(default)]
    pub isolate_network: bool,
    #[serde(default)]
    pub forward_ssh_agent: bool,
    #[serde(default)]
    pub artifacts: Vec<ArchiveArtifact>,
}

impl Manifest {
    pub fn validate(&self) -> Result<(), RpcError> {
        if self.format != FORMAT_ID {
            return Err(invalid_params(
                "Formato de arquivo de machine não suportado.",
                &self.format,
            ));
        }
        if self.name.is_empty() || self.distro.is_empty() || self.ssh_user.is_empty() {
            return Err(invalid_params(
                "O manifesto da machine está incompleto.",
                "",
            ));
        }
        if !valid_ssh_user(&self.ssh_user) {
            return Err(invalid_params(
                "O manifesto tem um usuário SSH inválido.",
                &self.ssh_user,
            ));
        }
        if self.cpus < 1 || self.cpus > 256 {
            return Err(invalid_params(
                "O manifesto tem um número de CPUs inválido.",
                self.cpus.to_string(),
            ));
        }
        if !(1024 * 1024 * 1024..=1024 * 1024 * 1024 * 1024).contains(&self.memory_bytes)
            || !(1024 * 1024 * 1024..=64 * 1024 * 1024 * 1024 * 1024).contains(&self.disk_bytes)
        {
            return Err(invalid_params("O manifesto tem recursos inválidos.", ""));
        }
        if self.arch != "amd64" && self.arch != "arm64" {
            return Err(invalid_params(
                "O manifesto tem uma arquitetura inválida.",
                &self.arch,
            ));
        }
        for artifact in &self.artifacts {
            if artifact.path.is_empty()
                || artifact.size < 0
                || artifact.sha256.len() != 64
                || artifact.sha256.chars().any(|c| !c.is_ascii_hexdigit())
            {
                return Err(invalid_params(
                    "Artefato inválido no manifesto.",
                    &artifact.path,
                ));
            }
        }
        Ok(())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn zstd_binary() -> Result<String, RpcError> {
    resolve_binary_aliases("PODSTACK_ZSTD_BIN", "PODSTACK_ZSTD_BINARY", "zstd").ok_or_else(|| {
        unsupported(
            "O binário zstd não foi encontrado.",
            "zstd",
            "Instale zstd para exportar/importar machines.",
        )
    })
}

fn octal_field(value: u64, width: usize) -> Vec<u8> {
    let text = format!("{:0width$o}", value, width = width - 1);
    let mut bytes = text.into_bytes();
    bytes.truncate(width - 1);
    bytes.push(0);
    bytes
}

fn write_tar_header<W: Write>(
    writer: &mut W,
    name: &str,
    size: u64,
    mtime: u64,
) -> Result<(), RpcError> {
    let name_bytes = name.as_bytes();
    if name_bytes.is_empty() || name_bytes.len() > 100 {
        return Err(internal_archive("Nome de entrada tar inválido.", name));
    }
    let mut header = [0u8; 512];
    header[..name_bytes.len()].copy_from_slice(name_bytes);
    header[100..108].copy_from_slice(&octal_field(0o600, 8));
    header[108..116].copy_from_slice(&octal_field(0, 8));
    header[116..124].copy_from_slice(&octal_field(0, 8));
    header[124..136].copy_from_slice(&octal_field(size, 12));
    header[136..148].copy_from_slice(&octal_field(mtime, 12));
    for b in &mut header[148..156] {
        *b = b' ';
    }
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    let sum: u32 = header.iter().map(|b| *b as u32).sum();
    let chk = format!("{sum:06o}\0 ");
    header[148..156].copy_from_slice(chk.as_bytes());
    writer
        .write_all(&header)
        .map_err(|e| io_error("Falha ao gravar cabeçalho tar.", e.to_string()))
}

fn internal_archive(message: &str, detail: &str) -> RpcError {
    crate::error::invalid_params(message, detail)
}

fn write_padding<W: Write>(writer: &mut W, size: u64) -> Result<(), RpcError> {
    let rem = (512 - (size % 512)) % 512;
    if rem > 0 {
        let zeros = vec![0u8; rem as usize];
        writer
            .write_all(&zeros)
            .map_err(|e| io_error("Falha ao gravar padding tar.", e.to_string()))?;
    }
    Ok(())
}

struct SourceFile {
    name: &'static str,
    path: PathBuf,
}

fn check_source(path: &Path, label: &str) -> Result<u64, RpcError> {
    let meta = path.symlink_metadata().map_err(|_| {
        io_error(
            "Arquivo da machine ausente para exportação.",
            format!("{label}: {}", path.display()),
        )
    })?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(io_error(
            "Arquivo inválido para exportação.",
            path.to_string_lossy(),
        ));
    }
    if meta.len() > MAX_ARTIFACT_BYTES {
        return Err(invalid_params(
            "Arquivo da machine excede o tamanho máximo.",
            path.to_string_lossy(),
        ));
    }
    Ok(meta.len())
}

fn write_file_entry<W: Write>(
    writer: &mut W,
    name: &str,
    path: &Path,
    cancelled: Option<&AtomicBool>,
) -> Result<ArchiveArtifact, RpcError> {
    let size = check_source(path, name)?;
    let mut file = File::open(path)
        .map_err(|e| io_error("Não foi possível ler um arquivo da machine.", e.to_string()))?;
    let mtime = fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    write_tar_header(writer, name, size, mtime)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut written = 0u64;
    loop {
        if let Some(c) = cancelled {
            if c.load(Ordering::Relaxed) {
                return Err(crate::error::cancelled("Exportação cancelada."));
            }
        }
        let n = file
            .read(&mut buf)
            .map_err(|e| io_error("Falha ao ler um arquivo da machine.", e.to_string()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        writer
            .write_all(&buf[..n])
            .map_err(|e| io_error("Falha ao gravar um arquivo no pacote.", e.to_string()))?;
        written += n as u64;
    }
    if written != size {
        return Err(io_error(
            "Arquivo mudou de tamanho durante a exportação.",
            path.to_string_lossy(),
        ));
    }
    write_padding(writer, size)?;
    Ok(ArchiveArtifact {
        path: name.to_string(),
        size: size as i64,
        sha256: hex(&hasher.finalize()),
    })
}

fn write_bytes_entry<W: Write>(writer: &mut W, name: &str, payload: &[u8]) -> Result<(), RpcError> {
    write_tar_header(writer, name, payload.len() as u64, 0)?;
    writer
        .write_all(payload)
        .map_err(|e| io_error("Falha ao gravar o manifesto no pacote.", e.to_string()))?;
    write_padding(writer, payload.len() as u64)
}

/// Empacota os arquivos da machine em `<archive_path>.part` e publica atomicamente.
pub fn write_archive(
    archive_path: &Path,
    mut manifest: Manifest,
    disk_path: &Path,
    seed_path: &Path,
    key_path: &Path,
    pubkey_path: &Path,
    cancelled: Option<&AtomicBool>,
) -> Result<(), RpcError> {
    let zstd = zstd_binary()?;
    let sources = [
        SourceFile {
            name: DISK_NAME,
            path: disk_path.to_path_buf(),
        },
        SourceFile {
            name: SEED_NAME,
            path: seed_path.to_path_buf(),
        },
        SourceFile {
            name: KEY_NAME,
            path: key_path.to_path_buf(),
        },
        SourceFile {
            name: PUBKEY_NAME,
            path: pubkey_path.to_path_buf(),
        },
    ];
    for source in &sources {
        check_source(&source.path, source.name)?;
    }
    let parent = archive_path.parent().ok_or_else(|| {
        invalid_params(
            "Informe um caminho absoluto para o export.",
            archive_path.to_string_lossy(),
        )
    })?;
    if !parent.is_dir() {
        return Err(invalid_params(
            "O diretório do export não existe.",
            parent.to_string_lossy(),
        ));
    }
    let part = PathBuf::from(format!("{}.part", archive_path.to_string_lossy()));
    let _ = fs::remove_file(&part);
    let out_file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&part)
        .map_err(|e| io_error("Não foi possível criar o arquivo de export.", e.to_string()))?;
    let out_clone = out_file
        .try_clone()
        .map_err(|e| io_error("Não foi possível criar o arquivo de export.", e.to_string()))?;
    drop(out_file);
    let mut child = Command::new(&zstd)
        .args(["-q", "-3", "-c"])
        .stdin(Stdio::piped())
        .stdout(Stdio::from(out_clone))
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| io_error("Não foi possível executar o zstd.", e.to_string()))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| io_error("Não foi possível abrir o stdin do zstd.", ""))?;
    let mut result: Result<(), RpcError> = (|| {
        let mut artifacts = Vec::new();
        for source in &sources {
            artifacts.push(write_file_entry(
                &mut stdin,
                source.name,
                &source.path,
                cancelled,
            )?);
        }
        manifest.format = FORMAT_ID.into();
        if manifest.created_at.is_empty() {
            manifest.created_at = now_iso();
        }
        manifest.artifacts = artifacts;
        let payload = serde_json::to_vec_pretty(&manifest)
            .map_err(|e| io_error("Não foi possível serializar o manifesto.", e.to_string()))?;
        write_bytes_entry(&mut stdin, MANIFEST_NAME, &payload)?;
        stdin
            .write_all(&[0u8; 1024])
            .map_err(|e| io_error("Falha ao finalizar o tar.", e.to_string()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    drop(stdin);
    let status = child.wait();
    if result.is_ok() {
        match status {
            Ok(s) if s.success() => {}
            Ok(s) => {
                let mut err = String::new();
                if let Some(mut f) = child.stderr.take() {
                    let _ = f.read_to_string(&mut err);
                }
                result = Err(io_error(
                    "Falha ao comprimir o arquivo de export.",
                    if err.trim().is_empty() {
                        format!("zstd {s}")
                    } else {
                        err.trim().to_string()
                    },
                ));
            }
            Err(e) => result = Err(io_error("Falha ao aguardar o zstd.", e.to_string())),
        }
    }
    let _ = child.stderr.take();
    if let Err(err) = result {
        let _ = fs::remove_file(&part);
        if err.code == podstack_protocol::codes::PODSTACK_CANCELLED {
            return Err(crate::error::cancelled("Exportação cancelada."));
        }
        return Err(err);
    }
    {
        let f = File::open(&part)
            .map_err(|e| io_error("Não foi possível abrir o pacote gerado.", e.to_string()))?;
        f.sync_all()
            .map_err(|e| io_error("Não foi possível sincronizar o pacote.", e.to_string()))?;
    }
    crate::util::set_mode(&part, 0o600);
    fs::rename(&part, archive_path).map_err(|e| {
        io_error(
            "Não foi possível finalizar o arquivo de export.",
            e.to_string(),
        )
    })?;
    Ok(())
}

fn parse_octal(bytes: &[u8]) -> Option<u64> {
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.trim_matches(|c| c == '\0' || c == ' ');
    if trimmed.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(trimmed, 8).ok()
}

struct TarEntry {
    name: String,
    size: u64,
}

fn read_exact_or_eof<R: Read>(reader: &mut R, buf: &mut [u8]) -> Result<bool, RpcError> {
    let mut filled = 0usize;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => {
                return if filled == 0 {
                    Ok(false)
                } else {
                    Err(io_error("O arquivo de machine está truncado.", "tar"))
                }
            }
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                return Err(io_error(
                    "O arquivo de machine está corrompido.",
                    e.to_string(),
                ))
            }
        }
    }
    Ok(true)
}

fn read_tar_header<R: Read>(reader: &mut R) -> Result<Option<TarEntry>, RpcError> {
    let mut header = [0u8; 512];
    if !read_exact_or_eof(reader, &mut header)? {
        return Ok(None);
    }
    if header.iter().all(|b| *b == 0) {
        return Ok(None);
    }
    // checksum
    let expected = parse_octal(&header[148..156]).ok_or_else(|| {
        io_error(
            "O arquivo de machine está corrompido.",
            "checksum tar inválido",
        )
    })?;
    let mut sum = 0u64;
    for (i, b) in header.iter().enumerate() {
        if (148..156).contains(&i) {
            sum += b' ' as u64;
        } else {
            sum += *b as u64;
        }
    }
    if sum != expected {
        return Err(io_error(
            "O arquivo de machine está corrompido.",
            "checksum tar não confere",
        ));
    }
    let magic = &header[257..263];
    if magic != b"ustar\0" && magic != b"ustar " {
        return Err(invalid_params(
            "O arquivo de machine não é um tar válido.",
            "",
        ));
    }
    let typeflag = header[156];
    if typeflag != b'0' && typeflag != 0 {
        return Err(invalid_params(
            "O arquivo de machine contém uma entrada não regular.",
            format!("typeflag={}", typeflag as char),
        ));
    }
    let link = &header[157..257];
    if link.iter().any(|b| *b != 0) {
        return Err(invalid_params("O arquivo de machine contém um link.", ""));
    }
    let name_end = header[..100].iter().position(|b| *b == 0).unwrap_or(100);
    let name = String::from_utf8_lossy(&header[..name_end]).into_owned();
    let prefix_end = header[345..500].iter().position(|b| *b == 0).unwrap_or(155);
    let prefix = String::from_utf8_lossy(&header[345..345 + prefix_end]).into_owned();
    let full_name = if prefix.is_empty() {
        name
    } else {
        format!("{prefix}/{name}")
    };
    let size = parse_octal(&header[124..136]).ok_or_else(|| {
        io_error(
            "O arquivo de machine está corrompido.",
            "tamanho tar inválido",
        )
    })?;
    Ok(Some(TarEntry {
        name: full_name,
        size,
    }))
}

fn validate_entry_name(name: &str) -> Result<(), RpcError> {
    if name.is_empty()
        || name.contains('\0')
        || name.starts_with('/')
        || name.split('/').any(|c| c == ".." || c.is_empty())
    {
        return Err(invalid_params(
            "O arquivo de machine contém uma entrada inválida.",
            name,
        ));
    }
    Ok(())
}

/// Extrai e valida o pacote em `staging_dir`, devolvendo manifesto e paths.
pub fn extract_archive(
    archive_path: &Path,
    staging_dir: &Path,
    cancelled: Option<&AtomicBool>,
) -> Result<(Manifest, ArchivePaths), RpcError> {
    let meta = archive_path.symlink_metadata().map_err(|_| {
        invalid_params(
            "Informe um arquivo de machine existente.",
            archive_path.to_string_lossy(),
        )
    })?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(invalid_params(
            "Informe um arquivo de machine existente.",
            archive_path.to_string_lossy(),
        ));
    }
    ensure_private_dir(staging_dir).map_err(|e| {
        io_error(
            "Diretório temporário do import indisponível.",
            e.to_string(),
        )
    })?;
    let zstd = zstd_binary()?;
    let mut child = Command::new(&zstd)
        .args(["-q", "-d", "-c"])
        .arg(archive_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| io_error("Não foi possível executar o zstd.", e.to_string()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io_error("Não foi possível ler o arquivo de machine.", ""))?;
    let mut reader = BufReader::new(stdout);
    let result = extract_stream(&mut reader, staging_dir, cancelled);
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait();
    match result {
        Err(err) => {
            if err.code == podstack_protocol::codes::PODSTACK_CANCELLED {
                return Err(crate::error::cancelled("Importação cancelada."));
            }
            Err(err)
        }
        Ok(value) => match status {
            Ok(s) if s.success() => Ok(value),
            Ok(s) => {
                let mut err = String::new();
                if let Some(mut f) = child.stderr.take() {
                    let _ = f.read_to_string(&mut err);
                }
                Err(io_error(
                    "Não foi possível ler o arquivo de machine.",
                    if err.trim().is_empty() {
                        format!("zstd {s}")
                    } else {
                        err.trim().to_string()
                    },
                ))
            }
            Err(e) => Err(io_error("Falha ao aguardar o zstd.", e.to_string())),
        },
    }
}

#[derive(Debug, Clone)]
pub struct ArchivePaths {
    pub directory: PathBuf,
    pub disk_path: PathBuf,
    pub seed_path: PathBuf,
    pub ssh_key_path: PathBuf,
    pub ssh_public_key_path: PathBuf,
}

fn extract_stream<R: Read>(
    reader: &mut R,
    staging_dir: &Path,
    cancelled: Option<&AtomicBool>,
) -> Result<(Manifest, ArchivePaths), RpcError> {
    let allowed = [DISK_NAME, SEED_NAME, KEY_NAME, PUBKEY_NAME, MANIFEST_NAME];
    let mut seen: Vec<String> = Vec::new();
    let mut hashes: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    let mut sizes: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    let mut manifest_payload: Vec<u8> = Vec::new();
    let mut entries = 0usize;
    let mut total_declared = 0u64;
    loop {
        if let Some(c) = cancelled {
            if c.load(Ordering::Relaxed) {
                return Err(crate::error::cancelled("Importação cancelada."));
            }
        }
        let Some(entry) = read_tar_header(reader)? else {
            break;
        };
        entries += 1;
        if entries > MAX_ENTRIES {
            return Err(invalid_params(
                "O arquivo de machine tem entradas demais.",
                entries.to_string(),
            ));
        }
        validate_entry_name(&entry.name)?;
        if !allowed.contains(&entry.name.as_str()) || seen.contains(&entry.name) {
            return Err(invalid_params(
                "O arquivo de machine contém uma entrada inválida.",
                &entry.name,
            ));
        }
        if entry.size > MAX_ARTIFACT_BYTES {
            return Err(invalid_params(
                "O arquivo de machine tem um tamanho inválido.",
                &entry.name,
            ));
        }
        total_declared = total_declared.saturating_add(entry.size);
        if total_declared > MAX_TOTAL_BYTES {
            return Err(invalid_params(
                "O arquivo de machine excede o tamanho máximo.",
                "",
            ));
        }
        seen.push(entry.name.clone());
        if entry.name == MANIFEST_NAME && entry.size > MAX_MANIFEST_BYTES as u64 {
            return Err(invalid_params(
                "O manifesto da machine é grande demais.",
                "",
            ));
        }
        let mut hasher = Sha256::new();
        let out_path = staging_dir.join(&entry.name);
        let mut out_file = if entry.name != MANIFEST_NAME {
            Some(
                OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .mode(0o600)
                    .open(&out_path)
                    .map_err(|e| {
                        io_error(
                            "Não foi possível extrair um arquivo da machine.",
                            e.to_string(),
                        )
                    })?,
            )
        } else {
            None
        };
        let mut remaining = entry.size;
        let mut buf = vec![0u8; CHUNK];
        while remaining > 0 {
            if let Some(c) = cancelled {
                if c.load(Ordering::Relaxed) {
                    return Err(crate::error::cancelled("Importação cancelada."));
                }
            }
            let to_read = remaining.min(buf.len() as u64) as usize;
            let n = reader
                .read(&mut buf[..to_read])
                .map_err(|e| io_error("O arquivo de machine está corrompido.", e.to_string()))?;
            if n == 0 {
                return Err(io_error("O arquivo de machine está truncado.", &entry.name));
            }
            hasher.update(&buf[..n]);
            if let Some(file) = out_file.as_mut() {
                file.write_all(&buf[..n]).map_err(|e| {
                    io_error(
                        "Não foi possível extrair um arquivo da machine.",
                        e.to_string(),
                    )
                })?;
            } else {
                manifest_payload.extend_from_slice(&buf[..n]);
            }
            remaining -= n as u64;
        }
        if let Some(mut file) = out_file {
            file.flush().map_err(|e| {
                io_error(
                    "Não foi possível extrair um arquivo da machine.",
                    e.to_string(),
                )
            })?;
        }
        let pad = (512 - (entry.size % 512)) % 512;
        if pad > 0 {
            let mut pad_buf = vec![0u8; pad as usize];
            if !read_exact_or_eof(reader, &mut pad_buf)? {
                return Err(io_error("O arquivo de machine está truncado.", &entry.name));
            }
        }
        hashes.insert(entry.name.clone(), hex(&hasher.finalize()));
        sizes.insert(entry.name.clone(), entry.size);
    }
    for expected in &allowed {
        if !seen.iter().any(|s| s == expected) {
            return Err(invalid_params(
                "O arquivo de machine está incompleto.",
                *expected,
            ));
        }
    }
    let manifest: Manifest = serde_json::from_slice(&manifest_payload)
        .map_err(|e| invalid_params("O manifesto da machine é inválido.", e.to_string()))?;
    manifest.validate()?;
    let mut declared: Vec<String> = Vec::new();
    for artifact in &manifest.artifacts {
        if !allowed.contains(&artifact.path.as_str())
            || artifact.path == MANIFEST_NAME
            || declared.contains(&artifact.path)
        {
            return Err(invalid_params(
                "O manifesto lista um artefato inválido.",
                &artifact.path,
            ));
        }
        declared.push(artifact.path.clone());
        let expected_size = sizes.get(&artifact.path).copied().unwrap_or(0);
        let expected_hash = hashes.get(&artifact.path).cloned().unwrap_or_default();
        if expected_size != artifact.size as u64
            || !expected_hash.eq_ignore_ascii_case(&artifact.sha256)
        {
            return Err(io_error(
                "O checksum de um arquivo da machine não confere.",
                &artifact.path,
            ));
        }
    }
    let required = [DISK_NAME, SEED_NAME, KEY_NAME, PUBKEY_NAME];
    if declared.len() != required.len() || !required.iter().all(|r| declared.iter().any(|d| d == r))
    {
        return Err(invalid_params(
            "O manifesto não descreve todos os arquivos da machine.",
            "",
        ));
    }
    let paths = ArchivePaths {
        directory: staging_dir.to_path_buf(),
        disk_path: staging_dir.join(DISK_NAME),
        seed_path: staging_dir.join(SEED_NAME),
        ssh_key_path: staging_dir.join(KEY_NAME),
        ssh_public_key_path: staging_dir.join(PUBKEY_NAME),
    };
    let _ = has_control_chars;
    let _ = valid_machine_name;
    let _ = atomic_write;
    Ok((manifest, paths))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn fixture_files(dir: &Path) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        let disk = dir.join("disk.qcow2");
        let seed = dir.join("seed.iso");
        let key = dir.join("id_ed25519");
        let pubkey = dir.join("id_ed25519.pub");
        fs::write(&disk, b"disco-qcow2-conteudo").unwrap();
        fs::write(&seed, b"seed-iso-bytes").unwrap();
        fs::write(&key, b"private-key-should-not-leak").unwrap();
        fs::write(&pubkey, b"ssh-ed25519 AAAA test").unwrap();
        (disk, seed, key, pubkey)
    }

    fn manifest() -> Manifest {
        Manifest {
            format: FORMAT_ID.into(),
            created_at: now_iso(),
            name: "dev".into(),
            distro: "ubuntu".into(),
            distro_version: "24.04".into(),
            arch: "amd64".into(),
            cpus: 2,
            memory_bytes: 4 * 1024 * 1024 * 1024,
            disk_bytes: 20 * 1024 * 1024 * 1024,
            ssh_user: "podstack".into(),
            isolated: false,
            isolate_network: false,
            forward_ssh_agent: false,
            artifacts: Vec::new(),
        }
    }

    #[test]
    fn archive_roundtrip_and_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let (disk, seed, key, pubkey) = fixture_files(dir.path());
        let archive = dir.path().join("machine.tar.zst");
        write_archive(&archive, manifest(), &disk, &seed, &key, &pubkey, None).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&archive).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let stage = dir.path().join("stage");
        let (m, paths) = extract_archive(&archive, &stage, None).unwrap();
        assert_eq!(m.name, "dev");
        assert_eq!(fs::read(&paths.disk_path).unwrap(), b"disco-qcow2-conteudo");
        assert_eq!(fs::read(&paths.seed_path).unwrap(), b"seed-iso-bytes");
        assert_eq!(
            fs::read(&paths.ssh_key_path).unwrap(),
            b"private-key-should-not-leak"
        );
        assert_eq!(
            fs::read(&paths.ssh_public_key_path).unwrap(),
            b"ssh-ed25519 AAAA test"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&paths.ssh_key_path)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn rejects_tar_path_traversal_and_links() {
        let dir = tempfile::tempdir().unwrap();
        let stage = dir.path().join("stage");
        // Tar com entrada `../evil` (nome no header).
        let mut raw = Vec::new();
        write_tar_header(&mut raw, "../evil", 0, 0).unwrap();
        raw.extend_from_slice(&[0u8; 1024]);
        let mut cursor = Cursor::new(raw);
        let err = extract_stream(&mut cursor, &stage, None).unwrap_err();
        assert_eq!(err.code, podstack_protocol::codes::JSONRPC_INVALID_PARAMS);
        // Symlink (typeflag 2).
        let mut raw = Vec::new();
        let mut header = [0u8; 512];
        header[..4].copy_from_slice(b"disk");
        header[100..108].copy_from_slice(&octal_field(0o600, 8));
        header[108..116].copy_from_slice(&octal_field(0, 8));
        header[116..124].copy_from_slice(&octal_field(0, 8));
        header[124..136].copy_from_slice(&octal_field(0, 12));
        header[136..148].copy_from_slice(&octal_field(0, 12));
        for b in &mut header[148..156] {
            *b = b' ';
        }
        header[156] = b'2';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        let sum: u32 = header.iter().map(|b| *b as u32).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        raw.extend_from_slice(&header);
        raw.extend_from_slice(&[0u8; 1024]);
        let mut cursor = Cursor::new(raw);
        let err = extract_stream(&mut cursor, &stage, None).unwrap_err();
        assert_eq!(err.code, podstack_protocol::codes::JSONRPC_INVALID_PARAMS);
    }

    #[test]
    fn manifest_validation_and_checksum_mismatch() {
        let mut m = manifest();
        m.format = "other/1".into();
        assert!(m.validate().is_err());
        let mut m = manifest();
        m.cpus = 0;
        assert!(m.validate().is_err());
        let dir = tempfile::tempdir().unwrap();
        let (disk, seed, key, pubkey) = fixture_files(dir.path());
        let archive = dir.path().join("a.tar.zst");
        write_archive(&archive, manifest(), &disk, &seed, &key, &pubkey, None).unwrap();
        // Corrompe o pacote: não deve extrair com sucesso.
        let bytes = fs::read(&archive).unwrap();
        let mut corrupt = bytes.clone();
        let mid = corrupt.len() / 2;
        corrupt[mid] ^= 0xff;
        let bad = dir.path().join("bad.tar.zst");
        fs::write(&bad, corrupt).unwrap();
        let stage = dir.path().join("stage2");
        assert!(extract_archive(&bad, &stage, None).is_err());
    }
}
