// SPDX-License-Identifier: GPL-3.0-or-later
//! Estado de agente do daemon: tokens, política, aprovações, auditoria e
//! operações. Toda autoridade de consentimento vive aqui, nunca no processo
//! MCP.

use chrono::{Duration as ChronoDuration, SecondsFormat, Utc};
use podstack_core::audit::AuditLog;
use podstack_core::capabilities;
use podstack_core::operations::{OperationState, OperationStore};
use podstack_core::paths::Paths;
use podstack_core::policy::{
    evaluate, ApprovalDecision, ApprovalRequest, PolicyConfig, PolicyOutcome, RiskClass,
};
use podstack_core::redact::redact_json;
use podstack_core::settings::Settings;
use podstack_protocol::{codes, RpcError};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{BufRead, Read, Seek, SeekFrom};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

/// Identidade autenticada de uma conexão de agente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientIdentity {
    /// Id canônico derivado do arquivo de token (`<client>.token`).
    pub id: String,
    /// Rótulo autodeclarado no `agent.hello` (apenas auditoria).
    pub name: String,
    pub version: String,
    pub pid: Option<u64>,
    /// SHA-256 do token usado no `agent.hello`; revalidado a cada chamada
    /// para invalidar sessões quando o token/cliente é revogado ou rotacionado.
    pub token_fingerprint: String,
}

struct PendingApproval {
    request: ApprovalRequest,
    client_id: String,
    args_hash: String,
    expires_instant: Instant,
    decision_tx: Option<oneshot::Sender<ApprovalDecision>>,
}

#[derive(Debug, Clone)]
struct SessionApproval {
    client_id: String,
    capability: String,
    args_hash: String,
    expires_instant: Instant,
    approval_id: String,
}

#[derive(Default)]
struct ApprovalState {
    pending: HashMap<String, PendingApproval>,
    sessions: Vec<SessionApproval>,
    counter: u64,
}

/// Espera de uma aprovação pendente.
pub struct ApprovalWait {
    pub id: String,
    pub request: ApprovalRequest,
    receiver: oneshot::Receiver<ApprovalDecision>,
}

impl ApprovalWait {
    /// Aguarda decisão até `timeout`; expirar devolve `None` (nega).
    pub async fn wait(self, timeout: Duration) -> Option<ApprovalDecision> {
        match tokio::time::timeout(timeout, self.receiver).await {
            Ok(Ok(decision)) => Some(decision),
            _ => None,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }
}

enum IdempotencyState {
    Pending(tokio::sync::watch::Sender<bool>),
    Ready(Value),
}

struct IdempotencyEntry {
    at: Instant,
    fingerprint: String,
    state: IdempotencyState,
}

/// Resultado da reserva atômica de uma chave de idempotência.
pub(crate) enum IdempotencyReservation {
    /// Já executada: devolve o resultado em cache.
    Cached(Value),
    /// Esta chamada reservou a chave e deve executar a mutação.
    Acquired,
    /// Outra chamada está executando a mesma chave; aguardar mudança.
    Wait(tokio::sync::watch::Receiver<bool>),
}

/// Limite de entradas mantidas no cache incremental de auditoria (mais
/// recentes); evita crescimento ilimitado em memória.
pub const MAX_AUDIT_CACHE_ENTRIES: usize = 10_000;

#[derive(Default)]
struct AuditCache {
    path: Option<PathBuf>,
    dev: u64,
    ino: u64,
    mtime_ns: i128,
    offset: u64,
    tail_hash: Vec<u8>,
    entries: Arc<VecDeque<Value>>,
}

/// Hash dos até 256 bytes imediatamente antes de `end` (para detectar
/// truncate+regrow no mesmo inode com tamanho maior que o offset em cache).
fn audit_tail_hash(file: &mut fs::File, end: u64) -> Option<Vec<u8>> {
    let start = end.saturating_sub(256);
    let len = (end - start) as usize;
    let mut bytes = vec![0u8; len];
    if len > 0 {
        file.seek(SeekFrom::Start(start)).ok()?;
        file.read_exact(&mut bytes).ok()?;
    }
    Some(Sha256::digest(&bytes).to_vec())
}

/// Runtime de agente compartilhado pelo daemon (uma instância por processo).
pub struct AgentRuntime {
    pub paths: Paths,
    audit: Mutex<AuditLog>,
    operations: Mutex<OperationStore>,
    approvals: Mutex<ApprovalState>,
    rate_limits: Mutex<HashMap<String, VecDeque<Instant>>>,
    idempotency: Mutex<HashMap<String, IdempotencyEntry>>,
    audit_cache: Mutex<AuditCache>,
    approval_timeout_override: Option<Duration>,
    call_timeout_override: Option<Duration>,
    /// Modo ativo do engine no daemon (aplicado no startup); `None` usa settings.
    engine_mode: Option<String>,
}

impl std::fmt::Debug for AgentRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentRuntime")
            .field("paths", &self.paths)
            .finish()
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Serialização canônica (chaves de objeto ordenadas) usada no hash de args.
pub fn canonical_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = String::from("{");
            for (idx, key) in keys.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_default());
                out.push(':');
                out.push_str(&canonical_json(&map[*key]));
            }
            out.push('}');
            out
        }
        Value::Array(items) => {
            let mut out = String::from("[");
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                out.push_str(&canonical_json(item));
            }
            out.push(']');
            out
        }
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

/// `sha256:<hex>` dos argumentos canônicos redigidos.
pub fn args_hash(args: &Value) -> String {
    let redacted = redact_json(args);
    let canonical = canonical_json(&redacted);
    let mut hasher = Sha256::new();
    hasher.update(canonical.as_bytes());
    format!("sha256:{}", hex_encode(&hasher.finalize()))
}

