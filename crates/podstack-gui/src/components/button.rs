// SPDX-License-Identifier: GPL-3.0-or-later
//! Botões (§4.6): 6 variantes × 3 tamanhos.

use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, Rgba, SharedString, Stateful};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
    DangerGhost,
    Link,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonSize {
    Sm,
    Md,
    Lg,
}

impl ButtonSize {
    pub fn height(self) -> f32 {
        match self {
            ButtonSize::Sm => size::CONTROL_SM,
            ButtonSize::Md => size::CONTROL,
            ButtonSize::Lg => size::CONTROL_LG,
        }
    }

    pub fn padding_x(self) -> f32 {
        match self {
            ButtonSize::Sm => tokens::space::MD + tokens::space::TWO_XS,
            ButtonSize::Md => tokens::space::LG,
            ButtonSize::Lg => tokens::space::XL,
        }
    }

    pub fn type_style(self) -> tokens::TypeStyle {
        match self {
            ButtonSize::Sm => tokens::BUTTON_SM,
            ButtonSize::Md => tokens::BUTTON_MD,
            ButtonSize::Lg => tokens::BUTTON_LG,
        }
    }
}

struct ButtonColors {
    bg: Rgba,
    hover: Rgba,
    pressed: Rgba,
    fg: Rgba,
    border: Rgba,
}

fn colors(theme: &Theme, variant: ButtonVariant) -> ButtonColors {
    let p = theme.palette;
    match variant {
        ButtonVariant::Primary => ButtonColors {
            bg: p.accent_fill,
            hover: p.accent_fill_hover,
            pressed: p.accent_fill_pressed,
            fg: p.text_on_accent,
            border: p.accent_fill,
        },
        ButtonVariant::Secondary => ButtonColors {
            bg: p.bg_surface,
            hover: p.bg_hover,
            pressed: p.bg_active,
            fg: p.text_primary,
            border: p.border_control,
        },
        ButtonVariant::Ghost => ButtonColors {
            bg: p.bg_surface,
            hover: p.bg_hover,
            pressed: p.bg_active,
            fg: p.text_secondary,
            border: p.bg_surface,
        },
        ButtonVariant::Danger => ButtonColors {
            bg: p.danger_fill,
            hover: p.danger_fg,
            pressed: p.danger_text,
            fg: p.text_on_accent,
            border: p.danger_fill,
        },
        ButtonVariant::DangerGhost => ButtonColors {
            bg: p.bg_surface,
            hover: p.danger_soft,
            pressed: p.danger_soft,
            fg: p.danger_text,
            border: p.bg_surface,
        },
        ButtonVariant::Link => ButtonColors {
            bg: p.bg_surface,
            hover: p.bg_surface,
            pressed: p.bg_surface,
            fg: p.accent_text,
            border: p.bg_surface,
        },
    }
}

/// Botão padrão. O chamador encadeia `.on_click(...)` e, quando necessário,
/// `.aria_label(...)`/`.tooltip(...)`.
pub fn button(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    variant: ButtonVariant,
    size_kind: ButtonSize,
    disabled: bool,
) -> Stateful<Div> {
    let c = colors(theme, variant);
    let style = size_kind.type_style();
    let label = label.into();
    let el = div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .flex()
        .items_center()
        .justify_center()
        .gap(px(tokens::space::SM))
        .h(px(size_kind.height()))
        .min_w(px(size_kind.height()))
        .px(px(size_kind.padding_x()))
        .rounded(px(radius::SM))
        .border_1()
        .border_color(c.border)
        .bg(c.bg)
        .text_color(if disabled {
            theme.palette.text_disabled
        } else {
            c.fg
        })
        .text_size(px(style.size))
        .line_height(px(style.line))
        .font_weight(style.weight)
        .font_family(tokens::UI_FONT)
        .whitespace_nowrap()
        .child(label);
    let focus = theme.palette.focus_ring;
    if disabled {
        el.opacity(0.55)
    } else {
        el.cursor_pointer()
            .hover(move |s| s.bg(c.hover))
            .active(move |s| s.bg(c.pressed))
            .focus_visible(move |s| s.border_color(focus))
    }
}

/// Botão com ícone (glifo) à esquerda + rótulo.
pub fn button_with_icon(
    theme: &Theme,
    id: impl Into<ElementId>,
    glyph: impl Into<SharedString>,
    label: impl Into<SharedString>,
    variant: ButtonVariant,
    size_kind: ButtonSize,
    disabled: bool,
) -> Stateful<Div> {
    let label = label.into();
    let c = colors(theme, variant);
    let style = size_kind.type_style();
    let glyph = glyph.into();
    let el = div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .flex()
        .items_center()
        .justify_center()
        .gap(px(tokens::space::SM))
        .h(px(size_kind.height()))
        .px(px(size_kind.padding_x()))
        .rounded(px(radius::SM))
        .border_1()
        .border_color(c.border)
        .bg(c.bg)
        .text_color(if disabled {
            theme.palette.text_disabled
        } else {
            c.fg
        })
        .text_size(px(style.size))
        .line_height(px(style.line))
        .font_weight(style.weight)
        .font_family(tokens::UI_FONT)
        .whitespace_nowrap()
        .child(glyph)
        .child(label);
    let focus = theme.palette.focus_ring;
    if disabled {
        el.opacity(0.55)
    } else {
        el.cursor_pointer()
            .hover(move |s| s.bg(c.hover))
            .active(move |s| s.bg(c.pressed))
            .focus_visible(move |s| s.border_color(focus))
    }
}

/// Botão de largura mínima em diálogos (primária nunca encolhe ao trocar para loading).
pub fn dialog_button(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    variant: ButtonVariant,
    disabled: bool,
) -> Stateful<Div> {
    button(theme, id, label, variant, ButtonSize::Md, disabled).min_w(px(84.0))
}
