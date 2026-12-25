// SPDX-License-Identifier: GPL-3.0-or-later
//! Containers: lista por projeto Compose + inspetor/drawer com abas
//! Visão geral, Logs, Stats, Terminal (externo, D5), Arquivos e JSON.

use crate::app::{AppModel, ContextMenuTarget, DialogState, InspectorTab, MenuKind};
use crate::backend::rpc::{ContainerActionKind, ResourceKind, TerminalTarget};
use crate::backend::view_models::{ContainerState, ContainerVm};
use crate::components::button::{button, ButtonSize, ButtonVariant};
use crate::components::empty_state::{empty_state, empty_state_compact};
use crate::components::input::input_box;
use crate::components::key_value::{key_value_copy_row, key_value_row, key_value_wrap};
use crate::components::skeleton::{skeleton_bar, skeleton_table};
use crate::components::status::{status_badge, StatusTone};
use crate::components::tabs::{tab, tab_bar};
use crate::components::tooltip::with_tooltip;
use crate::filter::{compose_projects, container_status_counts, filter_containers, ContainerSort};
use crate::format::{format_bytes, format_percent_localized, format_relative_age, short_id};
use crate::icons::{icon_action_button, Icon};
use crate::patterns::listener_cb;
use crate::patterns::log_view::{external_terminal_panel, log_body, log_toolbar};
use crate::patterns::page_header::page_header;
use crate::patterns::resource_list::{header_cell, table_header};
use crate::patterns::resource_row::{
    container_tone, name_cell, row_checkbox, row_frame, status_cell,
};
use crate::patterns::stat_card::stat_card;
use crate::patterns::toolbar::{batch_bar, spacer, toolbar, toolbar_count};
use crate::theme::tokens::{self, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, MouseButton, Window};
use rust_i18n::t;

