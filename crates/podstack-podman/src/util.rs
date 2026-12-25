// SPDX-License-Identifier: GPL-3.0-or-later
//! Utilitários de parâmetros, validação, encoding e erros estáveis.

use podstack_core::redact_str;
use podstack_protocol::{codes, RpcError};
use serde_json::{json, Map, Value};
use std::time::{SystemTime, UNIX_EPOCH};

/// Resultado dos handlers do engine.
pub type HandlerResult<T> = Result<T, RpcError>;

/// Erro com `data` padronizado (`detail`, `remediation`, `retryable`).
pub fn error_with(
    code: i32,
    message: impl Into<String>,
    detail: Option<String>,
    remediation: Option<String>,
    retryable: bool,
) -> RpcError {
    let message = redact_str(&message.into());
    let mut data = Map::new();
    data.insert("detail".into(), Value::String(detail.unwrap_or_default()));
    if let Some(remediation) = remediation {
        data.insert("remediation".into(), Value::String(remediation));
    }
    data.insert("retryable".into(), Value::Bool(retryable));
    RpcError::with_data(code, message, Value::Object(data))
}

/// Erro com `data.code` customizado (ex.: `PODSTACK_IMAGE_NOT_FOUND`).
pub fn coded_error(
    code: i32,
    data_code: &str,
    message: impl Into<String>,
    detail: Option<String>,
    remediation: Option<String>,
    retryable: bool,
) -> RpcError {
    let mut err = error_with(code, message, detail, remediation, retryable);
    if let Some(Value::Object(data)) = err.data.as_mut() {
        data.insert("code".into(), Value::String(data_code.into()));
    }
    err
}

pub fn invalid_params(message: impl Into<String>) -> RpcError {
    error_with(codes::JSONRPC_INVALID_PARAMS, message, None, None, false)
}

pub fn invalid_params_detail(message: impl Into<String>, detail: impl Into<String>) -> RpcError {
    error_with(
        codes::JSONRPC_INVALID_PARAMS,
        message,
        Some(detail.into()),
        None,
        false,
    )
}

pub fn not_found(message: impl Into<String>, detail: Option<String>) -> RpcError {
    error_with(codes::PODSTACK_NOT_FOUND, message, detail, None, false)
}

pub fn conflict(
    message: impl Into<String>,
    detail: Option<String>,
    remediation: Option<String>,
) -> RpcError {
    error_with(
        codes::PODSTACK_CONFLICT,
        message,
        detail,
        remediation,
        false,
    )
}

pub fn engine_unavailable(message: impl Into<String>, detail: Option<String>) -> RpcError {
    error_with(
        codes::PODSTACK_ENGINE_UNAVAILABLE,
        message,
        detail,
        Some(
            "Verifique se o socket do Podman está ativo (systemctl --user start podman.socket)."
                .into(),
        ),
        true,
    )
}

pub fn timeout_error(message: impl Into<String>, detail: Option<String>) -> RpcError {
    error_with(codes::PODSTACK_TIMEOUT, message, detail, None, true)
}

pub fn internal_error(message: impl Into<String>, detail: Option<String>) -> RpcError {
    error_with(codes::JSONRPC_INTERNAL_ERROR, message, detail, None, false)
}

pub fn unsupported(message: impl Into<String>, remediation: Option<String>) -> RpcError {
    error_with(
        codes::PODSTACK_UNSUPPORTED,
        message,
        None,
        remediation,
        false,
    )
}

/// Encoding percentual compatível com `QUrl::toPercentEncoding`.
pub fn enc(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'.' | b'_' | b'~') {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

/// Monta `path?k=v&...` com os valores percent-encoded.
pub fn with_query(path: &str, query: &[(&str, &str)]) -> String {
    if query.is_empty() {
        return path.to_string();
    }
    let mut out = String::from(path);
    out.push('?');
    for (index, (key, value)) in query.iter().enumerate() {
        if index > 0 {
            out.push('&');
        }
        out.push_str(&enc(key));
        out.push('=');
        out.push_str(&enc(value));
    }
    out
}

/// Lê o primeiro valor textual não nulo dentre as chaves.
pub fn param_value<'a>(params: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    let object = params.as_object()?;
    for key in keys {
        if let Some(value) = object.get(*key) {
            if !value.is_null() {
                return Some(value);
            }
        }
    }
    None
}

pub fn value_to_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

pub fn param_str(params: &Value, keys: &[&str]) -> Option<String> {
    param_value(params, keys).and_then(value_to_string)
}

