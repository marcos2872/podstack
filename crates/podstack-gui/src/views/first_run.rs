// SPDX-License-Identifier: GPL-3.0-or-later
//! Primeiro uso mínimo (§2.1, §5) e folha de atalhos (`F1`).

use crate::app::{AppModel, DaemonStatus};
use crate::components::button::{button, dialog_button, ButtonSize, ButtonVariant};
use crate::components::dialog::{dialog_body, dialog_card, dialog_footer, dialog_header, scrim};
use crate::components::fade::bottom_fade;
use crate::components::key_value::key_value_row;
use crate::components::scroll::scroll_indicator;
use crate::theme::tokens::{self, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, MouseButton, ScrollHandle};
use rust_i18n::t;

thread_local! {
    static SHORTCUTS_SCROLL: ScrollHandle = ScrollHandle::new();
}

/// Reseta a rolagem da folha F1 ao abrir.
pub fn reset_shortcuts_scroll() {
    SHORTCUTS_SCROLL.with(|handle| handle.set_offset(gpui::point(px(0.0), px(0.0))));
}

impl AppModel {
    pub fn render_first_run(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = theme.palette;
        let (engine_label, engine_ok) = match &self.daemon {
            DaemonStatus::Online {
                engine_reachable,
                engine_version,
                ..
            } => {
                let version = engine_version
                    .as_deref()
                    .map(str::trim)
                    .filter(|version| !version.is_empty())
                    .unwrap_or("—");
                (
                    t!(
                        "Daemon online · Podman %{version} · engine %{state}",
                        version = version,
                        state = if *engine_reachable {
                            t!("acessível").to_string()
                        } else {
                            t!("aguardando").to_string()
                        }
                    )
                    .to_string(),
                    *engine_reachable,
                )
            }
            DaemonStatus::Offline { message, .. } => (
                t!("Daemon offline — %{msg}", msg = message).to_string(),
                false,
            ),
            DaemonStatus::Unknown => (t!("Verificando engine e socket…").to_string(), false),
        };
        let socket = podstack_core::paths::Paths::from_env()
            .control_socket
            .display()
            .to_string();
        let mut body = dialog_body(theme);
        body = body
            .child(
                div()
                    .text_color(p.text_secondary)
                    .text_size(px(tokens::BODY.size))
                    .font_family(UI_FONT)
                    .child(
                        t!(
                            "O PodStack gerencia containers e máquinas Linux no seu usuário. Estes são os primeiros passos:"
                        )
                        .to_string(),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .child(
                        div()
                            .size(px(8.0))
                            .rounded_full()
                            .bg(if engine_ok { p.success_fg } else { p.warning_fg }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_color(if engine_ok { p.success_text } else { p.warning_text })
                            .text_size(px(tokens::BODY.size))
                            .line_height(px(tokens::BODY.line))
                            .font_family(UI_FONT)
                            .child(engine_label),
                    ),
            )
            .child(key_value_row(theme, &t!("Socket"), &socket, true))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(tokens::space::SM))
                    .child(tip_line(theme, "Ctrl+K", t!("Abrir a paleta de comandos e navegar por tudo").to_string()))
                    .child(tip_line(theme, "Alt+1…7", t!("Trocar de seção sem usar o mouse").to_string()))
                    .child(tip_line(theme, "Ctrl+F", t!("Buscar na lista atual; Esc limpa a busca").to_string()))
                    .child(tip_line(theme, "/", t!("Focar a busca da seção").to_string()))
                    .child(tip_line(theme, "F1", t!("Ver a folha completa de atalhos").to_string())),
            );
        let started = dialog_button(
            theme,
            "first-run-start",
            t!("Começar").to_string(),
            ButtonVariant::Primary,
            false,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.dismiss_first_run(cx);
        }));
        let retry = button(
            theme,
            "first-run-retry",
            t!("Tentar novamente").to_string(),
            ButtonVariant::Secondary,
            ButtonSize::Md,
            false,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.daemon = DaemonStatus::Unknown;
            this.refresh_initial();
            cx.notify();
        }));
        scrim(theme)
            .child(
                dialog_card(theme, size::DIALOG_MD)
                    .id("first-run")
                    .role(gpui::Role::Dialog)
                    .aria_label(t!("Bem-vindo ao PodStack").to_string())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(dialog_header(
                        theme,
                        t!("Bem-vindo ao PodStack").to_string(),
                    ))
                    .child(body)
                    .child(dialog_footer(theme).child(retry).child(started)),
            )
            .into_any_element()
    }

    pub fn render_shortcuts(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = theme.palette;
        let rows = [
            ("Ctrl+K", t!("Paleta de comandos").to_string()),
            ("Ctrl+,", t!("Configurações").to_string()),
            ("Ctrl+B", t!("Recolher/expandir barra lateral").to_string()),
            ("Ctrl+Shift+B", t!("Mostrar/ocultar inspetor").to_string()),
            ("Ctrl+F", t!("Focar busca da seção").to_string()),
            ("F5", t!("Atualizar dados").to_string()),
            (
                "Alt+1…7",
                t!("Início, Containers, Imagens, Volumes, Redes, Máquinas, Agentes").to_string(),
            ),
            ("F6 / Shift+F6", t!("Próximo/anterior painel").to_string()),
            ("Ctrl+Shift+D", t!("Alternar densidade").to_string()),
            ("Ctrl+N", t!("Novo recurso do contexto").to_string()),
            (
                "↑ ↓ Home End PgUp PgDn",
                t!("Mover foco na lista (sem alterar seleção)").to_string(),
            ),
            ("Space", t!("Alternar seleção da linha focada").to_string()),
            (
                "Shift+setas",
                t!("Estender seleção a partir do foco").to_string(),
            ),
            (
                "Ctrl+A",
                t!("Selecionar todos os itens visíveis").to_string(),
            ),
            (
                "Enter",
                t!("Abrir inspetor/detalhe da linha focada").to_string(),
            ),
            ("Ctrl+Enter", t!("Ação primária na linha").to_string()),
            ("Ctrl+Shift+L", t!("Abrir aba Logs").to_string()),
            ("Ctrl+Shift+T", t!("Abrir aba Terminal").to_string()),
            ("Ctrl+Shift+C", t!("Copiar ID focado").to_string()),
            (
                "Delete",
                t!("Remover seleção (com confirmação)").to_string(),
            ),
            ("Shift+F10", t!("Menu de contexto da linha").to_string()),
            (
                "Esc",
                t!("Fechar overlay / limpar seleção / voltar").to_string(),
            ),
            ("F1", t!("Esta folha de atalhos").to_string()),
            ("Ctrl+Q", t!("Sair do app").to_string()),
        ];
        // Corpo rolável real (footer fica fixo fora do scroll), com fade e
        // thumb próprio (GPUI 0.3 não pinta scrollbar nativo).
        let scroll_handle = SHORTCUTS_SCROLL.with(|handle| handle.clone());
        let mut body = div()
            .id("shortcuts-body")
            .flex()
            .flex_col()
            .gap(px(tokens::space::SM))
            .flex_1()
            .min_h(px(0.0))
            .px(px(tokens::space::XXL))
            .py(px(tokens::space::XL))
            .overflow_y_scroll()
            .track_scroll(&scroll_handle);
        for (key, desc) in rows {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(tokens::space::XL))
                    .child(
                        div()
                            .text_color(p.text_primary)
                            .text_size(px(tokens::BODY.size))
                            .font_family(UI_FONT)
                            .child(desc),
                    )
                    .child(
                        div()
                            .px(px(tokens::space::SM))
                            .py(px(tokens::space::TWO_XS))
                            .rounded(px(tokens::radius::XS))
                            .border_1()
                            .border_color(p.border_subtle)
                            .bg(p.bg_raised)
                            .text_color(p.text_secondary)
                            .text_size(px(tokens::MONO_SM.size))
                            .font_family(tokens::MONO_FONT)
                            .child(key),
                    ),
            );
        }
        let body_wrap = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .child(body)
            .child(bottom_fade(theme, p.bg_overlay, 20.0))
            .child(
                scroll_indicator(theme, scroll_handle, p.bg_active, p.border_strong)
                    .absolute()
                    .top(px(4.0))
                    .bottom(px(4.0))
                    .right(px(4.0))
                    .w(px(4.0)),
            );
        scrim(theme)
            .child(
                dialog_card(theme, size::DIALOG_MD)
                    .id("shortcuts-sheet")
                    .role(gpui::Role::Dialog)
                    .aria_label(t!("Atalhos de teclado").to_string())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .child(dialog_header(theme, t!("Atalhos de teclado").to_string()))
                    .child(body_wrap)
                    .child(
                        dialog_footer(theme).child(
                            dialog_button(
                                theme,
                                "shortcuts-close",
                                t!("Fechar").to_string(),
                                ButtonVariant::Secondary,
                                false,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_shortcuts = false;
                                this.focus_request = Some(this.restore_focus_target());
                                cx.notify();
                            })),
                        ),
                    ),
            )
            .into_any_element()
    }
}

fn tip_line(theme: &Theme, key: &str, text: String) -> gpui::Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .gap(px(tokens::space::MD))
        .child(
            div()
                .min_w(px(72.0))
                .px(px(tokens::space::SM))
                .py(px(tokens::space::TWO_XS))
                .rounded(px(tokens::radius::XS))
                .border_1()
                .border_color(p.border_subtle)
                .bg(p.bg_raised)
                .text_color(p.text_secondary)
                .text_size(px(tokens::MONO_SM.size))
                .font_family(tokens::MONO_FONT)
                .child(key.to_string()),
        )
        .child(
            div()
                .text_color(p.text_primary)
                .text_size(px(tokens::BODY.size))
                .font_family(UI_FONT)
                .child(text),
        )
}