impl AppModel {
    pub fn render_containers(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let viewport_w = window.viewport_size().width.as_f32();
        let compact = viewport_w < tokens::size::COMPACT_BREAKPOINT;
        let rail = self.sidebar_collapsed || (compact && !self.compact_expanded);
        let sidebar_w = if rail {
            tokens::size::RAIL
        } else {
            tokens::size::SIDEBAR
        };
        let drawer_open = compact && self.inspector_open && self.selected_container_id.is_some();
        let inspector_w = if compact {
            if drawer_open {
                tokens::size::INSPECTOR
            } else {
                0.0
            }
        } else if viewport_w >= tokens::size::WIDE_BREAKPOINT {
            tokens::size::INSPECTOR_WIDE
        } else {
            tokens::size::INSPECTOR
        };
        let list_width = viewport_w - sidebar_w - inspector_w;
        let show_secondary = list_width >= 900.0;

        let header = page_header(
            theme,
            t!("Containers").to_string(),
            t!(
                "%{running} em execução de %{total}",
                running = self
                    .containers
                    .iter()
                    .filter(|c| c.state.is_active())
                    .count(),
                total = self.containers.len()
            )
            .to_string(),
            vec![
                button(
                    theme,
                    "containers-refresh",
                    t!("Atualizar").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Md,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| this.refresh_current(cx)))
                .into_any_element(),
                button(
                    theme,
                    "containers-new",
                    t!("+ Novo container").to_string(),
                    ButtonVariant::Primary,
                    ButtonSize::Md,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_dialog(DialogState::NewContainer(Default::default()), cx);
                }))
                .into_any_element(),
            ],
        );

        let toolbar_el = if !self.container_sel.is_empty() {
            self.render_batch_bar(theme, cx)
        } else {
            self.render_container_toolbar(theme, cx)
        };

        let mut list = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .bg(p.bg_surface);
        list = list.child(self.render_container_table_header(theme, show_secondary));

        let visible = filter_containers(
            &self.containers,
            &self.search_query,
            self.container_filter,
            self.container_project.as_deref(),
            self.container_sort.key,
            self.container_sort.order,
        )
        .into_iter()
        .cloned()
        .collect::<Vec<ContainerVm>>();

        let list_body: AnyElement = if !self.containers_loaded
            && self.inflight.contains(&ResourceKind::Containers)
        {
            list_loading(theme)
        } else if self.containers.is_empty() {
            empty_state(
                theme,
                t!("Nenhum container ainda").to_string(),
                t!(
                    "Crie um container a partir de uma imagem local. Se ainda não tem imagens, puxe uma primeiro."
                )
                .to_string(),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .child(
                        button(
                            theme,
                            "empty-new-container",
                            t!("Novo container").to_string(),
                            ButtonVariant::Primary,
                            ButtonSize::Md,
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_dialog(DialogState::NewContainer(Default::default()), cx);
                        })),
                    )
                    .child(
                        button(
                            theme,
                            "empty-pull-image",
                            t!("Puxar imagem").to_string(),
                            ButtonVariant::Secondary,
                            ButtonSize::Md,
                            false,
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
                    ),
            )
            .into_any_element()
        } else if visible.is_empty() {
            let has_query = !self.search_query.is_empty();
            let mut empty = if has_query {
                empty_state_compact(
                    theme,
                    t!(
                        "Nenhum resultado para “%{query}”",
                        query = self.search_query
                    )
                    .to_string(),
                    t!("Limpe a busca para ver todos os containers.").to_string(),
                )
            } else {
                empty_state_compact(
                    theme,
                    t!("Nenhum container corresponde aos filtros").to_string(),
                    t!("Ajuste o filtro de status ou projeto.").to_string(),
                )
            };
            empty = empty.child(
                button(
                    theme,
                    "empty-clear-filters",
                    if has_query {
                        t!("Limpar busca").to_string()
                    } else {
                        t!("Limpar filtros").to_string()
                    },
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.search_query.clear();
                    this.container_filter = crate::filter::ContainerFilter::All;
                    this.container_project = None;
                    this.container_sel.clear();
                    cx.notify();
                })),
            );
            empty.into_any_element()
        } else {
            let scroll = self.container_scroll.clone();
            let mut rows = div()
                .id("containers-list")
                .role(gpui::Role::ListBox)
                .aria_label(t!("Lista de containers").to_string())
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .track_scroll(&scroll);
            for (idx, container) in visible.iter().enumerate() {
                rows = rows.child(self.render_container_row(
                    theme,
                    container,
                    idx,
                    &visible,
                    show_secondary,
                    cx,
                ));
            }
            rows.into_any_element()
        };
        list = list.child(list_body);

        let mut content = div()
            .flex()
            .flex_row()
            .relative()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .overflow_hidden();
        content = content.child(list);
        let has_selected_container = self
            .selected_container_id
            .as_ref()
            .is_some_and(|id| self.containers.iter().any(|c| &c.id == id));
        if !compact && crate::app::inspector_visible(self.inspector_open, has_selected_container) {
            content = content.child(div().w(px(1.0)).h_full().flex_none().bg(p.border_subtle));
            content = content.child(self.render_container_inspector(theme, false, cx));
        } else if compact
            && crate::app::inspector_visible(self.inspector_open, has_selected_container)
        {
            content = content.child(self.render_container_inspector(theme, true, cx));
        }

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(toolbar_el)
            .child(content)
            .into_any_element()
    }

    fn render_batch_bar(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = theme.palette;
        let count = self.container_sel.len();
        let label = if count == 1 {
            t!("1 selecionado").to_string()
        } else {
            t!("%{count} selecionados", count = count).to_string()
        };
        let bar = batch_bar(theme)
            .child(div().font_weight(tokens::BODY_MEDIUM.weight).child(label))
            .child(
                button(
                    theme,
                    "batch-start",
                    t!("Iniciar").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.batch_container_action(ContainerActionKind::Start, cx);
                })),
            )
            .child(
                button(
                    theme,
                    "batch-stop",
                    t!("Parar").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.batch_container_action(ContainerActionKind::Stop, cx);
                })),
            )
            .child(
                button(
                    theme,
                    "batch-restart",
                    t!("Reiniciar").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.batch_container_action(ContainerActionKind::Restart, cx);
                })),
            )
            .child(spacer())
            .child(
                button(
                    theme,
                    "batch-remove",
                    t!("Remover").to_string(),
                    ButtonVariant::DangerGhost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_remove_selected_confirm(cx);
                })),
            )
            .child(
                button(
                    theme,
                    "batch-clear",
                    t!("Limpar").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.container_sel.clear();
                    this.announce(t!("Seleção limpa").to_string());
                    cx.notify();
                })),
            );
        let _ = p;
        bar.into_any_element()
    }

    fn render_container_toolbar(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = theme.palette;
        let (total, running, stopped) = container_status_counts(&self.containers);
        let focus = self.search_focus.clone();
        let placeholder = t!("Buscar containers…").to_string();
        let on_clear = listener_cb(cx, |this, _, _, cx| {
            this.search_query.clear();
            this.on_search_changed(cx);
        });
        let on_focus: crate::views::SearchFocusHandler = {
            let focus = focus.clone();
            std::rc::Rc::new(
                move |_ev: &gpui::MouseDownEvent, window: &mut Window, cx: &mut gpui::App| {
                    window.focus(&focus, cx);
                },
            )
        };
        let search = crate::components::search_field::search_field(
            theme,
            "containers-search",
            &self.search_query,
            &placeholder,
            &focus,
            Some(on_clear),
            Some(on_focus),
        )
        .on_key_down(cx.listener(|this, ev, window, cx| this.on_search_key(ev, window, cx)));
        let mut bar = toolbar(theme).child(search);
        let seg = crate::components::segmented::segmented_bar(theme)
            .child(
                crate::components::segmented::segment(
                    theme,
                    "filter-all",
                    t!("Todos").to_string(),
                    Some(total),
                    self.container_filter == crate::filter::ContainerFilter::All,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.container_filter = crate::filter::ContainerFilter::All;
                    this.container_sel.clear();
                    cx.notify();
                })),
            )
            .child(
                crate::components::segmented::segment(
                    theme,
                    "filter-running",
                    t!("Em execução").to_string(),
                    Some(running),
                    self.container_filter == crate::filter::ContainerFilter::Running,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.container_filter = crate::filter::ContainerFilter::Running;
                    this.container_sel.clear();
                    cx.notify();
                })),
            )
            .child(
                crate::components::segmented::segment(
                    theme,
                    "filter-stopped",
                    t!("Parados").to_string(),
                    Some(stopped),
                    self.container_filter == crate::filter::ContainerFilter::Stopped,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.container_filter = crate::filter::ContainerFilter::Stopped;
                    this.container_sel.clear();
                    cx.notify();
                })),
            );
        bar = bar.child(seg);
        let projects = compose_projects(&self.containers);
        if !projects.is_empty() {
            let label = match &self.container_project {
                Some(project) => format!("{}: {project}", t!("Projeto")),
                None => format!("{}: {}", t!("Projeto"), t!("Todos")),
            };
            bar = bar.child(
                button(
                    theme,
                    "project-filter",
                    label,
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                    this.open_toolbar_menu_at(
                        MenuKind::ProjectFilter,
                        ev.position().x.as_f32(),
                        ev.position().y.as_f32() + 4.0,
                        cx,
                    );
                })),
            );
        }
        let sort_key_label = match self.container_sort.key {
            ContainerSort::Name => t!("Nome"),
            ContainerSort::Created => t!("Criado"),
            ContainerSort::Status => t!("Status"),
            ContainerSort::Image => t!("Imagem"),
        };
        let sort_label = format!("{}: {}", t!("Ordenar"), sort_key_label);
        bar = bar.child(
            button(
                theme,
                "container-sort",
                sort_label,
                ButtonVariant::Ghost,
                ButtonSize::Sm,
                false,
            )
            .on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                this.open_toolbar_menu_at(
                    MenuKind::ContainerSort,
                    ev.position().x.as_f32(),
                    ev.position().y.as_f32() + 4.0,
                    cx,
                );
            })),
        );
        bar = bar.child(spacer());
        bar = bar.child(toolbar_count(
            theme,
            t!(
                "%{visible} de %{total} containers",
                visible = filter_containers(
                    &self.containers,
                    &self.search_query,
                    self.container_filter,
                    self.container_project.as_deref(),
                    self.container_sort.key,
                    self.container_sort.order
                )
                .len(),
                total = self.containers.len()
            )
            .to_string(),
        ));
        let _ = p;
        bar.into_any_element()
    }

    fn render_container_table_header(&self, theme: &Theme, show_secondary: bool) -> AnyElement {
        let p = theme.palette;
        let mut row = table_header(theme, Vec::new());
        // checkbox col
        row = row.child(div().w(px(16.0)).flex_none());
        row = row.child(div().w(px(12.0)).flex_none());
        row = row.child(header_cell(theme, &t!("NOME"), true, 160.0, false));
        row = row.child(header_cell(theme, &t!("STATUS"), false, 120.0, false));
        if show_secondary {
            row = row.child(header_cell(theme, &t!("IMAGEM"), true, 140.0, false));
            row = row.child(header_cell(theme, &t!("PORTAS"), false, 110.0, true));
        }
        row = row.child(header_cell(theme, &t!("IDADE"), false, 76.0, true));
        row = row.child(div().w(px(100.0)).flex_none());
        let _ = p;
        row.into_any_element()
    }

    fn render_container_row(
        &mut self,
        theme: &Theme,
        container: &ContainerVm,
        idx: usize,
        visible: &[ContainerVm],
        show_secondary: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let id = container.id.clone();
        let name = container.name.clone();
        let image = container.image.clone();
        let row_id = id.clone();
        let selected = self.container_sel.is_selected(&id);
        let focused = self.container_sel.focused == Some(idx);
        let hovered = self.hovered_row.as_deref() == Some(id.as_str());
        let show_actions = selected || focused || hovered;
        let hover_id = id.clone();
        let hover_id_leave = id.clone();
        let tone = container_tone(container.state);
        let pending_label = self
            .pending_container_actions
            .get(&id)
            .cloned()
            .or_else(|| self.machine_pending.get(&id).cloned());
        let status_text = pending_label
            .clone()
            .unwrap_or_else(|| container.status_label());
        let age = format_relative_age(container.created_at, self.now, crate::i18n::is_pt_br());
        let ports = if container.ports.is_empty() {
            "—".to_string()
        } else {
            container.ports_summary()
        };
        let visible_ids: Vec<String> = visible.iter().map(|c| c.id.clone()).collect();
        let visible_len = visible.len();
        let row_id_for_click = row_id.clone();
        let row_id_for_ctx = row_id.clone();
        let idx_ctx = idx;
        let aria = format!("{}, {}, {}, {}, {}", name, status_text, image, ports, age);
        let mut row = row_frame(
            theme,
            ("container-row", idx),
            theme.row_h().as_f32(),
            selected,
            focused,
            true,
        )
        .aria_label(aria)
        .aria_position_in_set(idx + 1)
        .aria_size_of_set(visible_len)
        .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
            let mods = ev.modifiers();
            let index = visible_ids
                .iter()
                .position(|candidate| candidate == &row_id_for_click)
                .unwrap_or(idx);
            let _ = window;
            this.select_container(
                &row_id_for_click,
                index,
                mods.control || mods.platform,
                mods.shift,
                cx,
            );
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                let index = idx_ctx;
                this.container_sel.right_click(&row_id_for_ctx, index);
                this.open_context_menu(
                    ContextMenuTarget::Container(row_id_for_ctx.clone()),
                    MenuKind::Context,
                    ev.position.x.as_f32(),
                    ev.position.y.as_f32(),
                    cx,
                );
            }),
        );
        row = row.on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            if *hovered {
                if this.hovered_row.as_deref() != Some(hover_id.as_str()) {
                    this.hovered_row = Some(hover_id.clone());
                    cx.notify();
                }
            } else if this.hovered_row.as_deref() == Some(hover_id_leave.as_str()) {
                this.hovered_row = None;
                cx.notify();
            }
        }));
        row = row.child(if !self.container_sel.is_empty() || focused || selected {
            row_checkbox(theme, selected)
        } else {
            div().w(px(16.0)).flex_none()
        });
        row = row.child(div().w(px(12.0)).flex_none());
        row = row.child(name_cell(theme, name.clone(), true));
        row = row.child(div().w(px(120.0)).flex_none().child(status_cell(
            theme,
            if pending_label.is_some() {
                StatusTone::Warning
            } else {
                tone
            },
            status_text,
            container.state == ContainerState::Paused,
        )));
        if show_secondary {
            row = row.child(
                div()
                    .flex_1()
                    .min_w(px(140.0))
                    .max_w(px(220.0))
                    .text_color(p.text_secondary)
                    .text_size(px(tokens::SMALL.size))
                    .font_family(tokens::MONO_FONT)
                    .truncate()
                    .child(image.clone()),
            );
            row = row.child(
                div()
                    .w(px(110.0))
                    .flex_none()
                    .text_color(p.text_secondary)
                    .text_size(px(tokens::MONO_SM.size))
                    .font_family(tokens::MONO_FONT)
                    .truncate()
                    .child(ports.clone()),
            );
        }
        row = row.child(
            div()
                .w(px(76.0))
                .flex_none()
                .text_right()
                .text_color(p.text_muted)
                .text_size(px(tokens::SMALL.size))
                .font_family(UI_FONT)
                .child(age),
        );
        let mut actions = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(tokens::space::XS))
            .flex_none()
            .w(px(100.0));
        if show_actions {
            let running = container.state.is_active();
            let id_act = id.clone();
            let name_act = name.clone();
            actions = actions.child(with_tooltip(
                if running {
                    icon_action_button(
                        theme,
                        ("row-stop", idx),
                        Icon::Stop,
                        t!("Parar").to_string(),
                        26.0,
                        ButtonVariant::Ghost,
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.container_action(
                            id_act.clone(),
                            name_act.clone(),
                            ContainerActionKind::Stop,
                            cx,
                        );
                    }))
                } else {
                    icon_action_button(
                        theme,
                        ("row-start", idx),
                        Icon::Play,
                        t!("Iniciar").to_string(),
                        26.0,
                        ButtonVariant::Ghost,
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.container_action(
                            id_act.clone(),
                            name_act.clone(),
                            ContainerActionKind::Start,
                            cx,
                        );
                    }))
                },
                if running {
                    t!("Parar").to_string()
                } else {
                    t!("Iniciar").to_string()
                },
            ));
            let id_logs = id.clone();
            actions = actions.child(with_tooltip(
                icon_action_button(
                    theme,
                    ("row-logs", idx),
                    Icon::Logs,
                    t!("Logs").to_string(),
                    26.0,
                    ButtonVariant::Ghost,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let index = this
                        .visible_container_ids()
                        .iter()
                        .position(|candidate| candidate == &id_logs)
                        .unwrap_or(0);
                    this.select_container(&id_logs, index, false, false, cx);
                    this.inspector_open = true;
                    this.set_inspector_tab(InspectorTab::Logs, cx);
                })),
                t!("Logs").to_string(),
            ));
            let id_menu = id.clone();
            actions = actions.child(with_tooltip(
                icon_action_button(
                    theme,
                    ("row-more", idx),
                    Icon::More,
                    t!("Mais ações").to_string(),
                    26.0,
                    ButtonVariant::Ghost,
                    false,
                )
                .on_click(cx.listener(
                    move |this, ev: &gpui::ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_context_menu(
                            ContextMenuTarget::Container(id_menu.clone()),
                            MenuKind::Context,
                            ev.position().x.as_f32(),
                            ev.position().y.as_f32() + 4.0,
                            cx,
                        );
                    },
                )),
                t!("Mais ações").to_string(),
            ));
        }
        row = row.child(actions);
        row.into_any_element()
    }

    pub fn render_container_inspector(
        &mut self,
        theme: &Theme,
        drawer: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let width = if drawer {
            tokens::size::INSPECTOR
        } else if cx_wide_inspector(theme) {
            tokens::size::INSPECTOR_WIDE
        } else {
            tokens::size::INSPECTOR
        };
        let Some(container) = self
            .selected_container_id
            .as_ref()
            .and_then(|id| self.containers.iter().find(|c| &c.id == id))
            .cloned()
        else {
            let mut panel = crate::patterns::inspector::inspector_panel(theme, width, drawer);
            if drawer {
                // drawer sem seleção não deve existir
                return div().into_any_element();
            }
            panel = panel.child(crate::patterns::inspector::inspector_empty_hint(theme));
            return panel.into_any_element();
        };
        let id = container.id.clone();
        let name = container.name.clone();
        let tone = container_tone(container.state);
        let status_text = container.status_label();

        let close_id = id.clone();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(tokens::space::MD))
            .h(px(44.0))
            .flex_none()
            .px(px(tokens::space::XL))
            .border_b_1()
            .border_color(p.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .min_w(px(0.0))
                    .child(
                        div()
                            .text_color(p.text_primary)
                            .text_size(px(tokens::TITLE_CARD.size))
                            .font_weight(tokens::TITLE_CARD.weight)
                            .font_family(UI_FONT)
                            .truncate()
                            .child(name.clone()),
                    )
                    .child(status_badge(
                        theme,
                        if container.state == ContainerState::Error {
                            StatusTone::Danger
                        } else {
                            tone
                        },
                        status_text,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .child(
                        icon_action_button(
                            theme,
                            "inspector-close",
                            Icon::X,
                            t!("Fechar inspetor").to_string(),
                            28.0,
                            ButtonVariant::Ghost,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = &close_id;
                            this.inspector_open = false;
                            cx.notify();
                        })),
                    ),
            );

        let mut tabs = tab_bar(theme);
        for (idx, tab_kind) in InspectorTab::all().into_iter().enumerate() {
            let active = self.inspector_tab == tab_kind;
            tabs = tabs.child(
                tab(theme, ("inspector-tab", idx), tab_kind.key(), None, active).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.set_inspector_tab(tab_kind, cx);
                    }),
                ),
            );
        }

        let body: AnyElement = match self.inspector_tab {
            InspectorTab::Overview => self.render_inspector_overview(theme, &container, cx),
            InspectorTab::Logs => self.render_inspector_logs(theme, &container, cx),
            InspectorTab::Stats => self.render_inspector_stats(theme, &container, cx),
            InspectorTab::Terminal => self.render_inspector_terminal(theme, &container, cx),
            InspectorTab::Files => self.render_inspector_files(theme, &container, cx),
            InspectorTab::Json => self.render_inspector_json(theme, &container, cx),
        };

        let mut panel = crate::patterns::inspector::inspector_panel(theme, width, drawer);
        if self.active_panel == crate::app::PanelFocus::Inspector {
            panel = panel.border_l_2().border_color(p.focus_ring);
        }
        panel = panel.child(header).child(tabs).child(body);
        panel.into_any_element()
    }

    fn render_inspector_overview(
        &mut self,
        theme: &Theme,
        container: &ContainerVm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        if self.container_inspect_loading && self.container_inspect.is_none() {
            return skeleton_table(theme, "inspector-skeleton", &[84.0, 180.0]);
        }
        let id = container.id.clone();
        let copy_key = format!("id:{id}");
        let copied = self.copied_key.as_deref() == Some(copy_key.as_str());
        let copy_cb = listener_cb(cx, {
            let id = id.clone();
            move |this, _, _, cx| {
                this.copy_to_clipboard(format!("id:{id}"), id.clone(), cx);
            }
        });
        let mut body = div()
            .id("inspector-overview")
            .flex()
            .flex_col()
            .gap(px(tokens::space::LG))
            .flex_1()
            .min_h(px(0.0))
            .p(px(tokens::space::XL))
            .overflow_y_scroll()
            .text_size(px(tokens::BODY.size))
            .font_family(UI_FONT);
        if let Some(err) = &self.container_inspect_error {
            body = body.child(crate::patterns::inspector::inspector_error_banner(
                theme,
                &format!(
                    "{} — {}",
                    crate::i18n::error_title_for(err),
                    crate::i18n::safe_message(&err.message)
                ),
            ));
        }
        let inspect = self.container_inspect.clone();
        body = body.child(crate::patterns::inspector::inspector_section(
            theme,
            &t!("Containers").to_uppercase(),
        ));
        body = body.child(key_value_row(theme, &t!("IMAGEM"), &container.image, true));
        body = body.child(key_value_copy_row(
            theme,
            "kv-id",
            &t!("ID"),
            &short_id(&container.id),
            true,
            copied,
            Some(copy_cb),
        ));
        body = body.child(key_value_row(
            theme,
            &t!("STATUS"),
            &container.status_label(),
            false,
        ));
        body = body.child(key_value_row(
            theme,
            &t!("PORTAS"),
            &if container.ports.is_empty() {
                "—".to_string()
            } else {
                container.ports_summary()
            },
            true,
        ));
        body = body.child(key_value_row(
            theme,
            &t!("CRIADO"),
            &format_relative_age(container.created_at, self.now, crate::i18n::is_pt_br()),
            false,
        ));
        if let Some(project) = &container.project {
            body = body.child(key_value_row(theme, &t!("PROJETO"), project, false));
        }
        if !container.networks.is_empty() {
            body = body.child(key_value_row(
                theme,
                &t!("REDES"),
                &container.networks.join(", "),
                true,
            ));
        }
        if let Some(command) = &container.command {
            body = body.child(key_value_row(theme, &t!("COMANDO"), command, true));
        }
        if let Some(health) = &container.health {
            body = body.child(key_value_row(
                theme,
                &t!("SAÚDE"),
                &health_label(health),
                false,
            ));
        }
        if let Some(inspect) = inspect {
            if inspect.env.is_empty() && inspect.mounts.is_empty() && inspect.raw_pretty.is_empty()
            {
                body = body.child(
                    div()
                        .text_color(p.text_muted)
                        .text_size(px(tokens::SMALL.size))
                        .child(t!("Sem dados para exibir.").to_string()),
                );
            }
            if !inspect.env.is_empty() {
                body = body.child(crate::patterns::inspector::inspector_section(
                    theme,
                    &t!("VARIÁVEIS DE AMBIENTE"),
                ));
                for env in inspect.env.iter().take(30) {
                    body = body.child(key_value_row(theme, "", env, true));
                }
            }
            if !inspect.mounts.is_empty() {
                body = body.child(crate::patterns::inspector::inspector_section(
                    theme,
                    &t!("VOLUMES"),
                ));
                for mount in inspect.mounts.iter().take(20) {
                    body = body.child(key_value_wrap(theme, "", mount.clone()));
                }
            }
            if let Some(ip) = inspect.ip_address {
                if !ip.is_empty() {
                    body = body.child(key_value_row(theme, &t!("IP"), &ip, true));
                }
            }
            if let Some(workdir) = inspect.workdir {
                body = body.child(key_value_row(theme, &t!("WORKDIR"), &workdir, true));
            }
        } else {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .child(skeleton_bar(theme, "kv-skel-1", 200.0, 10.0))
                    .child(
                        button(
                            theme,
                            "inspector-retry",
                            t!("Tentar novamente").to_string(),
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let id = this.selected_container_id.clone().unwrap_or_default();
                            this.inflight.remove(&ResourceKind::Inspect);
                            this.request(crate::backend::BackendCommand::ContainerInspect { id });
                            cx.notify();
                        })),
                    ),
            );
        }
        body.into_any_element()
    }

    fn render_inspector_logs(
        &mut self,
        theme: &Theme,
        container: &ContainerVm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let id = container.id.clone();
        let mut bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(tokens::space::SM))
            .min_h(px(32.0))
            .flex_none()
            .px(px(tokens::space::MD))
            .py(px(tokens::space::XS))
            .border_b_1()
            .border_color(p.border_subtle)
            .bg(p.bg_surface)
            .text_size(px(tokens::SMALL.size))
            .font_family(UI_FONT);
        bar = bar.child(
            button(
                theme,
                "logs-follow",
                if self.container_logs_follow {
                    t!("Seguir").to_string()
                } else {
                    t!("Retomar").to_string()
                },
                if self.container_logs_follow {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Ghost
                },
                ButtonSize::Sm,
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.container_logs_follow = !this.container_logs_follow;
                cx.notify();
            })),
        );
        bar = bar.child(
            button(
                theme,
                "logs-wrap",
                t!("Wrap").to_string(),
                if self.container_logs_wrap {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Ghost
                },
                ButtonSize::Sm,
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.container_logs_wrap = !this.container_logs_wrap;
                cx.notify();
            })),
        );
        bar = bar.child(
            button(
                theme,
                "logs-ts",
                t!("Timestamps").to_string(),
                if self.container_logs_timestamps {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Ghost
                },
                ButtonSize::Sm,
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.container_logs_timestamps = !this.container_logs_timestamps;
                cx.notify();
            })),
        );
        let log_focus = self
            .form_focus
            .get(15)
            .cloned()
            .unwrap_or_else(|| self.search_focus.clone());
        let log_input = input_box(
            theme,
            "logs-query",
            &self.container_logs_query,
            &t!("Buscar"),
            &log_focus,
            false,
            false,
            true,
        )
        .w(px(110.0))
        .min_w(px(80.0))
        .on_mouse_down(MouseButton::Left, {
            let focus = log_focus.clone();
            move |_, window, cx| window.focus(&focus, cx)
        })
        .on_key_down(
            cx.listener(|this, event: &gpui::KeyDownEvent, _window, cx| {
                let key = event.keystroke.key.as_str();
                if key == "escape" {
                    cx.stop_propagation();
                    this.container_logs_query.clear();
                    cx.notify();
                } else if let crate::components::input::TextKeyOutcome::Edited =
                    crate::components::input::handle_text_key(
                        event,
                        &mut this.container_logs_query,
                        cx,
                    )
                {
                    cx.notify();
                }
            }),
        );
        bar = bar.child(log_input);
        bar = bar.child(
            icon_action_button(
                theme,
                "logs-refresh",
                Icon::Refresh,
                t!("Atualizar logs").to_string(),
                28.0,
                ButtonVariant::Ghost,
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.inflight.remove(&ResourceKind::Logs);
                this.request(crate::backend::BackendCommand::ContainerLogs {
                    id: id.clone(),
                    tail: 500,
                });
                cx.notify();
            })),
        );
        bar = bar.child(
            icon_action_button(
                theme,
                "logs-clear",
                Icon::X,
                t!("Limpar buffer local").to_string(),
                28.0,
                ButtonVariant::Ghost,
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.container_logs.clear();
                this.announce(t!("Buffer de logs limpo").to_string());
                cx.notify();
            })),
        );

        let body = if !self.container_logs_loaded && self.inflight.contains(&ResourceKind::Logs) {
            crate::components::skeleton::skeleton_table(theme, "logs-skeleton", &[220.0])
        } else {
            log_body(
                theme,
                &self.container_logs,
                self.container_logs_wrap,
                self.container_logs_timestamps,
                &self.container_logs_query,
            )
        };
        let _ = p;
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .child(bar)
            .child(body)
            .into_any_element()
    }

    fn render_inspector_stats(
        &mut self,
        theme: &Theme,
        container: &ContainerVm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let id = container.id.clone();
        let stats = self.container_stats.clone().unwrap_or_default();
        let disk_total = stats.disk_read_bytes.saturating_add(stats.disk_write_bytes);
        let disk_samples: Vec<f32> = if !stats.disk_samples.is_empty() {
            stats.disk_samples.clone()
        } else if disk_total > 0 {
            vec![disk_total as f32]
        } else {
            vec![0.0]
        };
        let mut body = div()
            .id("inspector-stats")
            .flex()
            .flex_col()
            .gap(px(tokens::space::LG))
            .flex_1()
            .min_h(px(0.0))
            .p(px(tokens::space::XL))
            .overflow_y_scroll();
        body = body.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_color(p.text_secondary)
                        .text_size(px(tokens::SMALL.size))
                        .font_family(UI_FONT)
                        .child(t!("Atualização a cada 2 s · janela 60 s").to_string()),
                )
                .child(
                    button(
                        theme,
                        "stats-pause",
                        if self.container_stats_paused {
                            t!("Retomar").to_string()
                        } else {
                            t!("Pausar").to_string()
                        },
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.container_stats_paused = !this.container_stats_paused;
                        cx.notify();
                    })),
                ),
        );
        body = body.child(
            div()
                .grid()
                .grid_cols(2)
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
                    (stats.mem_limit_bytes > 0)
                        .then(|| format_bytes(stats.mem_limit_bytes, crate::i18n::is_pt_br())),
                    Some(format_percent_localized(
                        stats.mem_percent(),
                        crate::i18n::is_pt_br(),
                    )),
                    &stats.mem_samples,
                    p.accent_brand,
                    Some(100.0),
                ))
                .child(div().col_span(2).child(stat_card(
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
                )))
                .child(div().col_span(2).child(stat_card(
                    theme,
                    t!("Disco").to_string(),
                    format!(
                        "↓ {}",
                        format_bytes(stats.disk_read_bytes, crate::i18n::is_pt_br())
                    ),
                    Some(format!(
                        "↑ {}",
                        format_bytes(stats.disk_write_bytes, crate::i18n::is_pt_br())
                    )),
                    None,
                    &disk_samples,
                    p.warning_fg,
                    None,
                ))),
        );
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens::space::MD))
                .child(
                    button(
                        theme,
                        "stats-refresh",
                        t!("Atualizar").to_string(),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.inflight.remove(&ResourceKind::Stats);
                        let previous = this.container_stats.clone();
                        this.request(crate::backend::BackendCommand::ContainerStats {
                            id: id.clone(),
                            previous,
                        });
                        cx.notify();
                    })),
                ),
        );
        body.into_any_element()
    }

    fn render_inspector_terminal(
        &mut self,
        theme: &Theme,
        container: &ContainerVm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = container.id.clone();
        let command = format!("podstack container exec -it {id}");
        let id_open = id.clone();
        let id_copy = id.clone();
        let panel = external_terminal_panel(
            theme,
            &t!("Terminal externo"),
            &command,
            &t!(
                "O V1 abre o terminal do desktop (D5). O terminal embutido em GPUI fica para uma fase futura."
            ),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(tokens::space::LG))
            .flex_1()
            .p(px(tokens::space::XL))
            .child(panel)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .child(
                        button(
                            theme,
                            "terminal-open-external",
                            t!("Abrir terminal externo").to_string(),
                            ButtonVariant::Primary,
                            ButtonSize::Md,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.send(crate::backend::BackendCommand::OpenTerminal {
                                target: TerminalTarget::ContainerExec {
                                    id: id_open.clone(),
                                },
                                label: id_open.clone(),
                            });
                            cx.notify();
                        })),
                    )
                    .child(
                        button(
                            theme,
                            "terminal-copy-command",
                            t!("Copiar comando").to_string(),
                            ButtonVariant::Secondary,
                            ButtonSize::Md,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let cmd = format!("podstack container exec -it {id_copy}");
                            this.copy_to_clipboard("terminal-cmd".to_string(), cmd, cx);
                        })),
                    ),
            )
            .into_any_element()
    }

    fn render_inspector_files(
        &mut self,
        theme: &Theme,
        _container: &ContainerVm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let mut body = div()
            .id("inspector-files")
            .flex()
            .flex_col()
            .gap(px(tokens::space::LG))
            .flex_1()
            .min_h(px(0.0))
            .p(px(tokens::space::XL))
            .overflow_y_scroll();
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens::space::MD))
                .child(
                    div()
                        .flex_1()
                        .child(crate::patterns::file_browser::path_bar(
                            theme,
                            &self.container_files_path,
                        )),
                )
                .child(
                    button(
                        theme,
                        "files-refresh",
                        t!("Atualizar").to_string(),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        let id = this.selected_container_id.clone().unwrap_or_default();
                        let path = this.container_files_path.clone();
                        this.inflight.remove(&ResourceKind::Files);
                        this.request(crate::backend::BackendCommand::ContainerFiles { id, path });
                        cx.notify();
                    })),
                ),
        );
        if let Some(err) = &self.container_files_error {
            body = body.child(crate::patterns::inspector::inspector_error_banner(
                theme,
                &crate::i18n::safe_message(&err.message),
            ));
        }
        if !self.container_files_loaded && self.inflight.contains(&ResourceKind::Files) {
            body = body.child(skeleton_table(theme, "files-skeleton", &[180.0, 72.0]));
        } else if self.container_files.is_empty() {
            body = body.child(
                div()
                    .text_color(p.text_secondary)
                    .text_size(px(tokens::SMALL.size))
                    .font_family(UI_FONT)
                    .child(t!("Pasta vazia").to_string()),
            );
        } else {
            body = body.child(crate::patterns::file_browser::file_list(
                theme,
                &self.container_files,
                "",
            ));
        }
        body = body.child(
            div()
                .text_color(p.text_muted)
                .text_size(px(tokens::SMALL.size))
                .font_family(UI_FONT)
                .child(
                    t!(
                        "Upload/download de arquivos em container exigem um backend de arquivos; o V1 mostra a listagem."
                    )
                    .to_string(),
                ),
        );
        body.into_any_element()
    }

    fn render_inspector_json(
        &mut self,
        theme: &Theme,
        container: &ContainerVm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let id = container.id.clone();
        let raw = self
            .container_inspect
            .as_ref()
            .map(|i| i.raw_pretty.clone())
            .unwrap_or_default();
        let body = if raw.is_empty() {
            if self.container_inspect_loading {
                skeleton_table(theme, "json-skeleton", &[240.0])
            } else {
                div()
                    .p(px(tokens::space::XL))
                    .text_color(p.text_secondary)
                    .text_size(px(tokens::SMALL.size))
                    .font_family(UI_FONT)
                    .child(t!("Sem dados de inspect para exibir.").to_string())
                    .into_any_element()
            }
        } else {
            div()
                .id("inspector-json")
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .min_w(px(0.0))
                .overflow_y_scroll()
                .overflow_x_scroll()
                .p(px(tokens::space::LG))
                .bg(theme.code_bg())
                .text_color(p.text_primary)
                .text_size(px(tokens::MONO.size))
                .line_height(px(tokens::MONO.line))
                .font_family(tokens::MONO_FONT)
                .child(raw.clone())
                .into_any_element()
        };
        let id_copy = id.clone();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .child(
                log_toolbar(theme).child(
                    button(
                        theme,
                        "json-copy",
                        t!("Copiar JSON").to_string(),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let raw = this
                            .container_inspect
                            .as_ref()
                            .map(|i| i.raw_pretty.clone())
                            .unwrap_or_else(|| format!("{{\"id\":\"{id_copy}\"}}"));
                        this.copy_to_clipboard("container-json".to_string(), raw, cx);
                    })),
                ),
            )
            .child(body)
            .into_any_element()
    }
}

