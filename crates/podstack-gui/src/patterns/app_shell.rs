// SPDX-License-Identifier: GPL-3.0-or-later
//! Estrutura de layout do shell: sidebar | conteúdo | status bar.

use crate::theme::tokens::{self, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div};

/// Container raiz do app (flex row, 100%×100%).
pub fn shell_root(theme: &Theme) -> Div {
    div()
        .relative()
        .flex()
        .flex_row()
        .size_full()
        .bg(theme.palette.bg_canvas)
        .text_color(theme.palette.text_primary)
        .font_family(UI_FONT)
        .overflow_hidden()
}

/// Coluna principal (header + banner + conteúdo + status bar).
pub fn main_column() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .overflow_hidden()
}

/// Área de conteúdo rolável entre header/banners e status bar.
pub fn content_area() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .overflow_hidden()
}

/// Painel de lista (fundo `bg.surface`).
pub fn list_panel(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .bg(theme.palette.bg_surface)
}

/// Divisória vertical de 1 px.
pub fn divider_v(theme: &Theme) -> Div {
    div()
        .w(px(1.0))
        .h_full()
        .flex_none()
        .bg(theme.palette.border_subtle)
}

/// Barra de status inferior (26 px).
pub fn status_bar(theme: &Theme) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens::space::LG))
        .h(px(size::STATUSBAR))
        .flex_none()
        .px(px(tokens::space::LG))
        .border_t_1()
        .border_color(p.border_subtle)
        .bg(p.bg_canvas)
        .text_color(p.text_secondary)
        .text_size(px(tokens::SMALL.size))
        .font_family(UI_FONT)
}

/// Quais indicadores da status bar devem aparecer conforme estado de
/// conexão/compactação (offline esconde MCP/acesso total/versão; pendências
/// continuam visíveis apenas quando o daemon responde).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatusBarState {
    pub show_counts: bool,
    pub show_pending: bool,
    pub show_mcp: bool,
    pub show_full_access: bool,
    pub show_version: bool,
}

pub fn status_bar_state(
    offline: bool,
    compact: bool,
    mcp_active: bool,
    pending: usize,
    full_access: bool,
) -> StatusBarState {
    StatusBarState {
        show_counts: !offline,
        show_pending: !offline && pending > 0,
        show_mcp: !offline && mcp_active,
        show_full_access: !offline && full_access,
        show_version: !compact,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_hides_fake_agent_state() {
        let state = status_bar_state(true, false, true, 2, true);
        assert!(!state.show_counts);
        assert!(!state.show_pending);
        assert!(!state.show_mcp);
        assert!(!state.show_full_access);
        assert!(state.show_version);
    }

    #[test]
    fn compact_hides_version_and_online_shows_state() {
        let state = status_bar_state(false, true, true, 1, true);
        assert!(state.show_counts);
        assert!(state.show_pending);
        assert!(state.show_mcp);
        assert!(state.show_full_access);
        assert!(!state.show_version);
    }
}
