// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings do V1 em `config.json` (`0600`), com defaults, schema e
//! `get/set` tipados por chave conhecida.
//!
//! Decisões do V1 refletidas nos defaults: `agent.policy = "trusted"` (D16),
//! `agent.exec.enabled = true` e `agent.files.enabled = true` (D17),
//! `agent.audit.retentionDays = 30` (D19b).

use crate::paths::Paths;
use crate::CoreError;
use serde_json::{json, Map, Value};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Lista de chaves conhecidas com tipo e validação básica.
#[derive(Debug, Clone)]
pub struct SettingSchema {
    pub key: &'static str,
    pub kind: &'static str,
    pub default: Value,
    pub description: &'static str,
}

fn defaults_values(paths: &Paths) -> Vec<(&'static str, Value)> {
    vec![
        ("general.language", json!("pt-BR")),
        ("appearance.theme", json!("system")),
        ("engine.mode", json!("rootless")),
        (
            "engine.socket",
            json!(paths.podman_socket.to_string_lossy()),
        ),
        ("agent.mcp.enabled", json!(false)),
        ("agent.policy", json!("trusted")),
        ("agent.trustDestructive", json!(false)),
        ("agent.exec.enabled", json!(true)),
        ("agent.files.enabled", json!(true)),
        ("agent.allowedLocalPaths", json!([])),
        ("agent.allowTools", json!([])),
        ("agent.denyTools", json!([])),
        ("agent.output.maxBytes", json!(65536)),
        ("agent.rateLimitPerMinute", json!(60)),
        ("agent.callTimeoutSeconds", json!(30)),
        ("agent.approval.timeoutSeconds", json!(120)),
        ("agent.audit.retentionDays", json!(30)),
        ("agent.allowRootful", json!(false)),
        ("agent.mcp.http.enabled", json!(false)),
        ("agent.mcp.httpPort", json!(7847)),
        ("machines.cpus", json!(2)),
        ("machines.memoryBytes", json!(4_294_967_296i64)),
        ("machines.diskBytes", json!(21_474_836_480i64)),
        ("machines.isolated", json!(false)),
        ("machines.default", Value::Null),
    ]
}

/// Settings carregados (mapa JSON de chave → valor).
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    values: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self::defaults()
    }
}

impl Settings {
    /// Defaults do V1 para os paths atuais do ambiente.
    pub fn defaults() -> Self {
        Self::defaults_for(&Paths::from_env())
    }

    /// Defaults do V1 para um conjunto de paths (testes).
    pub fn defaults_for(paths: &Paths) -> Self {
        let mut values = Map::new();
        for (key, value) in defaults_values(paths) {
            values.insert(key.to_string(), value);
        }
        Self { values }
    }

