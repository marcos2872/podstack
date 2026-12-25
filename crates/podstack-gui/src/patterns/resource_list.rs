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

/// Largura reservada da coluna de ações (heading e linhas devem usar o mesmo
/// valor; 3×28 + 2×4 = 92 cabe com folga em 96 px).
pub const ACTIONS_WIDTH: f32 = 96.0;

/// Cabeçalho só alinha à direita quando a coluna é numérica.
pub fn header_aligns_right(numeric: bool) -> bool {
    numeric
}

/// A coluna de ações comporta três alvos mínimos de 28 px + dois gaps de 4.
pub fn actions_width_fits(count: usize) -> bool {
    let required = count as f32 * 28.0 + count.saturating_sub(1) as f32 * 4.0;
    required <= ACTIONS_WIDTH
}

pub fn header_cell(theme: &Theme, label: &str, flex: bool, width: f32, numeric: bool) -> Div {
    // Texto/ID/Subnet ficam à esquerda; apenas colunas numéricas alinham à
    // direita (com mono/tabular), batendo com as células da linha.
    let mut cell = div()
        .flex_none()
        .text_color(theme.palette.text_muted)
        .text_size(px(tokens::LABEL.size))
        .font_weight(tokens::LABEL.weight)
        .font_family(UI_FONT)
        .whitespace_nowrap()
        .child(label.to_string());
    if flex {
        cell = cell.flex_1().min_w(px(width));
    } else {
        cell = cell.w(px(width));
    }
    if header_aligns_right(numeric) {
        cell = cell.text_right().font_family(tokens::MONO_FONT);
    }
    cell
}

/// Célula vazia do cabeçalho alinhada à coluna de ações da linha.
pub fn actions_header_cell() -> Div {
    div().w(px(ACTIONS_WIDTH)).flex_none()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn textual_headers_are_left_aligned() {
        assert!(!header_aligns_right(false));
        assert!(header_aligns_right(true));
    }

    #[test]
    fn actions_column_fits_three_targets() {
        assert!(actions_width_fits(3));
        assert!(!actions_width_fits(4));
        assert_eq!(ACTIONS_WIDTH, 96.0);
    }
}
