// SPDX-License-Identifier: GPL-3.0-or-later
//! Redes: lista, criar com validação de CIDR/gateway, remover (bloqueado se
//! em uso com orientação para ver containers).

use crate::app::{AppModel, ConfirmAction, ContextMenuTarget, DialogState, MenuKind, Route};
use crate::backend::rpc::ResourceKind;
use crate::backend::view_models::NetworkVm;
use crate::components::badge::{badge, BadgeKind};
use crate::components::button::{button, ButtonSize, ButtonVariant};
use crate::components::empty_state::{empty_state, empty_state_compact};
use crate::components::key_value::key_value_row;
use crate::components::segmented::{segment, segmented_bar};
use crate::components::skeleton::skeleton_table;
use crate::components::tooltip::with_tooltip;
use crate::filter::{filter_networks, NetworkFilter};
use crate::format::short_id;
use crate::icons::{icon_action_button, Icon};
use crate::patterns::page_header::page_header;
use crate::patterns::resource_row::{col_cell, name_cell, row_frame};
use crate::patterns::toolbar::{spacer, toolbar, toolbar_count};
use crate::theme::tokens::{self, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, MouseButton, Window};
use rust_i18n::t;

impl AppModel {
    pub fn render_networks(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let wide = window.viewport_size().width.as_f32() >= tokens::size::COMPACT_BREAKPOINT;
        let header = page_header(
            theme,
            t!("Redes").to_string(),
            t!("%{count} redes", count = self.networks.len()).to_string(),
            vec![button(
                theme,
                "networks-new",
                t!("+ Criar rede").to_string(),
                ButtonVariant::Primary,
                ButtonSize::Md,
                false,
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
            }))
            .into_any_element()],
        );
        let focus = self.search_focus.clone();
        let placeholder = t!("Buscar redes…").to_string();
        let on_clear = crate::patterns::listener_cb(cx, |this, _, _, cx| {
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
            "networks-search",
            &self.search_query,
            &placeholder,
            &focus,
            Some(on_clear),
            Some(on_focus),
        )
        .on_key_down(cx.listener(|this, ev, window, cx| this.on_search_key(ev, window, cx)));
        let bar = toolbar(theme)
            .child(search)
            .child(
                segmented_bar(theme)
                    .child(
                        segment(
                            theme,
                            "net-all",
                            t!("Todas").to_string(),
                            Some(self.networks.len()),
                            self.network_filter == NetworkFilter::All,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.network_filter = NetworkFilter::All;
                            this.network_sel.clear();
                            cx.notify();
                        })),
                    )
                    .child(
                        segment(
                            theme,
                            "net-used",
                            t!("Em uso").to_string(),
                            Some(self.networks.iter().filter(|n| n.in_use()).count()),
                            self.network_filter == NetworkFilter::InUse,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.network_filter = NetworkFilter::InUse;
                            this.network_sel.clear();
                            cx.notify();
                        })),
                    )
                    .child(
                        segment(
                            theme,
                            "net-default",
                            t!("Padrão").to_string(),
                            Some(self.networks.iter().filter(|n| n.is_default).count()),
                            self.network_filter == NetworkFilter::Default,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.network_filter = NetworkFilter::Default;
                            this.network_sel.clear();
                            cx.notify();
                        })),
                    ),
            )
            .child(spacer())
            .child(toolbar_count(
                theme,
                t!(
                    "%{visible} de %{total} redes",
                    visible =
                        filter_networks(&self.networks, &self.search_query, self.network_filter)
                            .len(),
                    total = self.networks.len()
                )
                .to_string(),
            ));

        let visible: Vec<NetworkVm> =
            filter_networks(&self.networks, &self.search_query, self.network_filter)
                .into_iter()
                .cloned()
                .collect();
        let mut table = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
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
                &t!("DRIVER"),
                false,
                80.0,
                false,
            ))
            .child(crate::patterns::resource_list::header_cell(
                theme,
                &t!("SUBNET"),
                false,
                140.0,
                true,
            ))
            .child(crate::patterns::resource_list::header_cell(
                theme,
                &t!("CONTAINERS"),
                true,
                140.0,
                false,
            ))
            .child(div().w(px(48.0)).flex_none());
        table = table.child(head);
        let body: AnyElement = if !self.networks_loaded
            && self.inflight.contains(&ResourceKind::Networks)
        {
            skeleton_table(theme, "networks-skeleton", &[160.0, 72.0, 120.0, 140.0])
        } else if self.networks.is_empty() {
            empty_state(
                theme,
                t!("Nenhuma rede personalizada").to_string(),
                t!("Redes isolam grupos de containers. A rede padrão já existe.").to_string(),
            )
            .child(
                button(
                    theme,
                    "empty-create-network",
                    t!("Criar rede").to_string(),
                    ButtonVariant::Primary,
                    ButtonSize::Md,
                    false,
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
            )
            .into_any_element()
        } else if visible.is_empty() {
            empty_state_compact(
                theme,
                t!("Nenhuma rede corresponde aos filtros").to_string(),
                t!("Limpe a busca ou ajuste o filtro.").to_string(),
            )
            .child(
                button(
                    theme,
                    "networks-clear-filters",
                    t!("Limpar filtros").to_string(),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.search_query.clear();
                    this.network_filter = NetworkFilter::All;
                    this.network_sel.clear();
                    cx.notify();
                })),
            )
            .into_any_element()
        } else {
            let ids: Vec<String> = visible.iter().map(|n| n.id.clone()).collect();
            let scroll = self.network_scroll.clone();
            let mut rows = div()
                .id("networks-list")
                .role(gpui::Role::ListBox)
                .aria_label(t!("Lista de redes").to_string())
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .track_scroll(&scroll);
            for (idx, network) in visible.iter().enumerate() {
                let id = network.id.clone();
                let click_id = id.clone();
                let ctx_id = id.clone();
                let selected = self.network_sel.is_selected(&id);
                let focused = self.network_sel.focused == Some(idx);
                let hovered = self.hovered_row.as_deref() == Some(id.as_str());
                let show_actions = !network.is_default && (selected || focused || hovered);
                let hover_id = id.clone();
                let hover_id_leave = id.clone();
                let ids_for_click = ids.clone();
                let remove_net = network.clone();
                let containers = if network.connected_count() == 0 {
                    "—".to_string()
                } else if network.containers.is_empty() {
                    network.connected_count().to_string()
                } else {
                    format!(
                        "{} ({})",
                        network.connected_count(),
                        network.containers.join(", ")
                    )
                };
                let subnet = network.subnet.clone().unwrap_or_else(|| "—".to_string());
                let mut row = row_frame(
                    theme,
                    ("network-row", idx),
                    theme.row_h().as_f32(),
                    selected,
                    focused,
                    true,
                )
                .aria_label(format!(
                    "{}, {}, {}, {}",
                    network.name, network.driver, subnet, containers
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
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                    let mods = ev.modifiers();
                    let index = ids_for_click
                        .iter()
                        .position(|candidate| candidate == &click_id)
                        .unwrap_or(idx);
                    this.network_sel.click(
                        &click_id,
                        index,
                        &ids_for_click,
                        mods.control || mods.platform,
                        mods.shift,
                    );
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        this.network_sel.right_click(&ctx_id, idx);
                        this.open_context_menu(
                            ContextMenuTarget::Network(ctx_id.clone()),
                            MenuKind::Context,
                            ev.position.x.as_f32(),
                            ev.position.y.as_f32(),
                            cx,
                        );
                    }),
                );
                row = row.child(
                    div()
                        .flex_1()
                        .min_w(px(160.0))
                        .flex()
                        .items_center()
                        .gap(px(tokens::space::MD))
                        .child(name_cell(theme, network.name.clone(), true))
                        .when(network.is_default, |el| {
                            el.child(badge(theme, "padrão", BadgeKind::Neutral))
                        }),
                );
                row = row.child(
                    col_cell(theme, 80.0, false)
                        .text_color(p.text_secondary)
                        .child(network.driver.clone()),
                );
                row = row.child(
                    col_cell(theme, 140.0, true)
                        .text_color(p.text_secondary)
                        .child(subnet),
                );
                row = row.child(
                    col_cell(theme, 140.0, true)
                        .text_color(p.text_secondary)
                        .child(containers),
                );
                if show_actions {
                    row = row.child(with_tooltip(
                        icon_action_button(
                            theme,
                            ("network-remove", idx),
                            Icon::Trash,
                            t!("Remover rede").to_string(),
                            26.0,
                            ButtonVariant::DangerGhost,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_confirm(
                                ConfirmAction::RemoveNetwork {
                                    id: remove_net.id.clone(),
                                    name: remove_net.name.clone(),
                                    in_use: remove_net.in_use(),
                                    containers: remove_net.connected_count(),
                                },
                                cx,
                            );
                        })),
                        t!("Remover rede").to_string(),
                    ));
                } else {
                    row = row.child(div().w(px(48.0)).flex_none());
                }
                rows = rows.child(row);
            }
            rows.into_any_element()
        };
        table = table.child(body);

        let selected = self
            .network_sel
            .selected
            .iter()
            .next()
            .and_then(|id| self.networks.iter().find(|n| &n.id == id).cloned());
        let mut content = div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .overflow_hidden()
            .child(table);
        if !wide && self.inspector_open {
            if let Some(network) = selected.clone() {
                content =
                    content.child(self.render_network_inspector(theme, Some(network), true, cx));
            }
        } else if wide && crate::app::inspector_visible(self.inspector_open, selected.is_some()) {
            content = content.child(self.render_network_inspector(theme, selected, false, cx));
        }

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(bar)
            .child(content)
            .into_any_element()
    }

    fn render_network_inspector(
        &mut self,
        theme: &Theme,
        selected: Option<NetworkVm>,
        drawer: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let mut panel =
            crate::patterns::inspector::inspector_panel(theme, tokens::size::INSPECTOR, drawer);
        if self.active_panel == crate::app::PanelFocus::Inspector {
            panel = panel.border_l_2().border_color(p.focus_ring);
        }
        let Some(network) = selected else {
            panel = panel.child(crate::patterns::inspector::inspector_empty_hint(theme));
            return panel.into_any_element();
        };
        let remove_net = network.clone();
        let first = network.containers.first().cloned();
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
                    .min_w(px(0.0))
                    .text_color(p.text_primary)
                    .text_size(px(tokens::TITLE_CARD.size))
                    .font_weight(tokens::TITLE_CARD.weight)
                    .font_family(UI_FONT)
                    .truncate()
                    .child(network.name.clone()),
            )
            .child(
                icon_action_button(
                    theme,
                    "network-inspector-close",
                    Icon::X,
                    t!("Fechar inspetor").to_string(),
                    28.0,
                    ButtonVariant::Ghost,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.inspector_open = false;
                    cx.notify();
                })),
            );
        let mut body = crate::patterns::inspector::inspector_body(theme);
        body = body
            .child(key_value_row(
                theme,
                &t!("ID"),
                &short_id(&network.id),
                true,
            ))
            .child(key_value_row(theme, &t!("Driver"), &network.driver, false))
            .child(key_value_row(
                theme,
                &t!("Subnet"),
                &network.subnet.clone().unwrap_or_else(|| "—".to_string()),
                true,
            ))
            .child(key_value_row(
                theme,
                &t!("Gateway"),
                &network.gateway.clone().unwrap_or_else(|| "—".to_string()),
                true,
            ))
            .child(key_value_row(
                theme,
                &t!("Containers"),
                &if network.containers.is_empty() {
                    if network.connected_count() > 0 {
                        network.connected_count().to_string()
                    } else {
                        "—".to_string()
                    }
                } else {
                    network.containers.join(", ")
                },
                true,
            ));
        if network.is_default {
            body = body.child(
                div()
                    .px(px(tokens::space::LG))
                    .py(px(tokens::space::MD))
                    .rounded(px(tokens::radius::SM))
                    .bg(p.info_soft)
                    .text_color(p.info_text)
                    .text_size(px(tokens::SMALL.size))
                    .font_family(UI_FONT)
                    .child(t!("Rede padrão não pode ser removida.").to_string()),
            );
        }
        if network.in_use() {
            body = body.child(
                div()
                    .px(px(tokens::space::LG))
                    .py(px(tokens::space::MD))
                    .rounded(px(tokens::radius::SM))
                    .bg(p.warning_soft)
                    .text_color(p.warning_text)
                    .text_size(px(tokens::SMALL.size))
                    .font_family(UI_FONT)
                    .child(
                        t!(
                            "%{count} containers conectados: remova a rede somente depois de desconectá-los.",
                            count = network.connected_count()
                        )
                        .to_string(),
                    ),
            );
        }
        let mut actions = div().flex().items_center().gap(px(tokens::space::MD));
        if let Some(first) = first {
            actions = actions.child(
                button(
                    theme,
                    "network-view-containers",
                    t!("Ver containers").to_string(),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.search_query = first.clone();
                    this.navigate(Route::Containers, cx);
                    cx.notify();
                })),
            );
        }
        if !network.is_default {
            actions = actions.child(
                button(
                    theme,
                    "network-inspector-remove",
                    t!("Remover rede").to_string(),
                    ButtonVariant::DangerGhost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let net = remove_net.clone();
                    let in_use = net.in_use();
                    let containers = net.connected_count();
                    this.open_confirm(
                        ConfirmAction::RemoveNetwork {
                            id: net.id,
                            name: net.name,
                            in_use,
                            containers,
                        },
                        cx,
                    );
                })),
            );
        }
        body = body.child(actions);
        panel = panel.child(header).child(body);
        panel.into_any_element()
    }
}
