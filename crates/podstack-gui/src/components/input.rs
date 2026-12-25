// SPDX-License-Identifier: GPL-3.0-or-later
//! `Input` (§4.7), rótulo/ajuda/erro e captura de texto via teclado.
//!
//! O GPUI 0.3 exige `EntityInputHandler` para IME nativo; neste v1 o campo
//! usa `on_key_down` e mantém um buffer com cursor/seleção/undo em estado de
//! thread (`TextBuffer`), suficiente para edição comum (setas, Home/End,
//! Delete/Backspace, Ctrl+A/C/X/V/Z). IME/composição continua como limitação
//! documentada em `docs/port/14-gui.md`.

use crate::theme::tokens::{self, radius, MONO_FONT, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{
    div, px, App, ClipboardItem, Div, ElementId, FocusHandle, IntoElement, KeyDownEvent,
    MouseButton, SharedString, Stateful, Window,
};
use rust_i18n::t;
use std::cell::RefCell;

/// Resultado de uma tecla processada em um campo de texto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKeyOutcome {
    Edited,
    Submit,
    Cancel,
    Ignored,
}

/// Resultado detalhado da edição (inclui teclas consumidas sem alterar o texto,
/// como setas/Home/End/Ctrl+A). Callers novos podem usar para dar `notify`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEditOutcome {
    Edited,
    Submit,
    Cancel,
    Handled,
    Ignored,
}

impl TextEditOutcome {
    pub fn to_key_outcome(self) -> TextKeyOutcome {
        match self {
            TextEditOutcome::Edited => TextKeyOutcome::Edited,
            TextEditOutcome::Submit => TextKeyOutcome::Submit,
            TextEditOutcome::Cancel => TextKeyOutcome::Cancel,
            TextEditOutcome::Handled | TextEditOutcome::Ignored => TextKeyOutcome::Ignored,
        }
    }
}

/// Buffer de edição com cursor, seleção e undo (índices em bytes, sempre em
/// fronteiras de caractere).
#[derive(Clone, Debug, Default)]
pub struct TextBuffer {
    value: String,
    cursor: usize,
    anchor: Option<usize>,
    undo: Vec<String>,
}

const UNDO_LIMIT: usize = 64;

