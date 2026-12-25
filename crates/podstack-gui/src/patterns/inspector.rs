// SPDX-License-Identifier: GPL-3.0-or-later
//! `Inspector` (360 px, drawer <1100) e `InspectorBody` (§4.9).

use crate::theme::tokens::{self, radius, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, SharedString, Stateful};
use rust_i18n::t;

pub fn inspector_panel(theme: &Theme, width: f32, drawer: bool) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .border_l_1()
        .border_color(if drawer {
            p.border_default
        } else {
            p.border_subtle
        })
        .bg(p.bg_surface)
        .text_color(p.text_primary)
        .font_family(UI_FONT)
        .when(drawer, |el| {
            el.absolute().top(px(0.0)).right(px(0.0)).shadow_2xl()
        })
}

pub fn inspector_header(theme: &Theme) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens::space::MD))
        .h(px(44.0))
        .flex_none()
        .px(px(tokens::space::XL))
        .border_b_1()
        .border_color(p.border_subtle)
}

pub fn inspector_body(_theme: &Theme) -> Stateful<Div> {
    div()
        .id("inspector-body")
        .flex()
        .flex_col()
        .gap(px(tokens::space::XXL))
        .flex_1()
        .min_h(px(0.0))
        .p(px(tokens::space::XL))
        .overflow_y_scroll()
        .text_size(px(tokens::BODY.size))
        .line_height(px(tokens::BODY.line))
}

pub fn inspector_section(theme: &Theme, title: &str) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .flex_col()
        .gap(px(tokens::space::MD))
        .w_full()
        .child(
            div()
                .text_color(p.text_muted)
                .text_size(px(tokens::LABEL.size))
                .font_weight(tokens::LABEL.weight)
                .font_family(UI_FONT)
                .child(title.to_string()),
        )
}

pub fn inspector_empty_hint(theme: &Theme) -> Div {
    inspector_empty_hint_text(
        theme,
        t!("Selecione um recurso para ver os detalhes.").to_string(),
    )
}

/// Variante com copy contextual (ex.: conexão/evento) via `t!` no chamador.
pub fn inspector_empty_hint_text(theme: &Theme, message: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(tokens::space::MD))
        .flex_1()
        .p(px(tokens::space::XXXL))
        .text_color(theme.palette.text_secondary)
        .text_size(px(tokens::BODY.size))
        .font_family(UI_FONT)
        .text_center()
        .child(message.into())
}

pub fn inspector_error_banner(theme: &Theme, message: &str) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens::space::MD))
        .w_full()
        .p(px(tokens::space::MD))
        .rounded(px(radius::SM))
        .border_1()
        .border_color(p.danger_fg)
        .bg(p.danger_soft)
        .text_color(p.danger_text)
        .text_size(px(tokens::SMALL.size))
        .font_family(UI_FONT)
        .min_w(px(0.0))
        .whitespace_normal()
        .child(message.to_string())
}

pub fn inspector_width(theme: &Theme, drawer: bool, wide: bool) -> f32 {
    let _ = theme;
    if drawer {
        size::INSPECTOR
    } else if wide {
        size::INSPECTOR_WIDE
    } else {
        size::INSPECTOR
    }
}
