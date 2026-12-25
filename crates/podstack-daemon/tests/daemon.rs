// SPDX-License-Identifier: GPL-3.0-or-later
//! Testes de integração do daemon: sockets Unix temporários, sem Podman/QEMU.

use podstack_core::Paths;
use podstack_daemon::{wait_for_socket, AgentRuntime, Daemon, DaemonConfig};
use podstack_protocol::{codes, RpcClient};
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::oneshot;

struct RunningDaemon {
    _dir: tempfile::TempDir,
    control: PathBuf,
    agent: PathBuf,
    config_file: PathBuf,
    shutdown: Option<oneshot::Sender<()>>,
    handle: tokio::task::JoinHandle<Result<(), podstack_daemon::DaemonError>>,
}

impl RunningDaemon {
    async fn start(with_agent: bool) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let runtime = dir.path().join("runtime").join("podstack");
        let control = runtime.join("control.sock");
        let agent = runtime.join("agent.sock");
        // arquivo obsoleto no caminho do socket deve ser removido no bind
        std::fs::create_dir_all(&runtime).expect("mkdir");
        std::fs::write(&control, b"stale").expect("stale");
        let config = DaemonConfig {
            control_socket: control.clone(),
            agent_socket: with_agent.then(|| agent.clone()),
            engine_socket: dir
                .path()
                .join("podman.sock")
                .to_string_lossy()
                .into_owned(),
            engine_mode: "rootless".to_string(),
            machines_data_dir: Some(dir.path().join("machines")),
        };
        let mut paths = Paths::from_env();
        paths.runtime_dir = runtime.clone();
        paths.control_socket = control.clone();
        paths.agent_socket = agent.clone();
        paths.data_dir = dir.path().join("data");
        paths.config_file = dir.path().join("config.json");
        let config_file = paths.config_file.clone();
        paths.state_dir = dir.path().join("state");
        paths.audit_dir = dir.path().join("state").join("agent");
        paths.token_dir = dir.path().join("data").join("agent").join("tokens");
        paths.podman_socket = dir.path().join("podman.sock");
        let daemon = Daemon::new(config).with_agent_runtime(AgentRuntime::for_paths(paths));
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
        if with_agent {
            assert!(
                wait_for_socket(&agent, Duration::from_secs(3)).await,
                "agent.sock não ficou pronto"
            );
        }
        Self {
            _dir: dir,
            control,
            agent,
            config_file,
            shutdown: Some(tx),
            handle,
        }
    }

    async fn stop(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        let _ = self.handle.await;
    }
}

