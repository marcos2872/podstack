// SPDX-License-Identifier: GPL-3.0-or-later
//! Componentes primitivos sem domínio (contrato: apenas `Theme` + props).
//! Ver `docs/port/05-design-system.md` §4 e §8.3.

pub mod badge;
pub mod banner;
pub mod breadcrumb;
pub mod button;
pub mod checkbox;
pub mod dialog;
pub mod empty_state;
pub mod fade;
pub mod icon_button;
pub mod input;
pub mod key_value;
pub mod menu;
pub mod progress;
pub mod scroll;
pub mod search_field;
pub mod segmented;
pub mod select;
pub mod skeleton;
pub mod status;
pub mod switch;
pub mod tabs;
pub mod toast;
pub mod tooltip;

use crate::theme::tokens::{self, TypeStyle, MONO_FONT, UI_FONT};
use crate::theme::Theme;
use gpui::{
    div, point, prelude::*, px, App, BoxShadow, ClickEvent, Div, MouseDownEvent, Rgba,
    SharedString, StyleRefinement, Styled, Window,
};
use std::rc::Rc;

/// Aplica um `TypeStyle` (tamanho, entrelinha, peso) a qualquer elemento estilizável.
pub fn type_style<E: Styled>(el: E, style: TypeStyle) -> E {
    el.text_size(px(style.size))
        .line_height(px(style.line))
        .font_weight(style.weight)
}

/// Texto de UI com fonte Inter e estilo dado.
pub fn ui_text(
    theme: &Theme,
    text: impl Into<SharedString>,
    style: TypeStyle,
    color: gpui::Rgba,
) -> Div {
    let _ = theme;
    type_style(div(), style)
        .font_family(UI_FONT)
        .text_color(color)
        .child(text.into())
}

/// Texto monoespaçado (IDs, portas, caminhos, logs).
pub fn mono_text(
    theme: &Theme,
    text: impl Into<SharedString>,
    style: TypeStyle,
    color: gpui::Rgba,
) -> Div {
    let _ = theme;
    type_style(div(), style)
        .font_family(MONO_FONT)
        .text_color(color)
        .child(text.into())
}

/// Rótulo em caixa alta (seção/cabeçalho) com tracking simulado por espaçamento.
pub fn section_label(theme: &Theme, text: impl Into<SharedString>) -> Div {
    ui_text(
        theme,
        text.into().to_string(),
        tokens::LABEL,
        theme.palette.text_muted,
    )
}

/// Glifo/ícone textual monocromático (fallback sem SVG embutido).
pub fn icon_glyph(glyph: impl Into<SharedString>, color: gpui::Rgba, size: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(px(size))
        .h(px(size))
        .text_color(color)
        .child(glyph.into())
}

/// Callback de clique usado por componentes (evita repetir o tipo complexo).
pub type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
/// Callback de mouse down usado por campos/busca.
pub type MouseDownHandler = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;

/// Anel de foco de 2 px desenhado como sombra externa (sem alterar layout).
///
/// O GPUI 0.3 não expõe `outline`/offset de anel; `spread_radius` de 2 px é o
/// equivalente mais próximo de `focus.ring` 2 px. Requer que o elemento tenha
/// `focus_visible(...)` e seja focável (`track_focus` ou `focusable`).
pub fn focus_ring_shadow(ring: Rgba) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: ring.into(),
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(0.0),
        spread_radius: px(2.0),
        inset: false,
    }]
}

/// Anel de foco interno de 2 px (linhas de lista, sem corte/layout shift).
pub fn focus_ring_shadow_inner(ring: Rgba) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: ring.into(),
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(0.0),
        spread_radius: px(2.0),
        inset: true,
    }]
}

/// Estilo `focus_visible` com anel externo de 2 px.
pub fn focus_ring_visible(ring: Rgba) -> impl FnOnce(StyleRefinement) -> StyleRefinement {
    move |s| s.shadow(focus_ring_shadow(ring))
}

/// Estilo `focus_visible` com anel interno de 2 px (linhas/cartões).
pub fn focus_ring_visible_inner(ring: Rgba) -> impl FnOnce(StyleRefinement) -> StyleRefinement {
    move |s| s.shadow(focus_ring_shadow_inner(ring))
}

#[cfg(test)]
mod locale_parity_tests {
    fn keys(raw: &str) -> std::collections::BTreeMap<String, String> {
        // Parser mínimo para catálogos planos `"chave": "valor"` com escapes.
        raw.lines()
            .filter_map(|line| {
                let line = line.trim().trim_end_matches(',');
                let (key, value) = line.strip_prefix('"')?.split_once("\": ")?;
                let value = value.strip_suffix('"')?;
                Some((key.to_string(), value.to_string()))
            })
            .collect()
    }

    fn placeholders(text: &str) -> std::collections::BTreeSet<String> {
        let mut out = std::collections::BTreeSet::new();
        let mut rest = text;
        while let Some(start) = rest.find("%{") {
            rest = &rest[start + 2..];
            if let Some(end) = rest.find('}') {
                out.insert(rest[..end].to_string());
                rest = &rest[end + 1..];
            } else {
                break;
            }
        }
        out
    }

    #[test]
    fn catalogs_have_same_keys_and_placeholders() {
        let pt = keys(include_str!("../../locales/pt-BR.json"));
        let en = keys(include_str!("../../locales/en-US.json"));
        assert!(pt.len() > 590);
        assert_eq!(pt.len(), en.len());
        for (key, pt_value) in &pt {
            let en_value = en
                .get(key)
                .unwrap_or_else(|| panic!("chave ausente em en-US: {key}"));
            assert!(
                !pt_value.is_empty() && !en_value.is_empty(),
                "valor vazio em {key}"
            );
            assert_eq!(
                placeholders(pt_value),
                placeholders(en_value),
                "placeholders divergentes em {key}"
            );
        }
    }
}
