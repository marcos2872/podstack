// SPDX-License-Identifier: GPL-3.0-or-later
//! Testes de integração da camada de agente do daemon: token/hello, política,
//! aprovação (allow/deny/timeout/sessão), auditoria hash-chain e operações.

use podstack_core::settings::Settings;
use podstack_core::Paths;
use podstack_daemon::{wait_for_socket, AgentRuntime, Daemon, DaemonConfig};
use podstack_protocol::{codes, RpcClient, RpcError};
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::oneshot;

struct Running {
    _dir: tempfile::TempDir,
    control: PathBuf,
    agent: PathBuf,
    audit_file: PathBuf,
    token_file: PathBuf,
    shutdown: Option<oneshot::Sender<()>>,
    handle: tokio::task::JoinHandle<Result<(), podstack_daemon::DaemonError>>,
}

impl Running {
    async fn stop(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        let _ = self.handle.await;
    }

    async fn control(&self) -> RpcClient {
        RpcClient::connect(&self.control)
            .await
            .expect("connect control")
    }

    async fn agent_client(&self) -> RpcClient {
        let mut client = RpcClient::connect(&self.agent)
            .await
            .expect("connect agent");
        let token = std::fs::read_to_string(&self.token_file)
            .expect("token")
            .trim()
            .to_string();
        client
            .call(
                "agent.hello",
                json!({"token": token, "client": "Claude Code", "version": "2.1.0", "pid": 42}),
            )
            .await
            .expect("hello");
        client
    }
}

async fn start(
    configure: impl FnOnce(&Paths, &mut Settings),
    approval_timeout: Option<Duration>,
) -> Running {
    start_inner(configure, approval_timeout, None, None).await
}

async fn start_inner(
    configure: impl FnOnce(&Paths, &mut Settings),
    approval_timeout: Option<Duration>,
    call_timeout: Option<Duration>,
    extra_services: Option<podstack_daemon::ServiceSet>,
) -> Running {
    let dir = tempfile::tempdir().expect("tempdir");
    let runtime_dir = dir.path().join("runtime");
    let control = runtime_dir.join("control.sock");
    let agent = runtime_dir.join("agent.sock");
    let mut paths = Paths::from_env();
    paths.runtime_dir = runtime_dir.clone();
    paths.control_socket = control.clone();
    paths.agent_socket = agent.clone();
    paths.data_dir = dir.path().join("data");
    paths.config_file = dir.path().join("config.json");
    paths.state_dir = dir.path().join("state");
    paths.audit_dir = paths.state_dir.join("agent");
    paths.token_dir = paths.data_dir.join("agent").join("tokens");
    paths.podman_socket = dir.path().join("podman.sock");

    let token_dir = paths.token_dir.clone();
    std::fs::create_dir_all(&token_dir).expect("token dir");
    std::fs::set_permissions(&token_dir, std::fs::Permissions::from_mode(0o700)).expect("0700");
    let token_file = token_dir.join("claude-code.token");
    std::fs::write(&token_file, "tok_test_secret_123\n").expect("token");
    std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(0o600)).expect("0600");

    let mut settings = Settings::defaults_for(&paths);
    configure(&paths, &mut settings);
    if paths.config_file.exists() || settings != Settings::defaults_for(&paths) {
        settings.save(&paths.config_file).expect("save settings");
    }
    let audit_file = paths.audit_file();

    let mut config = DaemonConfig {
        control_socket: control.clone(),
        agent_socket: Some(agent.clone()),
        engine_socket: paths.podman_socket.to_string_lossy().into_owned(),
        engine_mode: "rootless".to_string(),
        machines_data_dir: Some(dir.path().join("machines")),
    };
    config.apply_settings(&settings);
    let mut runtime = AgentRuntime::for_paths(paths);
    if let Some(timeout) = approval_timeout {
        runtime = runtime.with_approval_timeout(timeout);
    }
    if let Some(timeout) = call_timeout {
        runtime = runtime.with_call_timeout(timeout);
    }
    let daemon = match extra_services {
        Some(services) => Daemon::with_services(config, services).with_agent_runtime(runtime),
        None => Daemon::new(config).with_agent_runtime(runtime),
    };
    let (tx, rx) = oneshot::channel::<()>();
    let handle = tokio::spawn(async move {
        daemon
            .run_until(async move {
                let _ = rx.await;
            })
            .await
    });
    assert!(
        wait_for_socket(&control, Duration::from_secs(3)).await,
        "control.sock não ficou pronto"
    );
    assert!(
        wait_for_socket(&agent, Duration::from_secs(3)).await,
        "agent.sock não ficou pronto"
    );
    Running {
        _dir: dir,
        control,
        agent,
        audit_file,
        token_file,
        shutdown: Some(tx),
        handle,
    }
}

fn assert_err_code(err: &RpcError, expected: &str) {
    assert_eq!(err.error_code(), expected, "erro inesperado: {err:?}");
}

/// Aceita sucesso ou os erros de domínio esperados quando engine/machines/CLI
/// não têm backend real no ambiente hermético (stub ou socket ausente).
fn assert_allowed_result(result: Result<Value, RpcError>, context: &str) {
    const ALLOWED: &[&str] = &[
        "PODSTACK_NOT_IMPLEMENTED",
        "PODSTACK_ENGINE_UNAVAILABLE",
        "PODSTACK_DAEMON_UNAVAILABLE",
    ];
    if let Err(err) = result {
        let code = err.error_code();
        assert!(
            ALLOWED.contains(&code),
            "{context}: erro de domínio inesperado: {err:?}"
        );
    }
}

