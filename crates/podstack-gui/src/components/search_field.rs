// SPDX-License-Identifier: GPL-3.0-or-later
//! `SearchField` (§4.7): ícone, placeholder contextual, limpar e dica `Ctrl+F`.

use crate::components::focus_ring_visible;
use crate::components::{ClickHandler, MouseDownHandler};
use crate::icons::{icon, Icon};
use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, FocusHandle, SharedString, Stateful};
use rust_i18n::t;

pub fn search_field(
    theme: &Theme,
    id: impl Into<ElementId>,
    query: &str,
    placeholder: &str,
    focus: &FocusHandle,
    on_clear: Option<ClickHandler>,
    on_click_focus: Option<MouseDownHandler>,
) -> Stateful<Div> {
    let p = theme.palette;
    let is_empty = query.is_empty();
    let focus_ring = p.focus_ring;
    let mut row = div()
        .id(id)
        .track_focus(focus)
        .role(gpui::Role::SearchInput)
        .aria_label(placeholder.to_string())
        .aria_value(query.to_string())
        .aria_placeholder(placeholder.to_string())
        .flex()
        .items_center()
        .gap(px(tokens::space::MD))
        .h(px(theme.control_h().as_f32()))
        .w(px(size::SEARCH_WIDTH))
        .min_w(px(180.0))
        .px(px(tokens::space::LG))
        .rounded(px(radius::SM))
        .border_1()
        .border_color(p.border_control)
        .bg(p.bg_raised)
        .focus_visible(move |s| {
            let s = focus_ring_visible(focus_ring)(s);
            s.border_color(focus_ring)
        });
    if let Some(cb) = on_click_focus {
        row = row.on_mouse_down(gpui::MouseButton::Left, move |ev, window, cx| {
            cb(ev, window, cx)
        });
    }
    let border_strong = p.border_strong;
    row = row
        .cursor_text()
        .hover(move |s| s.border_color(border_strong));
    row = row.child(
        div()
            .flex_none()
            .child(icon(Icon::Search, tokens::size::ICON, p.text_muted)),
    );
    if is_empty {
        row = row.child(
            div()
                .flex_1()
                .text_color(p.text_muted)
                .text_size(px(tokens::BODY.size))
                .line_height(px(tokens::BODY.line))
                .font_family(tokens::UI_FONT)
                .truncate()
                .child(placeholder.to_string()),
        );
    } else {
        row = row.child(
            div()
                .flex_1()
                .text_color(p.text_primary)
                .text_size(px(tokens::BODY.size))
                .line_height(px(tokens::BODY.line))
                .font_family(tokens::UI_FONT)
                .truncate()
                .child(query.to_string()),
        );
    }
    if !is_empty {
        if let Some(cb) = on_clear {
            row = row.child(
                div()
                    .id(("search-clear", 0usize))
                    .role(gpui::Role::Button)
                    .aria_label(t!("Limpar busca").to_string())
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(size::TARGET_MIN))
                    .rounded(px(radius::XS))
                    .text_color(p.text_secondary)
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(focus_ring_visible(focus_ring))
                    .hover(move |s| s.bg(p.bg_hover))
                    .on_click(move |ev, window, cx| cb(ev, window, cx))
                    .child(icon(Icon::X, 14.0, p.text_secondary)),
            );
        }
    } else {
        row = row.child(
            div()
                .id("search-hint")
                .flex_none()
                .px(px(tokens::space::XS))
                .py(px(tokens::space::TWO_XS))
                .rounded(px(radius::XS))
                .border_1()
                .border_color(p.border_subtle)
                .bg(p.bg_surface)
                .text_color(p.text_muted)
                .text_size(px(tokens::MONO_SM.size))
                .font_family(tokens::MONO_FONT)
                .in_focus(|s| s.opacity(0.0))
                .child("Ctrl+F"),
        );
    }
    row
}

/// Placeholder de busca contextual por seção.
pub fn search_placeholder(section: &str) -> SharedString {
    SharedString::from(t!("Buscar %{section}…", section = section).to_string())
}
