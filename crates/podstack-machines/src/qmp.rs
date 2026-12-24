// SPDX-License-Identifier: GPL-3.0-or-later
//! Cliente QMP NDJSON sobre socket Unix (handshake, comandos e eventos).

use crate::error::{internal, invalid_params, io_error, timeout};
use podstack_protocol::RpcError;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

const MAX_LINE_BYTES: usize = 1024 * 1024;

#[derive(Debug)]
pub struct QmpClient {
    stream: UnixStream,
    buffer: Vec<u8>,
    next_id: i64,
    timeout: Duration,
}

impl QmpClient {
    pub fn connect(path: &Path, wait: Duration) -> Result<Self, RpcError> {
        if path.as_os_str().is_empty() {
            return Err(io_error("O caminho do socket QMP está vazio.", ""));
        }
        let stream = UnixStream::connect(path).map_err(|e| {
            io_error(
                "Não foi possível conectar ao socket QMP.",
                format!("{}: {e}", path.display()),
            )
        })?;
        let _ = stream.set_read_timeout(Some(wait));
        let _ = stream.set_write_timeout(Some(wait));
        let mut client = Self {
            stream,
            buffer: Vec::new(),
            next_id: 1,
            timeout: wait,
        };
        let greeting = client.read_message(wait)?;
        if greeting.get("QMP").is_none() {
            return Err(io_error("Saudação QMP inválida recebida do QEMU.", ""));
        }
        client.execute("qmp_capabilities", None)?;
        Ok(client)
    }

    pub fn set_timeout(&mut self, wait: Duration) {
        self.timeout = wait;
        let _ = self.stream.set_read_timeout(Some(wait));
        let _ = self.stream.set_write_timeout(Some(wait));
    }

