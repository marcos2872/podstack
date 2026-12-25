// SPDX-License-Identifier: GPL-3.0-or-later
//! Testes unitários da fundação: paths, redaction, auditoria, política,
//! settings e operações.

use podstack_core::audit::{AuditLog, GENESIS_HASH};
use podstack_core::operations::{OperationState, OperationStore};
use podstack_core::paths::Paths;
use podstack_core::policy::{
    evaluate, ApprovalDecision, ApprovalRequest, PolicyConfig, PolicyMode, PolicyOutcome, RiskClass,
};
use podstack_core::redact::{is_sensitive_key, redact_json, redact_str, REDACTED};
use podstack_core::settings::Settings;
use serde_json::json;
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;

#[test]
fn paths_respect_xdg_and_overrides() {
    let env: HashMap<&str, &str> = HashMap::from([
        ("XDG_RUNTIME_DIR", "/run/user/1000"),
        ("HOME", "/home/alice"),
        ("PODSTACK_CONTROL_SOCKET", "/tmp/custom.sock"),
    ]);
    let paths = Paths::from_lookup(|key| env.get(key).map(|v| (*v).to_string()));
    assert_eq!(
        paths.runtime_dir,
        std::path::Path::new("/run/user/1000/podstack")
    );
    assert_eq!(
        paths.control_socket,
        std::path::Path::new("/tmp/custom.sock")
    );
    assert_eq!(
        paths.agent_socket,
        std::path::Path::new("/run/user/1000/podstack/agent.sock")
    );
    assert_eq!(
        paths.podman_socket,
        std::path::Path::new("/run/user/1000/podman/podman.sock")
    );
    assert_eq!(
        paths.data_dir,
        std::path::Path::new("/home/alice/.local/share/podstack")
    );
    assert_eq!(
        paths.config_file,
        std::path::Path::new("/home/alice/.config/podstack/config.json")
    );
    assert_eq!(
        paths.state_dir,
        std::path::Path::new("/home/alice/.local/state/podstack")
    );
    assert_eq!(
        paths.audit_dir,
        std::path::Path::new("/home/alice/.local/state/podstack/agent")
    );
    assert_eq!(
        paths.audit_file(),
        std::path::Path::new("/home/alice/.local/state/podstack/agent/audit.jsonl")
    );
    assert_eq!(
        paths.token_dir,
        std::path::Path::new("/home/alice/.local/share/podstack/agent/tokens")
    );

    let custom: HashMap<&str, &str> = HashMap::from([
        ("XDG_RUNTIME_DIR", "/run/user/7"),
        ("XDG_DATA_HOME", "/data"),
        ("XDG_CONFIG_HOME", "/cfg"),
        ("XDG_STATE_HOME", "/state"),
        ("PODSTACK_AGENT_SOCKET", "/tmp/agent.sock"),
        ("PODSTACK_PODMAN_SOCKET", "/tmp/podman.sock"),
    ]);
    let paths = Paths::from_lookup(|key| custom.get(key).map(|v| (*v).to_string()));
    assert_eq!(paths.agent_socket, std::path::Path::new("/tmp/agent.sock"));
    assert_eq!(
        paths.podman_socket,
        std::path::Path::new("/tmp/podman.sock")
    );
    assert_eq!(paths.data_dir, std::path::Path::new("/data/podstack"));
    assert_eq!(
        paths.config_file,
        std::path::Path::new("/cfg/podstack/config.json")
    );
    assert_eq!(
        paths.audit_dir,
        std::path::Path::new("/state/podstack/agent")
    );
}

#[test]
fn redact_keys_and_strings() {
    assert!(is_sensitive_key("password"));
    assert!(is_sensitive_key("DB_PASSWORD"));
    assert!(is_sensitive_key("Authorization"));
    assert!(is_sensitive_key("api_key"));
    assert!(is_sensitive_key("agentToken"));
    assert!(!is_sensitive_key("name"));
    assert!(!is_sensitive_key("image"));

    let json_value = json!({
        "name": "web",
        "env": {"DB_PASSWORD": "hunter2", "PATH": "/usr/bin"},
        "auth": {"token": "abc", "user": "bob"},
        "authorization": "Bearer xyz",
        "url": "https://user:secretpass@example.com/repo?token=querytoken&x=1"
    });
    let redacted = redact_json(&json_value);
    let text = serde_json::to_string(&redacted).expect("serialize");
    assert!(!text.contains("hunter2"), "senha de env vazou: {text}");
    assert!(!text.contains("abc"), "token vazou: {text}");
    assert!(!text.contains("xyz"), "authorization vazou: {text}");
    assert!(!text.contains("secretpass"), "userinfo vazou: {text}");
    assert!(!text.contains("querytoken"), "query token vazou: {text}");
    assert_eq!(redacted["env"]["PATH"], json!("/usr/bin"));
    assert_eq!(redacted["env"]["DB_PASSWORD"], json!(REDACTED));
    assert_eq!(redacted["auth"]["user"], json!("bob"));

    let pem = "antes\n-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\nBBBB\n-----END OPENSSH PRIVATE KEY-----\ndepois";
    let out = redact_str(pem);
    assert!(out.contains(REDACTED));
    assert!(!out.contains("AAAA"));
    assert!(out.contains("antes") && out.contains("depois"));

    let header = "Authorization: Bearer super-secret-token";
    let out = redact_str(header);
    assert!(!out.contains("super-secret-token"));
    assert!(out.contains(REDACTED));

    let query = "GET /x?access_token=abc123&page=2";
    let out = redact_str(query);
    assert!(!out.contains("abc123"));
    assert!(out.contains("page=2"));
}