async fn wait_for_pending(control: &mut RpcClient) -> Value {
    for _ in 0..100 {
        let list = control
            .call("agent.approvals.list", json!({}))
            .await
            .expect("approvals.list");
        if let Some(first) = list["items"].as_array().and_then(|items| items.first()) {
            return first.clone();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("aprovação pendente não apareceu");
}

#[tokio::test]
async fn agent_hello_token_and_socket_isolation() {
    let running = start(|_, _| {}, None).await;

    // agent.sock sem hello → PERMISSION_DENIED
    let mut raw_agent = RpcClient::connect(&running.agent).await.expect("connect");
    let denied = raw_agent
        .call("system.hello", json!({"api": 1}))
        .await
        .expect_err("sem auth deve negar");
    assert_err_code(&denied, "PODSTACK_PERMISSION_DENIED");

    // token inválido → PERMISSION_DENIED
    let bad = raw_agent
        .call(
            "agent.hello",
            json!({"token": "errado", "client": "x", "version": "1", "pid": 1}),
        )
        .await
        .expect_err("token inválido");
    assert_err_code(&bad, "PODSTACK_PERMISSION_DENIED");

    // token válido → hello responde policy/digest
    let hello = raw_agent
        .call(
            "agent.hello",
            json!({"token": "tok_test_secret_123", "client": "Claude Code", "version": "2.1.0", "pid": 42}),
        )
        .await
        .expect("hello ok");
    assert_eq!(hello["clientId"], json!("claude-code"));
    assert_eq!(hello["policy"]["mode"], json!("trusted"));
    assert_eq!(hello["policy"]["trustDestructive"], json!(false));
    assert!(hello["capabilitiesDigest"]
        .as_str()
        .unwrap_or("")
        .starts_with("sha256:"));
    assert_eq!(hello["expiresAt"], Value::Null);

    // leitura permitida chega ao serviço (stub ou engine indisponível no ambiente hermético)
    let list_result = raw_agent
        .call("containers.list", json!({"all": true}))
        .await;
    assert_allowed_result(list_result, "containers.list autenticado");

    // agente não tem acesso a auditoria/aprovações/agent.admin
    let audit_denied = raw_agent
        .call("audit.query", json!({}))
        .await
        .expect_err("audit negado");
    assert_err_code(&audit_denied, "PODSTACK_PERMISSION_DENIED");
    let approve_denied = raw_agent
        .call(
            "agent.approvals.decide",
            json!({"id": "x", "decision": "deny"}),
        )
        .await
        .expect_err("approvals.decide negado");
    assert_err_code(&approve_denied, "PODSTACK_PERMISSION_DENIED");

    // control.sock não tem política de agente
    let mut control = running.control().await;
    let control_hello = control
        .call("system.hello", json!({"api": 1}))
        .await
        .expect("control hello");
    assert_eq!(control_hello["apiVersion"], json!(1));
    let agent_status = control
        .call("agent.status", json!({}))
        .await
        .expect("agent.status");
    assert_eq!(agent_status["policy"]["mode"], json!("trusted"));
    assert_eq!(agent_status["policy"]["trustDestructive"], json!(false));
    let agent_policy = control
        .call("agent.policy.get", json!({}))
        .await
        .expect("agent.policy.get");
    assert_eq!(agent_policy["approvalTimeoutSeconds"], json!(120));
    assert_eq!(agent_policy["auditRetentionDays"], json!(30));
    assert_eq!(agent_policy["execEnabled"], json!(true));
    assert_eq!(agent_policy["filesEnabled"], json!(true));
    let control_list = control.call("containers.list", json!({})).await;
    assert_allowed_result(control_list, "containers.list no control.sock");

    // auditoria registrou o call de leitura e o negado, com redaction
    let audit_path = running.audit_file.clone();
    let log_text = std::fs::read_to_string(&audit_path).expect("audit file");
    assert!(log_text.contains("\"tool\":\"podstack_containers_list\""));
    assert!(log_text.contains("\"tool\":\"agent.hello\""));
    assert!(log_text.contains("\"decision\":\"auto-allow\""));
    assert!(!log_text.contains("tok_test_secret_123"));
    let mode = std::fs::metadata(&audit_path)
        .expect("meta")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);

    let verify = control
        .call("audit.verify", json!({}))
        .await
        .expect("audit.verify");
    assert_eq!(verify["valid"], json!(true));
    drop(raw_agent);
    drop(control);
    running.stop().await;
}

#[tokio::test]
async fn destructive_approval_flow_session_deny_and_redaction() {
    let running = start(|_, _| {}, Some(Duration::from_secs(5))).await;
    let mut control = running.control().await;

    // 1) remove exige aprovação; controle lista e aprova uma vez
    let mut agent = running.agent_client().await;
    let call = tokio::spawn(async move {
        agent
            .call(
                "containers.remove",
                json!({"id": "api", "force": true, "password": "hunter2"}),
            )
            .await
    });
    let pending = wait_for_pending(&mut control).await;
    assert_eq!(pending["capability"], json!("containers.remove"));
    assert_eq!(pending["risk"], json!("destructive"));
    assert_eq!(pending["client"], json!("claude-code"));
    assert_eq!(pending["args"]["password"], json!("[REDACTED]"));
    let approval_id = pending["id"].as_str().unwrap().to_string();
    let decide = control
        .call(
            "agent.approvals.decide",
            json!({"id": approval_id, "decision": "allow-once"}),
        )
        .await
        .expect("decide allow-once");
    assert_eq!(decide["id"], json!(approval_id));
    let result = call.await.expect("join");
    assert_allowed_result(result, "containers.remove após allow-once");

    // 2) sessão: segunda chamada com mesmos args → approval, decide allow-session;
    // terceira chamada igual não pede aprovação
    let mut agent = running.agent_client().await;
    let call2 = {
        let mut agent = running.agent_client().await;
        tokio::spawn(async move {
            agent
                .call("containers.remove", json!({"id": "api", "force": true}))
                .await
        })
    };
    let pending = wait_for_pending(&mut control).await;
    let id2 = pending["id"].as_str().unwrap().to_string();
    control
        .call(
            "agent.approvals.decide",
            json!({"id": id2, "decision": "allow-session"}),
        )
        .await
        .expect("allow-session");
    assert_allowed_result(call2.await.unwrap(), "containers.remove após allow-session");
    let third = agent
        .call("containers.remove", json!({"id": "api", "force": true}))
        .await;
    assert_allowed_result(third, "containers.remove com sessão aprovada");

    // 3) args diferentes → pede de novo; usuário nega → CONSENT_REQUIRED
    let call3 = {
        let mut agent = running.agent_client().await;
        tokio::spawn(async move {
            agent
                .call("containers.remove", json!({"id": "outro", "force": true}))
                .await
        })
    };
    let pending = wait_for_pending(&mut control).await;
    let id3 = pending["id"].as_str().unwrap().to_string();
    control
        .call(
            "agent.approvals.decide",
            json!({"id": id3, "decision": "deny"}),
        )
        .await
        .expect("deny");
    let denied = call3.await.unwrap().expect_err("negado");
    assert_eq!(denied.code, codes::PODSTACK_CONSENT_REQUIRED);

    // 4) decidir id inexistente → NOT_FOUND
    let not_found = control
        .call(
            "agent.approvals.decide",
            json!({"id": "apr_inexistente", "decision": "deny"}),
        )
        .await
        .expect_err("inexistente");
    assert_err_code(&not_found, "PODSTACK_NOT_FOUND");

    // auditoria contém decisões e não vaza a senha
    let audit = std::fs::read_to_string(&running.audit_file).expect("audit");
    assert!(!audit.contains("hunter2"), "senha vazou na auditoria");
    assert!(audit.contains("\"decision\":\"approved-once\""));
    assert!(audit.contains("\"decision\":\"approved-session\""));
    assert!(audit.contains("\"decision\":\"denied-user\""));
    assert!(!audit.contains("hunter2"));
    let query = control
        .call(
            "audit.query",
            json!({"decision": "approved-once", "limit": 10}),
        )
        .await
        .expect("audit.query");
    assert!(query["total"].as_u64().unwrap_or(0) >= 1);
    assert!(!query["items"][0]["approvalId"].as_str().unwrap().is_empty());
    drop(agent);
    running.stop().await;
}

#[tokio::test]
async fn approval_timeout_denies_and_washes_pending() {
    let running = start(|_, _| {}, Some(Duration::from_millis(120))).await;
    let mut control = running.control().await;
    let mut agent = running.agent_client().await;
    let err = agent
        .call("containers.remove", json!({"id": "api"}))
        .await
        .expect_err("timeout deve negar");
    assert_eq!(err.code, codes::PODSTACK_CONSENT_REQUIRED);
    let pending = control
        .call("agent.approvals.list", json!({}))
        .await
        .expect("list");
    assert_eq!(pending["total"], json!(0));
    let audit = std::fs::read_to_string(&running.audit_file).expect("audit");
    assert!(audit.contains("\"decision\":\"timeout\""));
    running.stop().await;
}

#[tokio::test]
async fn policy_matrix_readonly_trusted_class4_and_gates() {
    // read-only nega mutações
    let running = start(
        |_, settings| {
            settings.set("agent.policy", json!("read-only")).unwrap();
        },
        Some(Duration::from_millis(80)),
    )
    .await;
    let mut agent = running.agent_client().await;
    let read = agent.call("containers.list", json!({})).await;
    assert_allowed_result(read, "containers.list em read-only");
    let mutate = agent
        .call("containers.start", json!({"id": "api"}))
        .await
        .expect_err("negado");
    assert_err_code(&mutate, "PODSTACK_PERMISSION_DENIED");
    let destructive = agent
        .call("containers.remove", json!({"id": "api"}))
        .await
        .expect_err("negado");
    assert_err_code(&destructive, "PODSTACK_PERMISSION_DENIED");
    running.stop().await;

    // trustDestructive=true auto-aprova classe 2
    let running = start(
        |_, settings| {
            settings.set("agent.trustDestructive", json!(true)).unwrap();
        },
        Some(Duration::from_millis(80)),
    )
    .await;
    let mut agent = running.agent_client().await;
    let result = agent.call("containers.remove", json!({"id": "api"})).await;
    assert_allowed_result(result, "containers.remove com trustDestructive");
    let audit = std::fs::read_to_string(&running.audit_file).expect("audit");
    assert!(audit.contains("\"decision\":\"auto-allow\""));
    running.stop().await;

    // classe 4/fora do catálogo e allowlist de settings são negadas antes da política
    let running = start(|_, _| {}, Some(Duration::from_millis(80))).await;
    let mut agent = running.agent_client().await;
    for (method, params) in [
        ("setup.apply", json!({"action": "podman"})),
        ("updates.check", json!({})),
        ("helper.BindPorts", json!({"ports": [80]})),
        ("system.report", json!({})),
        (
            "settings.set",
            json!({"key": "agent.policy", "value": "trusted"}),
        ),
        (
            "settings.set",
            json!({"key": "engine.mode", "value": "rootful"}),
        ),
        ("audit.query", json!({})),
    ] {
        let err = agent.call(method, params).await.expect_err("deve negar");
        assert_err_code(&err, "PODSTACK_PERMISSION_DENIED");
    }
    running.stop().await;

    // feature gates: exec/files desligados negam; rootful sem opt-in nega mutação
    let running = start(
        |_, settings| {
            settings.set("agent.exec.enabled", json!(false)).unwrap();
            settings.set("agent.files.enabled", json!(false)).unwrap();
            settings.set("engine.mode", json!("rootful")).unwrap();
        },
        Some(Duration::from_millis(80)),
    )
    .await;
    let mut agent = running.agent_client().await;
    for method in ["machines.exec", "containers.files.list", "containers.start"] {
        let err = agent
            .call(
                method,
                json!({"id": "x", "command": ["id"], "path": "/tmp"}),
            )
            .await
            .expect_err("gate/rootful");
        assert_err_code(&err, "PODSTACK_PERMISSION_DENIED");
    }
    running.stop().await;
}

#[tokio::test]
async fn audit_query_export_verify_tamper_and_operations_rpc() {
    let running = start(|_, _| {}, Some(Duration::from_millis(80))).await;
    let mut control = running.control().await;

    // gera um evento de leitura via agente
    let mut agent = running.agent_client().await;
    let _ = agent
        .call("containers.list", json!({"all": true, "filter": "web"}))
        .await;
    let _ = agent.call("containers.remove", json!({"id": "api"})).await;
    drop(agent);

    // query com filtro e paginação
    let query = control
        .call(
            "audit.query",
            json!({"tool": "podstack_containers_list", "limit": 5, "offset": 0}),
        )
        .await
        .expect("query");
    assert_eq!(query["total"], json!(1));
    assert_eq!(query["items"][0]["decision"], json!("auto-allow"));
    assert_eq!(query["items"][0]["client"]["id"], json!("claude-code"));
    assert_eq!(query["items"][0]["risk"], json!(0));
    assert_eq!(query["items"][0]["args"]["filter"], json!("web"));

    let denied_query = control
        .call("audit.query", json!({"decision": "timeout"}))
        .await
        .expect("query timeout");
    assert_eq!(denied_query["total"], json!(1));

    // export JSON e CSV para arquivos 0600
    let dir = tempfile::tempdir().expect("temp export");
    let json_path = dir.path().join("export.json");
    let exported = control
        .call(
            "audit.export",
            json!({"format": "json", "path": json_path.to_string_lossy()}),
        )
        .await
        .expect("export json");
    assert_eq!(exported["format"], json!("json"));
    assert_eq!(exported["redacted"], json!(true));
    let mode = std::fs::metadata(&json_path)
        .expect("meta")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
    let exported_contents = std::fs::read_to_string(&json_path).expect("read export");
    let parsed: Value = serde_json::from_str(&exported_contents).expect("json export");
    assert!(parsed.as_array().map(|a| !a.is_empty()).unwrap_or(false));

    // Export respeita filtros since/actor/result/tool.
    let filtered_path = dir.path().join("export-filtered.json");
    let filtered = control
        .call(
            "audit.export",
            json!({
                "format": "json",
                "path": filtered_path.to_string_lossy(),
                "actor": "claude-code",
                "result": "PODSTACK_ENGINE_UNAVAILABLE",
                "tool": "podstack_containers_list"
            }),
        )
        .await
        .expect("export filtrado");
    assert_eq!(filtered["entries"], json!(1));
    let filtered_contents = std::fs::read_to_string(&filtered_path).expect("read filtered");
    let filtered_entries: Value = serde_json::from_str(&filtered_contents).expect("filtered json");
    let filtered_entries = filtered_entries.as_array().expect("array");
    assert_eq!(filtered_entries.len(), 1);
    assert_eq!(
        filtered_entries[0]["tool"],
        json!("podstack_containers_list")
    );
    let empty_path = dir.path().join("export-empty.json");
    let empty = control
        .call(
            "audit.export",
            json!({
                "format": "json",
                "path": empty_path.to_string_lossy(),
                "actor": "ninguem"
            }),
        )
        .await
        .expect("export vazio");
    assert_eq!(empty["entries"], json!(0));

    let csv_path = dir.path().join("export.csv");
    control
        .call(
            "audit.export",
            json!({"format": "csv", "path": csv_path.to_string_lossy()}),
        )
        .await
        .expect("export csv");
    let csv = std::fs::read_to_string(&csv_path).expect("read csv");
    assert!(csv.starts_with("ts,seq,client,tool,capability"));
    assert!(csv.contains("podstack_containers_list"));

    // não permite sobrescrever o arquivo de auditoria (direto ou com `..`/symlink)
    let overwrite = control
        .call(
            "audit.export",
            json!({"format": "json", "path": running.audit_file.to_string_lossy()}),
        )
        .await
        .expect_err("não sobrescrever auditoria");
    assert_err_code(&overwrite, "PODSTACK_INVALID_PARAMS");
    let audit_dir = running.audit_file.parent().expect("audit dir");
    let traversal_escape = audit_dir.join("..").join("agent").join("audit.jsonl");
    let traversal = control
        .call(
            "audit.export",
            json!({"format": "json", "path": traversal_escape.to_string_lossy()}),
        )
        .await
        .expect_err("traversal não pode sobrescrever auditoria");
    assert_err_code(&traversal, "PODSTACK_INVALID_PARAMS");
    let alias = audit_dir.join("alias-audit.json");
    let _ = std::fs::remove_file(&alias);
    std::os::unix::fs::symlink(&running.audit_file, &alias).expect("symlink");
    let symlinked = control
        .call(
            "audit.export",
            json!({"format": "json", "path": alias.to_string_lossy()}),
        )
        .await
        .expect_err("symlink não pode sobrescrever auditoria");
    assert_err_code(&symlinked, "PODSTACK_INVALID_PARAMS");

    // Caminho inválido não cria diretórios (traversal/symlink no pai).
    let side = tempfile::tempdir().expect("temp export side");
    let traversal_missing = side
        .path()
        .join("work/missing/../../outside/dir/export.json");
    let err = control
        .call(
            "audit.export",
            json!({"format": "json", "path": traversal_missing.to_string_lossy()}),
        )
        .await
        .expect_err("traversal com diretório inexistente deve falhar");
    assert_err_code(&err, "PODSTACK_INVALID_PARAMS");
    assert!(
        !side.path().join("outside").exists(),
        "diretório criado antes de validar traversal"
    );
    let outside_dir = side.path().join("outside-real");
    std::fs::create_dir_all(&outside_dir).unwrap();
    let link_dir = side.path().join("link-parent");
    std::os::unix::fs::symlink(&outside_dir, &link_dir).unwrap();
    let via_link = link_dir.join("newsub/export.json");
    let err = control
        .call(
            "audit.export",
            json!({"format": "json", "path": via_link.to_string_lossy()}),
        )
        .await
        .expect_err("symlink no pai deve falhar");
    assert_err_code(&err, "PODSTACK_INVALID_PARAMS");
    assert!(
        !outside_dir.join("newsub").exists(),
        "diretório criado através de symlink rejeitado"
    );
    let still_valid = control
        .call("audit.verify", json!({}))
        .await
        .expect("verify after blocked exports");
    assert_eq!(still_valid["valid"], json!(true));

    // verify válido
    let verify = control
        .call("audit.verify", json!({}))
        .await
        .expect("verify");
    assert_eq!(verify["valid"], json!(true));
    assert!(verify["entries"].as_u64().unwrap_or(0) >= 2);

    // adulteração quebra a hash chain
    let original = std::fs::read_to_string(&running.audit_file).expect("audit");
    let tampered = original.replace("podstack_containers_list", "podstack_outra_tool");
    std::fs::write(&running.audit_file, &tampered).expect("tamper");
    let bad = control
        .call("audit.verify", json!({}))
        .await
        .expect("verify bad");
    assert_eq!(bad["valid"], json!(false));
    assert!(bad["firstInvalidLine"].as_u64().unwrap_or(0) >= 1);
    std::fs::write(&running.audit_file, &original).expect("restore");

    // operations service: create/get/list/cancel
    let op = control
        .call(
            "operations.create",
            json!({"capability": "images.pull", "state": "running"}),
        )
        .await
        .expect("operations.create");
    let id = op["id"].as_str().expect("id").to_string();
    assert!(id.starts_with("op_"));
    assert_eq!(op["state"], json!("running"));
    let got = control
        .call("operations.get", json!({"operationId": id}))
        .await
        .expect("operations.get");
    assert_eq!(got["capability"], json!("images.pull"));
    let list = control
        .call("operations.list", json!({}))
        .await
        .expect("operations.list");
    assert!(list["total"].as_u64().unwrap_or(0) >= 1);
    let cancelled = control
        .call("operations.cancel", json!({"operationId": id}))
        .await
        .expect("operations.cancel");
    assert_eq!(cancelled["state"], json!("cancelled"));
    let missing = control
        .call("operations.get", json!({"operationId": "op_nao_existe"}))
        .await
        .expect_err("missing op");
    assert_err_code(&missing, "PODSTACK_NOT_FOUND");

    // agente lê operações (classe 0) mas não cria operações e cancelar exige aprovação
    let mut agent = running.agent_client().await;
    let create_denied = agent
        .call(
            "operations.create",
            json!({"capability": "images.pull", "state": "running"}),
        )
        .await
        .expect_err("agent não pode criar operações");
    assert_err_code(&create_denied, "PODSTACK_PERMISSION_DENIED");
    let op_read = agent
        .call("operations.get", json!({"operationId": id}))
        .await
        .expect("agent operations.get");
    assert_eq!(op_read["state"], json!("cancelled"));
    let cancel_denied = agent
        .call("operations.cancel", json!({"operationId": id}))
        .await
        .expect_err("cancel exige aprovação");
    assert_eq!(cancel_denied.code, codes::PODSTACK_CONSENT_REQUIRED);

    running.stop().await;
}

#[tokio::test]
async fn allowed_local_paths_enforced_on_agent_socket() {
    let dir = tempfile::tempdir().expect("tempdir");
    let allowed = dir.path().join("allowed");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&allowed).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), b"x").unwrap();
    let allowed_value = allowed.to_string_lossy().into_owned();

    // allowlist vazia bloqueia mounts de host
    let empty = start(|_, _| {}, Some(Duration::from_millis(80))).await;
    let mut agent = empty.agent_client().await;
    let denied = agent
        .call(
            "containers.create",
            json!({
                "image": "nginx:alpine",
                "mounts": [{"source": allowed_value, "target": "/data"}]
            }),
        )
        .await
        .expect_err("allowlist vazia deve negar");
    assert_err_code(&denied, "PODSTACK_PERMISSION_DENIED");
    assert!(denied
        .data
        .as_ref()
        .and_then(|d| d.get("remediation"))
        .is_some());
    // aliases do engine também passam pelo guard (mounts[].src, local_path, source)
    for (method, params) in [
        (
            "containers.create",
            json!({
                "image": "nginx:alpine",
                "mounts": [{"src": allowed_value, "target": "/data"}]
            }),
        ),
        (
            "containers.files.download",
            json!({"id": "c", "path": "/x", "local_path": format!("{allowed_value}/out.txt")}),
        ),
        (
            "containers.files.upload",
            json!({"id": "c", "path": "/x", "source": format!("{allowed_value}/in.txt")}),
        ),
    ] {
        let err = agent
            .call(method, params)
            .await
            .expect_err("alias com allowlist vazia deve negar");
        assert_err_code(&err, "PODSTACK_PERMISSION_DENIED");
    }
    empty.stop().await;

    // raiz permitida: dentro passa do guard; fora/.. /symlink escapando negam
    let allowed_for_cfg = allowed_value.clone();
    let running = start(
        move |_, settings| {
            settings
                .set("agent.allowedLocalPaths", json!([allowed_for_cfg]))
                .unwrap();
        },
        Some(Duration::from_millis(80)),
    )
    .await;
    let mut agent = running.agent_client().await;
    let inside = agent
        .call(
            "containers.create",
            json!({
                "image": "nginx:alpine",
                "mounts": [{"source": allowed_value, "target": "/data"}]
            }),
        )
        .await;
    if let Err(err) = inside {
        assert_ne!(
            err.error_code(),
            "PODSTACK_PERMISSION_DENIED",
            "caminho permitido não deveria ser negado: {err:?}"
        );
    }
    let outside_value = outside.to_string_lossy().into_owned();
    let denied_outside = agent
        .call(
            "containers.create",
            json!({
                "image": "nginx:alpine",
                "mounts": [{"source": outside_value, "target": "/data"}]
            }),
        )
        .await
        .expect_err("fora da raiz");
    assert_err_code(&denied_outside, "PODSTACK_PERMISSION_DENIED");

    let traversal = format!("{allowed_value}/../outside");
    let denied_traversal = agent
        .call(
            "containers.create",
            json!({
                "image": "nginx:alpine",
                "mounts": [{"source": traversal, "target": "/data"}]
            }),
        )
        .await
        .expect_err("traversal");
    assert_err_code(&denied_traversal, "PODSTACK_PERMISSION_DENIED");

    let link = allowed.join("escape");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let denied_symlink = agent
        .call(
            "containers.create",
            json!({
                "image": "nginx:alpine",
                "mounts": [{"source": link.to_string_lossy(), "target": "/data"}]
            }),
        )
        .await
        .expect_err("symlink escape");
    assert_err_code(&denied_symlink, "PODSTACK_PERMISSION_DENIED");

    // aliases com raiz preenchida também são validados
    for (method, params) in [
        (
            "containers.create",
            json!({
                "image": "nginx:alpine",
                "mounts": [{"src": outside_value, "target": "/data"}]
            }),
        ),
        (
            "containers.files.download",
            json!({"id": "c", "path": "/x", "local_path": outside.join("out.txt")}),
        ),
        (
            "containers.files.upload",
            json!({"id": "c", "path": "/x", "source": outside.join("secret.txt")}),
        ),
    ] {
        let err = agent
            .call(method, params)
            .await
            .expect_err("alias fora da raiz deve negar");
        assert_err_code(&err, "PODSTACK_PERMISSION_DENIED");
    }
    running.stop().await;
}

