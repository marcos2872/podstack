// SPDX-License-Identifier: GPL-3.0-or-later
//! Live region (`Announcer`) para toasts, seleção e status.

use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, IntoElement};

/// Nó 1×1 invisível com `role=status` e nome acessível; leitores de tela
/// anunciam mudanças de `message` (polite).
pub fn render_announcer(_theme: &Theme, message: &str) -> AnyElement {
    div()
        .id("announcer")
        .role(gpui::Role::Status)
        .aria_label(message.to_string())
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .w(px(1.0))
        .h(px(1.0))
        .opacity(0.0)
        .into_any_element()
}
