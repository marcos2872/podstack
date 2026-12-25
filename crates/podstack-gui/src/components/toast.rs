// SPDX-License-Identifier: GPL-3.0-or-later
//! Toast (§4.14): canto inferior direito, máx. 3 empilhados.

use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, SharedString, Stateful};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Danger,
}

pub fn toast_card(theme: &Theme, kind: ToastKind) -> Div {
    let p = theme.palette;
    let (fg, glyph) = toast_tone(theme, kind);
    let border = match kind {
        ToastKind::Danger => p.danger_fg.opacity(0.45),
        ToastKind::Warning => p.warning_fg.opacity(0.45),
        _ => p.border_default,
    };
    div()
        .flex()
        .items_start()
        .gap(px(tokens::space::LG))
        .w(px(size::TOAST_WIDTH))
        .max_w(px(size::TOAST_WIDTH))
        .p(px(tokens::space::LG))
        .rounded(px(radius::MD))
        .border_1()
        .border_color(border)
        .bg(p.bg_overlay)
        .shadow_lg()
        .text_color(p.text_primary)
        .child(
            div()
                .flex_none()
                .text_color(fg)
                .text_size(px(tokens::size::ICON))
                .font_weight(tokens::BODY_MEDIUM.weight)
                .child(glyph),
        )
}

/// Variante com id/role para o cartão de toast (leitores de tela).
pub fn toast_card_accessible(
    theme: &Theme,
    id: impl Into<gpui::ElementId>,
    kind: ToastKind,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let role = if matches!(kind, ToastKind::Danger) {
        gpui::Role::Alert
    } else {
        gpui::Role::Status
    };
    toast_card(theme, kind)
        .id(id)
        .role(role)
        .aria_label(label.into())
}

fn toast_tone(theme: &Theme, kind: ToastKind) -> (gpui::Rgba, &'static str) {
    let p = theme.palette;
    match kind {
        ToastKind::Info => (p.info_fg, "i"),
        ToastKind::Success => (p.success_fg, "✓"),
        ToastKind::Warning => (p.warning_fg, "!"),
        ToastKind::Danger => (p.danger_fg, "!"),
    }
}

/// Erros (Danger) são persistentes até serem fechados/resolvidos; avisos podem
/// expirar. Callers (ex.: `app.rs`) devem usar este predicado para o TTL.
pub fn toast_is_persistent(kind: ToastKind) -> bool {
    matches!(kind, ToastKind::Danger)
}
