// SPDX-License-Identifier: GPL-3.0-or-later
//! Conjunto mínimo de ícones SVG monocromáticos (24×24) desenhados para o
//! PodStack (formas geométricas próprias, sem logos/copiar de terceiros).
//! Renderizados via `gpui::svg().data(...)`: o GPUI usa o alfa como máscara e
//! aplica `text_color`, então o ícone herda a cor semântica do botão/linha.

use crate::components::button::ButtonVariant;
use crate::components::focus_ring_visible;
use crate::theme::tokens::{self, radius, size, TRANSPARENT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, svg, Div, ElementId, Hsla, SharedString, Stateful, Svg};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Play,
    Stop,
    Restart,
    Logs,
    Terminal,
    Trash,
    More,
    Copy,
    Refresh,
    X,
    ExternalLink,
    Plus,
    Alert,
}

const PLAY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000"><path d="M7 4.5v15l13-7.5z"/></svg>"##;
const STOP: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000"><rect x="6" y="6" width="12" height="12" rx="1.5"/></svg>"##;
const RESTART: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 12a8 8 0 1 1-2.34-5.66"/><path d="M20 4v4h-4"/></svg>"##;
const LOGS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/><path d="M9 13h6"/><path d="M9 17h6"/></svg>"##;
const TERMINAL: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2"/><path d="m7 9 3 3-3 3"/><path d="M13 15h4"/></svg>"##;
const TRASH: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h16"/><path d="M9 7V4h6v3"/><path d="M6 7l1 13h10l1-13"/><path d="M10 11v6"/><path d="M14 11v6"/></svg>"##;
const MORE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000"><circle cx="5" cy="12" r="1.8"/><circle cx="12" cy="12" r="1.8"/><circle cx="19" cy="12" r="1.8"/></svg>"##;
const COPY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V6a2 2 0 0 1 2-2h9"/></svg>"##;
const REFRESH: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 12a8 8 0 0 1-13.66 5.66"/><path d="M4 12a8 8 0 0 1 13.66-5.66"/><path d="M4 4v4h4"/><path d="M20 20v-4h-4"/></svg>"##;
const X: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2.2" stroke-linecap="round"><path d="M6 6l12 12"/><path d="M18 6 6 18"/></svg>"##;
const EXTERNAL_LINK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 4h6v6"/><path d="M20 4 11 13"/><path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/></svg>"##;
const PLUS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2.2" stroke-linecap="round"><path d="M12 5v14"/><path d="M5 12h14"/></svg>"##;
const ALERT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3 2.5 20h19z"/><path d="M12 9v5"/><path d="M12 17h.01"/></svg>"##;

impl Icon {
    /// Bytes SVG embutidos (usados por `gpui::svg().data`).
    pub fn data(self) -> &'static [u8] {
        match self {
            Icon::Play => PLAY,
            Icon::Stop => STOP,
            Icon::Restart => RESTART,
            Icon::Logs => LOGS,
            Icon::Terminal => TERMINAL,
            Icon::Trash => TRASH,
            Icon::More => MORE,
            Icon::Copy => COPY,
            Icon::Refresh => REFRESH,
            Icon::X => X,
            Icon::ExternalLink => EXTERNAL_LINK,
            Icon::Plus => PLUS,
            Icon::Alert => ALERT,
        }
    }
}

/// Elemento SVG dimensionado e tingido com a cor semântica.
pub fn icon(kind: Icon, size: f32, color: impl Into<Hsla>) -> Svg {
    svg()
        .data(kind.data())
        .size(px(size))
        .flex_none()
        .text_color(color.into())
}

/// Botão de ícone SVG com a mesma geometria/estilo do `icon_button` de
/// `components` (sem depender de alterar `components` nesta rodada).
pub fn icon_action_button(
    theme: &Theme,
    id: impl Into<ElementId>,
    kind: Icon,
    aria_label: impl Into<SharedString>,
    size_px: f32,
    variant: ButtonVariant,
    disabled: bool,
) -> Stateful<Div> {
    let p = theme.palette;
    let (fg, hover_bg, pressed_bg, rest_bg, border) = match variant {
        ButtonVariant::Primary => (
            p.text_on_accent,
            p.accent_fill_hover,
            p.accent_fill_pressed,
            p.accent_fill,
            p.accent_fill,
        ),
        ButtonVariant::Danger => (
            p.text_on_accent,
            p.danger_fg,
            p.danger_text,
            p.danger_fill,
            p.danger_fill,
        ),
        ButtonVariant::DangerGhost => (
            p.danger_text,
            p.danger_soft,
            p.danger_soft,
            TRANSPARENT,
            TRANSPARENT,
        ),
        ButtonVariant::Ghost => (
            p.text_secondary,
            p.bg_hover,
            p.bg_active,
            TRANSPARENT,
            TRANSPARENT,
        ),
        ButtonVariant::Secondary => (
            p.text_primary,
            p.bg_hover,
            p.bg_active,
            p.bg_surface,
            p.border_control,
        ),
        ButtonVariant::Link => (
            p.accent_text,
            TRANSPARENT,
            TRANSPARENT,
            TRANSPARENT,
            TRANSPARENT,
        ),
    };
    let color = if disabled { p.text_disabled } else { fg };
    let focus = p.focus_ring;
    let el = div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(aria_label)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size_px.max(size::TARGET_MIN)))
        .rounded(px(radius::SM))
        .border_1()
        .border_color(border)
        .bg(rest_bg)
        .text_color(color)
        .child(icon(kind, tokens::size::ICON, color));
    if disabled {
        el.opacity(0.55)
    } else {
        el.cursor_pointer()
            .focusable()
            .tab_stop(true)
            .hover(move |s| s.bg(hover_bg))
            .active(move |s| s.bg(pressed_bg))
            .focus_visible(focus_ring_visible(focus))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_have_valid_embedded_svg() {
        for kind in [
            Icon::Play,
            Icon::Stop,
            Icon::Restart,
            Icon::Logs,
            Icon::Terminal,
            Icon::Trash,
            Icon::More,
            Icon::Copy,
            Icon::Refresh,
            Icon::X,
            Icon::ExternalLink,
            Icon::Plus,
            Icon::Alert,
        ] {
            let data = std::str::from_utf8(kind.data()).expect("utf8 svg");
            assert!(data.starts_with("<svg"), "{kind:?} deve começar com <svg");
            assert!(data.contains("</svg>"), "{kind:?} deve fechar </svg>");
        }
    }
}
