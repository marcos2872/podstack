// SPDX-License-Identifier: GPL-3.0-or-later
//! Trait implementado por cada domínio do daemon (`EngineService`,
//! `MachinesService`, `BuiltinService`, ...).

use crate::error::RpcError;
use crate::request::CallContext;
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;

/// Future devolvido por [`RpcService::handle`]: boxed e `Send`, mantendo o
/// serviço emprestado por `'a` para permitir `Arc<dyn RpcService>`.
pub type RpcFuture<'a> = Pin<Box<dyn Future<Output = Option<Result<Value, RpcError>>> + Send + 'a>>;

/// Serviço RPC. `handle` devolve `None` quando o método não pertence ao
/// serviço (o daemon tenta o próximo e, se nenhum aceitar, responde
/// `METHOD_NOT_FOUND`). Métodos conhecidos porém ainda não implementados
/// devem devolver `Some(Err(RpcError::not_implemented(method)))`.
pub trait RpcService: Send + Sync {
    /// Processa uma chamada. O boxed future mantém o serviço emprestado por
    /// `'a`; a assinatura é congelada para permitir `Arc<dyn RpcService>`.
    fn handle<'a>(&'a self, method: &'a str, params: Value, ctx: &'a CallContext) -> RpcFuture<'a>;

    /// Métodos (ou prefixos `foo.*`) que este serviço declara.
    fn methods(&self) -> &'static [&'static str];

    /// `true` se o método é declarado por este serviço.
    fn owns(&self, method: &str) -> bool {
        self.methods().iter().any(|pattern| {
            if let Some(prefix) = pattern.strip_suffix('*') {
                method.starts_with(prefix)
            } else {
                *pattern == method
            }
        })
    }
}
