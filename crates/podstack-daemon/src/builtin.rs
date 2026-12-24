// SPDX-License-Identifier: GPL-3.0-or-later
//! Serviço embutido `system.*`: `system.hello`, `system.status` e
//! `system.capabilities`.

use podstack_protocol::{codes, CallContext, RpcError, RpcService, API_VERSION};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;

/// Métodos do serviço embutido.
pub const METHODS: &[&str] = &["system.hello", "system.status", "system.capabilities"];

/// Serviço `system.*`.
#[derive(Debug, Clone)]
pub struct BuiltinService {
    daemon_version: String,
    engine_socket: String,
    capabilities: Vec<String>,
}

impl BuiltinService {
    pub fn new(engine_socket: impl Into<String>) -> Self {
        Self {
            daemon_version: env!("CARGO_PKG_VERSION").to_string(),
            engine_socket: engine_socket.into(),
            capabilities: METHODS.iter().map(|m| (*m).to_string()).collect(),
        }
    }

    /// Define a lista completa de métodos para `system.capabilities`.
    pub fn with_capabilities(mut self, mut methods: Vec<String>) -> Self {
        methods.sort();
        methods.dedup();
        self.capabilities = methods;
        self
    }

    pub fn daemon_version(&self) -> &str {
        &self.daemon_version
    }
}

impl RpcService for BuiltinService {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        _ctx: &'a CallContext,
    ) -> Pin<Box<dyn Future<Output = Option<Result<Value, RpcError>>> + Send + 'a>> {
        Box::pin(async move {
            match method {
                "system.hello" => {
                    if let Some(api) = params.get("api") {
                        let requested = api.as_u64().unwrap_or(0);
                        if requested != u64::from(API_VERSION) {
                            return Some(Err(RpcError::with_data(
                                codes::PODSTACK_API_MISMATCH,
                                format!(
                                    "apiVersion {requested} não suportada (esperada {API_VERSION})"
                                ),
                                json!({"apiVersion": API_VERSION, "requested": requested}),
                            )));
                        }
                    }
                    Some(Ok(json!({
                        "apiVersion": API_VERSION,
                        "daemonVersion": self.daemon_version,
                        "podman": {
                            "apiVersion": API_VERSION,
                            "socket": self.engine_socket,
                            "mode": "rootless",
                        }
                    })))
                }
                "system.status" => Some(Ok(json!({
                    "apiVersion": API_VERSION,
                    "daemonVersion": self.daemon_version,
                    "state": "ok",
                    "engine": {
                        "mode": "rootless",
                        "socket": self.engine_socket,
                        "reachable": false,
                        "note": "alcance do engine não é sondado por system.status; use o doctor",
                    },
                    "agent": {
                        "policy": "trusted",
                        "execEnabled": true,
                        "filesEnabled": true,
                    }
                }))),
                "system.capabilities" => Some(Ok(json!({
                    "apiVersion": API_VERSION,
                    "daemonVersion": self.daemon_version,
                    "methods": self.capabilities,
                }))),
                _ => None,
            }
        })
    }

    fn methods(&self) -> &'static [&'static str] {
        METHODS
    }
}
