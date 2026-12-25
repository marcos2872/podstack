// SPDX-License-Identifier: GPL-3.0-or-later
//! Painel `/agents`: status MCP, política, aprovações pendentes, abas
//! Conexões e Auditoria com inspetor de evento e exportação redigida.

use crate::app::{AgentsTab, AppModel, MenuKind, Route};
use crate::backend::backend::ResourceKind;
use crate::backend::view_models::SettingsCategory;
use crate::backend::BackendCommand;
use crate::components::banner::{banner, BannerKind};
use crate::components::button::{button, ButtonSize, ButtonVariant};
use crate::components::empty_state::{empty_state, empty_state_compact};
use crate::components::key_value::key_value_row;
use crate::components::segmented::{segment, segmented_bar};
use crate::components::skeleton::skeleton_table;
use crate::components::tabs::{tab, tab_bar};
use crate::filter::{filter_audit, AuditFilter};
use crate::format::{format_relative_age, truncate_end};
use crate::patterns::agents_overview::{
    full_access_banner, pending_approval_banner, policy_chip, server_status_badge,
};
use crate::patterns::audit_log::{audit_event_detail, audit_header, audit_row};
use crate::patterns::connections_table::{connection_row, connections_empty, connections_header};
use crate::patterns::listener_cb;
use crate::patterns::page_header::page_header;
use crate::patterns::toolbar::{spacer, toolbar};
use crate::theme::tokens::{self, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, Window};
use rust_i18n::t;