fn health_label(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "healthy" => t!("Saudável").to_string(),
        "unhealthy" => t!("Não saudável").to_string(),
        "starting" => t!("Iniciando").to_string(),
        other => other.to_string(),
    }
}

fn list_loading(theme: &Theme) -> AnyElement {
    skeleton_table(
        theme,
        "containers-skeleton",
        &[16.0, 160.0, 100.0, 140.0, 80.0, 60.0],
    )
}

fn t_state(state: ContainerState) -> String {
    match state {
        ContainerState::Running => t!("Em execução").to_string(),
        ContainerState::Stopped => t!("Parado").to_string(),
        ContainerState::Paused => t!("Pausado").to_string(),
        ContainerState::Restarting => t!("Reiniciando").to_string(),
        ContainerState::Starting => t!("Iniciando").to_string(),
        ContainerState::Stopping => t!("Parando…").to_string(),
        ContainerState::Created => t!("Criado").to_string(),
        ContainerState::Error => t!("Erro").to_string(),
        ContainerState::Unknown => t!("Desconhecido").to_string(),
    }
}

fn cx_wide_inspector(_theme: &Theme) -> bool {
    false
}

// Usado indiretamente para evitar warning de import não utilizado quando o
// layout wide for ativado por viewport.
#[allow(dead_code)]
fn inspector_width_for(viewport: f32) -> f32 {
    crate::format::inspector_width_for(viewport)
}
