// SPDX-License-Identifier: GPL-3.0-or-later
//! Operações de arquivo/tar/zstd no host: contexto de build, export/import de
//! volumes `.tar.zst`, cópia de diretórios (clone/import-host) e tar de
//! arquivos do container.

use crate::util::{
    coded_error, has_traversal, internal_error, invalid_params_detail, normalize_entry_name,
    timestamp_from_value, HandlerResult,
};
use podstack_protocol::codes;
use serde_json::Value;
use std::fs::{self, File};
use std::io::{self, Cursor, Read};
use std::os::unix::fs::{symlink, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

pub const MAX_BUILD_CONTEXT_BYTES: u64 = 512 * 1024 * 1024;
const MAX_SINGLE_ARCHIVE_READ: u64 = 512 * 1024 * 1024;
/// Limites de importação de volume (`.tar.zst`) contra zip-bombs.
pub const MAX_IMPORT_ENTRIES: usize = 100_000;
pub const MAX_IMPORT_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;

pub fn io_error(context: &str, err: io::Error) -> podstack_protocol::RpcError {
    coded_error(
        codes::JSONRPC_INTERNAL_ERROR,
        "PODSTACK_IO_ERROR",
        context,
        Some(err.to_string()),
        None,
        false,
    )
}

pub fn archive_error(context: &str, err: impl std::fmt::Display) -> podstack_protocol::RpcError {
    coded_error(
        codes::JSONRPC_INTERNAL_ERROR,
        "PODSTACK_ARCHIVE_ERROR",
        context,
        Some(err.to_string()),
        None,
        false,
    )
}

/// Valida um mountpoint vindo do inspect (caminho absoluto, sem `..`, diretório existente).
pub fn validate_mountpoint(raw: &str, label: &str) -> HandlerResult<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(internal_error(format!("{label} não tem mountpoint."), None));
    }
    if has_traversal(trimmed) {
        return Err(invalid_params_detail(
            "Caminho do volume inválido.",
            trimmed,
        ));
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err(invalid_params_detail(
            "Caminho do volume precisa ser absoluto.",
            trimmed,
        ));
    }
    let metadata = fs::symlink_metadata(&path).map_err(|err| {
        coded_error(
            codes::JSONRPC_INTERNAL_ERROR,
            "PODSTACK_IO_ERROR",
            format!("Não foi possível acessar o mountpoint do volume ({label})."),
            Some(format!("{trimmed}: {err}")),
            None,
            false,
        )
    })?;
    if !metadata.is_dir() {
        return Err(coded_error(
            codes::JSONRPC_INTERNAL_ERROR,
            "PODSTACK_IO_ERROR",
            "O mountpoint do volume não é um diretório.",
            Some(trimmed.to_string()),
            None,
            false,
        ));
    }
    Ok(path)
}

fn should_skip_git(relative: &Path) -> bool {
    let rel = relative.to_string_lossy();
    rel == ".git" || rel.starts_with(".git/") || rel.contains("/.git/")
}

fn sorted_children(dir: &Path) -> io::Result<Vec<(PathBuf, String)>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        entries.push((entry.path(), name));
    }
    entries.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(entries)
}

fn context_estimate(dir: &Path, relative: &Path, total: &mut u64) -> io::Result<()> {
    if should_skip_git(relative) {
        return Ok(());
    }
    let metadata = match fs::symlink_metadata(dir) {
        Ok(metadata) => metadata,
        Err(_) => return Ok(()),
    };
    if metadata.file_type().is_symlink() {
        return Ok(());
    }
    *total = total.saturating_add(1024);
    if metadata.is_file() {
        *total = total.saturating_add(metadata.len());
        return Ok(());
    }
    if metadata.is_dir() {
        for (path, name) in sorted_children(dir)? {
            let next = if relative.as_os_str().is_empty() {
                PathBuf::from(&name)
            } else {
                relative.join(&name)
            };
            context_estimate(&path, &next, total)?;
        }
    }
    Ok(())
}

