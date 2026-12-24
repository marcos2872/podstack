// SPDX-License-Identifier: GPL-3.0-or-later
//! Handlers de redes Libpod: list/create/remove/connect/disconnect.

use crate::util::{
    enc, internal_error, json_bool_any, json_int_any, json_str_any, labels_from_inspect,
    labels_from_params, param_bool, param_str, require_id, require_str, string_list_from_value,
    timestamp_from_value, value_to_string, HandlerResult,
};
use crate::Inner;
use reqwest::Method;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::Duration;

pub async fn list(inner: &Arc<Inner>, _params: &Value) -> HandlerResult<Value> {
    let value = inner.client.get_json("/networks/json", &[]).await?;
    let raw = match value {
        Value::Array(items) => items,
        Value::Null => Vec::new(),
        _ => return Err(internal_error("Resposta inválida ao listar redes.", None)),
    };
    let mut items = Vec::new();
    for network in raw {
        let name = json_str_any(&network, &["name", "Name"], "");
        if name.is_empty() {
            continue;
        }
        let id = json_str_any(&network, &["id", "Id", "ID"], "");
        let driver = json_str_any(&network, &["driver", "Driver"], "");
        let interface_name = json_str_any(&network, &["network_interface", "interface"], "");
        let created =
            timestamp_from_value(network.get("created").or_else(|| network.get("Created")));
        let ipv6 = json_bool_any(&network, &["ipv6_enabled", "ipv6"], false);
        let dns_enabled = json_bool_any(&network, &["dns_enabled", "dnsEnabled"], false);
        let internal = json_bool_any(&network, &["internal"], false);
        let labels = labels_from_inspect(&network);
        let mut subnet = String::new();
        let mut gateway = String::new();
        if let Some(subnets) = network.get("subnets").and_then(|v| v.as_array()) {
            if let Some(first) = subnets.first() {
                subnet = json_str_any(first, &["subnet"], "");
                gateway = json_str_any(first, &["gateway"], "");
            }
        }
        let mut containers = 0i64;
        if let Ok(inspect_response) = inner
            .client
            .get(&format!("/networks/{}/json", enc(&name)), &[])
            .await
        {
            if inspect_response.status == 200 {
                if let Ok(inspect) = inspect_response.json() {
                    if let Some(map) = inspect.get("containers").and_then(|v| v.as_object()) {
                        containers = map.len() as i64;
                    } else if let Some(items) = inspect.get("containers").and_then(|v| v.as_array())
                    {
                        containers = items.len() as i64;
                    }
                }
            }
        }
        items.push(json!({
            "name": name,
            "id": id,
            "driver": driver,
            "interface": interface_name,
            "subnet": subnet,
            "gateway": gateway,
            "created": created,
            "ipv6": ipv6,
            "dnsEnabled": dns_enabled,
            "internal": internal,
            "containers": containers,
            "labels": labels,
        }));
    }
    let total = items.len();
    Ok(json!({"items": items, "total": total}))
}

pub async fn create(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let name = require_str(params, &["name"], "Informe o nome da rede.")?;
    let driver = param_str(params, &["driver"])
        .filter(|d| !d.trim().is_empty())
        .unwrap_or_else(|| "bridge".into());
    let subnet = param_str(params, &["subnet"]).unwrap_or_default();
    let gateway = param_str(params, &["gateway"]).unwrap_or_default();
    let ipv6 = param_bool(params, &["ipv6"]).unwrap_or(false);
    let labels = labels_from_params(params, &["labels"]);
    let mut strings = Map::new();
    for (key, value) in labels {
        if let Some(text) = value_to_string(&value) {
            strings.insert(key, Value::String(text));
        }
    }
    let mut body = Map::new();
    body.insert("name".into(), json!(name));
    body.insert("driver".into(), json!(driver));
    body.insert("ipv6_enabled".into(), json!(ipv6));
    if !strings.is_empty() {
        body.insert("labels".into(), Value::Object(strings));
    }
    if !subnet.trim().is_empty() {
        let mut subnet_object = Map::new();
        subnet_object.insert("subnet".into(), json!(subnet.trim()));
        if !gateway.trim().is_empty() {
            subnet_object.insert("gateway".into(), json!(gateway.trim()));
        }
        body.insert(
            "subnets".into(),
            Value::Array(vec![Value::Object(subnet_object)]),
        );
    }
    let response = inner
        .client
        .send_json_body(
            Method::POST,
            "/networks/create",
            &[],
            &Value::Object(body),
            Duration::from_secs(60),
        )
        .await?;
    if !matches!(response.status, 200 | 201) {
        return Err(inner
            .client
            .map_http_error(&response, "Falha ao criar a rede."));
    }
    let value = response.json()?;
    if value.is_null() {
        Ok(json!({"name": name}))
    } else {
        Ok(value)
    }
}

pub async fn remove(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let name = require_id(params, &["name", "id"])?;
    let force = param_bool(params, &["force"]).unwrap_or(false);
    inner
        .client
        .delete_ok(
            &format!("/networks/{}", enc(&name)),
            &[("force", if force { "true" } else { "false" })],
        )
        .await?;
    Ok(json!({"name": name, "removed": true}))
}

pub async fn connect(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let name = require_str(
        params,
        &["name", "network"],
        "Informe a rede e o container.",
    )?;
    let container_id = require_str(
        params,
        &["containerId", "container_id", "container"],
        "Informe a rede e o container.",
    )?;
    let aliases = string_list_from_value(params.get("aliases"));
    let mut body = Map::new();
    body.insert("container".into(), json!(container_id));
    if !aliases.is_empty() {
        body.insert("aliases".into(), json!(aliases));
    }
    let response = inner
        .client
        .send_json_body(
            Method::POST,
            &format!("/networks/{}/connect", enc(&name)),
            &[],
            &Value::Object(body),
            Duration::from_secs(60),
        )
        .await?;
    if !matches!(response.status, 200 | 204) {
        return Err(inner
            .client
            .map_http_error(&response, "Falha ao conectar o container."));
    }
    Ok(json!({"name": name, "containerId": container_id, "ok": true}))
}

pub async fn disconnect(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let name = require_str(
        params,
        &["name", "network"],
        "Informe a rede e o container.",
    )?;
    let container_id = require_str(
        params,
        &["containerId", "container_id", "container"],
        "Informe a rede e o container.",
    )?;
    let response = inner
        .client
        .send_json_body(
            Method::POST,
            &format!("/networks/{}/disconnect", enc(&name)),
            &[],
            &json!({"container": container_id}),
            Duration::from_secs(60),
        )
        .await?;
    if !matches!(response.status, 200 | 204) {
        return Err(inner
            .client
            .map_http_error(&response, "Falha ao desconectar o container."));
    }
    Ok(json!({"name": name, "containerId": container_id, "ok": true}))
}

#[allow(dead_code)]
fn _unused(value: &Value) -> i64 {
    json_int_any(value, &["x"], 0)
}
