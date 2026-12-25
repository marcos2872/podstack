// SPDX-License-Identifier: GPL-3.0-or-later
//! Handlers de imagens: list/inspect/history/remove/prune (dry-run),
//! tag/untag, pull/push (streams JSON-lines coletados), export/load.

use crate::logs::collect_json_lines;
use crate::util::{
    apply_list_params, enc, internal_error, invalid_params, json_int_any, json_str_any,
    labels_from_inspect, param_bool, param_i64, param_str, require_id, require_str,
    timestamp_from_value, value_to_string, HandlerResult,
};
use crate::Inner;
use reqwest::Method;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

pub async fn list(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let all = param_bool(params, &["all"]).unwrap_or(false);
    let value = inner
        .client
        .get_json(
            "/images/json",
            &[("all", if all { "true" } else { "false" })],
        )
        .await?;
    let raw = match value {
        Value::Array(items) => items,
        Value::Null => Vec::new(),
        _ => return Err(internal_error("Resposta inválida ao listar imagens.", None)),
    };
    let mut items = Vec::new();
    for image in raw {
        let id = json_str_any(&image, &["Id", "ID", "id"], "");
        if id.is_empty() {
            continue;
        }
        let repo_tags: Vec<Value> = image
            .get("RepoTags")
            .and_then(|v| v.as_array())
            .map(|tags| {
                tags.iter()
                    .filter_map(value_to_string)
                    .map(Value::String)
                    .collect()
            })
            .unwrap_or_default();
        let dangling = repo_tags.is_empty();
        items.push(json!({
            "id": id,
            "repoTags": repo_tags,
            "digest": json_str_any(&image, &["Digest", "digest"], ""),
            "size": json_int_any(&image, &["Size", "size"], 0),
            "created": timestamp_from_value(image.get("Created").or_else(|| image.get("created"))),
            "containers": json_int_any(&image, &["Containers", "containers"], 0),
            "dangling": dangling,
            "labels": labels_from_inspect(&image),
        }));
    }
    let (items, total) = apply_list_params(items, params)?;
    Ok(json!({"items": items, "total": total}))
}

pub async fn inspect(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "name", "reference"])?;
    let value = inner
        .client
        .get_json(&format!("/images/{}/json", enc(&id)), &[])
        .await?;
    Ok(json!({"id": id, "json": value}))
}

pub async fn history(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "name", "reference"])?;
    let value = inner
        .client
        .get_json(&format!("/images/{}/history", enc(&id)), &[])
        .await?;
    let raw = value.as_array().cloned().unwrap_or_default();
    let items: Vec<Value> = raw
        .iter()
        .map(|entry| {
            json!({
                "id": json_str_any(entry, &["Id", "ID", "id"], ""),
                "created": timestamp_from_value(entry.get("Created").or_else(|| entry.get("created"))),
                "createdBy": json_str_any(entry, &["CreatedBy", "createdBy"], ""),
                "comment": json_str_any(entry, &["Comment", "comment"], ""),
                "size": json_int_any(entry, &["Size", "size"], 0),
            })
        })
        .collect();
    Ok(json!({"id": id, "items": items}))
}

pub async fn remove(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "name", "reference"])?;
    let force = param_bool(params, &["force"]).unwrap_or(false);
    inner
        .client
        .delete_ok(
            &format!("/images/{}", enc(&id)),
            &[("force", if force { "true" } else { "false" })],
        )
        .await?;
    Ok(json!({"id": id, "removed": true}))
}

fn image_is_dangling(image: &Value) -> bool {
    let tags = image.get("RepoTags").and_then(|v| v.as_array());
    match tags {
        None => true,
        Some(tags) => {
            if tags.is_empty() {
                return true;
            }
            tags.iter().all(|tag| {
                let text = tag.as_str().unwrap_or("");
                text.is_empty() || text.starts_with("<none>")
            })
        }
    }
}

