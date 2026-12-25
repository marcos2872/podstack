// SPDX-License-Identifier: GPL-3.0-or-later
//! Menu dropdown / menu de contexto (§4.13).

use crate::components::focus_ring_visible;
use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, SharedString, Stateful};

pub fn menu_panel(theme: &Theme) -> Div {
    let p = theme.palette;
    let mut el = div()
        .tab_group()
        .flex()
        .flex_col()
        .p(px(tokens::space::XS))
        .min_w(px(size::MENU_MIN_W))
        .max_w(px(size::MENU_MAX_W))
        .max_h(px(360.0))
        .rounded(px(radius::MD))
        .border_1()
        .border_color(p.border_default)
        .bg(p.bg_overlay)
        .shadow_lg();
    // `overflow_y_scroll` exige `Stateful`; o chamador adiciona `.id(...)`.
    // Aplicamos o overflow direto no StyleRefinement para o painel rolar
    // quando o menu exceder a altura máxima (clamp dentro da viewport).
    el.style().overflow.y = Some(gpui::Overflow::Scroll);
    el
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
    let focus = p.focus_ring;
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
        .focus_visible(focus_ring_visible(focus))
        .child(div().flex_1().min_w(px(0.0)).truncate().child(label));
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
        el.cursor_pointer()
            .focusable()
            .tab_stop(true)
            .hover(move |s| s.bg(hover_bg))
            .on_key_down(move |ev, window, cx| match ev.keystroke.key.as_str() {
                "down" => {
                    cx.stop_propagation();
                    window.focus_next(cx);
                }
                "up" => {
                    cx.stop_propagation();
                    window.focus_prev(cx);
                }
                _ => {}
            })
    }
}

pub fn menu_separator(theme: &Theme) -> Div {
    div()
        .h(px(1.0))
        .my(px(tokens::space::XS))
        .bg(theme.palette.border_subtle)
}

/// Alvo de navegação por teclado em um menu (↑↓/Home/End); `None` mantém o
/// item atual. Enter/Espaço são convertidos em clique pelo GPUI no item focado.
pub fn menu_nav_target(current: usize, len: usize, key: &str) -> Option<usize> {
    if len == 0 {
        return None;
    }
    match key {
        "down" => Some((current + 1).min(len - 1)),
        "up" => Some(current.saturating_sub(1)),
        "home" => Some(0),
        "end" => Some(len - 1),
        _ => None,
    }
}

/// Clampa a posição do menu para não ultrapassar a viewport (margem 8 px).
pub fn clamp_menu_position(
    x: f32,
    y: f32,
    menu_w: f32,
    menu_h: f32,
    viewport_w: f32,
    viewport_h: f32,
) -> (f32, f32) {
    let margin = 8.0;
    let max_x = (viewport_w - menu_w - margin).max(margin);
    let max_y = (viewport_h - menu_h - margin).max(margin);
    (x.clamp(margin, max_x), y.clamp(margin, max_y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_navigation_clamps_edges() {
        assert_eq!(menu_nav_target(0, 3, "up"), Some(0));
        assert_eq!(menu_nav_target(0, 3, "down"), Some(1));
        assert_eq!(menu_nav_target(2, 3, "down"), Some(2));
        assert_eq!(menu_nav_target(1, 3, "home"), Some(0));
        assert_eq!(menu_nav_target(1, 3, "end"), Some(2));
        assert_eq!(menu_nav_target(0, 0, "down"), None);
        assert_eq!(menu_nav_target(1, 3, "a"), None);
    }

    #[test]
    fn menu_position_stays_inside_viewport() {
        assert_eq!(
            clamp_menu_position(-20.0, 0.0, 200.0, 300.0, 960.0, 600.0),
            (8.0, 8.0)
        );
        assert_eq!(
            clamp_menu_position(900.0, 500.0, 200.0, 300.0, 960.0, 600.0),
            (752.0, 292.0)
        );
    }
}