impl TextBuffer {
    pub fn new(value: impl Into<String>) -> Self {
        let value = value.into();
        let cursor = value.len();
        Self {
            value,
            cursor,
            anchor: None,
            undo: Vec::new(),
        }
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn sync(&mut self, value: &str) {
        if self.value != value {
            self.value = value.to_string();
            self.cursor = self.value.len();
            self.anchor = None;
            self.undo.clear();
        }
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn selection(&self) -> Option<(usize, usize)> {
        self.anchor.and_then(|anchor| {
            if anchor == self.cursor {
                None
            } else if anchor < self.cursor {
                Some((anchor, self.cursor))
            } else {
                Some((self.cursor, anchor))
            }
        })
    }

    pub fn selected_text(&self) -> Option<&str> {
        self.selection().map(|(start, end)| &self.value[start..end])
    }

    fn snapshot(&mut self) {
        if self.undo.last().map(String::as_str) != Some(self.value.as_str()) {
            self.undo.push(self.value.clone());
            if self.undo.len() > UNDO_LIMIT {
                self.undo.remove(0);
            }
        }
    }

    pub fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection() else {
            return false;
        };
        self.snapshot();
        self.value.replace_range(start..end, "");
        self.cursor = start;
        self.anchor = None;
        true
    }

    pub fn insert(&mut self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if text.is_empty() {
            return false;
        }
        self.snapshot();
        self.delete_selection_internal();
        let at = self.cursor;
        self.value.insert_str(at, &text);
        self.cursor = at + text.len();
        self.anchor = None;
        true
    }

    fn delete_selection_internal(&mut self) -> bool {
        if let Some((start, end)) = self.selection() {
            self.value.replace_range(start..end, "");
            self.cursor = start;
            self.anchor = None;
            true
        } else {
            false
        }
    }

    pub fn backspace(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let prev = self.prev_boundary(self.cursor);
        self.snapshot();
        self.value.replace_range(prev..self.cursor, "");
        self.cursor = prev;
        true
    }

    pub fn delete(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        if self.cursor >= self.value.len() {
            return false;
        }
        let next = self.next_boundary(self.cursor);
        self.snapshot();
        self.value.replace_range(self.cursor..next, "");
        true
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.value.len();
    }

    pub fn clear(&mut self) -> bool {
        if self.value.is_empty() {
            return false;
        }
        self.snapshot();
        self.value.clear();
        self.cursor = 0;
        self.anchor = None;
        true
    }

    pub fn move_left(&mut self, extend: bool) {
        let target = self.prev_boundary(self.cursor);
        self.move_to(target, extend);
    }

    pub fn move_right(&mut self, extend: bool) {
        let target = self.next_boundary(self.cursor);
        self.move_to(target, extend);
    }

    pub fn move_home(&mut self, extend: bool) {
        self.move_to(0, extend);
    }

    pub fn move_end(&mut self, extend: bool) {
        let end = self.value.len();
        self.move_to(end, extend);
    }

    fn move_to(&mut self, target: usize, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = target;
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo.pop() else {
            return false;
        };
        self.value = prev;
        self.cursor = self.value.len();
        self.anchor = None;
        true
    }

    fn prev_boundary(&self, at: usize) -> usize {
        self.value[..at]
            .char_indices()
            .next_back()
            .map(|(idx, _)| idx)
            .unwrap_or(0)
    }

    fn next_boundary(&self, at: usize) -> usize {
        if at >= self.value.len() {
            return self.value.len();
        }
        let ch_len = self.value[at..]
            .chars()
            .next()
            .map(char::len_utf8)
            .unwrap_or(1);
        at + ch_len
    }
}

thread_local! {
    static EDIT_BUFFER: RefCell<TextBuffer> = RefCell::new(TextBuffer::default());
}

/// Aplica uma tecla a um `TextBuffer` (sem cursor persistente no caller).
pub fn handle_text_buffer_key(
    event: &KeyDownEvent,
    buffer: &mut TextBuffer,
    cx: &mut App,
) -> TextEditOutcome {
    let ks = &event.keystroke;
    if ks.modifiers.platform || ks.modifiers.function {
        return TextEditOutcome::Ignored;
    }
    if ks.modifiers.control {
        let key = ks.key.to_ascii_lowercase();
        match key.as_str() {
            "a" => {
                buffer.select_all();
                cx.stop_propagation();
                return TextEditOutcome::Handled;
            }
            "c" => {
                let text = buffer
                    .selected_text()
                    .map(str::to_string)
                    .unwrap_or_else(|| buffer.value.clone());
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                cx.stop_propagation();
                return TextEditOutcome::Handled;
            }
            "x" => {
                let text = buffer
                    .selected_text()
                    .map(str::to_string)
                    .unwrap_or_else(|| buffer.value.clone());
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                let changed = if buffer.selection().is_some() {
                    buffer.delete_selection()
                } else {
                    buffer.clear()
                };
                cx.stop_propagation();
                return if changed {
                    TextEditOutcome::Edited
                } else {
                    TextEditOutcome::Handled
                };
            }
            "v" => {
                if let Some(item) = cx.read_from_clipboard() {
                    if let Some(text) = item.text() {
                        let cleaned = text.replace(['\n', '\r'], " ");
                        if buffer.insert(&cleaned) {
                            cx.stop_propagation();
                            return TextEditOutcome::Edited;
                        }
                    }
                }
                return TextEditOutcome::Ignored;
            }
            "z" => {
                let undone = buffer.undo();
                cx.stop_propagation();
                return if undone {
                    TextEditOutcome::Edited
                } else {
                    TextEditOutcome::Handled
                };
            }
            _ => return TextEditOutcome::Ignored,
        }
    }
    if ks.modifiers.alt {
        return TextEditOutcome::Ignored;
    }
    let shift = ks.modifiers.shift;
    match ks.key.as_str() {
        "enter" | "return" => {
            cx.stop_propagation();
            return TextEditOutcome::Submit;
        }
        "escape" => {
            cx.stop_propagation();
            return TextEditOutcome::Cancel;
        }
        "backspace" => {
            let changed = buffer.backspace();
            cx.stop_propagation();
            return if changed {
                TextEditOutcome::Edited
            } else {
                TextEditOutcome::Handled
            };
        }
        "delete" => {
            let changed = buffer.delete();
            cx.stop_propagation();
            return if changed {
                TextEditOutcome::Edited
            } else {
                TextEditOutcome::Handled
            };
        }
        "left" => {
            buffer.move_left(shift);
            cx.stop_propagation();
            return TextEditOutcome::Handled;
        }
        "right" => {
            buffer.move_right(shift);
            cx.stop_propagation();
            return TextEditOutcome::Handled;
        }
        "home" => {
            buffer.move_home(shift);
            cx.stop_propagation();
            return TextEditOutcome::Handled;
        }
        "end" => {
            buffer.move_end(shift);
            cx.stop_propagation();
            return TextEditOutcome::Handled;
        }
        "space" => {
            buffer.insert(" ");
            cx.stop_propagation();
            return TextEditOutcome::Edited;
        }
        // Nunca roubar Tab/navegação vertical (lista/abas/diálogos).
        "tab" | "up" | "down" | "pageup" | "pagedown" => return TextEditOutcome::Ignored,
        _ => {}
    }
    if let Some(ch) = ks.key_char.as_ref() {
        let filtered: String = ch.chars().filter(|c| !c.is_control()).collect();
        if !filtered.is_empty() && buffer.insert(&filtered) {
            cx.stop_propagation();
            return TextEditOutcome::Edited;
        }
    } else if ks.key.chars().count() == 1 {
        if let Some(ch) = ks.key.chars().next() {
            if !ch.is_control() && buffer.insert(&ch.to_string()) {
                cx.stop_propagation();
                return TextEditOutcome::Edited;
            }
        }
    }
    TextEditOutcome::Ignored
}

/// Aplica uma tecla ao valor do campo (mantendo cursor/seleção/undo em um
/// buffer de thread sincronizado pelo conteúdo) e interrompe a propagação
/// quando consumida.
pub fn handle_text_key(event: &KeyDownEvent, value: &mut String, cx: &mut App) -> TextKeyOutcome {
    EDIT_BUFFER.with(|cell| {
        let mut buffer = cell.borrow_mut();
        buffer.sync(value);
        let outcome = handle_text_buffer_key(event, &mut buffer, cx);
        *value = buffer.value.clone();
        outcome.to_key_outcome()
    })
}

/// Caixa de campo base (Input/SearchField/Select). O chamador encadeia
/// `.on_key_down(...)` para editar o valor.
#[allow(clippy::too_many_arguments)]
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
    input_box_accessible(
        theme,
        id,
        value,
        placeholder,
        placeholder,
        focus,
        mono,
        invalid,
        enabled,
    )
}

