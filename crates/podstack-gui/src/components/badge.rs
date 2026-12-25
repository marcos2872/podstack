// SPDX-License-Identifier: GPL-3.0-or-later
//! Badge, chip e kbd (§4.5, §4.13).

use crate::theme::tokens::{self, radius, size};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, Rgba, SharedString};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeKind {
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
    Info,
}

pub fn badge_colors(theme: &Theme, kind: BadgeKind) -> (Rgba, Rgba, Rgba) {
    let p = theme.palette;
    match kind {
        BadgeKind::Neutral => (p.bg_active, p.text_secondary, p.border_subtle),
        BadgeKind::Accent => (p.accent_soft, p.accent_text, p.accent_brand),
        BadgeKind::Success => (p.success_soft, p.success_text, p.success_fg),
        BadgeKind::Warning => (p.warning_soft, p.warning_text, p.warning_fg),
        BadgeKind::Danger => (p.danger_soft, p.danger_text, p.danger_fg),
        BadgeKind::Info => (p.info_soft, p.info_text, p.info_fg),
    }
}

pub fn badge(theme: &Theme, label: impl Into<SharedString>, kind: BadgeKind) -> Div {
    let (bg, text, border) = badge_colors(theme, kind);
    div()
        .flex()
        .items_center()
        .h(px(20.0))
        .px(px(tokens::space::MD))
        .rounded(px(radius::PILL))
        .border_1()
        .border_color(border.opacity(0.35))
        .bg(bg)
        .text_color(text)
        .text_size(px(11.5))
        .line_height(px(16.0))
        .font_weight(tokens::BODY_MEDIUM.weight)
        .font_family(tokens::UI_FONT)
        .whitespace_nowrap()
        .child(label.into())
}

pub fn chip(theme: &Theme, label: impl Into<SharedString>) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .gap(px(tokens::space::XS))
        .h(px(22.0))
        .px(px(tokens::space::MD))
        .rounded(px(radius::PILL))
        .border_1()
        .border_color(p.border_default)
        .bg(p.bg_raised)
        .text_color(p.text_secondary)
        .text_size(px(tokens::SMALL.size))
        .font_family(tokens::UI_FONT)
        .child(label.into())
}

pub fn kbd(theme: &Theme, label: impl Into<SharedString>) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .h(px(18.0))
        .px(px(tokens::space::SM))
        .rounded(px(radius::XS))
        .border_1()
        .border_color(p.border_subtle)
        .bg(p.bg_raised)
        .text_color(p.text_muted)
        .text_size(px(tokens::MONO_SM.size))
        .font_family(tokens::MONO_FONT)
        .child(label.into())
}

pub fn badge_max_count(count: usize) -> String {
    if count > 99 {
        "99+".to_string()
    } else {
        count.to_string()
    }
}

pub fn _keep_size_import() -> f32 {
    size::TARGET_MIN
}
