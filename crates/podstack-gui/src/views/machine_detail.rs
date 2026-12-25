// SPDX-License-Identifier: GPL-3.0-or-later
//! Detalhe da máquina (`/machines/:id`, D15): cabeçalho com breadcrumb,
//! abas Visão geral, Terminal (externo, D5), Arquivos, Portas e Logs.

use crate::app::{
    AppModel, ConfirmAction, ContextMenuTarget, DialogState, MachineTab, MenuKind, Route,
};
use crate::backend::rpc::{MachineActionKind, ResourceKind, TerminalTarget};
use crate::backend::view_models::MachineDetailVm;
use crate::components::badge::BadgeKind;
use crate::components::breadcrumb::breadcrumb_back;
use crate::components::button::{button, ButtonSize, ButtonVariant};
use crate::components::empty_state::empty_state;
use crate::components::input::input_box;
use crate::components::key_value::key_value_row;
use crate::components::skeleton::skeleton_table;
use crate::components::status::status_pill_with_dot;
use crate::components::tabs::{tab, tab_bar};
use crate::components::tooltip::with_tooltip;
use crate::format::{format_bytes, format_percent_localized, format_relative_age};
use crate::patterns::log_view::{external_terminal_panel, log_body, log_toolbar};
use crate::patterns::page_header::detail_header;
use crate::patterns::port_forward_list::port_forward_table;
use crate::patterns::stat_card::stat_card;
use crate::theme::tokens::{self, radius, UI_FONT};
use crate::theme::Theme;
use crate::views::machines::machine_state_text;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, MouseButton, Window};
use rust_i18n::t;

