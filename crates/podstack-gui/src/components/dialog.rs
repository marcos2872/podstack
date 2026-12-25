// SPDX-License-Identifier: GPL-3.0-or-later
//! Diálogo modal e confirmação destrutiva (§4.12).

use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, relative, Div, SharedString, Stateful};

/// Scrim em tela cheia que centraliza o diálogo. Use como último filho do
/// contêiner raiz `relative()`.
pub fn scrim(theme: &Theme) -> Div {
    div()
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .w_full()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme.scrim())
        // Modal bloqueia rolagem do fundo; o corpo rolável (se houver) está
        // mais acima na árvore e consome o evento antes do scrim.
        .on_scroll(|_, _, cx| cx.stop_propagation())
}

/// Card de diálogo (largura 440/520/680/840; altura máx. 78vh).
pub fn dialog_card(theme: &Theme, width: f32) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .flex_col()
        .w(px(width))
        .max_w(relative(0.96))
        .max_h(relative(0.78))
        .min_h(px(0.0))
        .rounded(px(radius::LG))
        .border_1()
        .border_color(p.border_default)
        .bg(p.bg_overlay)
        .shadow_2xl()
        .overflow_hidden()
}

pub fn dialog_header(theme: &Theme, title: impl Into<SharedString>) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens::space::LG))
        .h(px(size::DIALOG_HEADER))
        .px(px(tokens::space::XXL))
        .flex_none()
        .text_color(p.text_primary)
        .text_size(px(16.0))
        .font_weight(tokens::TITLE_CARD.weight)
        .font_family(tokens::UI_FONT)
        .child(div().flex_1().min_w(px(0.0)).truncate().child(title.into()))
}

pub fn dialog_body(theme: &Theme) -> Stateful<Div> {
    let p = theme.palette;
    div()
        .id("dialog-body")
        .flex()
        .flex_col()
        .gap(px(tokens::space::XL))
        .px(px(tokens::space::XXL))
        .py(px(tokens::space::XL))
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .scrollbar_width(px(4.0))
        .text_color(p.text_primary)
        .text_size(px(tokens::BODY.size))
        .font_family(tokens::UI_FONT)
}

pub fn dialog_footer(theme: &Theme) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(tokens::space::MD))
        .h(px(size::DIALOG_FOOTER))
        .px(px(tokens::space::XXL))
        .flex_none()
        .border_t_1()
        .border_color(p.border_subtle)
        .bg(p.bg_overlay)
}
