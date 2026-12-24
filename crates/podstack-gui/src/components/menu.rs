// SPDX-License-Identifier: GPL-3.0-or-later
//! Menu dropdown / menu de contexto (§4.13).

use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, SharedString, Stateful};

pub fn menu_panel(theme: &Theme) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .flex_col()
        .p(px(tokens::space::XS))
        .min_w(px(size::MENU_MIN_W))
        .max_w(px(size::MENU_MAX_W))
        .rounded(px(radius::MD))
        .border_1()
        .border_color(p.border_default)
        .bg(p.bg_overlay)
        .shadow_lg()
}

pub fn menu_item(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    shortcut: Option<&str>,
    danger: bool,
    disabled: bool,
) -> Stateful<Div> {
    let p = theme.palette;
    let label: SharedString = label.into();
    let aria = label.clone();
    let hover_bg = if danger { p.danger_soft } else { p.bg_hover };
    let fg = if disabled {
        p.text_disabled
    } else if danger {
        p.danger_text
    } else {
        p.text_primary
    };
    let mut el = div()
        .id(id)
        .role(gpui::Role::MenuItem)
        .aria_label(aria)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens::space::LG))
        .h(px(theme.menu_item_h().as_f32()))
        .px(px(tokens::space::MD))
        .rounded(px(radius::SM))
        .text_color(fg)
        .text_size(px(tokens::BODY.size))
        .font_family(tokens::UI_FONT)
        .child(div().flex_1().truncate().child(label));
    if let Some(shortcut) = shortcut {
        el = el.child(
            div()
                .text_color(p.text_muted)
                .text_size(px(tokens::MONO_SM.size))
                .font_family(tokens::MONO_FONT)
                .child(shortcut.to_string()),
        );
    }
    if disabled {
        el.opacity(0.6)
    } else {
        el.cursor_pointer().hover(move |s| s.bg(hover_bg))
    }
}

pub fn menu_separator(theme: &Theme) -> Div {
    div()
        .h(px(1.0))
        .my(px(tokens::space::XS))
        .bg(theme.palette.border_subtle)
}
