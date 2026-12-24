// SPDX-License-Identifier: GPL-3.0-or-later
//! `StatCard` (§4.11): label, valor com unidade, contexto e sparkline.

use crate::patterns::sparkline::sparkline;
use crate::theme::tokens::{self, radius, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, Rgba, SharedString};
use rust_i18n::t;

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
    let mut card = div()
        .flex()
        .flex_col()
        .gap(px(tokens::space::MD))
        .min_w(px(140.0))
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
                .items_baseline()
                .gap(px(tokens::space::SM))
                .child(
                    div()
                        .text_color(p.text_primary)
                        .text_size(px(tokens::STAT.size))
                        .line_height(px(tokens::STAT.line))
                        .font_weight(tokens::STAT.weight)
                        .font_family(tokens::MONO_FONT)
                        .child(value.into()),
                )
                .when_some(unit, |el, unit| {
                    el.child(
                        div()
                            .text_color(p.text_muted)
                            .text_size(px(tokens::SMALL.size))
                            .font_family(UI_FONT)
                            .child(unit),
                    )
                }),
        );
    if let Some(context) = context {
        card = card.child(
            div()
                .text_color(p.text_secondary)
                .text_size(px(11.5))
                .font_family(UI_FONT)
                .child(context),
        );
    }
    if samples.is_empty() {
        card = card.child(
            div()
                .text_color(p.text_muted)
                .text_size(px(tokens::SMALL.size))
                .font_family(UI_FONT)
                .child(t!("Aguardando amostras…").to_string()),
        );
    } else {
        card = card.child(sparkline(theme, samples, color, max_hint));
    }
    card
}
