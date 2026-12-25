// SPDX-License-Identifier: GPL-3.0-or-later
//! `IconButton` (§4.6): botão só de ícone com nome acessível obrigatório.

use crate::components::button::ButtonVariant;
use crate::components::focus_ring_visible;
use crate::theme::tokens::{self, radius, size, TRANSPARENT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, SharedString, Stateful};

pub fn icon_button(
    theme: &Theme,
    id: impl Into<ElementId>,
    glyph: impl Into<SharedString>,
    aria_label: impl Into<SharedString>,
    size_px: f32,
    variant: ButtonVariant,
    disabled: bool,
) -> Stateful<Div> {
    let p = theme.palette;
    // Ghost/DangerGhost/Link são transparentes em repouso (sem quadradinho
    // escuro sobre linhas selecionadas); hover/pressed pintam a superfície.
    let (fg, hover_bg, pressed_bg, rest_bg, border) = match variant {
        ButtonVariant::Primary => (
            p.text_on_accent,
            p.accent_fill_hover,
            p.accent_fill_pressed,
            p.accent_fill,
            p.accent_fill,
        ),
        ButtonVariant::Danger => (
            p.text_on_accent,
            p.danger_fg,
            p.danger_text,
            p.danger_fill,
            p.danger_fill,
        ),
        ButtonVariant::DangerGhost => (
            p.danger_text,
            p.danger_soft,
            p.danger_soft,
            TRANSPARENT,
            TRANSPARENT,
        ),
        ButtonVariant::Ghost => (
            p.text_secondary,
            p.bg_hover,
            p.bg_active,
            TRANSPARENT,
            TRANSPARENT,
        ),
        ButtonVariant::Secondary => (
            p.text_primary,
            p.bg_hover,
            p.bg_active,
            p.bg_surface,
            p.border_control,
        ),
        ButtonVariant::Link => (
            p.accent_text,
            TRANSPARENT,
            TRANSPARENT,
            TRANSPARENT,
            TRANSPARENT,
        ),
    };
    let label: SharedString = aria_label.into();
    let glyph: SharedString = glyph.into();
    let focus = p.focus_ring;
    let el = div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size_px.max(size::TARGET_MIN)))
        .rounded(px(radius::SM))
        .border_1()
        .border_color(border)
        .bg(rest_bg)
        .text_color(if disabled { p.text_disabled } else { fg })
        .text_size(px(tokens::size::ICON))
        .line_height(px(tokens::size::ICON))
        .child(glyph);
    if disabled {
        el.opacity(0.55)
    } else {
        el.cursor_pointer()
            .focusable()
            .tab_stop(true)
            .hover(move |s| s.bg(hover_bg))
            .active(move |s| s.bg(pressed_bg))
            .focus_visible(focus_ring_visible(focus))
    }
}
