// SPDX-License-Identifier: GPL-3.0-or-later
//! Persistência em `data_dir`: índice `machines.json` + `<id>/meta.json` e
//! `<id>/config.json`, com descoberta tolerante de metadados legados do app C++.

use crate::error::{io_error, not_found};
use crate::model::MachineMeta;
use crate::util::{atomic_write, ensure_private_dir, now_iso, valid_machine_id};
use podstack_protocol::RpcError;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            lock: Arc::new(Mutex::new(())),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn ensure_root(&self) -> Result<(), RpcError> {
        ensure_private_dir(&self.root).map_err(|e| {
            io_error(
                "Não foi possível criar o diretório de machines.",
                e.to_string(),
            )
        })
    }

    pub fn machine_dir(&self, id: &str) -> Result<PathBuf, RpcError> {
        if !valid_machine_id(id) {
            return Err(crate::error::invalid_params(
                "Identificador de machine inválido.",
                id,
            ));
        }
        Ok(self.root.join(id))
    }

    pub fn index_path(&self) -> PathBuf {
        self.root.join("machines.json")
    }

    fn normalize_loaded(&self, mut meta: MachineMeta, dir: &Path) -> Option<MachineMeta> {
        if meta.id.is_empty() {
            if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
                meta.id = name.to_string();
            }
        }
        if !valid_machine_id(&meta.id) {
            return None;
        }
        if meta.name.is_empty() {
            return None;
        }
        if meta.state.is_empty() {
            meta.state = "stopped".into();
        }
        if meta.distro_version.is_empty() {
            meta.distro_version = String::new();
        }
        if meta.arch.is_empty() {
            meta.arch = "amd64".into();
        }
        if meta.cpus == 0 {
            meta.cpus = 2;
        }
        // Caminhos: tolera metadados legados com caminho relativo/ausente.
        let resolve = |value: &str, default_name: &str| -> String {
            let candidate = if value.is_empty() {
                dir.join(default_name)
            } else {
                let p = PathBuf::from(value);
                if p.is_absolute() {
                    p
                } else {
                    dir.join(p)
                }
            };
            if candidate.exists() {
                candidate.to_string_lossy().into_owned()
            } else if !value.is_empty() && Path::new(value).is_absolute() {
                value.to_string()
            } else {
                candidate.to_string_lossy().into_owned()
            }
        };
        if meta.disk_path.is_empty() || !Path::new(&meta.disk_path).exists() {
            let resolved = resolve(&meta.disk_path, "disk.qcow2");
            if Path::new(&resolved).exists() || meta.disk_path.is_empty() {
                meta.disk_path = resolved;
            }
        }
        if meta.seed_path.is_empty() || !Path::new(&meta.seed_path).exists() {
            let resolved = resolve(&meta.seed_path, "seed.iso");
            if Path::new(&resolved).exists() || meta.seed_path.is_empty() {
                meta.seed_path = resolved;
            }
        }
        if meta.ssh_key_path.is_empty() || !Path::new(&meta.ssh_key_path).exists() {
            let resolved = resolve(&meta.ssh_key_path, "id_ed25519");
            if Path::new(&resolved).exists() || meta.ssh_key_path.is_empty() {
                meta.ssh_key_path = resolved;
            }
        }
        if meta.created_at.is_empty() {
            meta.created_at = now_iso();
        }
        if meta.updated_at.is_empty() {
            meta.updated_at = meta.created_at.clone();
        }
        meta.normalize_ports();
        Some(meta)
    }

    fn read_meta_file(&self, dir: &Path, file: &str) -> Option<MachineMeta> {
        let path = dir.join(file);
        let bytes = fs::read(&path).ok()?;
        let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        let meta: MachineMeta = serde_json::from_value(value).ok()?;
        self.normalize_loaded(meta, dir)
    }

    /// Lista todas as machines conhecidas (índice + diretórios `meta.json`/`config.json`).
    /// Tolerante a arquivos corrompidos: entradas inválidas são ignoradas.
    pub fn load_all(&self) -> Result<Vec<MachineMeta>, RpcError> {
        let _guard = self.lock();
        self.load_all_inner()
    }

    fn load_all_inner(&self) -> Result<Vec<MachineMeta>, RpcError> {
        self.ensure_root()?;
        let mut ordered: Vec<MachineMeta> = Vec::new();
        let mut seen: Vec<String> = Vec::new();

        // Índice primeiro (mais recente), com fallback silencioso se corrompido.
        if let Ok(bytes) = fs::read(self.index_path()) {
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                let entries = value
                    .get("machines")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .or_else(|| value.as_array().cloned())
                    .unwrap_or_default();
                for entry in entries {
                    if let Ok(meta) = serde_json::from_value::<MachineMeta>(entry) {
                        if meta.id.is_empty() {
                            continue;
                        }
                        let Ok(dir) = self.machine_dir(&meta.id) else {
                            continue;
                        };
                        if let Some(normalized) = self.normalize_loaded(meta, &dir) {
                            if !seen.contains(&normalized.id) {
                                seen.push(normalized.id.clone());
                                ordered.push(normalized);
                            }
                        }
                    }
                }
            }
        }

        // Descoberta em diretórios (migração D12: C++ escreve meta.json mas não lê).
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default();
                if name.starts_with('.') || !valid_machine_id(name) {
                    continue;
                }
                dirs.push(path);
            }
        }
        dirs.sort();
        for dir in dirs {
            let meta = self
                .read_meta_file(&dir, "meta.json")
                .or_else(|| self.read_meta_file(&dir, "config.json"));
            if let Some(meta) = meta {
                if !seen.contains(&meta.id) {
                    seen.push(meta.id.clone());
                    ordered.push(meta);
                }
            }
        }
        Ok(ordered)
    }

    pub fn list(&self) -> Result<Vec<MachineMeta>, RpcError> {
        self.load_all()
    }

    pub fn find<'a>(&self, items: &'a [MachineMeta], id_or_name: &str) -> Option<&'a MachineMeta> {
        items
            .iter()
            .find(|m| m.id == id_or_name)
            .or_else(|| items.iter().find(|m| m.name == id_or_name))
    }

    pub fn get(&self, id_or_name: &str) -> Result<MachineMeta, RpcError> {
        let items = self.load_all()?;
        self.find(&items, id_or_name)
            .cloned()
            .ok_or_else(|| not_found("Machine não encontrada.", id_or_name))
    }

    /// Grava `meta.json`/`config.json` da machine sem tocar no índice.
    pub fn write_meta_files(&self, meta: &MachineMeta) -> Result<MachineMeta, RpcError> {
        let _guard = self.lock();
        self.write_meta_files_inner(meta)
    }

    fn write_meta_files_inner(&self, meta: &MachineMeta) -> Result<MachineMeta, RpcError> {
        self.ensure_root()?;
        let mut copy = meta.clone();
        copy.updated_at = now_iso();
        if copy.created_at.is_empty() {
            copy.created_at = copy.updated_at.clone();
        }
        let dir = self.machine_dir(&copy.id)?;
        ensure_private_dir(&dir).map_err(|e| {
            io_error(
                "Não foi possível criar o diretório da machine.",
                e.to_string(),
            )
        })?;
        let payload = serde_json::to_vec_pretty(&copy)
            .map_err(|e| io_error("Não foi possível serializar metadados.", e.to_string()))?;
        atomic_write(&dir.join("meta.json"), &payload, 0o600)
            .map_err(|e| io_error("Não foi possível gravar meta.json.", e.to_string()))?;
        atomic_write(&dir.join("config.json"), &payload, 0o600)
            .map_err(|e| io_error("Não foi possível gravar config.json.", e.to_string()))?;
        Ok(copy)
    }

    pub fn persist(&self, meta: &MachineMeta) -> Result<MachineMeta, RpcError> {
        let _guard = self.lock();
        let copy = self.write_meta_files_inner(meta)?;
        let mut items = self.load_all_inner()?;
        if let Some(existing) = items.iter_mut().find(|m| m.id == copy.id) {
            *existing = copy.clone();
        } else {
            items.push(copy.clone());
        }
        self.write_index_inner(&items)?;
        Ok(copy)
    }

    /// Atualiza o índice de forma atômica a partir do estado mais recente:
    /// remove `remove_id` (se houver) e insere/substitui `meta` na mesma seção
    /// crítica, sem perder escritas concorrentes de outras machines.
    pub fn commit_index(
        &self,
        remove_id: Option<&str>,
        meta: &MachineMeta,
    ) -> Result<(), RpcError> {
        let _guard = self.lock();
        let items = self.load_all_inner()?;
        let mut next: Vec<MachineMeta> = items
            .into_iter()
            .filter(|m| Some(m.id.as_str()) != remove_id && m.id != meta.id)
            .collect();
        next.push(meta.clone());
        self.write_index_inner(&next)
    }

    fn write_index_inner(&self, items: &[MachineMeta]) -> Result<(), RpcError> {
        let payload = serde_json::to_value(serde_json::json!({
            "version": 1,
            "machines": items,
        }))
        .map_err(|e| io_error("Não foi possível serializar índice.", e.to_string()))?;
        let bytes = serde_json::to_vec_pretty(&payload)
            .map_err(|e| io_error("Não foi possível serializar índice.", e.to_string()))?;
        atomic_write(&self.index_path(), &bytes, 0o600)
            .map_err(|e| io_error("Não foi possível gravar machines.json.", e.to_string()))
    }

    pub fn remove_from_index(&self, id: &str) -> Result<(), RpcError> {
        let _guard = self.lock();
        let items: Vec<MachineMeta> = self
            .load_all_inner()?
            .into_iter()
            .filter(|m| m.id != id)
            .collect();
        self.write_index_inner(&items)
    }
}
