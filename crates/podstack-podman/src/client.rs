// SPDX-License-Identifier: GPL-3.0-or-later
//! Cliente HTTP/1.1 da API Libpod do Podman sobre Unix socket.
//!
//! - descobre a versão da API em `GET /_ping` (`libpod-api-version`/`api-version`);
//! - nunca usa TCP (somente Unix socket, Podman rootless/rootful local);
//! - mapeia erros HTTP/transporte para [`RpcError`] estável e redige detalhes;
//! - aplica timeouts e tetos de corpo para não estourar memória.

use crate::util::{
    conflict, engine_unavailable, error_with, internal_error, invalid_params_detail, not_found,
    timeout_error, with_query, HandlerResult,
};
use podstack_core::redact_str;
use podstack_protocol::{codes, RpcError};
use reqwest::header::HeaderMap;
use reqwest::Method;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DEFAULT_RESPONSE_CAP: usize = 32 * 1024 * 1024;

/// Resposta HTTP completa (corpo limitado).
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn json(&self) -> HandlerResult<Value> {
        if self.body.iter().all(|b| b.is_ascii_whitespace()) {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&self.body).map_err(|err| {
            internal_error(
                "Resposta inválida do engine.",
                Some(format!("JSON inválido: {err}")),
            )
        })
    }
}

/// Cliente Libpod clonável e thread-safe.
#[derive(Clone)]
pub struct LibpodClient {
    socket_path: String,
    http: Result<reqwest::Client, String>,
    api_version: Arc<Mutex<Option<String>>>,
}

impl std::fmt::Debug for LibpodClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibpodClient")
            .field("socket_path", &self.socket_path)
            .finish()
    }
}

