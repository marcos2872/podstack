// SPDX-License-Identifier: GPL-3.0-or-later
//! Seleção única/múltipla de listas (§2.3) com foco e âncora.

use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub selected: BTreeSet<String>,
    pub focused: Option<usize>,
    pub anchor: Option<usize>,
}

impl Selection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.selected.len()
    }

    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    pub fn is_selected(&self, id: &str) -> bool {
        self.selected.contains(id)
    }

    pub fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    pub fn clear_focus(&mut self) {
        self.clear();
        self.focused = None;
    }

    /// Clique com Ctrl alterna; Shift estende intervalo; clique simples seleciona só um.
    pub fn click(
        &mut self,
        id: &str,
        index: usize,
        visible_ids: &[String],
        ctrl: bool,
        shift: bool,
    ) {
        if shift {
            if let Some(anchor) = self.anchor {
                let (a, b) = if anchor <= index {
                    (anchor, index)
                } else {
                    (index, anchor)
                };
                let ids: Vec<String> = visible_ids
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i >= a && *i <= b)
                    .map(|(_, id)| id.clone())
                    .collect();
                if !ctrl {
                    self.selected.clear();
                }
                self.selected.extend(ids);
            } else {
                self.selected.clear();
                self.selected.insert(id.to_string());
                self.anchor = Some(index);
            }
            self.focused = Some(index);
            return;
        }
        if ctrl {
            if self.selected.contains(id) {
                self.selected.remove(id);
            } else {
                self.selected.insert(id.to_string());
            }
            self.focused = Some(index);
            self.anchor = Some(index);
            return;
        }
        self.selected.clear();
        self.selected.insert(id.to_string());
        self.focused = Some(index);
        self.anchor = Some(index);
    }

    /// Botão direito: seleciona a linha se não estiver selecionada; preserva lote.
    pub fn right_click(&mut self, id: &str, index: usize) {
        self.focused = Some(index);
        if !self.selected.contains(id) {
            self.selected.clear();
            self.selected.insert(id.to_string());
            self.anchor = Some(index);
        }
    }

    /// `Space` alterna a linha focada.
    pub fn toggle_focused(&mut self, visible_ids: &[String]) {
        let Some(index) = self.focused else {
            return;
        };
        let Some(id) = visible_ids.get(index) else {
            return;
        };
        if self.selected.contains(id) {
            self.selected.remove(id);
        } else {
            self.selected.insert(id.clone());
        }
        self.anchor = Some(index);
    }

    /// `Ctrl+A` seleciona apenas as linhas visíveis (filtradas).
    pub fn select_all_visible(&mut self, visible_ids: &[String]) {
        self.selected = visible_ids.iter().cloned().collect();
        if self.focused.is_none() && !visible_ids.is_empty() {
            self.focused = Some(0);
        }
        self.anchor = Some(0);
    }

    pub fn move_focus(&mut self, delta: isize, count: usize, extend: bool, visible_ids: &[String]) {
        if count == 0 {
            self.focused = None;
            return;
        }
        // A primeira seta não pula o primeiro item: sem foco, começa no índice 0.
        let next = match self.focused {
            None => 0usize,
            Some(current) => (current as isize + delta).clamp(0, count as isize - 1) as usize,
        };
        let previous = self.focused;
        self.focused = Some(next);
        if extend {
            if self.anchor.is_none() {
                self.anchor = previous.or(Some(next));
            }
            if let (Some(anchor), Some(id)) = (self.anchor, visible_ids.get(next)) {
                let (a, b) = if anchor <= next {
                    (anchor, next)
                } else {
                    (next, anchor)
                };
                self.selected = visible_ids
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i >= a && *i <= b)
                    .map(|(_, id)| id.clone())
                    .collect();
                let _ = id;
            }
        } else {
            self.anchor = Some(next);
        }
    }

    pub fn move_to(&mut self, index: Option<usize>, extend: bool, visible_ids: &[String]) {
        let Some(next) = index else {
            self.focused = None;
            return;
        };
        let count = visible_ids.len();
        if count == 0 {
            self.focused = None;
            return;
        }
        let next = next.min(count - 1);
        self.focused = Some(next);
        if extend {
            if let Some(anchor) = self.anchor {
                let (a, b) = if anchor <= next {
                    (anchor, next)
                } else {
                    (next, anchor)
                };
                self.selected = visible_ids
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i >= a && *i <= b)
                    .map(|(_, id)| id.clone())
                    .collect();
            } else {
                self.anchor = Some(next);
            }
        } else {
            self.anchor = Some(next);
        }
    }

    /// Remove IDs que deixaram de existir após refresh/filtro (F5 preserva).
    pub fn retain_existing(&mut self, valid_ids: &[String]) {
        let valid: BTreeSet<&String> = valid_ids.iter().collect();
        self.selected.retain(|id| valid.contains(id));
        if self.selected.is_empty() {
            self.anchor = None;
        }
        if let Some(index) = self.focused {
            if index >= valid_ids.len() {
                self.focused = if valid_ids.is_empty() {
                    None
                } else {
                    Some(valid_ids.len() - 1)
                };
            }
        }
    }

    pub fn selected_ids(&self, order: &[String]) -> Vec<String> {
        order
            .iter()
            .filter(|id| self.selected.contains(*id))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> Vec<String> {
        vec!["a".into(), "b".into(), "c".into(), "d".into()]
    }

    #[test]
    fn single_toggle_and_right_click() {
        let visible = ids();
        let mut sel = Selection::new();
        sel.click("b", 1, &visible, false, false);
        assert_eq!(sel.len(), 1);
        assert!(sel.is_selected("b"));
        sel.click("c", 2, &visible, true, false);
        assert!(sel.is_selected("b") && sel.is_selected("c"));
        sel.click("b", 1, &visible, true, false);
        assert!(!sel.is_selected("b"));
        // right click em linha não selecionada troca a seleção
        sel.right_click("d", 3);
        assert_eq!(sel.selected_ids(&visible), vec!["d".to_string()]);
        // right click em linha selecionada preserva o lote
        sel.click("a", 0, &visible, true, false);
        sel.right_click("d", 3);
        assert_eq!(sel.len(), 2);
        assert!(sel.is_selected("a") && sel.is_selected("d"));
    }

    #[test]
    fn shift_range_and_select_all() {
        let visible = ids();
        let mut sel = Selection::new();
        sel.click("a", 0, &visible, false, false);
        sel.click("c", 2, &visible, false, true);
        assert_eq!(sel.selected_ids(&visible), vec!["a", "b", "c"]);
        sel.clear();
        sel.select_all_visible(&visible);
        assert_eq!(sel.len(), 4);
        sel.toggle_focused(&visible);
        assert_eq!(sel.len(), 3);
        sel.clear();
        sel.retain_existing(&["c".into()]);
        assert!(sel.is_empty());
    }

    #[test]
    fn focus_moves_and_retains_existing() {
        let visible = ids();
        let mut sel = Selection::new();
        sel.focused = Some(0);
        sel.move_focus(2, visible.len(), false, &visible);
        assert_eq!(sel.focused, Some(2));
        sel.move_focus(-10, visible.len(), false, &visible);
        assert_eq!(sel.focused, Some(0));
        sel.move_focus(1, visible.len(), true, &visible);
        sel.move_focus(1, visible.len(), true, &visible);
        assert_eq!(sel.selected_ids(&visible), vec!["a", "b", "c"]);
        sel.retain_existing(&["b".into(), "d".into()]);
        // b estava selecionado; a/c não existem mais
        assert_eq!(sel.len(), 1);
        assert!(sel.is_selected("b"));
        sel.focused = Some(5);
        sel.retain_existing(&["x".into(), "y".into()]);
        assert_eq!(sel.focused, Some(1));
    }

    #[test]
    fn first_arrow_focuses_first_item_without_selecting() {
        let visible = ids();
        let mut sel = Selection::new();
        sel.move_focus(1, visible.len(), false, &visible);
        assert_eq!(sel.focused, Some(0));
        assert!(sel.is_empty());
        sel.move_focus(1, visible.len(), false, &visible);
        assert_eq!(sel.focused, Some(1));
        assert!(sel.is_empty());
        // foco não altera seleção existente sem extend
        sel.move_focus(-1, visible.len(), false, &visible);
        assert_eq!(sel.focused, Some(0));
        assert!(sel.is_empty());
    }

    #[test]
    fn focus_move_extend_starts_from_first_item() {
        let visible = ids();
        let mut sel = Selection::new();
        sel.move_focus(1, visible.len(), true, &visible);
        assert_eq!(sel.focused, Some(0));
        assert_eq!(sel.selected_ids(&visible), vec!["a".to_string()]);
        sel.move_focus(1, visible.len(), true, &visible);
        assert_eq!(
            sel.selected_ids(&visible),
            vec!["a".to_string(), "b".to_string()]
        );
    }

    #[test]
    fn move_to_home_end() {
        let visible = ids();
        let mut sel = Selection::new();
        sel.move_to(Some(3), false, &visible);
        assert_eq!(sel.focused, Some(3));
        sel.move_to(Some(0), false, &visible);
        assert_eq!(sel.focused, Some(0));
        sel.move_to(None, false, &visible);
        assert_eq!(sel.focused, None);
    }
}