fn parse_audit_line(line: &[u8]) -> Option<Value> {
    let text = std::str::from_utf8(line).ok()?.trim();
    if text.is_empty() {
        return None;
    }
    serde_json::from_str::<Value>(text).ok()
}

fn audit_client_id(entry: &Value) -> Option<&str> {
    match entry.get("client") {
        Some(Value::String(s)) => Some(s.as_str()),
        Some(Value::Object(obj)) => obj.get("id").and_then(Value::as_str),
        _ => None,
    }
}

fn audit_client_name(entry: &Value) -> Option<&str> {
    match entry.get("client") {
        Some(Value::String(s)) => Some(s.as_str()),
        Some(Value::Object(obj)) => obj.get("name").and_then(Value::as_str),
        _ => None,
    }
}

/// Casa o filtro de cliente com `client.id` ou `client.name` do registro.
pub(crate) fn entry_matches_client(entry: &Value, filter: &str) -> bool {
    audit_client_id(entry) == Some(filter) || audit_client_name(entry) == Some(filter)
}

/// Extrai alvo legível/canônico dos parâmetros de uma chamada.
pub fn extract_target(params: &Value) -> Value {
    const KEYS: &[&str] = &[
        "targets",
        "ids",
        "names",
        "id",
        "name",
        "operationId",
        "project",
        "network",
        "reference",
        "path",
        "dockerfile",
        "key",
    ];
    if let Some(obj) = params.as_object() {
        for key in KEYS {
            if let Some(value) = obj.get(*key) {
                if !value.is_null() {
                    return value.clone();
                }
            }
        }
    }
    Value::Null
}

/// Chaves permitidas para `settings.set` via agente (allowlist fixa).
pub fn settings_key_allowed(key: &str) -> bool {
    let denied_prefixes = [
        "agent.",
        "advanced.",
        "engine.",
        "network.",
        "ssh.",
        "updates.",
        "setup.",
        "telemetry.",
        "diagnostics.",
    ];
    if denied_prefixes.iter().any(|p| key.starts_with(p)) {
        return false;
    }
    matches!(
        key,
        "general.language"
            | "appearance.theme"
            | "machines.cpus"
            | "machines.memoryBytes"
            | "machines.diskBytes"
            | "machines.isolated"
            | "machines.default"
    )
}

impl AgentRuntime {
    /// Runtime com paths do ambiente atual.
    pub fn from_env() -> Self {
        Self::for_paths(Paths::from_env())
    }

    /// Runtime com paths explícitos (testes/embutido).
    pub fn for_paths(paths: Paths) -> Self {
        let audit_path = paths.audit_file();
        let audit = AuditLog::open(&audit_path).unwrap_or_else(|_| {
            // Fallback em memória não é possível; usa um caminho temporário.
            let fallback =
                std::env::temp_dir().join(format!("podstack-audit-{}.jsonl", std::process::id()));
            AuditLog::open(fallback).expect("abrir auditoria temporária")
        });
        let operations = OperationStore::open(paths.operations_file())
            .unwrap_or_else(|_| OperationStore::memory());
        let runtime = Self {
            paths,
            audit: Mutex::new(audit),
            operations: Mutex::new(operations),
            approvals: Mutex::new(ApprovalState::default()),
            rate_limits: Mutex::new(HashMap::new()),
            idempotency: Mutex::new(HashMap::new()),
            audit_cache: Mutex::new(AuditCache::default()),
            approval_timeout_override: None,
            call_timeout_override: None,
            engine_mode: None,
        };
        runtime.run_audit_cleanup();
        runtime
    }

    /// Sobrescreve o timeout de aprovação (testes/dev; default vem de settings).
    pub fn with_approval_timeout(mut self, timeout: Duration) -> Self {
        self.approval_timeout_override = Some(timeout);
        self
    }

    /// Sobrescreve o timeout de chamada de agente (testes/dev; default vem de settings).
    pub fn with_call_timeout(mut self, timeout: Duration) -> Self {
        self.call_timeout_override = Some(timeout);
        self
    }

    /// Fixa o modo do engine efetivamente ativo no daemon (aplicado no restart).
    pub fn with_engine_mode(mut self, mode: impl Into<String>) -> Self {
        self.engine_mode = Some(match mode.into().as_str() {
            "rootful" => "rootful".to_string(),
            _ => "rootless".to_string(),
        });
        self
    }

    /// Fixa o modo do engine apenas se ainda não houver um explícito.
    pub fn with_engine_mode_if_unset(mut self, mode: impl Into<String>) -> Self {
        if self.engine_mode.is_none() {
            self = self.with_engine_mode(mode);
        }
        self
    }

    /// Lê settings do config file (defaults se ausente).
    pub fn settings(&self) -> Settings {
        Settings::load(&self.paths.config_file)
            .unwrap_or_else(|_| Settings::defaults_for(&self.paths))
    }

    /// Política efetiva derivada dos settings.
    pub fn policy_config(&self, settings: &Settings) -> PolicyConfig {
        let allow_tools = settings
            .get("agent.allowTools")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let deny_tools = settings
            .get("agent.denyTools")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        PolicyConfig {
            mode: settings.policy_mode(),
            trust_destructive: settings
                .bool_value("agent.trustDestructive")
                .unwrap_or(false),
            exec_enabled: settings.bool_value("agent.exec.enabled").unwrap_or(true),
            files_enabled: settings.bool_value("agent.files.enabled").unwrap_or(true),
            allow_rootful: settings.bool_value("agent.allowRootful").unwrap_or(false),
            rootful: self
                .engine_mode
                .as_deref()
                .map(|mode| mode == "rootful")
                .unwrap_or_else(|| {
                    settings
                        .get("engine.mode")
                        .and_then(Value::as_str)
                        .map(|m| m == "rootful")
                        .unwrap_or(false)
                }),
            allow_tools,
            deny_tools,
        }
    }