    /// Carrega `config.json`; arquivo ausente retorna defaults. Chaves
    /// desconhecidas são preservadas; chaves ausentes recebem o default.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        let path = path.as_ref();
        let mut settings = Self::defaults();
        if !path.exists() {
            return Ok(settings);
        }
        let contents = fs::read_to_string(path)?;
        if contents.trim().is_empty() {
            return Ok(settings);
        }
        let stored: Value = serde_json::from_str(&contents)?;
        let Some(map) = stored.as_object() else {
            return Err(CoreError::InvalidValue {
                key: "<root>".into(),
                message: "config.json deve ser um objeto JSON".into(),
            });
        };
        for (key, value) in map {
            settings.values.insert(key.clone(), value.clone());
        }
        Ok(settings)
    }

    /// Salva atomicamente com permissões `0600` (diretório pai `0700`) usando
    /// um temporário exclusivo por escrita (`create_new`), fsync e rename.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), CoreError> {
        static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                fs::create_dir_all(parent)?;
            }
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
                }
            }
        }
        let bytes = serde_json::to_vec_pretty(&Value::Object(self.values.clone()))?;
        let mut tmp = None;
        for _ in 0..64 {
            let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let candidate =
                path.with_extension(format!("json.tmp.{}.{}.{}", std::process::id(), seq, nanos));
            match fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&candidate)
            {
                Ok(mut file) => {
                    file.write_all(&bytes)?;
                    file.write_all(b"\n")?;
                    file.flush()?;
                    file.sync_all()?;
                    fs::set_permissions(&candidate, fs::Permissions::from_mode(0o600))?;
                    tmp = Some(candidate);
                    break;
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err.into()),
            }
        }
        let Some(tmp) = tmp else {
            return Err(CoreError::InvalidValue {
                key: "<config>".into(),
                message: "não foi possível reservar um arquivo temporário".into(),
            });
        };
        if let Err(err) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(err.into());
        }
        Ok(())
    }

    /// Valor da chave, se existir.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    /// Define uma chave conhecida validando tipo/faixa.
    pub fn set(&mut self, key: &str, value: Value) -> Result<(), CoreError> {
        validate_value(key, &value)?;
        self.values.insert(key.to_string(), value);
        Ok(())
    }

    /// Todas as chaves atuais.
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.values.keys()
    }

    /// Representação JSON completa (para `config show`/`settings.get`).
    pub fn to_json(&self) -> Value {
        Value::Object(self.values.clone())
    }

    pub fn policy_mode(&self) -> crate::policy::PolicyMode {
        match self
            .values
            .get("agent.policy")
            .and_then(Value::as_str)
            .unwrap_or("trusted")
        {
            "read-only" => crate::policy::PolicyMode::ReadOnly,
            "ask" => crate::policy::PolicyMode::Ask,
            _ => crate::policy::PolicyMode::Trusted,
        }
    }

    pub fn bool_value(&self, key: &str) -> Option<bool> {
        self.values.get(key).and_then(Value::as_bool)
    }

    pub fn u64_value(&self, key: &str) -> Option<u64> {
        self.values.get(key).and_then(Value::as_u64)
    }

    /// Schema JSON (array de `{key,type,default,description}`) usado por
    /// `config schema` e pela UI de Configurações.
    pub fn schema() -> Value {
        Self::schema_for(&Paths::from_env())
    }

    /// Schema JSON para um conjunto de paths explícito.
    pub fn schema_for(paths: &Paths) -> Value {
        Value::Array(
            defaults_values(paths)
                .into_iter()
                .map(|(key, default)| {
                    let kind = match &default {
                        Value::Bool(_) => "bool",
                        Value::Number(_) => "int",
                        Value::String(_) => "string",
                        Value::Array(_) => "array",
                        Value::Object(_) => "object",
                        Value::Null => "null",
                    };
                    json!({
                        "key": key,
                        "type": kind,
                        "default": default,
                        "description": description_for(key),
                    })
                })
                .collect(),
        )
    }
}

fn description_for(key: &str) -> &'static str {
    match key {
        "general.language" => "Idioma da interface (pt-BR ou en-US).",
        "appearance.theme" => "Tema: system, dark ou light.",
        "engine.mode" => "Modo do engine Podman: rootless ou rootful.",
        "engine.socket" => "Caminho do socket do Podman (override PODSTACK_PODMAN_SOCKET).",
        "agent.policy" => {
            "Modo de aprovação do agente: read-only, ask ou trusted (default trusted, D16)."
        }
        "agent.trustDestructive" => "No modo trusted, permite classe 2 sem perguntar.",
        "agent.exec.enabled" => "Habilita exec one-shot para agentes (default true, D17).",
        "agent.files.enabled" => {
            "Habilita transferência de arquivos/export/import para agentes (default true, D17)."
        }
        "agent.allowedLocalPaths" => "Diretórios canônicos permitidos para mounts/transferências.",
        "agent.allowTools" => "Allowlist de capabilities (vazio = todas do perfil).",
        "agent.denyTools" => "Denylist de capabilities (vence a allowlist).",
        "agent.output.maxBytes" => "Cap de saída por tool (16 KiB–1 MiB).",
        "agent.rateLimitPerMinute" => "Rate limit por cliente (10–300 chamadas/min).",
        "agent.callTimeoutSeconds" => "Espera síncrona máxima por tool longa (5–120 s).",
        "agent.approval.timeoutSeconds" => "Timeout de aprovação (15–300 s); expirar nega.",
        "agent.audit.retentionDays" => "Retenção da auditoria em dias (7–90).",
        "agent.allowRootful" => "Permite mutações de agente com engine rootful.",
        "agent.mcp.enabled" => "Liga o servidor MCP e o agent.sock (requer restart).",
        "agent.mcp.http.enabled" => "Transporte HTTP loopback (v2, requer restart).",
        "agent.mcp.httpPort" => "Porta loopback do MCP HTTP (v2).",
        "machines.cpus" => "vCPUs padrão para novas machines (1–256).",
        "machines.memoryBytes" => "Memória padrão das machines em bytes (≥ 1 GiB).",
        "machines.diskBytes" => "Disco padrão das machines em bytes (≥ 1 GiB).",
        "machines.isolated" => "Cria machines em modo isolado por padrão.",
        "machines.default" => "Nome da machine default do CLI (null = nenhuma).",
        _ => "",
    }
}

