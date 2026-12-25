// SPDX-License-Identifier: GPL-3.0-or-later
//! Telas de domínio (`home`, `containers`, `images`, `volumes`, `networks`,
//! `machines`, `machine_detail`, `settings`, `settings_agents`, `agents`,
//! `first_run`) e composição do root com overlays.

pub mod agents;
pub mod containers;
pub mod dialogs;
pub mod first_run;
pub mod home;
pub mod images;
pub mod machine_detail;
pub mod machines;
pub mod networks;
pub mod settings;
pub mod settings_agents;
pub mod volumes;

use crate::app::{engine_summary, AppModel, DaemonStatus, PanelFocus, Route};
use crate::components::banner::{banner, BannerKind};
use crate::components::button::{button, ButtonSize, ButtonVariant};
use crate::components::toast::toast_card;
use crate::icons::{icon_action_button, Icon};
use crate::patterns::announcer::render_announcer;
use crate::patterns::app_shell::{content_area, main_column, shell_root, status_bar};
use crate::theme::tokens::{self, radius, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, Window};
use rust_i18n::t;

/// Callback de foco de campo de busca compartilhado pelas telas.
pub type SearchFocusHandler =
    std::rc::Rc<dyn Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App)>;

/// Corpo conciso do banner offline: sem repetir a mensagem longa do socket
/// entre parênteses; quando há snapshot, informa a hora dos dados mostrados.
pub fn offline_banner_body(last_time: Option<&str>) -> String {
    match last_time {
        Some(time) => t!(
            "Mostrando dados de %{time}. Verifique o serviço local e tente novamente.",
            time = time
        )
        .to_string(),
        None => t!("Verifique o serviço local e tente novamente.").to_string(),
    }
}

pub fn render_root(
    model: &mut AppModel,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let width = window.viewport_size().width.as_f32();
    let compact = width < tokens::size::COMPACT_BREAKPOINT;
    let rail = model.sidebar_collapsed || (compact && !model.compact_expanded);
    let root_focus = model.root_focus.clone();

    let mut root = shell_root(theme)
        .id("root")
        .key_context("Root")
        .track_focus(&root_focus)
        .on_key_down(cx.listener(|this, event, window, cx| {
            this.on_root_key_down(event, window, cx);
        }));

    let sidebar = model.render_sidebar(theme, rail, window, cx);
    let active_panel = model.active_panel;
    let sidebar_el = div()
        .flex()
        .h_full()
        .flex_none()
        .when(active_panel == PanelFocus::Sidebar, |el| {
            el.border_r_2().border_color(theme.palette.focus_ring)
        })
        .child(sidebar);
    root = root.child(sidebar_el);

    let mut main = main_column();
    main = main.child(model.render_top_banners(theme, cx));

    let content: AnyElement = if model.daemon.is_offline() && model.route.requires_daemon() {
        model.render_offline_route(theme, cx)
    } else {
        match model.route.clone() {
            Route::Home => model.render_home(theme, window, cx),
            Route::Containers => model.render_containers(theme, window, cx),
            Route::Images => model.render_images(theme, window, cx),
            Route::Volumes => model.render_volumes(theme, window, cx),
            Route::Networks => model.render_networks(theme, window, cx),
            Route::Machines => model.render_machines(theme, window, cx),
            Route::MachineDetail(id) => model.render_machine_detail(theme, &id, window, cx),
            Route::Agents => model.render_agents(theme, window, cx),
            Route::Settings => model.render_settings(theme, window, cx),
        }
    };
    let content_wrapped = div()
        .flex()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .when(active_panel == PanelFocus::List, |el| {
            el.border_t_2().border_color(theme.palette.focus_ring)
        })
        .child(content);
    main = main.child(content_area().child(content_wrapped));
    let status = model.render_status_bar(theme, cx);
    main = main.child(
        div()
            .when(active_panel == PanelFocus::StatusBar, |el| {
                el.border_t_2().border_color(theme.palette.focus_ring)
            })
            .child(status),
    );
    root = root.child(main);

    root = root.child(render_announcer(theme, &model.announcer_message));

    if model.show_first_run {
        root = root.child(model.render_first_run(theme, cx));
    }
    if model.show_shortcuts {
        root = root.child(model.render_shortcuts(theme, cx));
    }
    if model.dialog.is_some() {
        root = root.child(model.render_dialog_overlay(theme, window, cx));
    }
    if model.confirm.is_some() {
        root = root.child(model.render_confirm_dialog(theme, window, cx));
    }
    if model.palette_open {
        root = root.child(model.render_command_palette(theme, window, cx));
    }
    if model.approval_dialog_open() {
        root = root.child(model.render_approval_dialog(theme, window, cx));
    }
    if !model.approvals.is_empty() {
        let has_cards = model
            .approvals
            .iter()
            .any(|a| model.approval_dialog_id.as_deref() != Some(a.id.as_str()));
        if has_cards {
            root = root.child(
                div()
                    .absolute()
                    .right(px(tokens::space::XL))
                    .bottom(px(40.0))
                    .child(model.render_approval_cards(theme, window, cx)),
            );
        }
    }
    if model.open_menu.is_some() {
        root = root.child(model.render_open_menu(theme, cx));
    }
    root = root.child(model.render_toasts(theme, cx));

    root.into_any_element()
}

