// SPDX-License-Identifier: GPL-3.0-or-later
//! Volumes: lista, criar, remover e prune com confirmação.

use crate::app::{AppModel, ConfirmAction, ContextMenuTarget, DialogState, MenuKind};
use crate::backend::rpc::ResourceKind;
use crate::backend::view_models::VolumeVm;
use crate::components::button::{button, ButtonSize, ButtonVariant};
use crate::components::empty_state::{empty_state, empty_state_compact};
use crate::components::key_value::key_value_row;
use crate::components::segmented::{segment, segmented_bar};
use crate::components::skeleton::skeleton_table;
use crate::components::tooltip::with_tooltip;
use crate::filter::{filter_volumes, UsageFilter};
use crate::format::{format_bytes, format_relative_age};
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
    pub fn render_volumes(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let wide = window.viewport_size().width.as_f32() >= tokens::size::COMPACT_BREAKPOINT;
        let header = page_header(
            theme,
            t!("Volumes").to_string(),
            t!("%{count} volumes", count = self.volumes.len()).to_string(),
            vec![
                button(
                    theme,
                    "volumes-prune",
                    t!("Limpar sem uso…").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Md,
                    !self.volumes.iter().any(|v| v.is_unused()),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let count = this.volumes.iter().filter(|v| v.is_unused()).count();
                    if count > 0 {
                        this.open_confirm(ConfirmAction::PruneVolumes { count }, cx);
                    }
                }))
                .into_any_element(),
                button(
                    theme,
                    "volumes-new",
                    t!("+ Criar volume").to_string(),
                    ButtonVariant::Primary,
                    ButtonSize::Md,
                    false,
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
                }))
                .into_any_element(),
            ],
        );
        let focus = self.search_focus.clone();
        let placeholder = t!("Buscar volumes…").to_string();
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
            "volumes-search",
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
                            "vol-all",
                            t!("Todos").to_string(),
                            Some(self.volumes.len()),
                            self.volume_filter == UsageFilter::All,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.volume_filter = UsageFilter::All;
                            this.volume_sel.clear();
                            cx.notify();
                        })),
                    )
                    .child(
                        segment(
                            theme,
                            "vol-used",
                            t!("Em uso").to_string(),
                            Some(self.volumes.iter().filter(|v| v.in_use()).count()),
                            self.volume_filter == UsageFilter::InUse,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.volume_filter = UsageFilter::InUse;
                            this.volume_sel.clear();
                            cx.notify();
                        })),
                    )
                    .child(
                        segment(
                            theme,
                            "vol-unused",
                            t!("Sem uso").to_string(),
                            Some(self.volumes.iter().filter(|v| v.is_unused()).count()),
                            self.volume_filter == UsageFilter::Unused,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.volume_filter = UsageFilter::Unused;
                            this.volume_sel.clear();
                            cx.notify();
                        })),
                    ),
            )
            .child(spacer())
            .child(toolbar_count(
                theme,
                t!(
                    "%{visible} de %{total} volumes",
                    visible =
                        filter_volumes(&self.volumes, &self.search_query, self.volume_filter).len(),
                    total = self.volumes.len()
                )
                .to_string(),
            ));

        let visible: Vec<VolumeVm> =
            filter_volumes(&self.volumes, &self.search_query, self.volume_filter)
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
                180.0,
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
                &t!("TAMANHO"),
                false,
                96.0,
                true,
            ))
            .child(crate::patterns::resource_list::header_cell(
                theme,
                &t!("USO"),
                true,
                160.0,
                false,
            ))
            .child(div().w(px(48.0)).flex_none());
        table = table.child(head);
        let body: AnyElement = if !self.volumes_loaded
            && self.inflight.contains(&ResourceKind::Volumes)
        {
            skeleton_table(theme, "volumes-skeleton", &[180.0, 72.0, 84.0, 140.0])
        } else if self.volumes.is_empty() {
            empty_state(
                theme,
                t!("Nenhum volume").to_string(),
                t!("Volumes guardam dados que sobrevivem à remoção do container.").to_string(),
            )
            .child(
                button(
                    theme,
                    "empty-create-volume",
                    t!("Criar volume").to_string(),
                    ButtonVariant::Primary,
                    ButtonSize::Md,
                    false,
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
            )
            .into_any_element()
        } else if visible.is_empty() {
            empty_state_compact(
                theme,
                t!("Nenhum volume corresponde aos filtros").to_string(),
                t!("Limpe a busca ou ajuste o filtro.").to_string(),
            )
            .child(
                button(
                    theme,
                    "volumes-clear-filters",
                    t!("Limpar filtros").to_string(),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.search_query.clear();
                    this.volume_filter = UsageFilter::All;
                    this.volume_sel.clear();
                    cx.notify();
                })),
            )
            .into_any_element()
        } else {
            let ids: Vec<String> = visible.iter().map(|v| v.name.clone()).collect();
            let scroll = self.volume_scroll.clone();
            let mut rows = div()
                .id("volumes-list")
                .role(gpui::Role::ListBox)
                .aria_label(t!("Lista de volumes").to_string())
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .track_scroll(&scroll);
            for (idx, volume) in visible.iter().enumerate() {
                let name = volume.name.clone();
                let click_name = name.clone();
                let ctx_name = name.clone();
                let selected = self.volume_sel.is_selected(&name);
                let focused = self.volume_sel.focused == Some(idx);
                let hovered = self.hovered_row.as_deref() == Some(name.as_str());
                let show_actions = selected || focused || hovered;
                let hover_id = name.clone();
                let hover_id_leave = name.clone();
                let ids_for_click = ids.clone();
                let usage = volume_usage(volume);
                let size = volume
                    .size_bytes
                    .map(|b| format_bytes(b, crate::i18n::is_pt_br()))
                    .unwrap_or_else(|| "—".to_string());
                let remove_name = name.clone();
                let mut row = row_frame(
                    theme,
                    ("volume-row", idx),
                    theme.row_h().as_f32(),
                    selected,
                    focused,
                    true,
                )
                .aria_label(format!("{}, {}, {}", name, volume.driver, size))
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
                        .position(|candidate| candidate == &click_name)
                        .unwrap_or(idx);
                    this.volume_sel.click(
                        &click_name,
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
                        this.volume_sel.right_click(&ctx_name, idx);
                        this.open_context_menu(
                            ContextMenuTarget::Volume(ctx_name.clone()),
                            MenuKind::Context,
                            ev.position.x.as_f32(),
                            ev.position.y.as_f32(),
                            cx,
                        );
                    }),
                );
                row = row.child(name_cell(theme, name.clone(), true));
                row = row.child(
                    col_cell(theme, 80.0, false)
                        .text_color(p.text_secondary)
                        .child(volume.driver.clone()),
                );
                row = row.child(col_cell(theme, 96.0, true).text_right().child(size));
                row = row.child(
                    div()
                        .flex_1()
                        .min_w(px(160.0))
                        .text_color(p.text_secondary)
                        .text_size(px(tokens::SMALL.size))
                        .font_family(tokens::MONO_FONT)
                        .truncate()
                        .child(usage),
                );
                if show_actions {
                    row = row.child(with_tooltip(
                        icon_action_button(
                            theme,
                            ("volume-remove", idx),
                            Icon::Trash,
                            t!("Remover volume").to_string(),
                            26.0,
                            ButtonVariant::DangerGhost,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_confirm(
                                ConfirmAction::RemoveVolume {
                                    name: remove_name.clone(),
                                },
                                cx,
                            );
                        })),
                        t!("Remover volume").to_string(),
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
            .volume_sel
            .selected
            .iter()
            .next()
            .and_then(|name| self.volumes.iter().find(|v| &v.name == name).cloned());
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
            if let Some(volume) = selected.clone() {
                content =
                    content.child(self.render_volume_inspector(theme, Some(volume), true, cx));
            }
        } else if wide && crate::app::inspector_visible(self.inspector_open, selected.is_some()) {
            content = content.child(self.render_volume_inspector(theme, selected, false, cx));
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

    fn render_volume_inspector(
        &mut self,
        theme: &Theme,
        selected: Option<VolumeVm>,
        drawer: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let mut panel =
            crate::patterns::inspector::inspector_panel(theme, tokens::size::INSPECTOR, drawer);
        if self.active_panel == crate::app::PanelFocus::Inspector {
            panel = panel.border_l_2().border_color(p.focus_ring);
        }
        let Some(volume) = selected else {
            panel = panel.child(crate::patterns::inspector::inspector_empty_hint(theme));
            return panel.into_any_element();
        };
        let name = volume.name.clone();
        let remove_name = name.clone();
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
                    .child(name.clone()),
            )
            .child(
                icon_action_button(
                    theme,
                    "volume-inspector-close",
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
            .child(key_value_row(theme, &t!("Driver"), &volume.driver, false))
            .child(key_value_row(
                theme,
                &t!("Tamanho"),
                &volume
                    .size_bytes
                    .map(|b| format_bytes(b, crate::i18n::is_pt_br()))
                    .unwrap_or_else(|| "—".to_string()),
                true,
            ))
            .child(key_value_row(
                theme,
                &t!("Criado"),
                &format_relative_age(volume.created_at, self.now, crate::i18n::is_pt_br()),
                false,
            ))
            .child(key_value_row(
                theme,
                &t!("Em uso por"),
                &volume_usage(&volume),
                true,
            ))
            .when_some(volume.mountpoint.clone(), |el, mountpoint| {
                el.child(crate::components::key_value::key_value_wrap(
                    theme,
                    &t!("Mountpoint"),
                    mountpoint,
                ))
            })
            .child(
                button(
                    theme,
                    "volume-inspector-remove",
                    t!("Remover volume").to_string(),
                    ButtonVariant::DangerGhost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_confirm(
                        ConfirmAction::RemoveVolume {
                            name: remove_name.clone(),
                        },
                        cx,
                    );
                })),
            );
        panel = panel.child(header).child(body);
        panel.into_any_element()
    }
}

