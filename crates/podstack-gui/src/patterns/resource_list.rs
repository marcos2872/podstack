// SPDX-License-Identifier: GPL-3.0-or-later
//! Cabeçalho de tabela e contêiner de lista virtualizada (§4.4).

use crate::components::skeleton::skeleton_table;
use crate::theme::tokens::{self, radius, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, uniform_list, AnyElement, Div, SharedString, UniformList};

pub fn table_header(theme: &Theme, cells: Vec<AnyElement>) -> Div {
    let p = theme.palette;
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(tokens::space::LG))
        .h(theme.table_header_h())
        .w_full()
        .px(px(tokens::space::LG))
        .flex_none()
        .border_b_1()
        .border_color(p.border_default)
        .bg(p.bg_surface)
        .text_color(p.text_muted)
        .text_size(px(tokens::LABEL.size))
        .font_weight(tokens::LABEL.weight)
        .font_family(UI_FONT);
    for cell in cells {
        row = row.child(cell);
    }
    row
}

pub fn header_cell(theme: &Theme, label: &str, flex: bool, width: f32, numeric: bool) -> Div {
    let mut cell = div()
        .flex_none()
        .text_color(theme.palette.text_muted)
        .text_size(px(tokens::LABEL.size))
        .font_weight(tokens::LABEL.weight)
        .font_family(UI_FONT)
        .text_right()
        .child(label.to_string());
    if flex {
        cell = cell.flex_1().min_w(px(width));
    } else {
        cell = cell.w(px(width));
    }
    if numeric {
        cell = cell.text_right().font_family(tokens::MONO_FONT);
    }
    cell
}

/// Lista virtualizada com altura fixa por linha.
pub fn virtual_list(
    id: &'static str,
    count: usize,
    render: impl 'static
        + Fn(std::ops::Range<usize>, &mut gpui::Window, &mut gpui::App) -> Vec<AnyElement>,
) -> UniformList {
    uniform_list(id, count, move |range, window, cx| {
        render(range, window, cx)
    })
}

/// Lista vazia/carregando com skeleton de 6 linhas (primeira carga).
pub fn list_loading(theme: &Theme, widths: &[f32]) -> AnyElement {
    skeleton_table(theme, "list-skeleton", widths)
}

/// Painel de estado vazio centralizado.
pub fn list_empty_container() -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .flex_1()
        .min_h(px(240.0))
        .p(px(tokens::space::XXXL))
        .rounded(px(radius::MD))
}

/// Rodapé do toolbar ("3 de 12 containers").
pub fn result_count(theme: &Theme, visible: usize, total: usize, noun: &str) -> Div {
    div()
        .text_color(theme.palette.text_muted)
        .text_size(px(tokens::SMALL.size))
        .font_family(tokens::MONO_FONT)
        .child(format!("{visible} de {total} {noun}"))
}

pub fn _shared_string(text: &str) -> SharedString {
    SharedString::from(text.to_string())
}