impl AppModel {
    /// Tela offline segura para rotas de recurso: sem busca, filtros, contadores
    /// ou qualquer ação de escrita; apenas leitura do estado e Retry/Copiar.
    pub fn render_offline_route(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = theme.palette;
        let path = podstack_core::paths::Paths::from_env()
            .control_socket
            .display()
            .to_string();
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(tokens::space::LG))
            .flex_1()
            .size_full()
            .p(px(tokens::space::XXXL))
            .child(
                div()
                    .text_color(p.text_primary)
                    .text_size(px(tokens::TITLE_SECTION.size))
                    .font_weight(tokens::TITLE_SECTION.weight)
                    .font_family(UI_FONT)
                    .child(t!("Recursos indisponíveis").to_string()),
            )
            .child(
                div()
                    .max_w(px(size::EMPTY_MAX))
                    .text_center()
                    .text_color(p.text_secondary)
                    .text_size(px(tokens::BODY.size))
                    .font_family(UI_FONT)
                    .child(
                        t!("O daemon está offline. Reconecte para listar e alterar recursos.")
                            .to_string(),
                    ),
            )
            .child(
                div()
                    .max_w(px(size::EMPTY_MAX))
                    .text_center()
                    .text_color(p.text_muted)
                    .text_size(px(tokens::MONO_SM.size))
                    .font_family(tokens::MONO_FONT)
                    .truncate()
                    .child(path),
            )
            .child(
                button(
                    theme,
                    "offline-route-retry",
                    t!("Tentar novamente").to_string(),
                    ButtonVariant::Primary,
                    ButtonSize::Md,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.daemon = DaemonStatus::Unknown;
                    this.poll_failures = 0;
                    this.poll_countdown = 2;
                    this.refresh_initial();
                    cx.notify();
                })),
            )
            .into_any_element()
    }

    fn render_top_banners(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mut items: Vec<AnyElement> = Vec::new();
        if let DaemonStatus::Offline { .. } = self.daemon.clone() {
            let when = self
                .last_success
                .map(|ts| ts.with_timezone(&chrono::Local).format("%H:%M").to_string());
            let mut row = banner(
                theme,
                BannerKind::Warning,
                t!("Daemon indisponível").to_string(),
                offline_banner_body(when.as_deref()),
            );
            row = row.child(
                button(
                    theme,
                    "banner-retry",
                    t!("Tentar novamente").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.daemon = DaemonStatus::Unknown;
                    this.poll_failures = 0;
                    this.poll_countdown = 2;
                    this.refresh_initial();
                    cx.notify();
                })),
            );
            items.push(row.into_any_element());
        }
        if let Some(error) = self
            .last_error
            .clone()
            .filter(|e| !(self.daemon.is_offline() && e.is_offline()))
        {
            let body = format!(
                "{}{}",
                crate::i18n::safe_message(&error.message),
                error
                    .remediation
                    .as_ref()
                    .map(|r| format!(" · {}", crate::i18n::safe_message(r)))
                    .unwrap_or_default(),
            );
            let row = banner(
                theme,
                if error.is_offline() {
                    BannerKind::Warning
                } else {
                    BannerKind::Danger
                },
                crate::i18n::error_title_for(&error),
                body,
            )
            .child(
                button(
                    theme,
                    "banner-error-retry",
                    t!("Tentar novamente").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.last_error = None;
                    this.refresh_current(cx);
                })),
            )
            .child(
                icon_action_button(
                    theme,
                    "banner-error-close",
                    Icon::X,
                    t!("Fechar").to_string(),
                    28.0,
                    ButtonVariant::Ghost,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.last_error = None;
                    cx.notify();
                })),
            );
            items.push(row.into_any_element());
        }
        if !self.notices.is_empty() {
            let methods: Vec<String> = self.notices.iter().map(|n| n.method.clone()).collect();
            let body = t!(
                "Alguns recursos ainda não são suportados pelo daemon; a tela aparece vazia até o backend real chegar. Métodos: %{methods}",
                methods = methods.join(", ")
            );
            let row = banner(
                theme,
                BannerKind::Info,
                t!("Recursos parciais neste daemon").to_string(),
                body.to_string(),
            )
            .child(
                button(
                    theme,
                    "banner-notice-close",
                    t!("Dispensar").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.notices.clear();
                    cx.notify();
                })),
            );
            items.push(row.into_any_element());
        }
        if self.settings_fallback && self.route == Route::Settings {
            items.push(
                banner(
                    theme,
                    BannerKind::Info,
                    t!("Configurações locais").to_string(),
                    t!(
                        "O daemon não expõe settings.*; usando o schema e os defaults locais. Alterações podem não persistir."
                    )
                    .to_string(),
                )
                .into_any_element(),
            );
        }
        if items.is_empty() {
            return div().into_any_element();
        }
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(tokens::space::MD))
            .p(px(tokens::space::LG))
            .w_full();
        for item in items {
            col = col.child(item);
        }
        col.into_any_element()
    }

    fn render_status_bar(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = theme.palette;
        let (main, suffix) = engine_summary(&self.daemon);
        let dot = if self.daemon.is_offline() {
            p.danger_fg
        } else if self.daemon.is_online() {
            p.running
        } else {
            p.warning_fg
        };
        let running = self
            .containers
            .iter()
            .filter(|c| c.state.is_active())
            .count();
        let machines_running = self
            .machines
            .iter()
            .filter(|m| m.state.is_running())
            .count();
        let counts = t!(
            "%{running}/%{total} containers · %{images} imagens · %{machines} máquinas (%{mrunning} rodando)",
            running = running,
            total = self.containers.len(),
            images = self.images.len(),
            machines = self.machines.len(),
            mrunning = machines_running
        );
        let pending = self.approvals.len();
        let offline = self.daemon.is_offline();
        let mcp_active = !offline && self.policy.server_running;
        let connections = self.connections.len();
        let full_access = !offline && self.policy.is_full_access();
        let trusted_without_destructive = !offline
            && self.policy.mode == podstack_core::PolicyMode::Trusted
            && !self.policy.trust_destructive;

        let mut bar = status_bar(theme)
            .id("status-bar")
            .role(gpui::Role::Status)
            .aria_label(t!("Barra de status").to_string());
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens::space::SM))
                .child(div().size(px(8.0)).rounded_full().bg(dot))
                .child(
                    div()
                        .font_family(tokens::MONO_FONT)
                        .child(format!("{main}{suffix}")),
                ),
        );
        let mut right = div().flex().items_center().gap(px(tokens::space::LG));
        if !offline {
            right = right.child(div().font_family(tokens::MONO_FONT).child(counts));
        }
        if pending > 0 {
            right = right.child(
                div()
                    .id("status-pending")
                    .role(gpui::Role::Button)
                    .aria_label(t!("Aprovações pendentes").to_string())
                    .flex()
                    .items_center()
                    .h(px(20.0))
                    .px(px(tokens::space::SM))
                    .rounded(px(radius::SM))
                    .bg(p.warning_soft)
                    .text_color(p.warning_text)
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.warning_soft))
                    .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Agents, cx)))
                    .child(if pending == 1 {
                        t!("1 aprovação pendente").to_string()
                    } else {
                        t!("%{count} aprovações pendentes", count = pending).to_string()
                    }),
            );
        }
        if mcp_active {
            right = right.child(
                div()
                    .id("status-mcp")
                    .role(gpui::Role::Button)
                    .aria_label(t!("Servidor MCP").to_string())
                    .cursor_pointer()
                    .text_color(p.info_text)
                    .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Agents, cx)))
                    .child(t!("MCP ativo · %{count} conexões", count = connections).to_string()),
            );
        }
        if full_access {
            right = right.child(
                div()
                    .id("status-full-access")
                    .role(gpui::Role::Button)
                    .aria_label(if self.policy.trust_destructive {
                        t!("Agentes em acesso total").to_string()
                    } else {
                        t!("Agentes: confirmar destrutivas").to_string()
                    })
                    .cursor_pointer()
                    .px(px(tokens::space::SM))
                    .rounded(px(radius::SM))
                    .bg(p.warning_soft)
                    .text_color(p.warning_text)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate(Route::Settings, cx);
                        this.settings_category =
                            crate::backend::view_models::SettingsCategory::Agents;
                        cx.notify();
                    }))
                    .child(if self.policy.trust_destructive {
                        t!("Agentes: acesso total").to_string()
                    } else {
                        t!("Agentes: confirmar destrutivas").to_string()
                    }),
            );
        } else if trusted_without_destructive {
            right = right.child(
                div()
                    .id("status-full-access-partial")
                    .role(gpui::Role::Button)
                    .aria_label(t!("Agentes: confirmar destrutivas").to_string())
                    .cursor_pointer()
                    .px(px(tokens::space::SM))
                    .rounded(px(radius::SM))
                    .bg(p.warning_soft)
                    .text_color(p.warning_text)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate(Route::Settings, cx);
                        this.settings_category =
                            crate::backend::view_models::SettingsCategory::Agents;
                        cx.notify();
                    }))
                    .child(t!("Agentes: confirmar destrutivas").to_string()),
            );
        }
        right = right.child(
            div()
                .font_family(tokens::MONO_FONT)
                .child(concat!("v", env!("CARGO_PKG_VERSION"))),
        );
        bar = bar.child(right);
        bar.into_any_element()
    }

    fn render_toasts(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.toasts.is_empty() {
            return div().into_any_element();
        }
        let p = theme.palette;
        let mut col = div()
            .absolute()
            .right(px(tokens::space::XL))
            .bottom(px(36.0))
            .flex()
            .flex_col()
            .gap(px(tokens::space::MD));
        let toasts = self.toasts.clone();
        for toast in toasts {
            let id = toast.id;
            let mut card = toast_card(theme, toast.kind).child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(tokens::space::XS))
                    .flex_1()
                    .min_w(px(0.0))
                    .child(
                        div()
                            .text_color(p.text_primary)
                            .text_size(px(tokens::BODY_MEDIUM.size))
                            .font_weight(tokens::BODY_MEDIUM.weight)
                            .font_family(UI_FONT)
                            .child(toast.title.clone()),
                    )
                    .when_some(toast.body.clone(), |el, body| {
                        el.child(
                            div()
                                .text_color(p.text_secondary)
                                .text_size(px(tokens::SMALL.size))
                                .font_family(UI_FONT)
                                .child(body),
                        )
                    }),
            );
            if let Some(action) = toast.action {
                let label = match action {
                    crate::app::ToastAction::OpenAgents => t!("Ver Agentes").to_string(),
                    crate::app::ToastAction::OpenAudit => t!("Ver auditoria").to_string(),
                };
                card = card.child(
                    button(
                        theme,
                        ("toast-action", id as usize),
                        label,
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        match action {
                            crate::app::ToastAction::OpenAgents => this.navigate(Route::Agents, cx),
                            crate::app::ToastAction::OpenAudit => {
                                this.navigate(Route::Agents, cx);
                                this.agents_tab = crate::app::AgentsTab::Audit;
                                this.request(crate::backend::BackendCommand::AuditQuery {
                                    since: None,
                                    actor: None,
                                    result: None,
                                });
                                cx.notify();
                            }
                        }
                        this.dismiss_toast(id, cx);
                    })),
                );
            }
            card = card.child(
                div()
                    .id(("toast-close", id as usize))
                    .role(gpui::Role::Button)
                    .aria_label(t!("Fechar").to_string())
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(size::TARGET_MIN))
                    .rounded(px(radius::XS))
                    .text_color(p.text_muted)
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.bg_hover))
                    .on_click(cx.listener(move |this, _, _, cx| this.dismiss_toast(id, cx)))
                    .child(crate::icons::icon(
                        crate::icons::Icon::X,
                        12.0,
                        p.text_muted,
                    )),
            );
            col = col.child(card);
        }
        col.into_any_element()
    }

    fn render_open_menu(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(menu) = self.open_menu.clone() else {
            return div().into_any_element();
        };
        self.render_menu_overlay(theme, &menu, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_banner_body_is_concise_and_single_copy() {
        let _guard = crate::i18n::locale_guard();
        crate::i18n::set_locale("pt-BR");
        let plain = offline_banner_body(None);
        assert_eq!(plain, "Verifique o serviço local e tente novamente.");
        assert!(!plain.contains("Não foi possível falar"));
        let with_time = offline_banner_body(Some("12:34"));
        assert!(with_time.contains("12:34"));
        assert!(with_time.contains("Verifique o serviço local"));
        assert!(with_time.matches("Verifique o serviço local").count() == 1);
    }
}
