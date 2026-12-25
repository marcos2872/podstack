// SPDX-License-Identifier: GPL-3.0-or-later
//! Máquinas: lista com ações de ciclo de vida e SSH; clique/Enter abre a
//! página de detalhe (D15). Diálogo de criação: CPU/memória/disco/distro/
//! usuário/SSH/agent/modo isolado/cloud-init.

use crate::app::{AppModel, ContextMenuTarget, DialogState, MachineForm, MenuKind};
use crate::backend::backend::{MachineActionKind, ResourceKind, TerminalTarget};
use crate::backend::view_models::{MachineState, MachineVm};
use crate::components::button::{button, ButtonSize, ButtonVariant};
use crate::components::empty_state::{empty_state, empty_state_compact};
use crate::components::icon_button::icon_button;
use crate::components::segmented::{segment, segmented_bar};
use crate::components::skeleton::skeleton_table;
use crate::components::tooltip::with_tooltip;
use crate::filter::{filter_machines, MachineFilter, MachineSort};
use crate::patterns::page_header::page_header;
use crate::patterns::resource_row::{col_cell, machine_tone, name_cell, row_frame, status_cell};
use crate::patterns::toolbar::{spacer, toolbar, toolbar_count};
use crate::theme::tokens::{self};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, MouseButton, Window};
use rust_i18n::t;

pub fn machine_state_text(state: MachineState) -> String {
    match state {
        MachineState::Running => t!("Em execução").to_string(),
        MachineState::Stopped => t!("Parada").to_string(),
        MachineState::Starting => t!("Iniciando").to_string(),
        MachineState::Stopping => t!("Parando…").to_string(),
        MachineState::Provisioning => t!("Provisionando").to_string(),
        MachineState::Error => t!("Erro").to_string(),
        MachineState::Unknown => t!("Desconhecido").to_string(),
    }
}

