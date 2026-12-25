// SPDX-License-Identifier: GPL-3.0-or-later
//! Configurações → Agentes e MCP (§9.2): servidor, política em cartões de
//! rádio ("Liberar tudo" exige digitar `LIBERAR TUDO`), clientes/skill,
//! conexões ativas e aviso de que aprovação não é sandbox.

use crate::app::{AgentsTab, AppModel, ConfirmAction, Route};
use crate::backend::view_models::SettingsCategory;
use crate::backend::BackendCommand;
use crate::components::badge::{badge, BadgeKind};
use crate::components::button::{button, ButtonSize, ButtonVariant};
use crate::components::switch::switch;
use crate::theme::tokens::{self, radius, UI_FONT};
use crate::theme::Theme;
use crate::views::settings::{setting_category_label, setting_row_shell};
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, SharedString};
use podstack_core::PolicyMode;
use rust_i18n::t;

impl AppModel {
    pub fn request_policy_change(&mut self, mode: PolicyMode, cx: &mut Context<Self>) {
        // O estado local só muda quando o daemon confirma (`BackendEvent::System`
        // ou `BackendEvent::Agent`); em erro a UI continua mostrando a política
        // realmente aplicada.
        match policy_request(mode, self.policy.mode) {
            PolicyRequest::Set(value) => {
                self.send_settings_set("agent.policy".to_string(), serde_json::json!(value));
            }
            PolicyRequest::ConfirmTrusted => {
                self.open_confirm(ConfirmAction::SetPolicyTrusted, cx);
                return;
            }
            PolicyRequest::Unchanged => {}
        }
        cx.notify();
    }

    pub fn request_mcp_toggle(&mut self, cx: &mut Context<Self>) {
        if self.policy.server_enabled {
            let pending = self.approvals.len();
            let connections = self.connections.len();
            if pending > 0 || connections > 0 {
                self.open_confirm(
                    ConfirmAction::DisableMcp {
                        pending_approvals: pending,
                        connections,
                    },
                    cx,
                );
            } else {
                self.send_settings_set("agent.mcp.enabled".to_string(), serde_json::json!(false));
            }
        } else {
            self.open_confirm(ConfirmAction::EnableMcp, cx);
        }
    }

