// SPDX-License-Identifier: GPL-3.0-or-later
//! Diálogo de confirmação destrutiva (§4.12, §6.4): Cancelar é o foco
//! inicial; frase de confirmação apenas para perda ampla.

use crate::app::{AppModel, ConfirmAction};
use crate::components::button::{dialog_button, ButtonVariant};
use crate::components::dialog::{dialog_body, dialog_card, dialog_footer, dialog_header, scrim};
use crate::components::focus_ring_visible;
use crate::components::input::input_box;
use crate::format::format_bytes;
use crate::icons::{icon, Icon};
use crate::theme::tokens::{self, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, MouseButton, Window};
use rust_i18n::t;

/// Frase de confirmação dependente de locale (fonte única para hint e
/// validação; substitui literais pt em `app.rs`).
pub fn confirm_phrase_for(action: &ConfirmAction) -> Option<String> {
    match action {
        ConfirmAction::PruneVolumes { .. } => Some(t!("remover tudo").to_string()),
        ConfirmAction::SetPolicyTrusted => Some(t!("LIBERAR TUDO").to_string()),
        _ => None,
    }
}

/// Corpo do diálogo de remoção de imagem em uso com plural correto.
pub fn image_in_use_confirm_body(used_by: usize) -> String {
    match used_by {
        1 => t!(
            "1 container usa esta imagem. Remover a imagem não remove o container; ele deixará de conseguir reiniciar."
        )
        .to_string(),
        n => t!(
            "%{count} containers usam esta imagem. Remover a imagem não remove os containers; eles deixarão de conseguir reiniciar.",
            count = n
        )
        .to_string(),
    }
}

