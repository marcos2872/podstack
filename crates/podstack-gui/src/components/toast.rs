// SPDX-License-Identifier: GPL-3.0-or-later
//! Toast (§4.14): canto inferior direito, máx. 3 empilhados.

use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Danger,
}

pub fn toast_card(theme: &Theme, kind: ToastKind) -> Div {
    let p = theme.palette;
    let (fg, glyph) = match kind {
        ToastKind::Info => (p.info_fg, "i"),
        ToastKind::Success => (p.success_fg, "✓"),
        ToastKind::Warning => (p.warning_fg, "!"),
        ToastKind::Danger => (p.danger_fg, "!"),
    };
    div()
        .flex()
        .items_start()
        .gap(px(tokens::space::LG))
        .w(px(size::TOAST_WIDTH))
        .p(px(tokens::space::LG))
        .rounded(px(radius::MD))
        .border_1()
        .border_color(p.border_default)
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