    pub fn render_settings_agents(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = theme.palette;
        let mut col = div().flex().flex_col().gap(px(tokens::space::XL)).w_full();
        col = col.child(
            div()
                .text_color(p.text_secondary)
                .text_size(px(tokens::LABEL.size))
                .font_weight(tokens::LABEL.weight)
                .font_family(UI_FONT)
                .child(setting_category_label(SettingsCategory::Agents)),
        );

        // Servidor MCP local
        let server_on = self.policy.server_enabled;
        let server_status = if self.policy.server_running {
            t!("Ativo · %{count} conexões", count = self.connections.len()).to_string()
        } else if server_on {
            t!("Ativo · 0 conexões").to_string()
        } else {
            t!("Desligado").to_string()
        };
        col = col.child(
            setting_row_shell(
                theme,
                &t!("Servidor MCP local"),
                &t!("Agentes autorizados usam o PodStack via MCP/stdio. Tudo é auditado e pode ser revogado."),
                false,
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .child(badge(
                        theme,
                        server_status,
                        if server_on {
                            BadgeKind::Success
                        } else {
                            BadgeKind::Neutral
                        },
                    ))
                    .child(
                        switch(theme, "mcp-enabled", server_on, None, false).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.request_mcp_toggle(cx);
                            },
                        )),
                    ),
            ),
        );

        // Comando copiável
        let command_cb = crate::patterns::listener_cb(cx, |this, _, _, cx| {
            this.copy_to_clipboard(
                "mcp-command".to_string(),
                "podstack mcp serve".to_string(),
                cx,
            );
        });
        col = col.child(
            setting_row_shell(
                theme,
                &t!("Comando"),
                &t!("Execute no cliente do agente ou configure o MCP via CLI."),
                false,
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .child(
                        div()
                            .px(px(tokens::space::MD))
                            .py(px(tokens::space::SM))
                            .rounded(px(radius::XS))
                            .border_1()
                            .border_color(p.border_subtle)
                            .bg(p.bg_raised)
                            .text_color(p.text_primary)
                            .text_size(px(tokens::MONO_SM.size))
                            .font_family(tokens::MONO_FONT)
                            .child("podstack mcp serve"),
                    )
                    .child(
                        button(
                            theme,
                            "copy-mcp-command",
                            t!("Copiar").to_string(),
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            false,
                        )
                        .aria_label(t!("Copiar comando").to_string())
                        .on_click(move |ev, window, cx| command_cb(ev, window, cx)),
                    ),
            ),
        );

        // Política de permissões em cartões de rádio
        col = col.child(
            div()
                .flex()
                .flex_col()
                .gap(px(tokens::space::SM))
                .child(
                    div()
                        .text_color(p.text_primary)
                        .text_size(px(tokens::BODY_MEDIUM.size))
                        .font_weight(tokens::BODY_MEDIUM.weight)
                        .font_family(UI_FONT)
                        .child(t!("Política de permissões").to_string()),
                )
                .child(
                    div()
                        .text_color(p.text_secondary)
                        .text_size(px(tokens::SMALL.size))
                        .font_family(UI_FONT)
                        .child(
                            t!("A política é aplicada no daemon; a UI apenas reflete o estado. Não há “não perguntar de novo” para destrutivas.")
                                .to_string(),
                        ),
                ),
        );

        let modes = [
            (
                PolicyMode::ReadOnly,
                t!("Somente leitura").to_string(),
                t!("Listar, inspecionar, logs e stats; toda mutação é negada com aviso discreto.").to_string(),
                BadgeKind::Info,
                t!("info").to_string(),
            ),
            (
                PolicyMode::Ask,
                t!("Confirmar mutações").to_string(),
                t!("Leitura livre; toda mutação pede aprovação explícita de 120 s.").to_string(),
                BadgeKind::Accent,
                t!("recomendado").to_string(),
            ),
            (
                PolicyMode::Trusted,
                t!("Liberar tudo").to_string(),
                t!("Sem perguntar, inclusive remoções; ações destrutivas ainda podem exigir confirmação. Gera aviso persistente.").to_string(),
                BadgeKind::Warning,
                t!("acesso total").to_string(),
            ),
        ];
        for (mode, title, description, kind, tag) in modes {
            let selected = self.policy.mode == mode;
            let hover = p.bg_hover;
            let mut card = div()
                .id(SharedString::from(format!(
                    "policy-card-{}",
                    mode_key(mode)
                )))
                .role(gpui::Role::RadioButton)
                .aria_selected(selected)
                .aria_toggled(selected.into())
                .aria_label(title.clone())
                .flex()
                .items_start()
                .gap(px(tokens::space::MD))
                .w_full()
                .p(px(tokens::space::LG))
                .rounded(px(radius::MD))
                .border_1()
                .border_color(if selected {
                    p.accent_brand
                } else {
                    p.border_subtle
                })
                .bg(if selected {
                    p.bg_selection
                } else {
                    p.bg_surface
                })
                .cursor_pointer()
                .when(!selected, |el| el.hover(move |s| s.bg(hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.request_policy_change(mode, cx);
                }))
                .child(
                    div()
                        .flex_none()
                        .mt(px(tokens::space::XS))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(16.0))
                        .rounded_full()
                        .border_1()
                        .border_color(if selected {
                            p.accent_fill
                        } else {
                            p.border_control
                        })
                        .when(selected, |el| {
                            el.child(div().size(px(8.0)).rounded_full().bg(p.accent_fill))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(tokens::space::XS))
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(tokens::space::MD))
                                .child(
                                    div()
                                        .text_color(p.text_primary)
                                        .text_size(px(tokens::BODY_MEDIUM.size))
                                        .font_weight(tokens::BODY_MEDIUM.weight)
                                        .font_family(UI_FONT)
                                        .child(title),
                                )
                                .child(badge(theme, tag, kind)),
                        )
                        .child(
                            div()
                                .text_color(p.text_secondary)
                                .text_size(px(tokens::SMALL.size))
                                .line_height(px(tokens::SMALL.line))
                                .font_family(UI_FONT)
                                .child(description),
                        ),
                );
            if mode == PolicyMode::Trusted && selected {
                card = card.child(crate::icons::icon(
                    crate::icons::Icon::Alert,
                    14.0,
                    p.warning_text,
                ));
            }
            col = col.child(card);
        }

        // Aviso "aprovar não é sandbox" junto à política (acima do fold).
        col = col.child(
            div()
                .px(px(tokens::space::LG))
                .py(px(tokens::space::MD))
                .rounded(px(radius::SM))
                .border_1()
                .border_color(p.warning_fg.opacity(0.35))
                .bg(p.warning_soft)
                .text_color(p.warning_text)
                .text_size(px(tokens::SMALL.size))
                .line_height(px(tokens::SMALL.line))
                .font_family(UI_FONT)
                .child(
                    t!("Aprovar não é sandbox: um agente com shell/usuário pode chamar a CLI direto. Para isolar de verdade, rode o agente em container/usuário separado.")
                        .to_string(),
                ),
        );

        // Switches de capabilities
        let exec_enabled = self.policy.exec_enabled;
        col = col.child(
            setting_row_shell(
                theme,
                &t!("Permitir exec por agentes"),
                &t!("Exec one-shot em containers/máquinas; sempre exige aprovação (classe 3)."),
                false,
            )
            .child(
                switch(theme, "agent-exec", exec_enabled, None, false).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.set_setting_value(
                            "agent.exec.enabled".to_string(),
                            serde_json::json!(!exec_enabled),
                            cx,
                        );
                    },
                )),
            ),
        );
        let files_enabled = self.policy.files_enabled;
        col = col.child(
            setting_row_shell(
                theme,
                &t!("Permitir transferência de arquivos"),
                &t!("Upload/download/export/import limitados a diretórios permitidos."),
                false,
            )
            .child(
                switch(theme, "agent-files", files_enabled, None, false).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.set_setting_value(
                            "agent.files.enabled".to_string(),
                            serde_json::json!(!files_enabled),
                            cx,
                        );
                    },
                )),
            ),
        );
        let trust_destructive = self.policy.trust_destructive;
        let trust_disabled = self.policy.mode != PolicyMode::Trusted;
        col = col.child(
            setting_row_shell(
                theme,
                &t!("Confiar em ações destrutivas"),
                &t!("Só no modo Liberar tudo; classe 3 (exec/arquivos/rede) nunca é liberada automaticamente."),
                false,
            )
            .child(
                switch(theme, "agent-trust-destructive", trust_destructive, None, trust_disabled)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.policy.mode == PolicyMode::Trusted {
                            this.set_setting_value(
                                "agent.trustDestructive".to_string(),
                                serde_json::json!(!trust_destructive),
                                cx,
                            );
                        }
                    })),
            ),
        );

        // Clientes e skill
        col = col.child(
            div()
                .flex()
                .flex_col()
                .gap(px(tokens::space::MD))
                .w_full()
                .pt(px(tokens::space::LG))
                .child(
                    div()
                        .text_color(p.text_secondary)
                        .text_size(px(tokens::LABEL.size))
                        .font_weight(tokens::LABEL.weight)
                        .font_family(UI_FONT)
                        .child(t!("CLIENTES E SKILL").to_string()),
                ),
        );
        let clients = [
            ("claude-code", "Claude Code", "C"),
            ("codex", "Codex CLI", "X"),
            ("pi", "pi", "π"),
            ("cursor", "Cursor", "Z"),
            ("opencode", "opencode", "o"),
        ];
        for (client_id, client_name, monogram) in clients {
            let copy_id = client_id.to_string();
            let config_id = client_id.to_string();
            col = col.child(
                setting_row_shell(
                    theme,
                    client_name,
                    &t!("Instalação da skill é feita pela CLI com prévia do caminho/conteúdo; a UI copia o comando."),
                    false,
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(tokens::space::MD))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(24.0))
                                .rounded(px(radius::XS))
                                .bg(p.accent_soft)
                                .text_color(p.accent_text)
                                .text_size(px(tokens::SMALL.size))
                                .font_weight(tokens::BODY_MEDIUM.weight)
                                .child(monogram.to_string()),
                        )
                        .child(
                            button(
                                theme,
                                SharedString::from(format!("skill-copy-{client_id}")),
                                t!("Copiar comando").to_string(),
                                ButtonVariant::Ghost,
                                ButtonSize::Sm,
                                false,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_to_clipboard(
                                    format!("skill-{copy_id}"),
                                    format!("podstack agent install --client {copy_id}"),
                                    cx,
                                );
                            })),
                        )
                        .child(
                            button(
                                theme,
                                SharedString::from(format!("mcp-config-{client_id}")),
                                t!("Copiar configuração").to_string(),
                                ButtonVariant::Ghost,
                                ButtonSize::Sm,
                                false,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let snippet = serde_json::json!({
                                    "mcpServers": {
                                        "podstack": {
                                            "command": "podstack",
                                            "args": ["mcp", "serve"],
                                            "env": {"PODSTACK_CLIENT": config_id}
                                        }
                                    }
                                });
                                this.copy_to_clipboard(
                                    format!("mcp-{config_id}"),
                                    snippet.to_string(),
                                    cx,
                                );
                            })),
                        ),
                ),
            );
        }

        // Conexões ativas
        let connections = self.connections.clone();
        let mut conn_section = div()
            .flex()
            .flex_col()
            .gap(px(tokens::space::MD))
            .w_full()
            .pt(px(tokens::space::LG))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_color(p.text_secondary)
                            .text_size(px(tokens::LABEL.size))
                            .font_weight(tokens::LABEL.weight)
                            .font_family(UI_FONT)
                            .child(
                                t!("CONEXÕES ATIVAS (%{count})", count = connections.len())
                                    .to_string(),
                            ),
                    )
                    .child(
                        button(
                            theme,
                            "settings-view-audit",
                            t!("Ver auditoria").to_string(),
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.agents_tab = AgentsTab::Audit;
                            this.navigate(Route::Agents, cx);
                            this.request(BackendCommand::AuditQuery {
                                since: None,
                                actor: None,
                                result: None,
                            });
                            cx.notify();
                        })),
                    ),
            );
        if !self.policy.server_enabled || connections.is_empty() {
            conn_section = conn_section.child(
                div()
                    .text_color(p.text_muted)
                    .text_size(px(tokens::SMALL.size))
                    .font_family(UI_FONT)
                    .child(if !self.policy.server_enabled {
                        t!("Servidor desligado").to_string()
                    } else {
                        t!("Nenhum agente conectado").to_string()
                    }),
            );
        }
        for conn in connections {
            let revoke_id = conn.id.clone();
            conn_section = conn_section.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(tokens::space::LG))
                    .h(px(theme.row_h().as_f32()))
                    .px(px(tokens::space::LG))
                    .rounded(px(radius::SM))
                    .border_1()
                    .border_color(p.border_subtle)
                    .bg(p.bg_surface)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .text_color(p.text_primary)
                                    .text_size(px(tokens::BODY.size))
                                    .font_family(UI_FONT)
                                    .child(conn.identity()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_color(p.text_muted)
                                    .text_size(px(tokens::SMALL.size))
                                    .font_family(UI_FONT)
                                    .child(format!(
                                        "{} · {}",
                                        crate::i18n::connection_scope_label(conn.scope),
                                        conn.last_action
                                    )),
                            ),
                    )
                    .child(
                        button(
                            theme,
                            SharedString::from(format!("settings-revoke-{}", conn.id)),
                            t!("Revogar").to_string(),
                            ButtonVariant::DangerGhost,
                            ButtonSize::Sm,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.revoke_connection(revoke_id.clone(), cx);
                        })),
                    ),
            );
        }
        col = col.child(conn_section);

        col.into_any_element()
    }
}

