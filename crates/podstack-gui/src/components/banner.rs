// SPDX-License-Identifier: GPL-3.0-or-later
//! Banner (§4.14): info/warning/danger/permissão no topo do conteúdo.

use crate::theme::tokens::{self, radius};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, Rgba, SharedString};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerKind {
    Info,
    Warning,
    Danger,
    Permission,
}

pub fn banner_colors(theme: &Theme, kind: BannerKind) -> (Rgba, Rgba, Rgba, &'static str) {
    let p = theme.palette;
    match kind {
        BannerKind::Info => (p.info_soft, p.info_text, p.info_fg, "i"),
        BannerKind::Warning => (p.warning_soft, p.warning_text, p.warning_fg, "!"),
        BannerKind::Danger => (p.danger_soft, p.danger_text, p.danger_fg, "!"),
        BannerKind::Permission => (p.warning_soft, p.warning_text, p.warning_fg, "⚿"),
    }
}

pub fn banner(
    theme: &Theme,
    kind: BannerKind,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
) -> Div {
    let (soft, text, fg, glyph) = banner_colors(theme, kind);
    let p = theme.palette;
    div()
        .flex()
        .items_start()
        .gap(px(tokens::space::LG))
        .w_full()
        .min_w(px(0.0))
        .overflow_hidden()
        .px(px(tokens::space::LG))
        .py(px(tokens::space::SM))
        .rounded(px(radius::SM))
        .border_1()
        .border_color(fg.opacity(0.35))
        .bg(soft)
        .child(
            div()
                .flex_none()
                .text_color(fg)
                .text_size(px(tokens::size::ICON))
                .font_weight(tokens::BODY_MEDIUM.weight)
                .child(glyph),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(tokens::space::TWO_XS))
                .flex_1()
                .min_w(px(0.0))
                .child(
                    div()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_color(text)
                        .text_size(px(tokens::BODY.size))
                        .font_weight(tokens::BODY_MEDIUM.weight)
                        .font_family(tokens::UI_FONT)
                        .child(title.into()),
                )
                .child(
                    div()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_color(p.text_secondary)
                        .text_size(px(tokens::SMALL.size))
                        .font_family(tokens::UI_FONT)
                        .child(body.into()),
                ),
        )
}