impl AppModel {
    pub fn render_machines(
        &mut self,
        theme: &Theme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let header = page_header(
            theme,
            t!("Máquinas").to_string(),
            t!(
                "%{running} em execução de %{total}",
                running = self
                    .machines
                    .iter()
                    .filter(|m| m.state.is_running())
                    .count(),
                total = self.machines.len()
            )
            .to_string(),
            vec![
                button(
                    theme,
                    "machines-refresh",
                    t!("Atualizar").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Md,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| this.refresh_current(cx)))
                .into_any_element(),
                button(
                    theme,
                    "machines-new",
                    t!("+ Nova máquina").to_string(),
                    ButtonVariant::Primary,
                    ButtonSize::Md,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_dialog(DialogState::NewMachine(MachineForm::default()), cx);
                }))
                .into_any_element(),
            ],
        );
        let focus = self.search_focus.clone();
        let placeholder = t!("Buscar máquinas…").to_string();
        let on_clear = crate::patterns::listener_cb(cx, |this, _, _, cx| {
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
            "machines-search",
            &self.search_query,
            &placeholder,
            &focus,
            Some(on_clear),
            Some(on_focus),
        )
        .on_key_down(cx.listener(|this, ev, window, cx| this.on_search_key(ev, window, cx)));
        let sort_label = match self.machine_sort.key {
            MachineSort::Name => t!("Nome"),
            MachineSort::State => t!("Estado"),
            MachineSort::Created => t!("Criado"),
        };
        let bar = toolbar(theme)
            .child(search)
            .child(
                segmented_bar(theme)
                    .child(
                        segment(
                            theme,
                            "mach-all",
                            t!("Todas").to_string(),
                            Some(self.machines.len()),
                            self.machine_filter == MachineFilter::All,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.machine_filter = MachineFilter::All;
                            this.machine_sel.clear();
                            cx.notify();
                        })),
                    )
                    .child(
                        segment(
                            theme,
                            "mach-running",
                            t!("Em execução").to_string(),
                            Some(
                                self.machines
                                    .iter()
                                    .filter(|m| m.state.is_running())
                                    .count(),
                            ),
                            self.machine_filter == MachineFilter::Running,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.machine_filter = MachineFilter::Running;
                            this.machine_sel.clear();
                            cx.notify();
                        })),
                    )
                    .child(
                        segment(
                            theme,
                            "mach-stopped",
                            t!("Paradas").to_string(),
                            Some(
                                self.machines
                                    .iter()
                                    .filter(|m| !m.state.is_running())
                                    .count(),
                            ),
                            self.machine_filter == MachineFilter::Stopped,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.machine_filter = MachineFilter::Stopped;
                            this.machine_sel.clear();
                            cx.notify();
                        })),
                    ),
            )
            .child(
                button(
                    theme,
                    "machine-sort",
                    format!("{}: {}", t!("Ordenar"), sort_label),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                    this.open_toolbar_menu_at(
                        MenuKind::MachineSort,
                        ev.position().x.as_f32(),
                        ev.position().y.as_f32() + 4.0,
                        cx,
                    );
                })),
            )
            .child(spacer())
            .when(
                !self.search_query.trim().is_empty() || self.machine_filter != MachineFilter::All,
                |el| {
                    el.child(toolbar_count(
                        theme,
                        t!(
                            "%{visible} de %{total} máquinas",
                            visible = filter_machines(
                                &self.machines,
                                &self.search_query,
                                self.machine_filter,
                                self.machine_sort.key,
                                self.machine_sort.order
                            )
                            .len(),
                            total = self.machines.len()
                        )
                        .to_string(),
                    ))
                },
            );

        let visible: Vec<MachineVm> = filter_machines(
            &self.machines,
            &self.search_query,
            self.machine_filter,
            self.machine_sort.key,
            self.machine_sort.order,
        )
        .into_iter()
        .cloned()
        .collect();

        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .bg(p.bg_surface);
        let mut head = crate::patterns::resource_list::table_header(theme, Vec::new());
        head = head
            .child(crate::patterns::resource_list::header_cell(
                theme,
                &t!("NOME"),
                true,
                160.0,
                false,
            ))
            .child(crate::patterns::resource_list::header_cell(
                theme,
                &t!("DISTRO"),
                false,
                140.0,
                false,
            ))
            .child(crate::patterns::resource_list::header_cell(
                theme,
                &t!("ESTADO"),
                false,
                130.0,
                false,
            ))
            .child(crate::patterns::resource_list::header_cell(
                theme,
                &t!("SSH"),
                false,
                180.0,
                false,
            ))
            .child(crate::patterns::resource_list::header_cell(
                theme,
                &t!("RECURSOS"),
                false,
                96.0,
                true,
            ))
            .child(div().w(px(120.0)).flex_none());
        body = body.child(head);
        let content: AnyElement = if !self.machines_loaded
            && self.inflight.contains(&ResourceKind::Machines)
        {
            skeleton_table(
                theme,
                "machines-skeleton",
                &[160.0, 120.0, 110.0, 130.0, 80.0],
            )
        } else if self.machines.is_empty() {
            empty_state(
                theme,
                t!("Nenhuma máquina ainda").to_string(),
                t!("Crie uma VM Linux com QEMU/KVM e acesso SSH em segundos.").to_string(),
            )
            .child(
                button(
                    theme,
                    "empty-new-machine",
                    t!("Nova máquina").to_string(),
                    ButtonVariant::Primary,
                    ButtonSize::Md,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_dialog(DialogState::NewMachine(MachineForm::default()), cx);
                })),
            )
            .into_any_element()
        } else if visible.is_empty() {
            empty_state_compact(
                theme,
                t!("Nenhuma máquina corresponde aos filtros").to_string(),
                t!("Limpe a busca ou ajuste o filtro.").to_string(),
            )
            .into_any_element()
        } else {
            let scroll = self.machine_scroll.clone();
            let mut rows = div()
                .id("machines-list")
                .role(gpui::Role::ListBox)
                .aria_label(t!("Lista de máquinas").to_string())
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .track_scroll(&scroll);
            for (idx, machine) in visible.iter().enumerate() {
                let id = machine.effective_id().to_string();
                let open_id = id.clone();
                let ctx_id = id.clone();
                let selected = self.machine_sel.is_selected(&id);
                let focused = self.machine_sel.focused == Some(idx);
                let hovered = self.hovered_row.as_deref() == Some(id.as_str());
                let show_actions = selected || focused || hovered;
                let hover_id = id.clone();
                let hover_id_leave = id.clone();
                let pending = self.machine_pending.get(&id).cloned();
                let state_text = pending
                    .clone()
                    .unwrap_or_else(|| machine_state_text(machine.state));
                let tone = machine_tone(machine.state);
                let distro = if machine.distro_version.is_empty() {
                    machine.distro.clone()
                } else {
                    format!("{} {}", machine.distro, machine.distro_version)
                };
                let ssh = machine.ssh_target();
                let resources = machine.resources_summary();
                let linux = machine.state.is_running();
                let start_id = id.clone();
                let start_name = machine.name.clone();
                let ssh_machine = machine.clone();
                let menu_id = id.clone();
                let mut row = row_frame(
                    theme,
                    ("machine-row", idx),
                    theme.row_h().as_f32(),
                    selected,
                    focused,
                    true,
                )
                .aria_label(format!(
                    "{}, {}, {}, {}, {}",
                    machine.name, distro, state_text, ssh, resources
                ))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        if this.hovered_row.as_deref() != Some(hover_id.as_str()) {
                            this.hovered_row = Some(hover_id.clone());
                            cx.notify();
                        }
                    } else if this.hovered_row.as_deref() == Some(hover_id_leave.as_str()) {
                        this.hovered_row = None;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.machine_sel.click(
                        &open_id,
                        idx,
                        std::slice::from_ref(&open_id),
                        false,
                        false,
                    );
                    this.open_machine_detail(open_id.clone(), cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        this.machine_sel.right_click(&ctx_id, idx);
                        this.open_context_menu(
                            ContextMenuTarget::Machine(ctx_id.clone()),
                            MenuKind::Context,
                            ev.position.x.as_f32(),
                            ev.position.y.as_f32(),
                            cx,
                        );
                    }),
                );
                row = row.child(name_cell(theme, machine.name.clone(), true));
                row = row.child(
                    col_cell(theme, 140.0, false)
                        .text_color(p.text_secondary)
                        .child(distro),
                );
                row = row.child(div().w(px(130.0)).flex_none().child(status_cell(
                    theme,
                    if pending.is_some() {
                        crate::components::status::StatusTone::Warning
                    } else {
                        tone
                    },
                    state_text,
                    false,
                )));
                let ssh_tip = ssh.clone();
                row = row.child(with_tooltip(
                    col_cell(theme, 180.0, true)
                        .id(("machine-ssh-cell", idx))
                        .whitespace_nowrap()
                        .text_color(p.text_secondary)
                        .child(ssh),
                    ssh_tip,
                ));
                row = row.child(
                    col_cell(theme, 96.0, true)
                        .text_color(p.text_secondary)
                        .child(resources),
                );
                let mut actions = div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(tokens::space::XS))
                    .flex_none()
                    .w(px(120.0));
                if show_actions {
                    actions = actions.child(if linux {
                        icon_button(
                            theme,
                            ("machine-stop", idx),
                            "■",
                            t!("Parar máquina").to_string(),
                            26.0,
                            ButtonVariant::Ghost,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.machine_action(
                                start_id.clone(),
                                start_name.clone(),
                                MachineActionKind::Stop,
                                cx,
                            );
                        }))
                    } else {
                        icon_button(
                            theme,
                            ("machine-start", idx),
                            "▶",
                            t!("Iniciar máquina").to_string(),
                            26.0,
                            ButtonVariant::Ghost,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.machine_action(
                                start_id.clone(),
                                start_name.clone(),
                                MachineActionKind::Start,
                                cx,
                            );
                        }))
                    });
                    actions = actions.child(with_tooltip(
                        icon_button(
                            theme,
                            ("machine-ssh", idx),
                            "SSH",
                            t!("SSH (terminal externo)").to_string(),
                            28.0,
                            ButtonVariant::Ghost,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.send(crate::backend::BackendCommand::OpenTerminal {
                                target: TerminalTarget::MachineSsh {
                                    host: ssh_machine.ssh_host.clone(),
                                    port: ssh_machine.ssh_port,
                                    user: ssh_machine.user.clone(),
                                },
                                label: format!("SSH {}", ssh_machine.name),
                            });
                            cx.notify();
                        })),
                        t!("SSH (terminal externo)").to_string(),
                    ));
                    actions = actions.child(with_tooltip(
                        icon_button(
                            theme,
                            ("machine-more", idx),
                            "⋯",
                            t!("Mais ações").to_string(),
                            26.0,
                            ButtonVariant::Ghost,
                            false,
                        )
                        .on_click(cx.listener(
                            move |this, ev: &gpui::ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.open_context_menu(
                                    ContextMenuTarget::Machine(menu_id.clone()),
                                    MenuKind::Context,
                                    ev.position().x.as_f32(),
                                    ev.position().y.as_f32() + 4.0,
                                    cx,
                                );
                            },
                        )),
                        t!("Mais ações").to_string(),
                    ));
                } else {
                    row = row.child(div().w(px(120.0)).flex_none());
                }
                row = row.child(actions);
                rows = rows.child(row);
            }
            rows.into_any_element()
        };
        body = body.child(content);

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(bar)
            .child(body)
            .into_any_element()
    }
}