fn mode_key(mode: PolicyMode) -> &'static str {
    match mode {
        PolicyMode::ReadOnly => "read-only",
        PolicyMode::Ask => "ask",
        PolicyMode::Trusted => "trusted",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyRequest {
    Set(&'static str),
    ConfirmTrusted,
    Unchanged,
}

/// Ação necessária para mudar a política, sem tocar no estado local.
pub fn policy_request(mode: PolicyMode, current: PolicyMode) -> PolicyRequest {
    match mode {
        PolicyMode::ReadOnly => PolicyRequest::Set("read-only"),
        PolicyMode::Ask => PolicyRequest::Set("ask"),
        PolicyMode::Trusted if current != PolicyMode::Trusted => PolicyRequest::ConfirmTrusted,
        PolicyMode::Trusted => PolicyRequest::Unchanged,
    }
}

/// Aplica a confirmação vinda do daemon; `None` (erro/sem ACK) mantém o modo.
pub fn apply_policy_ack(
    policy: &mut crate::backend::view_models::PolicyVm,
    confirmed: Option<PolicyMode>,
) {
    if let Some(mode) = confirmed {
        policy.mode = mode;
    }
}

/// `true` somente quando o ACK de `settings.set` confirmou `read-only`, caso em
/// que as aprovações pendentes devem ser negadas.
pub fn ack_denies_pending_approvals(key: &str, value: Option<&serde_json::Value>) -> bool {
    key == "agent.policy" && value.and_then(serde_json::Value::as_str) == Some("read-only")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::view_models::PolicyVm;
    use serde_json::json;

    #[test]
    fn policy_request_only_sends_after_confirmation() {
        assert_eq!(
            policy_request(PolicyMode::ReadOnly, PolicyMode::Trusted),
            PolicyRequest::Set("read-only")
        );
        assert_eq!(
            policy_request(PolicyMode::Ask, PolicyMode::ReadOnly),
            PolicyRequest::Set("ask")
        );
        assert_eq!(
            policy_request(PolicyMode::Trusted, PolicyMode::Ask),
            PolicyRequest::ConfirmTrusted
        );
        assert_eq!(
            policy_request(PolicyMode::Trusted, PolicyMode::Trusted),
            PolicyRequest::Unchanged
        );

        // Erro/rollback: sem ACK a política local permanece a antiga.
        let mut policy = PolicyVm {
            mode: PolicyMode::Ask,
            ..PolicyVm::default()
        };
        apply_policy_ack(&mut policy, None);
        assert_eq!(policy.mode, PolicyMode::Ask);
        // ACK ok só então atualiza o estado exibido.
        apply_policy_ack(&mut policy, Some(PolicyMode::ReadOnly));
        assert_eq!(policy.mode, PolicyMode::ReadOnly);
        assert!(!ack_denies_pending_approvals("agent.policy", None));
        assert!(!ack_denies_pending_approvals(
            "agent.policy",
            Some(&json!("ask"))
        ));
        assert!(ack_denies_pending_approvals(
            "agent.policy",
            Some(&json!("read-only"))
        ));
    }
}