impl AppModel {
    pub fn render_machine_detail(
        &mut self,
        theme: &Theme,
        id: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let detail: Option<MachineDetailVm> = self.machine_detail.clone().or_else(|| {
            self.machines
                .iter()
                .find(|m| m.effective_id() == id)
                .cloned()
                .map(|machine| MachineDetailVm {
                    machine,
                    ..MachineDetailVm::default()
                })
        });

        let back = breadcrumb_back(theme, "machine-back", t!("Máquinas").to_string())
            .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Machines, cx)));

        let Some(detail) = detail else {
            let mut col = div().flex().flex_col().size_full();
            col = col.child(detail_header(
                theme,
                back,
                id.to_string(),
                t!("Carregando máquina…").to_string(),
                Vec::new(),
            ));
            col = col.child(div().p(px(tokens::space::XXXL)).child(skeleton_table(
                theme,
                "machine-detail-skeleton",
                &[140.0, 200.0],
            )));
            return col.into_any_element();
        };

        let machine = detail.machine.clone();
        let mid = machine.effective_id().to_string();
        let name = machine.name.clone();
        let pending = self.machine_pending.get(&mid).cloned();
        let state_text = pending
            .clone()
            .unwrap_or_else(|| machine_state_text(machine.state));
        let tone = crate::patterns::resource_row::machine_tone(machine.state);
        let distro = machine.distro_display();
        let subtitle = format!(
            "{} · {} vCPU · {} GiB · {} · {}",
            distro,
            machine.cpus,
            machine.memory_mib / 1024,
            machine.ssh_target(),
            if machine.isolated {
                t!("modo isolado").to_string()
            } else {
                machine_state_text(machine.state)
            }
        );

        let id_primary = mid.clone();
        let name_primary = name.clone();
        let running = machine.state.is_running();
        let primary_label = if pending.is_some() {
            pending.clone().unwrap_or_default()
        } else if running {
            t!("Parar").to_string()
        } else {
            t!("Iniciar").to_string()
        };
        let primary = button(
            theme,
            "machine-primary",
            primary_label,
            ButtonVariant::Primary,
            ButtonSize::Md,
            pending.is_some(),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.machine_action(
                id_primary.clone(),
                name_primary.clone(),
                if running {
                    MachineActionKind::Stop
                } else {
                    MachineActionKind::Start
                },
                cx,
            );
        }));
        let ssh_machine = machine.clone();
        let ssh_btn = button(
            theme,
            "machine-ssh-open",
            t!("SSH").to_string(),
            ButtonVariant::Secondary,
            ButtonSize::Md,
            false,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.send(crate::backend::BackendCommand::OpenTerminal {
                target: TerminalTarget::MachineSsh {
                    host: ssh_machine.ssh_host.clone(),
                    port: ssh_machine.ssh_port,
                    user: ssh_machine.user.clone(),
                },
                label: format!("SSH {}", ssh_machine.name),
            });
            cx.notify();
        }));
        let overflow_id = mid.clone();
        let overflow_btn = with_tooltip(
            button(
                theme,
                "machine-overflow",
                t!("Mais ações").to_string(),
                ButtonVariant::Ghost,
                ButtonSize::Md,
                false,
            )
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                this.open_context_menu(
                    ContextMenuTarget::Machine(overflow_id.clone()),
                    MenuKind::MachineOverflow,
                    ev.position().x.as_f32(),
                    ev.position().y.as_f32() + 4.0,
                    cx,
                );
            })),
            t!("Mais ações").to_string(),
        );
        let header = detail_header(
            theme,
            back,
            name.clone(),
            subtitle,
            vec![
                status_pill_with_dot(
                    theme,
                    if pending.is_some() {
                        crate::components::status::StatusTone::Warning
                    } else {
                        tone
                    },
                    state_text,
                    false,
                )
                .into_any_element(),
                primary.into_any_element(),
                ssh_btn.into_any_element(),
                overflow_btn.into_any_element(),
            ],
        );

        let mut tabs = tab_bar(theme);
        for (idx, tab_kind) in MachineTab::all().into_iter().enumerate() {
            let active = self.machine_tab == tab_kind;
            tabs = tabs.child(
                tab(theme, ("machine-tab", idx), tab_kind.key(), None, active).on_click(
                    cx.listener(move |this, _, _, cx| this.set_machine_tab(tab_kind, cx)),
                ),
            );
        }

        let body: AnyElement = match self.machine_tab {
            MachineTab::Overview => self.render_machine_overview(theme, &detail, cx),
            MachineTab::Terminal => self.render_machine_terminal(theme, &detail, cx),
            MachineTab::Files => self.render_machine_files(theme, &mid, cx),
            MachineTab::Ports => self.render_machine_ports(theme, &detail, cx),
            MachineTab::Logs => self.render_machine_logs(theme, &mid, cx),
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(tabs)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .bg(p.bg_canvas)
                    .child(body),
            )
            .into_any_element()
    }

    pub fn set_machine_tab(&mut self, tab: MachineTab, cx: &mut Context<Self>) {
        if self.machine_tab == tab {
            return;
        }
        self.machine_tab = tab;
        let Some(id) = self
            .machine_detail
            .as_ref()
            .map(|d| d.machine.effective_id().to_string())
            .or(self.machine_detail_id.clone())
        else {
            cx.notify();
            return;
        };
        match tab {
            MachineTab::Files => {
                self.inflight.remove(&ResourceKind::Files);
                let path = self.machine_files_path.clone();
                self.request(crate::backend::BackendCommand::MachineFiles { id, path });
            }
            MachineTab::Logs => {
                self.machine_logs_loading = true;
                self.inflight.remove(&ResourceKind::MachineLogs);
                self.request(crate::backend::BackendCommand::MachineLogs { id });
            }
            MachineTab::Ports => {
                self.inflight.remove(&ResourceKind::MachinePorts);
                self.request(crate::backend::BackendCommand::MachinePorts { id });
            }
            _ => {}
        }
        cx.notify();
    }

    fn render_machine_overview(
        &mut self,
        theme: &Theme,
        detail: &MachineDetailVm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let machine = detail.machine.clone();
        let stats = detail.stats.clone().unwrap_or_default();
        let mid = machine.effective_id().to_string();
        let memory_total = machine.memory_mib * 1024 * 1024;
        let disk_used = machine.disk_used_bytes.unwrap_or(0);
        let disk_total = machine.disk_gib * 1024 * 1024 * 1024;
        let disk_pct = if disk_total == 0 {
            0.0
        } else {
            (disk_used as f32 / disk_total as f32) * 100.0
        };
        let mem_pct = if memory_total == 0 {
            0.0
        } else {
            (stats.mem_used_bytes as f32 / memory_total as f32) * 100.0
        };
        let mut body = div()
            .id("machine-overview")
            .flex()
            .flex_col()
            .gap(px(tokens::space::XXXL))
            .p(px(tokens::space::XXXL))
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .text_size(px(tokens::BODY.size))
            .font_family(UI_FONT);
        if let Some(err) = &self.machine_detail_error {
            body = body.child(crate::patterns::inspector::inspector_error_banner(
                theme,
                &format!(
                    "{} — {}",
                    crate::i18n::error_title_for(err),
                    crate::i18n::safe_message(&err.message)
                ),
            ));
        }
        body = body.child(
            div()
                .grid()
                .grid_cols(4)
                .gap(px(tokens::space::LG))
                .w_full()
                .child(stat_card(
                    theme,
                    t!("CPU").to_string(),
                    format_percent_localized(stats.cpu_percent, crate::i18n::is_pt_br()),
                    None,
                    None,
                    &stats.cpu_samples,
                    p.accent_brand,
                    Some(100.0),
                ))
                .child(stat_card(
                    theme,
                    t!("Memória").to_string(),
                    format_bytes(stats.mem_used_bytes, crate::i18n::is_pt_br()),
                    Some(
                        t!(
                            "de %{total}",
                            total = format_bytes(memory_total, crate::i18n::is_pt_br())
                        )
                        .to_string(),
                    ),
                    Some(format_percent_localized(mem_pct, crate::i18n::is_pt_br())),
                    &stats.mem_samples,
                    p.accent_brand,
                    Some(100.0),
                ))
                .child(stat_card(
                    theme,
                    t!("Disco").to_string(),
                    format_bytes(disk_used, crate::i18n::is_pt_br()),
                    Some(
                        t!(
                            "de %{total}",
                            total = format_bytes(disk_total, crate::i18n::is_pt_br())
                        )
                        .to_string(),
                    ),
                    Some(format_percent_localized(disk_pct, crate::i18n::is_pt_br())),
                    &[disk_pct],
                    crate::components::progress::memory_tone(theme, disk_pct / 100.0),
                    None,
                ))
                .child(stat_card(
                    theme,
                    t!("Rede").to_string(),
                    format!(
                        "↓ {}",
                        format_bytes(stats.net_rx_bytes, crate::i18n::is_pt_br())
                    ),
                    Some(format!(
                        "↑ {}",
                        format_bytes(stats.net_tx_bytes, crate::i18n::is_pt_br())
                    )),
                    None,
                    &stats.net_samples,
                    p.running,
                    None,
                )),
        );

        // Recursos (coluna esquerda do layout em 2 colunas)
        let resources_children: Vec<AnyElement> = vec![
            key_value_row(theme, &t!("CPUs"), &format!("{} vCPU", machine.cpus), true)
                .into_any_element(),
            key_value_row(
                theme,
                &t!("Memória"),
                &format!("{} GiB", machine.memory_mib / 1024),
                true,
            )
            .into_any_element(),
            key_value_row(
                theme,
                &t!("Disco"),
                &format!("{} GiB", machine.disk_gib),
                true,
            )
            .into_any_element(),
            key_value_row(theme, &t!("Usuário"), &machine.user, false).into_any_element(),
            key_value_row(
                theme,
                &t!("Criada"),
                &format_relative_age(machine.created_at, self.now, crate::i18n::is_pt_br()),
                false,
            )
            .into_any_element(),
            key_value_row(theme, &t!("SSH"), &machine.ssh_target(), true).into_any_element(),
            key_value_row(
                theme,
                &t!("Modo isolado"),
                &if machine.isolated {
                    t!("Sim").to_string()
                } else {
                    t!("Não").to_string()
                },
                false,
            )
            .into_any_element(),
            key_value_row(
                theme,
                &t!("Encaminhar SSH agent"),
                &if machine.forward_ssh_agent {
                    t!("Ativado").to_string()
                } else {
                    t!("Desligado").to_string()
                },
                false,
            )
            .into_any_element(),
        ];

        // Snapshots
        let mut snapshots = div()
            .flex()
            .flex_col()
            .gap(px(tokens::space::MD))
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(crate::patterns::inspector::inspector_section(
                        theme,
                        &t!("Snapshots"),
                    ))
                    .child(
                        button(
                            theme,
                            "snapshot-create",
                            t!("+ Criar snapshot").to_string(),
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            false,
                        )
                        .on_click(cx.listener({
                            let mid = mid.clone();
                            move |this, _, _, cx| {
                                this.open_dialog(
                                    DialogState::CreateSnapshot {
                                        machine_id: mid.clone(),
                                        name: String::new(),
                                        error: None,
                                    },
                                    cx,
                                );
                            }
                        })),
                    ),
            );
        if detail.snapshots.is_empty() {
            snapshots = snapshots.child(
                div()
                    .text_color(p.text_secondary)
                    .text_size(px(tokens::SMALL.size))
                    .child(t!("Nenhum snapshot ainda.").to_string()),
            );
        }
        for snapshot in detail.snapshots.clone() {
            let snap_name = snapshot.name.clone();
            let mid_restore = mid.clone();
            let machine_name = machine.name.clone();
            let mid_remove = mid.clone();
            let snap_restore = snap_name.clone();
            let snap_remove = snap_name.clone();
            let size = snapshot
                .size_bytes
                .map(|b| format_bytes(b, crate::i18n::is_pt_br()))
                .unwrap_or_else(|| "—".to_string());
            snapshots = snapshots.child(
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
                            .items_center()
                            .gap(px(tokens::space::MD))
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .text_color(p.text_primary)
                                    .font_family(tokens::MONO_FONT)
                                    .text_size(px(tokens::MONO_SM.size))
                                    .truncate()
                                    .child(snap_name.clone()),
                            )
                            .when(snapshot.current, |el| {
                                el.child(crate::components::badge::badge(
                                    theme,
                                    t!("atual").to_string(),
                                    BadgeKind::Accent,
                                ))
                            })
                            .child(
                                div()
                                    .text_color(p.text_muted)
                                    .text_size(px(tokens::SMALL.size))
                                    .child(format_relative_age(
                                        snapshot.created_at,
                                        self.now,
                                        crate::i18n::is_pt_br(),
                                    )),
                            )
                            .child(
                                div()
                                    .text_color(p.text_muted)
                                    .text_size(px(tokens::MONO_SM.size))
                                    .font_family(tokens::MONO_FONT)
                                    .child(size),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(tokens::space::SM))
                            .child(
                                button(
                                    theme,
                                    gpui::SharedString::from(format!(
                                        "snapshot-restore-{snap_name}"
                                    )),
                                    t!("Restaurar").to_string(),
                                    ButtonVariant::Secondary,
                                    ButtonSize::Sm,
                                    false,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.open_confirm(
                                            ConfirmAction::SnapshotRestore {
                                                machine_id: mid_restore.clone(),
                                                machine_name: machine_name.clone(),
                                                snapshot: snap_restore.clone(),
                                            },
                                            cx,
                                        );
                                    },
                                )),
                            )
                            .child(
                                button(
                                    theme,
                                    gpui::SharedString::from(format!(
                                        "snapshot-remove-{snap_name}"
                                    )),
                                    t!("Remover").to_string(),
                                    ButtonVariant::DangerGhost,
                                    ButtonSize::Sm,
                                    false,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.open_confirm(
                                            ConfirmAction::SnapshotRemove {
                                                machine_id: mid_remove.clone(),
                                                snapshot: snap_remove.clone(),
                                            },
                                            cx,
                                        );
                                    },
                                )),
                            ),
                    ),
            );
        }
        let mut ports_preview = div()
            .flex()
            .flex_col()
            .gap(px(tokens::space::MD))
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(crate::patterns::inspector::inspector_section(
                        theme,
                        &t!("Prévia de portas"),
                    ))
                    .child(
                        button(
                            theme,
                            "machine-preview-ports",
                            t!("Ver portas").to_string(),
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_machine_tab(MachineTab::Ports, cx);
                        })),
                    ),
            );
        if detail.ports.is_empty() {
            ports_preview = ports_preview.child(
                div()
                    .text_color(p.text_secondary)
                    .text_size(px(tokens::SMALL.size))
                    .child(t!("Nenhuma porta encaminhada.").to_string()),
            );
        }
        for port in detail.ports.clone() {
            let bind = if port.bind_lan {
                t!("LAN").to_string()
            } else {
                t!("localhost").to_string()
            };
            ports_preview = ports_preview.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(tokens::space::MD))
                    .whitespace_nowrap()
                    .text_size(px(tokens::MONO_SM.size))
                    .font_family(tokens::MONO_FONT)
                    .text_color(p.text_primary)
                    .child(format!(
                        "{}→{} {}",
                        port.host_port, port.guest_port, port.protocol
                    ))
                    .child(
                        div()
                            .text_color(p.text_secondary)
                            .text_size(px(tokens::SMALL.size))
                            .font_family(UI_FONT)
                            .child(bind),
                    ),
            );
        }
        let right_col = div()
            .flex()
            .flex_col()
            .gap(px(tokens::space::XXXL))
            .flex_1()
            .min_w(px(260.0))
            .child(snapshots)
            .child(ports_preview);
        let left_col = div()
            .flex()
            .flex_col()
            .gap(px(tokens::space::MD))
            .flex_1()
            .min_w(px(260.0))
            .child(crate::patterns::inspector::inspector_section(
                theme,
                &t!("Recursos"),
            ))
            .children(resources_children);
        let cols = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_start()
            .gap(px(tokens::space::XXXL))
            .w_full()
            .child(left_col)
            .child(right_col);
        body = body.child(cols);

        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens::space::MD))
                .child(
                    button(
                        theme,
                        "machine-overview-refresh",
                        t!("Atualizar").to_string(),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        false,
                    )
                    .on_click(cx.listener({
                        let mid = mid.clone();
                        move |this, _, _, cx| {
                            this.inflight.remove(&ResourceKind::MachineDetail);
                            this.request(crate::backend::BackendCommand::MachineDetail {
                                id: mid.clone(),
                            });
                            cx.notify();
                        }
                    })),
                ),
        );
        body.into_any_element()
    }

    fn render_machine_terminal(
        &mut self,
        theme: &Theme,
        detail: &MachineDetailVm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let command = detail.ssh_command.clone();
        let machine = detail.machine.clone();
        let cmd_copy = command.clone();
        let panel = external_terminal_panel(
            theme,
            &format!("SSH · {}", machine.ssh_target()),
            &command,
            &t!(
                "O V1 abre o terminal externo (D5); o console embutido em GPUI fica adiado. O SSH agent é opcional na criação."
            ),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(tokens::space::LG))
            .flex_1()
            .p(px(tokens::space::XXXL))
            .child(panel)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .child(
                        button(
                            theme,
                            "machine-terminal-open",
                            t!("Abrir terminal externo").to_string(),
                            ButtonVariant::Primary,
                            ButtonSize::Md,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.send(crate::backend::BackendCommand::OpenTerminal {
                                target: TerminalTarget::MachineSsh {
                                    host: machine.ssh_host.clone(),
                                    port: machine.ssh_port,
                                    user: machine.user.clone(),
                                },
                                label: format!("SSH {}", machine.name),
                            });
                            cx.notify();
                        })),
                    )
                    .child(
                        button(
                            theme,
                            "machine-terminal-copy",
                            t!("Copiar comando").to_string(),
                            ButtonVariant::Secondary,
                            ButtonSize::Md,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.copy_to_clipboard("ssh-cmd".to_string(), cmd_copy.clone(), cx);
                        })),
                    ),
            )
            .into_any_element()
    }

    fn render_machine_files(
        &mut self,
        theme: &Theme,
        machine_id: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let focus = self
            .form_focus
            .get(14)
            .cloned()
            .unwrap_or_else(|| self.search_focus.clone());
        let id_owned = machine_id.to_string();
        let path = self.machine_files_path.clone();
        let path_input = input_box(
            theme,
            "machine-files-path",
            &path,
            "/",
            &focus,
            true,
            false,
            true,
        )
        .on_mouse_down(MouseButton::Left, {
            let focus = focus.clone();
            move |_, window, cx| window.focus(&focus, cx)
        })
        .on_key_down(
            cx.listener(move |this, event: &gpui::KeyDownEvent, _window, cx| {
                let key = event.keystroke.key.as_str();
                if key == "escape" {
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                match crate::components::input::handle_text_key(
                    event,
                    &mut this.machine_files_path,
                    cx,
                ) {
                    crate::components::input::TextKeyOutcome::Edited => cx.notify(),
                    crate::components::input::TextKeyOutcome::Submit => {
                        let path = this.machine_files_path.clone();
                        this.inflight.remove(&ResourceKind::Files);
                        this.request(crate::backend::BackendCommand::MachineFiles {
                            id: id_owned.clone(),
                            path,
                        });
                        cx.notify();
                    }
                    crate::components::input::TextKeyOutcome::Cancel => cx.notify(),
                    crate::components::input::TextKeyOutcome::Ignored => {}
                }
            }),
        );
        let id_refresh = machine_id.to_string();
        div()
            .flex()
            .flex_col()
            .gap(px(tokens::space::LG))
            .flex_1()
            .min_h(px(0.0))
            .p(px(tokens::space::XXXL))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .child(path_input.flex_1())
                    .child(
                        button(
                            theme,
                            "machine-files-refresh",
                            t!("Atualizar").to_string(),
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let path = this.machine_files_path.clone();
                            this.inflight.remove(&ResourceKind::Files);
                            this.request(crate::backend::BackendCommand::MachineFiles {
                                id: id_refresh.clone(),
                                path,
                            });
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .text_color(p.text_muted)
                    .text_size(px(tokens::SMALL.size))
                    .font_family(UI_FONT)
                    .child(
                        t!("Digite um caminho e pressione Enter. Envio/download de arquivos ficam para a fase de transferência.")
                            .to_string(),
                    ),
            )
            .child(
                if self.inflight.contains(&ResourceKind::Files) {
                    skeleton_table(theme, "machine-files-skeleton", &[200.0, 72.0])
                } else {
                    crate::patterns::file_browser::file_list(theme, &self.machine_files, "")
                },
            )
            .into_any_element()
    }

    fn render_machine_ports(
        &mut self,
        theme: &Theme,
        detail: &MachineDetailVm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let machine = detail.machine.clone();
        let mid = machine.effective_id().to_string();
        let ssh = machine.ssh_target();
        let ports = detail.ports.clone();
        let table = port_forward_table(theme, &ssh, &ports, |host_port| {
            let id = mid.clone();
            let name = machine.name.clone();
            Some(
                crate::icons::icon_action_button(
                    theme,
                    gpui::SharedString::from(format!("port-remove-{host_port}")),
                    crate::icons::Icon::Trash,
                    format!("Remover porta {host_port}"),
                    tokens::size::TARGET_MIN,
                    ButtonVariant::Ghost,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let detail_ports = this
                        .machine_detail
                        .as_ref()
                        .map(|d| d.ports.clone())
                        .unwrap_or_default();
                    let remaining: Vec<_> = detail_ports
                        .into_iter()
                        .filter(|p| p.host_port != host_port)
                        .collect();
                    this.send(crate::backend::BackendCommand::SetPorts {
                        id: id.clone(),
                        name: name.clone(),
                        ports: remaining,
                    });
                    cx.notify();
                }))
                .into_any_element(),
            )
        });
        let mid_add = mid.clone();
        let mid_notice = mid.clone();
        let notice_visible = !self.ports_notice_dismissed.contains(&mid);
        let mut toolbar_row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(tokens::space::MD))
            .w_full();
        if notice_visible {
            toolbar_row = toolbar_row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::SM))
                    .flex_1()
                    .min_w(px(0.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_color(p.text_muted)
                            .text_size(px(tokens::SMALL.size))
                            .font_family(UI_FONT)
                            .child(
                                t!("Alterações de portas podem exigir reiniciar a máquina para valer.")
                                    .to_string(),
                            ),
                    )
                    .child(
                        crate::icons::icon_action_button(
                            theme,
                            "ports-notice-close",
                            crate::icons::Icon::X,
                            t!("Fechar aviso").to_string(),
                            24.0,
                            ButtonVariant::Ghost,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.ports_notice_dismissed.insert(mid_notice.clone());
                            cx.notify();
                        })),
                    ),
            );
        } else {
            toolbar_row = toolbar_row.child(div().flex_1());
        }
        toolbar_row = toolbar_row.child(
            button(
                theme,
                "machine-port-add",
                t!("+ Adicionar porta").to_string(),
                ButtonVariant::Secondary,
                ButtonSize::Sm,
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_dialog(
                    DialogState::AddPort {
                        machine_id: mid_add.clone(),
                        host: String::new(),
                        guest: String::new(),
                        protocol: "tcp".to_string(),
                        lan: false,
                        label: String::new(),
                        error: None,
                        error_field: 0,
                    },
                    cx,
                );
            })),
        );
        div()
            .id("machine-ports")
            .flex()
            .flex_col()
            .gap(px(tokens::space::MD))
            .flex_1()
            .min_h(px(0.0))
            .p(px(tokens::space::XXXL))
            .overflow_y_scroll()
            .child(toolbar_row)
            .child(table)
            .into_any_element()
    }

    fn render_machine_logs(
        &mut self,
        theme: &Theme,
        machine_id: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = machine_id.to_string();
        let toolbar = log_toolbar(theme)
            .child(
                button(
                    theme,
                    "machine-logs-refresh",
                    t!("Atualizar").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.machine_logs_loading = true;
                    this.inflight.remove(&ResourceKind::MachineLogs);
                    this.request(crate::backend::BackendCommand::MachineLogs { id: id.clone() });
                    cx.notify();
                })),
            )
            .child(
                div()
                    .text_color(theme.palette.text_muted)
                    .text_size(px(tokens::SMALL.size))
                    .font_family(UI_FONT)
                    .child(t!("Console da máquina (somente leitura)").to_string()),
            );
        let body = if self.machine_logs_loading && self.machine_logs.is_empty() {
            skeleton_table(theme, "machine-logs-skeleton", &[220.0])
        } else {
            log_body(theme, &self.machine_logs, false, true, "")
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .child(toolbar)
            .child(body)
            .into_any_element()
    }
}

pub fn _empty_hint(theme: &Theme) -> gpui::Div {
    empty_state(
        theme,
        t!("Máquina não encontrada").to_string(),
        t!("Volte para a lista de máquinas.").to_string(),
    )
}