/// Variante com rótulo acessível separado do placeholder (recomendada em
/// formulários: o leitor anuncia o rótulo do campo, não o exemplo).
#[allow(clippy::too_many_arguments)]
pub fn input_box_accessible(
    theme: &Theme,
    id: impl Into<ElementId>,
    value: &str,
    placeholder: &str,
    aria_label: &str,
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
    let border_strong = p.border_strong;
    let mut el = div()
        .id(id)
        .track_focus(focus)
        .role(gpui::Role::TextInput)
        .aria_value(value.to_string())
        .aria_placeholder(placeholder.to_string())
        .aria_label(aria_label.to_string())
        .flex()
        .items_center()
        .h(px(theme.control_h().as_f32()))
        .w_full()
        .min_w(px(0.0))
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
        .focus_visible(move |s| {
            let s = crate::components::focus_ring_visible(focus_ring)(s);
            s.border_color(focus_ring)
        })
        .child(content);
    // GPUI 0.3 não expõe `aria-invalid`; expomos a condição em `aria_description`
    // e na borda `danger.fg` para leitor de tela e cor.
    if invalid {
        el = el.aria_description(t!("Campo inválido").to_string());
    }
    if enabled {
        el = el.cursor_text().when(!invalid, move |el| {
            el.hover(move |s| s.border_color(border_strong))
        });
    }
    el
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
            .text_color(p.text_secondary)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_buffer_cursor_and_editing() {
        let mut b = TextBuffer::new("abc");
        b.move_left(false);
        b.move_left(false);
        assert!(b.insert("X"));
        assert_eq!(b.value(), "aXbc");
        assert!(b.backspace());
        assert_eq!(b.value(), "abc");
        b.move_home(false);
        assert!(b.delete());
        assert_eq!(b.value(), "bc");
        b.move_end(false);
        assert!(b.insert("!"));
        assert_eq!(b.value(), "bc!");
    }

    #[test]
    fn text_buffer_select_all_and_replace() {
        let mut b = TextBuffer::new("hello");
        b.select_all();
        assert_eq!(b.selected_text(), Some("hello"));
        assert!(b.insert("x"));
        assert_eq!(b.value(), "x");
        assert_eq!(b.selection(), None);
    }

    #[test]
    fn text_buffer_shift_selection_and_undo() {
        let mut b = TextBuffer::new("abcd");
        b.move_left(true);
        b.move_left(true);
        assert_eq!(b.selected_text(), Some("cd"));
        assert!(b.backspace());
        assert_eq!(b.value(), "ab");
        assert!(b.undo());
        assert_eq!(b.value(), "abcd");
    }

    #[test]
    fn text_buffer_handles_multibyte_boundaries() {
        let mut b = TextBuffer::new("ação");
        b.backspace();
        assert_eq!(b.value(), "açã");
        b.move_left(false);
        b.move_left(false);
        b.backspace();
        assert_eq!(b.value(), "çã");
        b.move_home(false);
        b.move_right(false);
        b.insert("a");
        assert_eq!(b.value(), "çaã");
    }

    #[test]
    fn text_buffer_navigation_keys() {
        let mut b = TextBuffer::new("linha");
        b.move_home(false);
        assert_eq!(b.cursor(), 0);
        b.move_right(false);
        assert_eq!(b.cursor(), 1);
        b.move_end(false);
        assert_eq!(b.cursor(), "linha".len());
    }
}