#[test]
fn validate_local_paths_covers_file_compose_build_and_machine_fields() {
    use podstack_core::path_guard::allowed_roots;
    use podstack_daemon::agent::validate_local_paths;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let file = root.join("file.txt");
    std::fs::write(&file, b"data").unwrap();
    let root_str = root.to_string_lossy().into_owned();

    let mut settings = Settings::defaults();
    assert!(allowed_roots(&settings).is_empty());
    // empty allowlist denies host path fields, but non-host methods pass
    assert!(validate_local_paths(&settings, "containers.list", &json!({})).is_ok());
    for (method, params) in [
        (
            "containers.files.download",
            json!({"id": "c", "path": "/x", "destination": file}),
        ),
        (
            "containers.files.upload",
            json!({"id": "c", "path": "/x", "sourcePath": file}),
        ),
        (
            "containers.files.upload",
            json!({"id": "c", "path": "/x", "source_path": file}),
        ),
        (
            "containers.files.upload",
            json!({"id": "c", "path": "/x", "source": file}),
        ),
        (
            "containers.files.download",
            json!({"id": "c", "path": "/x", "localPath": file}),
        ),
        (
            "containers.files.download",
            json!({"id": "c", "path": "/x", "local_path": file}),
        ),
        (
            "containers.create",
            json!({"image": "nginx:alpine", "mounts": [{"src": root}]}),
        ),
        (
            "containers.create",
            json!({"image": "nginx:alpine", "mounts": [{"source": root}]}),
        ),
        ("compose.up", json!({"projectPath": root})),
        ("builds.start", json!({"contextPath": root, "tag": "x"})),
        (
            "machines.create",
            json!({"name": "m", "distro": "ubuntu", "userDataPath": file}),
        ),
        (
            "machines.export",
            json!({"id": "m", "path": root.join("out.tar.zst")}),
        ),
        ("machines.import", json!({"path": root.join("in.tar.zst")})),
    ] {
        let err = validate_local_paths(&settings, method, &params).unwrap_err();
        assert_eq!(err.error_code(), "PODSTACK_PERMISSION_DENIED", "{method}");
    }

    settings
        .set("agent.allowedLocalPaths", json!([root_str.clone()]))
        .unwrap();
    let roots = allowed_roots(&settings);
    assert_eq!(roots.len(), 1);
    for (method, params) in [
        (
            "containers.files.download",
            json!({"id": "c", "path": "/x", "destination": root.join("out.txt")}),
        ),
        (
            "containers.files.upload",
            json!({"id": "c", "path": "/x", "sourcePath": file}),
        ),
        ("compose.up", json!({"projectPath": root})),
        ("builds.start", json!({"contextPath": root, "tag": "x"})),
        (
            "machines.create",
            json!({"name": "m", "distro": "ubuntu", "userDataPath": file}),
        ),
        (
            "containers.create",
            json!({"image": "nginx:alpine", "mounts": [{"src": root}]}),
        ),
        (
            "containers.files.download",
            json!({"id": "c", "path": "/x", "local_path": root.join("out.txt")}),
        ),
        (
            "containers.files.upload",
            json!({"id": "c", "path": "/x", "source": file}),
        ),
    ] {
        assert!(
            validate_local_paths(&settings, method, &params).is_ok(),
            "{method} deveria passar"
        );
    }
    // write destination symlink rejected
    let outside_file = outside.join("victim");
    std::fs::write(&outside_file, b"old").unwrap();
    let symlink_dest = root.join("dest.txt");
    std::os::unix::fs::symlink(&outside_file, &symlink_dest).unwrap();
    let err = validate_local_paths(
        &settings,
        "containers.files.download",
        &json!({"id": "c", "path": "/x", "destination": symlink_dest}),
    )
    .unwrap_err();
    assert_eq!(err.error_code(), "PODSTACK_PERMISSION_DENIED");
    // dockerfile traversal rejected
    let err = validate_local_paths(
        &settings,
        "builds.start",
        &json!({"contextPath": root, "dockerfile": "../Dockerfile", "tag": "x"}),
    )
    .unwrap_err();
    assert_eq!(err.error_code(), "PODSTACK_INVALID_PARAMS");

    // compose.up: file relativo resolve contra projectPath dentro da raiz.
    let project = root.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("compose.override.yaml"), b"services: {}\n").unwrap();
    validate_local_paths(
        &settings,
        "compose.up",
        &json!({"projectPath": project, "file": "compose.override.yaml"}),
    )
    .expect("file relativo dentro do projeto permitido");
    // escape por '..' é rejeitado
    let err = validate_local_paths(
        &settings,
        "compose.up",
        &json!({"projectPath": project, "file": "../outside.yaml"}),
    )
    .unwrap_err();
    assert_eq!(err.error_code(), "PODSTACK_PERMISSION_DENIED");
    // file relativo sem projectPath: erro claro de params
    let err = validate_local_paths(
        &settings,
        "compose.up",
        &json!({"file": "compose.override.yaml"}),
    )
    .unwrap_err();
    assert_eq!(err.error_code(), "PODSTACK_INVALID_PARAMS");
}

