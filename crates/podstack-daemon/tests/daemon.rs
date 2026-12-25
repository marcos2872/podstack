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
            machines_data_dir: Some(dir.path().join("machines")),
        };
        let mut paths = Paths::from_env();
        paths.runtime_dir = runtime.clone();
        paths.control_socket = control.clone();
        paths.agent_socket = agent.clone();
        paths.data_dir = dir.path().join("data");
        paths.config_file = dir.path().join("config.json");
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
