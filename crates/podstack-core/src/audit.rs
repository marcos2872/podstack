// SPDX-License-Identifier: GPL-3.0-or-later
//! Log de auditoria JSONL append-only `0600` com hash-chain SHA-256.
//!
//! Cada linha é um objeto JSON com `v`, `ts`, `seq`, `prev_hash`, `hash` e os
//! campos da entrada (redigidos por [`crate::redact`]). O `hash` é
//! `sha256:<hex>` sobre a serialização canônica (chaves ordenadas) do registro
//! sem o campo `hash`. Alterar ou remover qualquer registro intermediário
//! quebra [`AuditLog::verify`].

use crate::redact::redact_json;
use crate::CoreError;
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Hash anterior do primeiro registro da cadeia.
pub const GENESIS_HASH: &str =
    "sha256:0000000000000000000000000000000000000000000000000000000000000000";

/// Registro retornado por [`AuditLog::append`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AuditRecord {
    pub seq: u64,
    pub ts: String,
    pub prev_hash: String,
    pub hash: String,
    pub entry: Value,
}

/// Resultado de [`AuditLog::verify`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct VerifyReport {
    pub valid: bool,
    pub entries: u64,
    pub first_invalid_line: Option<u64>,
    pub message: Option<String>,
}

/// Resultado de [`AuditLog::cleanup`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CleanupReport {
    pub removed: u64,
    pub kept: u64,
    pub file_removed: bool,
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

fn canonical_bytes(record: &BTreeMap<String, Value>) -> Result<Vec<u8>, CoreError> {
    Ok(serde_json::to_vec(record)?)
}

fn compute_hash(record: &BTreeMap<String, Value>) -> Result<String, CoreError> {
    let mut hasher = Sha256::new();
    hasher.update(canonical_bytes(record)?);
    Ok(format!("sha256:{}", hex_encode(&hasher.finalize())))
}