#[tokio::test]
async fn control_socket_serves_system_and_stub_errors() {
    let running = RunningDaemon::start(true).await;

    // permissões: dir 0700, socket 0600
    let dir_mode = std::fs::metadata(running.control.parent().expect("parent"))
        .expect("metadata dir")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(dir_mode, 0o700);
    let sock_mode = std::fs::metadata(&running.control)
        .expect("metadata sock")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(sock_mode, 0o600);

    let mut client = RpcClient::connect(&running.control).await.expect("connect");
    let hello = client
        .call(
            "system.hello",
            json!({"client": "teste", "version": "0.1.8", "api": 1}),
        )
        .await
        .expect("hello");
    assert_eq!(hello["apiVersion"], json!(1));
    assert_eq!(hello["daemonVersion"], json!("0.1.8"));
    assert_eq!(hello["podman"]["mode"], json!("rootless"));

    let mismatch = client
        .call("system.hello", json!({"api": 2}))
        .await
        .expect_err("api mismatch");
    assert_eq!(mismatch.code, codes::PODSTACK_API_MISMATCH);

    let status = client
        .call("system.status", json!({}))
        .await
        .expect("status");
    assert_eq!(status["state"], json!("ok"));
    assert_eq!(status["engine"]["reachable"], json!(false));
    assert!(status["engine"]["version"].is_null());
    assert!(status["engine"]["note"].as_str().is_some());

    let caps = client
        .call("system.capabilities", json!({}))
        .await
        .expect("capabilities");
    let methods: Vec<&str> = caps["methods"]
        .as_array()
        .expect("methods array")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(methods.contains(&"system.hello"));
    assert!(methods.contains(&"containers.list"));
    assert!(methods.contains(&"machines.list"));

    // Backend ausente no ambiente hermético: aceita sucesso ou erro de domínio
    // estável do engine/machines (stub ou socket indisponível).
    let containers = client.call("containers.list", json!({})).await;
    if let Err(err) = &containers {
        assert!(
            matches!(
                err.error_code(),
                "PODSTACK_NOT_IMPLEMENTED"
                    | "PODSTACK_ENGINE_UNAVAILABLE"
                    | "PODSTACK_DAEMON_UNAVAILABLE"
            ),
            "erro inesperado de containers.list: {err:?}"
        );
    }

    let machines = client.call("machines.list", json!({})).await;
    if let Err(err) = &machines {
        assert!(
            matches!(
                err.error_code(),
                "PODSTACK_NOT_IMPLEMENTED"
                    | "PODSTACK_ENGINE_UNAVAILABLE"
                    | "PODSTACK_DAEMON_UNAVAILABLE"
            ),
            "erro inesperado de machines.list: {err:?}"
        );
    }

    let unknown = client
        .call("nao.existe", json!({}))
        .await
        .expect_err("método desconhecido");
    assert_eq!(unknown.code, codes::JSONRPC_METHOD_NOT_FOUND);
    assert_eq!(unknown.error_code(), "PODSTACK_METHOD_NOT_FOUND");

    // agent.sock exige agent.hello com token válido
    let mut agent_client = RpcClient::connect(&running.agent)
        .await
        .expect("connect agent");
    let denied = agent_client
        .call("system.hello", json!({"api": 1}))
        .await
        .expect_err("agent.sock sem token deve negar");
    assert_eq!(denied.error_code(), "PODSTACK_PERMISSION_DENIED");

    drop(client);
    drop(agent_client);
    running.stop().await;
}

#[tokio::test]
async fn no_agent_flag_skips_agent_socket() {
    let running = RunningDaemon::start(false).await;
    let mut client = RpcClient::connect(&running.control).await.expect("connect");
    let hello = client
        .call("system.hello", json!({"api": 1}))
        .await
        .expect("hello");
    assert_eq!(hello["apiVersion"], json!(1));
    drop(client);
    assert!(
        !running.agent.exists(),
        "agent.sock não deveria existir com no_agent"
    );
    running.stop().await;
}