pub async fn prune(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let all = param_bool(params, &["all"]).unwrap_or(false);
    let dry_run = param_bool(params, &["dryRun", "dry_run", "preview"]).unwrap_or(false);
    if dry_run {
        let value = inner
            .client
            .get_json("/images/json", &[("all", "true")])
            .await?;
        let raw = value.as_array().cloned().unwrap_or_default();
        let mut items = Vec::new();
        let mut estimated: i64 = 0;
        for image in raw {
            let id = json_str_any(&image, &["Id", "ID", "id"], "");
            if id.is_empty() {
                continue;
            }
            let dangling = image_is_dangling(&image);
            let containers = json_int_any(&image, &["Containers", "containers"], 0);
            let unused = containers == 0;
            if !unused {
                continue;
            }
            if !all && !dangling {
                continue;
            }
            let size = json_int_any(&image, &["Size", "size"], 0);
            let unique = json_int_any(&image, &["UniqueSize", "uniqueSize"], size);
            estimated += unique.max(0);
            let repo_tags: Vec<Value> = image
                .get("RepoTags")
                .and_then(|v| v.as_array())
                .map(|tags| {
                    tags.iter()
                        .filter_map(value_to_string)
                        .map(Value::String)
                        .collect()
                })
                .unwrap_or_default();
            items.push(json!({
                "id": id,
                "repoTags": repo_tags,
                "size": size,
                "uniqueSize": unique,
                "dangling": dangling,
                "unused": unused,
            }));
        }
        let count = items.len();
        return Ok(json!({
            "dryRun": true,
            "all": all,
            "reclaimedBytes": estimated,
            "items": items,
            "count": count,
            "total": count,
        }));
    }
    let response = inner
        .client
        .post_empty(
            "/images/prune",
            &[("all", if all { "true" } else { "false" })],
            Duration::from_secs(600),
        )
        .await?;
    if !matches!(response.status, 200 | 201 | 204) {
        return Err(inner
            .client
            .map_http_error(&response, "Falha ao limpar imagens."));
    }
    let value = response.json()?;
    let mut reclaimed: i64 = 0;
    match &value {
        Value::Object(object) => {
            reclaimed = object
                .get("SpaceReclaimed")
                .or_else(|| object.get("spaceReclaimed"))
                .and_then(crate::util::json_int)
                .unwrap_or(0);
        }
        Value::Array(items) => {
            for item in items {
                reclaimed += item
                    .get("SpaceReclaimed")
                    .and_then(crate::util::json_int)
                    .unwrap_or(0);
            }
        }
        _ => {}
    }
    Ok(json!({"reclaimedBytes": reclaimed, "dryRun": false}))
}

pub async fn tag(inner: &Arc<Inner>, params: &Value, add: bool) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "name", "reference"])?;
    let repo = require_str(
        params,
        &["repo", "repository"],
        "Informe o repositório da tag.",
    )?;
    let tag = param_str(params, &["tag"]).unwrap_or_default();
    let suffix = if add { "tag" } else { "untag" };
    let mut query: Vec<(&str, &str)> = vec![("repo", repo.as_str())];
    if !tag.trim().is_empty() {
        query.push(("tag", tag.trim()));
    }
    let response = inner
        .client
        .post_empty(
            &format!("/images/{}/{}", enc(&id), suffix),
            &query,
            Duration::from_secs(60),
        )
        .await?;
    if !matches!(response.status, 200 | 201 | 204) {
        return Err(inner.client.map_http_error(
            &response,
            if add {
                "Falha ao marcar a imagem."
            } else {
                "Falha ao remover a tag."
            },
        ));
    }
    let mut result = json!({"id": id, "repo": repo, "ok": true});
    if !tag.trim().is_empty() {
        if let Some(object) = result.as_object_mut() {
            object.insert("tag".into(), json!(tag.trim()));
        }
    }
    Ok(result)
}

