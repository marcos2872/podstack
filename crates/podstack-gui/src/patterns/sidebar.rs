// SPDX-License-Identifier: GPL-3.0-or-later
//! Sidebar (§4.2): 224 px / rail 56 px, grupos WORKSPACE e AGENTES, rodapé
//! com cápsula do engine, Configurações e recolher.

use crate::app::{engine_summary, AppModel, Route};
use crate::components::badge::{badge, badge_max_count, BadgeKind};
use crate::components::focus_ring_visible_inner;
use crate::components::tooltip::with_tooltip;
use crate::icons::{icon, Icon};
use crate::patterns::app_shell::status_bar_state;
use crate::theme::tokens::{self, radius, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, SharedString, Window};
use rust_i18n::t;

/// Itens de recursos (e Agentes) exigem daemon; offline ficam desabilitados
/// visualmente e fora da ordem de foco/clique. Home/Settings seguem acessíveis.
pub fn nav_item_disabled(offline: bool, route: &Route) -> bool {
    offline && route.requires_daemon()
}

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
        let offline = self.daemon.is_offline();
        let status = status_bar_state(offline, rail, false, pending, false);
        let counts = (
            self.containers.len(),
            self.images.len(),
            self.volumes.len(),
            self.networks.len(),
            self.machines.len(),
        );
        let focus = p.focus_ring;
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

        let offline_tip = t!("Recursos indisponíveis enquanto o daemon está offline").to_string();
        let items: [(Route, &'static str, Icon, String, Option<usize>); 6] = [
            (
                Route::Home,
                "home",
                Icon::Home,
                t!("Início").to_string(),
                None,
            ),
            (
                Route::Containers,
                "containers",
                Icon::Containers,
                t!("Containers").to_string(),
                Some(counts.0),
            ),
            (
                Route::Images,
                "images",
                Icon::Images,
                t!("Imagens").to_string(),
                Some(counts.1),
            ),
            (
                Route::Volumes,
                "volumes",
                Icon::Volumes,
                t!("Volumes").to_string(),
                Some(counts.2),
            ),
            (
                Route::Networks,
                "networks",
                Icon::Networks,
                t!("Redes").to_string(),
                Some(counts.3),
            ),
            (
                Route::Machines,
                "machines",
                Icon::Machines,
                t!("Máquinas").to_string(),
                Some(counts.4),
            ),
        ];
        for (route, slug, icon_kind, label, count) in items {
            let disabled = nav_item_disabled(offline, &route);
            let selected = !disabled
                && match &route {
                    Route::Home => active == Some(1),
                    Route::Containers => active == Some(2),
                    Route::Images => active == Some(3),
                    Route::Volumes => active == Some(4),
                    Route::Networks => active == Some(5),
                    Route::Machines => active == Some(6),
                    _ => false,
                };
            let icon_color = if disabled {
                p.text_disabled
            } else if selected {
                p.accent_text
            } else {
                p.text_secondary
            };
            let mut item = div()
                .id(SharedString::from(format!("nav-{slug}")))
                .role(gpui::Role::Button)
                .aria_label(label.clone())
                .aria_selected(selected)
                .when(disabled, |el| el.aria_description(offline_tip.clone()))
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
                .text_color(if disabled {
                    p.text_disabled
                } else if selected {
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
                                .child(icon(icon_kind, size::ICON_NAV, icon_color)),
                        )
                        .when(!rail, |el| el.child(label.clone())),
                );
            if !disabled {
                item = item
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(focus_ring_visible_inner(focus))
                    .when(!selected, move |el| {
                        el.hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navigate(route.clone(), cx);
                    }));
            }
            if !rail && status.show_counts && !disabled {
                if let Some(count) = count {
                    item = item.child(
                        div()
                            .text_color(if selected {
                                p.text_secondary
                            } else {
                                p.text_muted
                            })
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
            let tip = if disabled {
                format!("{label} · {offline_tip}")
            } else {
                label.clone()
            };
            if rail || disabled {
                item = with_tooltip(item, tip);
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
        let agents_label = t!("Agentes").to_string();
        let agents_disabled = offline;
        let agents_selected = !agents_disabled && active == Some(7);
        let agents_icon_color = if agents_disabled {
            p.text_disabled
        } else if agents_selected {
            p.accent_text
        } else {
            p.text_secondary
        };
        let mut agents_item = div()
            .id("nav-agents")
            .role(gpui::Role::Button)
            .aria_label(agents_label.clone())
            .aria_selected(agents_selected)
            .when(agents_disabled, |el| {
                el.aria_description(offline_tip.clone())
            })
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
            .text_color(if agents_disabled {
                p.text_disabled
            } else if agents_selected {
                p.accent_text
            } else {
                p.text_secondary
            })
            .text_size(px(tokens::BODY_MEDIUM.size))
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
                            .child(icon(Icon::Agents, size::ICON_NAV, agents_icon_color)),
                    )
                    .when(!rail, |el| el.child(agents_label.clone())),
            );
        if !agents_disabled {
            agents_item = agents_item
                .cursor_pointer()
                .focusable()
                .tab_stop(true)
                .focus_visible(focus_ring_visible_inner(focus))
                .when(!agents_selected, move |el| {
                    el.hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
                })
                .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Agents, cx)));
        }
        if status.show_pending && !agents_disabled {
            agents_item =
                agents_item.child(badge(theme, badge_max_count(pending), BadgeKind::Warning));
        }
        let agents_tip = if agents_disabled {
            format!("{agents_label} · {offline_tip}")
        } else {
            agents_label.clone()
        };
        if rail || agents_disabled {
            agents_item = with_tooltip(agents_item, agents_tip);
        }
        col = col.child(agents_item);
        col = col.child(div().flex_1().min_h(px(0.0)));

        // Rodapé: cápsula do engine + Configurações + recolher
        let (engine_main, engine_suffix) = engine_summary(&self.daemon);
        let engine_text = format!("{engine_main}{engine_suffix}");
        let (engine_line1, engine_line2) = engine_capsule_lines(&engine_main, &engine_suffix);
        let dot_color = if offline {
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
            let mut engine_col = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(tokens::SMALL.size))
                .line_height(px(tokens::SMALL.line))
                .font_family(tokens::MONO_FONT)
                .child(
                    div()
                        .truncate()
                        .text_color(p.text_secondary)
                        .child(engine_line1),
                );
            if !engine_line2.is_empty() {
                engine_col = engine_col.child(
                    div()
                        .whitespace_normal()
                        .text_color(p.text_muted)
                        .child(engine_line2),
                );
            }
            let engine_row = div()
                .id("engine-summary")
                .role(gpui::Role::Status)
                .aria_label(engine_text.clone())
                .flex()
                .items_center()
                .gap(px(tokens::space::SM))
                .px(px(tokens::space::XS))
                .child(div().flex_none().size(px(8.0)).rounded_full().bg(dot_color))
                .child(engine_col);
            footer = footer.child(with_tooltip(engine_row, engine_text));
        }
        let mut settings_btn = div()
            .id("nav-settings")
            .role(gpui::Role::Button)
            .aria_label(t!("Configurações").to_string())
            .aria_selected(self.route == Route::Settings)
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
            .focusable()
            .tab_stop(true)
            .focus_visible(focus_ring_visible_inner(focus))
            .when(self.route != Route::Settings, move |el| {
                el.hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
            })
            .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Settings, cx)))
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
                            .child(icon(
                                Icon::Settings,
                                size::ICON_NAV,
                                if self.route == Route::Settings {
                                    p.accent_text
                                } else {
                                    p.text_secondary
                                },
                            )),
                    )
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
            .focusable()
            .tab_stop(true)
            .focus_visible(focus_ring_visible_inner(focus))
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
            .child(icon(
                if rail {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronLeft
                },
                size::ICON,
                p.text_secondary,
            ))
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