#[tokio::test]
async fn settings_rpc_get_set_reset_schema_and_redaction() {
    let running = RunningDaemon::start(false).await;
    let mut client = RpcClient::connect(&running.control).await.expect("connect");

    let all = client
        .call("settings.get", json!({}))
        .await
        .expect("settings.get");
    assert_eq!(all["values"]["general.language"], json!("pt-BR"));
    assert_eq!(all["values"]["machines.cpus"], json!(2));

    let schema = client
        .call("settings.schema", json!({}))
        .await
        .expect("settings.schema");
    let keys: Vec<&str> = schema["schema"]
        .as_array()
        .expect("schema array")
        .iter()
        .filter_map(|item| item["key"].as_str())
        .collect();
    assert!(keys.contains(&"general.language"));
    assert!(keys.contains(&"machines.memoryBytes"));

    let set = client
        .call(
            "settings.set",
            json!({"key": "general.language", "value": "en-US"}),
        )
        .await
        .expect("settings.set");
    assert_eq!(set["key"], json!("general.language"));
    assert_eq!(set["values"]["general.language"], json!("en-US"));
    assert_eq!(set["restartRequired"], json!(false));
    let file_mode = std::fs::metadata(&running.config_file)
        .expect("config exists")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(file_mode, 0o600);

    let one = client
        .call("settings.get", json!({"key": "general.language"}))
        .await
        .expect("settings.get key");
    assert_eq!(one["values"]["general.language"], json!("en-US"));

    let restart = client
        .call(
            "settings.set",
            json!({"key": "engine.mode", "value": "rootful"}),
        )
        .await
        .expect("set engine.mode");
    assert_eq!(restart["restartRequired"], json!(true));

    let invalid = client
        .call(
            "settings.set",
            json!({"key": "general.language", "value": "xx"}),
        )
        .await
        .expect_err("valor inválido");
    assert_eq!(invalid.code, codes::PODSTACK_VALIDATION);
    assert_eq!(invalid.error_code(), "PODSTACK_VALIDATION");
    let unknown = client
        .call("settings.set", json!({"key": "nao.existe", "value": 1}))
        .await
        .expect_err("chave desconhecida");
    assert_eq!(unknown.error_code(), "PODSTACK_VALIDATION");
    let missing = client
        .call("settings.set", json!({"key": "general.language"}))
        .await
        .expect_err("value ausente");
    assert_eq!(missing.code, codes::JSONRPC_INVALID_PARAMS);

    let machine_set = client
        .call("settings.set", json!({"key": "machines.cpus", "value": 4}))
        .await
        .expect("machines.cpus");
    assert_eq!(machine_set["values"]["machines.cpus"], json!(4));
    let machine_bad = client
        .call(
            "settings.set",
            json!({"key": "machines.memoryBytes", "value": 1024}),
        )
        .await
        .expect_err("memória baixa");
    assert_eq!(machine_bad.error_code(), "PODSTACK_VALIDATION");

    let reset_key = client
        .call("settings.reset", json!({"key": "general.language"}))
        .await
        .expect("reset key");
    assert_eq!(reset_key["values"]["general.language"], json!("pt-BR"));
    let reset_all = client
        .call("settings.reset", json!({}))
        .await
        .expect("reset all");
    assert_eq!(reset_all["values"]["engine.mode"], json!("rootless"));
    assert_eq!(reset_all["values"]["machines.cpus"], json!(2));

    // redaction de segredo preservado no config.json (get nunca devolve cru).
    std::fs::write(
        &running.config_file,
        serde_json::to_vec_pretty(&json!({
            "general.language": "en-US",
            "network.proxy": "http://user:supersecret@proxy.local:8080",
            "schemaVersion": 7,
            "setup.completed": true,
            "setup.completedAt": "2026-01-02T03:04:05Z",
            "setup.dockerPolicy": "keep"
        }))
        .expect("json"),
    )
    .expect("write config");
    let redacted = client
        .call("settings.get", json!({}))
        .await
        .expect("get redacted");
    let proxy = redacted["values"]["network.proxy"]
        .as_str()
        .unwrap_or_default();
    assert!(!proxy.contains("supersecret"), "proxy={proxy}");
    assert!(proxy.contains("[REDACTED]"), "proxy={proxy}");

    // reset-all repõe defaults conhecidos mas preserva chaves extras/migradas.
    let reset_preserving = client
        .call("settings.reset", json!({}))
        .await
        .expect("reset all preservando extras");
    assert_eq!(
        reset_preserving["values"]["general.language"],
        json!("pt-BR")
    );
    let stored: Value = serde_json::from_slice(
        &std::fs::read(&running.config_file).expect("read config after reset"),
    )
    .expect("config json");
    assert_eq!(stored["schemaVersion"], json!(7));
    assert_eq!(stored["setup.completed"], json!(true));
    assert_eq!(stored["setup.completedAt"], json!("2026-01-02T03:04:05Z"));
    assert_eq!(stored["setup.dockerPolicy"], json!("keep"));
    assert_eq!(
        stored["network.proxy"],
        json!("http://user:supersecret@proxy.local:8080")
    );
    assert_eq!(stored["machines.cpus"], json!(2));

    // schema também está no control.sock; agent.sock exige auth e nega chaves protegidas.
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_settings_set_preserves_all_keys_and_atomic_save() {
    let running = RunningDaemon::start(false).await;
    let updates = [
        ("general.language", json!("en-US")),
        ("appearance.theme", json!("dark")),
        ("engine.mode", json!("rootful")),
        ("agent.policy", json!("ask")),
        ("agent.trustDestructive", json!(true)),
        ("machines.cpus", json!(4)),
        ("machines.memoryBytes", json!(8i64 * 1024 * 1024 * 1024)),
        ("machines.diskBytes", json!(40i64 * 1024 * 1024 * 1024)),
    ];
    let mut handles = Vec::new();
    for (key, value) in updates {
        let socket = running.control.clone();
        handles.push(tokio::spawn(async move {
            let mut client = RpcClient::connect(&socket).await.expect("connect");
            client
                .call("settings.set", json!({"key": key, "value": value}))
                .await
                .expect("settings.set concorrente");
        }));
    }
    for handle in handles {
        handle.await.expect("join settings.set");
    }
    let mut client = RpcClient::connect(&running.control).await.expect("connect");
    let all = client.call("settings.get", json!({})).await.expect("get");
    assert_eq!(all["values"]["general.language"], json!("en-US"));
    assert_eq!(all["values"]["appearance.theme"], json!("dark"));
    assert_eq!(all["values"]["engine.mode"], json!("rootful"));
    assert_eq!(all["values"]["agent.policy"], json!("ask"));
    assert_eq!(all["values"]["agent.trustDestructive"], json!(true));
    assert_eq!(all["values"]["machines.cpus"], json!(4));
    assert_eq!(
        all["values"]["machines.memoryBytes"],
        json!(8i64 * 1024 * 1024 * 1024)
    );
    assert_eq!(
        all["values"]["machines.diskBytes"],
        json!(40i64 * 1024 * 1024 * 1024)
    );
    let stored: Value =
        serde_json::from_slice(&std::fs::read(&running.config_file).expect("read config"))
            .expect("config JSON válido");
    assert_eq!(stored["machines.cpus"], json!(4));
    running.stop().await;
}

#[tokio::test]
async fn machines_import_failure_updates_durable_operation_to_failed() {
    let running = RunningDaemon::start(false).await;
    let bad = tempfile::tempdir().expect("tempdir");
    let archive = bad.path().join("corrupt.tar.zst");
    std::fs::write(&archive, b"nao-e-zstd").expect("write");
    let mut client = RpcClient::connect(&running.control).await.expect("connect");
    let created = client
        .call(
            "machines.import",
            json!({"path": archive.to_string_lossy(), "name": "broken"}),
        )
        .await
        .expect("import start");
    let op_id = created["operationId"]
        .as_str()
        .expect("operationId")
        .to_string();
    assert!(created["jobId"].as_str().is_some());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let final_op;
    loop {
        let op = client
            .call("operations.get", json!({"operationId": op_id}))
            .await
            .expect("operations.get");
        let state = op["state"].as_str().unwrap_or("");
        if matches!(state, "succeeded" | "failed" | "cancelled") {
            final_op = op;
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "timeout op={op}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(final_op["state"], json!("failed"));
    assert!(final_op["error"].is_object(), "erro ausente: {final_op}");
    running.stop().await;
}

struct StubMachines {
    seq: std::sync::atomic::AtomicUsize,
    gets: std::sync::atomic::AtomicUsize,
    finish_after: std::sync::atomic::AtomicUsize,
    cancelled: std::sync::atomic::AtomicBool,
}

impl podstack_protocol::RpcService for StubMachines {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        _ctx: &'a podstack_protocol::CallContext,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Option<Result<Value, podstack_protocol::RpcError>>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            use std::sync::atomic::Ordering;
            let result = match method {
                "machines.create" => {
                    let n = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
                    Ok(json!({
                        "jobId": format!("job-{n}"),
                        "operationId": format!("op-stub-{n}"),
                        "status": "queued"
                    }))
                }
                "machines.get" => {
                    let id = params.get("id").and_then(Value::as_str).unwrap_or("");
                    if self.cancelled.load(Ordering::SeqCst) {
                        Ok(json!({
                            "jobId": id,
                            "status": "cancelled",
                            "stage": "cancelled",
                            "progress": 0
                        }))
                    } else {
                        let n = self.gets.fetch_add(1, Ordering::SeqCst) + 1;
                        let finish_after = self.finish_after.load(Ordering::SeqCst);
                        if n >= finish_after {
                            Ok(json!({
                                "jobId": id,
                                "status": "succeeded",
                                "stage": "done",
                                "progress": 100,
                                "result": {"machine": {"id": "m1"}}
                            }))
                        } else {
                            Ok(json!({
                                "jobId": id,
                                "status": "running",
                                "stage": "disk",
                                "progress": 25
                            }))
                        }
                    }
                }
                "machines.cancel" => {
                    self.cancelled.store(true, Ordering::SeqCst);
                    Ok(json!({"jobId": params["jobId"], "cancelled": true}))
                }
                _ => return None,
            };
            Some(result)
        })
    }

    fn methods(&self) -> &'static [&'static str] {
        &["machines.create", "machines.get", "machines.cancel"]
    }
}