    /// Resumo JSON da política (para GUI/CLI/`agent.hello`).
    pub fn policy_json(&self) -> Value {
        let settings = self.settings();
        let policy = self.policy_config(&settings);
        json!({
            "mode": match policy.mode {
                podstack_core::policy::PolicyMode::ReadOnly => "read-only",
                podstack_core::policy::PolicyMode::Ask => "ask",
                podstack_core::policy::PolicyMode::Trusted => "trusted",
            },
            "trustDestructive": policy.trust_destructive,
            "execEnabled": policy.exec_enabled,
            "filesEnabled": policy.files_enabled,
            "allowRootful": policy.allow_rootful,
            "allowTools": policy.allow_tools,
            "denyTools": policy.deny_tools,
            "allowedLocalPaths": settings.get("agent.allowedLocalPaths").cloned().unwrap_or(json!([])),
            "outputMaxBytes": settings.u64_value("agent.output.maxBytes").unwrap_or(65536),
            "rateLimitPerMinute": settings.u64_value("agent.rateLimitPerMinute").unwrap_or(60),
            "callTimeoutSeconds": settings.u64_value("agent.callTimeoutSeconds").unwrap_or(30),
            "approvalTimeoutSeconds": settings.u64_value("agent.approval.timeoutSeconds").unwrap_or(120),
            "auditRetentionDays": settings.u64_value("agent.audit.retentionDays").unwrap_or(30),
        })
    }

    /// Timeout de chamada de ferramenta efetivo (`agent.callTimeoutSeconds`).
    pub fn call_timeout(&self) -> Duration {
        if let Some(override_timeout) = self.call_timeout_override {
            return override_timeout;
        }
        let seconds = self
            .settings()
            .u64_value("agent.callTimeoutSeconds")
            .unwrap_or(30);
        Duration::from_secs(seconds.max(1))
    }

    /// Reserva atômica de uma chave de idempotência (TTL curto, memória).
    /// A chave inclui método+cliente+chave; o fingerprint dos parâmetros rejeita
    /// reuso com argumentos diferentes (CONFLICT). A reserva é feita sob o
    /// mesmo mutex antes de executar a mutação; concorrentes com a mesma chave
    /// aguardam/reaproveitam o resultado em vez de executar duas vezes.
    pub(crate) fn idempotency_reserve(
        &self,
        key: &str,
        fingerprint: &str,
    ) -> Result<IdempotencyReservation, RpcError> {
        let now = Instant::now();
        let mut guard = match self.idempotency.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.retain(|_, entry| {
            matches!(entry.state, IdempotencyState::Pending(_))
                || now.duration_since(entry.at) < Duration::from_secs(600)
        });
        if let Some(entry) = guard.get(key) {
            if entry.fingerprint != fingerprint {
                return Err(RpcError::with_data(
                    codes::PODSTACK_CONFLICT,
                    "idempotencyKey reutilizada com parâmetros diferentes.",
                    json!({
                        "code": "PODSTACK_IDEMPOTENCY_CONFLICT",
                        "retryable": false,
                        "remediation": "Use uma nova chave de idempotência para outra operação.",
                    }),
                ));
            }
            return match &entry.state {
                IdempotencyState::Ready(value) => Ok(IdempotencyReservation::Cached(value.clone())),
                IdempotencyState::Pending(sender) => {
                    Ok(IdempotencyReservation::Wait(sender.subscribe()))
                }
            };
        }
        if guard.len() >= 256 {
            if let Some(oldest) = guard
                .iter()
                .filter(|(_, entry)| matches!(entry.state, IdempotencyState::Ready(_)))
                .min_by_key(|(_, entry)| entry.at)
                .map(|(key, _)| key.clone())
            {
                guard.remove(&oldest);
            }
        }
        let (sender, _receiver) = tokio::sync::watch::channel(false);
        guard.insert(
            key.to_string(),
            IdempotencyEntry {
                at: now,
                fingerprint: fingerprint.to_string(),
                state: IdempotencyState::Pending(sender),
            },
        );
        Ok(IdempotencyReservation::Acquired)
    }

    /// Conclui uma reserva com o resultado da mutação e acorda concorrentes.
    pub(crate) fn idempotency_complete(&self, key: &str, value: &Value) {
        let mut guard = match self.idempotency.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let Some(entry) = guard.get_mut(key) else {
            return;
        };
        let previous = std::mem::replace(&mut entry.state, IdempotencyState::Ready(value.clone()));
        entry.at = Instant::now();
        if let IdempotencyState::Pending(sender) = previous {
            let _ = sender.send(true);
        }
    }

    /// Libera uma reserva sem resultado (erro/cancelamento), acordando esperas.
    pub(crate) fn idempotency_release(&self, key: &str) {
        let mut guard = match self.idempotency.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if matches!(
            guard.get(key).map(|entry| &entry.state),
            Some(IdempotencyState::Pending(_))
        ) {
            guard.remove(key);
        }
    }

