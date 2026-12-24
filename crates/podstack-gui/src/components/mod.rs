// SPDX-License-Identifier: GPL-3.0-or-later
//! Componentes primitivos sem domínio (contrato: apenas `Theme` + props).
//! Ver `docs/port/05-design-system.md` §4 e §8.3.

pub mod badge;
pub mod banner;
pub mod breadcrumb;
pub mod button;
pub mod checkbox;
pub mod dialog;
pub mod empty_state;
pub mod icon_button;
pub mod input;
pub mod key_value;
pub mod menu;
pub mod progress;
pub mod search_field;
pub mod segmented;
pub mod select;
pub mod skeleton;
pub mod status;
pub mod switch;
pub mod tabs;
pub mod toast;
pub mod tooltip;

use crate::theme::tokens::{self, TypeStyle, MONO_FONT, UI_FONT};
use crate::theme::Theme;
use gpui::{div, prelude::*, px, Div, SharedString, Styled};

/// Aplica um `TypeStyle` (tamanho, entrelinha, peso) a qualquer elemento estilizável.
pub fn type_style<E: Styled>(el: E, style: TypeStyle) -> E {
    el.text_size(px(style.size))
        .line_height(px(style.line))
        .font_weight(style.weight)
}

/// Texto de UI com fonte Inter e estilo dado.
pub fn ui_text(
    theme: &Theme,
    text: impl Into<SharedString>,
    style: TypeStyle,
    color: gpui::Rgba,
) -> Div {
    let _ = theme;
    type_style(div(), style)
        .font_family(UI_FONT)
        .text_color(color)
        .child(text.into())
}

/// Texto monoespaçado (IDs, portas, caminhos, logs).
pub fn mono_text(
    theme: &Theme,
    text: impl Into<SharedString>,
    style: TypeStyle,
    color: gpui::Rgba,
) -> Div {
    let _ = theme;
    type_style(div(), style)
        .font_family(MONO_FONT)
        .text_color(color)
        .child(text.into())
}

/// Rótulo em caixa alta (seção/cabeçalho) com tracking simulado por espaçamento.
pub fn section_label(theme: &Theme, text: impl Into<SharedString>) -> Div {
    ui_text(
        theme,
        text.into().to_string(),
        tokens::LABEL,
        theme.palette.text_muted,
    )
}

/// Glifo/ícone textual monocromático (fallback sem SVG embutido).
pub fn icon_glyph(glyph: impl Into<SharedString>, color: gpui::Rgba, size: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(px(size))
        .h(px(size))
        .text_color(color)
        .child(glyph.into())
}
