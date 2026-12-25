// SPDX-License-Identifier: GPL-3.0-or-later
//! `Tooltip` (§4.13): usa o tooltip nativo do GPUI com atraso padrão.

use crate::theme::tokens::{self, radius};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Context, IntoElement, Render, SharedString, Window};

pub struct TooltipView {
    text: SharedString,
}

impl Render for TooltipView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.global::<Theme>();
        let p = theme.palette;
        div()
            .max_w(px(280.0))
            .px(px(tokens::space::MD))
            .py(px(tokens::space::SM))
            .rounded(px(radius::SM))
            .border_1()
            .border_color(p.border_default)
            .bg(p.bg_overlay)
            .shadow_xs()
            .text_color(p.text_primary)
            .text_size(px(tokens::SMALL.size))
            .line_height(px(tokens::SMALL.line))
            .font_family(tokens::UI_FONT)
            .child(self.text.clone())
    }
}

/// Anexa um tooltip de texto a um elemento interativo.
pub fn with_tooltip<E: StatefulInteractiveElement>(el: E, text: impl Into<SharedString>) -> E {
    let text = text.into();
    el.tooltip(move |_window, cx| {
        let text = text.clone();
        cx.new(|_| TooltipView { text }).into()
    })
}