pub fn param_bool(params: &Value, keys: &[&str]) -> Option<bool> {
    match param_value(params, keys)? {
        Value::Bool(flag) => Some(*flag),
        Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Some(true),
            "false" | "0" | "no" | "off" => Some(false),
            _ => None,
        },
        Value::Number(number) => number.as_f64().map(|n| n != 0.0),
        _ => None,
    }
}

pub fn param_i64(params: &Value, keys: &[&str]) -> Option<i64> {
    match param_value(params, keys)? {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|n| n as i64)),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

pub fn param_f64(params: &Value, keys: &[&str]) -> Option<f64> {
    match param_value(params, keys)? {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    }
}

pub fn require_str(params: &Value, keys: &[&str], message: &str) -> HandlerResult<String> {
    let value = param_str(params, keys).map(|v| v.trim().to_string());
    match value {
        Some(text) if !text.is_empty() => Ok(text),
        _ => Err(invalid_params(message)),
    }
}

pub fn require_id(params: &Value, keys: &[&str]) -> HandlerResult<String> {
    require_str(params, keys, "Informe o identificador do recurso.")
}

pub fn json_int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|n| n as i64)),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

pub fn json_int_any(object: &Value, keys: &[&str], fallback: i64) -> i64 {
    for key in keys {
        if let Some(value) = object.get(*key) {
            if !value.is_null() {
                if let Some(number) = json_int(value) {
                    return number;
                }
            }
        }
    }
    fallback
}

pub fn json_str_any(object: &Value, keys: &[&str], fallback: &str) -> String {
    for key in keys {
        if let Some(value) = object.get(*key) {
            if let Some(text) = value_to_string(value) {
                if !text.is_empty() {
                    return text;
                }
            }
        }
    }
    fallback.to_string()
}

pub fn json_bool_any(object: &Value, keys: &[&str], fallback: bool) -> bool {
    for key in keys {
        if let Some(value) = object.get(*key) {
            match value {
                Value::Bool(flag) => return *flag,
                Value::String(text) => {
                    if let Ok(flag) = text.parse::<bool>() {
                        return flag;
                    }
                }
                _ => {}
            }
        }
    }
    fallback
}

/// Converte timestamp numérico (segundos epoch) ou string em RFC 3339.
pub fn timestamp_from_value(value: Option<&Value>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => {
            let seconds = number
                .as_i64()
                .or_else(|| number.as_f64().map(|n| n as i64))
                .unwrap_or(0);
            if seconds > 0 {
                chrono::DateTime::<chrono::Utc>::from_timestamp(seconds, 0)
                    .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
                    .unwrap_or_default()
            } else {
                String::new()
            }
        }
        _ => String::new(),
    }
}

pub fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Extrai labels de `object` ou de um mapa `Labels`/`labels`.
pub fn labels_from_params(params: &Value, keys: &[&str]) -> Map<String, Value> {
    let mut out = Map::new();
    let Some(value) = param_value(params, keys) else {
        return out;
    };
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                if let Some(text) = value_to_string(item) {
                    out.insert(key.clone(), Value::String(text));
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                if let Some(text) = item.as_str() {
                    if let Some((key, value)) = text.split_once('=') {
                        if !key.is_empty() {
                            out.insert(key.to_string(), Value::String(value.to_string()));
                        }
                    }
                }
            }
        }
        _ => {}
    }
    out
}

/// Extrai env de objeto `{K: V}` ou array `["K=V", ...]`.
pub fn env_from_params(params: &Value, keys: &[&str]) -> Map<String, Value> {
    labels_from_params(params, keys)
}

pub fn labels_from_inspect(object: &Value) -> Map<String, Value> {
    let value = object
        .get("Labels")
        .or_else(|| object.get("labels"))
        .cloned()
        .unwrap_or(Value::Null);
    labels_from_params(&json!({"l": value}), &["l"])
}