#[tokio::test]
async fn connections_list_revoke_and_revoke_all_are_real() {
    let running = start(|_, _| {}, None).await;
    let mut agent = running.agent_client().await;
    let _ = agent.call("containers.list", json!({"all": true})).await;
    let mut control = running.control().await;

    let listed = control
        .call("agent.connections.list", json!({}))
        .await
        .expect("connections.list");
    assert_eq!(listed["total"], json!(1));
    let item = &listed["items"][0];
    assert_eq!(item["id"], json!("claude-code"));
    assert_eq!(item["client"], json!("Claude Code"));
    assert_eq!(item["scope"], json!("trusted"));
    assert_eq!(item["tokenPresent"], json!(true));
    assert!(item["callsAllowed"].as_u64().unwrap_or(0) >= 1);
    assert_eq!(item["session"].as_str().unwrap().len(), 8);

    // id inválido/escape é rejeitado.
    let invalid = control
        .call("agent.connections.revoke", json!({"id": "../claude-code"}))
        .await
        .expect_err("id inválido");
    assert_eq!(invalid.error_code(), "PODSTACK_INVALID_PARAMS");

    let revoked = control
        .call("agent.connections.revoke", json!({"id": "claude-code"}))
        .await
        .expect("revoke");
    assert_eq!(revoked["revoked"], json!(true));
    assert!(
        !running.token_file.exists(),
        "token deveria ter sido removido"
    );

    // Sessão já autenticada na mesma conexão deixa de funcionar imediatamente.
    let session_denied = agent
        .call("containers.list", json!({"all": true}))
        .await
        .expect_err("sessão ativa revogada deve negar");
    assert_err_code(&session_denied, "PODSTACK_PERMISSION_DENIED");

    // Token revogado não autentica mais.
    let mut raw = podstack_protocol::RpcClient::connect(&running.agent)
        .await
        .expect("connect agent");
    let denied = raw
        .call(
            "agent.hello",
            json!({"token": "tok_test_secret_123", "client": "Claude Code"}),
        )
        .await
        .expect_err("token revogado");
    assert_eq!(denied.error_code(), "PODSTACK_PERMISSION_DENIED");

    // revokeAll remove todos os tokens restantes.
    let extra = running.token_file.parent().unwrap().join("codex.token");
    std::fs::write(&extra, "tok_codex\n").expect("token extra");
    let all = control
        .call("agent.connections.revokeAll", json!({}))
        .await
        .expect("revokeAll");
    assert_eq!(all["revoked"], json!(1));
    assert_eq!(all["clients"], json!(["codex"]));
    assert!(!extra.exists());
    let empty = control
        .call("agent.connections.list", json!({}))
        .await
        .expect("list vazia");
    assert_eq!(empty["total"], json!(0));
}

