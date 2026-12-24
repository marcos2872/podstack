// SPDX-License-Identifier: GPL-3.0-or-later
//! `EmptyState` (§4.15): ilustração derivada da cápsula/camadas + ações.

use crate::theme::tokens::{self, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, SharedString};

pub fn empty_state(
    theme: &Theme,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(tokens::space::MD))
        .max_w(px(size::EMPTY_MAX))
        .py(px(tokens::space::XGAP))
        .child(
            div()
                .text_color(p.text_muted)
                .text_size(px(size::ILLUSTRATION))
                .line_height(px(size::ILLUSTRATION))
                .font_family(tokens::MONO_FONT)
                .child("▤"),
        )
        .child(
            div()
                .text_color(p.text_primary)
                .text_size(px(tokens::TITLE_CARD.size))
                .font_weight(tokens::TITLE_CARD.weight)
                .font_family(tokens::UI_FONT)
                .child(title.into()),
        )
        .child(
            div()
                .text_color(p.text_secondary)
                .text_size(px(tokens::BODY.size))
                .line_height(px(tokens::BODY.line))
                .font_family(tokens::UI_FONT)
                .text_center()
                .child(body.into()),
        )
}

/// Variante compacta para busca/filtro sem resultado (sem ilustração).
pub fn empty_state_compact(
    theme: &Theme,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(tokens::space::SM))
        .py(px(tokens::space::XXXL))
        .max_w(px(size::EMPTY_MAX))
        .child(
            div()
                .text_color(p.text_primary)
                .text_size(px(14.0))
                .font_weight(tokens::TITLE_CARD.weight)
                .font_family(tokens::UI_FONT)
                .child(title.into()),
        )
        .child(
            div()
                .text_color(p.text_secondary)
                .text_size(px(tokens::SMALL.size))
                .font_family(tokens::UI_FONT)
                .child(body.into()),
        )
}
