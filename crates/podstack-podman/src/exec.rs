// SPDX-License-Identifier: GPL-3.0-or-later
//! `containers.exec` one-shot não-TTY (via API Libpod, saída multiplexada).

use crate::util::{
    enc, error_with, internal_error, invalid_params, json_str_any, param_bool, param_i64,
    param_str, param_value, require_id, split_command, unsupported, value_to_string, HandlerResult,
};
use crate::Inner;
use podstack_core::redact_str;
use podstack_protocol::{codes, RpcError};
use reqwest::Method;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub async fn exec(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let id = require_id(params, &["id", "containerId", "name"])?;
    if param_bool(params, &["tty", "TTY"]).unwrap_or(false) {
        return Err(unsupported(
            "Exec interativo com TTY não é suportado no modelo requisição/resposta atual.",
            Some("Use um terminal externo (podman exec -it <id> <cmd>).".into()),
        ));
    }
    if let Some(stdin) = param_str(params, &["stdin", "input"]) {
        if !stdin.is_empty() {
            return Err(unsupported(
                "stdin não é suportado no exec one-shot atual.",
                Some("Use um terminal externo (podman exec -i ...).".into()),
            ));
        }
    }
    let command = match param_value(params, &["cmd", "command"]) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(value_to_string)
            .filter(|part| !part.is_empty())
            .collect::<Vec<String>>(),
        Some(Value::String(text)) => split_command(text),
        _ => Vec::new(),
    };
    if command.is_empty() {
        return Err(invalid_params("Informe o comando a executar."));
    }
    let timeout_seconds = param_i64(params, &["timeoutSeconds", "timeout_seconds", "timeout"])
        .unwrap_or(30)
        .clamp(1, 300);
    let max_output = param_i64(params, &["maxOutputBytes", "max_output_bytes", "maxBytes"])
        .unwrap_or(1_048_576)
        .clamp(1024, 16 * 1024 * 1024) as usize;

    let create_body = json!({
        "AttachStdin": false,
        "AttachStdout": true,
        "AttachStderr": true,
        "Tty": false,
        "Cmd": command,
    });
    let created_response = inner
        .client
        .send_json_body(
            Method::POST,
            &format!("/containers/{}/exec", enc(&id)),
            &[],
            &create_body,
            Duration::from_secs(30),
        )
        .await?;
    if !matches!(created_response.status, 200 | 201) {
        return Err(inner
            .client
            .map_http_error(&created_response, "Falha ao criar o exec."));
    }
    let created = created_response.json()?;
    let exec_id = json_str_any(&created, &["Id", "id"], "");
    if exec_id.is_empty() {
        return Err(internal_error("O Podman não retornou o ID do exec.", None));
    }

    let start_body = serde_json::to_vec(&json!({"Detach": false, "Tty": false}))
        .map_err(|err| internal_error("Falha ao serializar o exec.", Some(err.to_string())))?;
    let started = Instant::now();
    let timeout = Duration::from_secs(timeout_seconds as u64);
    let mut response = inner
        .client
        .stream(
            Method::POST,
            &format!("/exec/{}/start", enc(&exec_id)),
            &[],
            Some((start_body, "application/json".into())),
            timeout + Duration::from_secs(5),
        )
        .await?;

    let mut stdout: Vec<u8> = Vec::new();
    let mut stderr: Vec<u8> = Vec::new();
    let mut truncated = false;
    let mut buffer: Vec<u8> = Vec::new();
    let mut multipart: Option<bool> = None;
    let deadline = Instant::now() + timeout;

    let append_output = |stream_index: usize,
                         payload: &[u8],
                         stdout: &mut Vec<u8>,
                         stderr: &mut Vec<u8>,
                         truncated: &mut bool| {
        let used = stdout.len() + stderr.len();
        let target = if stream_index == 0 {
            &mut *stdout
        } else {
            &mut *stderr
        };
        if used >= max_output {
            *truncated = true;
            return;
        }
        let remaining = max_output - used;
        if payload.len() > remaining {
            target.extend_from_slice(&payload[..remaining]);
            *truncated = true;
        } else {
            target.extend_from_slice(payload);
        }
    };

    let read_result: HandlerResult<()> = async {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(crate::util::timeout_error(
                    "Tempo limite do exec excedido.",
                    Some(format!("id: {id}")),
                ));
            }
            match tokio::time::timeout(remaining.min(Duration::from_millis(500)), response.chunk())
                .await
            {
                Err(_) => {
                    if Instant::now() >= deadline {
                        return Err(crate::util::timeout_error(
                            "Tempo limite do exec excedido.",
                            Some(format!("id: {id}")),
                        ));
                    }
                }
                Ok(Ok(Some(chunk))) => {
                    buffer.extend_from_slice(&chunk);
                    if buffer.len() > 16 * 1024 * 1024 {
                        let raw = std::mem::take(&mut buffer);
                        append_output(0, &raw, &mut stdout, &mut stderr, &mut truncated);
                        continue;
                    }
                    if multipart.is_none() && buffer.len() >= 8 {
                        let stream_type = buffer[0];
                        let padding_zero = buffer[1] == 0 && buffer[2] == 0 && buffer[3] == 0;
                        let length =
                            u32::from_be_bytes([buffer[4], buffer[5], buffer[6], buffer[7]]);
                        multipart =
                            Some(stream_type <= 2 && padding_zero && length <= 16 * 1024 * 1024);
                    }
                    if multipart == Some(false) {
                        let raw = std::mem::take(&mut buffer);
                        append_output(0, &raw, &mut stdout, &mut stderr, &mut truncated);
                    } else if multipart == Some(true) {
                        loop {
                            if buffer.len() < 8 {
                                break;
                            }
                            let stream_type = buffer[0];
                            let length =
                                u32::from_be_bytes([buffer[4], buffer[5], buffer[6], buffer[7]])
                                    as usize;
                            if length > 16 * 1024 * 1024 {
                                multipart = Some(false);
                                let raw = std::mem::take(&mut buffer);
                                append_output(0, &raw, &mut stdout, &mut stderr, &mut truncated);
                                break;
                            }
                            if buffer.len() < 8 + length {
                                break;
                            }
                            let payload = buffer[8..8 + length].to_vec();
                            buffer.drain(..8 + length);
                            let stream_index = if stream_type == 2 { 1 } else { 0 };
                            append_output(
                                stream_index,
                                &payload,
                                &mut stdout,
                                &mut stderr,
                                &mut truncated,
                            );
                        }
                    }
                }
                Ok(Ok(None)) => break,
                Ok(Err(err)) => {
                    return Err(internal_error(
                        "Falha no exec do container.",
                        Some(redact_str(&err.to_string())),
                    ))
                }
            }
        }
        Ok(())
    }
    .await;

    let duration_ms = started.elapsed().as_millis() as u64;
    if let Err(err) = read_result {
        if err.code == codes::PODSTACK_TIMEOUT {
            let mut data = serde_json::Map::new();
            data.insert(
                "detail".into(),
                Value::String(redact_str(
                    &err.data
                        .as_ref()
                        .and_then(|d| d.get("detail"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("tempo limite do exec")
                        .to_string(),
                )),
            );
            data.insert("retryable".into(), Value::Bool(true));
            data.insert(
                "stdout".into(),
                Value::String(String::from_utf8_lossy(&stdout).into_owned()),
            );
            data.insert(
                "stderr".into(),
                Value::String(String::from_utf8_lossy(&stderr).into_owned()),
            );
            data.insert("truncated".into(), Value::Bool(truncated));
            data.insert("durationMs".into(), Value::Number(duration_ms.into()));
            return Err(RpcError::with_data(
                codes::PODSTACK_TIMEOUT,
                err.message,
                Value::Object(data),
            ));
        }
        return Err(err);
    }

    let inspect = inner
        .client
        .get_json(&format!("/exec/{}/json", enc(&exec_id)), &[])
        .await?;
    let exit_code = crate::util::json_int_any(&inspect, &["ExitCode", "exitCode"], -1);
    Ok(json!({
        "id": id,
        "execId": exec_id,
        "exitCode": exit_code,
        "stdout": String::from_utf8_lossy(&stdout),
        "stderr": String::from_utf8_lossy(&stderr),
        "truncated": truncated,
        "durationMs": duration_ms,
    }))
}

#[allow(dead_code)]
fn _error_helper(message: &str) -> RpcError {
    error_with(codes::JSONRPC_INTERNAL_ERROR, message, None, None, false)
}
