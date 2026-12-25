// SPDX-License-Identifier: GPL-3.0-or-later
//! `Switch` (§4.7): preferências aplicadas na hora.

use crate::components::focus_ring_visible;
use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, SharedString, Stateful, Toggled};

pub fn switch(
    theme: &Theme,
    id: impl Into<ElementId>,
    checked: bool,
    label: Option<SharedString>,
    disabled: bool,
) -> Stateful<Div> {
    let p = theme.palette;
    let aria = label
        .clone()
        .unwrap_or_else(|| SharedString::from("Switch"));
    let focus = p.focus_ring;
    let el = div()
        .id(id)
        .role(gpui::Role::Switch)
        .aria_toggled(if checked {
            Toggled::True
        } else {
            Toggled::False
        })
        .aria_label(aria)
        .flex()
        .items_center()
        .gap(px(tokens::space::MD))
        .min_h(px(size::TARGET_MIN))
        .rounded(px(radius::SM))
        .focus_visible(focus_ring_visible(focus))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .focusable()
                .tab_stop(true)
                .hover(move |s| s.bg(p.bg_hover))
        })
        .child(
            div()
                .flex()
                .items_center()
                .w(px(34.0))
                .h(px(20.0))
                .p(px(tokens::space::TWO_XS))
                .rounded(px(radius::PILL))
                .border_1()
                .border_color(if disabled {
                    p.border_subtle
                } else if checked {
                    p.accent_fill
                } else {
                    p.border_control
                })
                .bg(if disabled {
                    p.bg_active
                } else if checked {
                    p.accent_fill
                } else {
                    p.bg_active
                })
                .justify_start()
                .when(checked, |el| el.justify_end())
                .child(div().size(px(16.0)).rounded_full().bg(if disabled {
                    p.text_disabled
                } else if checked {
                    p.text_on_accent
                } else {
                    p.text_secondary
                })),
        );
    match label {
        Some(label) => el.child(
            div()
                .text_color(if disabled {
                    p.text_disabled
                } else {
                    p.text_primary
                })
                .text_size(px(tokens::BODY.size))
                .font_family(tokens::UI_FONT)
                .child(label),
        ),
        None => el,
    }
}