impl LibpodClient {
    pub fn new(socket_path: impl Into<String>) -> Self {
        let socket_path = socket_path.into();
        let http = reqwest::Client::builder()
            .unix_socket(socket_path.clone())
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|err| format!("falha ao criar cliente HTTP: {err}"));
        Self {
            socket_path,
            http,
            api_version: Arc::new(Mutex::new(None)),
        }
    }

    pub fn socket_path(&self) -> &str {
        &self.socket_path
    }

    fn http(&self) -> HandlerResult<&reqwest::Client> {
        self.http.as_ref().map_err(|detail| {
            engine_unavailable(
                "Não foi possível inicializar o cliente HTTP do engine.",
                Some(redact_str(detail)),
            )
        })
    }

    fn api_version_cached(&self) -> Option<String> {
        match self.api_version.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    fn store_api_version(&self, version: &str) {
        match self.api_version.lock() {
            Ok(mut guard) => *guard = Some(version.to_string()),
            Err(poisoned) => *poisoned.into_inner() = Some(version.to_string()),
        }
    }

    /// Descobre/cacheia a versão da API Libpod via `GET /_ping`.
    pub async fn ensure_version(&self) -> HandlerResult<String> {
        if let Some(version) = self.api_version_cached() {
            return Ok(version);
        }
        let response = self
            .raw_send(
                Method::GET,
                "/_ping",
                None,
                Duration::from_secs(3),
                DEFAULT_RESPONSE_CAP,
            )
            .await?;
        if response.status != 200 {
            return Err(self.map_http_error(&response, "O Podman não respondeu ao ping."));
        }
        let mut version = response
            .headers
            .get("libpod-api-version")
            .or_else(|| response.headers.get("api-version"))
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .trim()
            .to_string();
        if !version.is_empty() && !version.starts_with('v') {
            version.insert(0, 'v');
        }
        if version
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '.' || c == 'v'))
        {
            version.clear();
        }
        self.store_api_version(&version);
        Ok(version)
    }

    fn versioned_path(&self, version: &str, suffix: &str) -> String {
        if version.is_empty() {
            format!("/libpod{suffix}")
        } else {
            format!("/{version}/libpod{suffix}")
        }
    }

    fn build_request(
        &self,
        method: Method,
        path: &str,
        body: Option<&(Vec<u8>, String)>,
        timeout: Duration,
    ) -> HandlerResult<reqwest::RequestBuilder> {
        let url = format!("http://localhost{path}");
        let mut builder = self
            .http()?
            .request(method, url)
            .timeout(timeout)
            .header("Connection", "close");
        if let Some((bytes, content_type)) = body {
            builder = builder
                .header("Content-Type", content_type.as_str())
                .body(bytes.clone());
        }
        Ok(builder)
    }

    /// Envia em um caminho absoluto (sem prefixo de versão).
    async fn raw_send(
        &self,
        method: Method,
        path: &str,
        body: Option<(Vec<u8>, String)>,
        timeout: Duration,
        max_bytes: usize,
    ) -> HandlerResult<HttpResponse> {
        let builder = self.build_request(method, path, body.as_ref(), timeout)?;
        let mut response =
            match tokio::time::timeout(timeout + Duration::from_secs(2), builder.send()).await {
                Ok(Ok(response)) => response,
                Ok(Err(err)) => return Err(self.map_transport_error(err)),
                Err(_) => {
                    return Err(timeout_error(
                        "Tempo limite ao falar com o Podman.",
                        Some(format!("socket: {}", self.socket_path)),
                    ))
                }
            };
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let mut bytes = Vec::new();
        loop {
            match tokio::time::timeout(timeout + Duration::from_secs(2), response.chunk()).await {
                Ok(Ok(Some(chunk))) => {
                    if bytes.len().saturating_add(chunk.len()) > max_bytes {
                        return Err(internal_error(
                            "Resposta do engine excedeu o limite de tamanho.",
                            Some(format!("limite: {max_bytes} bytes")),
                        ));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                Ok(Ok(None)) => break,
                Ok(Err(err)) => return Err(self.map_transport_error(err)),
                Err(_) => {
                    return Err(timeout_error(
                        "Tempo limite ao ler a resposta do Podman.",
                        Some(format!("socket: {}", self.socket_path)),
                    ))
                }
            }
        }
        Ok(HttpResponse {
            status,
            headers,
            body: bytes,
        })
    }

    /// Requisição versionada com corpo limitado.
    pub async fn send(
        &self,
        method: Method,
        suffix: &str,
        query: &[(&str, &str)],
        body: Option<(Vec<u8>, String)>,
        timeout: Duration,
        max_bytes: usize,
    ) -> HandlerResult<HttpResponse> {
        let version = self.ensure_version().await?;
        let path = with_query(&self.versioned_path(&version, suffix), query);
        self.raw_send(method, &path, body, timeout, max_bytes).await
    }

    pub async fn get(&self, suffix: &str, query: &[(&str, &str)]) -> HandlerResult<HttpResponse> {
        self.send(
            Method::GET,
            suffix,
            query,
            None,
            Duration::from_secs(30),
            DEFAULT_RESPONSE_CAP,
        )
        .await
    }

    pub async fn get_json(&self, suffix: &str, query: &[(&str, &str)]) -> HandlerResult<Value> {
        let response = self.get(suffix, query).await?;
        self.expect_success(&response, "Falha ao consultar o Podman.")?;
        response.json()
    }

    pub async fn send_json_body(
        &self,
        method: Method,
        suffix: &str,
        query: &[(&str, &str)],
        body: &Value,
        timeout: Duration,
    ) -> HandlerResult<HttpResponse> {
        let bytes = serde_json::to_vec(body).map_err(|err| {
            internal_error("Falha ao serializar requisição.", Some(err.to_string()))
        })?;
        self.send(
            method,
            suffix,
            query,
            Some((bytes, "application/json".into())),
            timeout,
            DEFAULT_RESPONSE_CAP,
        )
        .await
    }

    pub async fn post_empty(
        &self,
        suffix: &str,
        query: &[(&str, &str)],
        timeout: Duration,
    ) -> HandlerResult<HttpResponse> {
        self.send(
            Method::POST,
            suffix,
            query,
            None,
            timeout,
            DEFAULT_RESPONSE_CAP,
        )
        .await
    }

    pub async fn delete_ok(&self, suffix: &str, query: &[(&str, &str)]) -> HandlerResult<()> {
        let response = self
            .send(
                Method::DELETE,
                suffix,
                query,
                None,
                Duration::from_secs(60),
                DEFAULT_RESPONSE_CAP,
            )
            .await?;
        if matches!(response.status, 200 | 204) {
            Ok(())
        } else {
            Err(self.map_http_error(&response, "Falha ao remover no Podman."))
        }
    }

    pub fn expect_success(&self, response: &HttpResponse, fallback: &str) -> HandlerResult<()> {
        if (200..=299).contains(&response.status) {
            Ok(())
        } else {
            Err(self.map_http_error(response, fallback))
        }
    }

    /// Abre um stream de resposta (2xx); erro HTTP é lido e mapeado.
    pub async fn stream(
        &self,
        method: Method,
        suffix: &str,
        query: &[(&str, &str)],
        body: Option<(Vec<u8>, String)>,
        timeout: Duration,
    ) -> HandlerResult<reqwest::Response> {
        let version = self.ensure_version().await?;
        let path = with_query(&self.versioned_path(&version, suffix), query);
        let builder = self.build_request(method, &path, body.as_ref(), timeout)?;
        let response = match tokio::time::timeout(timeout, builder.send()).await {
            Ok(Ok(response)) => response,
            Ok(Err(err)) => return Err(self.map_transport_error(err)),
            Err(_) => {
                return Err(timeout_error(
                    "Tempo limite ao iniciar o stream do Podman.",
                    Some(format!("socket: {}", self.socket_path)),
                ))
            }
        };
        let status = response.status().as_u16();
        if (200..=299).contains(&status) {
            return Ok(response);
        }
        let headers = response.headers().clone();
        let mut body = Vec::new();
        let mut response = response;
        while let Ok(Some(chunk)) = response.chunk().await {
            if body.len().saturating_add(chunk.len()) > 512 * 1024 {
                break;
            }
            body.extend_from_slice(&chunk);
        }
        let error_response = HttpResponse {
            status,
            headers,
            body,
        };
        Err(self.map_http_error(&error_response, "Falha ao abrir stream no Podman."))
    }

    /// Baixa um endpoint binário para um arquivo temporário irmão e só
    /// publica no destino com rename atômico após sucesso.
    pub async fn download_to_file(
        &self,
        suffix: &str,
        query: &[(&str, &str)],
        destination: &str,
        timeout: Duration,
        max_bytes: u64,
    ) -> HandlerResult<u64> {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::atomic::{AtomicU64, Ordering};
        use tokio::io::AsyncWriteExt;

        if destination.trim().is_empty() {
            return Err(crate::util::invalid_params("Informe o arquivo de destino."));
        }
        let mut response = self
            .stream(Method::GET, suffix, query, None, timeout)
            .await?;
        let path = std::path::Path::new(destination);
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."));
        if parent != std::path::Path::new(".") {
            tokio::fs::create_dir_all(parent).await.map_err(|err| {
                crate::util::internal_error(
                    "Não foi possível criar o diretório de destino.",
                    Some(err.to_string()),
                )
            })?;
        }
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "download".to_string());
        static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(
            ".{file_name}.podstack-tmp-{}-{seq}",
            std::process::id()
        ));
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .await
            .map_err(|err| {
                crate::util::internal_error(
                    "Não foi possível gravar o arquivo de destino.",
                    Some(err.to_string()),
                )
            })?;
        let _ = tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).await;
        let mut total = 0u64;
        let result: HandlerResult<u64> = async {
            loop {
                match tokio::time::timeout(timeout, response.chunk()).await {
                    Ok(Ok(Some(chunk))) => {
                        total = total.saturating_add(chunk.len() as u64);
                        if total > max_bytes {
                            return Err(internal_error(
                                "Arquivo exportado excedeu o limite de tamanho.",
                                Some(format!("limite: {max_bytes} bytes")),
                            ));
                        }
                        file.write_all(&chunk).await.map_err(|err| {
                            internal_error(
                                "Não foi possível gravar o arquivo de destino.",
                                Some(err.to_string()),
                            )
                        })?;
                    }
                    Ok(Ok(None)) => break,
                    Ok(Err(err)) => return Err(self.map_transport_error(err)),
                    Err(_) => {
                        return Err(timeout_error(
                            "Tempo limite ao baixar arquivo do Podman.",
                            None,
                        ))
                    }
                }
            }
            file.flush().await.map_err(|err| {
                internal_error(
                    "Não foi possível finalizar o arquivo de destino.",
                    Some(err.to_string()),
                )
            })?;
            file.sync_all().await.map_err(|err| {
                internal_error(
                    "Não foi possível sincronizar o arquivo de destino.",
                    Some(err.to_string()),
                )
            })?;
            Ok(total)
        }
        .await;
        drop(file);
        if let Err(err) = result {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(err);
        }
        let _ = tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).await;
        if let Err(err) = tokio::fs::rename(&tmp, path).await {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(crate::util::internal_error(
                "Não foi possível finalizar o arquivo de destino.",
                Some(err.to_string()),
            ));
        }
        result
    }

    /// Mapeia erros de transporte (socket ausente/recusa/timeout).
    pub fn map_transport_error(&self, err: reqwest::Error) -> RpcError {
        let detail = redact_str(&err.to_string());
        if err.is_timeout() {
            return timeout_error("Tempo limite ao falar com o Podman.", Some(detail));
        }
        if err.is_connect() {
            return engine_unavailable(
                "O engine Podman está indisponível.",
                Some(format!("socket {}: {detail}", self.socket_path)),
            );
        }
        if err.is_body() || err.is_decode() {
            return internal_error("Falha ao ler a resposta do engine.", Some(detail));
        }
        engine_unavailable(
            "Falha de comunicação com o engine Podman.",
            Some(format!("socket {}: {detail}", self.socket_path)),
        )
    }

    /// Mapeia status HTTP/corpo de erro do Libpod para `RpcError` estável.
    pub fn map_http_error(&self, response: &HttpResponse, fallback: &str) -> RpcError {
        let body_text = String::from_utf8_lossy(&response.body);
        let mut message = fallback.to_string();
        let mut detail = String::new();
        if let Ok(Value::Object(object)) = serde_json::from_str::<Value>(&body_text) {
            if let Some(engine_message) = object
                .get("message")
                .or_else(|| object.get("cause"))
                .and_then(|v| v.as_str())
            {
                if !engine_message.trim().is_empty() {
                    message = engine_message.trim().to_string();
                }
            }
            if let Some(cause) = object.get("cause").and_then(|v| v.as_str()) {
                detail = cause.trim().to_string();
            }
        }
        if detail.is_empty() {
            let trimmed = body_text.trim();
            if !trimmed.is_empty() {
                detail = trimmed.chars().take(512).collect();
            }
        }
        let detail = redact_str(&detail);
        let detail_opt = if detail.is_empty() {
            None
        } else {
            Some(detail)
        };
        match response.status {
            404 => not_found(redact_str(&message), detail_opt),
            409 => conflict(redact_str(&message), detail_opt, None),
            400 | 422 => {
                invalid_params_detail(redact_str(&message), detail_opt.unwrap_or_default())
            }
            401 | 403 => error_with(
                codes::PODSTACK_PERMISSION_DENIED,
                redact_str(&message),
                detail_opt,
                None,
                false,
            ),
            408 | 504 => timeout_error(redact_str(&message), detail_opt),
            502 | 503 => engine_unavailable(redact_str(&message), detail_opt),
            _ => internal_error(redact_str(&message), detail_opt),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn download_to_file_failure_preserves_existing_destination() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("podman.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf).await.unwrap();
            // Declara 100 bytes e envia só 5, fechando em seguida.
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nhello",
                )
                .await
                .unwrap();
            let _ = stream.shutdown().await;
        });
        let client = LibpodClient::new(socket.to_string_lossy().into_owned());
        client.store_api_version("v5.0.0");
        let dest = dir.path().join("backup.tar");
        std::fs::write(&dest, b"old-backup").unwrap();
        let err = client
            .download_to_file(
                "/containers/c/export",
                &[],
                &dest.to_string_lossy(),
                Duration::from_secs(2),
                1024,
            )
            .await
            .expect_err("stream truncado deve falhar");
        assert_eq!(err.error_code(), "PODSTACK_INTERNAL");
        assert_eq!(std::fs::read(&dest).unwrap(), b"old-backup");
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains("podstack-tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temporário vazou: {leftovers:?}");
        let _ = server.await;
    }
}