#[test]
fn audit_append_verify_and_cleanup() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("agent").join("audit.jsonl");
    let mut log = AuditLog::open(&path).expect("open");
    let mode = std::fs::metadata(&path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);

    let first = log
        .append(json!({"tool": "podstack_containers_list", "args": {"token": "abc"}}))
        .expect("append 1");
    assert_eq!(first.seq, 1);
    assert_eq!(first.prev_hash, GENESIS_HASH);
    assert_eq!(first.entry["args"]["token"], json!(REDACTED));
    // O hash SHA-256 pode conter a substring "abc" por acaso; valide o valor
    // redigido (com aspas) em vez da substring solta no registro inteiro.
    assert!(!serde_json::to_string(&first.entry)
        .expect("ser")
        .contains("\"abc\""));

    let second = log
        .append(json!({"tool": "podstack_containers_remove", "args": {"targets": ["api"]}}))
        .expect("append 2");
    assert_eq!(second.seq, 2);
    assert_eq!(second.prev_hash, first.hash);

    let report = AuditLog::verify(&path).expect("verify");
    assert!(report.valid, "cadeia deveria ser válida: {report:?}");
    assert_eq!(report.entries, 2);

    // adulteração quebra a verificação
    let original = std::fs::read_to_string(&path).expect("read");
    let tampered = original.replace("api", "other");
    std::fs::write(&path, tampered).expect("write tampered");
    let bad = AuditLog::verify(&path).expect("verify bad");
    assert!(!bad.valid);
    assert_eq!(bad.first_invalid_line, Some(2));
    std::fs::write(&path, &original).expect("restore");

    // retenção longa mantém tudo
    let kept = log.cleanup(30).expect("cleanup keep");
    assert_eq!(kept.removed, 0);
    assert_eq!(kept.kept, 2);

    // retenção 0 remove tudo e apaga o arquivo
    let removed = log.cleanup(0).expect("cleanup remove");
    assert_eq!(removed.removed, 2);
    assert!(removed.file_removed);
    assert!(!path.exists());
    assert_eq!(log.len(), 0);

    // arquivo inexistente é válido e vazio
    let empty = AuditLog::verify(&path).expect("verify missing");
    assert!(empty.valid && empty.entries == 0);

    // reabrir continua a cadeia
    let mut reopened = AuditLog::open(&path).expect("reopen");
    let third = reopened.append(json!({"tool": "x"})).expect("append 3");
    assert_eq!(third.seq, 1);
    assert_eq!(third.prev_hash, GENESIS_HASH);
}

