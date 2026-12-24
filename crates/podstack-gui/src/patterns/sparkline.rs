// SPDX-License-Identifier: GPL-3.0-or-later
//! `Sparkline` (§4.11): 60 amostras, linha/barras sem eixos; valor textual
//! sempre exibido ao lado (não é foco de teclado).

use crate::theme::tokens::{self, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, relative, Div, Rgba};
use rust_i18n::t;

pub fn sparkline(theme: &Theme, samples: &[f32], color: Rgba, max_hint: Option<f32>) -> Div {
    let p = theme.palette;
    let max = max_hint
        .filter(|m| *m > 0.0)
        .unwrap_or_else(|| samples.iter().cloned().fold(0.0_f32, f32::max).max(1.0));
    let mut container = div()
        .flex()
        .items_end()
        .gap(px(1.0))
        .w(px(size::SPARKLINE_W))
        .h(px(size::SPARKLINE_H))
        .border_b_1()
        .border_color(p.border_subtle);
    if samples.is_empty() {
        return container;
    }
    let step = (samples.len() / 30).max(1);
    for value in samples.iter().step_by(step) {
        let ratio = (value / max).clamp(0.05, 1.0);
        container = container.child(div().w(px(1.5)).h(relative(ratio)).bg(color));
    }
    container
}

/// Texto de espera quando ainda não há amostras.
pub fn sparkline_placeholder(theme: &Theme) -> Div {
    div()
        .text_color(theme.palette.text_muted)
        .text_size(px(tokens::SMALL.size))
        .font_family(tokens::UI_FONT)
        .child(t!("Aguardando amostras…").to_string())
}
