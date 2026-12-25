// SPDX-License-Identifier: GPL-3.0-or-later
//! `ProgressBar` (§4.11) determinada/indeterminada.

use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, relative, Div, Rgba, SharedString, Stateful};
use rust_i18n::t;

pub fn progress_bar(theme: &Theme, ratio: Option<f32>, tone: Option<Rgba>) -> Stateful<Div> {
    let p = theme.palette;
    let ratio = ratio.map(|r| r.clamp(0.0, 1.0));
    let fill_color = tone.unwrap_or(p.accent_fill);
    let mut track = div()
        .id("progress-bar")
        .role(gpui::Role::ProgressIndicator)
        .aria_label(t!("Progresso").to_string())
        .aria_min_numeric_value(0.0)
        .aria_max_numeric_value(1.0)
        .w_full()
        .h(px(size::PROGRESS))
        .rounded(px(radius::PILL))
        .bg(p.bg_active)
        .overflow_hidden();
    match ratio {
        Some(ratio) => {
            track = track.aria_numeric_value(ratio as f64);
            track.child(
                div()
                    .h_full()
                    .w(relative(ratio))
                    .rounded(px(radius::PILL))
                    .bg(fill_color),
            )
        }
        None => track
            .aria_value(SharedString::from(t!("Carregando…").to_string()))
            .child(
                div()
                    .h_full()
                    .w(relative(0.3))
                    .rounded(px(radius::PILL))
                    .bg(fill_color),
            ),
    }
}

/// Cor da barra de memória: >80% warning, >95% danger (§4.11).
pub fn memory_tone(theme: &Theme, ratio: f32) -> Rgba {
    let p = theme.palette;
    if ratio > 0.95 {
        p.danger_fg
    } else if ratio > 0.8 {
        p.warning_fg
    } else {
        p.accent_fill
    }
}

/// Texto de progresso com estágio + bytes (mono tabular).
pub fn progress_label(theme: &Theme, stage: &str, detail: &str) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens::space::MD))
        .w_full()
        .child(
            div()
                .text_color(theme.palette.text_secondary)
                .text_size(px(tokens::SMALL.size))
                .font_family(tokens::UI_FONT)
                .child(stage.to_string()),
        )
        .child(
            div()
                .text_color(theme.palette.text_secondary)
                .text_size(px(tokens::MONO_SM.size))
                .font_family(tokens::MONO_FONT)
                .child(detail.to_string()),
        )
}
