// SPDX-License-Identifier: GPL-3.0-or-later
//! Loop JSON-RPC NDJSON em stdin/stdout do servidor MCP (STUB).

use crate::catalog;
use anyhow::Context;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

fn error_response(id: Value, code: i32, message: String) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message}
    })
}

fn handle_request(method: &str, params: &Value, client: &str, exec_mode: Option<&str>) -> Value {
    match method {
        "server/discover" | "mcp/discover" => catalog::discover_result(client, exec_mode),
        "initialize" => {
            let protocol_version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2025-11-25");
            json!({
                "protocolVersion": protocol_version,
                "capabilities": {"tools": {}},
                "serverInfo": {
                    "name": "podstack",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            })
        }
        "tools/list" => json!({"tools": catalog::tools()}),
        "ping" => json!({}),
        _ => {
            return error_response(
                Value::Null,
                -32601,
                format!("Método '{method}' não encontrado (MCP stub)"),
            )
        }
    }
}

async fn write_line(out: &mut tokio::io::Stdout, value: &Value) -> anyhow::Result<()> {
    let mut bytes = serde_json::to_vec(value).context("serializar resposta MCP")?;
    bytes.push(b'\n');
    out.write_all(&bytes).await.context("escrever stdout")?;
    out.flush().await.context("flush stdout")?;
    Ok(())
}

/// Implementação do loop stdio.
pub async fn run_stdio(client: &str, exec_mode: Option<&str>) -> anyhow::Result<()> {
    let stdin = tokio::io::stdin();
    let mut reader = BufReader::new(stdin);
    let mut stdout = tokio::io::stdout();
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line).await.context("ler stdin")?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(trimmed) {
            Ok(value) => value,
            Err(err) => {
                let response = error_response(Value::Null, -32700, format!("JSON inválido: {err}"));
                write_line(&mut stdout, &response).await?;
                continue;
            }
        };
        let Some(object) = request.as_object() else {
            let response = error_response(Value::Null, -32600, "requisição deve ser objeto".into());
            write_line(&mut stdout, &response).await?;
            continue;
        };
        let id = object.get("id").cloned();
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            if let Some(id) = id {
                let response = error_response(id, -32600, "campo 'method' ausente".into());
                write_line(&mut stdout, &response).await?;
            }
            continue;
        };
        let params = object.get("params").cloned().unwrap_or(Value::Null);
        // notificações (sem id) não recebem resposta
        let Some(id) = id else {
            continue;
        };
        let mut result = handle_request(method, &params, client, exec_mode);
        if let Some(obj) = result.as_object_mut() {
            if !obj.contains_key("error") {
                let result_value = obj.clone();
                result = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": Value::Object(result_value),
                });
            } else {
                result["id"] = id;
            }
        }
        write_line(&mut stdout, &result).await?;
    }
    Ok(())
}