fn append_context_entry(
    builder: &mut tar::Builder<Vec<u8>>,
    path: &Path,
    relative: &Path,
) -> HandlerResult<()> {
    if should_skip_git(relative) {
        return Ok(());
    }
    let metadata = fs::symlink_metadata(path)
        .map_err(|err| io_error("Falha ao ler o contexto de build.", err))?;
    if metadata.file_type().is_symlink() {
        return Ok(());
    }
    let name = relative.to_string_lossy().replace('\\', "/");
    let mtime = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if metadata.is_dir() {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Directory);
        header.set_size(0);
        header.set_mode(0o755);
        header.set_mtime(mtime);
        header.set_cksum();
        builder
            .append_data(&mut header, format!("{name}/"), io::empty())
            .map_err(|err| archive_error("Falha ao montar o contexto de build.", err))?;
        for (child_path, child_name) in sorted_children(path)
            .map_err(|err| io_error("Falha ao ler o contexto de build.", err))?
        {
            let child_relative = relative.join(&child_name);
            append_context_entry(builder, &child_path, &child_relative)?;
        }
        return Ok(());
    }
    if metadata.is_file() {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(metadata.len());
        header.set_mode(0o644);
        header.set_mtime(mtime);
        header.set_cksum();
        let file = File::open(path)
            .map_err(|err| io_error("Falha ao ler arquivo do contexto de build.", err))?;
        builder
            .append_data(&mut header, name, file)
            .map_err(|err| archive_error("Falha ao montar o contexto de build.", err))?;
    }
    Ok(())
}

/// Empacota o diretório de contexto em tar (pula `.git` e symlinks, perms normalizadas).
pub fn build_context_tar(context_path: &str) -> HandlerResult<Vec<u8>> {
    let root = PathBuf::from(context_path);
    let metadata = fs::metadata(&root).map_err(|err| {
        invalid_params_detail(
            "Diretório de contexto inválido.",
            format!("{context_path}: {err}"),
        )
    })?;
    if !metadata.is_dir() {
        return Err(invalid_params_detail(
            "O contexto de build não é um diretório.",
            context_path,
        ));
    }
    let mut estimate = 65_536u64;
    context_estimate(&root, Path::new(""), &mut estimate)
        .map_err(|err| io_error("Falha ao estimar o contexto de build.", err))?;
    if estimate > MAX_BUILD_CONTEXT_BYTES {
        return Err(coded_error(
            codes::PODSTACK_VALIDATION,
            "PODSTACK_CONTEXT_TOO_LARGE",
            "O contexto de build excede 512 MB.",
            Some(estimate.to_string()),
            None,
            false,
        ));
    }
    let mut builder = tar::Builder::new(Vec::new());
    builder.follow_symlinks(false);
    for (path, name) in
        sorted_children(&root).map_err(|err| io_error("Falha ao ler o contexto de build.", err))?
    {
        append_context_entry(&mut builder, &path, Path::new(&name))?;
    }
    builder
        .into_inner()
        .map_err(|err| archive_error("Falha ao montar o contexto de build.", err))
}

/// Entrada de tar exposta por `containers.files.list`.
#[derive(Debug, Clone)]
pub struct TarEntry {
    pub name: String,
    pub size: u64,
    pub directory: bool,
    pub mode: String,
    pub modified: String,
}

pub fn list_tar_entries(bytes: &[u8]) -> HandlerResult<Vec<TarEntry>> {
    let mut archive = tar::Archive::new(Cursor::new(bytes));
    let entries = archive
        .entries()
        .map_err(|err| archive_error("Falha ao abrir o tar do container.", err))?;
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| archive_error("Falha ao ler o tar do container.", err))?;
        let path = entry
            .path()
            .map_err(|err| archive_error("Falha ao ler o tar do container.", err))?
            .to_string_lossy()
            .into_owned();
        let name = normalize_entry_name(&path);
        if name.is_empty() || name == "." {
            continue;
        }
        let entry_type = entry.header().entry_type();
        let directory = entry_type.is_dir();
        let size = entry.size();
        let mode_bits = entry.header().mode().unwrap_or(0) & 0o7777;
        let mtime = entry.header().mtime().unwrap_or(0) as i64;
        let modified = timestamp_from_value(Some(&Value::Number(mtime.into())));
        out.push(TarEntry {
            name,
            size,
            directory,
            mode: format!("{mode_bits:04o}"),
            modified,
        });
    }
    Ok(out)
}

