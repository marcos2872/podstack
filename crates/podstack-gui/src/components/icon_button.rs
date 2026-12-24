// SPDX-License-Identifier: GPL-3.0-or-later
//! `IconButton` (§4.6): botão só de ícone com nome acessível obrigatório.

use crate::components::button::ButtonVariant;
use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, Rgba, SharedString, Stateful};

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
    let (fg, hover, pressed, border) = match variant {
        ButtonVariant::Primary => (
            p.text_on_accent,
            p.accent_fill_hover,
            p.accent_fill_pressed,
            p.accent_fill,
        ),
        ButtonVariant::Danger => (p.text_on_accent, p.danger_fg, p.danger_text, p.danger_fill),
        ButtonVariant::DangerGhost => (p.danger_text, p.danger_soft, p.danger_soft, p.bg_surface),
        ButtonVariant::Ghost => (p.text_secondary, p.bg_hover, p.bg_active, p.bg_surface),
        ButtonVariant::Secondary => (p.text_primary, p.bg_hover, p.bg_active, p.border_control),
        ButtonVariant::Link => (p.accent_text, p.bg_surface, p.bg_surface, p.bg_surface),
    };
    let label: SharedString = aria_label.into();
    let glyph: SharedString = glyph.into();
    let el = div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .flex()
        .items_center()
        .justify_center()
        .size(px(size_px.max(size::TARGET_MIN)))
        .rounded(px(radius::SM))
        .border_1()
        .border_color(border)
        .bg(match variant {
            ButtonVariant::Primary => p.accent_fill,
            ButtonVariant::Danger => p.danger_fill,
            ButtonVariant::Secondary => p.bg_surface,
            _ => p.bg_surface,
        })
        .text_color(if disabled { p.text_disabled } else { fg })
        .text_size(px(tokens::SMALL.size))
        .line_height(px(tokens::SMALL.line))
        .child(glyph);
    let focus = p.focus_ring;
    if disabled {
        el.opacity(0.55)
    } else {
        el.cursor_pointer()
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(pressed))
            .focus_visible(move |s| s.border_color(focus))
    }
}
