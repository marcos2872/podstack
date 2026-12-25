// SPDX-License-Identifier: GPL-3.0-or-later
//! Framing NDJSON (uma mensagem JSON por linha, `\n`) com teto de 8 MiB.
//!
//! Para streams/subscriptions o servidor envia notificações JSON-RPC sem `id`
//! intercaladas com respostas; cada frame é uma linha independente.

use crate::error::{codes, RpcError};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::io;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

/// Tamanho máximo de um frame (sem o `\n`), igual ao contrato atual: 8 MiB.
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

/// Lê uma linha NDJSON. Retorna `Ok(None)` em EOF limpo; linhas vazias são
/// ignoradas. Erro de tamanho/UTF-8 vira [`RpcError`].
pub async fn read_line_frame<R: AsyncBufRead + Unpin>(
    reader: &mut R,
) -> Result<Option<String>, RpcError> {
    loop {
        let mut buf: Vec<u8> = Vec::new();
        let mut saw_any = false;
        loop {
            let available = match reader.fill_buf().await {
                Ok(bytes) => bytes,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(RpcError::internal(format!("falha ao ler frame: {err}"))),
            };
            if available.is_empty() {
                if !saw_any && buf.is_empty() {
                    return Ok(None);
                }
                let line = String::from_utf8(buf)
                    .map_err(|_| RpcError::parse_error("frame NDJSON com UTF-8 inválido"))?;
                return finish_line(line);
            }
            saw_any = true;
            let newline = available.iter().position(|b| *b == b'\n');
            let take = newline.unwrap_or(available.len());
            if buf.len() + take > MAX_FRAME_BYTES {
                return Err(RpcError::invalid_request(format!(
                    "frame excede o limite de {MAX_FRAME_BYTES} bytes"
                )));
            }
            buf.extend_from_slice(&available[..take]);
            let consumed = if newline.is_some() { take + 1 } else { take };
            reader.consume(consumed);
            if newline.is_some() {
                let line = String::from_utf8(buf)
                    .map_err(|_| RpcError::parse_error("frame NDJSON com UTF-8 inválido"))?;
                if let Some(line) = finish_line(line)? {
                    return Ok(Some(line));
                }
                break; // linha vazia: tenta próxima
            }
        }
    }
}

fn finish_line(mut line: String) -> Result<Option<String>, RpcError> {
    if line.ends_with('\r') {
        line.pop();
    }
    if line.trim().is_empty() {
        Ok(None)
    } else {
        Ok(Some(line))
    }
}

/// Lê e desserializa um frame tipado.
pub async fn read_frame<R, T>(reader: &mut R) -> Result<Option<T>, RpcError>
where
    R: AsyncBufRead + Unpin,
    T: DeserializeOwned,
{
    match read_line_frame(reader).await? {
        None => Ok(None),
        Some(line) => serde_json::from_str(&line)
            .map(Some)
            .map_err(|err| RpcError::parse_error(format!("JSON inválido no frame: {err}"))),
    }
}

/// Serializa um valor como linha JSON e faz flush.
pub async fn write_frame<W, T>(writer: &mut W, value: &T) -> Result<(), RpcError>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    let bytes = serde_json::to_vec(value).map_err(|err| {
        RpcError::new(
            codes::PODSTACK_INTERNAL,
            format!("falha ao serializar: {err}"),
        )
    })?;
    write_frame_bytes(writer, bytes).await
}

/// Escreve bytes JSON já serializados como um frame NDJSON (sem resserealizar).
pub async fn write_frame_bytes<W>(writer: &mut W, mut bytes: Vec<u8>) -> Result<(), RpcError>
where
    W: AsyncWrite + Unpin,
{
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(RpcError::invalid_request(format!(
            "frame de saída excede o limite de {MAX_FRAME_BYTES} bytes"
        )));
    }
    bytes.push(b'\n');
    writer
        .write_all(&bytes)
        .await
        .map_err(|err| RpcError::internal(format!("falha ao escrever frame: {err}")))?;
    writer
        .flush()
        .await
        .map_err(|err| RpcError::internal(format!("falha ao flush do frame: {err}")))?;
    Ok(())
}
