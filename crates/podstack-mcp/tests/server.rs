// SPDX-License-Identifier: GPL-3.0-or-later
//! Testes do servidor MCP: eras 2026-07-28/legado, tools/list, tools/call,
//! validação, erro de domínio, subprocesso com env_clear e progresso.

use podstack_mcp::server::McpServer;
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex;

/// Serializa testes que alteram variáveis de ambiente do processo.
static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn resp_for(messages: &[Value], id: i64) -> &Value {
    messages
        .iter()
        .find(|m| m.get("id") == Some(&json!(id)))
        .unwrap_or_else(|| panic!("sem resposta para id {id}: {messages:?}"))
}

#[tokio::test]
async fn protocol_eras_discover_initialize_ping_and_errors() {
    let mut server = McpServer::new("claude-code", Some("in-process"));

    // JSON malformado → -32700
    let out = server.handle_line("{nao-json").await;
    assert_eq!(out[0]["error"]["code"], json!(-32700));
    // não-objeto → -32600
    let out = server.handle_line("[1,2]").await;
    assert_eq!(out[0]["error"]["code"], json!(-32600));
    // método ausente → -32600
    let out = server.handle_line(r#"{"jsonrpc":"2.0","id":1}"#).await;
    assert_eq!(out[0]["error"]["code"], json!(-32600));
    // método desconhecido → -32601
    let out = server
        .handle_line(r#"{"jsonrpc":"2.0","id":2,"method":"nope"}"#)
        .await;
    assert_eq!(out[0]["error"]["code"], json!(-32601));

    // notificação não responde
    let out = server
        .handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
        .await;
    assert!(out.is_empty());

    // server/discover (2026-07-28)
    let out = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":3,"method":"server/discover","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}}"#,
        )
        .await;
    let result = &resp_for(&out, 3)["result"];
    assert_eq!(result["serverInfo"]["name"], json!("podstack"));
    assert_eq!(
        result["serverInfo"]["version"],
        json!(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(result["resultType"], json!("complete"));
    let versions = result["protocolVersions"].as_array().unwrap();
    assert!(versions.contains(&json!("2026-07-28")));
    assert!(versions.contains(&json!("2025-11-25")));
    assert!(versions.contains(&json!("2025-06-18")));
    assert!(result["capabilities"]["tools"].is_object());
    assert!(result["instructions"]
        .as_str()
        .unwrap()
        .contains("não confiáveis"));
    assert_eq!(
        result["_meta"]["io.modelcontextprotocol/protocolVersion"],
        json!("2026-07-28")
    );
    assert!(result["_meta"]["podstack/capabilitiesDigest"]
        .as_str()
        .unwrap()
        .starts_with("sha256:"));

    // initialize legado negocia versão
    let out = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":4,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
        )
        .await;
    let result = &resp_for(&out, 4)["result"];
    assert_eq!(result["protocolVersion"], json!("2025-06-18"));
    assert!(result["capabilities"]["tools"].is_object());
    assert_eq!(result["serverInfo"]["name"], json!("podstack"));

    // ping
    let out = server
        .handle_line(r#"{"jsonrpc":"2.0","id":5,"method":"ping"}"#)
        .await;
    assert_eq!(resp_for(&out, 5)["result"]["resultType"], json!("complete"));
}

#[tokio::test]
async fn tools_list_has_69_deterministic_tools() {
    let mut server = McpServer::new("test", Some("in-process"));
    let line = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#;
    let out = server.handle_line(line).await;
    let result = &resp_for(&out, 1)["result"];
    assert_eq!(result["resultType"], json!("complete"));
    assert_eq!(result["tools"].as_array().unwrap().len(), 69);
    assert_eq!(result["ttlMs"], json!(300000));
    assert_eq!(result["cacheScope"], json!("session"));
    assert!(result["_meta"]["podstack/capabilitiesDigest"]
        .as_str()
        .unwrap()
        .starts_with("sha256:"));
    let first = result["tools"].clone();
    let out2 = server.handle_line(line).await;
    let second = &resp_for(&out2, 1)["result"]["tools"];
    assert_eq!(&first, second);
    assert_eq!(first[0]["name"], json!("podstack_status"));
    assert_eq!(first[69 - 1]["name"], json!("podstack_images_build"));
}

#[tokio::test]
async fn tools_call_validation_unknown_tool_and_stub_error() {
    let mut server = McpServer::new("test", Some("in-process"));

    // tool desconhecida → erro JSON-RPC -32602
    let out = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"podstack_nao_existe","arguments":{}}}"#,
        )
        .await;
    assert_eq!(out[0]["error"]["code"], json!(-32602));
    assert!(out[0].get("result").is_none());

    // sem name → -32602
    let out = server
        .handle_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{}}"#)
        .await;
    assert_eq!(out[0]["error"]["code"], json!(-32602));

    // campo extra → isError true + PODSTACK_INVALID_PARAMS
    let out = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"podstack_containers_list","arguments":{"extra":1}}}"#,
        )
        .await;
    let result = &resp_for(&out, 3)["result"];
    assert_eq!(result["isError"], json!(true));
    assert_eq!(
        result["structuredContent"]["code"],
        json!("PODSTACK_INVALID_PARAMS")
    );
    for key in ["code", "message", "detail", "remediation", "retryable"] {
        assert!(
            result["structuredContent"].get(key).is_some(),
            "falta {key}"
        );
    }
    assert_eq!(result["structuredContent"]["retryable"], json!(false));
    assert_eq!(result["content"][0]["type"], json!("text"));
    let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(&text, &result["structuredContent"]);

    // tipo errado
    let out = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"podstack_containers_remove","arguments":{"targets":"api"}}}"#,
        )
        .await;
    assert_eq!(
        resp_for(&out, 4)["result"]["structuredContent"]["code"],
        json!("PODSTACK_INVALID_PARAMS")
    );

    // prune sem confirm
    let out = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"podstack_images_prune","arguments":{}}}"#,
        )
        .await;
    assert_eq!(resp_for(&out, 5)["result"]["isError"], json!(true));

    // argumentos válidos: CLI stub (NOT_IMPLEMENTED) ou engine/daemon ausente
    // (ENGINE_UNAVAILABLE/DAEMON_UNAVAILABLE) → isError true com erro estável
    let out = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"podstack_containers_list","arguments":{"all":true}}}"#,
        )
        .await;
    let result = &resp_for(&out, 6)["result"];
    if result["isError"] == json!(true) {
        let code = result["structuredContent"]["code"]
            .as_str()
            .unwrap_or_default();
        assert!(
            matches!(
                code,
                "PODSTACK_NOT_IMPLEMENTED"
                    | "PODSTACK_ENGINE_UNAVAILABLE"
                    | "PODSTACK_DAEMON_UNAVAILABLE"
            ),
            "código de erro inesperado: {code}"
        );
        assert!(result["structuredContent"].get("remediation").is_some());
        assert!(
            result["structuredContent"]["detail"].is_object()
                || result["structuredContent"]["detail"].is_null()
        );
        let text: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(&text, &result["structuredContent"]);
    } else {
        // Se um daemon real responder, o envelope de sucesso continua válido.
        assert_eq!(result["structuredContent"]["ok"], json!(true));
    }

    // arguments ausente equivale a {} (status não precisa de args, mas stub falha)
    let out = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"podstack_status","arguments":null}}"#,
        )
        .await;
    assert_eq!(resp_for(&out, 7)["result"]["isError"], json!(true));
}

