// SPDX-License-Identifier: GPL-3.0-or-later
//! `Checkbox` e `Radio` (§4.7).

use crate::components::focus_ring_visible;
use crate::icons::{icon, Icon};
use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, SharedString, Stateful, Toggled};

pub fn checkbox(
    theme: &Theme,
    id: impl Into<ElementId>,
    checked: bool,
    indeterminate: bool,
    label: impl Into<SharedString>,
    disabled: bool,
) -> Stateful<Div> {
    let p = theme.palette;
    let label: SharedString = label.into();
    let toggled = if indeterminate {
        Toggled::Mixed
    } else if checked {
        Toggled::True
    } else {
        Toggled::False
    };
    let glyph: Option<Icon> = if indeterminate {
        Some(Icon::Minus)
    } else if checked {
        Some(Icon::Check)
    } else {
        None
    };
    let hover = p.bg_hover;
    let focus = p.focus_ring;
    div()
        .id(id)
        .role(gpui::Role::CheckBox)
        .aria_toggled(toggled)
        .aria_label(label.clone())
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
                .hover(move |s| s.bg(hover))
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(size::CHECKBOX))
                .rounded(px(radius::XS))
                .border_1()
                .border_color(if disabled {
                    p.border_subtle
                } else if checked || indeterminate {
                    p.accent_fill
                } else {
                    p.border_control
                })
                .bg(if disabled {
                    if checked || indeterminate {
                        p.bg_active
                    } else {
                        p.bg_surface
                    }
                } else if checked || indeterminate {
                    p.accent_fill
                } else {
                    p.bg_raised
                })
                .when_some(glyph, |el, glyph| {
                    el.child(icon(
                        glyph,
                        12.0,
                        if disabled {
                            p.text_disabled
                        } else {
                            p.text_on_accent
                        },
                    ))
                }),
        )
        .child(
            div()
                .text_color(if disabled {
                    p.text_disabled
                } else {
                    p.text_primary
                })
                .text_size(px(tokens::BODY.size))
                .line_height(px(tokens::BODY.line))
                .font_family(tokens::UI_FONT)
                .child(label),
        )
}

pub fn radio(
    theme: &Theme,
    id: impl Into<ElementId>,
    selected: bool,
    label: impl Into<SharedString>,
    disabled: bool,
) -> Stateful<Div> {
    let p = theme.palette;
    let label: SharedString = label.into();
    let hover = p.bg_hover;
    let focus = p.focus_ring;
    div()
        .id(id)
        .role(gpui::Role::RadioButton)
        .aria_toggled(if selected {
            Toggled::True
        } else {
            Toggled::False
        })
        .aria_label(label.clone())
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
                .hover(move |s| s.bg(hover))
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(size::CHECKBOX))
                .rounded_full()
                .border_1()
                .border_color(if disabled {
                    p.border_subtle
                } else if selected {
                    p.accent_fill
                } else {
                    p.border_control
                })
                .bg(if disabled { p.bg_surface } else { p.bg_raised })
                .when(selected, |el| {
                    el.child(div().size(px(8.0)).rounded_full().bg(if disabled {
                        p.text_disabled
                    } else {
                        p.accent_fill
                    }))
                }),
        )
        .child(
            div()
                .text_color(if disabled {
                    p.text_disabled
                } else {
                    p.text_primary
                })
                .text_size(px(tokens::BODY.size))
                .line_height(px(tokens::BODY.line))
                .font_family(tokens::UI_FONT)
                .child(label),
        )
}
