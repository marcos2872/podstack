// SPDX-License-Identifier: GPL-3.0-or-later
//! Tabela de conexões de agentes (§9.3): Cliente, Sessão, Desde, Última
//! atividade, Escopo, Revogar.

use crate::backend::view_models::ConnectionVm;
use crate::components::badge::{badge, BadgeKind};
use crate::components::button::{button, ButtonSize, ButtonVariant};
use crate::components::empty_state::empty_state;
use crate::components::focus_ring_visible_inner;
use crate::format::format_relative_age;
use crate::patterns::ClickCb;
use crate::theme::tokens::{self, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, SharedString};
use rust_i18n::t;

pub fn connections_header(theme: &Theme) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .gap(px(tokens::space::LG))
        .h(px(theme.table_header_h().as_f32()))
        .px(px(tokens::space::LG))
        .border_b_1()
        .border_color(p.border_default)
        .text_color(p.text_muted)
        .text_size(px(tokens::LABEL.size))
        .font_weight(tokens::LABEL.weight)
        .font_family(UI_FONT)
        .whitespace_nowrap()
        .child(
            div()
                .flex_1()
                .min_w(px(140.0))
                .child(t!("CLIENTE").to_string()),
        )
        .child(
            div()
                .flex_none()
                .w(px(72.0))
                .child(t!("SESSÃO").to_string()),
        )
        .child(div().flex_none().w(px(88.0)).child(t!("DESDE").to_string()))
        .child(
            div()
                .flex_1()
                .min_w(px(120.0))
                .child(t!("ÚLTIMA AÇÃO").to_string()),
        )
        .child(
            div()
                .flex_none()
                .w(px(90.0))
                .child(t!("ESCOPO").to_string()),
        )
        .child(div().flex_none().w(px(88.0)))
}

pub fn scope_badge(theme: &Theme, conn: &ConnectionVm) -> Div {
    let kind = match conn.scope {
        crate::backend::view_models::ConnectionScope::Read => BadgeKind::Info,
        crate::backend::view_models::ConnectionScope::Confirm => BadgeKind::Accent,
        crate::backend::view_models::ConnectionScope::Full => BadgeKind::Warning,
    };
    badge(theme, crate::i18n::connection_scope_label(conn.scope), kind)
}

pub fn connection_row(
    theme: &Theme,
    conn: &ConnectionVm,
    selected: bool,
    now: chrono::DateTime<chrono::Utc>,
    on_select: ClickCb,
    on_revoke: ClickCb,
) -> gpui::Stateful<Div> {
    let p = theme.palette;
    let hover = p.bg_hover;
    let focus = p.focus_ring;
    let since = format_relative_age(conn.since, now, crate::i18n::is_pt_br());
    let last = match conn.last_activity_at {
        Some(at) => format_relative_age(Some(at), now, crate::i18n::is_pt_br()),
        None => "—".to_string(),
    };
    let id = conn.id.clone();
    div()
        .id(SharedString::from(format!("conn-row-{}", conn.id)))
        .role(gpui::Role::ListItem)
        .aria_selected(selected)
        .aria_label(format!(
            "{} · {} · {}",
            conn.client,
            crate::i18n::connection_scope_label(conn.scope),
            conn.last_action
        ))
        .flex()
        .items_center()
        .gap(px(tokens::space::LG))
        .min_h(theme.row_h())
        .py(px(tokens::space::XS))
        .px(px(tokens::space::LG))
        .border_b_1()
        .border_color(p.border_subtle)
        .bg(if selected {
            p.bg_selection
        } else {
            p.bg_surface
        })
        .text_size(px(tokens::BODY.size))
        .font_family(UI_FONT)
        .cursor_pointer()
        .focusable()
        .focus_visible(focus_ring_visible_inner(focus))
        .when(!selected, move |el| el.hover(move |s| s.bg(hover)))
        .on_click(move |ev, window, cx| on_select(ev, window, cx))
        .child(
            div()
                .flex_1()
                .min_w(px(140.0))
                .flex()
                .items_center()
                .gap(px(tokens::space::MD))
                .child(
                    div()
                        .text_color(p.accent_text)
                        .text_size(px(tokens::size::ICON))
                        .child("✦"),
                )
                .child(div().truncate().child(conn.client.clone())),
        )
        .child(
            div()
                .flex_none()
                .w(px(72.0))
                .text_color(p.text_secondary)
                .text_size(px(tokens::MONO_SM.size))
                .font_family(tokens::MONO_FONT)
                .child(conn.short_session()),
        )
        .child(
            div()
                .flex_none()
                .w(px(88.0))
                .whitespace_nowrap()
                .text_color(p.text_secondary)
                .text_size(px(tokens::SMALL.size))
                .child(since),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(120.0))
                .flex()
                .items_center()
                .gap(px(tokens::space::SM))
                .child(
                    div()
                        .min_w(px(0.0))
                        .truncate()
                        .child(conn.last_action.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .text_color(p.text_secondary)
                        .text_size(px(tokens::SMALL.size))
                        .child(last),
                ),
        )
        .child(
            div()
                .flex_none()
                .w(px(90.0))
                .child(scope_badge(theme, conn)),
        )
        .child(
            div().flex_none().w(px(88.0)).child(
                button(
                    theme,
                    SharedString::from(format!("conn-revoke-{}", conn.id)),
                    t!("Revogar").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(move |ev, window, cx| {
                    let _ = &id;
                    on_revoke(ev, window, cx)
                }),
            ),
        )
}

pub fn connections_empty(theme: &Theme) -> Div {
    empty_state(
        theme,
        t!("Nenhum agente conectado").to_string(),
        t!("Instale a skill em um cliente e ative o servidor MCP em Configurações → Agentes e MCP.").to_string(),
    )
}
