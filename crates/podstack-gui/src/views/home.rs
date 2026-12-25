// SPDX-License-Identifier: GPL-3.0-or-later
//! Início operacional enxuto (D14): status, contadores, VMs rodando, ações
//! rápidas e eventos recentes; tela cheia de daemon offline na abertura.

use crate::app::{AppModel, DaemonStatus, DialogState, MachineForm, Route};
use crate::backend::view_models::MachineVm;
use crate::components::button::{button, ButtonSize, ButtonVariant};
use crate::format::format_relative_age;
use crate::patterns::page_header::page_header;
use crate::theme::tokens::{self, radius, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, Window};
use rust_i18n::t;

impl AppModel {
    pub fn render_home(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let _ = window;
        let offline = self.daemon.is_offline();
        let header_actions = if offline {
            Vec::new()
        } else {
            vec![button(
                theme,
                "home-new-container",
                t!("+ Novo container").to_string(),
                ButtonVariant::Primary,
                ButtonSize::Md,
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_dialog(DialogState::NewContainer(Default::default()), cx);
            }))
            .into_any_element()]
        };
        let header = page_header(
            theme,
            t!("Início").to_string(),
            if offline {
                t!("Daemon indisponível — ações de escrita desabilitadas").to_string()
            } else {
                t!("Estado do engine, contadores e ações rápidas").to_string()
            },
            header_actions,
        );

        let offline_empty = offline;

        let body: AnyElement = if offline_empty {
            self.render_offline_full(theme, cx)
        } else if !self.containers_loaded && self.daemon == DaemonStatus::Unknown {
            div()
                .flex()
                .flex_col()
                .gap(px(tokens::space::LG))
                .p(px(tokens::space::XXXL))
                .child(crate::components::skeleton::skeleton_table(
                    theme,
                    "home-skeleton",
                    &[180.0, 90.0, 70.0],
                ))
                .into_any_element()
        } else {
            self.render_home_operational(theme, cx)
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .size_full()
                    .overflow_hidden()
                    .child(body),
            )
            .into_any_element()
    }

    fn render_home_operational(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = theme.palette;
        let running = self
            .containers
            .iter()
            .filter(|c| c.state.is_active())
            .count();
        let machines_running: Vec<MachineVm> = self
            .machines
            .iter()
            .filter(|m| m.state.is_running())
            .cloned()
            .collect();
        let mut col = div()
            .id("home-content")
            .flex()
            .flex_col()
            .gap(px(tokens::space::XXXL))
            .p(px(tokens::space::XXXL))
            .max_w(px(size::HOME_MAX))
            .w_full()
            .overflow_y_scroll()
            .flex_1()
            .min_h(px(0.0));

        // Contadores
        let counters = [
            (
                t!("Containers").to_string(),
                format!("{running}/{}", self.containers.len()),
                t!("em execução").to_string(),
            ),
            (
                t!("Imagens").to_string(),
                self.images.len().to_string(),
                t!("locais").to_string(),
            ),
            (
                t!("Volumes").to_string(),
                self.volumes.len().to_string(),
                t!("volumes").to_string(),
            ),
            (
                t!("Redes").to_string(),
                self.networks.len().to_string(),
                t!("redes").to_string(),
            ),
            (
                t!("Máquinas").to_string(),
                format!("{}/{}", machines_running.len(), self.machines.len()),
                t!("rodando").to_string(),
            ),
        ];
        let mut cards = div().flex().flex_wrap().gap(px(tokens::space::LG)).w_full();
        for (label, value, context) in counters {
            cards = cards.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(tokens::space::SM))
                    .min_w(px(150.0))
                    .flex_1()
                    .p(px(tokens::space::LG))
                    .rounded(px(radius::MD))
                    .border_1()
                    .border_color(p.border_subtle)
                    .bg(p.bg_surface)
                    .child(
                        div()
                            .text_color(p.text_muted)
                            .text_size(px(tokens::LABEL.size))
                            .font_weight(tokens::LABEL.weight)
                            .font_family(UI_FONT)
                            .child(label.to_uppercase()),
                    )
                    .child(
                        div()
                            .text_color(p.text_primary)
                            .text_size(px(tokens::STAT.size))
                            .font_weight(tokens::STAT.weight)
                            .font_family(tokens::MONO_FONT)
                            .child(value),
                    )
                    .child(
                        div()
                            .text_color(p.text_secondary)
                            .text_size(px(tokens::SMALL.size))
                            .font_family(UI_FONT)
                            .child(context),
                    ),
            );
        }
        col = col.child(cards);

        // Máquinas rodando
        let mut vms = div()
            .flex()
            .flex_col()
            .gap(px(tokens::space::MD))
            .w_full()
            .child(section_title(theme, t!("Máquinas em execução").to_string()));
        if machines_running.is_empty() {
            vms = vms.child(
                div()
                    .text_color(p.text_secondary)
                    .text_size(px(tokens::BODY.size))
                    .font_family(UI_FONT)
                    .child(t!("Nenhuma máquina rodando agora.").to_string()),
            );
        }
        for machine in machines_running {
            let id = machine.effective_id().to_string();
            vms = vms.child(
                div()
                    .id(gpui::SharedString::from(format!("home-vm-{}", id)))
                    .role(gpui::Role::Button)
                    .aria_label(machine.name.clone())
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
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.bg_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navigate(Route::MachineDetail(id.clone()), cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(tokens::space::MD))
                            .child(div().size(px(8.0)).rounded_full().bg(p.running))
                            .child(
                                div()
                                    .text_color(p.text_primary)
                                    .text_size(px(tokens::BODY_MEDIUM.size))
                                    .font_weight(tokens::BODY_MEDIUM.weight)
                                    .font_family(UI_FONT)
                                    .child(machine.name.clone()),
                            )
                            .child(
                                div()
                                    .text_color(p.text_secondary)
                                    .text_size(px(tokens::SMALL.size))
                                    .font_family(UI_FONT)
                                    .child(format!(
                                        "{} {} · {}",
                                        machine.distro,
                                        machine.distro_version,
                                        machine.ssh_target()
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .text_color(p.text_muted)
                            .text_size(px(tokens::MONO_SM.size))
                            .font_family(tokens::MONO_FONT)
                            .child(machine.resources_summary()),
                    ),
            );
        }
        col = col.child(vms);

        // Ações rápidas
        let mut quick = div()
            .flex()
            .flex_col()
            .gap(px(tokens::space::MD))
            .w_full()
            .child(section_title(theme, t!("Ações rápidas").to_string()));
        let mut row = div().flex().flex_wrap().gap(px(tokens::space::MD));
        row = row.child(
            button(
                theme,
                "home-quick-container",
                t!("Novo container").to_string(),
                ButtonVariant::Secondary,
                ButtonSize::Md,
                self.daemon.is_offline(),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_dialog(DialogState::NewContainer(Default::default()), cx);
            })),
        );
        row = row.child(
            button(
                theme,
                "home-quick-machine",
                t!("Nova máquina").to_string(),
                ButtonVariant::Secondary,
                ButtonSize::Md,
                self.daemon.is_offline(),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_dialog(DialogState::NewMachine(MachineForm::default()), cx);
            })),
        );
        row = row.child(
            button(
                theme,
                "home-quick-pull",
                t!("Puxar imagem").to_string(),
                ButtonVariant::Secondary,
                ButtonSize::Md,
                self.daemon.is_offline(),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_dialog(
                    DialogState::PullImage {
                        reference: String::new(),
                        error: None,
                        busy: false,
                    },
                    cx,
                );
            })),
        );
        row = row.child(
            button(
                theme,
                "home-quick-volume",
                t!("Criar volume").to_string(),
                ButtonVariant::Secondary,
                ButtonSize::Md,
                self.daemon.is_offline(),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_dialog(
                    DialogState::NewVolume {
                        name: String::new(),
                        driver: "local".to_string(),
                        error: None,
                    },
                    cx,
                );
            })),
        );
        row = row.child(
            button(
                theme,
                "home-quick-network",
                t!("Criar rede").to_string(),
                ButtonVariant::Secondary,
                ButtonSize::Md,
                self.daemon.is_offline(),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_dialog(
                    DialogState::NewNetwork {
                        name: String::new(),
                        driver: "bridge".to_string(),
                        subnet: String::new(),
                        gateway: String::new(),
                        error: None,
                        error_field: 0,
                    },
                    cx,
                );
            })),
        );
        quick = quick.child(row);
        col = col.child(quick);

        // Eventos recentes
        let mut events = div()
            .flex()
            .flex_col()
            .gap(px(tokens::space::SM))
            .w_full()
            .child(section_title(theme, t!("Eventos recentes").to_string()));
        if self.recent_events.is_empty() {
            events = events.child(
                div()
                    .text_color(p.text_secondary)
                    .text_size(px(tokens::BODY.size))
                    .font_family(UI_FONT)
                    .child(if !self.containers_loaded {
                        t!("Carregando eventos…").to_string()
                    } else {
                        t!("Nenhum evento recente.").to_string()
                    }),
            );
        }
        let recent: Vec<_> = self.recent_events.iter().rev().take(8).cloned().collect();
        for event in recent {
            let color = match event.kind {
                crate::app::RecentKind::Success => p.success_text,
                crate::app::RecentKind::Warning => p.warning_text,
                crate::app::RecentKind::Danger => p.danger_text,
                crate::app::RecentKind::Info => p.text_secondary,
            };
            let age = format_relative_age(Some(event.at), self.now, crate::i18n::is_pt_br());
            events = events.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::LG))
                    .py(px(tokens::space::XS))
                    .child(
                        div()
                            .flex_none()
                            .w(px(72.0))
                            .text_color(p.text_muted)
                            .text_size(px(tokens::MONO_SM.size))
                            .font_family(tokens::MONO_FONT)
                            .child(age),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_color(color)
                            .text_size(px(tokens::SMALL.size))
                            .font_family(UI_FONT)
                            .truncate()
                            .child(event.text),
                    ),
            );
        }
        col = col.child(events);

        col.into_any_element()
    }

    fn render_offline_full(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = theme.palette;
        let path = podstack_core::paths::Paths::from_env()
            .control_socket
            .display()
            .to_string();
        let message = match &self.daemon {
            DaemonStatus::Offline { message, .. } => crate::i18n::safe_message(message),
            _ => String::new(),
        };
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(tokens::space::LG))
            .flex_1()
            .p(px(tokens::space::XXXL))
            .child(
                div()
                    .text_color(p.text_muted)
                    .text_size(px(48.0))
                    .font_family(tokens::MONO_FONT)
                    .child("⚠"),
            )
            .child(
                div()
                    .text_color(p.text_primary)
                    .text_size(px(tokens::TITLE_SECTION.size))
                    .font_weight(tokens::TITLE_SECTION.weight)
                    .font_family(UI_FONT)
                    .child(t!("Não foi possível falar com o daemon").to_string()),
            )
            .child(
                div()
                    .max_w(px(size::EMPTY_MAX))
                    .text_center()
                    .text_color(p.text_secondary)
                    .text_size(px(tokens::BODY.size))
                    .font_family(UI_FONT)
                    .child(
                        t!(
                            "O socket %{path} não respondeu. O app continua aberto, mas não pode listar nem alterar recursos.",
                            path = path
                        )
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
                    .child(message),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .child(
                        button(
                            theme,
                            "offline-retry",
                            t!("Tentar novamente").to_string(),
                            ButtonVariant::Primary,
                            ButtonSize::Md,
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.daemon = DaemonStatus::Unknown;
                            this.poll_failures = 0;
                            this.refresh_initial();
                            cx.notify();
                        })),
                    )
                    .child(
                        button(
                            theme,
                            "offline-copy",
                            t!("Copiar diagnóstico").to_string(),
                            ButtonVariant::Secondary,
                            ButtonSize::Md,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let socket = podstack_core::paths::Paths::from_env()
                                .control_socket
                                .display()
                                .to_string();
                            let diag = serde_json::json!({
                                "socket": socket,
                                "daemon": match &this.daemon {
                                    DaemonStatus::Offline { message, since } => serde_json::json!({"state": "offline", "message": crate::i18n::safe_message(message), "since": since.to_rfc3339()}),
                                    _ => serde_json::json!({"state": "unknown"}),
                                },
                                "version": env!("CARGO_PKG_VERSION"),
                            });
                            this.copy_to_clipboard(
                                "diagnostic".to_string(),
                                diag.to_string(),
                                cx,
                            );
                        })),
                    ),
            )
            .into_any_element()
    }
}

fn section_title(theme: &Theme, title: String) -> gpui::Div {
    div()
        .text_color(theme.palette.text_secondary)
        .text_size(px(tokens::LABEL.size))
        .font_weight(tokens::LABEL.weight)
        .font_family(UI_FONT)
        .child(title.to_uppercase())
}
