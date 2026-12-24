// SPDX-License-Identifier: GPL-3.0-or-later
//! Tema do PodStack (estrutura conforme `docs/port/05-design-system.md` §8.1).
//!
//! O agente de GUI implementa `Theme` (Global), `ThemeMode`, `Density` e a
//! resolução sistema→tema; os tokens de cor/espaço/tipografia ficam em
//! [`tokens`], e a paleta ANSI do terminal em [`code`].

pub mod code;
pub mod tokens;

/// Modo de tema selecionável nas Configurações.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    /// Segue a preferência do sistema.
    #[default]
    System,
    /// Tema escuro (assinatura).
    Dark,
    /// Tema claro.
    Light,
}

/// Densidade da interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Density {
    /// Linhas de 36 px.
    #[default]
    Comfortable,
    /// Linhas de 30 px.
    Compact,
}