fn ensure_dir_0700(dir: &Path) -> Result<(), CoreError> {
    if !dir.exists() {
        fs::create_dir_all(dir)?;
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

/// Log append-only apontando para um arquivo JSONL.
#[derive(Debug, Clone)]
pub struct AuditLog {
    path: PathBuf,
    seq: u64,
    prev_hash: String,
}

impl AuditLog {
    /// Abre/cria o arquivo (pai `0700`, arquivo `0600`) e posiciona a cadeia
    /// após o último registro existente.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                ensure_dir_0700(parent)?;
            }
        }
        let mut seq = 0u64;
        let mut prev_hash = GENESIS_HASH.to_string();
        if path.exists() {
            let contents = fs::read_to_string(&path)?;
            for line in contents.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                let value: Value = serde_json::from_str(line)
                    .map_err(|err| CoreError::Audit(format!("linha inválida: {err}")))?;
                seq = value.get("seq").and_then(Value::as_u64).unwrap_or(seq);
                prev_hash = value
                    .get("hash")
                    .and_then(Value::as_str)
                    .unwrap_or(GENESIS_HASH)
                    .to_string();
            }
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&path)?;
        file.sync_data().ok();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        Ok(Self {
            path,
            seq,
            prev_hash,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn len(&self) -> u64 {
        self.seq
    }

    pub fn is_empty(&self) -> bool {
        self.seq == 0
    }

    /// Redige e anexa uma entrada. `fields` deve ser um objeto JSON (outros
    /// valores são embrulhados em `{"value": ...}`).
    pub fn append(&mut self, fields: Value) -> Result<AuditRecord, CoreError> {
        let redacted = redact_json(&fields);
        let mut record: BTreeMap<String, Value> = match redacted {
            Value::Object(map) => map.into_iter().collect(),
            other => {
                let mut map = BTreeMap::new();
                map.insert("value".into(), other);
                map
            }
        };
        let ts = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        let seq = self.seq + 1;
        let prev_hash = self.prev_hash.clone();
        record.insert("v".into(), json!(1));
        record.insert("ts".into(), json!(ts));
        record.insert("seq".into(), json!(seq));
        record.insert("prev_hash".into(), json!(prev_hash));
        record.remove("hash");
        let hash = compute_hash(&record)?;
        record.insert("hash".into(), json!(hash));

        let line = serde_json::to_string(&record)?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&self.path)?;
        file.write_all(line.as_bytes())?;
        file.write_all(b"\n")?;
        file.flush()?;
        fs::set_permissions(&self.path, fs::Permissions::from_mode(0o600))?;

        self.seq = seq;
        self.prev_hash = hash.clone();
        let entry = Value::Object(record.into_iter().collect());
        Ok(AuditRecord {
            seq,
            ts,
            prev_hash,
            hash,
            entry,
        })
    }

    /// Verifica a integridade da cadeia no arquivo. Arquivo inexistente é
    /// considerado válido com zero entradas.
    pub fn verify(path: impl AsRef<Path>) -> Result<VerifyReport, CoreError> {
        let path = path.as_ref();
        if !path.exists() {
            return Ok(VerifyReport {
                valid: true,
                entries: 0,
                first_invalid_line: None,
                message: None,
            });
        }
        let contents = fs::read_to_string(path)?;
        let mut expected_prev = GENESIS_HASH.to_string();
        let mut expected_seq = 1u64;
        let mut entries = 0u64;
        for (index, line) in contents.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let line_no = (index + 1) as u64;
            let value: Value = match serde_json::from_str(line) {
                Ok(v) => v,
                Err(err) => {
                    return Ok(VerifyReport {
                        valid: false,
                        entries,
                        first_invalid_line: Some(line_no),
                        message: Some(format!("JSON inválido: {err}")),
                    })
                }
            };
            let Some(object) = value.as_object() else {
                return Ok(VerifyReport {
                    valid: false,
                    entries,
                    first_invalid_line: Some(line_no),
                    message: Some("registro não é um objeto JSON".into()),
                });
            };
            let recorded_hash = object
                .get("hash")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let recorded_prev = object
                .get("prev_hash")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let seq = object.get("seq").and_then(Value::as_u64).unwrap_or(0);
            let mut without_hash: BTreeMap<String, Value> = object
                .iter()
                .filter(|(k, _)| k.as_str() != "hash")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            without_hash.remove("hash");
            let computed = compute_hash(&without_hash)?;
            if seq != expected_seq {
                return Ok(VerifyReport {
                    valid: false,
                    entries,
                    first_invalid_line: Some(line_no),
                    message: Some(format!(
                        "seq fora de ordem: esperado {expected_seq}, encontrado {seq}"
                    )),
                });
            }
            if recorded_prev != expected_prev {
                return Ok(VerifyReport {
                    valid: false,
                    entries,
                    first_invalid_line: Some(line_no),
                    message: Some("prev_hash não corresponde ao registro anterior".into()),
                });
            }
            if recorded_hash != computed {
                return Ok(VerifyReport {
                    valid: false,
                    entries,
                    first_invalid_line: Some(line_no),
                    message: Some("hash não corresponde ao conteúdo do registro".into()),
                });
            }
            expected_prev = recorded_hash;
            expected_seq += 1;
            entries += 1;
        }
        Ok(VerifyReport {
            valid: true,
            entries,
            first_invalid_line: None,
            message: None,
        })
    }

    /// Remove registros com `ts` mais antigo que `retention_days`.
    ///
    /// Se sobrarem registros, o arquivo é reescrito atomicamente (tmp `0600` +
    /// rename) e a cadeia é reancorada no primeiro registro mantido, de modo
    /// que [`AuditLog::verify`] continue válido. Se todos expirarem, o arquivo
    /// é removido.
    pub fn cleanup(&mut self, retention_days: u32) -> Result<CleanupReport, CoreError> {
        if !self.path.exists() {
            return Ok(CleanupReport {
                removed: 0,
                kept: 0,
                file_removed: false,
            });
        }
        let cutoff = Utc::now() - Duration::days(i64::from(retention_days));
        let contents = fs::read_to_string(&self.path)?;
        let mut kept_records: Vec<BTreeMap<String, Value>> = Vec::new();
        let mut removed = 0u64;
        for line in contents.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let value: Value = serde_json::from_str(line)
                .map_err(|err| CoreError::Audit(format!("linha inválida: {err}")))?;
            let Some(object) = value.as_object() else {
                removed += 1;
                continue;
            };
            let ts = object
                .get("ts")
                .and_then(Value::as_str)
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&Utc));
            let keep = match ts {
                Some(ts) => ts >= cutoff,
                None => false,
            };
            if keep {
                let map: BTreeMap<String, Value> = object
                    .iter()
                    .filter(|(k, _)| k.as_str() != "hash")
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                kept_records.push(map);
            } else {
                removed += 1;
            }
        }
        if removed == 0 {
            return Ok(CleanupReport {
                removed: 0,
                kept: kept_records.len() as u64,
                file_removed: false,
            });
        }
        if kept_records.is_empty() {
            fs::remove_file(&self.path)?;
            self.seq = 0;
            self.prev_hash = GENESIS_HASH.to_string();
            return Ok(CleanupReport {
                removed,
                kept: 0,
                file_removed: true,
            });
        }

        // reancora a cadeia nos registros mantidos
        let mut out = String::new();
        let mut prev_hash = GENESIS_HASH.to_string();
        let mut last_seq = 0u64;
        for (idx, mut record) in kept_records.into_iter().enumerate() {
            let seq = idx as u64 + 1;
            record.insert("seq".into(), json!(seq));
            record.insert("prev_hash".into(), json!(prev_hash));
            record.remove("hash");
            let hash = compute_hash(&record)?;
            record.insert("hash".into(), json!(hash));
            out.push_str(&serde_json::to_string(&record)?);
            out.push('\n');
            prev_hash = hash;
            last_seq = seq;
        }
        let tmp_path = self
            .path
            .with_extension(format!("jsonl.tmp.{}", std::process::id()));
        {
            let mut file = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&tmp_path)?;
            file.write_all(out.as_bytes())?;
            file.flush()?;
        }
        fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))?;
        fs::rename(&tmp_path, &self.path)?;
        self.seq = last_seq;
        self.prev_hash = prev_hash;
        let kept = last_seq;
        Ok(CleanupReport {
            removed,
            kept,
            file_removed: false,
        })
    }
}
