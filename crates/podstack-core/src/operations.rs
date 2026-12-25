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

/// Teto de operações retidas no store (as mais antigas são descartadas).
pub const MAX_OPERATIONS: usize = 500;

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
            let mut store = Self {
                path: Some(path),
                operations: ops,
            };
            let interrupted = store.sanitize_after_restart();
            let pruned = store.prune_state();
            if interrupted || pruned > 0 {
                store.flush()?;
            }
            Ok(store)
        } else {
            Ok(Self {
                path: Some(path),
                operations: Vec::new(),
            })
        }
    }

    /// Marca operações não terminais órfãs de um reinício como falhas.
    fn sanitize_after_restart(&mut self) -> bool {
        let now = now_rfc3339();
        let mut changed = false;
        for op in &mut self.operations {
            if !op.state.is_terminal() {
                op.state = OperationState::Failed;
                op.error = Some(serde_json::json!({
                    "code": "PODSTACK_INTERRUPTED",
                    "message": "operação interrompida pelo reinício do daemon",
                    "retryable": false,
                }));
                op.updated_at = now.clone();
                changed = true;
            }
        }
        changed
    }

    fn is_expired(op: &Operation, now: chrono::DateTime<chrono::Utc>) -> bool {
        if !op.state.is_terminal() {
            return false;
        }
        let parsed = chrono::DateTime::parse_from_rfc3339(&op.updated_at)
            .or_else(|_| chrono::DateTime::parse_from_rfc3339(&op.created_at))
            .ok()
            .map(|dt| dt.with_timezone(&chrono::Utc));
        let Some(updated) = parsed else {
            return false;
        };
        // TTL persistido pode vir corrompido (ex.: u64::MAX); limita a um
        // horizonte são e evita overflow de `DateTime + Duration`.
        const MAX_TTL_SECONDS: u64 = 30 * 24 * 3600;
        let ttl = match chrono::Duration::try_seconds(op.ttl_seconds.min(MAX_TTL_SECONDS) as i64) {
            Some(ttl) => ttl,
            None => return false,
        };
        match updated.checked_add_signed(ttl) {
            Some(expires) => expires <= now,
            None => false,
        }
    }

    fn oldest_index(&self, terminal_only: bool) -> Option<usize> {
        self.operations
            .iter()
            .enumerate()
            .filter(|(_, op)| !terminal_only || op.state.is_terminal())
            .min_by(|(_, a), (_, b)| {
                a.updated_at
                    .cmp(&b.updated_at)
                    .then_with(|| a.created_at.cmp(&b.created_at))
            })
            .map(|(index, _)| index)
    }

    fn prune_state(&mut self) -> usize {
        let now = chrono::Utc::now();
        let before = self.operations.len();
        self.operations.retain(|op| !Self::is_expired(op, now));
        while self.operations.len() > MAX_OPERATIONS {
            // Nunca descarta operações ativas (Queued/Running/WaitingApproval):
            // perder o registro quebra updates/consultas em andamento. O teto
            // só pressiona operações terminais.
            let Some(index) = self.oldest_index(true) else {
                break;
            };
            self.operations.remove(index);
        }
        before.saturating_sub(self.operations.len())
    }

    /// Remove operações terminais expiradas/respeita o limite e persiste.
    pub fn prune_and_persist(&mut self) -> Result<usize, CoreError> {
        let removed = self.prune_state();
        if removed > 0 {
            self.flush()?;
        }
        Ok(removed)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_marks_non_terminal_operations_interrupted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("operations.json");
        {
            let mut store = OperationStore::open(&path).unwrap();
            store
                .create_with_id("op_restart", "machines.create", OperationState::Running)
                .unwrap();
        }
        let reopened = OperationStore::open(&path).unwrap();
        let op = reopened.get("op_restart").expect("operação persistida");
        assert_eq!(op.state, OperationState::Failed);
        let error = op.error.as_ref().expect("erro de interrupção");
        assert_eq!(error["code"], "PODSTACK_INTERRUPTED");
    }

    #[test]
    fn prune_expires_terminal_operations_and_caps_list() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("operations.json");
        let mut op = Operation {
            id: "op_old".into(),
            capability: "images.pull".into(),
            state: OperationState::Succeeded,
            progress: None,
            result: None,
            error: None,
            created_at: "2000-01-01T00:00:00.000Z".into(),
            updated_at: "2000-01-01T00:00:00.000Z".into(),
            ttl_seconds: 1,
        };
        let mut ops = vec![op.clone()];
        op.id = "op_keep".into();
        op.updated_at = "2999-01-01T00:00:00.000Z".into();
        op.created_at = "2999-01-01T00:00:00.000Z".into();
        op.ttl_seconds = 3600;
        ops.push(op);
        std::fs::write(&path, serde_json::to_vec(&ops).unwrap()).unwrap();
        let store = OperationStore::open(&path).unwrap();
        assert!(store.get("op_old").is_none());
        assert!(store.get("op_keep").is_some());

        // Cap: excedente de operações terminais antigas é descartado.
        let mut many = Vec::new();
        for i in 0..(MAX_OPERATIONS + 5) {
            many.push(Operation {
                id: format!("op_{i:04}"),
                capability: "images.pull".into(),
                state: OperationState::Succeeded,
                progress: None,
                result: None,
                error: None,
                created_at: format!("2999-01-01T00:{:02}:{:02}.000Z", i / 60, i % 60),
                updated_at: format!("2999-01-01T00:{:02}:{:02}.000Z", i / 60, i % 60),
                ttl_seconds: 3600,
            });
        }
        fs::write(&path, serde_json::to_vec(&many).unwrap()).unwrap();
        let mut capped = OperationStore::open(&path).unwrap();
        assert_eq!(capped.list().len(), MAX_OPERATIONS);
        let removed = capped.prune_and_persist().unwrap();
        assert_eq!(removed, 0);
    }

    #[test]
    fn prune_preserves_active_operations_above_cap() {
        let mut store = OperationStore::memory();
        for i in 0..(MAX_OPERATIONS + 7) {
            let state = match i % 3 {
                0 => OperationState::Queued,
                1 => OperationState::Running,
                _ => OperationState::WaitingApproval,
            };
            store
                .create_with_id(format!("op_active_{i:04}"), "images.pull", state)
                .unwrap();
        }
        assert_eq!(store.list().len(), MAX_OPERATIONS + 7);
        assert_eq!(store.prune_and_persist().unwrap(), 0);
        assert_eq!(store.list().len(), MAX_OPERATIONS + 7);
    }

    #[test]
    fn huge_persisted_ttl_does_not_panic_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("operations.json");
        let ops = vec![Operation {
            id: "op_huge_ttl".into(),
            capability: "images.pull".into(),
            state: OperationState::Succeeded,
            progress: None,
            result: None,
            error: None,
            created_at: now_rfc3339(),
            updated_at: now_rfc3339(),
            ttl_seconds: u64::MAX,
        }];
        std::fs::write(&path, serde_json::to_vec(&ops).unwrap()).unwrap();
        let store = OperationStore::open(&path).unwrap();
        assert!(store.get("op_huge_ttl").is_some());
    }
}