    /// Snapshot das entradas de auditoria com cache incremental por
    /// identidade/tamanho/mtime e fingerprint dos bytes antes do offset (só
    /// relê bytes anexados; rotação, truncate ou regrow com conteúdo diferente
    /// reiniciam o cache). O histórico em cache é limitado a
    /// [`MAX_AUDIT_CACHE_ENTRIES`] entradas mais recentes e anexado in-place
    /// quando o `Arc` não está compartilhado. Usado apenas para agregações de
    /// conexões; `audit.query`/`audit.export` leem o arquivo via
    /// [`Self::stream_audit_entries`].
    pub(crate) fn audit_entries(&self) -> Arc<VecDeque<Value>> {
        let path = self.audit_path();
        let mut cache = match self.audit_cache.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let Ok(metadata) = fs::metadata(&path) else {
            cache.path = Some(path);
            cache.dev = 0;
            cache.ino = 0;
            cache.mtime_ns = 0;
            cache.offset = 0;
            cache.tail_hash = Vec::new();
            cache.entries = Arc::new(VecDeque::new());
            return Arc::clone(&cache.entries);
        };
        let dev = metadata.dev();
        let ino = metadata.ino();
        let len = metadata.len();
        let mtime_ns = metadata.mtime() as i128 * 1_000_000_000 + metadata.mtime_nsec() as i128;
        let same_file =
            cache.path.as_deref() == Some(path.as_path()) && cache.dev == dev && cache.ino == ino;
        if same_file && cache.offset == len && cache.mtime_ns == mtime_ns {
            return Arc::clone(&cache.entries);
        }
        let Ok(mut file) = fs::File::open(&path) else {
            return Arc::clone(&cache.entries);
        };
        let start = if same_file && cache.offset > 0 && len >= cache.offset {
            let fingerprint_ok = !cache.tail_hash.is_empty()
                && audit_tail_hash(&mut file, cache.offset)
                    .map(|hash| hash == cache.tail_hash)
                    .unwrap_or(false);
            if fingerprint_ok {
                cache.offset
            } else {
                0
            }
        } else {
            0
        };
        // `audit_tail_hash` pode ter movido o cursor; reposiciona sempre.
        if file.seek(SeekFrom::Start(start)).is_err() {
            return Arc::clone(&cache.entries);
        }
        let mut buf = Vec::new();
        if file.read_to_end(&mut buf).is_err() {
            return Arc::clone(&cache.entries);
        }
        let complete = buf
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map(|index| index + 1)
            .unwrap_or(0);
        let mut entries = if start == 0 {
            Arc::new(VecDeque::new())
        } else {
            std::mem::take(&mut cache.entries)
        };
        {
            let entries_mut = Arc::make_mut(&mut entries);
            for line in buf[..complete].split(|byte| *byte == b'\n') {
                if let Some(entry) = parse_audit_line(line) {
                    entries_mut.push_back(entry);
                    if entries_mut.len() > MAX_AUDIT_CACHE_ENTRIES {
                        entries_mut.pop_front();
                    }
                }
            }
        }
        let new_offset = start + complete as u64;
        let tail_hash = audit_tail_hash(&mut file, new_offset).unwrap_or_default();
        cache.path = Some(path);
        cache.dev = dev;
        cache.ino = ino;
        cache.mtime_ns = mtime_ns;
        cache.offset = new_offset;
        cache.tail_hash = tail_hash;
        cache.entries = entries;
        Arc::clone(&cache.entries)
    }

