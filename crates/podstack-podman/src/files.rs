// SPDX-License-Identifier: GPL-3.0-or-later
//! `containers.files.*`: listar/baixar/enviar arquivos via API `/archive`
//! (tar em memória, com tetos de tamanho).

use crate::archive::{
    build_single_file_tar, extract_single_file, list_tar_entries, MAX_BUILD_CONTEXT_BYTES,
};
use crate::util::{
    enc, internal_error, invalid_params, not_found, param_str, require_id, require_str,
    HandlerResult,
};
use crate::Inner;
use reqwest::Method;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const MAX_ARCHIVE_BYTES: usize = 256 * 1024 * 1024;

pub async fn list(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let path = param_str(params, &["path", "dir"])
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| "/".into());
    let response = inner
        .client
        .send(
            Method::GET,
            &format!("/containers/{}/archive", enc(&id)),
            &[("path", path.as_str())],
            None,
            Duration::from_secs(120),
            MAX_ARCHIVE_BYTES,
        )
        .await?;
    inner
        .client
        .expect_success(&response, "Falha ao listar arquivos do container.")?;
    let entries = list_tar_entries(&response.body)?;
    let entries_json: Vec<Value> = entries
        .into_iter()
        .map(|entry| {
            json!({
                "name": entry.name,
                "size": entry.size,
                "directory": entry.directory,
                "mode": entry.mode,
                "modified": entry.modified,
            })
        })
        .collect();
    Ok(json!({"path": path, "entries": entries_json}))
}

pub async fn download(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let path = require_str(params, &["path"], "Informe o caminho no container.")?;
    let destination = require_str(
        params,
        &["destination", "localPath", "local_path"],
        "Informe o destino local.",
    )?;
    let response = inner
        .client
        .send(
            Method::GET,
            &format!("/containers/{}/archive", enc(&id)),
            &[("path", path.as_str())],
            None,
            Duration::from_secs(120),
            MAX_ARCHIVE_BYTES,
        )
        .await?;
    inner
        .client
        .expect_success(&response, "Falha ao baixar o arquivo do container.")?;
    let found = extract_single_file(&response.body, &path)?;
    let Some((_, data)) = found else {
        return Err(not_found(
            format!("Arquivo não encontrado no container: {path}"),
            Some(path.clone()),
        ));
    };
    let target = Path::new(&destination);
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            tokio::fs::create_dir_all(parent).await.map_err(|err| {
                internal_error(
                    "Não foi possível criar o diretório de destino.",
                    Some(err.to_string()),
                )
            })?;
        }
    }
    tokio::fs::write(target, &data).await.map_err(|err| {
        internal_error(
            "Não foi possível gravar o arquivo de destino.",
            Some(err.to_string()),
        )
    })?;
    Ok(json!({"path": path, "destination": destination, "size": data.len()}))
}

pub async fn upload(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    let path = require_str(params, &["path"], "Informe o destino no container.")?;
    let source = require_str(
        params,
        &["sourcePath", "source_path", "source"],
        "Informe o arquivo de origem.",
    )?;
    let metadata = tokio::fs::metadata(&source).await.map_err(|err| {
        crate::util::coded_error(
            podstack_protocol::codes::JSONRPC_INTERNAL_ERROR,
            "PODSTACK_IO_ERROR",
            "Arquivo de origem não encontrado.",
            Some(format!("{source}: {err}")),
            None,
            false,
        )
    })?;
    if !metadata.is_file() {
        return Err(invalid_params("A origem precisa ser um arquivo regular."));
    }
    if metadata.len() > MAX_BUILD_CONTEXT_BYTES {
        return Err(invalid_params(
            "Arquivo de origem excede o limite de 512 MB.",
        ));
    }
    let data = tokio::fs::read(&source).await.map_err(|err| {
        crate::util::coded_error(
            podstack_protocol::codes::JSONRPC_INTERNAL_ERROR,
            "PODSTACK_IO_ERROR",
            "Não foi possível ler o arquivo de origem.",
            Some(format!("{source}: {err}")),
            None,
            false,
        )
    })?;
    let basename = Path::new(&source)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let mtime = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let tar = tokio::task::spawn_blocking(move || build_single_file_tar(&basename, &data, mtime))
        .await
        .map_err(|err| {
            internal_error("Falha ao montar o tar de upload.", Some(err.to_string()))
        })??;
    let response = inner
        .client
        .send(
            Method::PUT,
            &format!("/containers/{}/archive", enc(&id)),
            &[("path", path.as_str())],
            Some((tar, "application/x-tar".into())),
            Duration::from_secs(600),
            4 * 1024 * 1024,
        )
        .await?;
    if !matches!(response.status, 200 | 204) {
        return Err(inner
            .client
            .map_http_error(&response, "Falha ao enviar o arquivo."));
    }
    Ok(json!({"path": path, "sourcePath": source, "ok": true}))
}
