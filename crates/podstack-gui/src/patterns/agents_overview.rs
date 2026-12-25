// SPDX-License-Identifier: GPL-3.0-or-later
//! Visão geral de agentes (§9): pill do servidor MCP, chip de política,
//! banner de acesso total e faixa de aprovações pendentes.

use crate::backend::view_models::{ApprovalVm, PolicyVm};
use crate::components::badge::{badge, BadgeKind};
use crate::components::button::{button, ButtonSize, ButtonVariant};
use crate::format::format_countdown;
use crate::patterns::ClickCb;
use crate::theme::tokens::{self, radius, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, SharedString};
use rust_i18n::t;

pub fn server_status_badge(theme: &Theme, policy: &PolicyVm, connections: usize) -> Div {
    if policy.server_running {
        let label = if connections == 1 {
            t!("MCP ativo · 1 conexão").to_string()
        } else {
            t!("MCP ativo · %{count} conexões", count = connections).to_string()
        };
        badge(theme, label, BadgeKind::Success)
    } else if policy.server_enabled {
        badge(
            theme,
            t!("MCP ativo · 0 conexões").to_string(),
            BadgeKind::Success,
        )
    } else {
        badge(theme, t!("MCP desligado").to_string(), BadgeKind::Neutral)
    }
}

pub fn policy_chip(theme: &Theme, policy: &PolicyVm) -> Div {
    let kind = match policy.mode {
        podstack_core::PolicyMode::ReadOnly => BadgeKind::Info,
        podstack_core::PolicyMode::Ask => BadgeKind::Accent,
        podstack_core::PolicyMode::Trusted => BadgeKind::Warning,
    };
    badge(
        theme,
        format!(
            "{}: {}",
            t!("Política"),
            crate::i18n::policy_mode_label(policy)
        ),
        kind,
    )
}

/// Banner de acesso total. A copy reflete `trust_destructive`: quando falso
/// (padrão), mutações rodam sem perguntar mas destrutivas ainda pedem
/// confirmação — nada de prometer remoção silenciosa.
pub fn full_access_banner_with(theme: &Theme, trust_destructive: bool, on_change: ClickCb) -> Div {
    let p = theme.palette;
    let message = if trust_destructive {
        t!("Acesso total ativo — agentes podem remover recursos sem perguntar.").to_string()
    } else {
        t!("Acesso total ativo — mutações rodam sem perguntar; destrutivas ainda pedem confirmação.")
            .to_string()
    };
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens::space::LG))
        .w_full()
        .min_w(px(0.0))
        .px(px(tokens::space::LG))
        .py(px(tokens::space::SM))
        .rounded(px(radius::SM))
        .border_1()
        .border_color(p.warning_fg.opacity(0.35))
        .bg(p.warning_soft)
        .text_color(p.warning_text)
        .text_size(px(tokens::SMALL.size))
        .font_family(UI_FONT)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .whitespace_normal()
                .child(message),
        )
        .child(
            button(
                theme,
                "banner-change-policy",
                t!("Mudar política").to_string(),
                ButtonVariant::Ghost,
                ButtonSize::Sm,
                false,
            )
            .on_click(move |ev, window, cx| on_change(ev, window, cx)),
        )
}

/// Assinatura compatível: assume `trust_destructive = false` (default seguro).
pub fn full_access_banner(theme: &Theme, on_change: ClickCb) -> Div {
    full_access_banner_with(theme, false, on_change)
}

/// Variante que deriva a copy da política atual.
pub fn full_access_banner_for_policy(theme: &Theme, policy: &PolicyVm, on_change: ClickCb) -> Div {
    full_access_banner_with(theme, policy.trust_destructive, on_change)
}

pub fn pending_approval_banner(
    theme: &Theme,
    approvals: &[ApprovalVm],
    now: chrono::DateTime<chrono::Utc>,
    on_review: ClickCb,
    on_deny: ClickCb,
    on_deny_all: ClickCb,
) -> Div {
    let p = theme.palette;
    let Some(first) = approvals.first() else {
        return div();
    };
    let remaining = first.remaining_secs(now);
    let multiple = approvals.len() > 1;
    let title = if multiple {
        t!("%{count} aprovações pendentes", count = approvals.len()).to_string()
    } else {
        t!("1 aprovação pendente").to_string()
    };
    let summary = format!("{} — {}", title, first.title());
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens::space::LG))
        .w_full()
        .px(px(tokens::space::LG))
        .py(px(tokens::space::MD))
        .rounded(px(radius::MD))
        .border_1()
        .border_color(p.warning_fg.opacity(0.35))
        .bg(p.warning_soft)
        .text_color(p.warning_text)
        .font_family(UI_FONT)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens::space::MD))
                .min_w(px(0.0))
                .child(div().size(px(8.0)).rounded_full().bg(p.warning_fg))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(tokens::BODY.size))
                        .font_weight(tokens::BODY_MEDIUM.weight)
                        .child(summary),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(tokens::MONO_SM.size))
                        .font_family(tokens::MONO_FONT)
                        .child(format_countdown(remaining)),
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
                        "pending-review",
                        if multiple {
                            t!("Revisar a próxima").to_string()
                        } else {
                            t!("Revisar").to_string()
                        },
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        false,
                    )
                    .on_click(move |ev, window, cx| on_review(ev, window, cx)),
                )
                .child(
                    button(
                        theme,
                        "pending-deny",
                        if multiple {
                            t!("Negar todas").to_string()
                        } else {
                            t!("Negar").to_string()
                        },
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        false,
                    )
                    .on_click(move |ev, window, cx| {
                        if multiple {
                            on_deny_all(ev, window, cx)
                        } else {
                            on_deny(ev, window, cx)
                        }
                    }),
                ),
        )
}

pub fn _shared(text: &str) -> SharedString {
    SharedString::from(text.to_string())
}
