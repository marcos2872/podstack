// SPDX-License-Identifier: GPL-3.0-or-later
//! Abas (§4.8): underline 2 px na ativa, contador opcional.

use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, SharedString, Stateful};

pub fn tab_bar(theme: &Theme) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .gap(px(tokens::space::TWO_XS))
        .h(px(size::TABS))
        .w_full()
        .border_b_1()
        .border_color(p.border_subtle)
}

pub fn tab(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    count: Option<usize>,
    active: bool,
) -> Stateful<Div> {
    let p = theme.palette;
    let label: SharedString = label.into();
    let aria = SharedString::from(label.to_string());
    let hover = p.bg_hover;
    div()
        .id(id)
        .role(gpui::Role::Tab)
        .aria_selected(active)
        .aria_label(aria)
        .flex()
        .items_center()
        .gap(px(tokens::space::SM))
        .h_full()
        .px(px(tokens::space::LG))
        .rounded_t(px(radius::SM))
        .border_b_2()
        .border_color(if active { p.accent_brand } else { p.bg_surface })
        .text_color(if active {
            p.text_primary
        } else {
            p.text_secondary
        })
        .text_size(px(tokens::BODY.size))
        .font_weight(if active {
            tokens::BODY_MEDIUM.weight
        } else {
            tokens::BODY.weight
        })
        .font_family(tokens::UI_FONT)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(label)
        .when_some(count, |el, n| {
            el.child(
                div()
                    .text_color(p.text_muted)
                    .text_size(px(tokens::MONO_SM.size))
                    .font_family(tokens::MONO_FONT)
                    .child(n.to_string()),
            )
        })
}
