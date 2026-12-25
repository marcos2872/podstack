// SPDX-License-Identifier: GPL-3.0-or-later
//! `KeyValue` (§4.9): grade label 96 px / valor, cópia com check temporário.

use crate::components::focus_ring_visible;
use crate::components::ClickHandler;
use crate::icons::{icon, Icon};
use crate::theme::tokens::{self, MONO_FONT, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, SharedString};
use rust_i18n::t;

pub fn key_value_row(theme: &Theme, label: &str, value: &str, mono: bool) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_start()
        .gap(px(tokens::space::LG))
        .w_full()
        .py(px(tokens::space::XS))
        .child(
            div()
                .flex_none()
                .w(px(96.0))
                .text_color(p.text_muted)
                .text_size(px(tokens::SMALL.size))
                .line_height(px(tokens::SMALL.line))
                .font_family(UI_FONT)
                .child(label.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_color(p.text_primary)
                .text_size(px(if mono {
                    tokens::MONO.size
                } else {
                    tokens::BODY.size
                }))
                .line_height(px(if mono {
                    tokens::MONO.line
                } else {
                    tokens::BODY.line
                }))
                .font_family(if mono { MONO_FONT } else { UI_FONT })
                .whitespace_normal()
                .child(value.to_string()),
        )
}

/// Linha KeyValue com botão de copiar (sem toast; check inline).
pub fn key_value_copy_row(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: &str,
    value: &str,
    mono: bool,
    copied: bool,
    on_copy: Option<ClickHandler>,
) -> Div {
    let p = theme.palette;
    let row_id = id.into();
    let mut value_row = key_value_row(theme, label, value, mono);
    if let Some(cb) = on_copy {
        let btn_id = (row_id.clone(), "copy");
        let copy_glyph = if copied { Icon::Check } else { Icon::Copy };
        let copy_color = if copied {
            p.success_text
        } else {
            p.text_secondary
        };
        let hover = p.bg_hover;
        let focus = p.focus_ring;
        let btn = div()
            .id(btn_id)
            .role(gpui::Role::Button)
            .aria_label(t!("Copiar").to_string())
            .flex()
            .items_center()
            .justify_center()
            .flex_none()
            .size(px(tokens::size::TARGET_MIN))
            .rounded(px(tokens::radius::XS))
            .text_color(copy_color)
            .text_size(px(tokens::size::ICON))
            .cursor_pointer()
            .focusable()
            .tab_stop(true)
            .hover(move |s| s.bg(hover))
            .focus_visible(focus_ring_visible(focus))
            .on_click(move |ev, window, cx| cb(ev, window, cx))
            .child(icon(copy_glyph, tokens::size::ICON, copy_color));
        value_row = value_row.child(btn);
    }
    value_row
}

/// Valor longo em monospace com quebra.
pub fn key_value_wrap(theme: &Theme, label: &str, value: impl Into<SharedString>) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .flex_col()
        .gap(px(tokens::space::TWO_XS))
        .w_full()
        .py(px(tokens::space::XS))
        .child(
            div()
                .text_color(p.text_muted)
                .text_size(px(tokens::SMALL.size))
                .font_family(UI_FONT)
                .child(label.to_string()),
        )
        .child(
            div()
                .w_full()
                .text_color(p.text_primary)
                .text_size(px(tokens::MONO.size))
                .line_height(px(tokens::MONO.line))
                .font_family(MONO_FONT)
                .child(value.into()),
        )
}

/// Contêiner compacto para blocos KeyValue (gap 2 entre linhas; o chamador
/// separa seções com 20 px).
pub fn key_value_list() -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(tokens::space::TWO_XS))
        .w_full()
}
