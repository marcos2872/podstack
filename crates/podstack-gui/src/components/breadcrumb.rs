// SPDX-License-Identifier: GPL-3.0-or-later
//! `Breadcrumb` de detalhe (§4.16): ← + pai / atual.

use crate::icons::{icon, Icon};
use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, SharedString, Stateful};
use rust_i18n::t;

pub fn breadcrumb_back(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let p = theme.palette;
    let label: SharedString = label.into();
    let hover = p.bg_hover;
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(t!("Voltar para %{label}", label = label).to_string())
        .flex()
        .items_center()
        .gap(px(tokens::space::XS))
        .h(px(size::TARGET_MIN))
        .px(px(tokens::space::SM))
        .rounded(px(radius::SM))
        .text_color(p.text_secondary)
        .text_size(px(tokens::BODY.size))
        .font_family(tokens::UI_FONT)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(icon(
            Icon::ChevronLeft,
            tokens::size::ICON_SM,
            p.text_secondary,
        ))
        .child(label)
}

pub fn breadcrumb_current(theme: &Theme, label: impl Into<SharedString>) -> Div {
    div()
        .text_color(theme.palette.text_primary)
        .text_size(px(tokens::BODY.size))
        .font_weight(tokens::BODY_MEDIUM.weight)
        .font_family(tokens::UI_FONT)
        .child(label.into())
}