#[test]
fn policy_matrix() {
    let trusted = PolicyConfig {
        mode: PolicyMode::Trusted,
        ..PolicyConfig::default()
    };
    assert_eq!(
        evaluate(&trusted, RiskClass::Read, "containers.list"),
        PolicyOutcome::Allow
    );
    assert_eq!(
        evaluate(&trusted, RiskClass::Mutate, "containers.start"),
        PolicyOutcome::Allow
    );
    assert_eq!(
        evaluate(&trusted, RiskClass::Destructive, "containers.remove"),
        PolicyOutcome::RequireApproval
    );
    assert_eq!(
        evaluate(&trusted, RiskClass::HighRisk, "containers.exec"),
        PolicyOutcome::RequireApproval
    );
    assert_eq!(
        evaluate(&trusted, RiskClass::Privileged, "setup.apply"),
        PolicyOutcome::Deny
    );
    assert_eq!(
        evaluate(&trusted, RiskClass::Read, "containers.list"),
        PolicyOutcome::Allow
    );

    let trusted_all = PolicyConfig {
        trust_destructive: true,
        ..trusted.clone()
    };
    assert_eq!(
        evaluate(&trusted_all, RiskClass::Destructive, "containers.remove"),
        PolicyOutcome::Allow
    );
    assert_eq!(
        evaluate(&trusted_all, RiskClass::HighRisk, "containers.exec"),
        PolicyOutcome::RequireApproval
    );

    let read_only = PolicyConfig {
        mode: PolicyMode::ReadOnly,
        ..PolicyConfig::default()
    };
    assert_eq!(
        evaluate(&read_only, RiskClass::Read, "containers.list"),
        PolicyOutcome::Allow
    );
    assert_eq!(
        evaluate(&read_only, RiskClass::Mutate, "containers.start"),
        PolicyOutcome::Deny
    );

    let ask = PolicyConfig {
        mode: PolicyMode::Ask,
        ..PolicyConfig::default()
    };
    assert_eq!(
        evaluate(&ask, RiskClass::Mutate, "containers.start"),
        PolicyOutcome::Allow
    );
    assert_eq!(
        evaluate(&ask, RiskClass::Destructive, "containers.remove"),
        PolicyOutcome::RequireApproval
    );

    let exec_off = PolicyConfig {
        exec_enabled: false,
        files_enabled: false,
        ..trusted.clone()
    };
    assert_eq!(
        evaluate(&exec_off, RiskClass::HighRisk, "containers.exec"),
        PolicyOutcome::Deny
    );
    assert_eq!(
        evaluate(&exec_off, RiskClass::HighRisk, "machines.files.upload"),
        PolicyOutcome::Deny
    );

    let denied = PolicyConfig {
        deny_tools: vec!["containers.remove".into()],
        ..trusted.clone()
    };
    assert_eq!(
        evaluate(&denied, RiskClass::Destructive, "containers.remove"),
        PolicyOutcome::Deny
    );

    let allow_only = PolicyConfig {
        allow_tools: vec!["containers.list".into()],
        ..trusted.clone()
    };
    assert_eq!(
        evaluate(&allow_only, RiskClass::Mutate, "containers.start"),
        PolicyOutcome::Deny
    );

    let rootful = PolicyConfig {
        rootful: true,
        ..trusted
    };
    assert_eq!(
        evaluate(&rootful, RiskClass::Mutate, "containers.start"),
        PolicyOutcome::Deny
    );
    assert_eq!(
        evaluate(&rootful, RiskClass::Read, "containers.list"),
        PolicyOutcome::Allow
    );

    let request = ApprovalRequest {
        id: "apr_1".into(),
        client: "claude-code".into(),
        capability: "containers.remove".into(),
        args_hash: "sha256:abc".into(),
        risk: RiskClass::Destructive,
        summary: "remover container api".into(),
        args: json!({"targets": ["api"]}),
        expires_at: "2026-12-24T22:00:00Z".into(),
    };
    assert_eq!(request.risk, RiskClass::Destructive);
    assert!(ApprovalDecision::AllowOnce.is_allow());
    assert!(!ApprovalDecision::Deny.is_allow());
}