fn volume_usage(volume: &VolumeVm) -> String {
    if !volume.usage_known {
        return t!("Uso desconhecido").to_string();
    }
    let containers = &volume.containers;
    if containers.is_empty() {
        return match volume.links {
            0 => "—".to_string(),
            1 => t!("1 container").to_string(),
            n => t!("%{count} containers", count = n).to_string(),
        };
    }
    match containers.len() {
        1 => t!("1 container: %{names}", names = containers.join(", ")).to_string(),
        n => t!(
            "%{count} containers: %{names}",
            count = n,
            names = containers.join(", ")
        )
        .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_usage_pluralizes() {
        let _guard = crate::i18n::locale_guard();
        crate::i18n::set_locale("pt-BR");
        let volume = |containers: &[&str], links: usize, usage_known: bool| VolumeVm {
            name: "v".into(),
            driver: "local".into(),
            size_bytes: None,
            mountpoint: None,
            containers: containers.iter().map(|s| (*s).to_string()).collect(),
            links,
            usage_known,
            created_at: None,
        };
        assert_eq!(volume_usage(&volume(&[], 0, true)), "—");
        assert_eq!(volume_usage(&volume(&[], 2, true)), "2 containers");
        assert_eq!(volume_usage(&volume(&["api"], 0, true)), "1 container: api");
        assert_eq!(
            volume_usage(&volume(&["api", "db"], 0, true)),
            "2 containers: api, db"
        );
        assert_eq!(
            volume_usage(&volume(&[], 0, false)),
            "Uso desconhecido",
            "uso desconhecido não pode mostrar '—'"
        );
        crate::i18n::set_locale("en-US");
        assert_eq!(volume_usage(&volume(&[], 0, false)), "Unknown usage");
        crate::i18n::set_locale("pt-BR");
    }
}
