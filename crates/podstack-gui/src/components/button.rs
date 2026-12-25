// SPDX-License-Identifier: GPL-3.0-or-later
//! Botões (§4.6): 6 variantes × 3 tamanhos.

use crate::components::focus_ring_visible;
use crate::theme::tokens::{self, radius, size, TRANSPARENT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, ElementId, Rgba, SharedString, Stateful, Toggled};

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
    hover_fg: Rgba,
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
            hover_fg: p.text_on_accent,
            border: p.accent_fill,
        },
        ButtonVariant::Secondary => ButtonColors {
            bg: p.bg_surface,
            hover: p.bg_hover,
            pressed: p.bg_active,
            fg: p.text_primary,
            hover_fg: p.text_primary,
            border: p.border_control,
        },
        ButtonVariant::Ghost => ButtonColors {
            bg: TRANSPARENT,
            hover: p.bg_hover,
            pressed: p.bg_active,
            fg: p.text_secondary,
            hover_fg: p.text_primary,
            border: TRANSPARENT,
        },
        ButtonVariant::Danger => ButtonColors {
            bg: p.danger_fill,
            hover: p.danger_fg,
            pressed: p.danger_text,
            fg: p.text_on_accent,
            hover_fg: p.text_on_accent,
            border: p.danger_fill,
        },
        ButtonVariant::DangerGhost => ButtonColors {
            bg: TRANSPARENT,
            hover: p.danger_soft,
            pressed: p.danger_soft,
            fg: p.danger_text,
            hover_fg: p.danger_text,
            border: TRANSPARENT,
        },
        ButtonVariant::Link => ButtonColors {
            bg: TRANSPARENT,
            hover: TRANSPARENT,
            pressed: TRANSPARENT,
            fg: p.accent_text,
            hover_fg: p.accent_text,
            border: TRANSPARENT,
        },
    }
}

/// Botão padrão. O chamador encadeia `.on_click(...)` e, quando necessário,
/// `.aria_label(...)`/`.tooltip(...)`. Quando não desabilitado recebe
/// `focusable`/`tab_stop` e `focus_visible` (anel 2 px); o GPUI converte
/// Enter/Espaço em clique para o elemento focado.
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
    let focus = theme.palette.focus_ring;
    let el = div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .flex()
        .flex_none()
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
    if disabled {
        el.opacity(0.55)
    } else {
        el.cursor_pointer()
            .focusable()
            .tab_stop(true)
            .hover(move |s| s.bg(c.hover).text_color(c.hover_fg))
            .active(move |s| s.bg(c.pressed).text_color(c.hover_fg))
            .focus_visible(focus_ring_visible(focus))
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
    let focus = theme.palette.focus_ring;
    let el = div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .flex()
        .flex_none()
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
    if disabled {
        el.opacity(0.55)
    } else {
        el.cursor_pointer()
            .focusable()
            .tab_stop(true)
            .hover(move |s| s.bg(c.hover).text_color(c.hover_fg))
            .active(move |s| s.bg(c.pressed).text_color(c.hover_fg))
            .focus_visible(focus_ring_visible(focus))
    }
}

/// Botão de alternância (toggle) com estado visível: ligado usa
/// `accent.soft` + `accent.text`; desligado é ghost transparente.
/// Substitui o par `Secondary`/`Ghost` ad-hoc em toggles de toolbar.
pub fn toggle_button(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    size_kind: ButtonSize,
    disabled: bool,
) -> Stateful<Div> {
    let p = theme.palette;
    let style = size_kind.type_style();
    let label = label.into();
    let focus = p.focus_ring;
    let bg = if active { p.accent_soft } else { TRANSPARENT };
    let hover_bg = if active { p.accent_soft } else { p.bg_hover };
    let pressed_bg = if active { p.accent_soft } else { p.bg_active };
    let fg = if disabled {
        p.text_disabled
    } else if active {
        p.accent_text
    } else {
        p.text_secondary
    };
    let border = if active { p.accent_brand } else { TRANSPARENT };
    let el = div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .aria_toggled(if active {
            Toggled::True
        } else {
            Toggled::False
        })
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(tokens::space::SM))
        .h(px(size_kind.height()))
        .min_w(px(size_kind.height()))
        .px(px(size_kind.padding_x()))
        .rounded(px(radius::SM))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_size(px(style.size))
        .line_height(px(style.line))
        .font_weight(style.weight)
        .font_family(tokens::UI_FONT)
        .whitespace_nowrap()
        .child(label);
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
