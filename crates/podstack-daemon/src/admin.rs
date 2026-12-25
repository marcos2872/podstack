// SPDX-License-Identifier: GPL-3.0-or-later
//! Serviços administrativos do daemon: `agent.*`, `audit.*` e `operations.*`.
//! Ficam disponíveis no `control.sock` (humano/GUI/CLI); o `agent.sock` nega
//! `agent.approvals.*` e `audit.*`.

use crate::agent::{entry_matches_client, AgentRuntime};
use podstack_core::audit::AuditLog;
use podstack_core::path_guard::{canonical_write_target, PathGuardError};
use podstack_core::policy::ApprovalDecision;
use podstack_protocol::{CallContext, RpcError, RpcService};
use serde_json::{json, Value};
use std::future::Future;
use std::io::{BufWriter, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

/// Handle compartilhado para trocar o runtime em testes (sem mudar assinaturas).
pub type RuntimeHandle = Arc<RwLock<Arc<AgentRuntime>>>;

pub fn runtime_handle(runtime: AgentRuntime) -> RuntimeHandle {
    Arc::new(RwLock::new(Arc::new(runtime)))
}

pub fn current_runtime(handle: &RuntimeHandle) -> Arc<AgentRuntime> {
    handle
        .read()
        .map(|guard| Arc::clone(&guard))
        .unwrap_or_else(|_| Arc::new(AgentRuntime::from_env()))
}

/// Métodos administrativos expostos no `control.sock`.
pub const ADMIN_METHODS: &[&str] = &[
    "agent.hello",
    "agent.status",
    "agent.policy.get",
    "agent.approvals.list",
    "agent.approvals.decide",
    "agent.connections.list",
    "agent.connections.revoke",
    "agent.connections.revokeAll",
    "audit.query",
    "audit.export",
    "audit.verify",
];

/// Métodos de operações longas.
pub const OPERATIONS_METHODS: &[&str] = &[
    "operations.create",
    "operations.get",
    "operations.cancel",
    "operations.list",
];

/// Serviço `agent.*`/`audit.*`.
pub struct AgentAdminService {
    runtime: RuntimeHandle,
}

impl AgentAdminService {
    pub fn new(runtime: RuntimeHandle) -> Self {
        Self { runtime }
    }
}

fn parse_decision(raw: &str) -> Result<ApprovalDecision, RpcError> {
    match raw {
        "allow-once" | "allow_once" | "allowOnce" | "once" | "allow" | "approve" => {
            Ok(ApprovalDecision::AllowOnce)
        }
        "allow-session" | "allow_session" | "allowSession" | "session" => {
            Ok(ApprovalDecision::AllowSession)
        }
        "deny" | "denied" | "reject" => Ok(ApprovalDecision::Deny),
        other => Err(RpcError::invalid_params(format!(
            "decisão inválida '{other}' (use allow-once, allow-session ou deny)"
        ))),
    }
}

fn entry_matches_audit_filter(entry: &Value, params: &Value) -> bool {
    let ts = entry.get("ts").and_then(Value::as_str).unwrap_or("");
    if let Some(since) = params.get("since").and_then(Value::as_str) {
        if ts < since {
            return false;
        }
    }
    if let Some(until) = params.get("until").and_then(Value::as_str) {
        if ts > until {
            return false;
        }
    }
    if let Some(client) = params
        .get("client")
        .or_else(|| params.get("actor"))
        .and_then(Value::as_str)
    {
        if !entry_matches_client(entry, client) {
            return false;
        }
    }
    if let Some(tool) = params.get("tool").and_then(Value::as_str) {
        if entry.get("tool").and_then(Value::as_str) != Some(tool) {
            return false;
        }
    }
    if let Some(capability) = params.get("capability").and_then(Value::as_str) {
        if entry.get("capability").and_then(Value::as_str) != Some(capability) {
            return false;
        }
    }
    if let Some(decision) = params.get("decision").and_then(Value::as_str) {
        if entry.get("decision").and_then(Value::as_str) != Some(decision) {
            return false;
        }
    }
    if let Some(result) = params.get("result").and_then(Value::as_str) {
        let wanted = result.to_ascii_lowercase();
        let status = entry
            .get("result")
            .and_then(|r| r.get("status"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let code = entry
            .get("result")
            .and_then(|r| r.get("code"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let decision = entry.get("decision").and_then(Value::as_str).unwrap_or("");
        let matched = [status, code, decision].iter().any(|value| {
            value.eq_ignore_ascii_case(&wanted) || value.to_ascii_lowercase().contains(&wanted)
        });
        if !matched {
            return false;
        }
    }
    if let Some(risk) = params.get("risk").and_then(Value::as_i64) {
        if entry.get("risk").and_then(Value::as_i64) != Some(risk) {
            return false;
        }
    }
    true
}

fn entry_client(entry: &Value) -> Option<&str> {
    let client = entry.get("client")?;
    client
        .get("id")
        .and_then(Value::as_str)
        .or_else(|| client.as_str())
        .or_else(|| client.get("name").and_then(Value::as_str))
}

/// Valida um destino de escrita antes de criar diretórios: lexical absoluto,
/// sem `..`, sem componentes symlink e com alvo resolvido sem efeitos.
fn validate_export_path(raw: &Path) -> Result<std::path::PathBuf, PathGuardError> {
    let raw_str = raw.to_str().ok_or(PathGuardError::ControlChars)?;
    let lexical = podstack_core::path_guard::validate_lexical_absolute(raw_str)?;
    if lexical.file_name().is_none() {
        return Err(PathGuardError::Empty);
    }
    let components: Vec<_> = lexical.components().collect();
    let last_index = components.len().saturating_sub(1);
    let mut current = std::path::PathBuf::new();
    for (index, component) in components.iter().enumerate() {
        current.push(component.as_os_str());
        match std::fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(PathGuardError::Symlink);
                }
                if index < last_index && !meta.is_dir() {
                    return Err(PathGuardError::NotFound);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            Err(_) => return Err(PathGuardError::NotFound),
        }
    }
    let mut existing = lexical.clone();
    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    loop {
        match std::fs::canonicalize(&existing) {
            Ok(canon) => {
                let mut out = canon;
                for part in suffix.iter().rev() {
                    out.push(part);
                }
                return Ok(out);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let Some(name) = existing.file_name().map(|n| n.to_os_string()) else {
                    return Err(PathGuardError::NotFound);
                };
                suffix.push(name);
                let Some(parent) = existing.parent() else {
                    return Err(PathGuardError::NotFound);
                };
                if parent.as_os_str().is_empty() {
                    return Err(PathGuardError::NotFound);
                }
                existing = parent.to_path_buf();
            }
            Err(_) => return Err(PathGuardError::NotFound),
        }
    }
}

fn csv_escape(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') || value.contains('\r') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

const CSV_HEADER: &str =
    "ts,seq,client,tool,capability,risk,decision,target,args,result,durationMs,traceId\n";

fn write_audit_csv_row(writer: &mut impl Write, entry: &Value) -> Result<(), RpcError> {
    let ts = entry.get("ts").and_then(Value::as_str).unwrap_or("");
    let seq = entry.get("seq").map(Value::to_string).unwrap_or_default();
    let client = entry_client(entry).unwrap_or("");
    let tool = entry.get("tool").and_then(Value::as_str).unwrap_or("");
    let capability = entry
        .get("capability")
        .and_then(Value::as_str)
        .unwrap_or("");
    let risk = entry.get("risk").map(Value::to_string).unwrap_or_default();
    let decision = entry.get("decision").and_then(Value::as_str).unwrap_or("");
    let target = entry
        .get("target")
        .map(Value::to_string)
        .unwrap_or_default();
    let args = entry.get("args").map(Value::to_string).unwrap_or_default();
    let result = entry
        .get("result")
        .map(Value::to_string)
        .unwrap_or_default();
    let duration = entry
        .get("durationMs")
        .map(Value::to_string)
        .unwrap_or_default();
    let trace = entry.get("traceId").and_then(Value::as_str).unwrap_or("");
    let row = format!(
        "{},{},{},{},{},{},{},{},{},{},{},{}\n",
        csv_escape(ts),
        csv_escape(&seq),
        csv_escape(client),
        csv_escape(tool),
        csv_escape(capability),
        csv_escape(&risk),
        csv_escape(decision),
        csv_escape(&target),
        csv_escape(&args),
        csv_escape(&result),
        csv_escape(&duration),
        csv_escape(trace)
    );
    writer
        .write_all(row.as_bytes())
        .map_err(|err| RpcError::internal(format!("gravar exportação: {err}")))
}

pub(crate) fn write_export_0600(path: &Path, contents: &str) -> Result<(), RpcError> {
    write_export_0600_with(path, |writer| {
        writer
            .write_all(contents.as_bytes())
            .map_err(|err| RpcError::internal(format!("gravar exportação: {err}")))
    })
}

/// Grava a exportação em arquivo temporário `0600` via writer em streaming,
/// sincroniza e renomeia atomicamente para `path`.
pub(crate) fn write_export_0600_with(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<std::fs::File>) -> Result<(), RpcError>,
) -> Result<(), RpcError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            std::fs::create_dir_all(parent).map_err(|err| {
                RpcError::internal(format!("criar diretório de exportação: {err}"))
            })?;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "export".to_string());
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let tmp = parent.join(format!(
        ".{file_name}.tmp.{}.{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let write_result: Result<(), RpcError> = (|| {
        let file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|err| RpcError::internal(format!("abrir exportação: {err}")))?;
        let mut writer = BufWriter::new(file);
        write(&mut writer)?;
        writer
            .flush()
            .map_err(|err| RpcError::internal(format!("flush da exportação: {err}")))?;
        writer
            .get_ref()
            .sync_all()
            .map_err(|err| RpcError::internal(format!("sincronizar exportação: {err}")))?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(RpcError::internal(format!("renomear exportação: {err}")));
    }
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    Ok(())
}

impl RpcService for AgentAdminService {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        _ctx: &'a CallContext,
    ) -> Pin<Box<dyn Future<Output = Option<Result<Value, RpcError>>> + Send + 'a>> {
        Box::pin(async move {
            let runtime = current_runtime(&self.runtime);
            let result: Result<Value, RpcError> = match method {
                "agent.hello" => (|| {
                    let Some(token) = params.get("token").and_then(Value::as_str) else {
                        return Err(RpcError::permission_denied("token de cliente ausente"));
                    };
                    match runtime.authenticate(token) {
                        Some(client_id) => Ok(json!({
                            "clientId": client_id,
                            "policy": runtime.policy_json(),
                            "capabilitiesDigest": podstack_core::capabilities::catalog_digest(),
                            "expiresAt": Value::Null,
                        })),
                        None => Err(RpcError::permission_denied("token de cliente inválido")),
                    }
                })(),
                "agent.status" => Ok(runtime.status_json()),
                "agent.policy.get" => Ok(runtime.policy_json()),
                "agent.approvals.list" => {
                    let items = runtime.pending_approvals();
                    let total = items.len();
                    Ok(json!({"items": items, "total": total}))
                }
                "agent.approvals.decide" => (|| {
                    let id = params
                        .get("id")
                        .or_else(|| params.get("approvalId"))
                        .and_then(Value::as_str)
                        .ok_or_else(|| RpcError::invalid_params("id da aprovação ausente"))?;
                    let decision_raw = params
                        .get("decision")
                        .and_then(Value::as_str)
                        .ok_or_else(|| RpcError::invalid_params("campo decision ausente"))?;
                    let decision = parse_decision(decision_raw)?;
                    let request = runtime.decide_approval(id, decision)?;
                    Ok(json!({
                        "id": request.id,
                        "decision": decision_raw,
                        "request": request,
                    }))
                })(),
                "agent.connections.list" => Ok(runtime.connections_json()),
                "agent.connections.revoke" => (|| {
                    let id = params
                        .get("id")
                        .or_else(|| params.get("client"))
                        .or_else(|| params.get("session"))
                        .and_then(Value::as_str)
                        .ok_or_else(|| RpcError::invalid_params("id da conexão ausente"))?;
                    runtime.revoke_connection(id)
                })(),
                "agent.connections.revokeAll" => runtime.revoke_all_connections(),
                "audit.query" => (|| {
                    let limit = params
                        .get("limit")
                        .and_then(Value::as_u64)
                        .unwrap_or(100)
                        .clamp(1, 1000) as usize;
                    let offset = params.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                    let mut total = 0usize;
                    let mut page: Vec<Value> = Vec::new();
                    runtime.stream_audit_entries(|entry| {
                        if !entry_matches_audit_filter(&entry, &params) {
                            return Ok(());
                        }
                        if total >= offset && page.len() < limit {
                            page.push(entry);
                        }
                        total += 1;
                        Ok(())
                    })?;
                    let next = if offset + page.len() < total {
                        Some(offset + page.len())
                    } else {
                        None
                    };
                    Ok(json!({
                        "items": page,
                        "total": total,
                        "offset": offset,
                        "limit": limit,
                        "nextOffset": next,
                    }))
                })(),
                "audit.verify" => (|| {
                    let report = AuditLog::verify(runtime.audit_path())
                        .map_err(|err| RpcError::internal(err.to_string()))?;
                    Ok(json!({
                        "valid": report.valid,
                        "entries": report.entries,
                        "firstInvalidLine": report.first_invalid_line,
                        "message": report.message,
                    }))
                })(),
                "audit.export" => (|| {
                    let format = params
                        .get("format")
                        .and_then(Value::as_str)
                        .unwrap_or("json")
                        .to_ascii_lowercase();
                    let ext = match format.as_str() {
                        "json" => "json",
                        "csv" => "csv",
                        other => {
                            return Err(RpcError::invalid_params(format!(
                                "formato de exportação inválido '{other}' (use json ou csv)"
                            )))
                        }
                    };
                    let raw_path = match params.get("path").and_then(Value::as_str) {
                        Some(path) if !path.is_empty() => {
                            let candidate = std::path::PathBuf::from(path);
                            if candidate.is_relative() {
                                std::env::current_dir()
                                    .map_err(|err| {
                                        RpcError::internal(format!(
                                            "diretório atual inválido: {err}"
                                        ))
                                    })?
                                    .join(candidate)
                            } else {
                                candidate
                            }
                        }
                        _ => runtime.paths.audit_dir.join(format!(
                            "export-{}.{}",
                            chrono::Utc::now().format("%Y%m%dT%H%M%S%.3fZ"),
                            ext
                        )),
                    };
                    let validated = validate_export_path(&raw_path).map_err(|err| {
                        RpcError::invalid_params(format!(
                            "Caminho de exportação inválido: {}",
                            err.message()
                        ))
                    })?;
                    let audit_path = runtime.audit_path();
                    let audit_canonical = audit_path
                        .parent()
                        .and_then(|p| std::fs::canonicalize(p).ok())
                        .and_then(|p| audit_path.file_name().map(|n| p.join(n)))
                        .unwrap_or_else(|| audit_path.clone());
                    if validated == audit_canonical || validated == audit_path {
                        return Err(RpcError::invalid_params(
                            "não é permitido sobrescrever o arquivo de auditoria",
                        ));
                    }
                    if let Some(parent) = raw_path.parent() {
                        if !parent.as_os_str().is_empty() && !parent.exists() {
                            std::fs::create_dir_all(parent).map_err(|err| {
                                RpcError::internal(format!("criar diretório de exportação: {err}"))
                            })?;
                            let _ = std::fs::set_permissions(
                                parent,
                                std::fs::Permissions::from_mode(0o700),
                            );
                        }
                    }
                    let path = canonical_write_target(&raw_path).map_err(|err| {
                        RpcError::invalid_params(format!(
                            "Caminho de exportação inválido: {}",
                            err.message()
                        ))
                    })?;
                    if path == audit_canonical || path == audit_path {
                        return Err(RpcError::invalid_params(
                            "não é permitido sobrescrever o arquivo de auditoria",
                        ));
                    }
                    let json_format = format == "json";
                    let mut entries_count = 0usize;
                    write_export_0600_with(&path, |writer| {
                        if json_format {
                            writer.write_all(b"[\n").map_err(|err| {
                                RpcError::internal(format!("gravar exportação: {err}"))
                            })?;
                        } else {
                            writer.write_all(CSV_HEADER.as_bytes()).map_err(|err| {
                                RpcError::internal(format!("gravar exportação: {err}"))
                            })?;
                        }
                        runtime.stream_audit_entries(|entry| {
                            if !entry_matches_audit_filter(&entry, &params) {
                                return Ok(());
                            }
                            if json_format {
                                if entries_count > 0 {
                                    writer.write_all(b",\n").map_err(|err| {
                                        RpcError::internal(format!("gravar exportação: {err}"))
                                    })?;
                                }
                                let text = serde_json::to_string_pretty(&entry)
                                    .map_err(|err| RpcError::internal(err.to_string()))?;
                                writer.write_all(text.as_bytes()).map_err(|err| {
                                    RpcError::internal(format!("gravar exportação: {err}"))
                                })?;
                            } else {
                                write_audit_csv_row(writer, &entry)?;
                            }
                            entries_count += 1;
                            Ok(())
                        })?;
                        if json_format {
                            writer.write_all(b"\n]\n").map_err(|err| {
                                RpcError::internal(format!("gravar exportação: {err}"))
                            })?;
                        }
                        Ok(())
                    })?;
                    Ok(json!({
                        "path": path.to_string_lossy(),
                        "format": ext,
                        "entries": entries_count,
                        "redacted": true,
                    }))
                })(),
                _ => return None,
            };
            Some(result)
        })
    }

    fn methods(&self) -> &'static [&'static str] {
        ADMIN_METHODS
    }
}