pub fn string_list_from_value(value: Option<&Value>) -> Vec<String> {
    let Some(value) = value else {
        return Vec::new();
    };
    match value {
        Value::Array(items) => items
            .iter()
            .filter_map(value_to_string)
            .filter(|s| !s.is_empty())
            .collect(),
        Value::String(text) => text
            .split(',')
            .map(|part| part.trim().to_string())
            .filter(|part| !part.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

/// Faz split simples de comando em string respeitando aspas.
pub fn split_command(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escape = false;
    for ch in command.chars() {
        if escape {
            current.push(ch);
            escape = false;
            continue;
        }
        if ch == '\\' && quote.is_none() {
            escape = true;
            continue;
        }
        match quote {
            Some(q) if ch == q => {
                quote = None;
            }
            Some(_) => current.push(ch),
            None => match ch {
                '\'' | '"' => quote = Some(ch),
                c if c.is_whitespace() => {
                    if !current.is_empty() {
                        out.push(std::mem::take(&mut current));
                    }
                }
                c => current.push(c),
            },
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

pub fn validate_container_name(name: &str) -> HandlerResult<()> {
    if name.is_empty() {
        return Ok(());
    }
    if name.len() > 255 {
        return Err(invalid_params("Nome inválido: use até 255 caracteres."));
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Ok(());
    };
    if !first.is_ascii_alphanumeric() {
        return Err(invalid_params(
            "Nome inválido. Use letras, números, ponto, hífen ou sublinhado, começando por letra ou número.",
        ));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')) {
        return Err(invalid_params(
            "Nome inválido. Use letras, números, ponto, hífen ou sublinhado, começando por letra ou número.",
        ));
    }
    Ok(())
}

pub fn suggest_name(name: &str, taken: &[String]) -> String {
    let base = if name.is_empty() { "container" } else { name };
    for suffix in 2..1000 {
        let candidate = format!("{base}-{suffix}");
        if !taken.iter().any(|item| item == &candidate) {
            return candidate;
        }
    }
    String::new()
}

/// Remove prefixos `./`, `/` e sufixos `/` de nomes de entrada de tar.
pub fn normalize_entry_name(name: &str) -> String {
    let mut out = name;
    while let Some(rest) = out.strip_prefix("./") {
        out = rest;
    }
    while let Some(rest) = out.strip_prefix('/') {
        out = rest;
    }
    while out.len() > 1 && out.ends_with('/') {
        out = &out[..out.len() - 1];
    }
    out.to_string()
}

pub fn has_traversal(path: &str) -> bool {
    path.split('/').any(|part| part == "..")
}

/// Converte um parâmetro nulo em objeto vazio (tolerância a `params: null`).
pub fn params_object(params: &Value) -> Value {
    if params.is_object() {
        params.clone()
    } else if params.is_null() {
        json!({})
    } else {
        params.clone()
    }
}

fn json_value_matches(value: &Value, needle: &str) -> bool {
    match value {
        Value::String(text) => text.to_lowercase().contains(needle),
        Value::Number(number) => number.to_string().contains(needle),
        Value::Array(items) => items.iter().any(|item| json_value_matches(item, needle)),
        Value::Object(map) => map.values().any(|item| json_value_matches(item, needle)),
        _ => false,
    }
}

/// Aplica `filter` textual, `offset` e `limit` (0 = ilimitado, teto 1000)
/// sobre itens JSON de listagens, devolvendo `(itens_da_página, total_filtrado)`.
/// Valores negativos de `limit`/`offset` são rejeitados.
pub fn apply_list_params(
    mut items: Vec<Value>,
    params: &Value,
) -> HandlerResult<(Vec<Value>, usize)> {
    let filter = param_str(params, &["filter"])
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if !filter.is_empty() {
        items.retain(|item| json_value_matches(item, &filter));
    }
    let total = items.len();
    let limit_raw = param_i64(params, &["limit"]).unwrap_or(0);
    let offset_raw = param_i64(params, &["offset"]).unwrap_or(0);
    if limit_raw < 0 {
        return Err(invalid_params("limit deve ser um inteiro >= 0."));
    }
    if offset_raw < 0 {
        return Err(invalid_params("offset deve ser um inteiro >= 0."));
    }
    let limit = limit_raw as usize;
    let offset = offset_raw as usize;
    let page = items
        .into_iter()
        .skip(offset)
        .take(if limit == 0 {
            usize::MAX
        } else {
            limit.min(1000)
        })
        .collect();
    Ok((page, total))
}

#[cfg(test)]
mod list_param_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn apply_list_params_filters_paginates_and_returns_total() {
        let items = vec![
            json!({"id": "a", "name": "web"}),
            json!({"id": "b", "name": "db"}),
            json!({"id": "c", "name": "web-2"}),
        ];
        let (page, total) =
            apply_list_params(items.clone(), &json!({"filter": "WEB", "limit": 1})).unwrap();
        assert_eq!(total, 2);
        assert_eq!(page.len(), 1);
        assert_eq!(page[0]["id"], json!("a"));
        let (page2, total2) =
            apply_list_params(items.clone(), &json!({"offset": 1, "limit": 1})).unwrap();
        assert_eq!(total2, 3);
        assert_eq!(page2[0]["id"], json!("b"));
        let err = apply_list_params(items.clone(), &json!({"limit": -1})).unwrap_err();
        assert_eq!(err.error_code(), "PODSTACK_INVALID_PARAMS");
        let err = apply_list_params(items, &json!({"offset": -5})).unwrap_err();
        assert_eq!(err.error_code(), "PODSTACK_INVALID_PARAMS");
    }
}
