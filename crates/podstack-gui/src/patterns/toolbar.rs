// SPDX-License-Identifier: GPL-3.0-or-later
//! `Toolbar` (44/38 px) e barra de lote (§4.3).

use crate::theme::tokens::{self, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Div};

pub fn toolbar(theme: &Theme) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .gap(px(tokens::space::LG))
        .h(theme.toolbar_h())
        .flex_none()
        .px(px(tokens::space::XXL))
        .border_b_1()
        .border_color(p.border_subtle)
        .bg(p.bg_canvas)
        .text_color(p.text_secondary)
        .text_size(px(tokens::SMALL.size))
        .font_family(UI_FONT)
        .min_w(px(0.0))
}

pub fn toolbar_with(theme: &Theme, children: Vec<AnyElement>) -> Div {
    let mut bar = toolbar(theme);
    for child in children {
        bar = bar.child(child);
    }
    bar
}

pub fn batch_bar(theme: &Theme) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .gap(px(tokens::space::MD))
        .h(theme.toolbar_h())
        .flex_none()
        .px(px(tokens::space::XXL))
        .border_b_1()
        .border_color(p.accent_brand)
        .bg(p.accent_soft)
        .text_color(p.accent_text)
        .text_size(px(tokens::BODY.size))
        .font_weight(tokens::BODY_MEDIUM.weight)
        .font_family(UI_FONT)
}

pub fn spacer() -> Div {
    div().flex_1().min_w(px(0.0))
}

pub fn toolbar_count(theme: &Theme, text: impl Into<gpui::SharedString>) -> Div {
    div()
        .flex_none()
        .whitespace_nowrap()
        .text_color(theme.palette.text_secondary)
        .text_size(px(tokens::SMALL.size))
        .font_family(tokens::MONO_FONT)
        .child(text.into())
}
