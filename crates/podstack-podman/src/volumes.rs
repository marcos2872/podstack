// SPDX-License-Identifier: GPL-3.0-or-later
//! Handlers de volumes: list/create/remove/prune (dry-run), clone, export/import
//! `.tar.zst` e importHostPath (acesso ao filesystem do host com validação).

use crate::archive::{
    copy_dir_contents, export_dir_tar_zstd, import_tar_zstd_into, validate_mountpoint,
};
use crate::util::{
    apply_list_params, conflict, enc, has_traversal, internal_error, invalid_params, json_int_any,
    json_str_any, labels_from_inspect, labels_from_params, param_bool, param_str, require_id,
    require_str, timestamp_from_value, HandlerResult,
};
use crate::Inner;
use podstack_protocol::codes;
use reqwest::Method;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

pub async fn inspect_volume(inner: &Arc<Inner>, name: &str) -> HandlerResult<Value> {
    inner
        .client
        .get_json(&format!("/volumes/{}/json", enc(name)), &[])
        .await
}

fn volume_mountpoint(value: &Value) -> String {
    json_str_any(value, &["Mountpoint", "mountpoint", "MountPoint"], "")
}

fn volume_name(value: &Value) -> String {
    json_str_any(value, &["Name", "name"], "")
}

async fn usage_from_df(inner: &Arc<Inner>) -> HandlerResult<HashMap<String, (i64, i64, i64)>> {
    let response = inner.client.get("/system/df", &[]).await?;
    if response.status != 200 {
        return Err(inner
            .client
            .map_http_error(&response, "Falha ao consultar o uso de volumes."));
    }
    let value = response.json()?;
    let mut map = HashMap::new();
    let entries = value
        .get("Volumes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for entry in entries {
        let name = json_str_any(&entry, &["VolumeName", "Name", "name"], "");
        if name.is_empty() {
            continue;
        }
        let size = json_int_any(&entry, &["Size", "size"], 0);
        let reclaimable = json_int_any(
            &entry,
            &["ReclaimableSize", "reclaimableSize", "reclaimable_size"],
            0,
        );
        let links = json_int_any(&entry, &["Links", "links"], 0);
        map.insert(name, (size, reclaimable, links));
    }
    Ok(map)
}