/// Divide o resumo do engine em duas linhas legíveis na sidebar de 224 px:
/// ex. `("Podman 0.2.0-dev · rootless", "")` → `("Podman 0.2.0-dev", "rootless")`.
pub fn engine_capsule_lines(engine_main: &str, engine_suffix: &str) -> (String, String) {
    let (head, tail) = match engine_main.split_once(" · ") {
        Some((head, tail)) => (head, Some(tail)),
        None => (engine_main, None),
    };
    let second = match (tail, engine_suffix.is_empty()) {
        (Some(tail), true) => tail.to_string(),
        (Some(tail), false) => format!("{tail}{engine_suffix}"),
        (None, true) => String::new(),
        (None, false) => engine_suffix.trim_start_matches(" · ").to_string(),
    };
    (head.to_string(), second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_capsule_splits_version_and_mode() {
        assert_eq!(
            engine_capsule_lines("Podman 0.2.0-dev · rootless", ""),
            ("Podman 0.2.0-dev".to_string(), "rootless".to_string())
        );
        assert_eq!(
            engine_capsule_lines("Podman 5.8 · rootful", " · aguardando engine"),
            (
                "Podman 5.8".to_string(),
                "rootful · aguardando engine".to_string()
            )
        );
        assert_eq!(
            engine_capsule_lines("Daemon offline", ""),
            ("Daemon offline".to_string(), String::new())
        );
        assert_eq!(
            engine_capsule_lines("Conectando ao daemon…", ""),
            ("Conectando ao daemon…".to_string(), String::new())
        );
    }

    #[test]
    fn offline_disables_resource_nav_but_keeps_home_settings() {
        assert!(!nav_item_disabled(true, &Route::Home));
        assert!(!nav_item_disabled(true, &Route::Settings));
        for route in [
            Route::Containers,
            Route::Images,
            Route::Volumes,
            Route::Networks,
            Route::Machines,
            Route::Agents,
        ] {
            assert!(
                nav_item_disabled(true, &route),
                "{route:?} deve ficar desabilitada offline"
            );
            assert!(!nav_item_disabled(false, &route));
        }
        assert!(nav_item_disabled(true, &Route::MachineDetail("m".into())));
    }
}