fn validate_value(key: &str, value: &Value) -> Result<(), CoreError> {
    let invalid = |message: &str| CoreError::InvalidValue {
        key: key.to_string(),
        message: message.to_string(),
    };
    let expect_bool = |v: &Value| -> Result<(), CoreError> {
        if v.is_boolean() {
            Ok(())
        } else {
            Err(invalid("esperado booleano"))
        }
    };
    let expect_string = |v: &Value| -> Result<(), CoreError> {
        if v.is_string() {
            Ok(())
        } else {
            Err(invalid("esperado string"))
        }
    };
    let expect_string_array = |v: &Value| -> Result<(), CoreError> {
        match v.as_array() {
            Some(items) if items.iter().all(Value::is_string) => Ok(()),
            _ => Err(invalid("esperado array de strings")),
        }
    };
    let expect_int_range = |v: &Value, min: u64, max: u64| -> Result<(), CoreError> {
        match v.as_u64() {
            Some(n) if n >= min && n <= max => Ok(()),
            _ => Err(invalid("inteiro fora da faixa permitida")),
        }
    };

    match key {
        "general.language" => {
            expect_string(value)?;
            match value.as_str() {
                Some("pt-BR") | Some("en-US") => Ok(()),
                _ => Err(invalid("use pt-BR ou en-US")),
            }
        }
        "appearance.theme" => {
            expect_string(value)?;
            match value.as_str() {
                Some("system") | Some("dark") | Some("light") => Ok(()),
                _ => Err(invalid("use system, dark ou light")),
            }
        }
        "engine.mode" => {
            expect_string(value)?;
            match value.as_str() {
                Some("rootless") | Some("rootful") => Ok(()),
                _ => Err(invalid("use rootless ou rootful")),
            }
        }
        "engine.socket" => expect_string(value),
        "agent.mcp.enabled"
        | "agent.trustDestructive"
        | "agent.exec.enabled"
        | "agent.files.enabled"
        | "agent.allowRootful"
        | "agent.mcp.http.enabled" => expect_bool(value),
        "agent.policy" => {
            expect_string(value)?;
            match value.as_str() {
                Some("read-only") | Some("ask") | Some("trusted") => Ok(()),
                _ => Err(invalid("use read-only, ask ou trusted")),
            }
        }
        "agent.allowedLocalPaths" | "agent.allowTools" | "agent.denyTools" => {
            expect_string_array(value)
        }
        "agent.output.maxBytes" => expect_int_range(value, 16 * 1024, 1024 * 1024),
        "agent.rateLimitPerMinute" => expect_int_range(value, 10, 300),
        "agent.callTimeoutSeconds" => expect_int_range(value, 5, 120),
        "agent.approval.timeoutSeconds" => expect_int_range(value, 15, 300),
        "agent.audit.retentionDays" => expect_int_range(value, 7, 90),
        "agent.mcp.httpPort" => expect_int_range(value, 1, 65535),
        "machines.cpus" => expect_int_range(value, 1, 256),
        "machines.memoryBytes" => {
            expect_int_range(value, 1024 * 1024 * 1024, 1024 * 1024 * 1024 * 1024)
        }
        "machines.diskBytes" => {
            expect_int_range(value, 1024 * 1024 * 1024, 64 * 1024 * 1024 * 1024 * 1024)
        }
        "machines.isolated" => expect_bool(value),
        "machines.default" => match value {
            Value::Null => Ok(()),
            Value::String(_) => Ok(()),
            _ => Err(invalid("esperado string ou null")),
        },
        _ => Err(CoreError::UnknownKey(key.to_string())),
    }
}
