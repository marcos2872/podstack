// SPDX-License-Identifier: GPL-3.0-or-later
//! Contextos locais (`~/.config/podstack/contexts.json`, `0600`).

use crate::errors::CliFailure;
use crate::globals::Globals;
use podstack_core::paths::{self, Paths};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;

pub fn contexts_path() -> PathBuf {
    if let Ok(value) = std::env::var("PODSTACK_CONTEXT_FILE") {
        if !value.trim().is_empty() {
            return PathBuf::from(value);
        }
    }
    let paths = Paths::from_env();
    paths
        .config_file
        .parent()
        .map(|dir| dir.join("contexts.json"))
        .unwrap_or_else(|| PathBuf::from("contexts.json"))
}

#[derive(Debug, Clone, Default)]
pub struct ContextFile {
    pub current: Option<String>,
    pub contexts: BTreeMap<String, Value>,
}

impl ContextFile {
    pub fn load() -> Result<Self, CliFailure> {
        let path = contexts_path();
        if !path.exists() {
            return Ok(Self::default());
        }
        let contents = fs::read_to_string(&path)
            .map_err(|err| CliFailure::internal(format!("falha ao ler contextos: {err}")))?;
        if contents.trim().is_empty() {
            return Ok(Self::default());
        }
        let value: Value = serde_json::from_str(&contents)
            .map_err(|err| CliFailure::internal(format!("contexts.json inválido: {err}")))?;
        let mut out = Self::default();
        if let Some(current) = value.get("current").and_then(Value::as_str) {
            out.current = Some(current.to_string());
        }
        if let Some(contexts) = value.get("contexts").and_then(Value::as_object) {
            for (name, item) in contexts {
                out.contexts.insert(name.clone(), item.clone());
            }
        }
        Ok(out)
    }

    pub fn save(&self) -> Result<(), CliFailure> {
        let path = contexts_path();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                if !parent.exists() {
                    fs::create_dir_all(parent).map_err(|err| {
                        CliFailure::internal(format!(
                            "falha ao criar diretório de contextos: {err}"
                        ))
                    })?;
                }
                let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
            }
        }
        let mut contexts = Map::new();
        for (name, value) in &self.contexts {
            contexts.insert(name.clone(), value.clone());
        }
        let payload = json!({
            "current": self.current,
            "contexts": Value::Object(contexts),
        });
        let bytes = serde_json::to_vec_pretty(&payload)
            .map_err(|err| CliFailure::internal(format!("falha ao serializar contextos: {err}")))?;
        let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
        {
            use std::io::Write;
            let mut file = fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&tmp)
                .map_err(|err| {
                    CliFailure::internal(format!("falha ao abrir contexts.json: {err}"))
                })?;
            file.write_all(&bytes)
                .and_then(|_| file.write_all(b"\n"))
                .map_err(|err| {
                    CliFailure::internal(format!("falha ao escrever contexts.json: {err}"))
                })?;
            file.flush().ok();
        }
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        fs::rename(&tmp, &path)
            .map_err(|err| CliFailure::internal(format!("falha ao salvar contexts.json: {err}")))?;
        Ok(())
    }

    pub fn effective_current(&self) -> String {
        self.current
            .clone()
            .unwrap_or_else(|| "default".to_string())
    }

    pub fn socket_for(&self, name: &str) -> Option<PathBuf> {
        if let Some(entry) = self.contexts.get(name) {
            if let Some(socket) = entry.get("socket").and_then(Value::as_str) {
                if !socket.trim().is_empty() {
                    return Some(PathBuf::from(socket));
                }
            }
        }
        if name == "default" {
            return Some(paths::control_socket());
        }
        None
    }

    /// Lista efetiva incluindo o contexto embutido `default`.
    pub fn entries(&self) -> Vec<Value> {
        let current = self.effective_current();
        let mut names: Vec<String> = self.contexts.keys().cloned().collect();
        if !names.iter().any(|n| n == "default") {
            names.push("default".to_string());
        }
        names.sort();
        names
            .into_iter()
            .map(|name| {
                let socket = self
                    .socket_for(&name)
                    .map(|p| p.to_string_lossy().into_owned());
                let mut item = self
                    .contexts
                    .get(&name)
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                if !item.is_object() {
                    item = json!({});
                }
                if let Some(obj) = item.as_object_mut() {
                    obj.insert("name".into(), json!(name));
                    obj.insert("current".into(), json!(name == current));
                    if let Some(socket) = socket {
                        obj.entry("socket").or_insert(json!(socket));
                    }
                }
                item
            })
            .collect()
    }
}

/// Resolve o socket segundo a precedência:
/// `--socket` > `PODSTACK_SOCKET` > `PODSTACK_CONTROL_SOCKET` > contexto > default.
pub fn resolve_socket(globals: &Globals) -> Result<PathBuf, CliFailure> {
    if let Some(socket) = &globals.socket {
        return Ok(socket.clone());
    }
    if let Ok(value) = std::env::var("PODSTACK_SOCKET") {
        if !value.trim().is_empty() {
            return Ok(PathBuf::from(value));
        }
    }
    if let Ok(value) = std::env::var("PODSTACK_CONTROL_SOCKET") {
        if !value.trim().is_empty() {
            return Ok(PathBuf::from(value));
        }
    }
    let file = ContextFile::load()?;
    let explicit_context = globals.context.clone();
    let name = match explicit_context {
        Some(name) => Some(name),
        None => file.current.clone(),
    };
    if let Some(name) = name {
        if let Some(socket) = file.socket_for(&name) {
            return Ok(socket);
        }
        return Err(CliFailure::from_rpc(
            podstack_protocol::RpcError::not_found(format!("contexto '{name}' não encontrado")),
        ));
    }
    Ok(paths::control_socket())
}