#[test]
fn settings_defaults_schema_and_persistence() {
    let mut settings = Settings::defaults();
    assert_eq!(settings.get("general.language"), Some(&json!("pt-BR")));
    assert_eq!(settings.get("appearance.theme"), Some(&json!("system")));
    assert_eq!(settings.get("agent.policy"), Some(&json!("trusted")));
    assert_eq!(settings.get("agent.exec.enabled"), Some(&json!(true)));
    assert_eq!(settings.get("agent.files.enabled"), Some(&json!(true)));
    assert_eq!(settings.get("agent.audit.retentionDays"), Some(&json!(30)));
    assert_eq!(settings.policy_mode(), PolicyMode::Trusted);
    assert!(settings.to_json()["engine.socket"].is_string());

    assert!(settings.set("agent.policy", json!("ask")).is_ok());
    assert!(settings.set("agent.policy", json!("invalid")).is_err());
    assert!(settings.set("agent.audit.retentionDays", json!(3)).is_err());
    assert!(settings.set("agent.audit.retentionDays", json!(45)).is_ok());
    assert!(settings.set("chave.desconhecida", json!(1)).is_err());
    assert!(matches!(
        settings.set("unknown.key", json!(1)),
        Err(podstack_core::CoreError::UnknownKey(_))
    ));

    let schema = Settings::schema();
    let keys: Vec<&str> = schema
        .as_array()
        .expect("array")
        .iter()
        .filter_map(|item| item.get("key").and_then(|v| v.as_str()))
        .collect();
    assert!(keys.contains(&"agent.policy"));
    assert!(keys.contains(&"agent.audit.retentionDays"));

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("cfg").join("config.json");
    // arquivo ausente → defaults
    let loaded = Settings::load(&path).expect("load missing");
    assert_eq!(loaded.get("agent.policy"), Some(&json!("trusted")));

    settings.save(&path).expect("save");
    let mode = std::fs::metadata(&path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
    let reloaded = Settings::load(&path).expect("reload");
    assert_eq!(reloaded.get("agent.policy"), Some(&json!("ask")));
    assert_eq!(reloaded.get("agent.audit.retentionDays"), Some(&json!(45)));
}

#[test]
fn operations_store_create_update_cancel_and_persist() {
    let mut store = OperationStore::memory();
    let op = store.create("containers.pull").expect("create");
    assert_eq!(op.state, OperationState::Queued);
    assert!(op.id.starts_with("op_"));
    assert!(store.get(&op.id).is_some());
    assert_eq!(store.list().len(), 1);

    let updated = store
        .update(
            &op.id,
            OperationState::Running,
            Some(json!({"percent": 40})),
            None,
            None,
        )
        .expect("update");
    assert_eq!(updated.state, OperationState::Running);
    assert_eq!(updated.progress, Some(json!({"percent": 40})));

    let cancelled = store.cancel(&op.id).expect("cancel");
    assert_eq!(cancelled.state, OperationState::Cancelled);
    assert_eq!(
        store.cancel(&op.id).expect("cancel idempotente").state,
        OperationState::Cancelled
    );
    assert!(matches!(
        store.cancel("op_inexistente"),
        Err(podstack_core::CoreError::OperationNotFound(_))
    ));

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("operations.json");
    let mut persisted = OperationStore::open(&path).expect("open");
    let op = persisted.create("machines.create").expect("create");
    persisted
        .update(
            &op.id,
            OperationState::Succeeded,
            None,
            Some(json!({"ok": true})),
            None,
        )
        .expect("update");
    let mode = std::fs::metadata(&path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
    let reloaded = OperationStore::open(&path).expect("reload");
    let found = reloaded.get(&op.id).expect("found");
    assert_eq!(found.state, OperationState::Succeeded);
    assert_eq!(found.result, Some(json!({"ok": true})));
}

#[test]
fn audit_cleanup_partial_removes_old_and_reanchors_chain() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("agent").join("audit.jsonl");
    let mut log = AuditLog::open(&path).expect("open");
    log.append(json!({"tool": "old"})).expect("append old");
    log.append(json!({"tool": "new"})).expect("append new");

    // Envelhece apenas o primeiro registro mantendo o JSON válido.
    let contents = std::fs::read_to_string(&path).expect("read");
    let mut lines: Vec<String> = contents.lines().map(str::to_owned).collect();
    let mut first: serde_json::Value = serde_json::from_str(&lines[0]).expect("first json");
    first["ts"] = json!("2000-01-01T00:00:00.000Z");
    lines[0] = serde_json::to_string(&first).expect("first serialize");
    std::fs::write(&path, format!("{}\n", lines.join("\n"))).expect("write aged");

    let report = log.cleanup(30).expect("cleanup partial");
    assert_eq!(report.removed, 1);
    assert_eq!(report.kept, 1);
    assert!(!report.file_removed);

    let after = std::fs::read_to_string(&path).expect("read after");
    assert!(!after.contains("old"));
    assert!(after.contains("new"));
    let verify = AuditLog::verify(&path).expect("verify reanchored");
    assert!(
        verify.valid,
        "cadeia reancorada deveria ser válida: {verify:?}"
    );
    assert_eq!(verify.entries, 1);
    assert_eq!(log.len(), 1);

    // Novos registros continuam a cadeia após o reanchor.
    let next = log.append(json!({"tool": "after"})).expect("append after");
    assert_eq!(next.seq, 2);
    let verify = AuditLog::verify(&path).expect("verify appended");
    assert!(verify.valid);
    assert_eq!(verify.entries, 2);
}

#[test]
fn settings_concurrent_saves_are_atomic_and_leave_no_temp_files() {
    use std::sync::{Arc, Barrier};
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("cfg").join("config.json");
    let threads = 8;
    let barrier = Arc::new(Barrier::new(threads));
    let mut handles = Vec::new();
    for index in 0..threads {
        let path = path.clone();
        let barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            for round in 0..8 {
                let mut settings = Settings::defaults();
                settings
                    .set("machines.cpus", json!(1 + ((index + round) % 8)))
                    .expect("cpus");
                barrier.wait();
                settings.save(&path).expect("save concorrente");
            }
        }));
    }
    for handle in handles {
        handle.join().expect("join save");
    }
    let stored: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).expect("read config")).expect("json válido");
    assert!(stored
        .get("machines.cpus")
        .and_then(|v| v.as_u64())
        .is_some());
    let leftovers: Vec<String> = std::fs::read_dir(path.parent().unwrap())
        .expect("read dir")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".tmp."))
        .collect();
    assert!(leftovers.is_empty(), "temporários vazaram: {leftovers:?}");
}
