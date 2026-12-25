// SPDX-License-Identifier: GPL-3.0-or-later
//! `FileBrowser` (§4.16): lista de 32 px com ícone, nome, tamanho e data.

use crate::backend::view_models::FileEntryVm;
use crate::components::tooltip::with_tooltip;
use crate::format::{format_bytes, format_log_time};
use crate::icons::{icon, Icon};
use crate::theme::tokens::{self, radius, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Div, IntoElement};
use rust_i18n::t;

pub fn path_bar(theme: &Theme, path: &str) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .gap(px(tokens::space::MD))
        .h(px(32.0))
        .w_full()
        .px(px(tokens::space::LG))
        .rounded(px(radius::SM))
        .border_1()
        .border_color(p.border_subtle)
        .bg(p.bg_raised)
        .text_size(px(tokens::MONO.size))
        .font_family(tokens::MONO_FONT)
        .text_color(p.text_primary)
        .truncate()
        .child(path.to_string())
}

pub fn file_list(theme: &Theme, entries: &[FileEntryVm], filter: &str) -> AnyElement {
    let p = theme.palette;
    let visible: Vec<&FileEntryVm> = entries
        .iter()
        .filter(|entry| {
            filter.trim().is_empty()
                || crate::format::normalize_search(&entry.name)
                    .contains(&crate::format::normalize_search(filter))
        })
        .collect();
    let mut body = div()
        .id("file-browser-list")
        .flex()
        .flex_col()
        .w_full()
        .overflow_y_scroll()
        .border_1()
        .border_color(p.border_subtle)
        .rounded(px(radius::SM));
    if visible.is_empty() {
        body = body.child(
            div()
                .p(px(tokens::space::XL))
                .text_color(p.text_secondary)
                .text_size(px(tokens::SMALL.size))
                .font_family(UI_FONT)
                .child(t!("Pasta vazia").to_string()),
        );
    } else {
        for (idx, entry) in visible.into_iter().enumerate() {
            let marker: AnyElement = if entry.is_dir {
                icon(Icon::ChevronRight, 14.0, p.accent_text).into_any_element()
            } else {
                div()
                    .size(px(4.0))
                    .rounded_full()
                    .bg(p.text_muted)
                    .into_any_element()
            };
            let name_tooltip = entry.name.clone();
            let name_cell = with_tooltip(
                div()
                    .id(("file-name", idx))
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .child(entry.name.clone()),
                name_tooltip,
            );
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .h(px(32.0))
                    .px(px(tokens::space::LG))
                    .border_b_1()
                    .border_color(p.border_subtle)
                    .text_size(px(tokens::BODY.size))
                    .font_family(UI_FONT)
                    .text_color(p.text_primary)
                    .child(
                        div()
                            .flex_none()
                            .w(px(16.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(marker),
                    )
                    .child(name_cell)
                    .when_some(entry.size_bytes, |el, bytes| {
                        el.child(
                            div()
                                .flex_none()
                                .w(px(72.0))
                                .text_right()
                                .text_color(p.text_secondary)
                                .text_size(px(tokens::MONO_SM.size))
                                .font_family(tokens::MONO_FONT)
                                .child(format_bytes(bytes, crate::i18n::is_pt_br())),
                        )
                    })
                    .child(
                        div()
                            .flex_none()
                            .w(px(96.0))
                            .text_right()
                            .text_color(p.text_muted)
                            .text_size(px(tokens::SMALL.size))
                            .font_family(UI_FONT)
                            .child(format_log_time(entry.modified)),
                    ),
            );
        }
    }
    body.into_any_element()
}

pub fn _sizes() -> (f32, f32) {
    (size::TARGET_MIN, 32.0)
}