/// Monta um tar com um único arquivo regular (usado no upload de arquivos).
pub fn build_single_file_tar(entry_name: &str, data: &[u8], mtime: u64) -> HandlerResult<Vec<u8>> {
    let mut builder = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_size(data.len() as u64);
    header.set_mode(0o644);
    header.set_mtime(mtime);
    header.set_cksum();
    builder
        .append_data(&mut header, entry_name, Cursor::new(data))
        .map_err(|err| archive_error("Falha ao montar o tar de upload.", err))?;
    builder
        .into_inner()
        .map_err(|err| archive_error("Falha ao montar o tar de upload.", err))
}

/// Extrai o primeiro arquivo que casa com `wanted` de um tar em memória.
pub fn extract_single_file(bytes: &[u8], wanted: &str) -> HandlerResult<Option<(String, Vec<u8>)>> {
    let normalized = normalize_entry_name(wanted);
    let base_name = Path::new(&normalized)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| normalized.clone());
    let mut archive = tar::Archive::new(Cursor::new(bytes));
    let entries = archive
        .entries()
        .map_err(|err| archive_error("Falha ao abrir o tar do container.", err))?;
    for entry in entries {
        let entry = entry.map_err(|err| archive_error("Falha ao ler o tar do container.", err))?;
        if entry.header().entry_type().is_dir() {
            continue;
        }
        let path = entry
            .path()
            .map_err(|err| archive_error("Falha ao ler o tar do container.", err))?
            .to_string_lossy()
            .into_owned();
        let name = normalize_entry_name(&path);
        let matches =
            name == normalized || name == base_name || name.ends_with(&format!("/{base_name}"));
        if !matches {
            continue;
        }
        if entry.size() > MAX_SINGLE_ARCHIVE_READ {
            return Err(internal_error(
                "Arquivo do container excede o limite de leitura.",
                Some(entry.size().to_string()),
            ));
        }
        let mut data = Vec::new();
        let mut handle = entry;
        handle
            .read_to_end(&mut data)
            .map_err(|err| archive_error("Falha ao extrair o arquivo do container.", err))?;
        return Ok(Some((name, data)));
    }
    Ok(None)
}

fn append_dir_entry(
    builder: &mut tar::Builder<zstd::stream::write::Encoder<'static, File>>,
    path: &Path,
    relative: &str,
) -> HandlerResult<()> {
    let metadata =
        fs::symlink_metadata(path).map_err(|err| io_error("Falha ao ler o volume.", err))?;
    if metadata.file_type().is_symlink() {
        // Symlinks são ignorados na exportação (mesma regra do daemon C++).
        return Ok(());
    }
    let mtime = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if metadata.is_dir() {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Directory);
        header.set_size(0);
        header.set_mode(0o755);
        header.set_mtime(mtime);
        header.set_cksum();
        builder
            .append_data(&mut header, format!("{relative}/"), io::empty())
            .map_err(|err| archive_error("Falha ao montar o arquivo do volume.", err))?;
        for (child_path, child_name) in
            sorted_children(path).map_err(|err| io_error("Falha ao ler o volume.", err))?
        {
            let child_relative = if relative.is_empty() {
                child_name
            } else {
                format!("{relative}/{child_name}")
            };
            append_dir_entry(builder, &child_path, &child_relative)?;
        }
        return Ok(());
    }
    if metadata.is_file() {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(metadata.len());
        header.set_mode(0o644);
        header.set_mtime(mtime);
        header.set_cksum();
        let file = File::open(path).map_err(|err| io_error("Falha ao ler o volume.", err))?;
        builder
            .append_data(&mut header, relative, file)
            .map_err(|err| archive_error("Falha ao montar o arquivo do volume.", err))?;
    }
    Ok(())
}