    pub fn execute(&mut self, command: &str, arguments: Option<Value>) -> Result<Value, RpcError> {
        if command.is_empty() {
            return Err(invalid_params("O comando QMP é obrigatório.", ""));
        }
        let id = self.next_id;
        self.next_id += 1;
        let mut request = serde_json::Map::new();
        request.insert("execute".into(), json!(command));
        if let Some(args) = arguments {
            if args.is_object() && !args.as_object().unwrap().is_empty() {
                request.insert("arguments".into(), args);
            }
        }
        request.insert("id".into(), json!(id));
        self.write_message(&Value::Object(request))?;

        let deadline = Instant::now() + self.timeout;
        loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .unwrap_or_else(|| Duration::from_millis(1));
            let msg = self.read_message(remaining)?;
            if msg.get("event").is_some() {
                continue;
            }
            if msg.get("id").and_then(Value::as_i64).unwrap_or(-1) != id {
                continue;
            }
            if let Some(err) = msg.get("error") {
                let class = err.get("class").and_then(Value::as_str).unwrap_or("");
                let desc = err.get("desc").and_then(Value::as_str).unwrap_or("");
                let detail = if class.is_empty() {
                    desc.to_string()
                } else if desc.is_empty() {
                    class.to_string()
                } else {
                    format!("{class}: {desc}")
                };
                return Err(internal(
                    format!("O QMP retornou erro ao executar '{command}'."),
                    detail,
                ));
            }
            return Ok(msg.get("return").cloned().unwrap_or(Value::Null));
        }
    }

    pub fn query_status(&mut self) -> Result<String, RpcError> {
        let result = self.execute("query-status", None)?;
        let status = result
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if status.is_empty() {
            return Err(internal("Resposta de query-status sem o campo status.", ""));
        }
        Ok(status)
    }

    pub fn system_powerdown(&mut self) -> Result<(), RpcError> {
        self.execute("system_powerdown", None)?;
        Ok(())
    }

    pub fn system_reset(&mut self) -> Result<(), RpcError> {
        self.execute("system_reset", None)?;
        Ok(())
    }

    pub fn quit(&mut self) -> Result<(), RpcError> {
        let id = self.next_id;
        self.next_id += 1;
        let request = json!({"execute": "quit", "id": id});
        self.write_message(&request)?;
        let deadline = Instant::now() + self.timeout;
        loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .unwrap_or_else(|| Duration::from_millis(1));
            match self.read_message(remaining) {
                Ok(msg) => {
                    if msg.get("event").is_some() {
                        continue;
                    }
                    if msg.get("id").and_then(Value::as_i64).unwrap_or(-1) != id {
                        continue;
                    }
                    if let Some(err) = msg.get("error") {
                        return Err(internal(
                            "O QMP retornou erro ao executar 'quit'.",
                            err.to_string(),
                        ));
                    }
                    return Ok(());
                }
                Err(err) => {
                    // QEMU pode encerrar a conexão antes de responder ao quit.
                    if err.code == podstack_protocol::codes::JSONRPC_INTERNAL_ERROR {
                        return Ok(());
                    }
                    return Err(err);
                }
            }
        }
    }

    fn write_message(&mut self, message: &Value) -> Result<(), RpcError> {
        let mut payload = serde_json::to_vec(message)
            .map_err(|e| io_error("Falha ao serializar comando QMP.", e.to_string()))?;
        payload.push(b'\n');
        self.stream
            .write_all(&payload)
            .map_err(|e| io_error("Falha ao enviar comando ao QEMU via QMP.", e.to_string()))?;
        self.stream
            .flush()
            .map_err(|e| io_error("Falha ao enviar comando ao QEMU via QMP.", e.to_string()))
    }

    fn read_message(&mut self, wait: Duration) -> Result<Value, RpcError> {
        let deadline = Instant::now() + wait;
        loop {
            if let Some(pos) = self.buffer.iter().position(|b| *b == b'\n') {
                let mut line: Vec<u8> = self.buffer.drain(..=pos).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                let trimmed = line
                    .iter()
                    .position(|b| !b.is_ascii_whitespace())
                    .map(|i| &line[i..])
                    .unwrap_or(&[]);
                if trimmed.is_empty() {
                    continue;
                }
                if line.len() > MAX_LINE_BYTES {
                    return Err(io_error("Linha QMP acima do limite de 1 MiB.", ""));
                }
                return serde_json::from_slice(trimmed)
                    .map_err(|e| io_error("Resposta QMP inválida.", e.to_string()));
            }
            if self.buffer.len() > MAX_LINE_BYTES {
                return Err(io_error("Linha QMP acima do limite de 1 MiB.", ""));
            }
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .unwrap_or_default();
            if remaining.is_zero() {
                return Err(timeout("Tempo esgotado aguardando resposta do QMP.", ""));
            }
            let _ = self.stream.set_read_timeout(Some(remaining));
            let mut chunk = [0u8; 4096];
            match self.stream.read(&mut chunk) {
                Ok(0) => {
                    return Err(io_error("Conexão QMP encerrada.", ""));
                }
                Ok(n) => self.buffer.extend_from_slice(&chunk[..n]),
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut =>
                {
                    return Err(timeout("Tempo esgotado aguardando resposta do QMP.", ""));
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    return Err(io_error("Conexão QMP encerrada.", e.to_string()));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixListener;
    use std::thread;

    fn mock_server(path: std::path::PathBuf, behavior: &'static str) {
        let listener = UnixListener::bind(&path).unwrap();
        thread::spawn(move || {
            for _ in 0..3 {
                let Ok((stream, _)) = listener.accept() else {
                    break;
                };
                let mut writer = stream.try_clone().unwrap();
                let mut reader = BufReader::new(stream);
                let _ = writer.write_all(b"{\"QMP\":{\"version\":{},\"capabilities\":[]}}\n");
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 {
                    let req: Value = serde_json::from_str(line.trim()).unwrap_or(Value::Null);
                    let cmd = req.get("execute").and_then(Value::as_str).unwrap_or("");
                    let id = req.get("id").cloned().unwrap_or(Value::Null);
                    match cmd {
                        "qmp_capabilities" => {
                            let _ = writer.write_all(
                                format!("{}\n", json!({"return":{},"id":id})).as_bytes(),
                            );
                        }
                        "query-status" => {
                            let _ = writer.write_all(
                                format!(
                                    "{}\n{}\n",
                                    json!({"event":"RESUME","data":{}}),
                                    json!({"return":{"status":"running","running":true},"id":id})
                                )
                                .as_bytes(),
                            );
                        }
                        "system_powerdown" => {
                            if behavior == "powerdown" {
                                let _ = writer.write_all(
                                    format!("{}\n", json!({"return":{},"id":id})).as_bytes(),
                                );
                                let _ = writer.write_all(b"{\"event\":\"SHUTDOWN\",\"data\":{}}\n");
                                thread::sleep(Duration::from_millis(50));
                                return;
                            }
                            let _ = writer.write_all(
                                format!("{}\n", json!({"return":{},"id":id})).as_bytes(),
                            );
                        }
                        "quit" => {
                            let _ = writer.write_all(
                                format!("{}\n", json!({"return":{},"id":id})).as_bytes(),
                            );
                            return;
                        }
                        "system_reset" => {
                            let _ = writer.write_all(
                                format!("{}\n", json!({"return":{},"id":id})).as_bytes(),
                            );
                        }
                        "fail" => {
                            let _ = writer.write_all(
                                format!(
                                    "{}\n",
                                    json!({"error":{"class":"GenericError","desc":"boom"},"id":id})
                                )
                                .as_bytes(),
                            );
                        }
                        _ => {}
                    }
                    line.clear();
                }
            }
        });
    }

    #[test]
    fn handshake_query_events_and_powerdown() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("qmp.sock");
        mock_server(path.clone(), "powerdown");
        let mut client = QmpClient::connect(&path, Duration::from_secs(1)).unwrap();
        assert_eq!(client.query_status().unwrap(), "running");
        client.system_powerdown().unwrap();
    }

    #[test]
    fn qmp_error_maps_to_internal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("qmp.sock");
        mock_server(path.clone(), "idle");
        let mut client = QmpClient::connect(&path, Duration::from_secs(1)).unwrap();
        let err = client.execute("fail", None).unwrap_err();
        assert!(err.message.contains("fail") || err.message.contains("erro"));
    }

    #[test]
    fn connect_missing_socket_fails() {
        let dir = tempfile::tempdir().unwrap();
        let err = QmpClient::connect(&dir.path().join("nope.sock"), Duration::from_millis(100))
            .unwrap_err();
        assert_eq!(err.code, podstack_protocol::codes::JSONRPC_INTERNAL_ERROR);
    }
}
