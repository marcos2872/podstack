// SPDX-License-Identifier: GPL-3.0-or-later
//! Cliente JSON-RPC NDJSON sobre Unix socket.

use crate::error::{codes, RpcError};
use crate::framing::{read_frame, write_frame};
use crate::request::{RpcRequest, RpcResponse};
use serde_json::Value;
use std::path::Path;
use std::time::Duration;
use tokio::net::UnixStream;

/// Timeout padrão para chamadas unárias (o mesmo do contrato C++: 30 s).
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Cliente RPC multiplexado por uma conexão Unix.
///
/// Uso típico:
/// 1. [`RpcClient::connect`];
/// 2. [`RpcClient::call`] para unário;
/// 3. [`RpcClient::request_and_read_frames`] ou [`RpcClient::send_request`] +
///    [`RpcClient::read_message`] para subscriptions/streams.
pub struct RpcClient {
    reader: tokio::io::BufReader<UnixStream>,
    next_id: u64,
    timeout: Option<Duration>,
}

impl RpcClient {
    /// Conecta ao socket informado (sem timeout unário embutido até chamar
    /// [`RpcClient::with_timeout`]).
    pub async fn connect(path: impl AsRef<Path>) -> Result<Self, RpcError> {
        let path = path.as_ref();
        let stream = UnixStream::connect(path).await.map_err(|err| {
            RpcError::daemon_unavailable(format!(
                "não foi possível conectar a '{}': {err}",
                path.display()
            ))
        })?;
        Ok(Self {
            reader: tokio::io::BufReader::new(stream),
            next_id: 1,
            timeout: Some(DEFAULT_TIMEOUT),
        })
    }

    pub fn with_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.timeout = timeout;
        self
    }

    /// Ajusta o timeout das próximas chamadas unárias (ex.: por método).
    pub fn set_timeout(&mut self, timeout: Option<Duration>) {
        self.timeout = timeout;
    }

    fn alloc_id(&mut self) -> Value {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        Value::from(id)
    }

    /// Envia uma requisição com `id` novo e retorna o `id` usado.
    pub async fn send_request(
        &mut self,
        method: &str,
        params: Value,
        meta: Option<Value>,
    ) -> Result<Value, RpcError> {
        let id = self.alloc_id();
        self.send_request_with_id(id.clone(), method, params, meta)
            .await?;
        Ok(id)
    }

    /// Envia uma requisição com `id` explícito (útil em testes/contrato).
    pub async fn send_request_with_id(
        &mut self,
        id: Value,
        method: &str,
        params: Value,
        meta: Option<Value>,
    ) -> Result<(), RpcError> {
        let mut req = RpcRequest::new(id, method, params);
        req.meta = meta;
        let stream = self.reader.get_mut();
        write_frame(stream, &req).await
    }

    /// Lê um frame JSON qualquer (resposta ou notificação).
    pub async fn read_message(&mut self) -> Result<Option<Value>, RpcError> {
        read_frame(&mut self.reader).await
    }

    /// Lê até receber a resposta com o `id` informado, devolvendo-a (erros
    /// `error` viram `Err`). Notificações recebidas antes são ignoradas.
    pub async fn read_response_for(&mut self, id: &Value) -> Result<Value, RpcError> {
        loop {
            let Some(frame) = self.read_message().await? else {
                return Err(RpcError::daemon_unavailable(
                    "daemon encerrou a conexão antes de responder",
                ));
            };
            if frame.get("id") != Some(id) {
                continue;
            }
            if let Some(error) = frame.get("error") {
                let err: RpcError = serde_json::from_value(error.clone())
                    .map_err(|e| RpcError::internal(format!("erro RPC inválido: {e}")))?;
                return Err(err);
            }
            return Ok(frame.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// Chamada unária.
    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.call_with_meta(method, params, None).await
    }

    /// Chamada unária com `_meta` (client/capability/traceId).
    pub async fn call_with_meta(
        &mut self,
        method: &str,
        params: Value,
        meta: Option<Value>,
    ) -> Result<Value, RpcError> {
        let id = self.send_request(method, params, meta).await?;
        match self.timeout {
            Some(timeout) => match tokio::time::timeout(timeout, self.read_response_for(&id)).await
            {
                Ok(result) => result,
                Err(_) => Err(RpcError::timeout(format!(
                    "timeout de {} ms aguardando '{method}'",
                    timeout.as_millis()
                ))),
            },
            None => self.read_response_for(&id).await,
        }
    }

    /// Envia uma requisição e lê frames até encontrar a resposta com o `id`
    /// correspondente, devolvendo todos os frames lidos em ordem (incluindo
    /// notificações e o frame final de resposta/erro).
    ///
    /// Útil para subscriptions que emitem deltas antes/ao redor da resposta.
    /// `max_frames` limita a leitura (erro `PODSTACK_TIMEOUT` se estourar).
    pub async fn request_and_read_frames(
        &mut self,
        method: &str,
        params: Value,
        max_frames: usize,
    ) -> Result<Vec<Value>, RpcError> {
        let id = self.send_request(method, params, None).await?;
        let max_frames = max_frames.max(1);
        let mut frames = Vec::new();
        while frames.len() < max_frames {
            let Some(frame) = self.read_message().await? else {
                return Err(RpcError::daemon_unavailable(
                    "daemon encerrou a conexão durante o stream",
                ));
            };
            let is_response = frame.get("id") == Some(&id);
            frames.push(frame);
            if is_response {
                return Ok(frames);
            }
        }
        Err(RpcError::new(
            codes::PODSTACK_TIMEOUT,
            format!("limite de {max_frames} frames atingido aguardando resposta de '{method}'"),
        ))
    }
}

/// Converte uma resposta JSON-RPC crua em `Result<Value, RpcError>`.
pub fn response_into_result(response: RpcResponse) -> Result<Value, RpcError> {
    response.into_result()
}