/// Exporta o conteúdo do mountpoint para `.tar.zst` (zstd nível 3), gravando
/// em temporário irmão `0600` e publicando com rename atômico só no sucesso.
pub fn export_dir_tar_zstd(root: &Path, destination: &Path) -> HandlerResult<()> {
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if parent != Path::new(".") {
        fs::create_dir_all(parent)
            .map_err(|err| io_error("Não foi possível criar o diretório de destino.", err))?;
    }
    let file_name = destination
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "volume.tar.zst".to_string());
    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        ".{file_name}.podstack-tmp-{}-{seq}",
        std::process::id()
    ));
    let result: HandlerResult<()> = (|| {
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|err| io_error("Não foi possível criar o arquivo do volume.", err))?;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        let encoder = zstd::stream::write::Encoder::new(file, 3)
            .map_err(|err| archive_error("Falha ao inicializar o compressor zstd.", err))?;
        let mut builder = tar::Builder::new(encoder);
        builder.follow_symlinks(false);
        for (path, name) in
            sorted_children(root).map_err(|err| io_error("Falha ao ler o volume.", err))?
        {
            append_dir_entry(&mut builder, &path, &name)?;
        }
        let encoder = builder
            .into_inner()
            .map_err(|err| archive_error("Falha ao finalizar o tar do volume.", err))?;
        let mut file = encoder
            .finish()
            .map_err(|err| archive_error("Falha ao finalizar o zstd do volume.", err))?;
        use std::io::Write;
        file.flush()
            .map_err(|err| io_error("Não foi possível finalizar o arquivo do volume.", err))?;
        file.sync_all()
            .map_err(|err| io_error("Não foi possível sincronizar o arquivo do volume.", err))?;
        Ok(())
    })();
    if let Err(err) = result {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    if let Err(err) = fs::rename(&tmp, destination) {
        let _ = fs::remove_file(&tmp);
        return Err(io_error(
            "Não foi possível finalizar o arquivo do volume.",
            err,
        ));
    }
    Ok(())
}

fn ensure_safe_volume_dirs(root: &Path, components: &[&str]) -> HandlerResult<PathBuf> {
    let mut current = root.to_path_buf();
    for component in components {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(invalid_params_detail(
                        "Symlink existente no volume não é permitido.",
                        component.to_string(),
                    ));
                }
                if !meta.is_dir() {
                    return Err(invalid_params_detail(
                        "Conflito: componente existente no volume não é diretório.",
                        component.to_string(),
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(&current)
                    .map_err(|err| io_error("Não foi possível criar diretório no volume.", err))?;
                let _ = fs::set_permissions(&current, fs::Permissions::from_mode(0o755));
            }
            Err(err) => return Err(io_error("Falha ao inspecionar o volume.", err)),
        }
    }
    Ok(current)
}

/// Extrai `.tar.zst` no mountpoint rejeitando caminhos absolutos, `..`,
/// symlinks/hardlinks e symlinks já existentes no volume; arquivos são
/// gravados em temporário irmão e publicados com rename atômico.
pub fn import_tar_zstd_into(root: &Path, source: &Path) -> HandlerResult<()> {
    import_tar_zstd_into_limits(root, source, MAX_IMPORT_ENTRIES, MAX_IMPORT_TOTAL_BYTES)
}

