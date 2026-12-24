// SPDX-License-Identifier: GPL-3.0-or-later
//! Sidebar (§4.2): 224 px / rail 56 px, grupos WORKSPACE e AGENTES, rodapé
//! com cápsula do engine, Configurações e recolher.

use crate::app::{engine_summary, AppModel, Route};
use crate::components::badge::{badge, badge_max_count, BadgeKind};
use crate::components::tooltip::with_tooltip;
use crate::theme::tokens::{self, radius, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, SharedString, Window};
use rust_i18n::t;

impl AppModel {
    pub fn render_sidebar(
        &mut self,
        theme: &Theme,
        rail: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let width = if rail { size::RAIL } else { size::SIDEBAR };
        let active = self.route.nav_index();
        let pending = self.approvals.len();
        let counts = (
            self.containers.len(),
            self.images.len(),
            self.volumes.len(),
            self.networks.len(),
            self.machines.len(),
        );
        let mut col = div()
            .id("sidebar")
            .role(gpui::Role::Navigation)
            .aria_label(t!("Navegação principal").to_string())
            .flex()
            .flex_col()
            .flex_none()
            .w(px(width))
            .h_full()
            .border_r_1()
            .border_color(p.border_subtle)
            .bg(p.bg_canvas)
            .text_color(p.text_primary)
            .font_family(UI_FONT);

        // Marca
        col = col.child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens::space::MD))
                .h(px(size::HEADER))
                .px(px(if rail {
                    tokens::space::MD
                } else {
                    tokens::space::LG
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(24.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(20.0))
                                .h(px(12.0))
                                .rounded(px(radius::PILL))
                                .bg(p.accent_strong)
                                .child(
                                    div()
                                        .w(px(5.0))
                                        .h(px(5.0))
                                        .rounded_full()
                                        .bg(p.text_on_accent),
                                ),
                        ),
                )
                .when(!rail, |el| {
                    el.child(
                        div()
                            .text_size(px(tokens::TITLE_CARD.size))
                            .font_weight(tokens::TITLE_CARD.weight)
                            .child("PodStack"),
                    )
                }),
        );

        if !rail {
            col = col.child(
                div()
                    .px(px(tokens::space::LG))
                    .pt(px(tokens::space::LG))
                    .pb(px(tokens::space::SM))
                    .text_color(p.text_muted)
                    .text_size(px(tokens::LABEL.size))
                    .font_weight(tokens::LABEL.weight)
                    .child(t!("WORKSPACE").to_string()),
            );
        }

        let items: [(Option<usize>, &'static str, &'static str, Option<usize>); 6] = [
            (Some(1), "⌂", "Início", None),
            (Some(2), "▤", "Containers", Some(counts.0)),
            (Some(3), "◈", "Imagens", Some(counts.1)),
            (Some(4), "◫", "Volumes", Some(counts.2)),
            (Some(5), "⇄", "Redes", Some(counts.3)),
            (Some(6), "▣", "Máquinas", Some(counts.4)),
        ];
        for (idx, glyph, label, count) in items {
            let route = match idx {
                Some(1) => Route::Home,
                Some(2) => Route::Containers,
                Some(3) => Route::Images,
                Some(4) => Route::Volumes,
                Some(5) => Route::Networks,
                _ => Route::Machines,
            };
            let selected = active == idx;
            let mut item = div()
                .id(SharedString::from(format!("nav-{label}")))
                .role(gpui::Role::Button)
                .aria_label(label.to_string())
                .aria_selected(selected)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(tokens::space::MD))
                .h(theme.nav_item_h())
                .mx(px(tokens::space::MD))
                .px(px(if rail {
                    tokens::space::MD
                } else {
                    tokens::space::LG
                }))
                .rounded(px(radius::SM))
                .bg(if selected {
                    p.bg_selection
                } else {
                    p.bg_canvas
                })
                .text_color(if selected {
                    p.accent_text
                } else {
                    p.text_secondary
                })
                .text_size(px(tokens::BODY_MEDIUM.size))
                .font_weight(if selected {
                    tokens::BODY_MEDIUM.weight
                } else {
                    tokens::BODY.weight
                })
                .cursor_pointer()
                .hover(move |s| s.bg(p.bg_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.navigate(route.clone(), cx);
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(if rail { px(0.0).as_f32() } else { 10.0 }))
                        .child(
                            div()
                                .w(px(size::ICON_NAV))
                                .flex()
                                .justify_center()
                                .text_size(px(size::ICON_NAV))
                                .child(glyph),
                        )
                        .when(!rail, |el| el.child(label)),
                );
            if !rail {
                if let Some(count) = count {
                    item = item.child(
                        div()
                            .text_color(p.text_muted)
                            .text_size(px(11.5))
                            .font_family(tokens::MONO_FONT)
                            .child(if count > 99 {
                                "99+".to_string()
                            } else {
                                count.to_string()
                            }),
                    );
                }
            }
            if rail {
                item = with_tooltip(item, label.to_string());
            }
            col = col.child(item);
        }

        if !rail {
            col = col.child(
                div()
                    .px(px(tokens::space::LG))
                    .pt(px(tokens::space::XL))
                    .pb(px(tokens::space::SM))
                    .text_color(p.text_muted)
                    .text_size(px(tokens::LABEL.size))
                    .font_weight(tokens::LABEL.weight)
                    .child(t!("AGENTES").to_string()),
            );
        }
        let agents_selected = active == Some(7);
        let mut agents_item = div()
            .id("nav-agents")
            .role(gpui::Role::Button)
            .aria_label(t!("Agentes").to_string())
            .aria_selected(agents_selected)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(tokens::space::MD))
            .h(theme.nav_item_h())
            .mx(px(tokens::space::MD))
            .px(px(if rail {
                tokens::space::MD
            } else {
                tokens::space::LG
            }))
            .rounded(px(radius::SM))
            .bg(if agents_selected {
                p.bg_selection
            } else {
                p.bg_canvas
            })
            .text_color(if agents_selected {
                p.accent_text
            } else {
                p.text_secondary
            })
            .text_size(px(tokens::BODY_MEDIUM.size))
            .cursor_pointer()
            .hover(move |s| s.bg(p.bg_hover))
            .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Agents, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(if rail { 0.0 } else { 10.0 }))
                    .child(
                        div()
                            .w(px(size::ICON_NAV))
                            .flex()
                            .justify_center()
                            .text_size(px(size::ICON_NAV))
                            .child("✦"),
                    )
                    .when(!rail, |el| el.child(t!("Agentes").to_string())),
            );
        if pending > 0 {
            agents_item =
                agents_item.child(badge(theme, badge_max_count(pending), BadgeKind::Warning));
        }
        if rail {
            agents_item = with_tooltip(
                agents_item,
                t!("%{count} aprovações pendentes", count = pending).to_string(),
            );
        }
        col = col.child(agents_item);
        col = col.child(div().flex_1().min_h(px(0.0)));

        // Rodapé: cápsula do engine + Configurações + recolher
        let (engine_main, _engine_suffix) = engine_summary(&self.daemon);
        let dot_color = if self.daemon.is_offline() {
            p.danger_fg
        } else if self.daemon.is_online() {
            p.running
        } else {
            p.warning_fg
        };
        let mut footer = div()
            .flex()
            .flex_col()
            .gap(px(tokens::space::SM))
            .p(px(tokens::space::MD))
            .border_t_1()
            .border_color(p.border_subtle);
        if !rail {
            footer = footer.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::SM))
                    .px(px(tokens::space::XS))
                    .child(div().size(px(8.0)).rounded_full().bg(dot_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .truncate()
                            .text_size(px(tokens::SMALL.size))
                            .font_family(tokens::MONO_FONT)
                            .text_color(p.text_secondary)
                            .child(engine_main),
                    ),
            );
        }
        let mut settings_btn = div()
            .id("nav-settings")
            .role(gpui::Role::Button)
            .aria_label(t!("Configurações").to_string())
            .flex()
            .items_center()
            .justify_between()
            .h(px(theme.nav_item_h().as_f32()))
            .px(px(if rail {
                tokens::space::MD
            } else {
                tokens::space::LG
            }))
            .rounded(px(radius::SM))
            .bg(if self.route == Route::Settings {
                p.bg_selection
            } else {
                p.bg_canvas
            })
            .text_color(if self.route == Route::Settings {
                p.accent_text
            } else {
                p.text_secondary
            })
            .text_size(px(tokens::BODY_MEDIUM.size))
            .cursor_pointer()
            .hover(move |s| s.bg(p.bg_hover))
            .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Settings, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(if rail { 0.0 } else { 10.0 }))
                    .child("⚙")
                    .when(!rail, |el| el.child(t!("Configurações").to_string())),
            );
        if rail {
            settings_btn = with_tooltip(settings_btn, t!("Configurações").to_string());
        }
        footer = footer.child(settings_btn);
        let collapse_label = if rail {
            t!("Expandir barra lateral")
        } else {
            t!("Recolher barra lateral")
        };
        let mut collapse = div()
            .id("sidebar-toggle")
            .role(gpui::Role::Button)
            .aria_label(collapse_label.to_string())
            .aria_keyshortcuts("Ctrl+B")
            .flex()
            .items_center()
            .gap(px(tokens::space::MD))
            .h(px(theme.nav_item_h().as_f32()))
            .px(px(if rail {
                tokens::space::MD
            } else {
                tokens::space::LG
            }))
            .rounded(px(radius::SM))
            .text_color(p.text_secondary)
            .text_size(px(tokens::SMALL.size))
            .cursor_pointer()
            .hover(move |s| s.bg(p.bg_hover))
            .on_click(cx.listener(|this, _, window, cx| {
                let compact =
                    window.viewport_size().width.as_f32() < tokens::size::COMPACT_BREAKPOINT;
                if compact {
                    this.compact_expanded = !this.compact_expanded;
                } else {
                    this.sidebar_collapsed = !this.sidebar_collapsed;
                }
                cx.notify();
            }))
            .child(if rail { "»" } else { "«" })
            .when(!rail, |el| el.child(collapse_label.to_string()));
        if rail {
            collapse = with_tooltip(collapse, collapse_label.to_string());
        }
        footer = footer.child(collapse);
        col = col.child(footer);
        let _ = window;
        col.into_any_element()
    }
}
