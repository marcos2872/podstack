// SPDX-License-Identifier: GPL-3.0-or-later
//! Configurações (`/settings`): nav vertical de categorias (200 px) +
//! conteúdo com largura máxima 760 px, aplicação imediata e busca global.

use crate::app::AppModel;
use crate::backend::view_models::{SettingKind, SettingVm, SettingsCategory};
use crate::components::badge::{badge, BadgeKind};
use crate::components::button::{button, ButtonSize, ButtonVariant};
use crate::components::empty_state::empty_state_compact;
use crate::components::segmented::{segment, segmented_bar};
use crate::components::switch::switch;
use crate::theme::tokens::{self, radius, size, UI_FONT};
use crate::theme::Theme;
use crate::theme::{Density, ThemeMode};
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, Window};
use rust_i18n::t;

impl AppModel {
    pub fn render_settings(
        &mut self,
        theme: &Theme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let focus = self.search_focus.clone();
        let placeholder = t!("Buscar configurações…").to_string();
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
            "settings-search",
            &self.search_query,
            &placeholder,
            &focus,
            Some(on_clear),
            Some(on_focus),
        )
        .on_key_down(cx.listener(|this, ev, window, cx| this.on_search_key(ev, window, cx)));

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(tokens::space::XL))
            .h(px(size::HEADER))
            .flex_none()
            .px(px(tokens::space::XXL))
            .border_b_1()
            .border_color(p.border_subtle)
            .bg(p.bg_canvas)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(tokens::space::TWO_XS))
                    .child(
                        div()
                            .text_color(p.text_primary)
                            .text_size(px(tokens::TITLE_PAGE.size))
                            .line_height(px(tokens::TITLE_PAGE.line))
                            .font_weight(tokens::TITLE_PAGE.weight)
                            .font_family(UI_FONT)
                            .child(t!("Configurações").to_string()),
                    )
                    .child(
                        div()
                            .text_color(p.text_muted)
                            .text_size(px(tokens::SMALL.size))
                            .font_family(UI_FONT)
                            .child(
                                t!("Aplicação imediata · alterações persistem no daemon")
                                    .to_string(),
                            ),
                    ),
            )
            .child(search);

        // Nav vertical (200 px)
        let mut nav = div()
            .flex()
            .flex_col()
            .gap(px(tokens::space::TWO_XS))
            .w(px(size::SIDEBAR_NAV))
            .flex_none()
            .h_full()
            .p(px(tokens::space::LG))
            .border_r_1()
            .border_color(p.border_subtle)
            .bg(p.bg_canvas);
        for category in SettingsCategory::ALL {
            let selected = self.settings_category == category;
            let label = setting_category_label(category);
            nav = nav.child(
                div()
                    .id(gpui::SharedString::from(format!(
                        "settings-nav-{}",
                        category.key()
                    )))
                    .role(gpui::Role::Tab)
                    .aria_selected(selected)
                    .aria_label(label.clone())
                    .flex()
                    .items_center()
                    .h(px(theme.nav_item_h().as_f32()))
                    .px(px(tokens::space::LG))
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
                    .font_family(UI_FONT)
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.bg_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings_category = category;
                        cx.notify();
                    }))
                    .child(label),
            );
        }

        // Conteúdo
        let mut content = div()
            .id("settings-content")
            .flex()
            .flex_col()
            .gap(px(tokens::space::XXXL))
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_y_scroll()
            .p(px(tokens::space::XGAP))
            .max_w(px(size::SETTINGS_CONTENT_MAX))
            .bg(p.bg_canvas);

        let searching = !self.search_query.trim().is_empty();
        let query_norm = crate::format::normalize_search(&self.search_query);
        let settings = self.settings.clone();

        if searching {
            let matches: Vec<SettingVm> = settings
                .iter()
                .filter(|s| {
                    let hay = crate::format::normalize_search(&format!(
                        "{} {} {} {}",
                        s.key,
                        crate::i18n::setting_label(&s.key),
                        s.description,
                        setting_category_label(s.category)
                    ));
                    query_norm.split_whitespace().all(|term| hay.contains(term))
                })
                .cloned()
                .collect();
            if matches.is_empty() {
                content = content.child(
                    empty_state_compact(
                        theme,
                        t!(
                            "Nenhuma configuração para “%{query}”",
                            query = self.search_query
                        )
                        .to_string(),
                        t!("Tente outro termo ou limpe a busca.").to_string(),
                    )
                    .child(
                        button(
                            theme,
                            "settings-clear-search",
                            t!("Limpar busca").to_string(),
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.search_query.clear();
                            this.on_search_changed(cx);
                        })),
                    ),
                );
            } else {
                content = content.child(section_heading(
                    theme,
                    t!("Resultados da busca").to_string(),
                ));
                for setting in matches {
                    content = content.child(self.render_setting_row(theme, setting, cx));
                }
            }
        } else if self.settings_category == SettingsCategory::Agents {
            content = content.child(self.render_settings_agents(theme, cx));
            for setting in settings.into_iter().filter(|s| {
                s.category == SettingsCategory::Agents
                    && !matches!(
                        s.key.as_str(),
                        "agent.policy"
                            | "agent.mcp.enabled"
                            | "agent.exec.enabled"
                            | "agent.files.enabled"
                            | "agent.trustDestructive"
                    )
            }) {
                content = content.child(self.render_setting_row(theme, setting, cx));
            }
        } else if self.settings_category == SettingsCategory::Appearance {
            // Extras locais (tema/densidade/movimento) além do schema.
            content = content.child(self.render_appearance_extras(theme, cx));
            for setting in settings
                .into_iter()
                .filter(|s| s.category == SettingsCategory::Appearance)
            {
                content = content.child(self.render_setting_row(theme, setting, cx));
            }
        } else if self.settings_category == SettingsCategory::Advanced {
            content = content.child(self.render_advanced_section(theme, cx));
            for setting in settings
                .into_iter()
                .filter(|s| s.category == SettingsCategory::Advanced)
            {
                content = content.child(self.render_setting_row(theme, setting, cx));
            }
        } else {
            let list: Vec<SettingVm> = settings
                .into_iter()
                .filter(|s| s.category == self.settings_category)
                .collect();
            content = content.child(section_heading(
                theme,
                setting_category_label(self.settings_category),
            ));
            if list.is_empty() {
                content = content.child(
                    div()
                        .text_color(p.text_secondary)
                        .text_size(px(tokens::BODY.size))
                        .font_family(UI_FONT)
                        .child(
                            t!("Nenhuma configuração nesta categoria neste daemon.").to_string(),
                        ),
                );
            }
            for setting in list {
                content = content.child(self.render_setting_row(theme, setting, cx));
            }
            if self.settings_category == SettingsCategory::Containers
                || self.settings_category == SettingsCategory::Machines
            {
                content = content.child(
                    div()
                        .text_color(p.text_muted)
                        .text_size(px(tokens::SMALL.size))
                        .font_family(UI_FONT)
                        .child(
                            t!("Chaves adicionais de containers/máquinas chegam com o backend completo do daemon.")
                                .to_string(),
                        ),
                );
            }
        }

        let body = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .overflow_hidden()
            .child(nav)
            .child(content);

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn render_appearance_extras(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = theme.palette;
        let mut col = div().flex().flex_col().gap(px(tokens::space::XL)).w_full();
        col = col.child(section_heading(
            theme,
            setting_category_label(SettingsCategory::Appearance),
        ));

        // Tema (local; sincronizado com settings quando existir appearance.theme)
        let theme_label = match self.theme_mode {
            ThemeMode::Dark => t!("Escuro"),
            ThemeMode::Light => t!("Claro"),
            ThemeMode::System => t!("Sistema"),
        };
        let mut theme_row = setting_row_shell(
            theme,
            &t!("Tema"),
            &t!("Segue o sistema, ou força o tema claro/escuro."),
            false,
        );
        let mut opts = segmented_bar(theme);
        for (idx, (mode, label)) in [
            (ThemeMode::System, t!("Sistema").to_string()),
            (ThemeMode::Dark, t!("Escuro").to_string()),
            (ThemeMode::Light, t!("Claro").to_string()),
        ]
        .into_iter()
        .enumerate()
        {
            opts = opts.child(
                segment(
                    theme,
                    ("theme-opt", idx),
                    label,
                    None,
                    self.theme_mode == mode,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.theme_mode = mode;
                    let value = match mode {
                        ThemeMode::Dark => "dark",
                        ThemeMode::Light => "light",
                        ThemeMode::System => "system",
                    };
                    if this.settings.iter().any(|s| s.key == "appearance.theme") {
                        this.set_setting_value(
                            "appearance.theme".to_string(),
                            serde_json::json!(value),
                            cx,
                        );
                    }
                    cx.notify();
                })),
            );
        }
        theme_row = theme_row.child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens::space::MD))
                .child(opts)
                .child(
                    div()
                        .text_color(p.text_muted)
                        .text_size(px(tokens::SMALL.size))
                        .font_family(UI_FONT)
                        .child(theme_label),
                ),
        );
        col = col.child(theme_row);

        // Densidade
        let density_label = |d: Density| match d {
            Density::Comfortable => t!("Padrão").to_string(),
            Density::Compact => t!("Compacta").to_string(),
        };
        let mut density_opts = segmented_bar(theme);
        for (idx, density) in [Density::Comfortable, Density::Compact]
            .into_iter()
            .enumerate()
        {
            density_opts = density_opts.child(
                segment(
                    theme,
                    ("density-opt", idx),
                    density_label(density),
                    None,
                    self.density == density,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.density = density;
                    cx.notify();
                })),
            );
        }
        col = col.child(
            setting_row_shell(
                theme,
                &t!("Densidade"),
                &t!("Linhas de 36 px (padrão) ou 30 px (compacta)"),
                false,
            )
            .child(density_opts),
        );

        // Reduzir movimento
        let focus = self
            .form_focus
            .get(13)
            .cloned()
            .unwrap_or_else(|| self.search_focus.clone());
        let _ = focus;
        col = col.child(
            setting_row_shell(
                theme,
                &t!("Reduzir movimento"),
                &t!("Zera animações e shimmer; útil em sessões remotas."),
                false,
            )
            .child(
                switch(theme, "reduced-motion", self.reduced_motion, None, false).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.reduced_motion = !this.reduced_motion;
                        cx.notify();
                    }),
                ),
            ),
        );
        col.into_any_element()
    }

    fn render_advanced_section(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = theme.palette;
        let mut col = div().flex().flex_col().gap(px(tokens::space::XL)).w_full();
        col = col.child(section_heading(
            theme,
            setting_category_label(SettingsCategory::Advanced),
        ));
        col = col.child(
            setting_row_shell(
                theme,
                &t!("Diagnóstico"),
                &t!("Copia um JSON redigido com versão, socket e estado do daemon."),
                false,
            )
            .child(
                button(
                    theme,
                    "settings-copy-diagnostic",
                    t!("Copiar diagnóstico").to_string(),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let diag = serde_json::json!({
                        "version": env!("CARGO_PKG_VERSION"),
                        "socket": podstack_core::paths::Paths::from_env().control_socket.display().to_string(),
                        "daemon": match &this.daemon {
                            crate::app::DaemonStatus::Online { version, engine_mode, engine_reachable, .. } => serde_json::json!({"state":"online","daemonVersion":version,"engineMode":engine_mode,"engineReachable":engine_reachable}),
                            crate::app::DaemonStatus::Offline { message, .. } => serde_json::json!({"state":"offline","message":message}),
                            _ => serde_json::json!({"state":"unknown"}),
                        },
                        "policy": crate::i18n::policy_mode_label(&this.policy),
                    });
                    this.copy_to_clipboard("diagnostic".to_string(), diag.to_string(), cx);
                })),
            ),
        );
        col = col.child(
            setting_row_shell(
                theme,
                &t!("Agentes e MCP"),
                &t!("Configurar servidor, política, clientes e conexões."),
                false,
            )
            .child(
                button(
                    theme,
                    "settings-open-agents",
                    t!("Abrir Agentes e MCP").to_string(),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings_category = SettingsCategory::Agents;
                    cx.notify();
                })),
            ),
        );
        col.into_any_element()
    }

    pub fn render_setting_row(
        &mut self,
        theme: &Theme,
        setting: SettingVm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let key = setting.key.clone();
        let label = crate::i18n::setting_label(&key);
        let description = crate::i18n::setting_description(&key, &setting.description);
        let applied = self
            .applied_at
            .as_ref()
            .filter(|(k, at)| k == &key && at.elapsed() < StdDuration::from_millis(1500))
            .is_some();
        let is_default = setting.value == setting.default;

        let mut row = setting_row_shell(theme, &label, &description, setting.restart_required);

        let control: AnyElement = match &setting.kind {
            SettingKind::Bool => {
                let value = setting.bool_value();
                let key_click = key.clone();
                let toggle = switch(
                    theme,
                    gpui::SharedString::from(format!("setting-switch-{key}")),
                    value,
                    None,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if key_click == "agent.mcp.enabled" {
                        this.request_mcp_toggle(cx);
                    } else {
                        this.set_setting_value(key_click.clone(), serde_json::json!(!value), cx);
                    }
                }));
                toggle.into_any_element()
            }
            SettingKind::Enum(options) => {
                let current = setting.display_value();
                let key_click = key.clone();
                let mut bar = segmented_bar(theme);
                for (idx, option) in options.iter().enumerate() {
                    let option_value = option.clone();
                    let key_clone = key_click.clone();
                    let selected = current == *option;
                    bar = bar.child(
                        segment(theme, ("setting-enum", idx), option.clone(), None, selected)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.apply_setting_value(
                                    key_clone.clone(),
                                    option_value.clone(),
                                    cx,
                                );
                            })),
                    );
                }
                bar.into_any_element()
            }
            _ => {
                let display = setting.display_value();
                let key_click = key.clone();
                let setting_clone = setting.clone();
                let mut row_ctl = div().flex().items_center().gap(px(tokens::space::SM));
                row_ctl = row_ctl.child(
                    div()
                        .max_w(px(220.0))
                        .truncate()
                        .text_color(p.text_primary)
                        .text_size(px(tokens::MONO_SM.size))
                        .font_family(tokens::MONO_FONT)
                        .child(display),
                );
                row_ctl = row_ctl.child(
                    button(
                        theme,
                        gpui::SharedString::from(format!("setting-edit-{key}")),
                        t!("Editar").to_string(),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_setting_editor(setting_clone.clone(), cx);
                    })),
                );
                if !is_default {
                    let default_value = setting.default.clone();
                    row_ctl = row_ctl.child(
                        button(
                            theme,
                            gpui::SharedString::from(format!("setting-reset-{key}")),
                            t!("Restaurar padrão").to_string(),
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_setting_value(key_click.clone(), default_value.clone(), cx);
                        })),
                    );
                }
                row_ctl.into_any_element()
            }
        };

        row = row.child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens::space::MD))
                .when(applied, |el| {
                    el.child(
                        div()
                            .text_color(p.success_text)
                            .text_size(px(tokens::SMALL.size))
                            .font_family(UI_FONT)
                            .child(t!("Aplicado").to_string()),
                    )
                })
                .child(control),
        );
        row.into_any_element()
    }

    /// Aplica um valor de setting com efeitos locais (tema/idioma/política).
    pub fn apply_setting_value(&mut self, key: String, value: String, cx: &mut Context<Self>) {
        if key == "agent.policy" {
            let mode = match value.as_str() {
                "read-only" => podstack_core::PolicyMode::ReadOnly,
                "ask" => podstack_core::PolicyMode::Ask,
                _ => podstack_core::PolicyMode::Trusted,
            };
            self.request_policy_change(mode, cx);
            return;
        }
        if key == "appearance.theme" {
            self.theme_mode = match value.as_str() {
                "dark" => ThemeMode::Dark,
                "light" => ThemeMode::Light,
                _ => ThemeMode::System,
            };
        }
        if key == "general.language" {
            self.locale = value.clone();
            crate::i18n::set_locale(&value);
        }
        self.set_setting_value(key, serde_json::json!(value), cx);
    }
}