pub(crate) fn import_tar_zstd_into_limits(
    root: &Path,
    source: &Path,
    max_entries: usize,
    max_total_bytes: u64,
) -> HandlerResult<()> {
    let root = fs::canonicalize(root)
        .map_err(|err| io_error("Não foi possível resolver o mountpoint do volume.", err))?;
    let file = File::open(source).map_err(|err| {
        coded_error(
            codes::JSONRPC_INTERNAL_ERROR,
            "PODSTACK_IO_ERROR",
            "Não foi possível abrir o arquivo do volume.",
            Some(format!("{}: {err}", source.display())),
            None,
            false,
        )
    })?;
    let decoder = zstd::stream::read::Decoder::new(file)
        .map_err(|err| archive_error("Falha ao abrir o arquivo do volume.", err))?;
    let mut archive = tar::Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|err| archive_error("Falha ao abrir o arquivo do volume.", err))?;
    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut entry_count = 0usize;
    let mut total_bytes = 0u64;
    for entry in entries {
        let mut entry =
            entry.map_err(|err| archive_error("Falha ao ler o arquivo do volume.", err))?;
        entry_count += 1;
        if entry_count > max_entries {
            return Err(invalid_params_detail(
                "O arquivo excede o limite de entradas da importação de volume.",
                max_entries.to_string(),
            ));
        }
        let raw_path = entry
            .path()
            .map_err(|err| archive_error("Falha ao ler o arquivo do volume.", err))?
            .to_string_lossy()
            .into_owned();
        if raw_path.chars().any(|c| c.is_control()) {
            return Err(invalid_params_detail(
                "O arquivo contém caminhos inseguros.",
                raw_path,
            ));
        }
        let relative = normalize_entry_name(&raw_path);
        if relative.is_empty() || relative == "." {
            continue;
        }
        if raw_path.starts_with('/') || relative.starts_with('/') || has_traversal(&relative) {
            return Err(invalid_params_detail(
                "O arquivo contém caminhos inseguros.",
                relative,
            ));
        }
        let components: Vec<&str> = relative
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        if components.is_empty()
            || components
                .iter()
                .any(|part| *part == "." || *part == ".." || part.contains('\0'))
        {
            return Err(invalid_params_detail(
                "O arquivo contém caminhos inseguros.",
                relative,
            ));
        }
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return Err(invalid_params_detail(
                "Symlinks e hardlinks não são suportados na importação.",
                relative,
            ));
        }
        if entry_type.is_dir() {
            let dir_components = &components[..];
            let target = root.join(dir_components.join("/"));
            if let Ok(meta) = fs::symlink_metadata(&target) {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(invalid_params_detail(
                        "Symlink ou conflito no diretório de destino do volume.",
                        relative,
                    ));
                }
            }
            ensure_safe_volume_dirs(&root, dir_components)?;
            continue;
        }
        if !entry_type.is_file() {
            continue;
        }
        let parent_components = &components[..components.len() - 1];
        let parent = ensure_safe_volume_dirs(&root, parent_components)?;
        let target = parent.join(components[components.len() - 1]);
        if let Ok(meta) = fs::symlink_metadata(&target) {
            if meta.file_type().is_symlink() {
                return Err(invalid_params_detail(
                    "Symlink existente no destino do volume.",
                    relative,
                ));
            }
            if meta.is_dir() {
                return Err(invalid_params_detail(
                    "Conflito: arquivo do tar sobre diretório existente.",
                    relative,
                ));
            }
        }
        let declared_size = entry.size();
        if total_bytes.saturating_add(declared_size) > max_total_bytes {
            return Err(invalid_params_detail(
                "O arquivo excede o limite de bytes descompactados da importação de volume.",
                max_total_bytes.to_string(),
            ));
        }
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".podstack-import-{}-{seq}.tmp", std::process::id()));
        let remaining_budget = max_total_bytes.saturating_sub(total_bytes);
        let mut written = 0u64;
        let write_result: HandlerResult<()> = (|| {
            use std::io::Write;
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)
                .map_err(|err| io_error("Não foi possível escrever o arquivo no volume.", err))?;
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let n = entry
                    .read(&mut buf)
                    .map_err(|err| archive_error("Falha ao extrair o volume.", err))?;
                if n == 0 {
                    break;
                }
                if (n as u64) > remaining_budget.saturating_sub(written) {
                    return Err(invalid_params_detail(
                        "O arquivo excede o limite de bytes descompactados da importação de volume.",
                        max_total_bytes.to_string(),
                    ));
                }
                output.write_all(&buf[..n]).map_err(|err| {
                    io_error("Não foi possível escrever o arquivo no volume.", err)
                })?;
                written += n as u64;
            }
            output
                .flush()
                .map_err(|err| io_error("Não foi possível finalizar o arquivo no volume.", err))?;
            output.sync_all().map_err(|err| {
                io_error("Não foi possível sincronizar o arquivo no volume.", err)
            })?;
            Ok(())
        })();
        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        total_bytes = total_bytes.saturating_add(written);
        if let Err(err) = fs::rename(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(io_error(
                "Não foi possível finalizar o arquivo no volume.",
                err,
            ));
        }
    }
    Ok(())
}