async fn pull_push(inner: &Arc<Inner>, params: &Value, pull: bool) -> HandlerResult<Value> {
    let id_value = if pull {
        require_str(
            params,
            &["reference", "image"],
            "Informe a imagem para o pull.",
        )?
    } else {
        require_id(params, &["id", "name", "reference"])?
    };
    let destination = if pull {
        String::new()
    } else {
        require_str(params, &["destination"], "Informe o destino do push.")?
    };
    let platform = param_str(params, &["platform"]).unwrap_or_default();
    let max_lines = param_i64(params, &["maxLines", "max_lines", "limit"])
        .unwrap_or(1000)
        .clamp(1, 10_000) as usize;
    let timeout_seconds = param_i64(params, &["timeoutSeconds", "timeout_seconds", "timeout"])
        .unwrap_or(600)
        .clamp(1, 600);
    let timeout = Duration::from_secs(timeout_seconds as u64);
    let storage;
    let (suffix, query): (String, Vec<(&str, &str)>) = if pull {
        storage = id_value.clone();
        let mut query: Vec<(&str, &str)> = vec![("reference", storage.as_str())];
        if !platform.trim().is_empty() {
            query.push(("platform", platform.trim()));
        }
        ("/images/pull".to_string(), query)
    } else {
        storage = destination.clone();
        (
            format!("/images/{}/push", enc(&id_value)),
            vec![("destination", storage.as_str())],
        )
    };
    let response = inner
        .client
        .stream(Method::POST, &suffix, &query, None, timeout)
        .await?;
    let collected = collect_json_lines(response, max_lines, 64 * 1024, timeout).await?;
    let subscription_id = inner.next_subscription_id(if pull { "pull" } else { "push" });
    let status = if collected.stream_error.is_some() {
        "error"
    } else {
        "done"
    };
    let mut result = json!({
        "subscriptionId": subscription_id,
        "status": status,
        "lines": collected.lines,
        "events": collected.events,
        "dropped": collected.dropped,
        "truncated": collected.truncated,
        "error": collected.stream_error,
    });
    if let Some(object) = result.as_object_mut() {
        if pull {
            object.insert("reference".into(), json!(id_value));
        } else {
            object.insert("id".into(), json!(id_value));
            object.insert("destination".into(), json!(destination));
        }
    }
    Ok(result)
}

pub async fn pull(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    pull_push(inner, params, true).await
}

pub async fn push(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    pull_push(inner, params, false).await
}

pub async fn export(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "name", "reference"])?;
    let path = require_str(
        params,
        &["path", "destination"],
        "Informe o destino do export.",
    )?;
    let size = inner
        .client
        .download_to_file(
            &format!("/images/{}/get", enc(&id)),
            &[],
            &path,
            Duration::from_secs(600),
            8 * 1024 * 1024 * 1024,
        )
        .await?;
    Ok(json!({"id": id, "path": path, "size": size}))
}

pub async fn load(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let path = require_str(params, &["path", "source"], "Informe o arquivo da imagem.")?;
    let metadata = tokio::fs::metadata(&path).await.map_err(|err| {
        crate::util::coded_error(
            podstack_protocol::codes::JSONRPC_INTERNAL_ERROR,
            "PODSTACK_IO_ERROR",
            "Não foi possível abrir o arquivo da imagem.",
            Some(format!("{path}: {err}")),
            None,
            false,
        )
    })?;
    if !metadata.is_file() {
        return Err(invalid_params(
            "O caminho da imagem precisa ser um arquivo.",
        ));
    }
    if metadata.len() > 2 * 1024 * 1024 * 1024 {
        return Err(invalid_params("Arquivo de imagem excede 2 GB."));
    }
    let data = tokio::fs::read(&path).await.map_err(|err| {
        crate::util::coded_error(
            podstack_protocol::codes::JSONRPC_INTERNAL_ERROR,
            "PODSTACK_IO_ERROR",
            "Não foi possível ler o arquivo da imagem.",
            Some(format!("{path}: {err}")),
            None,
            false,
        )
    })?;
    let boundary = "----PodStackBoundary7MA4YWxkTrZu0gW";
    let mut body = Vec::with_capacity(data.len() + 512);
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"image.tar\"\r\n",
    );
    body.extend_from_slice(b"Content-Type: application/x-tar\r\n\r\n");
    body.extend_from_slice(&data);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let response = inner
        .client
        .send(
            Method::POST,
            "/images/load",
            &[],
            Some((body, format!("multipart/form-data; boundary={boundary}"))),
            Duration::from_secs(600),
            4 * 1024 * 1024,
        )
        .await?;
    if !matches!(response.status, 200 | 201) {
        return Err(inner
            .client
            .map_http_error(&response, "Falha ao carregar a imagem."));
    }
    Ok(json!({"path": path, "ok": true}))
}

pub async fn unsubscribe(inner: &Arc<Inner>, params: &Value, method: &str) -> HandlerResult<Value> {
    crate::logs::unsubscribe(inner, params, method).await
}
