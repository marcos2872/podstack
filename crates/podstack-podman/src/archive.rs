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
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const MAX_BUILD_CONTEXT_BYTES: u64 = 512 * 1024 * 1024;
const MAX_SINGLE_ARCHIVE_READ: u64 = 512 * 1024 * 1024;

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
        return Err(internal_error(
            &format!("{label} não tem mountpoint."),
            None,
        ));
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
            &format!("Não foi possível acessar o mountpoint do volume ({label})."),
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

/// Exporta o conteúdo do mountpoint para `.tar.zst` (zstd nível 3).
pub fn export_dir_tar_zstd(root: &Path, destination: &Path) -> HandlerResult<()> {
    if let Some(parent) = destination.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|err| io_error("Não foi possível criar o diretório de destino.", err))?;
        }
    }
    let result: HandlerResult<()> = (|| {
        let file = File::create(destination)
            .map_err(|err| io_error("Não foi possível criar o arquivo do volume.", err))?;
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
        encoder
            .finish()
            .map_err(|err| archive_error("Falha ao finalizar o zstd do volume.", err))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(destination);
    }
    result
}

/// Extrai `.tar.zst` no mountpoint rejeitando caminhos absolutos, `..` e symlinks.
pub fn import_tar_zstd_into(root: &Path, source: &Path) -> HandlerResult<()> {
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
    for entry in entries {
        let mut entry =
            entry.map_err(|err| archive_error("Falha ao ler o arquivo do volume.", err))?;
        let raw_path = entry
            .path()
            .map_err(|err| archive_error("Falha ao ler o arquivo do volume.", err))?
            .to_string_lossy()
            .into_owned();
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
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return Err(invalid_params_detail(
                "Symlinks não são suportados na importação.",
                relative,
            ));
        }
        let target = root.join(&relative);
        if entry_type.is_dir() {
            fs::create_dir_all(&target)
                .map_err(|err| io_error("Não foi possível criar diretório no volume.", err))?;
            continue;
        }
        if !entry_type.is_file() {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| io_error("Não foi possível criar diretório no volume.", err))?;
        }
        let mut output = File::create(&target)
            .map_err(|err| io_error("Não foi possível escrever o arquivo no volume.", err))?;
        io::copy(&mut entry, &mut output)
            .map_err(|err| archive_error("Falha ao extrair o volume.", err))?;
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
