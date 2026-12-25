// SPDX-License-Identifier: GPL-3.0-or-later
//! `Segmented` control (§4.8) para filtros de status.

use crate::components::focus_ring_visible;
use crate::theme::tokens::{self, radius};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, SharedString, Stateful};

pub fn segmented_bar(theme: &Theme) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .gap(px(tokens::space::TWO_XS))
        .p(px(tokens::space::TWO_XS))
        .rounded(px(radius::SM))
        .border_1()
        .border_color(p.border_subtle)
        .bg(p.bg_surface)
}

pub fn segment(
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
    let focus = p.focus_ring;
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_selected(active)
        .aria_label(aria)
        .flex()
        .items_center()
        .gap(px(tokens::space::XS))
        .h(px(
            (theme.control_h().as_f32() - 4.0).max(tokens::size::TARGET_MIN)
        ))
        .px(px(tokens::space::LG))
        .rounded(px(radius::XS))
        .bg(if active { p.bg_active } else { p.bg_surface })
        .text_color(if active {
            p.text_primary
        } else {
            p.text_secondary
        })
        .text_size(px(tokens::SMALL.size))
        .font_family(tokens::UI_FONT)
        .whitespace_nowrap()
        .cursor_pointer()
        .focusable()
        .tab_stop(true)
        .focus_visible(focus_ring_visible(focus))
        .when(!active, move |el| el.hover(move |s| s.bg(hover)))
        .child(label)
        .when_some(count, |el, n| {
            el.child(
                div()
                    .text_color(if active {
                        p.text_secondary
                    } else {
                        p.text_muted
                    })
                    .text_size(px(tokens::MONO_SM.size))
                    .font_family(tokens::MONO_FONT)
                    .child(n.to_string()),
            )
        })
}