fn write_script(dir: &std::path::Path, body: &str) -> std::path::PathBuf {
    let path = dir.join("fake-podstack.sh");
    std::fs::write(&path, body).expect("script");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

#[tokio::test]
async fn subprocess_mode_env_clear_success_long_operation_streaming_and_progress() {
    let _env = ENV_LOCK.lock().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let script = write_script(
        dir.path(),
        r#"#!/bin/sh
if [ "$PODSTACK_CAPABILITY" = "images.pull" ]; then
  printf '{"api":1,"ok":true,"data":{"jobId":"j-1"}}\n'
  exit 0
fi
if [ "$PODSTACK_CAPABILITY" = "images.build" ]; then
  printf '{"api":1,"ok":true,"data":{"buildId":"b-1","status":"done"}}\n'
  exit 0
fi
if [ "$PODSTACK_CAPABILITY" = "containers.logs" ]; then
  printf '{"api":1,"type":"progress","message":"linha 1"}\n'
  printf '{"api":1,"type":"progress","message":"linha 2"}\n'
  printf '{"api":1,"ok":true,"data":{"lines":["l1","l2","l3","l4","l5"]}}\n'
  exit 0
fi
printf '{"api":1,"ok":true,"data":{"cap":"%s","leak":"%s","noInput":"%s","output":"%s","socket":"%s","client":"%s"}}\n' "$PODSTACK_CAPABILITY" "$PODSTACK_SENTINEL" "$PODSTACK_NO_INPUT" "$PODSTACK_OUTPUT" "$PODSTACK_SOCKET" "$PODSTACK_MCP_CLIENT"
"#,
    );
    // Variáveis de ambiente do processo de teste (usadas só neste teste).
    let prev_bin = std::env::var_os("PODSTACK_MCP_BIN");
    let prev_sentinel = std::env::var_os("PODSTACK_SENTINEL");
    let prev_token = std::env::var_os("PODSTACK_AGENT_TOKEN_FILE");
    let prev_socket = std::env::var_os("PODSTACK_SOCKET");
    let prev_agent_socket = std::env::var_os("PODSTACK_AGENT_SOCKET");
    let expected_agent_socket = dir.path().join("agent.sock");
    std::env::set_var("PODSTACK_MCP_BIN", &script);
    std::env::set_var("PODSTACK_SENTINEL", "LEAK_SHOULD_NOT_PASS");
    std::env::set_var(
        "PODSTACK_AGENT_TOKEN_FILE",
        dir.path().join("nao-existe.token"),
    );
    std::env::set_var("PODSTACK_SOCKET", dir.path().join("control.sock"));
    std::env::set_var("PODSTACK_AGENT_SOCKET", &expected_agent_socket);

    let mut server = McpServer::new("test", Some("subprocess"));

    // sucesso + env_clear: sentinel não herda; capability/no-input/output presentes
    let out = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"podstack_containers_list","arguments":{"all":true}}}"#,
        )
        .await;
    let result = &resp_for(&out, 1)["result"];
    assert_eq!(result["isError"], json!(false));
    let envelope = &result["structuredContent"];
    assert_eq!(envelope["api"], json!(1));
    assert_eq!(envelope["ok"], json!(true));
    assert_eq!(envelope["data"]["cap"], json!("containers.list"));
    assert_eq!(envelope["data"]["leak"], json!(""));
    assert_eq!(envelope["data"]["noInput"], json!("1"));
    assert_eq!(envelope["data"]["output"], json!("json"));
    assert_eq!(
        envelope["data"]["socket"],
        json!(expected_agent_socket.to_string_lossy())
    );
    assert_eq!(envelope["data"]["client"], json!("test"));
    let text = result["content"][0]["text"].as_str().unwrap();
    assert_eq!(text, serde_json::to_string(envelope).unwrap());

    // operação longa: jobId → operationId/state
    let out = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"podstack_images_pull","arguments":{"reference":"nginx:alpine"}}}"#,
        )
        .await;
    let data = &resp_for(&out, 2)["result"]["structuredContent"]["data"];
    assert_eq!(data["jobId"], json!("j-1"));
    assert_eq!(data["operationId"], json!("j-1"));
    assert_eq!(data["state"], json!("running"));

    // Tool longa síncrona sem jobId/operationId do daemon não cria operação fake.
    let out = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"podstack_images_build","arguments":{"contextDir":"/tmp/app","tag":"local/app:dev"}}}"#,
        )
        .await;
    let data = &resp_for(&out, 8)["result"]["structuredContent"]["data"];
    assert_eq!(data["buildId"], json!("b-1"));
    assert!(data.get("operationId").is_none(), "data={data}");
    assert!(data.get("jobId").is_none(), "data={data}");

    // streaming bounded + progresso: 5 linhas com maxLines 2 → mantém 2, dropped 3, truncated
    let out = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"podstack_containers_logs","arguments":{"id":"web","maxLines":2},"_meta":{"progressToken":"tok-9"}}}"#,
        )
        .await;
    let progress: Vec<&Value> = out
        .iter()
        .filter(|m| m.get("method") == Some(&json!("notifications/progress")))
        .collect();
    assert_eq!(progress.len(), 2);
    assert_eq!(progress[0]["params"]["progressToken"], json!("tok-9"));
    assert_eq!(progress[1]["params"]["progress"], json!(2));
    assert_eq!(progress[1]["params"]["total"], json!(2));
    let data = &resp_for(&out, 3)["result"]["structuredContent"]["data"];
    assert_eq!(data["lines"], json!(["l4", "l5"]));
    assert_eq!(data["dropped"], json!(3));
    assert_eq!(data["truncated"], json!(true));
    assert_eq!(data["maxLines"], json!(2));
    let meta = &resp_for(&out, 3)["result"]["_meta"]["podstack/untrusted"];
    assert!(meta.as_array().map(|a| !a.is_empty()).unwrap_or(false));

    // restaura env
    match prev_bin {
        Some(v) => std::env::set_var("PODSTACK_MCP_BIN", v),
        None => std::env::remove_var("PODSTACK_MCP_BIN"),
    }
    match prev_sentinel {
        Some(v) => std::env::set_var("PODSTACK_SENTINEL", v),
        None => std::env::remove_var("PODSTACK_SENTINEL"),
    }
    match prev_token {
        Some(v) => std::env::set_var("PODSTACK_AGENT_TOKEN_FILE", v),
        None => std::env::remove_var("PODSTACK_AGENT_TOKEN_FILE"),
    }
    match prev_socket {
        Some(v) => std::env::set_var("PODSTACK_SOCKET", v),
        None => std::env::remove_var("PODSTACK_SOCKET"),
    }
    match prev_agent_socket {
        Some(v) => std::env::set_var("PODSTACK_AGENT_SOCKET", v),
        None => std::env::remove_var("PODSTACK_AGENT_SOCKET"),
    }
}

