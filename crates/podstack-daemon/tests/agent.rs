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

    let config = DaemonConfig {
        control_socket: control.clone(),
        agent_socket: Some(agent.clone()),
        engine_socket: paths.podman_socket.to_string_lossy().into_owned(),
        machines_data_dir: Some(dir.path().join("machines")),
    };
    let mut runtime = AgentRuntime::for_paths(paths);
    if let Some(timeout) = approval_timeout {
        runtime = runtime.with_approval_timeout(timeout);
    }
    let daemon = Daemon::new(config).with_agent_runtime(runtime);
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

    // não permite sobrescrever o arquivo de auditoria
    let overwrite = control
        .call(
            "audit.export",
            json!({"format": "json", "path": running.audit_file.to_string_lossy()}),
        )
        .await
        .expect_err("não sobrescrever auditoria");
    assert_err_code(&overwrite, "PODSTACK_INVALID_PARAMS");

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

    // agente lê operações (classe 0) mas cancelar exige aprovação/tempo esgotado
    let mut agent = running.agent_client().await;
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