#[tokio::test]
async fn operations_track_machine_job_progress_success_and_cancel() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    let dir = tempfile::tempdir().expect("tempdir");
    let runtime_dir = dir.path().join("runtime");
    let control = runtime_dir.join("control.sock");
    std::fs::create_dir_all(&runtime_dir).expect("mkdir");
    let mut paths = Paths::from_env();
    paths.runtime_dir = runtime_dir.clone();
    paths.control_socket = control.clone();
    paths.data_dir = dir.path().join("data");
    paths.config_file = dir.path().join("config.json");
    paths.state_dir = dir.path().join("state");
    paths.audit_dir = paths.state_dir.join("agent");
    paths.token_dir = paths.data_dir.join("agent").join("tokens");
    let config = DaemonConfig {
        control_socket: control.clone(),
        agent_socket: None,
        engine_socket: dir
            .path()
            .join("podman.sock")
            .to_string_lossy()
            .into_owned(),
        engine_mode: "rootless".to_string(),
        machines_data_dir: Some(dir.path().join("machines")),
    };
    let stub = Arc::new(StubMachines {
        seq: AtomicUsize::new(0),
        gets: AtomicUsize::new(0),
        finish_after: AtomicUsize::new(4),
        cancelled: AtomicBool::new(false),
    });
    let mut services = podstack_daemon::ServiceSet::new();
    services.register(stub.clone());
    let daemon =
        Daemon::with_services(config, services).with_agent_runtime(AgentRuntime::for_paths(paths));
    let (tx, rx) = oneshot::channel::<()>();
    let handle = tokio::spawn(async move {
        daemon
            .run_until(async move {
                let _ = rx.await;
            })
            .await
    });
    assert!(wait_for_socket(&control, Duration::from_secs(3)).await);
    let mut client = RpcClient::connect(&control).await.expect("connect");

    let first = client
        .call("machines.create", json!({}))
        .await
        .expect("create");
    let op1 = first["operationId"].as_str().unwrap().to_string();
    assert_eq!(first["jobId"], json!("job-1"));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut saw_running = false;
    let final_op;
    loop {
        let op = client
            .call("operations.get", json!({"operationId": op1}))
            .await
            .expect("get op1");
        let state = op["state"].as_str().unwrap_or("");
        if state == "running" {
            saw_running = true;
        }
        if state == "succeeded" {
            final_op = op;
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "timeout op1={op}");
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(saw_running, "deveria observar estado running");
    assert_eq!(final_op["result"]["machine"]["id"], json!("m1"));

    // Segundo job: cancelar via operations.cancel deve chegar ao máquina/job.
    stub.finish_after.store(1000, Ordering::SeqCst);
    stub.cancelled.store(false, Ordering::SeqCst);
    let second = client
        .call("machines.create", json!({}))
        .await
        .expect("create 2");
    let op2 = second["operationId"].as_str().unwrap().to_string();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let op = client
            .call("operations.get", json!({"operationId": op2}))
            .await
            .expect("get op2");
        if op["state"] == json!("running") {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timeout running op2={op}"
        );
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    let cancelled = client
        .call("operations.cancel", json!({"operationId": op2}))
        .await
        .expect("cancel op2");
    assert_eq!(cancelled["state"], json!("cancelled"));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let op = client
            .call("operations.get", json!({"operationId": op2}))
            .await
            .expect("get op2 final");
        if op["state"] == json!("cancelled") && stub.cancelled.load(Ordering::SeqCst) {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timeout cancel op2={op} stub={}",
            stub.cancelled.load(Ordering::SeqCst)
        );
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    let list = client
        .call("operations.list", json!({}))
        .await
        .expect("list");
    assert!(list["total"].as_u64().unwrap_or(0) >= 2);
    let _ = tx.send(());
    let _ = handle.await;
}