async fn raw_volumes(inner: &Arc<Inner>) -> HandlerResult<Vec<Value>> {
    let value = inner.client.get_json("/volumes/json", &[]).await?;
    let raw = match value {
        Value::Array(items) => items,
        Value::Object(object) => object
            .get("Volumes")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    Ok(raw
        .into_iter()
        .filter(|v| !volume_name(v).is_empty())
        .collect())
}

fn volume_json(volume: &Value, usage: Option<&HashMap<String, (i64, i64, i64)>>) -> Value {
    let name = volume_name(volume);
    let usage = usage.and_then(|map| map.get(&name).copied());
    let (size, reclaimable, links) = match usage {
        Some((size, reclaimable, links)) => (json!(size), json!(reclaimable), json!(links)),
        None => (Value::Null, Value::Null, Value::Null),
    };
    json!({
        "name": name,
        "driver": json_str_any(volume, &["Driver", "driver"], ""),
        "mountpoint": volume_mountpoint(volume),
        "created": timestamp_from_value(volume.get("CreatedAt").or_else(|| volume.get("Created"))),
        "size": size,
        "reclaimable": reclaimable,
        "links": links,
        "usageKnown": usage.is_some(),
        "labels": labels_from_inspect(volume),
    })
}

pub async fn list(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let raw = raw_volumes(inner).await?;
    let usage = usage_from_df(inner).await.ok();
    let items: Vec<Value> = raw
        .iter()
        .map(|volume| volume_json(volume, usage.as_ref()))
        .collect();
    let (items, total) = apply_list_params(items, params)?;
    Ok(json!({"items": items, "total": total}))
}

async fn create_volume_body(inner: &Arc<Inner>, body: &Value) -> HandlerResult<Value> {
    let response = inner
        .client
        .send_json_body(
            Method::POST,
            "/volumes/create",
            &[],
            body,
            Duration::from_secs(60),
        )
        .await?;
    if !matches!(response.status, 200 | 201) {
        return Err(inner
            .client
            .map_http_error(&response, "Falha ao criar o volume."));
    }
    let value = response.json()?;
    if value.is_null() {
        Ok(json!({}))
    } else {
        Ok(value)
    }
}

pub async fn create(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let name = param_str(params, &["name"]).unwrap_or_default();
    let driver = param_str(params, &["driver"]).unwrap_or_default();
    let options = labels_from_params(params, &["options"]);
    let labels = labels_from_params(params, &["labels"]);
    let mut body = Map::new();
    if !name.trim().is_empty() {
        body.insert("Name".into(), json!(name.trim()));
    }
    if !driver.trim().is_empty() {
        body.insert("Driver".into(), json!(driver.trim()));
    }
    if !options.is_empty() {
        body.insert("Options".into(), Value::Object(options));
    }
    if !labels.is_empty() {
        body.insert("Labels".into(), Value::Object(labels));
    }
    create_volume_body(inner, &Value::Object(body)).await
}

pub async fn remove(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let name = require_id(params, &["name", "id"])?;
    let force = param_bool(params, &["force"]).unwrap_or(false);
    inner
        .client
        .delete_ok(
            &format!("/volumes/{}", enc(&name)),
            &[("force", if force { "true" } else { "false" })],
        )
        .await?;
    Ok(json!({"name": name, "removed": true}))
}

pub async fn prune(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let dry_run = param_bool(params, &["dryRun", "dry_run", "preview"]).unwrap_or(false);
    if dry_run {
        let raw = raw_volumes(inner).await?;
        let usage = usage_from_df(inner).await?;
        let mut items = Vec::new();
        let mut estimated: i64 = 0;
        let mut unknown = 0usize;
        for volume in raw {
            let name = volume_name(&volume);
            let Some((size, reclaimable, links)) = usage.get(&name).copied() else {
                // Sem dados do df não há como afirmar que o volume está livre.
                unknown += 1;
                continue;
            };
            if links > 0 {
                continue;
            }
            let reclaim = if reclaimable > 0 { reclaimable } else { size };
            estimated += reclaim.max(0);
            items.push(json!({
                "name": name,
                "size": size,
                "reclaimable": reclaimable,
                "links": links,
                "inUse": false,
            }));
        }
        let count = items.len();
        return Ok(json!({
            "dryRun": true,
            "reclaimedBytes": estimated,
            "items": items,
            "count": count,
            "total": count,
            "unknown": unknown,
        }));
    }
    let response = inner
        .client
        .post_empty("/volumes/prune", &[], Duration::from_secs(600))
        .await?;
    if !matches!(response.status, 200 | 201 | 204) {
        return Err(inner
            .client
            .map_http_error(&response, "Falha ao limpar volumes."));
    }
    let value = response.json()?;
    let mut reclaimed: i64 = 0;
    match &value {
        Value::Array(items) => {
            for item in items {
                reclaimed += item
                    .get("SpaceReclaimed")
                    .and_then(crate::util::json_int)
                    .unwrap_or(0);
            }
        }
        Value::Object(object) => {
            reclaimed = object
                .get("SpaceReclaimed")
                .and_then(crate::util::json_int)
                .unwrap_or(0);
        }
        _ => {}
    }
    Ok(json!({"reclaimedBytes": reclaimed, "dryRun": false}))
}

async fn ensure_volume_exists(inner: &Arc<Inner>, name: &str) -> HandlerResult<bool> {
    match inspect_volume(inner, name).await {
        Ok(_) => Ok(true),
        Err(err) if err.code == codes::PODSTACK_NOT_FOUND => Ok(false),
        Err(err) => Err(err),
    }
}

pub async fn clone(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let source = require_str(params, &["source", "name"], "Informe o volume de origem.")?;
    let destination = require_str(
        params,
        &["destination", "target", "newName"],
        "Informe o volume de destino.",
    )?;
    let source_json = inspect_volume(inner, &source).await?;
    let source_mount = volume_mountpoint(&source_json);
    let source_path = validate_mountpoint(&source_mount, "volume de origem")?;

    if ensure_volume_exists(inner, &destination).await? {
        return Err(conflict(
            format!("O volume de destino “{destination}” já existe."),
            Some(destination.clone()),
            Some("Escolha outro nome de destino.".into()),
        ));
    }
    let created = create_volume_body(inner, &json!({"Name": destination})).await?;
    if volume_name(&created).is_empty() {
        // Volume foi criado mesmo sem corpo; segue com o inspect.
    }
    let destination_json = inspect_volume(inner, &destination).await?;
    let destination_mount = volume_mountpoint(&destination_json);
    let destination_path = validate_mountpoint(&destination_mount, "volume de destino")?;
    tokio::task::spawn_blocking(move || copy_dir_contents(&source_path, &destination_path))
        .await
        .map_err(|err| internal_error("Falha ao clonar o volume.", Some(err.to_string())))??;
    Ok(json!({"source": source, "destination": destination, "ok": true}))
}

pub async fn export(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let name = require_id(params, &["name", "id"])?;
    let path = require_str(
        params,
        &["path", "destination"],
        "Informe o arquivo de destino.",
    )?;
    if has_traversal(&path) {
        return Err(invalid_params(
            "Caminho de destino inválido (contenha “..” não é permitido).",
        ));
    }
    let volume = inspect_volume(inner, &name).await?;
    let mountpoint = volume_mountpoint(&volume);
    let root = validate_mountpoint(&mountpoint, "volume")?;
    let destination = std::path::PathBuf::from(&path);
    tokio::task::spawn_blocking(move || export_dir_tar_zstd(&root, &destination))
        .await
        .map_err(|err| internal_error("Falha ao exportar o volume.", Some(err.to_string())))??;
    Ok(json!({"name": name, "path": path}))
}

pub async fn import(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let name = require_id(params, &["name", "id"])?;
    let path = require_str(params, &["path", "source"], "Informe o arquivo do volume.")?;
    if has_traversal(&path) {
        return Err(invalid_params(
            "Caminho de origem inválido (contenha “..” não é permitido).",
        ));
    }
    let force = param_bool(params, &["force"]).unwrap_or(false);
    let source = std::path::PathBuf::from(&path);
    let metadata = tokio::fs::metadata(&source)
        .await
        .map_err(|err| crate::archive::io_error("Arquivo do volume não encontrado.", err))?;
    if !metadata.is_file() {
        return Err(invalid_params(
            "O caminho de origem precisa ser um arquivo.",
        ));
    }
    let exists = ensure_volume_exists(inner, &name).await?;
    if exists && !force {
        return Err(conflict(
            "O volume já existe. Use force para sobrescrever.",
            Some(name.clone()),
            Some("Informe force:true para importar sobre um volume existente.".into()),
        ));
    }
    if !exists {
        create_volume_body(inner, &json!({"Name": name})).await?;
    }
    let volume = inspect_volume(inner, &name).await?;
    let mountpoint = volume_mountpoint(&volume);
    let root = validate_mountpoint(&mountpoint, "volume")?;
    tokio::task::spawn_blocking(move || import_tar_zstd_into(&root, &source))
        .await
        .map_err(|err| internal_error("Falha ao importar o volume.", Some(err.to_string())))??;
    Ok(json!({"name": name, "path": path, "ok": true}))
}

pub async fn import_host_path(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let name = require_id(params, &["name", "id"])?;
    let source_path_raw = require_str(
        params,
        &["sourcePath", "source_path", "source"],
        "Informe o diretório de origem.",
    )?;
    if has_traversal(&source_path_raw) {
        return Err(invalid_params(
            "Caminho de origem inválido (contenha “..” não é permitido).",
        ));
    }
    let source = std::path::PathBuf::from(&source_path_raw);
    let metadata = std::fs::metadata(&source)
        .map_err(|err| crate::archive::io_error("Caminho de origem não encontrado.", err))?;
    if !metadata.is_dir() {
        return Err(crate::util::coded_error(
            codes::JSONRPC_INTERNAL_ERROR,
            "PODSTACK_IO_ERROR",
            "O caminho de origem não é um diretório.",
            Some(source_path_raw.clone()),
            None,
            false,
        ));
    }
    let canonical_source = std::fs::canonicalize(&source)
        .map_err(|err| crate::archive::io_error("Falha ao resolver o caminho de origem.", err))?;
    let exists = ensure_volume_exists(inner, &name).await?;
    if !exists {
        create_volume_body(inner, &json!({"Name": name})).await?;
    }
    let volume = inspect_volume(inner, &name).await?;
    let mountpoint = volume_mountpoint(&volume);
    let root = validate_mountpoint(&mountpoint, "volume")?;
    tokio::task::spawn_blocking(move || copy_dir_contents(&canonical_source, &root))
        .await
        .map_err(|err| internal_error("Falha ao importar do host.", Some(err.to_string())))??;
    Ok(json!({"name": name, "sourcePath": source_path_raw, "ok": true}))
}
