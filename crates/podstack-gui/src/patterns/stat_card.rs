// SPDX-License-Identifier: GPL-3.0-or-later
//! `StatCard` (§4.11): label, valor com unidade, contexto e sparkline.

use crate::patterns::sparkline::{sparkline, sparkline_placeholder};
use crate::theme::tokens::{self, radius, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, Rgba, SharedString};

#[allow(clippy::too_many_arguments)]
pub fn stat_card(
    theme: &Theme,
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    unit: Option<String>,
    context: Option<String>,
    samples: &[f32],
    color: Rgba,
    max_hint: Option<f32>,
) -> Div {
    let p = theme.palette;
    let value: SharedString = value.into();
    let mut card = div()
        .flex()
        .flex_col()
        .gap(px(tokens::space::MD))
        .min_w(px(140.0))
        .overflow_hidden()
        .flex_1()
        .p(px(tokens::space::LG))
        .rounded(px(radius::MD))
        .border_1()
        .border_color(p.border_subtle)
        .bg(p.bg_raised)
        .child(
            div()
                .text_color(p.text_muted)
                .text_size(px(tokens::LABEL.size))
                .font_weight(tokens::LABEL.weight)
                .font_family(UI_FONT)
                .child(label.into()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap(px(tokens::space::SM))
                .w_full()
                .min_w(px(0.0))
                .child(
                    div()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_color(p.text_primary)
                        .text_size(px(tokens::STAT.size))
                        .line_height(px(tokens::STAT.line))
                        .font_weight(tokens::STAT.weight)
                        .font_family(tokens::MONO_FONT)
                        .child(value.clone()),
                )
                .when_some(unit, |el, unit| {
                    el.child(
                        div()
                            .min_w(px(0.0))
                            .whitespace_normal()
                            .text_color(p.text_secondary)
                            .text_size(px(tokens::SMALL.size))
                            .font_family(UI_FONT)
                            .child(unit),
                    )
                }),
        );
    if let Some(context) = context {
        card = card.child(
            div()
                .min_w(px(0.0))
                .whitespace_normal()
                .text_color(p.text_secondary)
                .text_size(px(11.5))
                .font_family(UI_FONT)
                .child(context),
        );
    }
    // Só mostra "Aguardando amostras…" quando não há valor algum; com valor
    // (ex.: Disco com série vazia) o card permanece honesto e sem placeholder
    // contraditório.
    if samples.is_empty() {
        if value.trim().is_empty() {
            card = card.child(sparkline_placeholder(theme));
        }
    } else {
        card = card.child(sparkline(theme, samples, color, max_hint));
    }
    card
}
