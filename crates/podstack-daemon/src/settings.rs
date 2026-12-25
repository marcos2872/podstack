// SPDX-License-Identifier: GPL-3.0-or-later
//! Serviço `settings.*`: leitura/escrita validada de `config.json` (`0600`).

use crate::admin::{current_runtime, RuntimeHandle};
use podstack_core::redact::redact_json;
use podstack_core::settings::Settings;
use podstack_core::CoreError;
use podstack_protocol::{codes, CallContext, RpcError, RpcService};
use serde_json::{json, Map, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

/// Métodos de configurações expostos no `control.sock`.
pub const METHODS: &[&str] = &[
    "settings.get",
    "settings.set",
    "settings.reset",
    "settings.schema",
];

/// Serviço de settings do daemon.
pub struct SettingsService {
    runtime: RuntimeHandle,
    write_lock: Mutex<()>,
}

impl SettingsService {
    pub fn new(runtime: RuntimeHandle) -> Self {
        Self {
            runtime,
            write_lock: Mutex::new(()),
        }
    }

    fn lock_writes(&self) -> std::sync::MutexGuard<'_, ()> {
        self.write_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn validation_error(message: impl Into<String>, key: Option<&str>) -> RpcError {
    let data = key
        .map(|key| json!({"detail": key, "key": key}))
        .unwrap_or_else(|| json!({}));
    RpcError::with_data(codes::PODSTACK_VALIDATION, message, data)
}

fn map_core_error(err: CoreError) -> RpcError {
    match err {
        CoreError::UnknownKey(key) => {
            validation_error("Chave de configuração desconhecida.", Some(&key))
        }
        CoreError::InvalidValue { key, message } => validation_error(
            format!("Valor inválido para '{key}': {message}"),
            Some(&key),
        ),
        other => RpcError::with_data(
            codes::JSONRPC_INTERNAL_ERROR,
            "Falha ao ler/gravar configurações.",
            json!({"detail": other.to_string()}),
        ),
    }
}

fn restart_required_key(key: &str) -> bool {
    matches!(
        key,
        "engine.mode"
            | "engine.socket"
            | "agent.mcp.enabled"
            | "agent.mcp.http.enabled"
            | "agent.mcp.httpPort"
    )
}

fn redacted_values(settings: &Settings) -> Value {
    match redact_json(&settings.to_json()) {
        Value::Object(map) => Value::Object(map),
        _ => Value::Object(Map::new()),
    }
}

impl RpcService for SettingsService {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        _ctx: &'a CallContext,
    ) -> Pin<Box<dyn Future<Output = Option<Result<Value, RpcError>>> + Send + 'a>> {
        Box::pin(async move {
            let runtime = current_runtime(&self.runtime);
            let config_file = &runtime.paths.config_file;
            let result: Result<Value, RpcError> = match method {
                "settings.get" => (|| {
                    let settings = Settings::load(config_file).map_err(map_core_error)?;
                    let defaults = Settings::defaults_for(&runtime.paths);
                    if let Some(key_value) = params.get("key") {
                        let key = key_value.as_str().ok_or_else(|| {
                            RpcError::invalid_params("O campo key deve ser uma string.")
                        })?;
                        if defaults.get(key).is_none() {
                            return Err(validation_error(
                                format!("Chave de configuração desconhecida: '{key}'."),
                                Some(key),
                            ));
                        }
                        let value = settings.get(key).cloned().unwrap_or(Value::Null);
                        let mut values = Map::new();
                        values.insert(key.to_string(), value);
                        Ok(json!({ "values": redact_json(&Value::Object(values)) }))
                    } else {
                        let values = redacted_values(&settings);
                        Ok(json!({ "values": values }))
                    }
                })(),
                "settings.set" => (|| {
                    let _write_guard = self.lock_writes();
                    let key = params
                        .get("key")
                        .and_then(Value::as_str)
                        .filter(|k| !k.trim().is_empty())
                        .ok_or_else(|| RpcError::invalid_params("Informe o campo key."))?;
                    let value = params
                        .get("value")
                        .cloned()
                        .ok_or_else(|| RpcError::invalid_params("Informe o campo value."))?;
                    let mut settings = Settings::load(config_file).map_err(map_core_error)?;
                    let previous = settings.get(key).cloned();
                    settings.set(key, value.clone()).map_err(map_core_error)?;
                    settings.save(config_file).map_err(map_core_error)?;
                    let changed = previous.as_ref() != Some(&value);
                    let restart_required = changed && restart_required_key(key);
                    Ok(json!({
                        "values": redacted_values(&settings),
                        "key": key,
                        "restartRequired": restart_required,
                    }))
                })(),
                "settings.reset" => (|| {
                    let _write_guard = self.lock_writes();
                    let defaults = Settings::defaults_for(&runtime.paths);
                    let current = Settings::load(config_file).map_err(map_core_error)?;
                    let (next, restart_required) = if let Some(key_value) = params.get("key") {
                        let key = key_value.as_str().ok_or_else(|| {
                            RpcError::invalid_params("O campo key deve ser uma string.")
                        })?;
                        let default = defaults.get(key).cloned().ok_or_else(|| {
                            validation_error(
                                format!("Chave de configuração desconhecida: '{key}'."),
                                Some(key),
                            )
                        })?;
                        let previous = current.get(key).cloned();
                        let mut next = current.clone();
                        next.set(key, default.clone()).map_err(map_core_error)?;
                        let changed = previous.as_ref() != Some(&default);
                        (next, changed && restart_required_key(key))
                    } else {
                        let restart = current
                            .keys()
                            .filter(|key| restart_required_key(key))
                            .any(|key| current.get(key) != defaults.get(key));
                        // Preserva chaves desconhecidas/migradas (schemaVersion,
                        // setup.*, network.proxy etc.) e repõe só as conhecidas.
                        let mut next = current.clone();
                        let default_map =
                            defaults.to_json().as_object().cloned().unwrap_or_default();
                        for (key, value) in default_map {
                            next.set(&key, value).map_err(map_core_error)?;
                        }
                        (next, restart)
                    };
                    next.save(config_file).map_err(map_core_error)?;
                    Ok(json!({
                        "values": redacted_values(&next),
                        "restartRequired": restart_required,
                    }))
                })(),
                "settings.schema" => Ok(json!({ "schema": Settings::schema_for(&runtime.paths) })),
                _ => return None,
            };
            Some(result)
        })
    }

    fn methods(&self) -> &'static [&'static str] {
        METHODS
    }
}