#[tokio::test]
async fn revoke_denies_pending_approval_and_invalidates_session() {
    let running = start(
        |_, settings| {
            settings.set("agent.policy", json!("ask")).unwrap();
        },
        Some(Duration::from_secs(5)),
    )
    .await;
    let mut control = running.control().await;
    let agent = running.agent_client().await;
    let pending_task = tokio::spawn(async move {
        let mut agent = agent;
        agent.call("containers.remove", json!({"id": "api"})).await
    });
    let pending = wait_for_pending(&mut control).await;
    assert_eq!(pending["capability"], json!("containers.remove"));
    let revoked = control
        .call("agent.connections.revoke", json!({"id": "claude-code"}))
        .await
        .expect("revoke");
    assert_eq!(revoked["approvalsDenied"], json!(1));
    let err = pending_task
        .await
        .expect("join pending")
        .expect_err("aprovação revogada deve negar");
    assert_eq!(err.error_code(), "PODSTACK_CONSENT_REQUIRED");
    let list = control
        .call("agent.approvals.list", json!({}))
        .await
        .expect("approvals.list");
    assert_eq!(list["total"], json!(0));
    running.stop().await;
}

#[tokio::test]
async fn audit_query_filters_client_alias_and_result() {
    let running = start(|_, _| {}, None).await;
    let mut agent = running.agent_client().await;
    let _ = agent.call("containers.list", json!({"all": true})).await;
    // Método admin negado gera decisão denied-policy.
    let denied = agent
        .call("agent.approvals.list", json!({}))
        .await
        .expect_err("negado");
    assert_eq!(denied.error_code(), "PODSTACK_PERMISSION_DENIED");
    let mut control = running.control().await;

    let by_id = control
        .call("audit.query", json!({"client": "claude-code"}))
        .await
        .expect("by id");
    assert_eq!(by_id["total"], json!(3));
    let by_actor_name = control
        .call("audit.query", json!({"actor": "Claude Code"}))
        .await
        .expect("by actor name");
    assert_eq!(by_actor_name["total"], json!(3));
    let by_result_ok = control
        .call("audit.query", json!({"result": "ok"}))
        .await
        .expect("by result ok");
    assert_eq!(by_result_ok["total"], json!(1)); // hello
    let by_result_denied = control
        .call("audit.query", json!({"result": "denied-policy"}))
        .await
        .expect("by result denied");
    assert_eq!(by_result_denied["total"], json!(1));
    let by_result_code = control
        .call(
            "audit.query",
            json!({"result": "PODSTACK_PERMISSION_DENIED"}),
        )
        .await
        .expect("by result code");
    assert_eq!(by_result_code["total"], json!(1));
}

