// SPDX-License-Identifier: GPL-3.0-or-later
//! Testes herméticos do CLI com servidor JSON-RPC mock em Unix socket.

use podstack_cli::{catalog, command_argv_for, run, run_async, BufferIo};
use podstack_protocol::{read_line_frame, write_frame, RpcError};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::net::UnixListener;

type Handler = Arc<dyn Fn(&str, &Value, &Value) -> Result<Value, RpcError> + Send + Sync>;

/// Serializa testes que alteram variáveis de ambiente (write) contra os que
/// podem observá-las via CLI (read). Leitores continuam em paralelo; escritores
/// ficam exclusivos.
static ENV_LOCK: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

/// Salva e restaura variáveis de ambiente mesmo se o teste falhar (panic).
struct EnvGuard {
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

impl EnvGuard {
    fn capture(keys: &[&'static str]) -> Self {
        Self {
            saved: keys
                .iter()
                .map(|key| (*key, std::env::var_os(key)))
                .collect(),
        }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in &self.saved {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

#[derive(Debug, Clone)]
struct Call {
    method: String,
    params: Value,
    meta: Value,
}

struct MockServer {
    _dir: tempfile::TempDir,
    socket: PathBuf,
    calls: Arc<Mutex<Vec<Call>>>,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl MockServer {
    async fn start<F>(handler: F) -> Self
    where
        F: Fn(&str, &Value, &Value) -> Result<Value, RpcError> + Send + Sync + 'static,
    {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("control.sock");
        let listener = UnixListener::bind(&socket).expect("bind mock socket");
        let handler: Handler = Arc::new(handler);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let calls_clone = calls.clone();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let handler = handler.clone();
                let calls = calls_clone.clone();
                tokio::spawn(async move {
                    let (read_half, mut write_half) = stream.into_split();
                    let mut reader = tokio::io::BufReader::new(read_half);
                    loop {
                        let line = match read_line_frame(&mut reader).await {
                            Ok(Some(line)) => line,
                            _ => break,
                        };
                        let request: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
                        let id = request.get("id").cloned().unwrap_or(Value::Null);
                        let method = request
                            .get("method")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let params = request.get("params").cloned().unwrap_or(Value::Null);
                        let meta = request.get("_meta").cloned().unwrap_or(Value::Null);
                        calls.lock().unwrap().push(Call {
                            method: method.clone(),
                            params: params.clone(),
                            meta,
                        });
                        let response = match handler(&method, &params, &Value::Null) {
                            Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                            Err(err) => json!({"jsonrpc":"2.0","id":id,"error":err}),
                        };
                        if write_frame(&mut write_half, &response).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
        Self {
            _dir: dir,
            socket,
            calls,
            handle,
        }
    }

    fn socket(&self) -> &Path {
        &self.socket
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    fn last(&self) -> Call {
        self.calls()
            .last()
            .cloned()
            .expect("ao menos uma chamada RPC")
    }

    fn clear(&self) {
        self.calls.lock().unwrap().clear();
    }
}

fn to_argv(args: &[&str]) -> Vec<String> {
    let mut argv = vec!["podstack".to_string()];
    argv.extend(args.iter().map(|s| (*s).to_string()));
    argv
}

async fn run_local_unlocked(args: &[&str], input: &[&str]) -> (i32, BufferIo) {
    let mut io = BufferIo::with_input(input.iter().map(|s| (*s).to_string()));
    let code = run_async(to_argv(args), &mut io).await;
    (code, io)
}

async fn run_sock(server: &MockServer, args: &[&str], input: &[&str]) -> (i32, BufferIo) {
    let _env = ENV_LOCK.read().await;
    run_sock_unlocked(server, args, input).await
}

async fn run_sock_unlocked(server: &MockServer, args: &[&str], input: &[&str]) -> (i32, BufferIo) {
    let mut argv = vec![
        "podstack".to_string(),
        "--socket".to_string(),
        server.socket().to_string_lossy().into_owned(),
    ];
    argv.extend(args.iter().map(|s| (*s).to_string()));
    let mut io = BufferIo::with_input(input.iter().map(|s| (*s).to_string()));
    let code = run_async(argv, &mut io).await;
    (code, io)
}

fn echo_handler(method: &str, params: &Value, _meta: &Value) -> Result<Value, RpcError> {
    Ok(json!({"method": method, "params": params, "ok": true}))
}

#[test]
fn help_version_and_catalog_cover_all_commands() {
    let _env = ENV_LOCK.blocking_read();
    let mut io = BufferIo::new();
    let code = run(to_argv(&["--help"]), &mut io);
    assert_eq!(code, 0);
    assert!(io.stdout.contains("container"));
    assert!(io.stdout.contains("machine"));

    let mut io = BufferIo::new();
    let code = run(to_argv(&["--version"]), &mut io);
    assert_eq!(code, 0);
    assert!(io.stdout.contains("0.1.8"));

    let mut io = BufferIo::new();
    let code = run(to_argv(&["version"]), &mut io);
    assert_eq!(code, 0);
    assert!(io.stdout.contains("0.1.8"));

    // Catálogo público e schema local (sem daemon).
    let cat = catalog();
    let commands = cat["commands"].as_array().expect("commands");
    assert!(commands.len() >= 90, "commands: {}", commands.len());
    for required in [
        "container ls",
        "container exec",
        "image pull",
        "volume import-host",
        "network connect",
        "pod rm",
        "compose down",
        "build create",
        "machine create",
        "machine files download",
        "machine port add",
        "machine snapshot restore",
        "port-forward start",
        "system prune",
        "config set",
        "context use",
        "event subscribe",
        "job wait",
        "audit ls",
        "capabilities",
        "schema",
    ] {
        assert!(
            commands
                .iter()
                .any(|cmd| cmd["command"].as_str() == Some(required)),
            "comando ausente no catálogo: {required}"
        );
    }
    for command in commands {
        let path = command["command"].as_str().expect("command str");
        let mut argv = to_argv(&path.split_whitespace().collect::<Vec<_>>());
        argv.push("--help".into());
        let mut io = BufferIo::new();
        let code = run(argv, &mut io);
        assert_eq!(code, 0, "help falhou para {path}: {}", io.stderr);
        assert!(!io.stdout.trim().is_empty(), "help vazio para {path}");
    }

    let mut io = BufferIo::new();
    let code = run(to_argv(&["capabilities", "--json"]), &mut io);
    assert_eq!(code, 0);
    let env = io.stdout_json().expect("capabilities json");
    assert_eq!(env["ok"], json!(true));
    assert!(env["data"]["commands"].as_array().unwrap().len() >= 90);

    let mut io = BufferIo::new();
    let code = run(
        to_argv(&["schema", "--command", "container rm", "--json"]),
        &mut io,
    );
    assert_eq!(code, 0);
    let env = io.stdout_json().expect("schema command json");
    assert_eq!(env["data"]["id"], json!("container.rm"));
    assert_eq!(env["data"]["risk"], json!("D"));
    assert_eq!(env["data"]["rpc"][0], json!("containers.remove"));
    assert!(env["data"]["canonicalArgv"].is_array());

    let argv = command_argv_for("container.rm", &json!({"ids": ["web"], "force": true})).unwrap();
    assert!(argv.contains(&"container".to_string()));
    assert!(argv.contains(&"rm".to_string()));
    assert!(argv.contains(&"web".to_string()));
    assert!(argv.contains(&"--force".to_string()));
    assert!(argv.contains(&"--json".to_string()));
}

#[tokio::test]
async fn globals_flags_projection_quiet_and_retries() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_handler = attempts.clone();
    let server = MockServer::start(move |method, params, _meta| {
        if method == "containers.list" {
            if attempts_handler.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(RpcError::timeout("tentativa inicial"));
            }
            return Ok(json!({
                "items": [
                    {"id": "c1", "name": "web", "image": "nginx", "state": "running"},
                    {"id": "c2", "name": "db", "image": "postgres", "state": "stopped"}
                ],
                "total": 2,
                "received": params
            }));
        }
        echo_handler(method, params, &Value::Null)
    })
    .await;

    // Flags globais antes do subcomando + retry de leitura.
    let (code, io) = run_sock(
        &server,
        &[
            "--json",
            "--retries",
            "1",
            "--timeout",
            "500ms",
            "--limit",
            "2",
            "--filter",
            "web",
            "--cursor",
            "4",
            "--fields",
            "id,name",
            "container",
            "ls",
            "--all",
            "--state",
            "running",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stdout={} stderr={}", io.stdout, io.stderr);
    let env = io.stdout_json().expect("json envelope");
    assert_eq!(env["api"], json!(1));
    assert_eq!(env["ok"], json!(true));
    let items = env["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0], json!({"id": "c1", "name": "web"}));
    assert!(items[0].get("image").is_none());
    assert!(env["meta"]["traceId"].is_string());
    assert_eq!(env["meta"]["daemonApi"], json!(1));
    assert!(attempts.load(Ordering::SeqCst) >= 2);
    let call = server.last();
    assert_eq!(call.method, "containers.list");
    assert_eq!(call.params["all"], json!(true));
    assert_eq!(call.params["state"], json!("running"));
    assert_eq!(call.params["limit"], json!(2));
    assert_eq!(call.params["offset"], json!(4));
    assert_eq!(call.params["filter"], json!("web"));
    assert_eq!(call.meta["client"], json!("podstack-cli"));
    assert!(call.meta["traceId"].is_string());

    // Flags depois do verbo, aliases e --quiet.
    server.clear();
    let (code, io) = run_sock(&server, &["container", "ls", "--quiet"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(io.stdout, "c1\nc2\n");
    assert_eq!(server.last().params["all"], json!(Value::Null));

    // -o json e --format quiet.
    let (code, io) = run_sock(&server, &["ps", "--all", "-o", "json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(io.stdout_json().unwrap()["ok"], json!(true));
    let (code, io) = run_sock(&server, &["container", "list", "--format", "quiet"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(io.stdout, "c1\nc2\n");

    // --max-output trunca explicitamente e mantém JSON válido.
    let (code, io) = run_sock(
        &server,
        &["--json", "--max-output", "240", "container", "ls"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    let env = io.stdout_json().expect("json truncado válido");
    assert_eq!(env["meta"]["truncated"], json!(true));
    assert_eq!(env["data"]["truncated"], json!(true));
    assert!(
        io.stdout.len() <= 260,
        "len={} stdout={}",
        io.stdout.len(),
        io.stdout
    );
    assert!(!env["meta"]["warnings"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn error_envelopes_and_exit_codes() {
    let server = MockServer::start(|method, _params, _meta| match method {
        "system.status" => Ok(json!({"state": "ok"})),
        "system.doctor" => Ok(json!({"ok": false})),
        "containers.get" => Err(RpcError::not_found("Container 'x' não encontrado")),
        "containers.rename" => Err(RpcError::conflict("nome em uso")),
        "containers.start" => Err(RpcError::permission_denied("negado")),
        "containers.stop" => Err(RpcError::consent_required("aprovação necessária")),
        "containers.restart" => Err(RpcError::timeout("demorou")),
        "containers.kill" => Err(RpcError::cancelled("cancelado")),
        "containers.pause" => Err(RpcError::engine_unavailable("engine fora")),
        "audit.query" => Err(RpcError::method_not_found("audit.query")),
        _ => Err(RpcError::internal("erro interno")),
    })
    .await;

    let cases: &[(&[&str], i32, &str)] = &[
        (
            &["container", "get", "x", "--json"],
            4,
            "PODSTACK_NOT_FOUND",
        ),
        (
            &["container", "rename", "x", "y", "--json"],
            5,
            "PODSTACK_CONFLICT",
        ),
        (
            &["container", "start", "x", "--json"],
            6,
            "PODSTACK_PERMISSION_DENIED",
        ),
        (
            &["container", "stop", "x", "--json"],
            6,
            "PODSTACK_CONSENT_REQUIRED",
        ),
        (
            &["container", "restart", "x", "--json"],
            8,
            "PODSTACK_TIMEOUT",
        ),
        (
            &["container", "kill", "x", "--json"],
            9,
            "PODSTACK_CANCELLED",
        ),
        (
            &["container", "pause", "x", "--json"],
            7,
            "PODSTACK_ENGINE_UNAVAILABLE",
        ),
        (&["audit", "ls", "--json"], 1, "PODSTACK_METHOD_NOT_FOUND"),
    ];
    for (args, expected_exit, expected_code) in cases {
        let (code, io) = run_sock(&server, args, &[]).await;
        assert_eq!(
            code, *expected_exit,
            "args={args:?} stdout={} stderr={}",
            io.stdout, io.stderr
        );
        let env = io.stdout_json().expect("error envelope json");
        assert_eq!(env["api"], json!(1));
        assert_eq!(env["ok"], json!(false));
        assert_eq!(env["error"]["code"], json!(expected_code));
        assert_eq!(env["error"]["exitCode"], json!(*expected_exit));
        assert!(env["error"]["message"].is_string());
        assert!(env["error"]["hint"].is_string());
        assert!(env["error"]["details"]["rpcCode"].is_i64());
        assert!(env["error"]["traceId"].is_string());
        assert!(env["error"]["retryable"].is_boolean());
    }
    // Erro em JSON fica no stdout (stderr vazio).
    let (code, io) = run_sock(&server, &["container", "get", "x", "--json"], &[]).await;
    assert_eq!(code, 4);
    assert!(io.stderr.is_empty());

    // Erro e envelope JSONL.
    let (code, io) = run_sock(&server, &["container", "get", "x", "--jsonl"], &[]).await;
    assert_eq!(code, 4);
    let lines = io.stdout_jsonl();
    assert_eq!(lines[0]["type"], json!("error"));
    assert_eq!(lines[0]["error"]["code"], json!("PODSTACK_NOT_FOUND"));
    assert_eq!(lines[0]["api"], json!(1));
    assert!(lines[0]["seq"].is_number());
    assert!(lines[0]["ts"].is_string());

    // Erro humano vai para stderr com dica.
    let (code, io) = run_sock(&server, &["container", "get", "x"], &[]).await;
    assert_eq!(code, 4);
    assert!(io.stdout.is_empty());
    assert!(io.stderr.contains("PODSTACK_NOT_FOUND") || io.stderr.contains("não encontrado"));
    assert!(io.stderr.contains("dica:"));

    // doctor falho devolve exit 1 mesmo com RPC ok.
    let (code, io) = run_sock(&server, &["doctor", "--json"], &[]).await;
    assert_eq!(code, 1);
    assert_eq!(io.stdout_json().unwrap()["ok"], json!(true));
}

#[test]
fn daemon_unavailable_and_usage_exit_2() {
    let _env = ENV_LOCK.blocking_read();
    let missing =
        std::env::temp_dir().join(format!("podstack-cli-missing-{}.sock", std::process::id()));
    let mut io = BufferIo::new();
    let code = run(
        to_argv(&[
            "--socket",
            &missing.to_string_lossy(),
            "--json",
            "system",
            "status",
        ]),
        &mut io,
    );
    assert_eq!(code, 7);
    let env = io.stdout_json().expect("daemon unavailable json");
    assert_eq!(env["error"]["code"], json!("PODSTACK_DAEMON_UNAVAILABLE"));
    assert_eq!(env["error"]["exitCode"], json!(7));

    let mut io = BufferIo::new();
    let code = run(to_argv(&["comando-inexistente", "--json"]), &mut io);
    assert_eq!(code, 2);
    assert_eq!(
        io.stdout_json().unwrap()["error"]["code"],
        json!("PODSTACK_INVALID_PARAMS")
    );

    let mut io = BufferIo::new();
    let code = run(to_argv(&["comando-inexistente"]), &mut io);
    assert_eq!(code, 2);
    assert!(io.stderr.contains("desconhecido"));

    let mut io = BufferIo::new();
    let code = run(
        to_argv(&["--lang", "en-US", "container", "get", "--json"]),
        &mut io,
    );
    assert_eq!(code, 2);
    let env = io.stdout_json().unwrap();
    assert!(env["error"]["message"]
        .as_str()
        .unwrap()
        .contains("missing required argument"));

    let mut io = BufferIo::new();
    let code = run(
        to_argv(&["--timeout", "bad", "--json", "system", "status"]),
        &mut io,
    );
    assert_eq!(code, 2);

    let mut io = BufferIo::new();
    let code = run(to_argv(&["container", "ls", "--flag-inexistente"]), &mut io);
    assert_eq!(code, 2);
    assert!(io.stderr.contains("desconhecida"));

    // Catálogo local funciona sem daemon; system capabilities exige daemon.
    let mut io = BufferIo::new();
    let code = run(to_argv(&["capabilities", "--json"]), &mut io);
    assert_eq!(code, 0);
    assert!(io.stdout_json().is_some());
    let mut io = BufferIo::new();
    let code = run(
        to_argv(&[
            "--socket",
            &missing.to_string_lossy(),
            "--json",
            "system",
            "capabilities",
        ]),
        &mut io,
    );
    assert_eq!(code, 7);
}

#[tokio::test]
async fn confirmation_dry_run_and_mutations() {
    let server = MockServer::start(|method, params, _meta| {
        Ok(json!({"method": method, "params": params, "ok": true, "id": params.get("id")}))
    })
    .await;

    // --no-input sem --yes em destrutiva: exit 2 e nenhuma chamada.
    let (code, io) = run_sock(
        &server,
        &["container", "rm", "web", "--no-input", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 2);
    let env = io.stdout_json().unwrap();
    assert_eq!(
        env["error"]["code"],
        json!("PODSTACK_CONFIRMATION_REQUIRED")
    );
    assert_eq!(env["error"]["exitCode"], json!(2));
    assert!(server.calls().is_empty());

    // --dry-run não executa mutação e devolve plano.
    let (code, io) = run_sock(
        &server,
        &["container", "rm", "web", "--volumes", "--dry-run", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    let env = io.stdout_json().unwrap();
    assert_eq!(env["data"]["dryRun"], json!(true));
    assert_eq!(env["data"]["wouldChange"], json!(true));
    assert_eq!(env["data"]["method"], json!("containers.remove"));
    assert_eq!(env["data"]["params"]["id"], json!("web"));
    assert_eq!(env["data"]["params"]["volumes"], json!(true));
    assert!(server.calls().is_empty());

    // Com --yes executa.
    let (code, io) = run_sock(
        &server,
        &[
            "container",
            "rm",
            "web",
            "--force",
            "--volumes",
            "--yes",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    let call = server.last();
    assert_eq!(call.method, "containers.remove");
    assert_eq!(call.params["id"], json!("web"));
    assert_eq!(call.params["force"], json!(true));
    assert_eq!(call.params["volumes"], json!(true));
    assert_eq!(call.params["idempotencyKey"], json!(Value::Null));

    // Idempotency key é injetada em mutações.
    server.clear();
    let (code, io) = run_sock(
        &server,
        &[
            "--idempotency-key",
            "k-1",
            "container",
            "rm",
            "db",
            "--yes",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    assert_eq!(server.last().params["idempotencyKey"], json!("k-1"));

    // Confirmação interativa via CliIo.
    server.clear();
    let (code, io) = run_sock(&server, &["pod", "rm", "p1", "--json"], &["y"]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "pods.remove");
    assert!(io.stderr.contains("[y/N]"));

    // Resposta negativa.
    server.clear();
    let (code, _) = run_sock(&server, &["pod", "rm", "p1", "--json"], &["n"]).await;
    assert_eq!(code, 2);
    assert!(server.calls().is_empty());

    // image prune dry-run e execução.
    let (code, io) = run_sock(
        &server,
        &["image", "prune", "--all", "--dry-run", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(
        io.stdout_json().unwrap()["data"]["method"],
        json!("images.prune")
    );
    let (code, _) = run_sock(
        &server,
        &["image", "prune", "--all", "--yes", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().params["all"], json!(true));
}

#[tokio::test]
async fn destructive_confirmation_bypass_requires_agent_socket_and_token() {
    let _env = ENV_LOCK.write().await;
    let dir = tempfile::tempdir().unwrap();
    let token_path = dir.path().join("agent.token");
    std::fs::write(&token_path, "tok-agent\n").unwrap();
    let _saved = EnvGuard::capture(&[
        "PODSTACK_CAPABILITY",
        "PODSTACK_AGENT_TOKEN_FILE",
        "PODSTACK_AGENT_TOKEN",
        "PODSTACK_AGENT_SOCKET",
        "PODSTACK_SOCKET",
    ]);
    std::env::set_var("PODSTACK_CAPABILITY", "containers.remove");
    std::env::remove_var("PODSTACK_AGENT_TOKEN_FILE");
    std::env::remove_var("PODSTACK_AGENT_TOKEN");
    std::env::remove_var("PODSTACK_AGENT_SOCKET");
    std::env::remove_var("PODSTACK_SOCKET");

    // Humano em control.sock: capability isolada não pula o prompt.
    let control = MockServer::start(echo_handler).await;
    let (code, io) = run_sock_unlocked(
        &control,
        &["container", "rm", "web", "--no-input", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 2, "stdout={} stderr={}", io.stdout, io.stderr);
    assert_eq!(
        io.stdout_json().unwrap()["error"]["code"],
        json!("PODSTACK_CONFIRMATION_REQUIRED")
    );
    assert!(control.calls().is_empty());

    // Mesmo com token, control.sock (socket não é agent.sock) continua pedindo confirmação.
    std::env::set_var("PODSTACK_AGENT_TOKEN_FILE", &token_path);
    let (code, io) = run_sock_unlocked(
        &control,
        &["container", "rm", "web", "--no-input", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 2, "stdout={} stderr={}", io.stdout, io.stderr);
    assert_eq!(
        io.stdout_json().unwrap()["error"]["code"],
        json!("PODSTACK_CONFIRMATION_REQUIRED")
    );
    assert!(control.calls().is_empty());

    // Agente autenticado em agent.sock: bypass local permitido (daemon decide).
    let agent = MockServer::start(echo_handler).await;
    std::env::set_var("PODSTACK_AGENT_SOCKET", agent.socket());
    let (code, io) = run_sock_unlocked(
        &agent,
        &["container", "rm", "web", "--no-input", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stdout={} stderr={}", io.stdout, io.stderr);
    assert!(agent
        .calls()
        .iter()
        .any(|call| call.method == "containers.remove"));
}

#[tokio::test]
async fn container_create_lifecycle_logs_stats_exec_files_and_misc() {
    let server = MockServer::start(|method, params, _meta| match method {
        "containers.logs.subscribe" => Ok(json!({
            "subscriptionId": "sub-1",
            "lines": [
                {"stream": "stdout", "line": "primeira"},
                {"stream": "stderr", "line": "segunda"}
            ]
        })),
        "containers.stats.subscribe" => Ok(json!({
            "items": [{"cpu_percent": "1.5%", "mem_percent": "10%"}]
        })),
        "containers.exec" => Ok(json!({
            "id": "web",
            "exitCode": 42,
            "stdout": "saida\n",
            "stderr": "erro\n"
        })),
        _ => echo_handler(method, params, &Value::Null),
    })
    .await;

    // create com todas as opções principais.
    let (code, io) = run_sock(
        &server,
        &[
            "container",
            "create",
            "alpine:3.20",
            "--name",
            "web",
            "--port",
            "8080:80/tcp",
            "--port",
            "53:53/udp",
            "--env",
            "A=1",
            "--label",
            "app=web",
            "--mount",
            "/tmp/data:/data:ro",
            "--restart",
            "unless-stopped",
            "--cpus",
            "1.5",
            "--memory",
            "512M",
            "--network",
            "backend",
            "--rm",
            "--init",
            "--privileged",
            "--read-only",
            "--expose-lan",
            "--start",
            "--json",
            "--",
            "nginx",
            "-g",
            "daemon off;",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    let call = server.last();
    assert_eq!(call.method, "containers.create");
    assert_eq!(call.params["image"], json!("alpine:3.20"));
    assert_eq!(call.params["name"], json!("web"));
    assert_eq!(call.params["ports"][0]["hostPort"], json!(8080));
    assert_eq!(call.params["ports"][1]["protocol"], json!("udp"));
    assert_eq!(call.params["env"]["A"], json!("1"));
    assert_eq!(call.params["labels"]["app"], json!("web"));
    assert_eq!(call.params["mounts"][0]["readOnly"], json!(true));
    assert_eq!(call.params["restartPolicy"], json!("unless-stopped"));
    assert_eq!(call.params["cpus"], json!(1.5));
    assert_eq!(call.params["memoryMb"], json!(512));
    assert_eq!(call.params["remove"], json!(true));
    assert_eq!(call.params["init"], json!(true));
    assert_eq!(call.params["privileged"], json!(true));
    assert_eq!(call.params["readOnly"], json!(true));
    assert_eq!(call.params["exposeLan"], json!(true));
    assert_eq!(call.params["start"], json!(true));
    assert_eq!(
        call.params["command"],
        json!(["nginx", "-g", "daemon off;"])
    );

    // --no-start envia start:false ao daemon (criação fica parada).
    let (code, io) = run_sock(
        &server,
        &[
            "container",
            "create",
            "alpine:3.20",
            "--name",
            "parado",
            "--no-start",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    let call = server.last();
    assert_eq!(call.method, "containers.create");
    assert_eq!(call.params["name"], json!("parado"));
    assert_eq!(call.params["start"], json!(false));

    // lifecycle
    for (verb, method) in [
        ("start", "containers.start"),
        ("stop", "containers.stop"),
        ("restart", "containers.restart"),
        ("pause", "containers.pause"),
        ("unpause", "containers.unpause"),
    ] {
        let (code, _) = run_sock(&server, &["container", verb, "web", "--json"], &[]).await;
        assert_eq!(code, 0);
        let call = server.last();
        assert_eq!(call.method, method);
        assert_eq!(call.params["id"], json!("web"));
    }
    let (code, _) = run_sock(
        &server,
        &["container", "kill", "web", "--signal", "SIGTERM", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "containers.kill");
    assert_eq!(server.last().params["signal"], json!("SIGTERM"));

    for verb in ["rename", "duplicate"] {
        let args: Vec<&str> = if verb == "rename" {
            vec!["container", "rename", "web", "novo", "--json"]
        } else {
            vec!["container", "duplicate", "web", "--name", "copia", "--json"]
        };
        let (code, _) = run_sock(&server, &args, &[]).await;
        assert_eq!(code, 0);
        assert_eq!(server.last().method, format!("containers.{verb}"));
    }
    assert_eq!(
        server.calls()[server.calls().len() - 2].params["name"],
        json!("novo")
    );

    // logs: envelope JSON e JSONL com eventos + result.
    let (code, io) = run_sock(
        &server,
        &[
            "container",
            "logs",
            "web",
            "--tail",
            "10",
            "--follow",
            "--for",
            "10s",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    let env = io.stdout_json().unwrap();
    assert_eq!(env["data"]["subscriptionId"], json!("sub-1"));
    let call = server.last();
    assert_eq!(call.method, "containers.logs.subscribe");
    assert_eq!(call.params["tail"], json!(10));
    assert_eq!(call.params["follow"], json!(true));
    assert_eq!(call.params["followSeconds"], json!(10));

    let (code, io) = run_sock(
        &server,
        &["container", "logs", "web", "--follow", "--output", "jsonl"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    let lines = io.stdout_jsonl();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0]["type"], json!("event"));
    assert_eq!(lines[0]["stream"], json!("stdout"));
    assert_eq!(lines[0]["source"], json!("container:web"));
    assert_eq!(lines[0]["data"]["line"], json!("primeira"));
    assert_eq!(lines[1]["stream"], json!("stderr"));
    assert_eq!(lines[1]["seq"], json!(2));
    assert_eq!(lines[2]["type"], json!("result"));
    assert_eq!(lines[2]["ok"], json!(true));

    // human logs
    let (code, io) = run_sock(&server, &["container", "logs", "web"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(io.stdout, "primeira\nsegunda\n");

    // stats
    let (code, io) = run_sock(
        &server,
        &[
            "container",
            "stats",
            "web",
            "--once",
            "--interval",
            "2s",
            "--jsonl",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    let lines = io.stdout_jsonl();
    assert_eq!(lines[0]["type"], json!("event"));
    assert_eq!(lines[0]["data"]["cpu_percent"], json!("1.5%"));
    assert_eq!(server.last().params["once"], json!(true));

    // exec JSON: exit remoto fica em data.exitCode e CLI sai 0.
    let (code, io) = run_sock(
        &server,
        &["container", "exec", "web", "--stdin", "--json", "--", "cat"],
        &["linha1", "linha2"],
    )
    .await;
    assert_eq!(code, 0);
    let env = io.stdout_json().unwrap();
    assert_eq!(env["ok"], json!(true));
    assert_eq!(env["data"]["exitCode"], json!(42));
    assert_eq!(env["data"]["stdout"], json!("saida\n"));
    assert_eq!(env["data"]["stderr"], json!("erro\n"));
    let call = server.last();
    assert_eq!(call.method, "containers.exec");
    assert_eq!(call.params["cmd"], json!(["cat"]));
    assert_eq!(call.params["stdin"], json!("linha1\nlinha2"));

    // exec humano devolve exit remoto e imprime stdout/stderr.
    let (code, io) = run_sock(&server, &["container", "exec", "web", "--", "false"], &[]).await;
    assert_eq!(code, 42);
    assert_eq!(io.stdout, "saida\n");
    assert!(io.stderr.contains("erro"));

    // files
    let (code, _) = run_sock(
        &server,
        &[
            "container",
            "files",
            "ls",
            "web",
            "--path",
            "/etc",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "containers.files.list");
    assert_eq!(server.last().params["path"], json!("/etc"));
    let (code, _) = run_sock(
        &server,
        &[
            "container",
            "files",
            "download",
            "web",
            "/etc/hosts",
            "-o",
            "hosts",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "containers.files.download");
    assert_eq!(server.last().params["destination"], json!("hosts"));
    let (code, _) = run_sock(
        &server,
        &[
            "container",
            "files",
            "upload",
            "web",
            "./local",
            "/tmp/remote",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().params["sourcePath"], json!("./local"));
    assert_eq!(server.last().params["path"], json!("/tmp/remote"));

    // top/changes/export/commit/expose-lan/inspect/get
    for (args, method) in [
        (vec!["container", "top", "web", "--json"], "containers.top"),
        (
            vec!["container", "changes", "web", "--json"],
            "containers.changes",
        ),
        (
            vec!["container", "export", "web", "/tmp/web.tar", "--json"],
            "containers.export",
        ),
        (
            vec![
                "container",
                "commit",
                "web",
                "--repo",
                "local/web",
                "--tag",
                "dev",
                "--message",
                "m",
                "--json",
            ],
            "containers.commit",
        ),
        (
            vec!["container", "expose-lan", "web", "on", "--json"],
            "containers.exposeLan",
        ),
        (
            vec!["container", "inspect", "web", "--json"],
            "containers.inspect",
        ),
        (vec!["container", "get", "web", "--json"], "containers.get"),
    ] {
        let (code, _) = run_sock(&server, &args, &[]).await;
        assert_eq!(code, 0, "args={args:?}");
        assert_eq!(server.last().method, method);
    }
    assert_eq!(
        server.calls()[server.calls().len() - 2].params["id"],
        json!("web")
    );
    let calls = server.calls();
    let expose = calls
        .iter()
        .rev()
        .find(|c| c.method == "containers.exposeLan")
        .unwrap();
    assert_eq!(expose.params["expose"], json!(true));
    let commit = calls
        .iter()
        .rev()
        .find(|c| c.method == "containers.commit")
        .unwrap();
    assert_eq!(commit.params["repo"], json!("local/web"));
    assert_eq!(commit.params["tag"], json!("dev"));
}

#[tokio::test]
async fn images_volumes_networks_and_pods() {
    let server = MockServer::start(|method, params, _meta| {
        Ok(json!({"method": method, "params": params, "items":[{"id":"x","name":"x"}], "total":1}))
    })
    .await;

    let (code, _) = run_sock(&server, &["image", "ls", "--all", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "images.list");
    assert_eq!(server.last().params["all"], json!(true));

    let (code, _) = run_sock(
        &server,
        &[
            "image",
            "pull",
            "nginx:alpine",
            "--platform",
            "linux/amd64",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "images.pull");
    assert_eq!(server.last().params["reference"], json!("nginx:alpine"));
    assert_eq!(server.last().params["platform"], json!("linux/amd64"));

    let (code, _) = run_sock(
        &server,
        &["image", "push", "img1", "registry.local/x:1", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "images.push");
    assert_eq!(
        server.last().params["destination"],
        json!("registry.local/x:1")
    );

    let (code, _) = run_sock(
        &server,
        &["image", "tag", "img1", "local/nginx:dev", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "images.tag");
    assert_eq!(server.last().params["repo"], json!("local/nginx"));
    assert_eq!(server.last().params["tag"], json!("dev"));

    let (code, _) = run_sock(
        &server,
        &["image", "rm", "img1", "--force", "--yes", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "images.remove");
    assert_eq!(server.last().params["force"], json!(true));

    let (code, _) = run_sock(&server, &["image", "load", "/tmp/img.tar", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "images.load");
    let (code, _) = run_sock(
        &server,
        &["image", "export", "img1", "/tmp/img.tar", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "images.export");
    let (code, _) = run_sock(&server, &["image", "history", "img1", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "images.history");

    // volumes
    let (code, _) = run_sock(&server, &["volume", "ls", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "volumes.list");
    let (code, _) = run_sock(
        &server,
        &[
            "volume", "create", "dados", "--driver", "local", "--label", "env=dev", "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "volumes.create");
    assert_eq!(server.last().params["labels"]["env"], json!("dev"));
    let (code, _) = run_sock(&server, &["volume", "clone", "a", "b", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "volumes.clone");
    let (code, _) = run_sock(
        &server,
        &["volume", "export", "a", "/tmp/a.tar.zst", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "volumes.export");
    let (code, _) = run_sock(
        &server,
        &[
            "volume",
            "import",
            "a",
            "/tmp/a.tar.zst",
            "--force",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "volumes.import");
    assert_eq!(server.last().params["force"], json!(true));
    let (code, _) = run_sock(
        &server,
        &["volume", "import-host", "a", "/tmp/dir", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "volumes.importHostPath");
    let (code, _) = run_sock(&server, &["volume", "rm", "a", "--yes", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "volumes.remove");
    let (code, _) = run_sock(&server, &["volume", "prune", "--yes", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "volumes.prune");

    // networks
    let (code, _) = run_sock(&server, &["network", "ls", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "networks.list");
    let (code, _) = run_sock(
        &server,
        &[
            "network",
            "create",
            "backend",
            "--driver",
            "bridge",
            "--subnet",
            "10.0.0.0/24",
            "--gateway",
            "10.0.0.1",
            "--ipv6",
            "--label",
            "tier=app",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "networks.create");
    assert_eq!(server.last().params["subnet"], json!("10.0.0.0/24"));
    assert_eq!(server.last().params["ipv6"], json!(true));
    let (code, _) = run_sock(
        &server,
        &[
            "network", "connect", "backend", "web", "--alias", "api", "--alias", "api2", "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "networks.connect");
    assert_eq!(server.last().params["containerId"], json!("web"));
    assert_eq!(server.last().params["aliases"], json!(["api", "api2"]));
    let (code, _) = run_sock(
        &server,
        &["network", "disconnect", "backend", "web", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "networks.disconnect");
    let (code, _) = run_sock(
        &server,
        &["network", "rm", "backend", "--yes", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "networks.remove");

    // pods
    let (code, _) = run_sock(&server, &["pod", "ls", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "pods.list");
    let (code, _) = run_sock(
        &server,
        &["pod", "create", "p1", "--label", "a=b", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "pods.create");
    let (code, _) = run_sock(&server, &["pod", "start", "p1", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "pods.start");
    let (code, _) = run_sock(&server, &["pod", "restart", "p1", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "pods.restart");
}

#[tokio::test]
async fn compose_build_and_machine_calls() {
    let server = MockServer::start(|method, params, _meta| match method {
        "machines.create" => Ok(json!({
            "jobId": "job-1",
            "subscriptionId": "sub-1",
            "password": params.get("password").cloned().unwrap_or(Value::Null),
        })),
        "operations.get" => Ok(json!({
            "id": params.get("id").cloned().unwrap_or(Value::Null),
            "state": "succeeded",
            "result": {"machineId": "m1"}
        })),
        "machines.ports.list" => Ok(json!({
            "items": [
                {"id": "ssh", "hostPort": 2222, "guestPort": 22, "protocol": "tcp"},
                {"id": "p1", "hostPort": 8080, "guestPort": 80, "protocol": "tcp"}
            ]
        })),
        "machines.console.read" | "machines.console" => {
            Ok(json!({"id": "dev", "data": "boot ok\n"}))
        }
        "machines.stats" => Ok(json!({
            "ts": 1794180316689u64, "cpuPercent": 12.5, "memUsed": 1024,
            "memTotal": 2048, "memPercent": 50.0, "netRx": 0, "netTx": 0,
            "diskRead": 0, "diskWrite": 0, "diskUsed": 1, "diskTotal": 2, "diskPercent": 50.0
        })),
        "machines.exec" => Ok(json!({"exitCode": 7, "stdout": "vm-out\n", "stderr": ""})),
        "machines.ssh" => Ok(json!({
            "host": "127.0.0.1", "port": 2222, "user": "dev",
            "identityFile": "/home/u/.ssh/podstack_dev",
            "forwardAgent": true
        })),
        "compose.logs.subscribe" => Ok(json!({"lines": ["c1 up", "c2 up"]})),
        "builds.start" => Ok(json!({"buildId": "b1", "subscriptionId": "s1"})),
        "builds.logs" => Ok(json!({"lines": ["step 1", "done"]})),
        _ => Ok(json!({"method": method, "params": params, "ok": true})),
    })
    .await;

    // --- compose ---
    let (code, _) = run_sock(&server, &["compose", "ls", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "compose.projects.list");
    let (code, _) = run_sock(
        &server,
        &["compose", "up", "./app", "--detach", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "compose.up");
    assert_eq!(server.last().params["projectPath"], json!("./app"));
    assert_eq!(server.last().params["detach"], json!(true));
    let (code, _) = run_sock(
        &server,
        &["compose", "restart", "./app", "--service", "web", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "compose.restart");
    assert_eq!(server.last().params["service"], json!("web"));
    let (code, _) = run_sock(
        &server,
        &["compose", "down", "./app", "--volumes", "--yes", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "compose.down");
    assert_eq!(server.last().params["volumes"], json!(true));
    let (code, io) = run_sock(&server, &["compose", "logs", "./app", "--jsonl"], &[]).await;
    assert_eq!(code, 0);
    let lines = io.stdout_jsonl();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0]["data"]["line"], json!("c1 up"));
    assert_eq!(lines[2]["type"], json!("result"));

    // --- build ---
    let (code, _) = run_sock(
        &server,
        &[
            "build",
            "create",
            "./ctx",
            "-t",
            "local/app:dev",
            "-f",
            "Dockerfile",
            "--build-arg",
            "A=1",
            "--platform",
            "linux/amd64,linux/arm64",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "builds.start");
    assert_eq!(server.last().params["contextPath"], json!("./ctx"));
    assert_eq!(server.last().params["tag"], json!("local/app:dev"));
    assert_eq!(server.last().params["dockerfile"], json!("Dockerfile"));
    assert_eq!(server.last().params["buildArgs"]["A"], json!("1"));
    assert_eq!(
        server.last().params["platforms"],
        json!(["linux/amd64", "linux/arm64"])
    );

    let (code, io) = run_sock(
        &server,
        &["build", "logs", "b1", "--follow", "--jsonl"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    let lines = io.stdout_jsonl();
    assert_eq!(lines[0]["data"]["line"], json!("step 1"));
    assert_eq!(server.last().method, "builds.logs");
    let (code, _) = run_sock(&server, &["build", "cancel", "b1", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "builds.cancel");
    let (code, _) = run_sock(&server, &["build", "rm", "b1", "--yes", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "builds.remove");
    // alias legado `builds ls`
    let (code, _) = run_sock(&server, &["builds", "ls", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "builds.list");

    // --- machine create + --wait + password stdin + redaction ---
    let (code, io) = run_sock(
        &server,
        &[
            "machine",
            "create",
            "ubuntu:24.04",
            "dev",
            "--cpus",
            "2",
            "--memory",
            "4G",
            "--disk",
            "20G",
            "--mount",
            "/tmp/src:/src:ro",
            "--forward-ssh-agent",
            "--isolate-network",
            "--password-stdin",
            "--json",
        ],
        &["s3cr3t"],
    )
    .await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    let env = io.stdout_json().unwrap();
    assert_eq!(env["data"]["password"], json!("[REDACTED]"));
    let call = server
        .calls()
        .into_iter()
        .rev()
        .find(|c| c.method == "machines.create")
        .unwrap();
    assert_eq!(call.params["distro"], json!("ubuntu"));
    assert_eq!(call.params["version"], json!("24.04"));
    assert_eq!(call.params["name"], json!("dev"));
    assert_eq!(call.params["cpus"], json!(2));
    assert_eq!(call.params["memoryBytes"], json!(4u64 * 1024 * 1024 * 1024));
    assert_eq!(call.params["diskBytes"], json!(20u64 * 1024 * 1024 * 1024));
    assert_eq!(call.params["mounts"][0]["readOnly"], json!(true));
    assert_eq!(call.params["isolateNetwork"], json!(true));
    assert_eq!(call.params["forwardSshAgent"], json!(true));
    assert_eq!(call.params["password"], json!("s3cr3t"));

    // --user-data recebe caminho de arquivo e envia o conteúdo como userData.
    let ud_dir = tempfile::tempdir().unwrap();
    let ud_path = ud_dir.path().join("cloud-init.yaml");
    std::fs::write(&ud_path, "#cloud-config\npackages: []\n").unwrap();
    server.clear();
    let (code, io) = run_sock(
        &server,
        &[
            "machine",
            "create",
            "ubuntu",
            "ci-user-data",
            "--user-data",
            ud_path.to_str().unwrap(),
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    let create_call = server
        .calls()
        .into_iter()
        .rev()
        .find(|c| c.method == "machines.create")
        .unwrap();
    assert_eq!(
        create_call.params["userData"],
        json!("#cloud-config\npackages: []\n")
    );
    assert_ne!(
        create_call.params["userData"],
        json!(ud_path.to_string_lossy())
    );
    let (code, io) = run_sock(
        &server,
        &[
            "machine",
            "create",
            "ubuntu",
            "ci-missing",
            "--user-data",
            "/tmp/nao-existe-user-data.yaml",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 2, "stderr={}", io.stderr);
    assert!(io.stdout.contains("PODSTACK_INVALID_PARAMS"));

    server.clear();
    let (code, io) = run_sock(
        &server,
        &[
            "machine",
            "create",
            "debian",
            "dev2",
            "--wait",
            "--timeout",
            "2s",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    let env = io.stdout_json().unwrap();
    assert_eq!(env["data"]["state"], json!("succeeded"));
    assert!(server.calls().iter().any(|c| c.method == "operations.get"));

    // machine update/lifecycle/default/rename/clone/logs/console/stats/files/port/snapshot
    let (code, _) = run_sock(
        &server,
        &[
            "machine",
            "update",
            "dev",
            "--cpus",
            "4",
            "--memory",
            "8G",
            "--forward-agent",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.update");
    assert_eq!(server.last().params["cpus"], json!(4));
    assert_eq!(
        server.last().params["memoryBytes"],
        json!(8u64 * 1024 * 1024 * 1024)
    );
    assert_eq!(server.last().params["forwardSshAgent"], json!(true));

    for (args, method) in [
        (vec!["machine", "start", "dev", "--json"], "machines.start"),
        (
            vec!["machine", "stop", "dev", "--force", "--json"],
            "machines.stop",
        ),
        (
            vec!["machine", "restart", "dev", "--json"],
            "machines.restart",
        ),
        (
            vec!["machine", "rename", "dev", "dev2", "--json"],
            "machines.rename",
        ),
        (
            vec!["machine", "clone", "dev", "dev-copy", "--json"],
            "machines.clone",
        ),
        (
            vec!["machine", "default", "dev", "--json"],
            "machines.default",
        ),
        (
            vec!["machine", "logs", "dev", "--tail", "20", "--json"],
            "machines.logs",
        ),
        (vec!["machine", "license"], ""),
    ] {
        if method.is_empty() {
            continue;
        }
        let (code, _) = run_sock(&server, &args, &[]).await;
        assert_eq!(code, 0, "args={args:?}");
        assert_eq!(server.last().method, method);
    }
    let (code, _) = run_sock(&server, &["machine", "get", "dev", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.get");
    let (code, _) = run_sock(&server, &["machine", "distros", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.distros");
    let (code, _) = run_sock(&server, &["machine", "ls", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.list");
    let (code, _) = run_sock(
        &server,
        &["machine", "delete", "dev", "--yes", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.delete");

    // console --no-follow usa console.read; JSONL emite evento.
    let (code, io) = run_sock(
        &server,
        &["machine", "console", "dev", "--no-follow", "--jsonl"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.console.read");
    let lines = io.stdout_jsonl();
    assert_eq!(lines[0]["data"]["line"], json!("boot ok"));
    assert_eq!(lines[1]["type"], json!("result"));
    let (code, io) = run_sock(&server, &["machine", "console", "dev", "--no-follow"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(io.stdout, "boot ok\n");
    let (code, io) = run_sock(&server, &["machine", "console", "dev"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.console");
    assert_eq!(io.stdout, "boot ok\n");

    // stats --once usa machines.stats.
    let (code, io) = run_sock(
        &server,
        &["machine", "stats", "dev", "--once", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.stats");
    assert_eq!(io.stdout_json().unwrap()["data"]["cpuPercent"], json!(12.5));
    // `--interval` não existe no modo one-shot: é rejeitado em vez de no-op.
    let calls_before = server.calls().len();
    let (code, io) = run_sock(
        &server,
        &["machine", "stats", "dev", "--interval", "2s", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 2, "stdout={} stderr={}", io.stdout, io.stderr);
    assert_eq!(
        io.stdout_json().unwrap()["error"]["code"],
        json!("PODSTACK_INVALID_PARAMS")
    );
    assert_eq!(server.calls().len(), calls_before);

    // files
    let (code, _) = run_sock(
        &server,
        &["machine", "files", "ls", "dev", "--path", "/var", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.files.list");
    let (code, _) = run_sock(
        &server,
        &[
            "machine",
            "files",
            "download",
            "dev",
            "/var/log/app",
            "-o",
            "app.log",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.files.download");
    assert_eq!(server.last().params["destination"], json!("app.log"));
    let (code, _) = run_sock(
        &server,
        &[
            "machine",
            "files",
            "upload",
            "dev",
            "./local",
            "/tmp/remote",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().params["sourcePath"], json!("./local"));
    assert_eq!(server.last().params["path"], json!("/tmp/remote"));
    // aliases pull/push
    let (code, _) = run_sock(
        &server,
        &["machine", "pull", "dev", "/remote", "./local", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().params["path"], json!("/remote"));
    assert_eq!(server.last().params["destination"], json!("./local"));
    let (code, _) = run_sock(
        &server,
        &["machine", "push", "dev", "./local", "/remote", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().params["sourcePath"], json!("./local"));

    // port ls/add/rm/set
    let (code, _) = run_sock(&server, &["machine", "port", "ls", "dev", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.ports.list");
    let (code, _) = run_sock(
        &server,
        &[
            "machine", "port", "add", "dev", "--host", "9090", "--guest", "90", "--udp", "--lan",
            "--label", "api", "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.ports.set");
    let ports = server.last().params["ports"].as_array().unwrap().clone();
    assert_eq!(ports.len(), 3);
    assert_eq!(ports[2]["hostPort"], json!(9090));
    assert_eq!(ports[2]["protocol"], json!("udp"));
    assert_eq!(ports[2]["exposeLan"], json!(true));
    let (code, _) = run_sock(
        &server,
        &["machine", "port", "rm", "dev", "8080", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    let last = server.last();
    let ports = last.params["ports"].as_array().unwrap();
    assert!(ports.iter().all(|p| p["hostPort"] != json!(8080)));
    let (code, _) = run_sock(
        &server,
        &[
            "machine",
            "port",
            "set",
            "dev",
            "--port",
            "3000:3000/tcp@lan",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().params["ports"][0]["hostPort"], json!(3000));
    assert_eq!(server.last().params["ports"][0]["exposeLan"], json!(true));

    // dry-run de port add/rm devolve o plano real (lista completa em ports)
    // sem chamar a mutação.
    server.clear();
    let (code, io) = run_sock(
        &server,
        &[
            "machine",
            "port",
            "add",
            "dev",
            "--host",
            "9091",
            "--guest",
            "91",
            "--udp",
            "--label",
            "plan",
            "--dry-run",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    let env = io.stdout_json().expect("dry-run add json");
    assert_eq!(env["data"]["method"], json!("machines.ports.set"));
    let planned = env["data"]["params"]["ports"]
        .as_array()
        .expect("ports no plano");
    assert_eq!(planned.len(), 3);
    assert_eq!(planned[2]["hostPort"], json!(9091));
    assert_eq!(planned[2]["guestPort"], json!(91));
    assert_eq!(planned[2]["protocol"], json!("udp"));
    assert_eq!(planned[2]["label"], json!("plan"));
    assert!(
        env["data"]["params"].get("add").is_none(),
        "plano deve usar o contrato real de ports.set: {env}"
    );
    assert!(server
        .calls()
        .iter()
        .all(|c| c.method != "machines.ports.set"));
    assert_eq!(
        server
            .calls()
            .iter()
            .filter(|c| c.method == "machines.ports.list")
            .count(),
        1
    );

    server.clear();
    let (code, io) = run_sock(
        &server,
        &[
            "machine",
            "port",
            "rm",
            "dev",
            "8080",
            "--dry-run",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    let env = io.stdout_json().expect("dry-run rm json");
    let planned = env["data"]["params"]["ports"]
        .as_array()
        .expect("ports no plano rm");
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0]["hostPort"], json!(2222));
    assert!(server
        .calls()
        .iter()
        .all(|c| c.method != "machines.ports.set"));

    // snapshots
    let (code, _) = run_sock(
        &server,
        &["machine", "snapshot", "ls", "dev", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.snapshots.list");
    let (code, _) = run_sock(
        &server,
        &["machine", "snapshot", "create", "dev", "before", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.snapshots.create");
    let (code, _) = run_sock(
        &server,
        &[
            "machine", "snapshot", "restore", "dev", "before", "--yes", "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.snapshots.restore");
    let (code, _) = run_sock(
        &server,
        &[
            "machine", "snapshot", "rm", "dev", "before", "--yes", "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.snapshots.remove");

    // export/import
    let (code, _) = run_sock(
        &server,
        &[
            "machine",
            "export",
            "dev",
            "/tmp/dev.tar.zst",
            "--force",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.export");
    let (code, _) = run_sock(
        &server,
        &[
            "machine",
            "import",
            "/tmp/dev.tar.zst",
            "--name",
            "imported",
            "--yes",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.import");
    assert_eq!(server.last().params["name"], json!("imported"));

    // exec/run/ssh one-shot
    let (code, io) = run_sock(
        &server,
        &["machine", "exec", "dev", "--json", "--", "uname", "-a"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    let env = io.stdout_json().unwrap();
    assert_eq!(env["data"]["exitCode"], json!(7));
    assert_eq!(server.last().method, "machines.exec");
    assert_eq!(server.last().params["command"], json!(["uname", "-a"]));
    let (code, io) = run_sock(&server, &["machine", "run", "dev", "--", "id"], &[]).await;
    assert_eq!(code, 7);
    assert_eq!(io.stdout, "vm-out\n");
    let (code, _io) = run_sock(
        &server,
        &["machine", "ssh", "dev", "--json", "--", "id"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.exec");
    let (code, io) = run_sock(&server, &["machine", "ssh", "dev", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "machines.ssh");
    let env = io.stdout_json().unwrap();
    assert_eq!(env["data"]["identityFile"], json!("[REDACTED]"));
    assert_eq!(env["data"]["host"], json!("127.0.0.1"));
}

#[tokio::test]
async fn system_config_event_job_audit_kube_setup_update() {
    let wait_polls = Arc::new(AtomicUsize::new(0));
    let wait_polls_handler = wait_polls.clone();
    let server = MockServer::start(move |method, params, _meta| match method {
        "system.status" => Ok(json!({"state": "ok", "daemonVersion": "0.1.8"})),
        "system.df" => Ok(json!({"totalReclaimableBytes": 123, "received": params})),
        "system.doctor" => Ok(json!({"ok": true, "checks": []})),
        "system.report" => Ok(json!({"path": "/tmp/report", "includeLogs": params["includeLogs"]})),
        "system.logs" => Ok(json!({"lines": ["linha 1", "linha 2"]})),
        "images.prune" => Ok(json!({"reclaimedBytes": 10})),
        "volumes.prune" => Ok(json!({"reclaimedBytes": 20})),
        "settings.get" => {
            if params.get("key").and_then(Value::as_str) == Some("agent.allowTools") {
                Ok(json!({"values": {"agent.allowTools": ["alpha"]}}))
            } else {
                Ok(json!({
                    "values": {
                        "network.proxy": "http://user:supersecret@proxy.local:8080",
                        "agent.mcp.enabled": true,
                        "agent.allowTools": ["alpha"]
                    },
                    "key": "network.proxy"
                }))
            }
        }
        "settings.set" => Ok(json!({
            "values": {params["key"].as_str().unwrap_or(""): params["value"].clone()},
            "key": params["key"].clone(),
            "restartRequired": false
        })),
        "settings.reset" => Ok(json!({"values": {}, "restartRequired": true})),
        "settings.schema" => Ok(json!({"schema": [{"key": "agent.policy", "type": "string", "default": "trusted"}]})),
        "events.subscribe" => Ok(json!({
            "events": [{"type": "container.start", "id": "c1"}],
            "received": params
        })),
        "operations.list" => Ok(json!({"items": [{"id": "op1", "state": "running"}], "total": 1})),
        "operations.get" => {
            let n = wait_polls_handler.fetch_add(1, Ordering::SeqCst);
            Ok(json!({
                "id": params["id"],
                "state": if n == 0 { "running" } else { "succeeded" },
                "result": {"done": true}
            }))
        }
        "operations.cancel" => Ok(json!({"id": params["id"], "cancelled": true})),
        "audit.query" => Err(RpcError::method_not_found("audit.query")),
        "audit.export" => Err(RpcError::method_not_found("audit.export")),
        "k8s.status" => Ok(json!({"state": "ready", "context": "podstack-k8s", "kubeconfigPath": "/tmp/kube.yaml"})),
        "k8s.pods.list" => Ok(json!({"items": [{"id": "pod1", "name": "web"}], "namespace": params["namespace"]})),
        "k8s.services.list" => Ok(json!({"items": [{"id": "svc1", "name": "web"}]})),
        "k8s.logs.subscribe" => Ok(json!({"lines": ["pod log"]})),
        "k8s.pod.delete" | "k8s.service.delete" => Ok(json!({"deleted": true, "params": params})),
        "k8s.context.use" => Ok(json!({"context": params["context"]})),
        "setup.status" => Ok(json!({"completed": true})),
        "setup.check" => Ok(json!({"checks": [{"id": "podman", "status": "ok"}]})),
        "setup.validate" => Ok(json!({"ok": true, "checks": []})),
        "setup.apply" => Ok(json!({"jobId": "setup-job", "state": "queued"})),
        "setup.removeDocker" => Ok(json!({"jobId": "docker-job", "state": "queued"})),
        "setup.complete" => Ok(json!({"completed": true, "skipped": params["skipped"]})),
        "setup.cancel" => Ok(json!({"cancelled": true})),
        "updates.check" => Ok(json!({
            "status": "ok",
            "currentVersion": "0.1.8",
            "latestVersion": "0.2.0",
            "updateAvailable": true
        })),
        _ => echo_handler(method, params, &Value::Null),
    })
    .await;

    // system
    let (code, io) = run_sock(&server, &["--json", "system", "status"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(io.stdout_json().unwrap()["data"]["state"], json!("ok"));
    let (code, _) = run_sock(&server, &["system", "df", "--detailed", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().params["detailed"], json!(true));
    let (code, _) = run_sock(&server, &["system", "doctor", "--deep", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().params["deep"], json!(true));
    let (code, _) = run_sock(
        &server,
        &["system", "report", "--include-logs", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().params["includeLogs"], json!(true));
    let (code, io) = run_sock(
        &server,
        &[
            "system", "logs", "--since", "7d", "--level", "warn", "--jsonl",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    let lines = io.stdout_jsonl();
    assert_eq!(lines[0]["data"]["line"], json!("linha 1"));
    assert_eq!(server.last().method, "system.logs");
    // system prune dry-run não chama RPC; execução chama ambos com --yes.
    let (code, io) = run_sock(&server, &["system", "prune", "--dry-run", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(
        io.stdout_json().unwrap()["data"]["plans"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    server.clear();
    let (code, _) = run_sock(
        &server,
        &[
            "system",
            "prune",
            "--images",
            "--volumes",
            "--yes",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    let methods: Vec<String> = server.calls().into_iter().map(|c| c.method).collect();
    assert_eq!(
        methods,
        vec!["images.prune".to_string(), "volumes.prune".to_string()]
    );

    // system logs METHOD_NOT_FOUND quando o mock não implementa.
    let server2 = MockServer::start(|method, _params, _meta| {
        if method == "system.logs" {
            Err(RpcError::method_not_found(method))
        } else {
            Ok(json!({}))
        }
    })
    .await;
    let (code, io) = run_sock(&server2, &["system", "logs", "--json"], &[]).await;
    assert_eq!(code, 1);
    assert_eq!(
        io.stdout_json().unwrap()["error"]["code"],
        json!("PODSTACK_METHOD_NOT_FOUND")
    );

    // config show/get/set/add/remove/reset/schema + redaction
    let (code, io) = run_sock(&server, &["config", "show", "--json"], &[]).await;
    assert_eq!(code, 0);
    let env = io.stdout_json().unwrap();
    assert_eq!(env["data"]["key"], json!("network.proxy"));
    let proxy = env["data"]["values"]["network.proxy"].as_str().unwrap();
    assert!(proxy.contains("[REDACTED]"), "proxy={proxy}");
    assert!(!proxy.contains("supersecret"));
    assert_eq!(env["data"]["values"]["agent.mcp.enabled"], json!(true));

    let (code, io) = run_sock(&server, &["config", "get", "network.proxy", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().params["key"], json!("network.proxy"));
    assert!(!io.stdout.contains("supersecret"));

    let (code, _) = run_sock(
        &server,
        &["config", "set", "agent.mcp.enabled", "false", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "settings.set");
    assert_eq!(server.last().params["key"], json!("agent.mcp.enabled"));
    assert_eq!(server.last().params["value"], json!(false));

    let (code, _) = run_sock(
        &server,
        &["config", "add", "agent.allowTools", "beta", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().params["value"], json!(["alpha", "beta"]));
    let (code, _) = run_sock(
        &server,
        &["config", "remove", "agent.allowTools", "alpha", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().params["value"], json!([]));
    let (code, _) = run_sock(
        &server,
        &["config", "reset", "--all", "--yes", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "settings.reset");
    let (code, io) = run_sock(&server, &["config", "schema", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(
        io.stdout_json().unwrap()["data"]["schema"][0]["key"],
        json!("agent.policy")
    );

    // events JSON e JSONL
    let (code, io) = run_sock(
        &server,
        &[
            "event",
            "subscribe",
            "--types",
            "container.start,container.stop",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    let env = io.stdout_json().unwrap();
    assert_eq!(env["data"]["events"][0]["type"], json!("container.start"));
    let call = server.last();
    assert_eq!(
        call.params["types"],
        json!(["container.start", "container.stop"])
    );
    assert_eq!(call.params["followSeconds"], json!(10));
    let (code, io) = run_sock(&server, &["events", "subscribe", "--output", "jsonl"], &[]).await;
    assert_eq!(code, 0);
    let lines = io.stdout_jsonl();
    assert_eq!(lines[0]["type"], json!("event"));
    assert_eq!(lines[0]["data"]["type"], json!("container.start"));
    assert_eq!(lines[1]["type"], json!("result"));

    // jobs list/get/wait (polling)/cancel
    let (code, _) = run_sock(&server, &["job", "ls", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "operations.list");
    let (code, _) = run_sock(&server, &["operations", "get", "op1", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "operations.get");
    wait_polls.store(0, Ordering::SeqCst);
    let (code, io) = run_sock(
        &server,
        &["job", "wait", "op1", "--timeout", "2s", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    assert_eq!(
        io.stdout_json().unwrap()["data"]["state"],
        json!("succeeded")
    );
    assert!(wait_polls.load(Ordering::SeqCst) >= 2);
    let (code, _) = run_sock(&server, &["job", "cancel", "op1", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "operations.cancel");

    // audit retorna METHOD_NOT_FOUND estável
    let (code, io) = run_sock(&server, &["audit", "ls", "--json"], &[]).await;
    assert_eq!(code, 1);
    assert_eq!(
        io.stdout_json().unwrap()["error"]["code"],
        json!("PODSTACK_METHOD_NOT_FOUND")
    );
    let (code, io) = run_sock(
        &server,
        &["audit", "export", "/tmp/audit.jsonl", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 1);
    assert_eq!(
        io.stdout_json().unwrap()["error"]["code"],
        json!("PODSTACK_METHOD_NOT_FOUND")
    );

    // kube
    let (code, _) = run_sock(&server, &["kube", "status", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "k8s.status");
    let (code, io) = run_sock(&server, &["kube", "env", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(
        io.stdout_json().unwrap()["data"]["kubeconfigPath"],
        json!("/tmp/kube.yaml")
    );
    let (code, io) = run_sock(&server, &["kube", "env"], &[]).await;
    assert_eq!(code, 0);
    assert!(io.stdout.contains("export KUBECONFIG=/tmp/kube.yaml"));
    let (code, _) = run_sock(&server, &["kube", "context", "use", "ctx2", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "k8s.context.use");
    assert_eq!(server.last().params["context"], json!("ctx2"));
    let (code, _) = run_sock(
        &server,
        &["kube", "pods", "--namespace", "default", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "k8s.pods.list");
    assert_eq!(server.last().params["namespace"], json!("default"));
    let (code, _) = run_sock(&server, &["kube", "services", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "k8s.services.list");
    let (code, io) = run_sock(
        &server,
        &["kube", "logs", "web", "--namespace", "prod", "--jsonl"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(io.stdout_jsonl()[0]["data"]["line"], json!("pod log"));
    assert_eq!(server.last().params["namespace"], json!("prod"));
    let (code, _) = run_sock(
        &server,
        &[
            "kube",
            "delete",
            "pod",
            "web",
            "--namespace",
            "prod",
            "--yes",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "k8s.pod.delete");
    assert_eq!(server.last().params["name"], json!("web"));

    // setup
    let (code, _) = run_sock(&server, &["setup", "status", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "setup.status");
    let (code, _) = run_sock(&server, &["setup", "check", "--deep", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().params["deep"], json!(true));
    let (code, _) = run_sock(&server, &["setup", "validate", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "setup.validate");
    let (code, _) = run_sock(
        &server,
        &["setup", "apply", "install-podman", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "setup.apply");
    assert_eq!(server.last().params["action"], json!("install-podman"));
    let (code, _) = run_sock(&server, &["setup", "remove-docker", "--yes", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "setup.removeDocker");
    assert_eq!(server.last().params["confirm"], json!(true));
    let (code, _) = run_sock(&server, &["setup", "complete", "--skipped", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().params["skipped"], json!(true));
    let (code, _) = run_sock(&server, &["setup", "cancel", "j1", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(server.last().method, "setup.cancel");

    // update check: exit 3 quando há atualização, envelope ok.
    let (code, io) = run_sock(&server, &["update", "check", "--json"], &[]).await;
    assert_eq!(code, 3);
    let env = io.stdout_json().unwrap();
    assert_eq!(env["ok"], json!(true));
    assert_eq!(env["data"]["updateAvailable"], json!(true));
    assert_eq!(server.last().method, "updates.check");
    assert_eq!(server.last().params["force"], json!(true));
}

#[tokio::test]
async fn context_local_commands_and_socket_selection() {
    let _env = ENV_LOCK.write().await;
    let _saved = EnvGuard::capture(&["PODSTACK_CONTEXT_FILE"]);
    let server = MockServer::start(|method, params, _meta| {
        if method == "system.hello" {
            Ok(json!({"apiVersion": 1, "daemonVersion": "0.1.8", "echo": params}))
        } else if method == "containers.list" {
            Ok(json!({"items": [{"id": "ctx-container"}], "total": 1}))
        } else {
            Ok(json!({}))
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let contexts_file = dir.path().join("contexts.json");
    std::env::set_var("PODSTACK_CONTEXT_FILE", &contexts_file);

    let (code, io) = run_local_unlocked(&["context", "ls", "--json"], &[]).await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    let env = io.stdout_json().unwrap();
    assert_eq!(env["data"]["current"], json!("default"));
    assert_eq!(env["data"]["items"][0]["name"], json!("default"));

    let socket_str = server.socket().to_string_lossy().into_owned();
    let (code, io) = run_local_unlocked(
        &["context", "use", "dev", "--socket", &socket_str, "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    assert_eq!(io.stdout_json().unwrap()["data"]["current"], json!("dev"));
    let metadata = std::fs::metadata(&contexts_file).unwrap();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(metadata.permissions().mode() & 0o777, 0o600);

    let (code, io) = run_local_unlocked(&["context", "get", "dev", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(
        io.stdout_json().unwrap()["data"]["socket"],
        json!(socket_str)
    );
    let (code, io) = run_local_unlocked(&["context", "ls", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert_eq!(io.stdout_json().unwrap()["data"]["current"], json!("dev"));

    // context test usa o socket do contexto (sem --socket).
    let (code, io) = run_local_unlocked(&["context", "test", "dev", "--json"], &[]).await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    assert_eq!(io.stdout_json().unwrap()["data"]["apiVersion"], json!(1));

    // Comando normal usa o contexto corrente (socket do dev).
    let (code, io) = run_local_unlocked(&["container", "ls", "--json"], &[]).await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    assert_eq!(
        io.stdout_json().unwrap()["data"]["items"][0]["id"],
        json!("ctx-container")
    );

    // --context explícito e contexto ausente.
    let (code, _io) =
        run_local_unlocked(&["--context", "dev", "system", "hello", "--json"], &[]).await;
    assert_eq!(code, 2); // system hello não é comando do CLI
    let (code, io) = run_local_unlocked(&["context", "get", "nope", "--json"], &[]).await;
    assert_eq!(code, 4);
    assert_eq!(
        io.stdout_json().unwrap()["error"]["code"],
        json!("PODSTACK_NOT_FOUND")
    );
    let (code, io) =
        run_local_unlocked(&["--context", "nope", "container", "ls", "--json"], &[]).await;
    assert_eq!(code, 4);
    assert_eq!(
        io.stdout_json().unwrap()["error"]["code"],
        json!("PODSTACK_NOT_FOUND")
    );

    // dry-run em context use não grava.
    let before = std::fs::read_to_string(&contexts_file).unwrap();
    let (code, io) = run_local_unlocked(
        &[
            "context",
            "use",
            "other",
            "--socket",
            "/tmp/x.sock",
            "--dry-run",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(io.stdout_json().unwrap()["data"]["dryRun"], json!(true));
    assert_eq!(std::fs::read_to_string(&contexts_file).unwrap(), before);
}

#[tokio::test]
async fn redaction_inspect_errors_and_human_max_output() {
    let server = MockServer::start(|method, _params, _meta| match method {
        "containers.inspect" => Ok(json!({
            "id": "web",
            "json": {
                "Config": {
                    "Env": ["PASSWORD=super-secret", "NORMAL=ok"],
                    "Labels": {"api_token": "tok-123", "app": "web"},
                    "Authorization": "Bearer abcdef"
                }
            }
        })),
        "containers.get" => Err(RpcError::with_data(
            podstack_protocol::codes::PODSTACK_NOT_FOUND,
            "falhou com token=segredo123",
            json!({"detail": "password=abc", "remediation": "tente http://u:pw@host/x"}),
        )),
        "containers.list" => Ok(json!({
            "items": [
                {"id": "a", "name": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
                {"id": "b", "name": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}
            ],
            "total": 2
        })),
        "containers.exec" => Ok(json!({
            "exitCode": 0,
            "stdout": "token=abc123\n",
            "stderr": ""
        })),
        _ => Ok(json!({})),
    })
    .await;

    let (code, io) = run_sock(&server, &["container", "inspect", "web", "--json"], &[]).await;
    assert_eq!(code, 0);
    assert!(!io.stdout.contains("super-secret"));
    assert!(!io.stdout.contains("tok-123"));
    assert!(!io.stdout.contains("Bearer abcdef"));
    assert!(io.stdout.contains("[REDACTED]"));
    assert!(io.stdout.contains("NORMAL=ok"));

    let (code, io) = run_sock(&server, &["container", "get", "web", "--json"], &[]).await;
    assert_eq!(code, 4);
    assert!(!io.stdout.contains("segredo123"));
    assert!(!io.stdout.contains("abc"));
    assert!(!io.stdout.contains("pw"));
    assert!(io.stdout.contains("[REDACTED]"));

    let (code, io) = run_sock(
        &server,
        &["container", "exec", "web", "--json", "--", "env"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    assert!(!io.stdout.contains("abc123"));
    assert!(io.stdout.contains("[REDACTED]"));

    // max-output em modo humano.
    let (code, io) = run_sock(&server, &["--max-output", "80", "container", "ls"], &[]).await;
    assert_eq!(code, 0);
    assert!(
        io.stdout.contains("[output truncated]"),
        "stdout={}",
        io.stdout
    );
    assert!(io.stdout.len() <= 140);
}

#[tokio::test]
async fn retries_only_for_reads_and_idempotency_key_allows_mutation_retry() {
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_handler = calls.clone();
    let server = MockServer::start(move |method, params, _meta| {
        let n = calls_handler.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            return Err(RpcError::timeout("transitório"));
        }
        Ok(json!({"method": method, "params": params, "ok": true}))
    })
    .await;

    // Mutação sem chave: --retries não reenvia.
    let (code, io) = run_sock(
        &server,
        &["--retries", "2", "container", "pause", "web", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 8, "stderr={}", io.stderr);
    assert_eq!(server.calls().len(), 1);

    // Mutação com chave de idempotência reenvia.
    server.clear();
    calls.store(0, Ordering::SeqCst);
    let (code, io) = run_sock(
        &server,
        &[
            "--retries",
            "1",
            "--idempotency-key",
            "k1",
            "container",
            "pause",
            "web",
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    assert_eq!(server.calls().len(), 2);
    assert_eq!(server.last().params["idempotencyKey"], json!("k1"));
}

#[tokio::test]
async fn global_parse_errors_keep_format_and_stream_shapes() {
    let server = MockServer::start(|method, params, _meta| match method {
        "containers.logs.subscribe" => Ok(json!({
            "events": [{"stream": "stderr", "line": "e1"}]
        })),
        "containers.stats.subscribe" => Ok(json!({
            "samples": [{"cpuPercent": 1.0}]
        })),
        "machines.files.download" => Ok(json!({
            "ok": true,
            "destination": params["destination"]
        })),
        "audit.export" => Ok(json!({"path": params["path"]})),
        _ => echo_handler(method, params, &Value::Null),
    })
    .await;

    // Erro de parsing de global ainda respeita --json e --lang já presentes.
    let (code, io) = run_sock(
        &server,
        &["--json", "--timeout", "bad", "system", "status"],
        &[],
    )
    .await;
    assert_eq!(code, 2);
    let env = io.stdout_json().expect("json error envelope");
    assert_eq!(env["ok"], json!(false));
    assert_eq!(env["error"]["exitCode"], json!(2));
    assert!(io.stderr.is_empty());

    let (code, io) = run_sock(
        &server,
        &["--lang", "en-US", "--timeout", "bad", "system", "status"],
        &[],
    )
    .await;
    assert_eq!(code, 2);
    assert!(
        io.stderr.contains("invalid duration"),
        "stderr={}",
        io.stderr
    );

    // Streams toleram respostas {events}/{samples} além de {lines}/{items}.
    let (code, io) = run_sock(&server, &["container", "logs", "web", "--jsonl"], &[]).await;
    assert_eq!(code, 0);
    let lines = io.stdout_jsonl();
    assert_eq!(lines[0]["type"], json!("event"));
    assert_eq!(lines[0]["stream"], json!("stderr"));
    assert_eq!(lines[0]["data"]["line"], json!("e1"));

    let (code, io) = run_sock(
        &server,
        &["container", "stats", "web", "--once", "--jsonl"],
        &[],
    )
    .await;
    assert_eq!(code, 0);
    let lines = io.stdout_jsonl();
    assert_eq!(lines[0]["type"], json!("event"));
    assert_eq!(lines[0]["data"]["cpuPercent"], json!(1.0));

    // --output deixa de ser global quando o valor não é um formato conhecido.
    let (code, io) = run_sock(
        &server,
        &[
            "machine", "files", "download", "dev", "/remote", "--output", "./local", "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    let env = io.stdout_json().unwrap();
    assert_eq!(env["ok"], json!(true));
    assert_eq!(server.last().method, "machines.files.download");
    assert_eq!(server.last().params["destination"], json!("./local"));

    let (code, io) = run_sock(
        &server,
        &["audit", "export", "--output", "/tmp/a.jsonl", "--json"],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stderr={}", io.stderr);
    assert_eq!(server.last().method, "audit.export");
    assert_eq!(server.last().params["path"], json!("/tmp/a.jsonl"));
}

#[tokio::test]
async fn agent_handshake_is_sent_on_authenticated_connection() {
    use std::os::unix::fs::PermissionsExt;

    let _env = ENV_LOCK.write().await;
    let _saved = EnvGuard::capture(&[
        "PODSTACK_AGENT_TOKEN_FILE",
        "PODSTACK_AGENT_TOKEN",
        "PODSTACK_MCP_CLIENT",
    ]);
    let dir = tempfile::tempdir().unwrap();
    let token_path = dir.path().join("token");
    let token = "tok-b6-secret-123";
    std::fs::write(&token_path, format!("{token}\n")).unwrap();
    std::fs::set_permissions(&token_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::env::set_var("PODSTACK_AGENT_TOKEN_FILE", &token_path);
    std::env::remove_var("PODSTACK_AGENT_TOKEN");
    std::env::remove_var("PODSTACK_MCP_CLIENT");

    // (a) agent.sock exige agent.hello antes de qualquer método.
    let expected = token.to_string();
    let authenticated = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let authenticated_handler = authenticated.clone();
    let agent = MockServer::start(move |method, params, _meta| {
        if method == "agent.hello" {
            if params["token"].as_str() != Some(expected.as_str()) {
                return Err(RpcError::permission_denied("token de cliente inválido"));
            }
            authenticated_handler.store(true, Ordering::SeqCst);
            return Ok(json!({"clientId": "cli_test", "policy": {}}));
        }
        if !authenticated_handler.load(Ordering::SeqCst) {
            return Err(RpcError::permission_denied(
                "conexão de agente exige agent.hello com token válido",
            ));
        }
        Ok(json!({"state": "ok"}))
    })
    .await;

    let (code, io) = run_sock_unlocked(&agent, &["system", "status", "--json"], &[]).await;
    assert_eq!(code, 0, "stderr={} stdout={}", io.stderr, io.stdout);
    let env = io.stdout_json().expect("envelope JSON");
    assert_eq!(env["ok"], json!(true));
    assert_eq!(env["data"]["state"], json!("ok"));

    let calls = agent.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].method, "agent.hello");
    assert_eq!(calls[0].params["token"], json!(token));
    assert_eq!(calls[0].params["client"], json!("podstack-cli"));
    assert_eq!(calls[0].params["version"], json!("0.1.8"));
    assert!(calls[0].params["pid"].as_u64().is_some());
    assert_eq!(calls[0].meta["agentToken"], json!(token));
    assert_eq!(calls[1].method, "system.status");

    // (b) socket de controle sem agent.hello (METHOD_NOT_FOUND) segue funcionando.
    let control = MockServer::start(|method, _params, _meta| match method {
        "agent.hello" => Err(RpcError::method_not_found("agent.hello")),
        _ => Ok(json!({"state": "ok"})),
    })
    .await;
    let (code, io) = run_sock_unlocked(&control, &["system", "status", "--json"], &[]).await;
    assert_eq!(code, 0, "stderr={} stdout={}", io.stderr, io.stdout);
    assert_eq!(io.stdout_json().unwrap()["ok"], json!(true));
    let calls = control.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].method, "agent.hello");
    assert_eq!(calls[1].method, "system.status");

    // (c) token inválido falha no handshake com erro claro e sem vazar o token.
    let invalid = MockServer::start(|method, _params, _meta| match method {
        "agent.hello" => Err(RpcError::permission_denied("token de cliente inválido")),
        _ => Ok(json!({"state": "ok"})),
    })
    .await;
    let (code, io) = run_sock_unlocked(&invalid, &["system", "status", "--json"], &[]).await;
    assert_eq!(code, 6, "stderr={} stdout={}", io.stderr, io.stdout);
    let env = io.stdout_json().expect("envelope JSON de erro");
    assert_eq!(env["ok"], json!(false));
    assert_eq!(env["error"]["code"], json!("PODSTACK_PERMISSION_DENIED"));
    assert!(!io.stdout.contains(token), "stdout vazou token");
    assert!(!io.stderr.contains(token), "stderr vazou token");
    let calls = invalid.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].method, "agent.hello");
}

#[tokio::test]
async fn machine_create_user_data_agent_mode_enforces_allowed_roots() {
    let _env = ENV_LOCK.write().await;
    let _saved = EnvGuard::capture(&["PODSTACK_CAPABILITY", "XDG_CONFIG_HOME"]);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("allowed");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let inside = root.join("cloud.yaml");
    std::fs::write(&inside, "#cloud-config\npackages: []\n").unwrap();
    let outside_file = outside.join("secret.yaml");
    std::fs::write(&outside_file, "#cloud-config\nsecret: true\n").unwrap();
    let symlink_escape = root.join("escape.yaml");
    std::os::unix::fs::symlink(&outside_file, &symlink_escape).unwrap();
    let missing = root.join("missing.yaml");

    let config_home = dir.path().join("config");
    let config_dir = config_home.join("podstack");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(
        config_dir.join("config.json"),
        serde_json::to_vec(&json!({
            "agent.allowedLocalPaths": [root.to_string_lossy()]
        }))
        .unwrap(),
    )
    .unwrap();

    std::env::set_var("PODSTACK_CAPABILITY", "machines.create");
    std::env::set_var("XDG_CONFIG_HOME", &config_home);

    let server = MockServer::start(echo_handler).await;

    let (code, io) = run_sock_unlocked(
        &server,
        &[
            "machine",
            "create",
            "ubuntu",
            "agent-ud",
            "--user-data",
            inside.to_str().unwrap(),
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 0, "stderr={} stdout={}", io.stderr, io.stdout);
    let call = server
        .calls()
        .into_iter()
        .rev()
        .find(|c| c.method == "machines.create")
        .expect("machines.create");
    assert_eq!(
        call.params["userData"],
        json!("#cloud-config\npackages: []\n")
    );

    for bad in [&outside_file, &symlink_escape] {
        server.clear();
        let (code, io) = run_sock_unlocked(
            &server,
            &[
                "machine",
                "create",
                "ubuntu",
                "agent-ud-bad",
                "--user-data",
                bad.to_str().unwrap(),
                "--json",
            ],
            &[],
        )
        .await;
        assert_eq!(
            code,
            6,
            "{}: stderr={} stdout={}",
            bad.display(),
            io.stderr,
            io.stdout
        );
        assert!(
            io.stdout.contains("PODSTACK_PERMISSION_DENIED"),
            "{}",
            io.stdout
        );
        assert!(server.calls().iter().all(|c| c.method != "machines.create"));
    }

    // traversal relativo escapando da raiz
    let traversal = format!("{}/../outside/secret.yaml", root.display());
    server.clear();
    let (code, io) = run_sock_unlocked(
        &server,
        &[
            "machine",
            "create",
            "ubuntu",
            "agent-ud-trav",
            "--user-data",
            &traversal,
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 6, "stderr={} stdout={}", io.stderr, io.stdout);
    assert!(io.stdout.contains("PODSTACK_PERMISSION_DENIED"));
    assert!(server.calls().iter().all(|c| c.method != "machines.create"));

    // arquivo ausente dentro da raiz: erro de parâmetro local, sem RPC
    server.clear();
    let (code, io) = run_sock_unlocked(
        &server,
        &[
            "machine",
            "create",
            "ubuntu",
            "agent-ud-missing",
            "--user-data",
            missing.to_str().unwrap(),
            "--json",
        ],
        &[],
    )
    .await;
    assert_eq!(code, 2, "stderr={} stdout={}", io.stderr, io.stdout);
    assert!(server.calls().iter().all(|c| c.method != "machines.create"));
}

#[tokio::test]
async fn raw_is_rejected_and_max_output_fits_small_caps_and_utf8() {
    let server = MockServer::start(|method, _params, _meta| match method {
        "containers.list" => Ok(json!({
            "items": [
                {"id": "ç-1", "name": "coração-ção-ação-".repeat(80)},
                {"id": "ç-2", "name": "ação-".repeat(120)}
            ],
            "total": 2
        })),
        _ => Ok(json!({})),
    })
    .await;

    // --raw não é mais aceito silenciosamente como no-op.
    server.clear();
    let (code, io) = run_sock(&server, &["container", "ls", "--raw", "--json"], &[]).await;
    assert_eq!(code, 2, "stdout={} stderr={}", io.stdout, io.stderr);
    let env = io.stdout_json().expect("json error envelope");
    assert_eq!(env["ok"], json!(false));
    assert_eq!(env["error"]["code"], json!("PODSTACK_INVALID_PARAMS"));
    assert!(env["error"]["message"].as_str().unwrap().contains("--raw"));
    assert!(server.calls().is_empty(), "não deve chamar o daemon");
    let (code, io) = run_sock(&server, &["--raw", "container", "ls"], &[]).await;
    assert_eq!(code, 2);
    assert!(io.stderr.contains("--raw"), "stderr={}", io.stderr);
    assert!(io.stdout.is_empty());

    // caps pequenos: stdout total (incluindo \n) <= cap e JSON válido/UTF-8.
    for (raw_cap, cap) in [("50", 50usize), ("100", 100), ("1KiB", 1024)] {
        let (code, io) = run_sock(
            &server,
            &["--json", "--max-output", raw_cap, "container", "ls"],
            &[],
        )
        .await;
        assert_eq!(code, 0, "cap={raw_cap} stderr={}", io.stderr);
        assert!(
            io.stdout.len() <= cap,
            "cap={cap} len={} stdout={}",
            io.stdout.len(),
            io.stdout
        );
        let env: Value = serde_json::from_str(io.stdout.trim()).expect("JSON válido no cap");
        assert_eq!(env["ok"], json!(true), "cap={raw_cap} env={env}");
        let truncated = env["truncated"] == json!(true)
            || env["meta"]["truncated"] == json!(true)
            || env["data"]["truncated"] == json!(true);
        assert!(truncated, "cap={raw_cap} sem truncamento: {env}");
        assert!(io.stdout.is_char_boundary(io.stdout.len()));
    }

    // JSONL com cap pequeno também respeita o limite total. Quando o cap não
    // cabe nem a linha estrutural mínima (api/type/seq/ts/ok), falha claro.
    let (code, io) = run_sock(
        &server,
        &["--jsonl", "--max-output", "50", "container", "ls"],
        &[],
    )
    .await;
    assert_eq!(code, 2, "jsonl cap=50 stderr={}", io.stderr);
    assert!(io.stdout.len() <= 50, "stdout={}", io.stdout);
    assert!(io.stdout.is_empty(), "stdout={}", io.stdout);
    assert!(io.stderr.contains("--max-output"), "stderr={}", io.stderr);

    for (raw_cap, cap) in [("100", 100usize), ("1KiB", 1024)] {
        let (code, io) = run_sock(
            &server,
            &["--jsonl", "--max-output", raw_cap, "container", "ls"],
            &[],
        )
        .await;
        assert_eq!(code, 0, "jsonl cap={raw_cap} stderr={}", io.stderr);
        assert!(
            io.stdout.len() <= cap,
            "jsonl cap={cap} len={} stdout={}",
            io.stdout.len(),
            io.stdout
        );
        let lines: Vec<Value> = io
            .stdout
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).expect("linha JSONL válida"))
            .collect();
        assert!(!lines.is_empty(), "jsonl cap={cap} sem linhas");
        let result = lines
            .iter()
            .find(|line| line["type"] == json!("result"))
            .expect("linha type=result no cap pequeno");
        assert_eq!(result["api"], json!(1), "cap={cap} result={result}");
        assert_eq!(result["seq"], json!(1), "cap={cap} result={result}");
        assert!(result["ts"].as_str().is_some(), "cap={cap} result={result}");
        assert_eq!(result["ok"], json!(true), "cap={cap} result={result}");
        assert_eq!(
            result["truncated"],
            json!(true),
            "cap={cap} result={result}"
        );
    }

    // --max-output também limita o envelope de erro no stdout.
    for (raw_cap, cap) in [("50", 50usize), ("200", 200usize)] {
        let (code, io) = run_sock(
            &server,
            &[
                "--json",
                "--max-output",
                raw_cap,
                "container",
                "ls",
                "--raw",
            ],
            &[],
        )
        .await;
        assert_eq!(
            code, 2,
            "cap={raw_cap} stdout={} stderr={}",
            io.stdout, io.stderr
        );
        assert!(
            io.stdout.len() <= cap,
            "erro cap={cap} len={} stdout={}",
            io.stdout.len(),
            io.stdout
        );
        let env: Value = serde_json::from_str(io.stdout.trim()).expect("erro JSON válido");
        assert_eq!(env["ok"], json!(false), "cap={raw_cap} env={env}");
        assert_eq!(env["truncated"], json!(true), "cap={raw_cap} env={env}");
        if cap >= 200 {
            assert_eq!(env["api"], json!(1), "cap={raw_cap} env={env}");
            assert_eq!(
                env["error"]["code"],
                json!("PODSTACK_INVALID_PARAMS"),
                "cap={raw_cap} env={env}"
            );
            assert!(env["error"]["message"].as_str().is_some());
        }
    }
    // JSONL de erro com cap suficiente preserva campos estruturais e essenciais.
    let (code, io) = run_sock(
        &server,
        &["--jsonl", "--max-output", "220", "container", "ls", "--raw"],
        &[],
    )
    .await;
    assert_eq!(code, 2, "stdout={} stderr={}", io.stdout, io.stderr);
    assert!(io.stdout.len() <= 220, "stdout={}", io.stdout);
    let err_line: Value = serde_json::from_str(io.stdout.trim()).expect("jsonl erro válido");
    assert_eq!(err_line["api"], json!(1));
    assert_eq!(err_line["type"], json!("error"));
    assert_eq!(err_line["seq"], json!(1));
    assert!(err_line["ts"].as_str().is_some());
    assert_eq!(err_line["ok"], json!(false));
    assert_eq!(err_line["error"]["code"], json!("PODSTACK_INVALID_PARAMS"));
    assert_eq!(err_line["truncated"], json!(true));
}

#[tokio::test]
async fn mcp_client_label_reaches_agent_hello_meta_and_audit_identity() {
    use std::os::unix::fs::PermissionsExt;

    let _env = ENV_LOCK.write().await;
    let _saved = EnvGuard::capture(&[
        "PODSTACK_AGENT_TOKEN_FILE",
        "PODSTACK_AGENT_TOKEN",
        "PODSTACK_MCP_CLIENT",
    ]);
    let dir = tempfile::tempdir().unwrap();
    let token_path = dir.path().join("token");
    let token = "tok-label-secret";
    std::fs::write(&token_path, format!("{token}\n")).unwrap();
    std::fs::set_permissions(&token_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::env::set_var("PODSTACK_AGENT_TOKEN_FILE", &token_path);
    std::env::remove_var("PODSTACK_AGENT_TOKEN");
    std::env::set_var("PODSTACK_MCP_CLIENT", "claude-code");

    let server = MockServer::start(|method, _params, _meta| match method {
        "agent.hello" => Ok(json!({"clientId": "claude-code", "policy": {}})),
        "system.status" => Ok(json!({"state": "ok"})),
        _ => Ok(json!({})),
    })
    .await;

    let (code, io) = run_sock_unlocked(&server, &["system", "status", "--json"], &[]).await;
    assert_eq!(code, 0, "stderr={} stdout={}", io.stderr, io.stdout);
    let calls = server.calls();
    assert!(calls.len() >= 2);
    assert_eq!(calls[0].method, "agent.hello");
    assert_eq!(calls[0].params["client"], json!("claude-code"));
    assert_eq!(calls[0].meta["client"], json!("claude-code"));
    assert_eq!(calls[0].meta["clientInfo"]["name"], json!("claude-code"));
    assert_eq!(calls[1].meta["client"], json!("claude-code"));
    assert_eq!(calls[1].meta["clientInfo"]["name"], json!("claude-code"));
}
