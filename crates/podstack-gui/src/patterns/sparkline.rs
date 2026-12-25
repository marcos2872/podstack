// SPDX-License-Identifier: GPL-3.0-or-later
//! `Sparkline` (§4.11): 60 amostras, linha/barras sem eixos; valor textual
//! sempre exibido ao lado (não é foco de teclado).

use crate::theme::tokens::{self, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, relative, Div, Rgba};
use rust_i18n::t;

/// Máximo de barras desenhadas dentro de `size::SPARKLINE_W` (25×1,5 + 24
/// gaps de 1 px = 61,5 px ≤ 64 px).
pub const MAX_BARS: usize = 25;

/// Quantidade de barras e passo de amostragem para caber na largura do card.
pub fn sparkline_sampling(sample_len: usize) -> (usize, usize) {
    if sample_len == 0 {
        return (0, 1);
    }
    let step = sample_len.div_ceil(MAX_BARS).max(1);
    let bars = sample_len.div_ceil(step);
    (bars, step)
}

pub fn sparkline(theme: &Theme, samples: &[f32], color: Rgba, max_hint: Option<f32>) -> Div {
    let p = theme.palette;
    let max = max_hint
        .filter(|m| *m > 0.0)
        .unwrap_or_else(|| samples.iter().cloned().fold(0.0_f32, f32::max).max(1.0));
    let mut container = div()
        .flex()
        .items_end()
        .justify_end()
        .gap(px(1.0))
        .w(px(size::SPARKLINE_W))
        .max_w(px(size::SPARKLINE_W))
        .h(px(size::SPARKLINE_H))
        .flex_none()
        .overflow_hidden()
        .border_b_1()
        .border_color(p.border_subtle);
    if samples.len() < 2 {
        return container;
    }
    let (bar_count, step) = sparkline_sampling(samples.len());
    for value in samples.iter().step_by(step).take(bar_count) {
        let ratio = (value / max).clamp(0.05, 1.0);
        container = container.child(div().w(px(1.5)).h(relative(ratio)).bg(color));
    }
    container
}

/// Texto de espera quando ainda não há amostras.
pub fn sparkline_placeholder(theme: &Theme) -> Div {
    div()
        .text_color(theme.palette.text_secondary)
        .text_size(px(tokens::SMALL.size))
        .font_family(tokens::UI_FONT)
        .child(t!("Aguardando amostras…").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampling_never_exceeds_width() {
        for len in [0usize, 1, 2, 25, 30, 60, 1000] {
            let (bars, _) = sparkline_sampling(len);
            let width = bars as f32 * 1.5 + bars.saturating_sub(1) as f32;
            assert!(bars <= MAX_BARS, "len {len} gerou {bars} barras");
            assert!(width <= size::SPARKLINE_W, "len {len} → {width}px > 64");
        }
    }
}
