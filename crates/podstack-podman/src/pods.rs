// SPDX-License-Identifier: GPL-3.0-or-later
//! Handlers de pods do Podman: list/create/start/stop/restart/remove.

use crate::util::{
    enc, internal_error, json_int_any, json_str_any, labels_from_inspect, labels_from_params,
    param_bool, require_id, require_str, timestamp_from_value, value_to_string, HandlerResult,
};
use crate::Inner;
use reqwest::Method;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::Duration;

pub async fn list(inner: &Arc<Inner>, _params: &Value) -> HandlerResult<Value> {
    let value = inner.client.get_json("/pods/json", &[]).await?;
    let raw = match value {
        Value::Array(items) => items,
        Value::Null => Vec::new(),
        _ => return Err(internal_error("Resposta inválida ao listar pods.", None)),
    };
    let mut items = Vec::new();
    for pod in raw {
        let id = json_str_any(&pod, &["Id", "ID", "id"], "");
        let name = json_str_any(&pod, &["Name", "name"], "");
        if id.is_empty() && name.is_empty() {
            continue;
        }
        let containers = match pod.get("Containers") {
            Some(Value::Array(items)) => items.len() as i64,
            Some(value) => json_int_any(&json!({"v": value}), &["v"], 0),
            None => json_int_any(&pod, &["Containers", "containers"], 0),
        };
        items.push(json!({
            "id": id,
            "name": name,
            "status": json_str_any(&pod, &["Status", "status"], ""),
            "created": timestamp_from_value(pod.get("Created").or_else(|| pod.get("created"))),
            "infraId": json_str_any(&pod, &["InfraId", "infraId", "infra_id"], ""),
            "containers": containers,
            "labels": labels_from_inspect(&pod),
        }));
    }
    let total = items.len();
    Ok(json!({"items": items, "total": total}))
}

pub async fn create(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let name = require_str(params, &["name"], "Informe o nome do pod.")?;
    let labels = labels_from_params(params, &["labels"]);
    let mut strings = Map::new();
    for (key, value) in labels {
        if let Some(text) = value_to_string(&value) {
            strings.insert(key, Value::String(text));
        }
    }
    let mut body = Map::new();
    body.insert("name".into(), json!(name));
    if !strings.is_empty() {
        body.insert("labels".into(), Value::Object(strings));
    }
    let response = inner
        .client
        .send_json_body(
            Method::POST,
            "/pods/create",
            &[],
            &Value::Object(body),
            Duration::from_secs(60),
        )
        .await?;
    if !matches!(response.status, 200 | 201) {
        return Err(inner
            .client
            .map_http_error(&response, "Falha ao criar o pod."));
    }
    let value = response.json()?;
    if value.is_null() {
        Ok(json!({"name": name}))
    } else {
        Ok(value)
    }
}

pub async fn action(inner: &Arc<Inner>, action: &str, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "podId", "pod_id", "name"])?;
    if !matches!(action, "start" | "stop" | "restart") {
        return Err(crate::util::invalid_params("Ação de pod inválida."));
    }
    let response = inner
        .client
        .post_empty(
            &format!("/pods/{}/{}", enc(&id), action),
            &[],
            Duration::from_secs(120),
        )
        .await?;
    if !matches!(response.status, 200 | 204) {
        return Err(inner
            .client
            .map_http_error(&response, "Falha na ação do pod."));
    }
    Ok(json!({"id": id, "action": action, "ok": true}))
}

pub async fn remove(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "podId", "pod_id", "name"])?;
    let force = param_bool(params, &["force"]).unwrap_or(false);
    inner
        .client
        .delete_ok(
            &format!("/pods/{}", enc(&id)),
            &[("force", if force { "true" } else { "false" })],
        )
        .await?;
    Ok(json!({"id": id, "removed": true}))
}