#[tokio::test]
async fn advertised_system_and_builds_prune_methods_have_handlers() {
    let running = RunningDaemon::start(false).await;
    let mut client = RpcClient::connect(&running.control).await.expect("connect");

    let caps = client
        .call("system.capabilities", json!({}))
        .await
        .expect("capabilities");
    let methods: Vec<String> = caps["methods"]
        .as_array()
        .expect("methods")
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    for expected in [
        "system.df",
        "system.doctor",
        "system.report",
        "system.logs",
        "system.stats.subscribe",
        "system.stats.unsubscribe",
        "system.disk",
        "system.emulation",
        "system.engineStart",
        "builds.prune",
    ] {
        assert!(
            methods.contains(&expected.to_string()),
            "método ausente: {expected}"
        );
    }

    // system.df existe: sem Podman devolve ENGINE_UNAVAILABLE, nunca METHOD_NOT_FOUND.
    let df = client
        .call("system.df", json!({"detailed": true}))
        .await
        .expect_err("engine indisponível");
    assert_eq!(df.error_code(), "PODSTACK_ENGINE_UNAVAILABLE");

    let doctor = client
        .call("system.doctor", json!({"deep": true}))
        .await
        .expect("doctor");
    assert!(doctor["checks"].is_array());

    let report = client
        .call("system.report", json!({}))
        .await
        .expect("report");
    let report_path = report["path"].as_str().expect("path");
    let metadata = std::fs::metadata(report_path).expect("report file");
    assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
    assert_eq!(report["bytes"].as_u64().unwrap(), metadata.len());

    let logs = client
        .call("system.logs", json!({"tail": 10}))
        .await
        .expect("logs");
    assert!(logs["lines"].is_array());

    let stats = client
        .call("system.stats.subscribe", json!({"intervalSeconds": 2}))
        .await
        .expect("stats");
    assert_eq!(stats["samplesCount"], json!(1));
    let unsub = client
        .call(
            "system.stats.unsubscribe",
            json!({"subscriptionId": stats["subscriptionId"]}),
        )
        .await
        .expect("stats unsubscribe");
    assert_eq!(unsub["cancelled"], json!(false));

    let disk = client.call("system.disk", json!({})).await.expect("disk");
    assert!(disk["filesystems"].is_array());
    let emu = client
        .call("system.emulation", json!({}))
        .await
        .expect("emulation");
    assert!(emu["handlers"].is_array());
    let pruned = client
        .call("builds.prune", json!({}))
        .await
        .expect("builds.prune");
    assert_eq!(pruned["removed"], json!(0));

    running.stop().await;
}