use std::time::Duration as StdDuration;

pub fn setting_category_label(category: SettingsCategory) -> String {
    match category {
        SettingsCategory::General => t!("Geral").to_string(),
        SettingsCategory::Appearance => t!("Aparência").to_string(),
        SettingsCategory::Engine => t!("Engine").to_string(),
        SettingsCategory::Containers => t!("Containers").to_string(),
        SettingsCategory::Machines => t!("Máquinas").to_string(),
        SettingsCategory::Agents => t!("Agentes e MCP").to_string(),
        SettingsCategory::Shortcuts => t!("Atalhos").to_string(),
        SettingsCategory::Advanced => t!("Avançado").to_string(),
    }
}

fn section_heading(theme: &Theme, title: String) -> gpui::Div {
    div()
        .text_color(theme.palette.text_secondary)
        .text_size(px(tokens::LABEL.size))
        .font_weight(tokens::LABEL.weight)
        .font_family(UI_FONT)
        .child(title)
}

/// Linha de setting: label + descrição à esquerda, controle à direita.
pub fn setting_row_shell(
    theme: &Theme,
    label: &str,
    description: &str,
    restart_required: bool,
) -> gpui::Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens::space::XL))
        .w_full()
        .py(px(tokens::space::LG))
        .border_b_1()
        .border_color(p.border_subtle)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(tokens::space::XS))
                .flex_1()
                .min_w(px(0.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(tokens::space::MD))
                        .child(
                            div()
                                .text_color(p.text_primary)
                                .text_size(px(tokens::BODY_MEDIUM.size))
                                .font_weight(tokens::BODY_MEDIUM.weight)
                                .font_family(UI_FONT)
                                .child(label.to_string()),
                        )
                        .when(restart_required, |el| {
                            el.child(badge(
                                theme,
                                t!("Requer reinício").to_string(),
                                BadgeKind::Warning,
                            ))
                        }),
                )
                .when(!description.is_empty(), |el| {
                    el.child(
                        div()
                            .text_color(p.text_secondary)
                            .text_size(px(tokens::SMALL.size))
                            .line_height(px(tokens::SMALL.line))
                            .font_family(UI_FONT)
                            .child(description.to_string()),
                    )
                }),
        )
}
