// SPDX-License-Identifier: GPL-3.0-or-later
//! Fades de borda para áreas com rolagem (pista visual discreta de overflow).

use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, linear_color_stop, linear_gradient, px, Div, Rgba};

/// Gradiente vertical na borda inferior: transparente no topo, `color` embaixo.
/// Posicione dentro de um ancestral `relative()`; não intercepta eventos.
pub fn bottom_fade(_theme: &Theme, color: Rgba, height: f32) -> Div {
    div()
        .absolute()
        .left(px(0.0))
        .right(px(0.0))
        .bottom(px(0.0))
        .h(px(height))
        .bg(linear_gradient(
            180.0,
            linear_color_stop(color.opacity(0.0), 0.0),
            linear_color_stop(color, 1.0),
        ))
}

/// Gradiente horizontal na borda direita: transparente à esquerda, `color` à direita.
pub fn right_fade(_theme: &Theme, color: Rgba, width: f32) -> Div {
    div()
        .absolute()
        .top(px(0.0))
        .bottom(px(0.0))
        .right(px(0.0))
        .w(px(width))
        .bg(linear_gradient(
            90.0,
            linear_color_stop(color.opacity(0.0), 0.0),
            linear_color_stop(color, 1.0),
        ))
}