/// Serviço `operations.*` apoiado no `OperationStore` do core.
pub struct OperationsService {
    runtime: RuntimeHandle,
}

impl OperationsService {
    pub fn new(runtime: RuntimeHandle) -> Self {
        Self { runtime }
    }
}

impl RpcService for OperationsService {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        _ctx: &'a CallContext,
    ) -> Pin<Box<dyn Future<Output = Option<Result<Value, RpcError>>> + Send + 'a>> {
        Box::pin(async move {
            let runtime = current_runtime(&self.runtime);
            let result: Result<Value, RpcError> = match method {
                "operations.create" => {
                    let capability = params
                        .get("capability")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    let state = params
                        .get("state")
                        .and_then(Value::as_str)
                        .unwrap_or("queued");
                    runtime.ops_create(capability, state)
                }
                "operations.get" => {
                    let Some(id) = params
                        .get("operationId")
                        .or_else(|| params.get("id"))
                        .and_then(Value::as_str)
                    else {
                        return Some(Err(RpcError::invalid_params("operationId ausente")));
                    };
                    runtime.ops_get(id)
                }
                "operations.cancel" => {
                    let Some(id) = params
                        .get("operationId")
                        .or_else(|| params.get("id"))
                        .and_then(Value::as_str)
                    else {
                        return Some(Err(RpcError::invalid_params("operationId ausente")));
                    };
                    runtime.ops_cancel(id)
                }
                "operations.list" => {
                    let state = params.get("state").and_then(Value::as_str);
                    let capability = params.get("capability").and_then(Value::as_str);
                    Ok(runtime.ops_list(state, capability))
                }
                _ => return None,
            };
            Some(result)
        })
    }

    fn methods(&self) -> &'static [&'static str] {
        OPERATIONS_METHODS
    }
}
