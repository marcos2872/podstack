// SPDX-License-Identifier: GPL-3.0-or-later
//! `LogViewer` (§4.10): corpo em `code.bg`, mono 12/18, stderr em danger.text.

use crate::backend::view_models::{LogLine, LogStream};
use crate::format::{format_log_time, matches_query};
use crate::theme::tokens::{self, size, MONO_FONT, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Div, IntoElement, SharedString};
use rust_i18n::t;

/// Filtra linhas pela busca (case-insensitive) e devolve as visíveis.
pub fn filter_log_lines<'a>(lines: &'a [LogLine], query: &str) -> Vec<&'a LogLine> {
    if query.trim().is_empty() {
        return lines.iter().collect();
    }
    lines
        .iter()
        .filter(|line| matches_query(&[&line.text], query))
        .collect()
}

/// Corpo do visor de logs (rolável, mono 12/18). `uniform_list` fica para
/// quando o volume crescer; o buffer é limitado a 10k linhas no parser.
pub fn log_body(
    theme: &Theme,
    lines: &[LogLine],
    wrap: bool,
    show_timestamps: bool,
    query: &str,
) -> AnyElement {
    let p = theme.palette;
    let filtered = filter_log_lines(lines, query);
    let mut body = div()
        .id("log-viewer-body")
        .role(gpui::Role::Log)
        .aria_label(t!("Logs").to_string())
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .p(px(tokens::space::LG))
        .overflow_y_scroll()
        .scrollbar_width(px(4.0))
        .when(!wrap, |el| el.overflow_x_scroll())
        .bg(theme.code_bg())
        .text_size(px(tokens::MONO.size))
        .line_height(px(tokens::MONO.line))
        .font_family(MONO_FONT);
    if filtered.is_empty() {
        body = body.child(
            div()
                .text_color(p.text_secondary)
                .font_family(UI_FONT)
                .text_size(px(tokens::SMALL.size))
                .child(t!("Nenhuma saída ainda.").to_string()),
        );
    } else {
        for line in filtered {
            let color = match line.stream {
                LogStream::Stderr => p.danger_text,
                LogStream::Stdout => p.text_primary,
            };
            let mut row = div()
                .flex()
                .items_start()
                .gap(px(tokens::space::MD))
                .w_full()
                .min_w(px(0.0))
                .text_color(color);
            if show_timestamps {
                row = row.child(
                    div()
                        .flex_none()
                        .text_color(p.text_muted)
                        .text_size(px(tokens::MONO_SM.size))
                        .font_family(MONO_FONT)
                        .child(format_log_time(line.timestamp)),
                );
            }
            row = row.child(
                div()
                    .min_w(px(0.0))
                    .flex_1()
                    .when(wrap, |el| el.whitespace_normal())
                    .when(!wrap, |el| el.whitespace_nowrap())
                    .child(line.text.clone()),
            );
            body = body.child(row);
        }
    }
    body.into_any_element()
}

/// Barra de ferramentas do LogViewer (32 px): o chamador adiciona os toggles
/// [Seguir] [Buscar] [Wrap] [Timestamps] [Exportar] [Limpar] e ações.
pub fn log_toolbar(theme: &Theme) -> Div {
    let p = theme.palette;
    // Em 360 px os controles podem quebrar para uma segunda linha em vez de
    // cortar "Timestamps"/espremer a busca; controles usam `flex_none`.
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(tokens::space::MD))
        .min_h(px(32.0))
        .flex_none()
        .px(px(tokens::space::LG))
        .py(px(tokens::space::XS))
        .border_b_1()
        .border_color(p.border_subtle)
        .bg(p.bg_surface)
        .text_size(px(tokens::SMALL.size))
        .font_family(UI_FONT)
}

pub fn stream_marker(theme: &Theme, stream: LogStream) -> Div {
    div().w(px(4.0)).h(px(4.0)).rounded_full().bg(match stream {
        LogStream::Stderr => theme.palette.danger_fg,
        LogStream::Stdout => theme.palette.text_muted,
    })
}

/// Texto de cabeçalho para terminal externo (D5).
pub fn external_terminal_panel(theme: &Theme, title: &str, command: &str, note: &str) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .flex_col()
        .gap(px(tokens::space::LG))
        .w_full()
        .p(px(tokens::space::XL))
        .rounded(px(tokens::radius::MD))
        .border_1()
        .border_color(p.border_subtle)
        .bg(theme.code_bg())
        .text_color(p.text_primary)
        .child(
            div()
                .text_size(px(tokens::BODY_MEDIUM.size))
                .font_family(UI_FONT)
                .font_weight(tokens::BODY_MEDIUM.weight)
                .child(title.to_string()),
        )
        .child(
            div()
                .px(px(tokens::space::MD))
                .py(px(tokens::space::SM))
                .rounded(px(tokens::radius::XS))
                .border_1()
                .border_color(p.border_subtle)
                .bg(p.bg_surface)
                .text_size(px(tokens::MONO.size))
                .font_family(MONO_FONT)
                .child(SharedString::from(command.to_string())),
        )
        .child(
            div()
                .text_size(px(tokens::SMALL.size))
                .font_family(UI_FONT)
                .text_color(p.text_secondary)
                .child(note.to_string()),
        )
}

pub fn _layout_sizes() -> (f32, f32) {
    (size::TARGET_MIN, size::SPARKLINE_H)
}