#[tokio::test]
async fn agent_rate_limit_is_enforced_per_client() {
    let running = start(
        |_, settings| {
            settings
                .set("agent.rateLimitPerMinute", json!(10))
                .expect("rate limit");
        },
        None,
    )
    .await;
    let mut agent = running.agent_client().await;
    for idx in 0..10 {
        agent
            .call("agent.policy.get", json!({}))
            .await
            .unwrap_or_else(|err| panic!("chamada {idx} deveria passar: {err:?}"));
    }
    let limited = agent
        .call("agent.policy.get", json!({}))
        .await
        .expect_err("11ª chamada limitada");
    assert_eq!(limited.error_code(), "PODSTACK_PERMISSION_DENIED");
    let data = limited.data.expect("data");
    assert_eq!(data["code"], json!("PODSTACK_RATE_LIMITED"));
    assert_eq!(data["retryable"], json!(true));
    assert!(data["retryAfterMs"].as_u64().is_some());
}

struct SlowService;

impl podstack_protocol::RpcService for SlowService {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        _params: Value,
        _ctx: &'a podstack_protocol::CallContext,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Option<Result<Value, RpcError>>> + Send + 'a>,
    > {
        Box::pin(async move {
            if method == "containers.list" {
                tokio::time::sleep(Duration::from_millis(500)).await;
                return Some(Ok(json!({"items": [], "total": 0})));
            }
            None
        })
    }

    fn methods(&self) -> &'static [&'static str] {
        &["containers.list"]
    }
}

#[tokio::test]
async fn agent_call_timeout_returns_stable_timeout_error() {
    let mut services = podstack_daemon::ServiceSet::new();
    services.register(std::sync::Arc::new(SlowService));
    let running = start_inner(
        |_, _| {},
        None,
        Some(Duration::from_millis(60)),
        Some(services),
    )
    .await;
    let mut agent = running.agent_client().await;
    let err = agent
        .call("containers.list", json!({"all": true}))
        .await
        .expect_err("timeout");
    assert_eq!(err.error_code(), "PODSTACK_TIMEOUT");
    let data = err.data.expect("data");
    assert_eq!(data["retryable"], json!(true));
}

struct LongOperationService;

impl podstack_protocol::RpcService for LongOperationService {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        _params: Value,
        _ctx: &'a podstack_protocol::CallContext,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Option<Result<Value, RpcError>>> + Send + 'a>,
    > {
        Box::pin(async move {
            if method == "images.pull" {
                tokio::time::sleep(Duration::from_millis(220)).await;
                return Some(Ok(json!({"reference": "nginx:latest", "status": "done"})));
            }
            None
        })
    }

    fn methods(&self) -> &'static [&'static str] {
        &["images.pull"]
    }
}

