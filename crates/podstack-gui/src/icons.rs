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
    Info,
    Lock,
    Check,
    Minus,
    Home,
    Containers,
    Images,
    Volumes,
    Networks,
    Machines,
    Agents,
    Settings,
    Search,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronDown,
    Layers,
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
const INFO: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M12 11v5"/><path d="M12 8h.01"/></svg>"##;
const LOCK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="5" y="10" width="14" height="10" rx="2"/><path d="M8 10V7a4 4 0 0 1 8 0v3"/><path d="M12 14v2"/></svg>"##;
const CHECK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12 4.5 4.5L19 7"/></svg>"##;
const MINUS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2.2" stroke-linecap="round"><path d="M6 12h12"/></svg>"##;
const HOME: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 11 12 4l8 7"/><path d="M6 10v10h12V10"/><path d="M10 20v-6h4v6"/></svg>"##;
const CONTAINERS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="5" width="17" height="14" rx="2"/><path d="M3.5 10h17"/><path d="M7.5 14.5h.01"/><path d="M11 14.5h.01"/></svg>"##;
const IMAGES: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="4.5" width="17" height="15" rx="2"/><circle cx="8.5" cy="9.5" r="1.5"/><path d="m4 17 5-5 4 4 3-3 4 4"/></svg>"##;
const VOLUMES: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><ellipse cx="12" cy="6" rx="7" ry="3"/><path d="M5 6v12c0 1.7 3.1 3 7 3s7-1.3 7-3V6"/><path d="M5 12c0 1.7 3.1 3 7 3s7-1.3 7-3"/></svg>"##;
const NETWORKS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="5" r="2.5"/><circle cx="5" cy="18" r="2.5"/><circle cx="19" cy="18" r="2.5"/><path d="M12 7.5v4"/><path d="m10 13-3.5 3"/><path d="m14 13 3.5 3"/></svg>"##;
const MACHINES: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="5" width="17" height="11" rx="2"/><path d="M9 20h6"/><path d="M12 16v4"/></svg>"##;
const AGENTS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m12 3 2.2 6.8L21 12l-6.8 2.2L12 21l-2.2-6.8L3 12l6.8-2.2z"/></svg>"##;
const SETTINGS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h10"/><path d="M18 7h2"/><circle cx="16" cy="7" r="2"/><path d="M4 12h2"/><path d="M10 12h10"/><circle cx="8" cy="12" r="2"/><path d="M4 17h10"/><path d="M18 17h2"/><circle cx="16" cy="17" r="2"/></svg>"##;
const SEARCH: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="10.5" cy="10.5" r="6.5"/><path d="m15.5 15.5 5 5"/></svg>"##;
const CHEVRON_LEFT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m15 5-7 7 7 7"/></svg>"##;
const CHEVRON_RIGHT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m9 5 7 7-7 7"/></svg>"##;
const CHEVRON_UP: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m5 15 7-7 7 7"/></svg>"##;
const CHEVRON_DOWN: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m5 9 7 7 7-7"/></svg>"##;
const LAYERS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m12 4 8 4-8 4-8-4z"/><path d="m4 12 8 4 8-4"/><path d="m4 16 8 4 8-4"/></svg>"##;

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
            Icon::Info => INFO,
            Icon::Lock => LOCK,
            Icon::Check => CHECK,
            Icon::Minus => MINUS,
            Icon::Home => HOME,
            Icon::Containers => CONTAINERS,
            Icon::Images => IMAGES,
            Icon::Volumes => VOLUMES,
            Icon::Networks => NETWORKS,
            Icon::Machines => MACHINES,
            Icon::Agents => AGENTS,
            Icon::Settings => SETTINGS,
            Icon::Search => SEARCH,
            Icon::ChevronLeft => CHEVRON_LEFT,
            Icon::ChevronRight => CHEVRON_RIGHT,
            Icon::ChevronUp => CHEVRON_UP,
            Icon::ChevronDown => CHEVRON_DOWN,
            Icon::Layers => LAYERS,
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
            Icon::Info,
            Icon::Lock,
            Icon::Check,
            Icon::Minus,
            Icon::Home,
            Icon::Containers,
            Icon::Images,
            Icon::Volumes,
            Icon::Networks,
            Icon::Machines,
            Icon::Agents,
            Icon::Settings,
            Icon::Search,
            Icon::ChevronLeft,
            Icon::ChevronRight,
            Icon::ChevronUp,
            Icon::ChevronDown,
            Icon::Layers,
        ] {
            let data = std::str::from_utf8(kind.data()).expect("utf8 svg");
            assert!(data.starts_with("<svg"), "{kind:?} deve começar com <svg");
            assert!(data.contains("</svg>"), "{kind:?} deve fechar </svg>");
        }
    }
}