/// Copia recursivamente o conteúdo de `source` para dentro de `destination`.
pub fn copy_dir_contents(source: &Path, destination: &Path) -> HandlerResult<()> {
    fs::create_dir_all(destination)
        .map_err(|err| io_error("Não foi possível criar o diretório de destino.", err))?;
    for (path, name) in sorted_children(source)
        .map_err(|err| io_error("Falha ao ler o diretório de origem.", err))?
    {
        let target = destination.join(&name);
        copy_entry(&path, &target)?;
    }
    Ok(())
}

fn copy_entry(source: &Path, destination: &Path) -> HandlerResult<()> {
    let metadata = fs::symlink_metadata(source)
        .map_err(|err| io_error("Falha ao ler o diretório de origem.", err))?;
    if metadata.file_type().is_symlink() {
        let link = fs::read_link(source)
            .map_err(|err| io_error("Falha ao ler symlink de origem.", err))?;
        let _ = fs::remove_file(destination);
        symlink(&link, destination)
            .map_err(|err| io_error("Não foi possível recriar symlink.", err))?;
        return Ok(());
    }
    if metadata.is_dir() {
        fs::create_dir_all(destination)
            .map_err(|err| io_error("Não foi possível criar diretório de destino.", err))?;
        for (path, name) in sorted_children(source)
            .map_err(|err| io_error("Falha ao ler o diretório de origem.", err))?
        {
            copy_entry(&path, &destination.join(&name))?;
        }
        let _ = fs::set_permissions(
            destination,
            fs::Permissions::from_mode(metadata.permissions().mode()),
        );
        return Ok(());
    }
    if metadata.is_file() {
        fs::copy(source, destination)
            .map_err(|err| io_error("Não foi possível copiar o arquivo.", err))?;
        let _ = fs::set_permissions(
            destination,
            fs::Permissions::from_mode(metadata.permissions().mode()),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tar_zstd(entries: &[(&str, tar::EntryType, &[u8])]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (name, kind, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(*kind);
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_mtime(0);
            if *kind == tar::EntryType::Link {
                header.set_link_name("../outside").unwrap();
            }
            header.set_cksum();
            builder
                .append_data(&mut header, *name, std::io::Cursor::new(data.to_vec()))
                .unwrap();
        }
        let tar_bytes = builder.into_inner().unwrap();
        let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), 3).unwrap();
        encoder.write_all(&tar_bytes).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn export_failure_preserves_existing_destination_and_cleans_temp() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("backup.tar.zst");
        fs::write(&dest, b"old-backup").unwrap();
        let missing_root = dir.path().join("does-not-exist");
        let err = export_dir_tar_zstd(&missing_root, &dest).unwrap_err();
        assert_eq!(
            err.data
                .as_ref()
                .and_then(|data| data.get("code"))
                .and_then(|code| code.as_str()),
            Some("PODSTACK_IO_ERROR")
        );
        assert_eq!(fs::read(&dest).unwrap(), b"old-backup");
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains("podstack-tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temporário vazou: {leftovers:?}");
    }

    #[test]
    fn import_rejects_existing_symlink_component_and_final_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("volume");
        let outside = dir.path().join("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let link = root.join("sub");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let archive = dir.path().join("evil.tar.zst");
        fs::write(
            &archive,
            tar_zstd(&[("sub/evil.txt", tar::EntryType::Regular, b"pwn")]),
        )
        .unwrap();
        let err = import_tar_zstd_into(&root, &archive).unwrap_err();
        assert_eq!(err.error_code(), "PODSTACK_INVALID_PARAMS");
        assert!(!outside.join("evil.txt").exists());

        let victim = outside.join("victim.txt");
        fs::write(&victim, b"old").unwrap();
        let final_link = root.join("target.txt");
        std::os::unix::fs::symlink(&victim, &final_link).unwrap();
        let archive2 = dir.path().join("evil2.tar.zst");
        fs::write(
            &archive2,
            tar_zstd(&[("target.txt", tar::EntryType::Regular, b"new")]),
        )
        .unwrap();
        let err = import_tar_zstd_into(&root, &archive2).unwrap_err();
        assert_eq!(err.error_code(), "PODSTACK_INVALID_PARAMS");
        assert_eq!(fs::read(&victim).unwrap(), b"old");
    }

    #[test]
    fn import_rejects_tar_symlink_and_hardlink_entries() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("volume");
        fs::create_dir_all(&root).unwrap();
        let symlink_archive = dir.path().join("symlink.tar.zst");
        fs::write(
            &symlink_archive,
            tar_zstd(&[("link", tar::EntryType::Symlink, b"")]),
        )
        .unwrap();
        let err = import_tar_zstd_into(&root, &symlink_archive).unwrap_err();
        assert_eq!(err.error_code(), "PODSTACK_INVALID_PARAMS");
        assert!(!root.join("link").exists());

        let hardlink_archive = dir.path().join("hardlink.tar.zst");
        fs::write(
            &hardlink_archive,
            tar_zstd(&[("hard", tar::EntryType::Link, b"")]),
        )
        .unwrap();
        let err = import_tar_zstd_into(&root, &hardlink_archive).unwrap_err();
        assert_eq!(err.error_code(), "PODSTACK_INVALID_PARAMS");
        assert!(!root.join("hard").exists());
    }

    #[test]
    fn import_rejects_existing_non_directory_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("volume");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("file"), b"file").unwrap();
        let archive = dir.path().join("conflict.tar.zst");
        fs::write(
            &archive,
            tar_zstd(&[("file/child.txt", tar::EntryType::Regular, b"x")]),
        )
        .unwrap();
        let err = import_tar_zstd_into(&root, &archive).unwrap_err();
        assert_eq!(err.error_code(), "PODSTACK_INVALID_PARAMS");
        assert_eq!(fs::read(root.join("file")).unwrap(), b"file");
    }

    #[test]
    fn import_enforces_entry_and_uncompressed_byte_limits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("volume");
        fs::create_dir_all(&root).unwrap();
        let entries_archive = dir.path().join("many.tar.zst");
        fs::write(
            &entries_archive,
            tar_zstd(&[
                ("a.txt", tar::EntryType::Regular, b"a"),
                ("b.txt", tar::EntryType::Regular, b"b"),
            ]),
        )
        .unwrap();
        let err = import_tar_zstd_into_limits(&root, &entries_archive, 1, 1024).unwrap_err();
        assert_eq!(err.error_code(), "PODSTACK_INVALID_PARAMS");
        assert!(
            err.message.contains("limite de entradas"),
            "{}",
            err.message
        );
        assert!(!root.join("b.txt").exists());

        let big_archive = dir.path().join("big.tar.zst");
        let payload = vec![b'x'; 4096];
        fs::write(
            &big_archive,
            tar_zstd(&[("big.bin", tar::EntryType::Regular, &payload)]),
        )
        .unwrap();
        let err = import_tar_zstd_into_limits(&root, &big_archive, 10, 1024).unwrap_err();
        assert_eq!(err.error_code(), "PODSTACK_INVALID_PARAMS");
        assert!(err.message.contains("limite de bytes"), "{}", err.message);
        assert!(!root.join("big.bin").exists());
        let leftovers: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .contains("podstack-import")
            })
            .collect();
        assert!(leftovers.is_empty(), "temporário vazou: {leftovers:?}");
    }
}
