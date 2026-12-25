// SPDX-License-Identifier: GPL-3.0-or-later
//! Abas (§4.8): underline 2 px na ativa, contador opcional.

use crate::components::focus_ring_visible;
use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, SharedString, Stateful};

pub fn tab_bar(theme: &Theme) -> Stateful<Div> {
    let p = theme.palette;
    div()
        .id("tab-bar")
        .role(gpui::Role::TabList)
        .flex()
        .items_center()
        .gap(px(tokens::space::TWO_XS))
        .h(px(size::TABS))
        .w_full()
        .flex_none()
        .overflow_x_scroll()
        .scrollbar_width(px(4.0))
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
    let focus = p.focus_ring;
    div()
        .id(id)
        .role(gpui::Role::Tab)
        .aria_selected(active)
        .aria_label(aria)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(tokens::space::SM))
        .h_full()
        .px(px(tokens::space::LG))
        .whitespace_nowrap()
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
        .focusable()
        .tab_stop(true)
        .focus_visible(focus_ring_visible(focus))
        .when(!active, move |el| el.hover(move |s| s.bg(hover)))
        .when(active, |el| el.aria_selected(true))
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

/// Alvo de roving focus entre abas (←/→/Home/End) com wrap-around.
pub fn tab_nav_target(current: usize, len: usize, key: &str) -> Option<usize> {
    if len == 0 {
        return None;
    }
    match key {
        "right" => Some((current + 1) % len),
        "left" => Some((current + len - 1) % len),
        "home" => Some(0),
        "end" => Some(len - 1),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_navigation_wraps_and_jumps() {
        assert_eq!(tab_nav_target(0, 6, "right"), Some(1));
        assert_eq!(tab_nav_target(5, 6, "right"), Some(0));
        assert_eq!(tab_nav_target(0, 6, "left"), Some(5));
        assert_eq!(tab_nav_target(3, 6, "home"), Some(0));
        assert_eq!(tab_nav_target(3, 6, "end"), Some(5));
        assert_eq!(tab_nav_target(0, 0, "right"), None);
    }
}