struct CountingService {
    calls: std::sync::atomic::AtomicUsize,
}

impl podstack_protocol::RpcService for CountingService {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        _ctx: &'a podstack_protocol::CallContext,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Option<Result<Value, podstack_protocol::RpcError>>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            if method != "containers.list" {
                return None;
            }
            let n = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            Some(Ok(json!({
                "items": [{"id": format!("c-{n}")}],
                "total": 1,
                "params": params,
            })))
        })
    }

    fn methods(&self) -> &'static [&'static str] {
        &["containers.list"]
    }
}

#[tokio::test]
async fn idempotency_key_returns_cached_mutation_result() {
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;
    let dir = tempfile::tempdir().expect("tempdir");
    let runtime_dir = dir.path().join("runtime");
    let control = runtime_dir.join("control.sock");
    std::fs::create_dir_all(&runtime_dir).expect("mkdir");
    let mut paths = Paths::from_env();
    paths.runtime_dir = runtime_dir.clone();
    paths.control_socket = control.clone();
    paths.data_dir = dir.path().join("data");
    paths.config_file = dir.path().join("config.json");
    paths.state_dir = dir.path().join("state");
    paths.audit_dir = paths.state_dir.join("agent");
    paths.token_dir = paths.data_dir.join("agent").join("tokens");
    let config = DaemonConfig {
        control_socket: control.clone(),
        agent_socket: None,
        engine_socket: dir
            .path()
            .join("podman.sock")
            .to_string_lossy()
            .into_owned(),
        engine_mode: "rootless".to_string(),
        machines_data_dir: Some(dir.path().join("machines")),
    };
    let stub = Arc::new(CountingService {
        calls: AtomicUsize::new(0),
    });
    let mut services = podstack_daemon::ServiceSet::new();
    services.register(stub.clone());
    let daemon =
        Daemon::with_services(config, services).with_agent_runtime(AgentRuntime::for_paths(paths));
    let (tx, rx) = oneshot::channel::<()>();
    let handle = tokio::spawn(async move {
        daemon
            .run_until(async move {
                let _ = rx.await;
            })
            .await
    });
    assert!(wait_for_socket(&control, Duration::from_secs(3)).await);
    let mut client = RpcClient::connect(&control).await.expect("connect");

    let first = client
        .call("containers.list", json!({"idempotencyKey": "k1"}))
        .await
        .expect("first");
    assert_eq!(first["items"][0]["id"], json!("c-1"));
    let retry = client
        .call("containers.list", json!({"idempotencyKey": "k1"}))
        .await
        .expect("retry");
    assert_eq!(retry, first);
    assert_eq!(stub.calls.load(std::sync::atomic::Ordering::SeqCst), 1);

    let other = client
        .call("containers.list", json!({"idempotencyKey": "k2"}))
        .await
        .expect("other key");
    assert_eq!(other["items"][0]["id"], json!("c-2"));
    assert_eq!(stub.calls.load(std::sync::atomic::Ordering::SeqCst), 2);

    // Mesma chave com parâmetros diferentes → CONFLICT, sem executar.
    let conflict = client
        .call(
            "containers.list",
            json!({"idempotencyKey": "k1", "all": true}),
        )
        .await
        .expect_err("mesma chave com params diferentes");
    assert_eq!(conflict.code, codes::PODSTACK_CONFLICT);
    assert_eq!(
        conflict
            .data
            .as_ref()
            .and_then(|d| d.get("code"))
            .and_then(Value::as_str),
        Some("PODSTACK_IDEMPOTENCY_CONFLICT")
    );
    assert_eq!(stub.calls.load(std::sync::atomic::Ordering::SeqCst), 2);

    let _ = tx.send(());
    let _ = handle.await;
}

