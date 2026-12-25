// SPDX-License-Identifier: GPL-3.0-or-later
//! Testes do contrato congelado: framing, códigos, envelope e cliente.

use podstack_protocol::{
    codes, error_envelope, exit_code_for, exit_code_for_name, read_frame, read_line_frame,
    success_envelope, write_frame, CallContext, RpcClient, RpcError, RpcRequest, RpcResponse,
    RpcService,
};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tokio::io::{duplex, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;

#[tokio::test]
async fn framing_roundtrip_and_blank_lines() {
    let (mut a, b) = duplex(1024);
    let mut reader = BufReader::new(b);
    let payload = json!({"jsonrpc":"2.0","id":1,"method":"system.hello","params":{}});

    // linha vazia + frame + frame sem newline final
    a.write_all(b"\n\r\n").await.expect("write blank");
    write_frame(&mut a, &payload).await.expect("write frame");
    a.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"ok\":true}}")
        .await
        .expect("write tail");
    a.shutdown().await.expect("shutdown");

    let first: Value = read_frame(&mut reader)
        .await
        .expect("read frame")
        .expect("some frame");
    assert_eq!(first, payload);

    let second: Value = read_frame(&mut reader)
        .await
        .expect("read frame 2")
        .expect("some frame");
    assert_eq!(second["id"], json!(2));

    let end: Option<Value> = read_frame(&mut reader).await.expect("read eof");
    assert!(end.is_none());
}

#[tokio::test]
async fn framing_rejects_invalid_json_and_utf8() {
    let (mut a, b) = duplex(128);
    let mut reader = BufReader::new(b);
    a.write_all(b"not json\n").await.expect("write");
    a.shutdown().await.expect("shutdown");
    let err: RpcError = read_frame::<_, Value>(&mut reader)
        .await
        .expect_err("deve falhar");
    assert_eq!(err.code, codes::JSONRPC_PARSE_ERROR);

    let (mut a, b) = duplex(128);
    let mut reader = BufReader::new(b);
    a.write_all(&[0xff, 0xfe, b'\n']).await.expect("write");
    a.shutdown().await.expect("shutdown");
    let err = read_line_frame(&mut reader)
        .await
        .expect_err("utf8 inválido");
    assert_eq!(err.code, codes::JSONRPC_PARSE_ERROR);
}

#[test]
fn error_codes_and_exit_codes() {
    assert_eq!(RpcError::not_found("x").error_code(), "PODSTACK_NOT_FOUND");
    assert_eq!(
        RpcError::invalid_params("x").error_code(),
        "PODSTACK_INVALID_PARAMS"
    );
    assert_eq!(
        RpcError::not_implemented("x").error_code(),
        "PODSTACK_NOT_IMPLEMENTED"
    );
    assert_eq!(exit_code_for(codes::PODSTACK_NOT_FOUND), 4);
    assert_eq!(exit_code_for(codes::PODSTACK_CONFLICT), 5);
    assert_eq!(exit_code_for(codes::PODSTACK_PERMISSION_DENIED), 6);
    assert_eq!(exit_code_for(codes::PODSTACK_CONSENT_REQUIRED), 6);
    assert_eq!(exit_code_for(codes::PODSTACK_DAEMON_UNAVAILABLE), 7);
    assert_eq!(exit_code_for(codes::PODSTACK_TIMEOUT), 8);
    assert_eq!(exit_code_for(codes::PODSTACK_CANCELLED), 9);
    assert_eq!(exit_code_for(codes::PODSTACK_INVALID_PARAMS), 2);
    assert_eq!(exit_code_for_name("PODSTACK_NOT_FOUND"), 4);
    assert!(RpcError::timeout("x").retryable());
    assert!(!RpcError::not_found("x").retryable());
}

#[test]
fn envelopes_match_contract() {
    let ok = success_envelope(json!({"items": [], "total": 0}), json!({"traceId": "t-1"}));
    assert_eq!(ok["api"], json!(1));
    assert_eq!(ok["ok"], json!(true));
    assert_eq!(ok["data"]["total"], json!(0));
    assert_eq!(ok["meta"]["traceId"], json!("t-1"));

    let err = RpcError::with_data(
        codes::PODSTACK_NOT_FOUND,
        "Container 'web' não encontrado.",
        json!({"detail": "libpod: no such container", "retryable": false, "traceId": "t-2"}),
    );
    let env = error_envelope(&err, 4);
    assert_eq!(env["api"], json!(1));
    assert_eq!(env["ok"], json!(false));
    assert_eq!(env["error"]["code"], json!("PODSTACK_NOT_FOUND"));
    assert_eq!(env["error"]["exitCode"], json!(4));
    assert_eq!(env["error"]["retryable"], json!(false));
    assert_eq!(env["error"]["traceId"], json!("t-2"));
    assert_eq!(
        env["error"]["details"]["detail"],
        json!("libpod: no such container")
    );
}

