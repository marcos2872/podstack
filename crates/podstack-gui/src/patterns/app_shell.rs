// SPDX-License-Identifier: GPL-3.0-or-later
//! Estrutura de layout do shell: sidebar | conteúdo | status bar.

use crate::theme::tokens::{self, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div};

/// Container raiz do app (flex row, 100%×100%).
pub fn shell_root(theme: &Theme) -> Div {
    div()
        .relative()
        .flex()
        .flex_row()
        .size_full()
        .bg(theme.palette.bg_canvas)
        .text_color(theme.palette.text_primary)
        .font_family(UI_FONT)
        .overflow_hidden()
}

/// Coluna principal (header + banner + conteúdo + status bar).
pub fn main_column() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .overflow_hidden()
}

/// Área de conteúdo rolável entre header/banners e status bar.
pub fn content_area() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .overflow_hidden()
}

/// Painel de lista (fundo `bg.surface`).
pub fn list_panel(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .bg(theme.palette.bg_surface)
}

/// Divisória vertical de 1 px.
pub fn divider_v(theme: &Theme) -> Div {
    div()
        .w(px(1.0))
        .h_full()
        .flex_none()
        .bg(theme.palette.border_subtle)
}

/// Barra de status inferior (26 px).
pub fn status_bar(theme: &Theme) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens::space::LG))
        .h(px(size::STATUSBAR))
        .flex_none()
        .px(px(tokens::space::LG))
        .border_t_1()
        .border_color(p.border_subtle)
        .bg(p.bg_canvas)
        .text_color(p.text_muted)
        .text_size(px(tokens::SMALL.size))
        .font_family(UI_FONT)
}