    /// Lê o JSONL de auditoria completo em streaming, uma linha por vez, sem
    /// aplicar o cap do cache em memória. Usado por `audit.query`/`audit.export`
    /// para que registros mais antigos que [`MAX_AUDIT_CACHE_ENTRIES`] não
    /// desapareçam. Arquivo inexistente equivale a zero entradas.
    pub(crate) fn stream_audit_entries(
        &self,
        mut visit: impl FnMut(Value) -> Result<(), RpcError>,
    ) -> Result<(), RpcError> {
        let path = self.audit_path();
        let file = match fs::File::open(&path) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(RpcError::internal(format!("abrir auditoria: {err}"))),
        };
        let reader = std::io::BufReader::new(file);
        for line in reader.split(b'\n') {
            let line = line.map_err(|err| RpcError::internal(format!("ler auditoria: {err}")))?;
            if let Some(entry) = parse_audit_line(&line) {
                visit(entry)?;
            }
        }
        Ok(())
    }

    /// Aplica o rate limit por cliente (`agent.rateLimitPerMinute`).
    pub fn check_rate_limit(&self, client_id: &str, limit_per_minute: u64) -> Result<(), RpcError> {
        let limit = limit_per_minute.max(1) as usize;
        let window = Duration::from_secs(60);
        let now = Instant::now();
        let mut guard = match self.rate_limits.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let entries = guard.entry(client_id.to_string()).or_default();
        while let Some(front) = entries.front() {
            if now.duration_since(*front) >= window {
                entries.pop_front();
            } else {
                break;
            }
        }
        if entries.len() >= limit {
            let retry_after_ms = entries
                .front()
                .map(|at| window.saturating_sub(now.duration_since(*at)).as_millis() as u64)
                .unwrap_or(0);
            return Err(RpcError::with_data(
                codes::PODSTACK_PERMISSION_DENIED,
                format!(
                    "Limite de {limit_per_minute} chamadas por minuto excedido para o cliente '{client_id}'."
                ),
                json!({
                    "code": "PODSTACK_RATE_LIMITED",
                    "retryable": true,
                    "retryAfterMs": retry_after_ms,
                    "remediation": "Aguarde a janela de 1 minuto ou ajuste agent.rateLimitPerMinute nas configurações.",
                }),
            ));
        }
        entries.push_back(now);
        Ok(())
    }

    /// Timeout de aprovação efetivo.
    pub fn approval_timeout(&self) -> Duration {
        if let Some(override_timeout) = self.approval_timeout_override {
            return override_timeout;
        }
        let seconds = self
            .settings()
            .u64_value("agent.approval.timeoutSeconds")
            .unwrap_or(120);
        Duration::from_secs(seconds)
    }

    // ── Tokens ──────────────────────────────────────────────────────────
    fn token_files(&self) -> Vec<(String, PathBuf)> {
        let dir = &self.paths.token_dir;
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut out: Vec<(String, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("token") {
                    return None;
                }
                let stem = path.file_stem()?.to_str()?.to_string();
                if stem.is_empty() {
                    return None;
                }
                Some((stem, path))
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Lista clientes com arquivo de token (sem expor o valor).
    pub fn token_clients(&self) -> Vec<Value> {
        self.token_files()
            .into_iter()
            .map(|(client, path)| {
                let present = fs::read_to_string(&path)
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                let mode = fs::metadata(&path)
                    .ok()
                    .map(|m| m.permissions().mode() & 0o777);
                json!({"client": client, "tokenPresent": present, "mode": mode})
            })
            .collect()
    }

    fn fingerprint_token(token: &str) -> String {
        hex_encode(&Sha256::digest(token.trim().as_bytes()))
    }

    /// Impressão digital do token usada para revalidar sessões ativas.
    pub fn token_fingerprint(token: &str) -> String {
        Self::fingerprint_token(token)
    }

    /// Confere se o token atual do cliente ainda corresponde à sessão.
    pub fn token_matches(&self, client_id: &str, fingerprint: &str) -> bool {
        if client_id.is_empty()
            || client_id.starts_with('.')
            || !client_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return false;
        }
        let path = self.paths.token_dir.join(format!("{client_id}.token"));
        let Ok(stored) = fs::read_to_string(&path) else {
            return false;
        };
        let stored = stored.trim();
        if stored.is_empty() {
            return false;
        }
        let current = Self::fingerprint_token(stored);
        constant_time_eq(current.as_bytes(), fingerprint.as_bytes())
    }

    /// Autentica um token cru. Devolve o id canônico do cliente (arquivo).
    pub fn authenticate(&self, token: &str) -> Option<String> {
        let token = token.trim();
        if token.is_empty() {
            return None;
        }
        for (client, path) in self.token_files() {
            if let Ok(stored) = fs::read_to_string(&path) {
                let stored = stored.trim();
                if !stored.is_empty() && constant_time_eq(stored.as_bytes(), token.as_bytes()) {
                    return Some(client);
                }
            }
        }
        None
    }

    // ── Auditoria ───────────────────────────────────────────────────────
    pub fn audit_path(&self) -> PathBuf {
        self.paths.audit_file()
    }

    pub fn run_audit_cleanup(&self) {
        let days = self
            .settings()
            .u64_value("agent.audit.retentionDays")
            .unwrap_or(30) as u32;
        if let Ok(mut log) = self.audit.lock() {
            let _ = log.cleanup(days);
        }
    }

    /// Anexa um registro (redigido por `AuditLog`).
    pub fn append_audit(&self, entry: Value) {
        if let Ok(mut log) = self.audit.lock() {
            if let Err(err) = log.append(entry) {
                tracing::warn!(error = %err, "falha ao gravar auditoria de agente");
            }
        }
    }

    // ── Aprovações ──────────────────────────────────────────────────────
    fn next_approval_id(state: &mut ApprovalState) -> String {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        state.counter += 1;
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        format!("apr_{ts:x}_{n:x}_{:x}", state.counter)
    }

    /// Verifica se há aprovação de sessão válida para `(client, cap, args)`.
    pub fn has_session_approval(
        &self,
        client_id: &str,
        capability: &str,
        hash: &str,
    ) -> Option<String> {
        let mut state = self.approvals.lock().ok()?;
        let now = Instant::now();
        state.sessions.retain(|s| s.expires_instant > now);
        state
            .sessions
            .iter()
            .find(|s| s.client_id == client_id && s.capability == capability && s.args_hash == hash)
            .map(|s| s.approval_id.clone())
    }

    /// Cria uma aprovação pendente e devolve a espera.
    pub fn request_approval(
        &self,
        client: &ClientIdentity,
        capability: &str,
        _tool: &str,
        risk: RiskClass,
        args: &Value,
        summary: String,
    ) -> ApprovalWait {
        let timeout = self.approval_timeout();
        let expires_instant = Instant::now() + timeout;
        let expires_at = (Utc::now()
            + ChronoDuration::from_std(timeout).unwrap_or_else(|_| ChronoDuration::seconds(120)))
        .to_rfc3339_opts(SecondsFormat::Millis, true);
        let hash = args_hash(args);
        let redacted_args = redact_json(args);
        let (tx, rx) = oneshot::channel();
        let mut state = self.approvals.lock().expect("trava de aprovações");
        let id = Self::next_approval_id(&mut state);
        let request = ApprovalRequest {
            id: id.clone(),
            client: client.id.clone(),
            capability: capability.to_string(),
            args_hash: hash.clone(),
            risk,
            summary,
            args: redacted_args,
            expires_at,
        };
        state.pending.insert(
            id.clone(),
            PendingApproval {
                request: request.clone(),
                client_id: client.id.clone(),
                args_hash: hash,
                expires_instant,
                decision_tx: Some(tx),
            },
        );
        ApprovalWait {
            id,
            request,
            receiver: rx,
        }
    }

    /// Remove uma aprovação pendente (timeout/cancelamento).
    pub fn cancel_pending(&self, id: &str) {
        if let Ok(mut state) = self.approvals.lock() {
            state.pending.remove(id);
        }
    }

    /// Lista aprovações pendentes (para a UI/CLI humana).
    pub fn pending_approvals(&self) -> Vec<ApprovalRequest> {
        let Ok(mut state) = self.approvals.lock() else {
            return Vec::new();
        };
        let now = Instant::now();
        state
            .pending
            .retain(|_, pending| pending.expires_instant > now);
        let mut list: Vec<ApprovalRequest> =
            state.pending.values().map(|p| p.request.clone()).collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        list
    }

    /// Aplica a decisão humana sobre uma aprovação pendente.
    pub fn decide_approval(
        &self,
        id: &str,
        decision: ApprovalDecision,
    ) -> Result<ApprovalRequest, RpcError> {
        let mut state = self.approvals.lock().expect("trava de aprovações");
        let Some(pending) = state.pending.remove(id) else {
            return Err(RpcError::not_found(format!(
                "pedido de aprovação '{id}' não encontrado"
            )));
        };
        if Instant::now() >= pending.expires_instant {
            if let Some(tx) = pending.decision_tx {
                let _ = tx.send(ApprovalDecision::Deny);
            }
            return Err(RpcError::with_data(
                codes::PODSTACK_TIMEOUT,
                format!("pedido de aprovação '{id}' expirou"),
                json!({"approvalId": id, "retryable": false}),
            ));
        }
        let request = pending.request.clone();
        if decision == ApprovalDecision::AllowSession && request.risk <= RiskClass::Destructive {
            state.sessions.push(SessionApproval {
                client_id: pending.client_id.clone(),
                capability: request.capability.clone(),
                args_hash: pending.args_hash.clone(),
                expires_instant: Instant::now() + Duration::from_secs(3600),
                approval_id: id.to_string(),
            });
        }
        if let Some(tx) = pending.decision_tx {
            let _ = tx.send(decision);
        }
        Ok(request)
    }

    // ── Operações ───────────────────────────────────────────────────────
    pub fn operations_snapshot(&self) -> (Vec<Value>, Option<Value>, Option<Value>) {
        let store = self.operations.lock().expect("trava de operações");
        (
            store
                .list()
                .iter()
                .map(|op| serde_json::to_value(op).unwrap_or(Value::Null))
                .collect(),
            None,
            None,
        )
    }

    pub fn ops_create(&self, capability: &str, state_value: &str) -> Result<Value, RpcError> {
        let mut store = self.operations.lock().expect("trava de operações");
        let _ = store.prune_and_persist();
        let op = store
            .create(capability)
            .map_err(|err| RpcError::internal(err.to_string()))?;
        let op = if state_value == "running" {
            store
                .update(
                    &op.id,
                    podstack_core::operations::OperationState::Running,
                    None,
                    None,
                    None,
                )
                .map_err(|err| RpcError::internal(err.to_string()))?
        } else {
            op
        };
        Ok(serde_json::to_value(op).unwrap_or(Value::Null))
    }

    pub fn ops_register(
        &self,
        id: &str,
        capability: &str,
        state: OperationState,
    ) -> Result<Value, RpcError> {
        let mut store = self.operations.lock().expect("trava de operações");
        let _ = store.prune_and_persist();
        let op = store
            .create_with_id(id, capability, state)
            .map_err(|err| RpcError::internal(err.to_string()))?;
        Ok(serde_json::to_value(op).unwrap_or(Value::Null))
    }

    pub fn ops_update(
        &self,
        id: &str,
        state: OperationState,
        progress: Option<Value>,
        result: Option<Value>,
        error: Option<Value>,
    ) -> Result<Value, RpcError> {
        let mut store = self.operations.lock().expect("trava de operações");
        let op = store
            .update(id, state, progress, result, error)
            .map_err(|err| RpcError::not_found(err.to_string()))?;
        Ok(serde_json::to_value(op).unwrap_or(Value::Null))
    }

    pub fn ops_peek(&self, id: &str) -> Option<Value> {
        let store = self.operations.lock().expect("trava de operações");
        store
            .get(id)
            .map(|op| serde_json::to_value(op).unwrap_or(Value::Null))
    }

    pub fn ops_get(&self, id: &str) -> Result<Value, RpcError> {
        let store = self.operations.lock().expect("trava de operações");
        let Some(op) = store.get(id) else {
            return Err(RpcError::not_found(format!(
                "operação '{id}' não encontrada"
            )));
        };
        Ok(serde_json::to_value(op).unwrap_or(Value::Null))
    }

    pub fn ops_cancel(&self, id: &str) -> Result<Value, RpcError> {
        let mut store = self.operations.lock().expect("trava de operações");
        let op = store
            .cancel(id)
            .map_err(|err| RpcError::not_found(err.to_string()))?;
        Ok(serde_json::to_value(op).unwrap_or(Value::Null))
    }

    pub fn ops_list(&self, state_filter: Option<&str>, capability: Option<&str>) -> Value {
        let mut store = self.operations.lock().expect("trava de operações");
        let _ = store.prune_and_persist();
        let items: Vec<Value> = store
            .list()
            .iter()
            .filter(|op| {
                let state_ok = state_filter
                    .map(|wanted| {
                        serde_json::to_value(op.state)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .as_deref()
                            == Some(wanted)
                    })
                    .unwrap_or(true);
                let cap_ok = capability
                    .map(|wanted| op.capability == wanted)
                    .unwrap_or(true);
                state_ok && cap_ok
            })
            .map(|op| serde_json::to_value(op).unwrap_or(Value::Null))
            .collect();
        let total = items.len();
        json!({"items": items, "total": total})
    }

    fn revoke_approvals(&self, client_id: Option<&str>) -> usize {
        let mut state = match self.approvals.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        match client_id {
            Some(id) => state.sessions.retain(|session| session.client_id != id),
            None => state.sessions.clear(),
        }
        let mut denied = 0usize;
        state.pending.retain(|_, pending| {
            let target = client_id.map(|id| pending.client_id == id).unwrap_or(true);
            if target {
                if let Some(tx) = pending.decision_tx.take() {
                    let _ = tx.send(ApprovalDecision::Deny);
                }
                denied += 1;
                false
            } else {
                true
            }
        });
        denied
    }

    /// Conexões de agente derivadas dos tokens reais e da auditoria.
    pub fn connections_json(&self) -> Value {
        let settings = self.settings();
        let scope = match settings.policy_mode() {
            podstack_core::policy::PolicyMode::ReadOnly => "read-only",
            podstack_core::policy::PolicyMode::Ask => "ask",
            podstack_core::policy::PolicyMode::Trusted => "trusted",
        };
        let entries = self.audit_entries();
        let items: Vec<Value> = self
            .token_files()
            .into_iter()
            .map(|(client, path)| {
                let token = fs::read_to_string(&path).unwrap_or_default();
                let token = token.trim();
                let session = if token.is_empty() {
                    client.clone()
                } else {
                    let digest = Sha256::digest(token.as_bytes());
                    hex_encode(&digest).chars().take(8).collect()
                };
                let matching: Vec<&Value> = entries
                    .iter()
                    .filter(|entry| audit_client_id(entry) == Some(client.as_str()))
                    .collect();
                let name = matching
                    .iter()
                    .rev()
                    .find_map(|entry| audit_client_name(entry))
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or(client.as_str())
                    .to_string();
                let last = matching.last();
                let calls_allowed = matching
                    .iter()
                    .filter(|entry| {
                        let decision = entry.get("decision").and_then(Value::as_str).unwrap_or("");
                        decision.starts_with("auto-allow") || decision.starts_with("approved")
                    })
                    .count();
                let calls_denied = matching
                    .iter()
                    .filter(|entry| {
                        let decision = entry.get("decision").and_then(Value::as_str).unwrap_or("");
                        decision.starts_with("denied") || decision == "timeout"
                    })
                    .count();
                let pid = last
                    .and_then(|entry| entry.get("client"))
                    .and_then(|client| client.get("pid"))
                    .and_then(Value::as_u64);
                let since = fs::metadata(&path)
                    .ok()
                    .and_then(|meta| meta.modified().ok())
                    .map(|time| {
                        chrono::DateTime::<Utc>::from(time)
                            .to_rfc3339_opts(SecondsFormat::Millis, true)
                    });
                json!({
                    "id": client,
                    "session": session,
                    "client": name,
                    "scope": scope,
                    "since": since,
                    "lastAction": last.and_then(|entry| entry.get("tool")).cloned(),
                    "lastActivityAt": last.and_then(|entry| entry.get("ts")).cloned(),
                    "callsAllowed": calls_allowed,
                    "callsDenied": calls_denied,
                    "pid": pid,
                    "tokenPresent": !token.is_empty(),
                })
            })
            .collect();
        let total = items.len();
        json!({"items": items, "total": total})
    }

    /// Revoga o token de um cliente e suas aprovações/sessões (real).
    pub fn revoke_connection(&self, id: &str) -> Result<Value, RpcError> {
        let id = id.trim();
        if id.is_empty()
            || id.starts_with('.')
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err(RpcError::invalid_params(
                "Identificador de conexão inválido.",
            ));
        }
        let path = self.paths.token_dir.join(format!("{id}.token"));
        let mut removed = false;
        match fs::symlink_metadata(&path) {
            Ok(_) => {
                fs::remove_file(&path).map_err(|err| {
                    RpcError::with_data(
                        codes::JSONRPC_INTERNAL_ERROR,
                        "Falha ao revogar o token do cliente.",
                        json!({"detail": err.to_string()}),
                    )
                })?;
                removed = true;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(RpcError::with_data(
                    codes::JSONRPC_INTERNAL_ERROR,
                    "Falha ao inspecionar o token do cliente.",
                    json!({"detail": err.to_string()}),
                ));
            }
        }
        let approvals_denied = self.revoke_approvals(Some(id));
        Ok(json!({
            "id": id,
            "revoked": removed,
            "approvalsDenied": approvals_denied,
        }))
    }

    /// Revoga todos os tokens de clientes e aprovações pendentes (real).
    pub fn revoke_all_connections(&self) -> Result<Value, RpcError> {
        let mut clients = Vec::new();
        for (client, path) in self.token_files() {
            match fs::remove_file(&path) {
                Ok(()) => clients.push(client),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    return Err(RpcError::with_data(
                        codes::JSONRPC_INTERNAL_ERROR,
                        "Falha ao revogar os tokens dos clientes.",
                        json!({"detail": err.to_string()}),
                    ));
                }
            }
        }
        let approvals_denied = self.revoke_approvals(None);
        Ok(json!({
            "revoked": clients.len(),
            "clients": clients,
            "approvalsDenied": approvals_denied,
        }))
    }

    pub fn status_json(&self) -> Value {
        let pending = self.pending_approvals();
        let operations = self.ops_list(None, None);
        json!({
            "policy": self.policy_json(),
            "pendingApprovals": pending,
            "tokenClients": self.token_clients(),
            "auditFile": self.audit_path().to_string_lossy(),
            "operations": operations,
            "runtimeDir": self.paths.runtime_dir.to_string_lossy(),
            "agentSocket": self.paths.agent_socket.to_string_lossy(),
        })
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Classificação de política de um método RPC.
pub fn classify_method(method: &str) -> Option<(RiskClass, &'static str, &'static str)> {
    if capabilities::is_forbidden_rpc(method) {
        return None;
    }
    if let Some(cap) = capabilities::by_rpc(method) {
        return Some((cap.risk, cap.id, cap.tool));
    }
    match method {
        "system.hello" | "system.capabilities" | "agent.status" | "agent.policy.get" => {
            Some((RiskClass::Read, "internal", "internal"))
        }
        _ => None,
    }
}

/// Métodos administrativos que nunca podem ser chamados pelo socket de agente.
pub fn is_agent_admin_method(method: &str) -> bool {
    matches!(
        method,
        "agent.approvals.list"
            | "agent.approvals.decide"
            | "agent.connections.list"
            | "agent.connections.revoke"
            | "agent.connections.revokeAll"
            | "audit.query"
            | "audit.export"
            | "audit.verify"
            | "agent.hello"
            | "operations.create"
    )
}

/// Avalia a política para uma chamada; devolve o resultado e o rótulo de decisão
/// inicial (`auto-allow` ou `approval-required`).
pub fn evaluate_call(policy: &PolicyConfig, risk: RiskClass, capability: &str) -> PolicyOutcome {
    evaluate(policy, risk, capability)
}

/// Valida os campos de caminho do host de uma chamada de agente contra
/// `agent.allowedLocalPaths` (default `[]` bloqueia todos).
pub fn validate_local_paths(
    settings: &Settings,
    method: &str,
    params: &Value,
) -> Result<(), RpcError> {
    use podstack_core::path_guard::{allowed_roots, check_allowed_host_path, PathGuardError};

    #[derive(Clone, Copy)]
    enum Use {
        Read,
        Write,
    }
    let mut fields: Vec<(String, String, Use)> = Vec::new();
    let mut push = |field: &str, value: Option<&Value>, mode: Use| {
        if let Some(Value::String(raw)) = value {
            fields.push((field.to_string(), raw.clone(), mode));
        }
    };
    let get = |key: &str| params.get(key);
    match method {
        "containers.create" | "machines.create" => {
            if let Some(mounts) = params.get("mounts").and_then(Value::as_array) {
                for (idx, mount) in mounts.iter().enumerate() {
                    for alias in ["source", "src"] {
                        push(
                            &format!("mounts[{idx}].{alias}"),
                            mount.get(alias),
                            Use::Read,
                        );
                    }
                }
            }
            if method == "machines.create" {
                push("userDataPath", get("userDataPath"), Use::Read);
            }
        }
        "containers.files.download" | "machines.files.download" => {
            for alias in ["destination", "localPath", "local_path"] {
                push(alias, get(alias), Use::Write);
            }
        }
        "containers.files.upload" | "machines.files.upload" => {
            for alias in [
                "sourcePath",
                "source_path",
                "source",
                "localPath",
                "local_path",
            ] {
                push(alias, get(alias), Use::Read);
            }
        }
        "containers.export" | "images.export" | "volumes.export" | "machines.export" => {
            push("path", get("path"), Use::Write);
            push("destination", get("destination"), Use::Write);
        }
        "images.load" | "volumes.import" | "machines.import" => {
            push("path", get("path"), Use::Read);
            push("source", get("source"), Use::Read);
        }
        "volumes.importHostPath" => {
            push("sourcePath", get("sourcePath"), Use::Read);
            push("source_path", get("source_path"), Use::Read);
            push("source", get("source"), Use::Read);
        }
        "compose.up"
        | "compose.down"
        | "compose.restart"
        | "compose.stop"
        | "compose.start"
        | "compose.logs.subscribe" => {
            let project_root = ["projectPath", "projectDir", "project_dir", "path", "dir"]
                .iter()
                .find_map(|key| match get(key) {
                    Some(Value::String(raw)) if !raw.trim().is_empty() => Some(raw.clone()),
                    _ => None,
                });
            for key in [
                "projectPath",
                "projectDir",
                "project_dir",
                "path",
                "dir",
                "file",
            ] {
                let Some(Value::String(raw)) = get(key) else {
                    continue;
                };
                if key == "file" && !std::path::Path::new(raw).is_absolute() {
                    let Some(root) = project_root.as_deref() else {
                        return Err(RpcError::with_data(
                            codes::PODSTACK_INVALID_PARAMS,
                            "O arquivo Compose relativo exige projectPath no mesmo pedido.",
                            json!({"field": "file"}),
                        ));
                    };
                    let joined = std::path::Path::new(root).join(raw);
                    fields.push((
                        key.to_string(),
                        joined.to_string_lossy().into_owned(),
                        Use::Read,
                    ));
                } else {
                    fields.push((key.to_string(), raw.clone(), Use::Read));
                }
            }
        }
        "builds.start" => {
            for key in ["contextPath", "context_path", "context", "contextDir"] {
                push(key, get(key), Use::Read);
            }
            if let Some(Value::String(dockerfile)) = get("dockerfile").or_else(|| get("file")) {
                if dockerfile.starts_with('/')
                    || std::path::Path::new(dockerfile)
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    return Err(RpcError::invalid_params(
                        "O Dockerfile precisa ser relativo ao contexto, sem '..'.",
                    ));
                }
            }
        }
        _ => {}
    }
    if fields.is_empty() {
        return Ok(());
    }
    let roots = allowed_roots(settings);
    for (field, raw, mode) in fields {
        let for_write = matches!(mode, Use::Write);
        if let Err(err) = check_allowed_host_path(&raw, &roots, for_write) {
            let reason = match err {
                PathGuardError::OutsideAllowed if roots.is_empty() => {
                    "agent.allowedLocalPaths está vazio (nenhuma raiz de host permitida)"
                }
                other => other.message(),
            };
            return Err(RpcError::with_data(
                codes::PODSTACK_PERMISSION_DENIED,
                format!("Caminho local não permitido em {field}: {reason}"),
                json!({
                    "field": field,
                    "reason": reason,
                    "remediation": "Adicione o diretório canônico em Configurações › Agentes & MCP › agent.allowedLocalPaths (ou use `podstack config set agent.allowedLocalPaths '[...]'`).",
                }),
            ));
        }
    }
    Ok(())
}