#[test]
fn call_context_from_request_meta() {
    let req = RpcRequest::new(json!(7), "containers.list", json!({})).with_meta(json!({
        "client": "claude-code",
        "capability": "containers.list",
        "traceId": "trace-abc"
    }));
    let ctx = CallContext::from_request(&req);
    assert_eq!(ctx.client.as_deref(), Some("claude-code"));
    assert_eq!(ctx.capability.as_deref(), Some("containers.list"));
    assert_eq!(ctx.trace_id, "trace-abc");

    let mcp_req = RpcRequest::new(json!(8), "system.hello", json!({})).with_meta(json!({
        "io.modelcontextprotocol/clientInfo": {"name": "codex", "version": "1"}
    }));
    let ctx = CallContext::from_request(&mcp_req);
    assert_eq!(ctx.client.as_deref(), Some("codex"));
    assert!(!ctx.trace_id.is_empty());

    let default_ctx = CallContext::default();
    assert!(default_ctx.client.is_none());
    assert!(!default_ctx.trace_id.is_empty());
}

struct EchoService;

impl RpcService for EchoService {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        ctx: &'a CallContext,
    ) -> Pin<Box<dyn Future<Output = Option<Result<Value, RpcError>>> + Send + 'a>> {
        Box::pin(async move {
            match method {
                "echo" => Some(Ok(json!({
                    "params": params,
                    "client": ctx.client,
                    "traceId": ctx.trace_id,
                }))),
                "fail" => Some(Err(RpcError::not_found("nada aqui"))),
                _ => None,
            }
        })
    }

    fn methods(&self) -> &'static [&'static str] {
        &["echo", "fail"]
    }
}

#[tokio::test]
async fn client_roundtrip_with_unix_socket() {
    let dir = tempfile::tempdir().expect("tempdir");
    let socket_path = dir.path().join("control.sock");
    let listener = UnixListener::bind(&socket_path).expect("bind");

    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);
        let service = Arc::new(EchoService);
        let mut line = String::new();
        loop {
            line.clear();
            let Ok(read) = reader.read_line(&mut line).await else {
                break;
            };
            if read == 0 {
                break;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let req: RpcRequest = serde_json::from_str(trimmed).expect("parse req");
            // notificação antes da resposta para exercitar o filtro por id
            let note = RpcResponse::ok(req.id.clone().unwrap_or(Value::Null), json!(null));
            let mut note_value = serde_json::to_value(note).expect("ser");
            note_value.as_object_mut().expect("obj").remove("id");
            note_value["method"] = json!("event");
            let _ = write_frame(&mut write_half, &note_value).await;
            let ctx = req.context();
            let result = match service.handle(&req.method, req.params.clone(), &ctx).await {
                Some(Ok(v)) => RpcResponse::ok(req.id.clone().unwrap_or(Value::Null), v),
                Some(Err(e)) => RpcResponse::err(req.id.clone().unwrap_or(Value::Null), e),
                None => RpcResponse::err(
                    req.id.clone().unwrap_or(Value::Null),
                    RpcError::method_not_found(&req.method),
                ),
            };
            if write_frame(&mut write_half, &result).await.is_err() {
                break;
            }
        }
    });

    let mut client = RpcClient::connect(&socket_path)
        .await
        .expect("connect")
        .with_timeout(Some(std::time::Duration::from_secs(5)));
    let meta = json!({"client": "tester", "traceId": "trace-1"});
    let value = client
        .call_with_meta("echo", json!({"n": 1}), Some(meta))
        .await
        .expect("call echo");
    assert_eq!(value["params"]["n"], json!(1));
    assert_eq!(value["client"], json!("tester"));
    assert_eq!(value["traceId"], json!("trace-1"));

    let err = client
        .call("fail", json!({}))
        .await
        .expect_err("deve falhar");
    assert_eq!(err.code, codes::PODSTACK_NOT_FOUND);

    let err = client
        .call("desconhecido", json!({}))
        .await
        .expect_err("method not found");
    assert_eq!(err.code, codes::JSONRPC_METHOD_NOT_FOUND);

    drop(client);
    server.abort();
}

#[tokio::test]
async fn client_connect_missing_socket_maps_to_daemon_unavailable() {
    let err = match RpcClient::connect("/tmp/podstack-nao-existe-12345.sock").await {
        Ok(_) => panic!("não deveria conectar"),
        Err(err) => err,
    };
    assert_eq!(err.code, codes::PODSTACK_DAEMON_UNAVAILABLE);
}
