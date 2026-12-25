// SPDX-License-Identifier: GPL-3.0-or-later
//! Operações longas (`op_*`) com estado durável em JSON `0600`.
//!
//! Usado por MCP/CLI para `operations get/cancel/list` e pelo daemon para
//! operações que sobrevivem à conexão.

use crate::CoreError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Estado de uma operação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationState {
    Queued,
    Running,
    WaitingApproval,
    Succeeded,
    Failed,
    Cancelled,
}

impl OperationState {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Cancelled)
    }
}

/// Registro de operação.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Operation {
    pub id: String,
    pub capability: String,
    pub state: OperationState,
    pub progress: Option<Value>,
    pub result: Option<Value>,
    pub error: Option<Value>,
    pub created_at: String,
    pub updated_at: String,
    /// TTL em segundos após término (o daemon/MCP faz a coleta).
    pub ttl_seconds: u64,
}

/// Store simples de operações com persistência JSON.
#[derive(Debug, Clone)]
pub struct OperationStore {
    path: Option<PathBuf>,
    operations: Vec<Operation>,
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn new_operation_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("op_{ts:x}_{n:x}_{:x}", std::process::id())
}

impl OperationStore {
    /// Store em memória.
    pub fn memory() -> Self {
        Self {
            path: None,
            operations: Vec::new(),
        }
    }

    /// Abre/carrega o store em `path` (arquivo ausente = vazio).
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        let path = path.as_ref().to_path_buf();
        if path.exists() {
            let contents = fs::read_to_string(&path)?;
            if contents.trim().is_empty() {
                return Ok(Self {
                    path: Some(path),
                    operations: Vec::new(),
                });
            }
            let ops: Vec<Operation> = serde_json::from_str(&contents)?;
            Ok(Self {
                path: Some(path),
                operations: ops,
            })
        } else {
            Ok(Self {
                path: Some(path),
                operations: Vec::new(),
            })
        }
    }

    fn flush(&self) -> Result<(), CoreError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                fs::create_dir_all(parent)?;
                fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
            }
        }
        let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
        let bytes = serde_json::to_vec_pretty(&self.operations)?;
        {
            let mut file = fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&tmp)?;
            use std::io::Write;
            file.write_all(&bytes)?;
            file.flush()?;
        }
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Cria uma operação em `Queued` com TTL default de 1 h.
    pub fn create(&mut self, capability: impl Into<String>) -> Result<Operation, CoreError> {
        self.create_with_id(new_operation_id(), capability, OperationState::Queued)
    }

    /// Registra uma operação com ID explícito (ex.: job do daemon) e estado inicial.
    pub fn create_with_id(
        &mut self,
        id: impl Into<String>,
        capability: impl Into<String>,
        state: OperationState,
    ) -> Result<Operation, CoreError> {
        let now = now_rfc3339();
        let id = id.into();
        if self.operations.iter().any(|op| op.id == id) {
            return Err(CoreError::InvalidValue {
                key: id,
                message: "operação já registrada".into(),
            });
        }
        let op = Operation {
            id,
            capability: capability.into(),
            state,
            progress: None,
            result: None,
            error: None,
            created_at: now.clone(),
            updated_at: now,
            ttl_seconds: 3600,
        };
        self.operations.push(op.clone());
        self.flush()?;
        Ok(op)
    }

    pub fn get(&self, id: &str) -> Option<&Operation> {
        self.operations.iter().find(|op| op.id == id)
    }

    /// Atualiza estado/progresso/resultado/erro; devolve a operação nova.
    pub fn update(
        &mut self,
        id: &str,
        state: OperationState,
        progress: Option<Value>,
        result: Option<Value>,
        error: Option<Value>,
    ) -> Result<Operation, CoreError> {
        let Some(op) = self.operations.iter_mut().find(|op| op.id == id) else {
            return Err(CoreError::OperationNotFound(id.to_string()));
        };
        op.state = state;
        if progress.is_some() {
            op.progress = progress;
        }
        if result.is_some() {
            op.result = result;
        }
        if error.is_some() {
            op.error = error;
        }
        op.updated_at = now_rfc3339();
        let cloned = op.clone();
        self.flush()?;
        Ok(cloned)
    }

    /// Marca como cancelada se ainda não terminal.
    pub fn cancel(&mut self, id: &str) -> Result<Operation, CoreError> {
        let Some(op) = self.operations.iter().find(|op| op.id == id) else {
            return Err(CoreError::OperationNotFound(id.to_string()));
        };
        if op.state.is_terminal() {
            return Ok(op.clone());
        }
        self.update(id, OperationState::Cancelled, None, None, None)
    }

    pub fn list(&self) -> &[Operation] {
        &self.operations
    }
}