#[tokio::test]
async fn subprocess_timeout_override_and_client_label_env() {
    let _env = ENV_LOCK.lock().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let script = write_script(
        dir.path(),
        r#"#!/bin/sh
sleep 3
printf '{"api":1,"ok":true,"data":{}}\n'
"#,
    );
    let keys = [
        "PODSTACK_MCP_BIN",
        "PODSTACK_MCP_SUBPROCESS_TIMEOUT",
        "PODSTACK_AGENT_TOKEN_FILE",
        "PODSTACK_AGENT_TOKEN",
        "PODSTACK_SOCKET",
        "PODSTACK_AGENT_SOCKET",
    ];
    let saved: Vec<(&str, Option<std::ffi::OsString>)> = keys
        .iter()
        .map(|key| (*key, std::env::var_os(key)))
        .collect();
    std::env::set_var("PODSTACK_MCP_BIN", &script);
    std::env::set_var("PODSTACK_MCP_SUBPROCESS_TIMEOUT", "1");
    std::env::remove_var("PODSTACK_AGENT_TOKEN_FILE");
    std::env::remove_var("PODSTACK_AGENT_TOKEN");
    std::env::remove_var("PODSTACK_SOCKET");
    std::env::remove_var("PODSTACK_AGENT_SOCKET");

    let mut server = McpServer::new("claude-code", Some("subprocess"));
    let started = std::time::Instant::now();
    let out = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"podstack_containers_list","arguments":{}}}"#,
        )
        .await;
    let elapsed = started.elapsed();
    let result = &resp_for(&out, 1)["result"];
    assert_eq!(result["isError"], json!(true), "result={result}");
    assert!(
        result["structuredContent"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("timeout"),
        "result={result}"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(3),
        "override de timeout não respeitado: {elapsed:?}"
    );

    for (key, value) in saved {
        match value {
            Some(value) => std::env::set_var(key, value),
            None => std::env::remove_var(key),
        }
    }
}