struct SlowCountingService {
    calls: std::sync::atomic::AtomicUsize,
    release: tokio::sync::watch::Sender<bool>,
}

impl podstack_protocol::RpcService for SlowCountingService {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        _ctx: &'a podstack_protocol::CallContext,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Option<Result<Value, podstack_protocol::RpcError>>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            if method != "containers.list" {
                return None;
            }
            let n = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            let mut receiver = self.release.subscribe();
            while !*receiver.borrow_and_update() {
                if receiver.changed().await.is_err() {
                    break;
                }
            }
            Some(Ok(json!({
                "items": [{"id": format!("c-{n}")}],
                "total": 1,
                "params": params,
            })))
        })
    }

    fn methods(&self) -> &'static [&'static str] {
        &["containers.list"]
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idempotency_key_concurrent_same_key_executes_once() {
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;
    let dir = tempfile::tempdir().expect("tempdir");
    let runtime_dir = dir.path().join("runtime");
    let control = runtime_dir.join("control.sock");
    std::fs::create_dir_all(&runtime_dir).expect("mkdir");
    let mut paths = Paths::from_env();
    paths.runtime_dir = runtime_dir.clone();
    paths.control_socket = control.clone();
    paths.data_dir = dir.path().join("data");
    paths.config_file = dir.path().join("config.json");
    paths.state_dir = dir.path().join("state");
    paths.audit_dir = paths.state_dir.join("agent");
    paths.token_dir = paths.data_dir.join("agent").join("tokens");
    let config = DaemonConfig {
        control_socket: control.clone(),
        agent_socket: None,
        engine_socket: dir
            .path()
            .join("podman.sock")
            .to_string_lossy()
            .into_owned(),
        engine_mode: "rootless".to_string(),
        machines_data_dir: Some(dir.path().join("machines")),
    };
    let (release, _receiver) = tokio::sync::watch::channel(false);
    let stub = Arc::new(SlowCountingService {
        calls: AtomicUsize::new(0),
        release,
    });
    let mut services = podstack_daemon::ServiceSet::new();
    services.register(stub.clone());
    let daemon =
        Daemon::with_services(config, services).with_agent_runtime(AgentRuntime::for_paths(paths));
    let (tx, rx) = oneshot::channel::<()>();
    let handle = tokio::spawn(async move {
        daemon
            .run_until(async move {
                let _ = rx.await;
            })
            .await
    });
    assert!(wait_for_socket(&control, Duration::from_secs(3)).await);

    let first_socket = control.clone();
    let first = tokio::spawn(async move {
        let mut client = RpcClient::connect(&first_socket).await.expect("connect 1");
        client
            .call("containers.list", json!({"idempotencyKey": "same"}))
            .await
    });
    for _ in 0..200 {
        if stub.calls.load(std::sync::atomic::Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(stub.calls.load(std::sync::atomic::Ordering::SeqCst), 1);

    let second_socket = control.clone();
    let second = tokio::spawn(async move {
        let mut client = RpcClient::connect(&second_socket).await.expect("connect 2");
        client
            .call("containers.list", json!({"idempotencyKey": "same"}))
            .await
    });
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(
        stub.calls.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "concorrente com a mesma chave não pode executar em paralelo"
    );
    let _ = stub.release.send(true);
    let first_result = first.await.expect("join 1").expect("first");
    let second_result = second.await.expect("join 2").expect("second");
    assert_eq!(first_result, second_result);
    assert_eq!(stub.calls.load(std::sync::atomic::Ordering::SeqCst), 1);

    let _ = tx.send(());
    let _ = handle.await;
}

struct HugeService;

impl podstack_protocol::RpcService for HugeService {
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
                    "blob": "x".repeat(podstack_protocol::MAX_FRAME_BYTES + 512),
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
async fn oversized_response_returns_compact_error_and_keeps_connection() {
    use std::sync::Arc;
    let dir = tempfile::tempdir().expect("tempdir");
    let runtime_dir = dir.path().join("runtime");
    let control = runtime_dir.join("control.sock");
    std::fs::create_dir_all(&runtime_dir).expect("mkdir");
    let mut paths = Paths::from_env();
    paths.runtime_dir = runtime_dir.clone();
    paths.control_socket = control.clone();
    paths.data_dir = dir.path().join("data");
    paths.config_file = dir.path().join("config.json");
    paths.state_dir = dir.path().join("state");
    paths.audit_dir = paths.state_dir.join("agent");
    paths.token_dir = paths.data_dir.join("agent").join("tokens");
    let config = DaemonConfig {
        control_socket: control.clone(),
        agent_socket: None,
        engine_socket: dir
            .path()
            .join("podman.sock")
            .to_string_lossy()
            .into_owned(),
        engine_mode: "rootless".to_string(),
        machines_data_dir: Some(dir.path().join("machines")),
    };
    let mut services = podstack_daemon::ServiceSet::new();
    services.register(Arc::new(HugeService));
    let daemon =
        Daemon::with_services(config, services).with_agent_runtime(AgentRuntime::for_paths(paths));
    let (tx, rx) = oneshot::channel::<()>();
    let handle = tokio::spawn(async move {
        daemon
            .run_until(async move {
                let _ = rx.await;
            })
            .await
    });
    assert!(wait_for_socket(&control, Duration::from_secs(3)).await);
    let mut client = RpcClient::connect(&control).await.expect("connect");
    let err = client
        .call("system.df", json!({}))
        .await
        .expect_err("resposta gigante deve virar erro compacto");
    assert_eq!(
        err.data
            .as_ref()
            .and_then(|data| data.get("code"))
            .and_then(Value::as_str),
        Some("PODSTACK_RESPONSE_TOO_LARGE")
    );
    // Conexão continua utilizável após o erro de frame.
    let ok = client
        .call("system.status", json!({}))
        .await
        .expect("mesma conexão após resposta grande");
    assert_eq!(ok["state"], json!("ok"));
    let _ = tx.send(());
    let _ = handle.await;
}
