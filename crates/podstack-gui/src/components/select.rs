// SPDX-License-Identifier: GPL-3.0-or-later
//! `Select` (§4.7): gatilho com chevron e painel de opções ancorado.

use crate::components::focus_ring_visible;
use crate::icons::{icon, Icon};
use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, SharedString, Stateful};

pub fn select_trigger(
    theme: &Theme,
    id: impl Into<ElementId>,
    value: Option<&str>,
    placeholder: &str,
    open: bool,
    disabled: bool,
) -> Stateful<Div> {
    let p = theme.palette;
    let text: SharedString = match value {
        Some(v) if !v.is_empty() => v.to_string().into(),
        _ => placeholder.to_string().into(),
    };
    let color = if disabled {
        p.text_disabled
    } else if value.map(|v| !v.is_empty()).unwrap_or(false) {
        p.text_primary
    } else {
        p.text_muted
    };
    let focus_ring = p.focus_ring;
    let border = if open {
        p.accent_brand
    } else {
        p.border_control
    };
    div()
        .id(id)
        .role(gpui::Role::ComboBox)
        .aria_expanded(open)
        .aria_value(text.clone())
        .aria_label(placeholder.to_string())
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens::space::MD))
        .h(px(theme.control_h().as_f32()))
        .w_full()
        .px(px(tokens::space::LG))
        .rounded(px(radius::SM))
        .border_1()
        .border_color(border)
        .bg(if disabled { p.bg_surface } else { p.bg_raised })
        .text_color(color)
        .text_size(px(tokens::BODY.size))
        .line_height(px(tokens::BODY.line))
        .font_family(tokens::UI_FONT)
        .focus_visible(move |s| {
            let s = focus_ring_visible(focus_ring)(s);
            s.border_color(focus_ring)
        })
        .when(!disabled, |el| {
            el.cursor_pointer()
                .focusable()
                .tab_stop(true)
                .hover(move |s| s.bg(p.bg_hover).border_color(p.border_strong))
        })
        .child(div().flex_1().truncate().child(text))
        .child(div().flex_none().child(icon(
            if open {
                Icon::ChevronUp
            } else {
                Icon::ChevronDown
            },
            tokens::size::ICON_SM,
            p.text_muted,
        )))
}

/// Painel de menu para as opções do Select (largura mínima do campo).
pub fn select_menu(theme: &Theme) -> Stateful<Div> {
    let p = theme.palette;
    div()
        .id("select-menu")
        .flex()
        .flex_col()
        .p(px(tokens::space::XS))
        .min_w(px(size::SEARCH_WIDTH))
        .max_w(px(size::MENU_MAX_W))
        .max_h(px(280.0))
        .overflow_y_scroll()
        .rounded(px(radius::MD))
        .border_1()
        .border_color(p.border_default)
        .bg(p.bg_overlay)
        .shadow_lg()
}

pub fn select_option(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    disabled: bool,
) -> Stateful<Div> {
    let p = theme.palette;
    let label = label.into();
    let hover = p.bg_hover;
    let focus = p.focus_ring;
    div()
        .id(id)
        .role(gpui::Role::MenuItem)
        .aria_selected(selected)
        .aria_label(label.clone())
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens::space::MD))
        .h(px(theme.menu_item_h().as_f32()))
        .px(px(tokens::space::MD))
        .rounded(px(radius::SM))
        .bg(if selected {
            p.bg_selection
        } else {
            p.bg_overlay
        })
        .text_color(if disabled {
            p.text_disabled
        } else {
            p.text_primary
        })
        .text_size(px(tokens::BODY.size))
        .font_family(tokens::UI_FONT)
        .focus_visible(focus_ring_visible(focus))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .focusable()
                .tab_stop(true)
                .when(!selected, move |el| el.hover(move |s| s.bg(hover)))
        })
        .child(div().flex_1().truncate().child(label))
        .when(selected, |el| {
            el.child(div().flex_none().child(icon(
                Icon::Check,
                tokens::size::ICON_SM,
                p.accent_text,
            )))
        })
}
