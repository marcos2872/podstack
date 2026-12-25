// SPDX-License-Identifier: GPL-3.0-or-later
//! Skeletons (§4.15): primeira carga apenas, com shimmer de opacidade.

use crate::theme::tokens::{self, radius};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{
    div, px, Animation, AnimationExt as _, AnyElement, ElementId, IntoElement, SharedString,
};
use rust_i18n::t;

pub fn skeleton_bar(
    theme: &Theme,
    id: impl Into<ElementId>,
    width: f32,
    height: f32,
) -> AnyElement {
    let bar = div()
        .w(px(width))
        .h(px(height))
        .rounded(px(radius::XS))
        .bg(theme.palette.bg_active);
    if theme.motion.is_reduced() {
        bar.into_any_element()
    } else {
        let animation = Animation::new(theme.motion.shimmer).repeat();
        bar.with_animation(id, animation, |el, delta| el.opacity(0.55 + 0.45 * delta))
            .into_any_element()
    }
}

/// Linha de skeleton com as mesmas colunas da tabela (sem salto de layout).
pub fn skeleton_row(theme: &Theme, id: impl Into<ElementId>, widths: &[f32]) -> AnyElement {
    let id = id.into();
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(tokens::space::LG))
        .h(px(theme.row_h().as_f32()))
        .px(px(tokens::space::LG))
        .w_full()
        .border_b_1()
        .border_color(theme.palette.border_subtle);
    for (idx, width) in widths.iter().enumerate() {
        row = row.child(skeleton_bar(theme, format!("{id}-{idx}"), *width, 10.0));
    }
    row.into_any_element()
}

/// Bloco de 6 linhas esqueleto.
pub fn skeleton_table(theme: &Theme, id: &'static str, widths: &[f32]) -> AnyElement {
    // GPUI 0.3 não expõe `aria-busy`; o contêiner anuncia "Carregando…" como
    // região de status (o no-op anterior silenciava leitores de tela).
    let mut col = div()
        .id(SharedString::from(format!("{id}-loading")))
        .role(gpui::Role::Status)
        .aria_label(t!("Carregando…").to_string())
        .flex()
        .flex_col()
        .w_full();
    for idx in 0..6usize {
        col = col.child(skeleton_row(theme, (id, idx), widths));
    }
    col.into_any_element()
}