#[tokio::test]
async fn in_process_client_label_reaches_agent_hello_and_request_meta() {
    use podstack_protocol::{read_line_frame, write_frame};
    use std::sync::Arc;

    let _env = ENV_LOCK.lock().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let socket = dir.path().join("agent.sock");
    let token_path = dir.path().join("claude-code.token");
    std::fs::write(&token_path, "tok-mcp-label\n").expect("token");
    std::fs::set_permissions(&token_path, std::fs::Permissions::from_mode(0o600)).expect("chmod");

    let keys = [
        "PODSTACK_AGENT_TOKEN_FILE",
        "PODSTACK_AGENT_TOKEN",
        "PODSTACK_AGENT_SOCKET",
        "PODSTACK_SOCKET",
        "PODSTACK_CONTROL_SOCKET",
        "PODSTACK_MCP_CLIENT",
    ];
    let saved: Vec<(&str, Option<std::ffi::OsString>)> = keys
        .iter()
        .map(|key| (*key, std::env::var_os(key)))
        .collect();
    std::env::set_var("PODSTACK_AGENT_TOKEN_FILE", &token_path);
    std::env::remove_var("PODSTACK_AGENT_TOKEN");
    std::env::set_var("PODSTACK_AGENT_SOCKET", &socket);
    std::env::remove_var("PODSTACK_SOCKET");
    std::env::remove_var("PODSTACK_CONTROL_SOCKET");
    std::env::remove_var("PODSTACK_MCP_CLIENT");

    let listener = tokio::net::UnixListener::bind(&socket).expect("bind mock agent");
    let calls: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let calls_clone = Arc::clone(&calls);
    let handle = tokio::spawn(async move {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = tokio::io::BufReader::new(read_half);
        while let Ok(Some(line)) = read_line_frame(&mut reader).await {
            let Ok(request) = serde_json::from_str::<Value>(&line) else {
                break;
            };
            let id = request.get("id").cloned().unwrap_or(Value::Null);
            let method = request
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            calls_clone.lock().unwrap().push(request);
            let result = if method == "agent.hello" {
                json!({"clientId": "claude-code", "policy": {}})
            } else {
                json!({"state": "ok"})
            };
            let response = json!({"jsonrpc": "2.0", "id": id, "result": result});
            if write_frame(&mut write_half, &response).await.is_err() {
                break;
            }
        }
    });

    let mut server = McpServer::new("claude-code", Some("in-process"));
    let out = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"podstack_status","arguments":{}}}"#,
        )
        .await;
    let result = &resp_for(&out, 1)["result"];
    assert_eq!(result["isError"], json!(false), "result={result}");
    let calls = calls.lock().unwrap().clone();
    let hello = calls
        .iter()
        .find(|call| call["method"] == json!("agent.hello"))
        .expect("agent.hello enviado");
    assert_eq!(hello["params"]["client"], json!("claude-code"));
    assert_eq!(hello["_meta"]["client"], json!("claude-code"));
    assert_eq!(hello["_meta"]["clientInfo"]["name"], json!("claude-code"));
    let status = calls
        .iter()
        .find(|call| call["method"] == json!("system.status"))
        .expect("system.status enviado");
    assert_eq!(status["_meta"]["client"], json!("claude-code"));
    handle.abort();

    for (key, value) in saved {
        match value {
            Some(value) => std::env::set_var(key, value),
            None => std::env::remove_var(key),
        }
    }
}

#[test]
fn allowed_env_contains_no_secrets_and_no_broad_keys() {
    for key in podstack_mcp::exec::ALLOWED_ENV_KEYS {
        assert!(!key.to_ascii_lowercase().contains("secret"));
        assert!(!key.to_ascii_lowercase().contains("key"));
    }
    assert!(podstack_mcp::exec::ALLOWED_ENV_KEYS.contains(&"HOME"));
    assert!(podstack_mcp::exec::ALLOWED_ENV_KEYS.contains(&"PODSTACK_AGENT_TOKEN_FILE"));
    assert!(!podstack_mcp::exec::ALLOWED_ENV_KEYS.contains(&"AWS_SECRET_ACCESS_KEY"));
}
