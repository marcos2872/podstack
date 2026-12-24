// SPDX-License-Identifier: GPL-3.0-or-later
//! `Input` (§4.7), rótulo/ajuda/erro e captura de texto via teclado.
//!
//! O GPUI 0.3 exige `EntityInputHandler` para IME nativo; neste v1 o campo
//! usa `on_key_down` (caracteres, backspace, colar) e mantém o IME como
//! limitação documentada em `docs/port/14-gui.md`.

use crate::theme::tokens::{self, radius, MONO_FONT, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{
    div, px, App, Div, ElementId, FocusHandle, IntoElement, KeyDownEvent, MouseButton,
    SharedString, Stateful, Window,
};

/// Resultado de uma tecla processada em um campo de texto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKeyOutcome {
    Edited,
    Submit,
    Cancel,
    Ignored,
}

/// Aplica uma tecla ao valor do campo (sem cursor/IME) e interrompe a
/// propagação quando consumida.
pub fn handle_text_key(event: &KeyDownEvent, value: &mut String, cx: &mut App) -> TextKeyOutcome {
    let ks = &event.keystroke;
    if ks.modifiers.platform || ks.modifiers.function {
        return TextKeyOutcome::Ignored;
    }
    if ks.modifiers.control {
        if ks.key.eq_ignore_ascii_case("v") {
            if let Some(item) = cx.read_from_clipboard() {
                if let Some(text) = item.text() {
                    value.push_str(&text.replace(['\n', '\r'], " "));
                    cx.stop_propagation();
                    return TextKeyOutcome::Edited;
                }
            }
        }
        return TextKeyOutcome::Ignored;
    }
    if ks.modifiers.alt {
        return TextKeyOutcome::Ignored;
    }
    match ks.key.as_str() {
        "enter" | "return" => {
            cx.stop_propagation();
            return TextKeyOutcome::Submit;
        }
        "escape" => {
            cx.stop_propagation();
            return TextKeyOutcome::Cancel;
        }
        "backspace" => {
            value.pop();
            cx.stop_propagation();
            return TextKeyOutcome::Edited;
        }
        "space" => {
            value.push(' ');
            cx.stop_propagation();
            return TextKeyOutcome::Edited;
        }
        "tab" | "delete" | "left" | "right" | "up" | "down" | "home" | "end" | "pageup"
        | "pagedown" => return TextKeyOutcome::Ignored,
        _ => {}
    }
    if let Some(ch) = ks.key_char.as_ref() {
        let filtered: String = ch.chars().filter(|c| !c.is_control()).collect();
        if !filtered.is_empty() {
            value.push_str(&filtered);
            cx.stop_propagation();
            return TextKeyOutcome::Edited;
        }
    } else if ks.key.chars().count() == 1 {
        if let Some(ch) = ks.key.chars().next() {
            if !ch.is_control() {
                value.push(ch);
                cx.stop_propagation();
                return TextKeyOutcome::Edited;
            }
        }
    }
    TextKeyOutcome::Ignored
}

/// Caixa de campo base (Input/SearchField/Select). O chamador encadeia
/// `.on_key_down(...)` para editar o valor.
pub fn input_box(
    theme: &Theme,
    id: impl Into<ElementId>,
    value: &str,
    placeholder: &str,
    focus: &FocusHandle,
    mono: bool,
    invalid: bool,
    enabled: bool,
) -> Stateful<Div> {
    let p = theme.palette;
    let border = if invalid {
        p.danger_fg
    } else {
        p.border_control
    };
    let text_color = if enabled {
        p.text_primary
    } else {
        p.text_disabled
    };
    let bg = if enabled { p.bg_raised } else { p.bg_surface };
    let is_empty = value.is_empty();
    let content: SharedString = if is_empty {
        placeholder.to_string().into()
    } else {
        value.to_string().into()
    };
    let shown_color = if is_empty { p.text_muted } else { text_color };
    let font = if mono { MONO_FONT } else { UI_FONT };
    let style = tokens::BODY;
    let focus_ring = p.focus_ring;
    div()
        .id(id)
        .track_focus(focus)
        .role(gpui::Role::TextInput)
        .aria_value(value.to_string())
        .aria_placeholder(placeholder.to_string())
        .aria_label(placeholder.to_string())
        .flex()
        .items_center()
        .h(px(theme.control_h().as_f32()))
        .w_full()
        .px(px(tokens::space::LG))
        .rounded(px(radius::SM))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(shown_color)
        .text_size(px(style.size))
        .line_height(px(style.line))
        .font_weight(style.weight)
        .font_family(font)
        .whitespace_nowrap()
        .text_ellipsis()
        .focus_visible(move |s| s.border_color(focus_ring))
        .child(content)
}

/// Rótulo de campo (12/500).
pub fn field_label(theme: &Theme, label: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(tokens::SMALL.size))
        .font_weight(tokens::BODY_MEDIUM.weight)
        .font_family(UI_FONT)
        .text_color(theme.palette.text_secondary)
        .child(label.into())
}

/// Linha de ajuda ou erro abaixo do campo (altura reservada pelo chamador).
pub fn field_message(theme: &Theme, error: Option<&str>, help: Option<&str>) -> Div {
    let p = theme.palette;
    match (error, help) {
        (Some(err), _) => div()
            .flex()
            .items_center()
            .gap(px(tokens::space::XS))
            .text_size(px(tokens::SMALL.size))
            .font_family(UI_FONT)
            .text_color(p.danger_text)
            .child(format!("! {err}")),
        (None, Some(help)) => div()
            .text_size(px(tokens::SMALL.size))
            .font_family(UI_FONT)
            .text_color(p.text_muted)
            .child(help.to_string()),
        (None, None) => div().h(px(tokens::space::LG)),
    }
}

/// Campo completo: rótulo + caixa + ajuda/erro. O chamador passa a caixa já
/// com o handler de teclado e o sufixo opcional.
pub fn field_shell(
    theme: &Theme,
    label: &str,
    error: Option<&str>,
    help: Option<&str>,
    input: impl IntoElement,
    suffix: Option<&str>,
) -> Div {
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(tokens::space::MD))
        .w_full();
    row = row.child(div().flex_1().w_full().child(input));
    if let Some(suffix) = suffix {
        row = row.child(
            div()
                .flex_none()
                .text_color(theme.palette.text_muted)
                .text_size(px(tokens::SMALL.size))
                .font_family(UI_FONT)
                .child(suffix.to_string()),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap(px(tokens::space::SM))
        .w_full()
        .child(field_label(theme, label))
        .child(row)
        .child(field_message(theme, error, help))
}

/// Foca o campo ao clicar.
pub fn focus_on_click(
    focus: &FocusHandle,
) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    let focus = focus.clone();
    move |event: &gpui::MouseDownEvent, window: &mut Window, cx: &mut App| {
        if event.button == MouseButton::Left {
            window.focus(&focus, cx);
        }
    }
}
