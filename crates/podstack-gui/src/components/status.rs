// SPDX-License-Identifier: GPL-3.0-or-later
//! `StatusDot` e `StatusBadge` (§4.5): forma + rótulo + cor.

use crate::theme::tokens::{self, radius};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, Rgba, SharedString};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusTone {
    Running,
    Neutral,
    Success,
    Warning,
    Danger,
    Info,
}

pub fn tone_colors(theme: &Theme, tone: StatusTone) -> (Rgba, Rgba, Rgba) {
    let p = theme.palette;
    match tone {
        StatusTone::Running => (p.running, p.running_text, p.accent_soft),
        StatusTone::Neutral => (p.text_muted, p.text_secondary, p.bg_active),
        StatusTone::Success => (p.success_fg, p.success_text, p.success_soft),
        StatusTone::Warning => (p.warning_fg, p.warning_text, p.warning_soft),
        StatusTone::Danger => (p.danger_fg, p.danger_text, p.danger_soft),
        StatusTone::Info => (p.info_fg, p.info_text, p.info_soft),
    }
}

/// Ponto de status: preenchido (running), anel (parado), barras (pausado),
/// losango (erro). O texto acompanhante fica no `StatusBadge`.
pub fn status_dot(theme: &Theme, tone: StatusTone, paused: bool) -> Div {
    let (fg, _, _) = tone_colors(theme, tone);
    let base = div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(8.0))
        .rounded_full();
    match tone {
        StatusTone::Running => base.bg(fg),
        StatusTone::Neutral => base.border_1().border_color(fg),
        StatusTone::Danger => div().flex_none().size(px(8.0)).bg(fg).rounded(px(2.0)),
        _ => {
            if paused {
                div()
                    .flex_none()
                    .flex()
                    .gap(px(1.0))
                    .items_center()
                    .child(div().w(px(2.0)).h(px(7.0)).bg(fg))
                    .child(div().w(px(2.0)).h(px(7.0)).bg(fg))
            } else {
                base.bg(fg)
            }
        }
    }
}

pub fn status_badge(theme: &Theme, tone: StatusTone, label: impl Into<SharedString>) -> Div {
    let (fg, text, soft) = tone_colors(theme, tone);
    div()
        .flex()
        .items_center()
        .h(px(20.0))
        .px(px(tokens::space::MD))
        .rounded(px(radius::PILL))
        .border_1()
        .border_color(fg.opacity(0.35))
        .bg(soft)
        .text_color(text)
        .text_size(px(11.5))
        .line_height(px(16.0))
        .font_weight(tokens::BODY_MEDIUM.weight)
        .font_family(tokens::UI_FONT)
        .whitespace_nowrap()
        .child(label.into())
}

pub fn status_pill_with_dot(
    theme: &Theme,
    tone: StatusTone,
    label: impl Into<SharedString>,
    paused: bool,
) -> Div {
    let (_, text, soft) = tone_colors(theme, tone);
    div()
        .flex()
        .items_center()
        .gap(px(tokens::space::SM))
        .h(px(20.0))
        .px(px(tokens::space::MD))
        .rounded(px(radius::PILL))
        .bg(soft)
        .text_color(text)
        .text_size(px(11.5))
        .font_weight(tokens::BODY_MEDIUM.weight)
        .font_family(tokens::UI_FONT)
        .child(status_dot(theme, tone, paused))
        .child(label.into())
}
