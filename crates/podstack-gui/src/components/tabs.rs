// SPDX-License-Identifier: GPL-3.0-or-later
//! Abas (§4.8): underline 2 px na ativa, contador opcional.
//!
//! Em 360 px (inspetor) as 6 abas cabem com tipografia/padding compactos
//! (12 px, padding 8 px) e `flex_none`, sem cortar rótulos. Se ainda houver
//! overflow (fonte maior/localização longa), a barra rola horizontalmente e o
//! chamador pode usar [`tab_bar_tracked`] + [`reset_tab_scroll`].

use crate::components::focus_ring_visible;
use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, point, px, Div, ElementId, ScrollHandle, SharedString, Stateful};

/// Tamanho de texto dos rótulos das abas (compacto o bastante para 6 abas em 360 px).
pub const TAB_TEXT_SIZE: f32 = tokens::SMALL.size;
/// Padding horizontal de cada aba.
pub const TAB_PADDING_X: f32 = tokens::space::MD;
/// Gap entre abas na barra.
pub const TAB_BAR_GAP: f32 = tokens::space::TWO_XS;

pub fn tab_bar(theme: &Theme) -> Stateful<Div> {
    let p = theme.palette;
    div()
        .id("tab-bar")
        .role(gpui::Role::TabList)
        .flex()
        .items_center()
        .gap(px(TAB_BAR_GAP))
        .h(px(size::TABS))
        .w_full()
        .flex_none()
        .overflow_x_scroll()
        .scrollbar_width(px(6.0))
        .border_b_1()
        .border_color(p.border_subtle)
}

/// Variante com `ScrollHandle` para o chamador resetar/rolar a barra
/// horizontal (ex.: ao trocar a aba ativa, chamar [`reset_tab_scroll`]).
pub fn tab_bar_tracked(theme: &Theme, scroll: &ScrollHandle) -> Stateful<Div> {
    tab_bar(theme).track_scroll(scroll)
}

/// Volta a barra de abas para o início (offset horizontal zero).
pub fn reset_tab_scroll(scroll: &ScrollHandle) {
    let offset = scroll.offset();
    scroll.set_offset(point(px(0.0), offset.y));
}

/// Estimativa pura da largura de uma barra de abas (média de 6,2 px por
/// caractere em Inter 12 px + padding 2×8 px + gap entre abas). Usada em
/// teste para garantir que as 6 abas do inspetor cabem em 360 px.
pub fn estimated_tab_bar_width(labels: &[&str]) -> f32 {
    if labels.is_empty() {
        return 0.0;
    }
    let chars: usize = labels.iter().map(|l| l.chars().count()).sum();
    let labels_w = chars as f32 * 6.2;
    let paddings = labels.len() as f32 * TAB_PADDING_X * 2.0;
    let gaps = (labels.len().saturating_sub(1)) as f32 * TAB_BAR_GAP;
    labels_w + paddings + gaps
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
        .gap(px(tokens::space::XS))
        .h_full()
        .px(px(TAB_PADDING_X))
        .whitespace_nowrap()
        .rounded_t(px(radius::SM))
        .border_b_2()
        .border_color(if active { p.accent_brand } else { p.bg_surface })
        .text_color(if active {
            p.text_primary
        } else {
            p.text_secondary
        })
        .text_size(px(TAB_TEXT_SIZE))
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

    #[test]
    fn inspector_tabs_fit_in_360px() {
        let labels = [
            "Visão geral",
            "Logs",
            "Stats",
            "Terminal",
            "Arquivos",
            "JSON",
        ];
        let width = estimated_tab_bar_width(&labels);
        assert!(
            width <= size::INSPECTOR,
            "6 abas estimadas em {width:.1} px excedem o inspetor de {} px",
            size::INSPECTOR
        );
        // Regressão: versão anterior (13 px, padding 12) não cabia.
        let old_width = 40.0 * 6.7 + 6.0 * tokens::space::LG * 2.0 + 5.0 * TAB_BAR_GAP;
        assert!(old_width > size::INSPECTOR);
    }
}
