// SPDX-License-Identifier: GPL-3.0-or-later
//! `PageHeader` (56 px): título 22/600 + subtítulo 12 muted + ações.

use crate::theme::tokens::{self, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Div, IntoElement, SharedString};

pub fn page_header(
    theme: &Theme,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    actions: Vec<AnyElement>,
) -> Div {
    let p = theme.palette;
    let subtitle = subtitle.into();
    let mut right = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(tokens::space::MD));
    for action in actions {
        right = right.child(action);
    }
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens::space::XL))
        .h(px(size::HEADER))
        .flex_none()
        .px(px(tokens::space::XXL))
        .border_b_1()
        .border_color(p.border_subtle)
        .bg(p.bg_canvas)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap(px(tokens::space::TWO_XS))
                .min_w(px(0.0))
                .child(
                    div()
                        .text_color(p.text_primary)
                        .text_size(px(tokens::TITLE_PAGE.size))
                        .line_height(px(tokens::TITLE_PAGE.line))
                        .font_weight(tokens::TITLE_PAGE.weight)
                        .font_family(UI_FONT)
                        .truncate()
                        .child(title.into()),
                )
                .when(!subtitle.is_empty(), |el| {
                    el.child(
                        div()
                            .text_color(p.text_muted)
                            .text_size(px(tokens::SMALL.size))
                            .font_family(UI_FONT)
                            .truncate()
                            .child(subtitle),
                    )
                }),
        )
        .child(right)
}

/// Cabeçalho com breadcrumb de detalhe (máquina).
pub fn detail_header(
    theme: &Theme,
    breadcrumb: impl IntoElement,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    actions: Vec<AnyElement>,
) -> Div {
    let p = theme.palette;
    let subtitle = subtitle.into();
    let mut right = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(tokens::space::MD));
    for action in actions {
        right = right.child(action);
    }
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens::space::XL))
        .h(px(size::HEADER))
        .flex_none()
        .px(px(tokens::space::XXL))
        .border_b_1()
        .border_color(p.border_subtle)
        .bg(p.bg_canvas)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens::space::LG))
                .min_w(px(0.0))
                .child(breadcrumb)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap(px(tokens::space::TWO_XS))
                        .min_w(px(0.0))
                        .child(
                            div()
                                .text_color(p.text_primary)
                                .text_size(px(tokens::TITLE_PAGE.size))
                                .line_height(px(tokens::TITLE_PAGE.line))
                                .font_weight(tokens::TITLE_PAGE.weight)
                                .font_family(UI_FONT)
                                .truncate()
                                .child(title.into()),
                        )
                        .when(!subtitle.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_color(p.text_muted)
                                    .text_size(px(tokens::SMALL.size))
                                    .font_family(UI_FONT)
                                    .truncate()
                                    .child(subtitle),
                            )
                        }),
                ),
        )
        .child(right)
}