#[tokio::test]
async fn agent_short_call_timeout_does_not_cancel_long_operation() {
    let mut services = podstack_daemon::ServiceSet::new();
    services.register(std::sync::Arc::new(LongOperationService));
    let running = start_inner(
        |_, _| {},
        None,
        Some(Duration::from_millis(60)),
        Some(services),
    )
    .await;
    let mut agent = running.agent_client().await;
    let value = agent
        .call("images.pull", json!({"reference": "nginx:latest"}))
        .await
        .expect("operação longa não deve ser cancelada pelo callTimeout curto");
    assert_eq!(value["status"], json!("done"));
}

#[tokio::test]
async fn system_status_reflects_configured_engine_and_policy() {
    let running = start(
        |_, settings| {
            settings
                .set("engine.socket", json!("/run/podman/podman.sock"))
                .expect("socket");
            settings.set("engine.mode", json!("rootful")).expect("mode");
            settings
                .set("agent.policy", json!("read-only"))
                .expect("policy");
            settings
                .set("agent.exec.enabled", json!(false))
                .expect("exec");
            settings
                .set("agent.files.enabled", json!(false))
                .expect("files");
        },
        None,
    )
    .await;
    let mut control = running.control().await;
    let status = control
        .call("system.status", json!({}))
        .await
        .expect("status");
    assert_eq!(status["engine"]["mode"], json!("rootful"));
    assert_eq!(status["engine"]["socket"], json!("/run/podman/podman.sock"));
    assert_eq!(status["engine"]["reachable"], json!(false));
    assert_eq!(status["agent"]["policy"], json!("read-only"));
    assert_eq!(status["agent"]["execEnabled"], json!(false));
    assert_eq!(status["agent"]["filesEnabled"], json!(false));

    let hello = control
        .call("system.hello", json!({"api": 1}))
        .await
        .expect("hello");
    assert_eq!(hello["podman"]["mode"], json!("rootful"));
    assert_eq!(hello["podman"]["socket"], json!("/run/podman/podman.sock"));
}

#[tokio::test]
async fn agent_socket_denies_connections_admin_methods() {
    let running = start(|_, _| {}, None).await;
    let mut agent = running.agent_client().await;
    let denied = agent
        .call("agent.connections.list", json!({}))
        .await
        .expect_err("negado");
    assert_eq!(denied.error_code(), "PODSTACK_PERMISSION_DENIED");
}

#[tokio::test]
async fn agent_policy_uses_active_engine_mode_until_restart() {
    // Daemon inicia rootless; mudar settings em runtime não muda a política.
    let running = start(|_, _| {}, Some(Duration::from_millis(80))).await;
    let mut control = running.control().await;
    let set = control
        .call(
            "settings.set",
            json!({"key": "engine.mode", "value": "rootful"}),
        )
        .await
        .expect("settings.set engine.mode");
    assert_eq!(set["restartRequired"], json!(true));
    let mut agent = running.agent_client().await;
    let result = agent.call("containers.start", json!({"id": "api"})).await;
    assert_allowed_result(
        result,
        "containers.start deve seguir política rootless até restart",
    );
    running.stop().await;

    // Daemon inicia rootful; voltar settings para rootless não libera mutações.
    let running = start(
        |_, settings| {
            settings.set("engine.mode", json!("rootful")).unwrap();
        },
        Some(Duration::from_millis(80)),
    )
    .await;
    let mut control = running.control().await;
    control
        .call(
            "settings.set",
            json!({"key": "engine.mode", "value": "rootless"}),
        )
        .await
        .expect("settings.set rootless");
    let mut agent = running.agent_client().await;
    let denied = agent
        .call("containers.start", json!({"id": "api"}))
        .await
        .expect_err("rootful ativo continua negando mutações");
    assert_err_code(&denied, "PODSTACK_PERMISSION_DENIED");
    running.stop().await;
}

#[tokio::test]
async fn audit_query_cache_tracks_append_and_invalidates_on_rotation() {
    let running = start(|_, _| {}, Some(Duration::from_millis(80))).await;
    let mut control = running.control().await;
    let entry = |tool: &str| {
        format!(
            "{{\"ts\":\"2026-01-01T00:00:00.000Z\",\"tool\":\"{tool}\",\"decision\":\"auto-allow\",\"risk\":0,\"result\":{{\"status\":\"ok\"}}}}\n"
        )
    };
    std::fs::create_dir_all(running.audit_file.parent().unwrap()).unwrap();
    std::fs::write(&running.audit_file, entry("t1")).unwrap();
    let first = control
        .call("audit.query", json!({"tool": "t1"}))
        .await
        .expect("query inicial");
    assert_eq!(first["total"], json!(1));

    // Append incrementa apenas o final do arquivo.
    {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&running.audit_file)
            .unwrap();
        file.write_all(entry("t2").as_bytes()).unwrap();
    }
    let appended = control
        .call("audit.query", json!({}))
        .await
        .expect("query após append");
    assert_eq!(appended["total"], json!(2));
    let only_t2 = control
        .call("audit.query", json!({"tool": "t2"}))
        .await
        .expect("query t2");
    assert_eq!(only_t2["total"], json!(1));

    // Rotação (novo inode) ou truncate invalida o cache.
    let rotated = running.audit_file.with_extension("jsonl.new");
    std::fs::write(&rotated, entry("t3")).unwrap();
    std::fs::rename(&rotated, &running.audit_file).unwrap();
    let after_rotation = control
        .call("audit.query", json!({}))
        .await
        .expect("query após rotação");
    assert_eq!(after_rotation["total"], json!(1));
    assert_eq!(after_rotation["items"][0]["tool"], json!("t3"));

    // Truncate para zero invalida o offset do cache.
    std::fs::write(&running.audit_file, b"").unwrap();
    let after_truncate = control
        .call("audit.query", json!({}))
        .await
        .expect("query após truncate");
    assert_eq!(after_truncate["total"], json!(0));
    std::fs::write(&running.audit_file, entry("t4")).unwrap();
    let after_rewrite = control
        .call("audit.query", json!({}))
        .await
        .expect("query após reescrita");
    assert_eq!(after_rewrite["total"], json!(1));
    assert_eq!(after_rewrite["items"][0]["tool"], json!("t4"));

    // Truncate + regrow no mesmo inode para tamanho maior que o offset em cache.
    let old = entry("t4");
    let grown = format!("{}{}{}", entry("g1"), entry("g2"), entry("g3"));
    assert!(grown.len() > old.len());
    std::fs::write(&running.audit_file, grown).unwrap();
    let after_regrow = control
        .call("audit.query", json!({}))
        .await
        .expect("query após truncate+regrow maior");
    assert_eq!(after_regrow["total"], json!(3));
    let tools: Vec<&str> = after_regrow["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["tool"].as_str())
        .collect();
    assert_eq!(tools, vec!["g1", "g2", "g3"]);
    running.stop().await;
}