impl AppModel {
    pub fn render_confirm_dialog(
        &mut self,
        theme: &Theme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(confirm) = self.confirm.clone() else {
            return div().into_any_element();
        };
        let p = theme.palette;
        let destructive = confirm.action.is_destructive();
        let (title, body, confirm_label) = self.confirm_texts(&confirm.action);
        let can_confirm = confirm
            .phrase
            .as_ref()
            .map(|phrase| confirm.typed.trim() == phrase)
            .unwrap_or(true);
        let phrase = confirm.phrase.clone();
        let error = confirm.error.as_ref().map(crate::i18n::field_error_text);
        let cancel_focus = self.confirm_cancel_focus.clone();
        let ok_focus = self.confirm_ok_focus.clone();
        let phrase_focus = self.confirm_phrase_focus.clone();

        let mut body_col = dialog_body(theme);
        body_col = body_col.child(
            div()
                .text_color(p.text_primary)
                .text_size(px(tokens::BODY.size))
                .line_height(px(tokens::BODY.line))
                .font_family(UI_FONT)
                .child(body.clone()),
        );
        let irreversibility = t!("Esta ação não pode ser desfeita.").to_string();
        if destructive && !body.contains(&irreversibility) {
            body_col = body_col.child(
                div()
                    .px(px(tokens::space::LG))
                    .py(px(tokens::space::MD))
                    .rounded(px(tokens::radius::SM))
                    .border_1()
                    .border_color(p.warning_fg.opacity(0.35))
                    .bg(p.warning_soft)
                    .text_color(p.warning_text)
                    .text_size(px(tokens::SMALL.size))
                    .font_family(UI_FONT)
                    .child(irreversibility),
            );
        }
        if let Some(phrase) = &phrase {
            let phrase_hint = t!("Digite “%{phrase}” para confirmar", phrase = phrase);
            let input = input_box(
                theme,
                "confirm-phrase",
                &confirm.typed,
                &phrase_hint,
                &phrase_focus,
                true,
                error.is_some(),
                true,
            )
            .on_mouse_down(MouseButton::Left, {
                let focus = phrase_focus.clone();
                move |_, window, cx| window.focus(&focus, cx)
            })
            .on_key_down(cx.listener(|this, event, _window, cx| {
                let outcome = if let Some(c) = this.confirm.as_mut() {
                    crate::components::input::handle_text_key(event, &mut c.typed, cx)
                } else {
                    crate::components::input::TextKeyOutcome::Ignored
                };
                match outcome {
                    crate::components::input::TextKeyOutcome::Edited => {
                        if let Some(c) = this.confirm.as_mut() {
                            c.error = None;
                        }
                        cx.notify();
                    }
                    crate::components::input::TextKeyOutcome::Submit => this.confirm_execute(cx),
                    crate::components::input::TextKeyOutcome::Cancel => this.close_confirm(cx),
                    crate::components::input::TextKeyOutcome::Ignored => {}
                }
            }));
            body_col = body_col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(tokens::space::SM))
                    .child(
                        div()
                            .text_color(p.text_secondary)
                            .text_size(px(tokens::SMALL.size))
                            .font_family(UI_FONT)
                            .child(phrase_hint),
                    )
                    .child(input)
                    .when_some(error.clone(), |el, err| {
                        el.child(
                            div()
                                .text_color(p.danger_text)
                                .text_size(px(tokens::SMALL.size))
                                .font_family(UI_FONT)
                                .child(err),
                        )
                    }),
            );
        }

        let cancel = dialog_button(
            theme,
            "confirm-cancel",
            t!("Cancelar").to_string(),
            ButtonVariant::Secondary,
            false,
        )
        .track_focus(&cancel_focus)
        .on_click(cx.listener(|this, _, _, cx| this.close_confirm(cx)));

        let ok_variant = if destructive {
            ButtonVariant::Danger
        } else {
            ButtonVariant::Primary
        };
        let ok = dialog_button(theme, "confirm-ok", confirm_label, ok_variant, !can_confirm)
            .track_focus(&ok_focus)
            .when(can_confirm, |el| {
                el.on_click(cx.listener(|this, _, _, cx| this.confirm_execute(cx)))
            });

        let header_focus = p.focus_ring;
        let header = dialog_header(theme, title.clone()).child(
            div()
                .id("confirm-close")
                .role(gpui::Role::Button)
                .aria_label(t!("Fechar").to_string())
                .flex()
                .items_center()
                .justify_center()
                .size(px(size::TARGET_MIN))
                .rounded(px(tokens::radius::SM))
                .cursor_pointer()
                .focusable()
                .tab_stop(true)
                .focus_visible(focus_ring_visible(header_focus))
                .hover(move |s| s.bg(p.bg_hover))
                .on_click(cx.listener(|this, _, _, cx| this.close_confirm(cx)))
                .child(icon(Icon::X, 14.0, p.text_secondary)),
        );

        let width = match &confirm.action {
            ConfirmAction::RemoveContainers { .. }
            | ConfirmAction::DeleteMachine { .. }
            | ConfirmAction::SetPolicyTrusted => size::DIALOG_MD,
            ConfirmAction::PruneImages { .. } | ConfirmAction::PruneVolumes { .. } => {
                size::DIALOG_MD
            }
            _ => size::DIALOG_SM,
        };
        scrim(theme)
            .child(
                dialog_card(theme, width)
                    .id("confirm-dialog")
                    .role(gpui::Role::AlertDialog)
                    .aria_label(title)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(header)
                    .child(body_col)
                    .child(dialog_footer(theme).child(cancel).child(ok)),
            )
            .into_any_element()
    }

    fn confirm_texts(&self, action: &ConfirmAction) -> (String, String, String) {
        match action {
            ConfirmAction::RemoveContainers { ids, names } => {
                if ids.len() == 1 {
                    let name = names.first().cloned().unwrap_or_default();
                    (
                        t!("Remover container “%{name}”?", name = name).to_string(),
                        t!(
                            "O container será removido. A imagem e os volumes nomeados não são apagados. Esta ação não pode ser desfeita."
                        )
                        .to_string(),
                        t!("Remover container").to_string(),
                    )
                } else {
                    let shown: Vec<String> = names.iter().take(5).cloned().collect();
                    let mut list = shown.join(", ");
                    if names.len() > 5 {
                        list.push_str(&format!(
                            " {}",
                            t!("e mais %{n}", n = names.len() - 5)
                        ));
                    }
                    (
                        t!("Remover %{count} containers?", count = ids.len()).to_string(),
                        format!(
                            "{}. {}",
                            list,
                            t!("Volumes nomeados não são removidos. Esta ação não pode ser desfeita.")
                        ),
                        t!("Remover %{count} containers", count = ids.len()).to_string(),
                    )
                }
            }
            ConfirmAction::RemoveImage {
                reference,
                in_use,
                used_by,
                ..
            } => {
                if *in_use {
                    (
                        t!("Remover imagem “%{name}”?", name = reference).to_string(),
                        image_in_use_confirm_body(*used_by),
                        t!("Remover mesmo assim").to_string(),
                    )
                } else {
                    (
                        t!("Remover imagem “%{name}”?", name = reference).to_string(),
                        t!("A imagem será removida do armazenamento local. Esta ação não pode ser desfeita.").to_string(),
                        t!("Remover imagem").to_string(),
                    )
                }
            }
            ConfirmAction::RemoveVolume { name } => (
                t!("Remover volume “%{name}”?", name = name).to_string(),
                t!(
                    "Todos os dados deste volume serão apagados permanentemente. Esta ação não pode ser desfeita."
                )
                .to_string(),
                t!("Remover volume").to_string(),
            ),
            ConfirmAction::PruneImages { count, reclaimable } => (
                t!("Limpar imagens sem uso?").to_string(),
                t!(
                    "%{count} imagens · %{size} recuperáveis. Imagens usadas por containers não são removidas.",
                    count = count,
                    size = format_bytes(*reclaimable, crate::i18n::is_pt_br())
                )
                .to_string(),
                t!(
                    "Limpar %{count} imagens (%{size})",
                    count = count,
                    size = format_bytes(*reclaimable, crate::i18n::is_pt_br())
                )
                .to_string(),
            ),
            ConfirmAction::PruneVolumes { count } => (
                t!("Limpar todos os volumes?").to_string(),
                t!(
                    "%{count} volumes serão apagados permanentemente. Digite “remover tudo” para confirmar.",
                    count = count
                )
                .to_string(),
                t!("Limpar tudo").to_string(),
            ),
            ConfirmAction::RemoveNetwork {
                name,
                in_use,
                containers,
                ..
            } => {
                if *in_use {
                    (
                        t!("Remover rede “%{name}”?", name = name).to_string(),
                        t!(
                            "%{count} containers conectados. Desconecte-os antes de remover a rede.",
                            count = containers
                        )
                        .to_string(),
                        t!("Remover rede").to_string(),
                    )
                } else {
                    (
                        t!("Remover rede “%{name}”?", name = name).to_string(),
                        t!("A rede será removida. Containers conectados não são removidos.").to_string(),
                        t!("Remover rede").to_string(),
                    )
                }
            }
            ConfirmAction::DeleteMachine { name, .. } => (
                t!("Excluir máquina “%{name}”?", name = name).to_string(),
                t!(
                    "O disco, os snapshots e os arquivos SSH da máquina serão apagados permanentemente."
                )
                .to_string(),
                t!("Excluir máquina").to_string(),
            ),
            ConfirmAction::SnapshotRestore {
                machine_name,
                snapshot,
                ..
            } => (
                t!("Restaurar snapshot “%{name}”?", name = snapshot).to_string(),
                t!(
                    "O estado atual da máquina “%{machine}” será substituído pelo snapshot.",
                    machine = machine_name
                )
                .to_string(),
                t!("Restaurar snapshot").to_string(),
            ),
            ConfirmAction::SnapshotRemove { snapshot, .. } => (
                t!("Remover snapshot “%{name}”?", name = snapshot).to_string(),
                t!("O snapshot será apagado permanentemente.").to_string(),
                t!("Remover snapshot").to_string(),
            ),
            ConfirmAction::RevokeAllConnections => (
                t!("Revogar todas as conexões?").to_string(),
                t!("Todas as sessões de agentes serão invalidadas e as aprovações pendentes serão negadas.").to_string(),
                t!("Revogar todas").to_string(),
            ),
            ConfirmAction::EnableMcp => (
                t!("Ativar servidor MCP?").to_string(),
                t!(
                    "Agentes autorizados poderão ler e alterar containers e máquinas conforme a política. Tudo é auditado e você pode revogar conexões a qualquer momento."
                )
                .to_string(),
                t!("Ativar servidor").to_string(),
            ),
            ConfirmAction::DisableMcp {
                pending_approvals,
                connections,
            } => (
                t!("Desligar servidor MCP?").to_string(),
                t!(
                    "%{connections} conexões ativas serão derrubadas e %{pending} aprovações pendentes serão negadas.",
                    connections = connections,
                    pending = pending_approvals
                )
                .to_string(),
                t!("Desligar servidor").to_string(),
            ),
            ConfirmAction::SetPolicyTrusted => (
                t!("Liberar tudo para agentes?").to_string(),
                t!(
                    "Agentes poderão remover recursos sem perguntar. Destrutivas ainda pedem confirmação quando a política permitir. Digite “LIBERAR TUDO” para confirmar."
                )
                .to_string(),
                t!("Liberar tudo").to_string(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_in_use_confirm_uses_real_plural() {
        let _guard = crate::i18n::locale_guard();
        crate::i18n::set_locale("pt-BR");
        let one = image_in_use_confirm_body(1);
        assert!(one.starts_with("1 container usa esta imagem."), "{one}");
        assert!(!one.contains("1 containers"), "{one}");
        let many = image_in_use_confirm_body(3);
        assert!(many.starts_with("3 containers usam esta imagem."), "{many}");
    }
}