impl AppModel {
    pub fn render_agents(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let wide = window.viewport_size().width.as_f32() >= tokens::size::COMPACT_BREAKPOINT;
        let connections_count = self.connections.len();
        let configure = button(
            theme,
            "agents-configure",
            t!("Configurar").to_string(),
            ButtonVariant::Ghost,
            ButtonSize::Md,
            false,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.settings_category = SettingsCategory::Agents;
            this.navigate(Route::Settings, cx);
        }));
        let header = page_header(
            theme,
            t!("Agentes").to_string(),
            t!(
                "MCP local sobre a CLI do PodStack · auditoria retida por %{days} dias",
                days = self.policy.retention_days
            )
            .to_string(),
            vec![
                server_status_badge(theme, &self.policy, connections_count).into_any_element(),
                policy_chip(theme, &self.policy).into_any_element(),
                configure.into_any_element(),
            ],
        );

        let mut col = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .bg(p.bg_canvas)
            .overflow_hidden();

        if self.policy.is_full_access() {
            let cb = listener_cb(cx, |this, _, _, cx| {
                this.settings_category = SettingsCategory::Agents;
                this.navigate(Route::Settings, cx);
            });
            let banner_el: AnyElement = if self.policy.trust_destructive {
                full_access_banner(theme, cb).into_any_element()
            } else {
                banner(
                    theme,
                    BannerKind::Warning,
                    t!("Agentes em acesso total").to_string(),
                    t!("Mutações não pedem aprovação; ações destrutivas ainda exigem confirmação porque “confiar em destrutivas” está desligado.")
                        .to_string(),
                )
                .child(
                    button(
                        theme,
                        "banner-change-policy-partial",
                        t!("Mudar política").to_string(),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings_category = SettingsCategory::Agents;
                        this.navigate(Route::Settings, cx);
                    })),
                )
                .into_any_element()
            };
            col = col.child(
                div()
                    .px(px(tokens::space::XXL))
                    .pt(px(tokens::space::LG))
                    .child(banner_el),
            );
        }
        if !self.approvals.is_empty() {
            let first_id = self
                .approvals
                .first()
                .map(|a| a.id.clone())
                .unwrap_or_default();
            let on_review = listener_cb(cx, {
                let first_id = first_id.clone();
                move |this, _, _, cx| this.open_approval_dialog(first_id.clone(), cx)
            });
            let on_deny = listener_cb(cx, {
                let first_id = first_id.clone();
                move |this, _, _, cx| {
                    this.decide_approval(
                        first_id.clone(),
                        podstack_core::policy::ApprovalDecision::Deny,
                        cx,
                    );
                }
            });
            let on_deny_all = listener_cb(cx, |this, _, _, cx| this.deny_all_approvals(cx));
            col = col.child(
                div()
                    .px(px(tokens::space::XXL))
                    .pt(px(tokens::space::LG))
                    .child(pending_approval_banner(
                        theme,
                        &self.approvals,
                        self.now,
                        on_review,
                        on_deny,
                        on_deny_all,
                    )),
            );
        }

        let tabs = tab_bar(theme)
            .child(
                tab(
                    theme,
                    "agents-tab-connections",
                    t!("Conexões").to_string(),
                    Some(connections_count),
                    self.agents_tab == AgentsTab::Connections,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.agents_tab = AgentsTab::Connections;
                    this.request(BackendCommand::ConnectionsLoad);
                    cx.notify();
                })),
            )
            .child(
                tab(
                    theme,
                    "agents-tab-audit",
                    t!("Auditoria").to_string(),
                    Some(self.audit.len()),
                    self.agents_tab == AgentsTab::Audit,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.agents_tab = AgentsTab::Audit;
                    this.request(BackendCommand::AuditQuery {
                        since: None,
                        actor: this.audit_client.clone(),
                        result: None,
                    });
                    cx.notify();
                })),
            );
        col = col.child(
            div()
                .px(px(tokens::space::XXL))
                .pt(px(tokens::space::MD))
                .child(tabs),
        );

        let content: AnyElement = match self.agents_tab {
            AgentsTab::Connections => self.render_agents_connections(theme, wide, cx),
            AgentsTab::Audit => self.render_agents_audit(theme, wide, cx),
        };
        col = col.child(content);
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(col)
            .into_any_element()
    }

    fn render_agents_connections(
        &mut self,
        theme: &Theme,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let bar = toolbar(theme)
            .child(
                div()
                    .text_color(p.text_secondary)
                    .font_family(UI_FONT)
                    .child(t!("Sessões de agentes conectadas ao socket local.").to_string()),
            )
            .child(spacer())
            .child(
                button(
                    theme,
                    "connections-refresh",
                    t!("Atualizar").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.inflight.remove(&ResourceKind::Connections);
                    this.request(BackendCommand::ConnectionsLoad);
                    cx.notify();
                })),
            )
            .child(
                button(
                    theme,
                    "connections-revoke-all",
                    t!("Revogar todas").to_string(),
                    ButtonVariant::DangerGhost,
                    ButtonSize::Sm,
                    self.connections.is_empty(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.connections.is_empty() {
                        this.open_confirm(crate::app::ConfirmAction::RevokeAllConnections, cx);
                    }
                })),
            );

        let mut table = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .bg(p.bg_surface);
        table = table.child(connections_header(theme));
        if self.connections.is_empty() {
            table = table.child(connections_empty(theme));
        } else {
            let mut rows = div()
                .id("connections-list")
                .role(gpui::Role::ListBox)
                .aria_label(t!("Conexões ativas").to_string())
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll();
            let now = self.now;
            for conn in self.connections.clone() {
                let selected = self.selected_connection.as_deref() == Some(conn.id.as_str());
                let select_id = conn.id.clone();
                let revoke_id = conn.id.clone();
                let on_select = listener_cb(cx, move |this, _, _, cx| {
                    this.selected_connection = Some(select_id.clone());
                    cx.notify();
                });
                let on_revoke = listener_cb(cx, move |this, _, _, cx| {
                    this.revoke_connection(revoke_id.clone(), cx);
                });
                rows = rows.child(connection_row(
                    theme, &conn, selected, now, on_select, on_revoke,
                ));
            }
            table = table.child(rows);
        }

        let mut content = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .overflow_hidden()
            .child(table);
        if wide {
            let selected = self
                .selected_connection
                .as_ref()
                .and_then(|id| self.connections.iter().find(|c| &c.id == id).cloned());
            if let Some(conn) = selected {
                let mut panel = crate::patterns::inspector::inspector_panel(
                    theme,
                    tokens::size::INSPECTOR,
                    false,
                );
                if self.active_panel == crate::app::PanelFocus::Inspector {
                    panel = panel.border_l_2().border_color(p.focus_ring);
                }
                let revoke_id = conn.id.clone();
                let mut body = crate::patterns::inspector::inspector_body(theme);
                body = body
                    .child(
                        div()
                            .text_color(p.text_primary)
                            .text_size(px(tokens::TITLE_CARD.size))
                            .font_weight(tokens::TITLE_CARD.weight)
                            .font_family(UI_FONT)
                            .child(conn.client.clone()),
                    )
                    .child(key_value_row(theme, &t!("Sessão"), &conn.session, true))
                    .child(key_value_row(
                        theme,
                        &t!("Escopo"),
                        &crate::i18n::connection_scope_label(conn.scope),
                        false,
                    ))
                    .child(key_value_row(
                        theme,
                        &t!("Desde"),
                        &format_relative_age(conn.since, self.now, crate::i18n::is_pt_br()),
                        false,
                    ))
                    .child(key_value_row(
                        theme,
                        &t!("Última ação"),
                        &truncate_end(&conn.last_action, 42),
                        true,
                    ))
                    .child(key_value_row(
                        theme,
                        &t!("Chamadas permitidas"),
                        &conn.calls_allowed.to_string(),
                        true,
                    ))
                    .child(key_value_row(
                        theme,
                        &t!("Chamadas negadas"),
                        &conn.calls_denied.to_string(),
                        true,
                    ))
                    .when_some(conn.pid, |el, pid| {
                        el.child(key_value_row(theme, &t!("PID"), &pid.to_string(), true))
                    })
                    .child(
                        button(
                            theme,
                            "connection-inspector-revoke",
                            t!("Revogar").to_string(),
                            ButtonVariant::DangerGhost,
                            ButtonSize::Sm,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.revoke_connection(revoke_id.clone(), cx);
                        })),
                    );
                panel = panel.child(body);
                content = content.child(panel);
            }
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .child(bar)
            .child(content)
            .into_any_element()
    }

    fn render_agents_audit(
        &mut self,
        theme: &Theme,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let focus = self.search_focus.clone();
        let placeholder = t!("Buscar na auditoria…").to_string();
        let on_clear = listener_cb(cx, |this, _, _, cx| {
            this.search_query.clear();
            this.on_search_changed(cx);
        });
        let on_focus: std::rc::Rc<dyn Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App)> = {
            let focus = focus.clone();
            std::rc::Rc::new(
                move |_ev: &gpui::MouseDownEvent, window: &mut Window, cx: &mut gpui::App| {
                    window.focus(&focus, cx);
                },
            )
        };
        let search = crate::components::search_field::search_field(
            theme,
            "audit-search",
            &self.search_query,
            &placeholder,
            &focus,
            Some(on_clear),
            Some(on_focus),
        )
        .on_key_down(cx.listener(|this, ev, window, cx| this.on_search_key(ev, window, cx)));
        let filtered = filter_audit(
            &self.audit,
            &self.search_query,
            self.audit_filter,
            self.audit_client.as_deref(),
        );
        let bar = toolbar(theme)
            .child(search)
            .child(
                segmented_bar(theme)
                    .child(
                        segment(
                            theme,
                            "audit-all",
                            t!("Todas").to_string(),
                            Some(self.audit.len()),
                            self.audit_filter == AuditFilter::All,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.audit_filter = AuditFilter::All;
                            cx.notify();
                        })),
                    )
                    .child(
                        segment(
                            theme,
                            "audit-allowed",
                            t!("Permitidas").to_string(),
                            Some(self.audit.iter().filter(|e| e.result.is_allowed()).count()),
                            self.audit_filter == AuditFilter::Allowed,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.audit_filter = AuditFilter::Allowed;
                            cx.notify();
                        })),
                    )
                    .child(
                        segment(
                            theme,
                            "audit-denied",
                            t!("Negadas").to_string(),
                            Some(self.audit.iter().filter(|e| e.result.is_denied()).count()),
                            self.audit_filter == AuditFilter::Denied,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.audit_filter = AuditFilter::Denied;
                            cx.notify();
                        })),
                    )
                    .child(
                        segment(
                            theme,
                            "audit-errors",
                            t!("Erros").to_string(),
                            Some(self.audit.iter().filter(|e| e.result.is_error()).count()),
                            self.audit_filter == AuditFilter::Errors,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.audit_filter = AuditFilter::Errors;
                            cx.notify();
                        })),
                    ),
            )
            .child(
                button(
                    theme,
                    "audit-client-filter",
                    match &self.audit_client {
                        Some(client) => format!("{}: {client}", t!("Agente")),
                        None => format!("{}: {}", t!("Agente"), t!("Todos")),
                    },
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_toolbar_menu(MenuKind::AuditClient, cx);
                })),
            )
            .child(
                button(
                    theme,
                    "audit-export",
                    t!("Exportar").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| this.export_audit_clipboard(cx))),
            )
            .child(
                button(
                    theme,
                    "audit-follow",
                    if self.audit_follow {
                        t!("Seguir").to_string()
                    } else {
                        t!("Pausado").to_string()
                    },
                    if self.audit_follow {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Ghost
                    },
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.audit_follow = !this.audit_follow;
                    cx.notify();
                })),
            );

        let mut table = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .bg(p.bg_surface);
        table = table.child(audit_header(theme));
        if self.audit.is_empty() && !self.audit_loaded {
            table = table.child(skeleton_table(
                theme,
                "audit-skeleton",
                &[70.0, 130.0, 200.0, 120.0, 100.0],
            ));
        } else if self.audit.is_empty() {
            table = table.child(empty_state(
                theme,
                t!("Nenhuma ação de agente registrada").to_string(),
                t!("Chamadas de agentes via MCP/CLI aparecem aqui com args redigidos.").to_string(),
            ));
        } else if filtered.is_empty() {
            table = table.child(
                empty_state_compact(
                    theme,
                    t!("Nenhuma ação corresponde aos filtros").to_string(),
                    t!("Limpe a busca ou ajuste o filtro de resultado/agente.").to_string(),
                )
                .child(
                    button(
                        theme,
                        "audit-clear-filters",
                        t!("Limpar filtros").to_string(),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.search_query.clear();
                        this.audit_filter = AuditFilter::All;
                        this.audit_client = None;
                        cx.notify();
                    })),
                ),
            );
        } else {
            let mut rows = div()
                .id("audit-list")
                .role(gpui::Role::ListBox)
                .aria_label(t!("Auditoria de agentes").to_string())
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll();
            let now = self.now;
            for event in filtered.iter().take(500) {
                let selected = self.selected_audit.as_deref() == Some(event.id.as_str());
                let select_id = event.id.clone();
                let on_select = listener_cb(cx, move |this, _, _, cx| {
                    this.selected_audit = Some(select_id.clone());
                    cx.notify();
                });
                rows = rows.child(audit_row(theme, event, selected, now, on_select));
            }
            table = table.child(rows);
        }

        let mut content = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .overflow_hidden()
            .child(table);
        if wide {
            let selected = self
                .selected_audit
                .as_ref()
                .and_then(|id| self.audit.iter().find(|e| &e.id == id).cloned());
            if let Some(event) = selected {
                let mut panel = crate::patterns::inspector::inspector_panel(
                    theme,
                    tokens::size::INSPECTOR,
                    false,
                );
                if self.active_panel == crate::app::PanelFocus::Inspector {
                    panel = panel.border_l_2().border_color(p.focus_ring);
                }
                let event_copy = event.clone();
                let resource = event.resource.clone();
                let mut body = crate::patterns::inspector::inspector_body(theme);
                body = body
                    .child(audit_event_detail(theme, &event, self.now))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(tokens::space::MD))
                            .child(
                                button(
                                    theme,
                                    "audit-copy-event",
                                    t!("Copiar evento").to_string(),
                                    ButtonVariant::Secondary,
                                    ButtonSize::Sm,
                                    false,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        let payload =
                                            crate::app::audit_event_export_json(&event_copy);
                                        this.copy_to_clipboard(
                                            "audit-event".to_string(),
                                            payload.to_string(),
                                            cx,
                                        );
                                    },
                                )),
                            )
                            .when(!resource.is_empty() && resource != "—", |el| {
                                let resource = resource.clone();
                                el.child(
                                    button(
                                        theme,
                                        "audit-open-resource",
                                        t!("Abrir recurso").to_string(),
                                        ButtonVariant::Ghost,
                                        ButtonSize::Sm,
                                        false,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if let Some(c) = this
                                                .containers
                                                .iter()
                                                .find(|c| c.name == resource)
                                                .cloned()
                                            {
                                                let index = this
                                                    .visible_container_ids()
                                                    .iter()
                                                    .position(|id| id == &c.id)
                                                    .unwrap_or(0);
                                                this.navigate(Route::Containers, cx);
                                                this.select_container(
                                                    &c.id, index, false, false, cx,
                                                );
                                            } else if let Some(m) = this
                                                .machines
                                                .iter()
                                                .find(|m| m.name == resource)
                                                .cloned()
                                            {
                                                this.navigate(
                                                    Route::MachineDetail(
                                                        m.effective_id().to_string(),
                                                    ),
                                                    cx,
                                                );
                                            } else {
                                                this.push_toast(
                                                    crate::components::toast::ToastKind::Info,
                                                    t!("Recurso não está mais presente")
                                                        .to_string(),
                                                    Some(resource.clone()),
                                                    None,
                                                );
                                                cx.notify();
                                            }
                                        },
                                    )),
                                )
                            }),
                    );
                panel = panel.child(body);
                content = content.child(panel);
            }
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .child(bar)
            .child(content)
            .into_any_element()
    }
}