#[tokio::test]
async fn audit_query_and_export_stream_full_history_while_cache_stays_bounded() {
    let running = start(|_, _| {}, None).await;
    let mut control = running.control().await;
    let entry = |tool: &str| {
        format!(
            "{{\"ts\":\"2026-01-01T00:00:00.000Z\",\"client\":{{\"id\":\"claude-code\",\"name\":\"Claude Code\"}},\"tool\":\"{tool}\",\"decision\":\"auto-allow\",\"risk\":0,\"result\":{{\"status\":\"ok\"}}}}\n"
        )
    };
    std::fs::create_dir_all(running.audit_file.parent().unwrap()).unwrap();
    std::fs::write(&running.audit_file, entry("init")).unwrap();
    for index in 0..150 {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&running.audit_file)
            .unwrap();
        file.write_all(entry(&format!("a{index}")).as_bytes())
            .unwrap();
        let query = control
            .call("audit.query", json!({"limit": 1}))
            .await
            .expect("query após append");
        assert_eq!(query["total"], json!(index + 2));
    }

    // Histórico maior que o cap: query/export leem o arquivo completo e não
    // descartam os registros mais antigos.
    let cap = podstack_daemon::agent::MAX_AUDIT_CACHE_ENTRIES;
    let mut huge = String::new();
    for index in 0..=cap {
        huge.push_str(&entry(&format!("h{index}")));
    }
    std::fs::write(&running.audit_file, huge).unwrap();
    let full = control
        .call("audit.query", json!({}))
        .await
        .expect("query histórico completo");
    assert_eq!(full["total"], json!(cap + 1));
    assert_eq!(full["items"][0]["tool"], json!("h0"));
    assert_eq!(full["nextOffset"], json!(100));

    let export_dir = tempfile::tempdir().expect("temp export");
    let export_path = export_dir.path().join("export.json");
    let exported = control
        .call(
            "audit.export",
            json!({"format": "json", "path": export_path.to_string_lossy()}),
        )
        .await
        .expect("export histórico completo");
    assert_eq!(exported["entries"], json!(cap + 1));
    let contents = std::fs::read_to_string(&export_path).expect("ler export");
    let parsed: Value = serde_json::from_str(&contents).expect("json export");
    let items = parsed.as_array().expect("array");
    assert_eq!(items.len(), cap + 1);
    assert_eq!(items[0]["tool"], json!("h0"));

    // O cache em memória continua limitado ao cap (agregação de conexões).
    let connections = control
        .call("agent.connections.list", json!({}))
        .await
        .expect("connections");
    let calls = connections["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == json!("claude-code"))
        .expect("conexão claude-code")["callsAllowed"]
        .as_u64()
        .unwrap();
    assert_eq!(calls, cap as u64);

    // Append no limite continua aparecendo no query completo, mas o cache
    // permanece limitado às entradas mais recentes.
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&running.audit_file)
        .unwrap();
    file.write_all(entry("h_new").as_bytes()).unwrap();
    let after_append = control
        .call("audit.query", json!({}))
        .await
        .expect("query histórico após append");
    assert_eq!(after_append["total"], json!(cap + 2));
    assert_eq!(after_append["items"][0]["tool"], json!("h0"));
    running.stop().await;
}

#[tokio::test]
async fn audit_export_csv_mode_and_malformed_partial_lines() {
    let running = start(|_, _| {}, None).await;
    let mut control = running.control().await;
    let entries = concat!(
        "{\"ts\":\"2026-01-01T00:00:00.000Z\",\"seq\":1,\"client\":{\"id\":\"claude-code\",\"name\":\"Claude Code\"},\"tool\":\"podstack_containers_list\",\"capability\":\"containers.list\",\"risk\":0,\"decision\":\"auto-allow\",\"target\":\"web\",\"args\":{\"filter\":\"a,b\"},\"result\":{\"status\":\"ok\"},\"durationMs\":12,\"traceId\":\"t1\"}\n",
        "{linha-invalida\n",
        "{\"ts\":\"2026-01-01T00:00:01.000Z\",\"seq\":2,\"client\":{\"id\":\"codex\"},\"tool\":\"podstack_images_pull\",\"capability\":\"images.pull\",\"risk\":1,\"decision\":\"auto-allow\",\"result\":{\"status\":\"ok\"},\"durationMs\":34}\n",
        "{\"ts\":\"2026-01-01T00:00:02.000Z\",\"seq\":3,\"tool\":\"parcial"
    );
    std::fs::create_dir_all(running.audit_file.parent().unwrap()).unwrap();
    std::fs::write(&running.audit_file, entries).unwrap();

    let query = control
        .call("audit.query", json!({}))
        .await
        .expect("query ignora linhas inválidas/parciais");
    assert_eq!(query["total"], json!(2), "query={query}");
    assert_eq!(query["items"][0]["tool"], json!("podstack_containers_list"));
    assert_eq!(query["items"][1]["tool"], json!("podstack_images_pull"));

    let dir = tempfile::tempdir().expect("temp export");
    let csv_path = dir.path().join("audit.csv");
    let exported = control
        .call(
            "audit.export",
            json!({"format": "csv", "path": csv_path.to_string_lossy()}),
        )
        .await
        .expect("export csv");
    assert_eq!(exported["format"], json!("csv"));
    assert_eq!(exported["entries"], json!(2));
    let mode = std::fs::metadata(&csv_path)
        .expect("meta csv")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "export CSV deve ser 0600");

    let csv = std::fs::read_to_string(&csv_path).expect("ler csv");
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(
        lines[0],
        "ts,seq,client,tool,capability,risk,decision,target,args,result,durationMs,traceId"
    );
    assert_eq!(lines.len(), 3, "header + 2 linhas: {csv}");
    assert!(lines[1].contains("claude-code"));
    assert!(lines[1].contains("podstack_containers_list"));
    assert!(lines[1].contains("\"web\""), "csv={csv}");
    assert!(
        lines[1].contains("a,b") && lines[1].contains("\"\"filter\"\""),
        "csv={csv}"
    );
    assert!(lines[2].contains("codex"));
    assert!(lines[2].contains("podstack_images_pull"));

    // Export JSON também ignora malformadas/parciais.
    let json_path = dir.path().join("audit.json");
    let exported_json = control
        .call(
            "audit.export",
            json!({"format": "json", "path": json_path.to_string_lossy()}),
        )
        .await
        .expect("export json");
    assert_eq!(exported_json["entries"], json!(2));
    let mode = std::fs::metadata(&json_path)
        .expect("meta json")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "export JSON deve ser 0600");
    running.stop().await;
}

struct BigFrameService;

impl podstack_protocol::RpcService for BigFrameService {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        _params: Value,
        _ctx: &'a podstack_protocol::CallContext,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Option<Result<Value, podstack_protocol::RpcError>>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            match method {
                "system.df" => Some(Ok(json!({
                    "blob": "ç".repeat(podstack_protocol::MAX_FRAME_BYTES / 2 + 1024),
                }))),
                "system.status" => Some(Ok(json!({"state": "ok"}))),
                _ => None,
            }
        })
    }

    fn methods(&self) -> &'static [&'static str] {
        &["system.df", "system.status"]
    }
}

#[tokio::test]
async fn oversized_utf8_response_returns_compact_error_without_dropping_connection() {
    let mut services = podstack_daemon::ServiceSet::new();
    services.register(std::sync::Arc::new(BigFrameService));
    let running = start_inner(
        |_, _| {},
        Some(Duration::from_millis(80)),
        None,
        Some(services),
    )
    .await;
    let mut control = running.control().await;
    let err = control
        .call("system.df", json!({}))
        .await
        .expect_err("frame gigante deve falhar de forma compacta");
    assert_eq!(
        err.data
            .as_ref()
            .and_then(|data| data.get("code"))
            .and_then(Value::as_str),
        Some("PODSTACK_RESPONSE_TOO_LARGE")
    );
    let ok = control
        .call("system.status", json!({}))
        .await
        .expect("conexão preservada");
    assert_eq!(ok["state"], json!("ok"));
    running.stop().await;
}
