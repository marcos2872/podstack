// SPDX-License-Identifier: GPL-3.0-or-later
//! Camada de backend da GUI: cliente RPC em runtime próprio, comandos async
//! via canais e view models puros.

pub mod backend;
pub mod view_models;

pub use backend::{BackendCommand, BackendEvent, BackendHandle, ErrorInfo, TerminalTarget};
pub use view_models::*;
