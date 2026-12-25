// SPDX-License-Identifier: GPL-3.0-or-later
//! Diálogo modal de aprovação de agente (§9.5): `alertdialog`, foco inicial
//! em **Negar**, `Esc` = Negar, barra de tempo 120 s, sem "não perguntar".

use crate::app::AppModel;
use crate::components::badge::{badge, BadgeKind};
use crate::components::button::{dialog_button, ButtonVariant};
use crate::components::dialog::{dialog_body, dialog_card, dialog_footer, dialog_header, scrim};
use crate::components::focus_ring_visible;
use crate::format::{format_countdown, format_decimal};
use crate::icons::{icon, Icon};
use crate::patterns::app_shell::divider_v;
use crate::theme::tokens::{self, radius, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, relative, AnyElement, Context, IntoElement, MouseButton, Window};
use podstack_core::policy::ApprovalDecision;
use rust_i18n::t;

fn time_bar(theme: &Theme, ratio: f32, warning: bool) -> gpui::Stateful<gpui::Div> {
    let p = theme.palette;
    let ratio = ratio.clamp(0.0, 1.0);
    div()
        .id("approval-time-bar")
        .role(gpui::Role::ProgressIndicator)
        .aria_label(t!("Tempo restante").to_string())
        .aria_min_numeric_value(0.0)
        .aria_max_numeric_value(1.0)
        .aria_numeric_value(ratio as f64)
        .w_full()
        .h(px(2.0))
        .bg(p.bg_active)
        .child(div().h_full().w(relative(ratio)).bg(if warning {
            p.danger_fg
        } else {
            p.warning_fg
        }))
}

impl AppModel {
    pub fn render_approval_dialog(
        &mut self,
        theme: &Theme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(approval) = self.current_approval().cloned() else {
            return div().into_any_element();
        };
        let p = theme.palette;
        let now = self.now;
        let remaining = approval.remaining_secs(now);
        let total = self.policy.approval_timeout_secs.max(1) as f32;
        let ratio = (remaining as f32 / total).clamp(0.0, 1.0);
        let warning = remaining <= 20;
        let destructive = approval.is_destructive();
        let title = t!(
            "O agente “%{client}” quer %{action}",
            client = approval.client,
            action = approval.action_label
        );
        let consequence = crate::i18n::risk_consequence(approval.risk, &approval.target);
        let deny_focus = self.approval_deny_focus.clone();
        let allow_focus = self.approval_allow_focus.clone();
        let id_deny = approval.id.clone();
        let id_allow = approval.id.clone();

        let deny = dialog_button(
            theme,
            "approval-deny",
            t!("Negar").to_string(),
            ButtonVariant::Secondary,
            false,
        )
        .track_focus(&deny_focus)
        .aria_label(t!("Negar ação do agente").to_string())
        .on_click(cx.listener(move |this, _, _, cx| {
            this.decide_approval(id_deny.clone(), ApprovalDecision::Deny, cx);
        }));
        let allow_label = if destructive {
            t!("Permitir remoção").to_string()
        } else {
            t!("Permitir").to_string()
        };
        let allow = dialog_button(
            theme,
            "approval-allow",
            allow_label,
            if destructive {
                ButtonVariant::Danger
            } else {
                ButtonVariant::Primary
            },
            false,
        )
        .track_focus(&allow_focus)
        .aria_label(t!("Permitir ação do agente").to_string())
        .on_click(cx.listener(move |this, _, _, cx| {
            this.decide_approval(id_allow.clone(), ApprovalDecision::AllowOnce, cx);
        }));

        let card_id = "approval-dialog";
        let countdown_text = format_countdown(remaining);
        let expiry = t!("expira em %{time}", time = countdown_text);
        let position = if self.approvals.len() > 1 {
            let pos = self
                .approvals
                .iter()
                .position(|a| a.id == approval.id)
                .map(|i| i + 1)
                .unwrap_or(1);
            Some(t!(
                "%{position} de %{total}",
                position = pos,
                total = self.approvals.len()
            ))
        } else {
            None
        };
        let header_focus = p.focus_ring;
        let header = dialog_header(theme, t!("Permissão de agente").to_string()).child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens::space::MD))
                .when_some(position, |el, pos| {
                    el.child(
                        div()
                            .text_color(p.text_secondary)
                            .text_size(px(tokens::MONO_SM.size))
                            .font_family(tokens::MONO_FONT)
                            .child(pos),
                    )
                })
                .child(
                    div()
                        .whitespace_nowrap()
                        .text_color(if warning {
                            p.danger_text
                        } else {
                            p.warning_text
                        })
                        .text_size(px(tokens::MONO_SM.size))
                        .font_family(tokens::MONO_FONT)
                        .child(expiry.clone()),
                )
                .child(
                    div()
                        .id("approval-close")
                        .role(gpui::Role::Button)
                        .aria_label(t!("Negar e fechar").to_string())
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(tokens::size::TARGET_MIN))
                        .rounded(px(radius::SM))
                        .cursor_pointer()
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(focus_ring_visible(header_focus))
                        .hover(move |s| s.bg(p.bg_hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(id) = this.approval_dialog_id.clone() {
                                this.decide_approval(id, ApprovalDecision::Deny, cx);
                            }
                        }))
                        .child(icon(Icon::X, 14.0, p.text_secondary)),
                ),
        );

        let mut body = dialog_body(theme);
        body = body
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .child(badge(theme, approval.agent_identity(), BadgeKind::Accent))
                    .child(badge(
                        theme,
                        crate::i18n::risk_label(approval.risk),
                        if destructive {
                            BadgeKind::Danger
                        } else {
                            BadgeKind::Warning
                        },
                    )),
            )
            .child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .whitespace_normal()
                    .text_color(p.text_primary)
                    .text_size(px(tokens::TITLE_CARD.size))
                    .line_height(px(tokens::TITLE_CARD.line))
                    .font_weight(tokens::TITLE_CARD.weight)
                    .font_family(UI_FONT)
                    .child(title.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(tokens::space::SM))
                    .child(kv_line(
                        theme,
                        t!("Ação").to_string(),
                        approval.action_label.clone(),
                    ))
                    .child(kv_line(
                        theme,
                        t!("Recurso").to_string(),
                        format!("{} · {}", approval.target, approval.capability),
                    ))
                    .child(kv_line(
                        theme,
                        t!("Origem").to_string(),
                        approval.agent_identity(),
                    ))
                    .child(kv_line(
                        theme,
                        t!("Política").to_string(),
                        crate::i18n::policy_mode_label(&self.policy),
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(tokens::space::SM))
                    .px(px(tokens::space::LG))
                    .py(px(tokens::space::MD))
                    .rounded(px(radius::SM))
                    .border_1()
                    .border_color(p.warning_fg.opacity(0.35))
                    .bg(p.warning_soft)
                    .text_color(p.warning_text)
                    .text_size(px(tokens::SMALL.size))
                    .line_height(px(tokens::SMALL.line))
                    .font_family(UI_FONT)
                    .font_weight(tokens::BODY_MEDIUM.weight)
                    .child(icon(Icon::Alert, tokens::size::ICON, p.warning_text))
                    .child(consequence.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(tokens::space::XS))
                    .child(
                        div()
                            .text_color(p.text_muted)
                            .text_size(px(tokens::LABEL.size))
                            .font_weight(tokens::LABEL.weight)
                            .font_family(UI_FONT)
                            .child(t!("Detalhes técnicos").to_string()),
                    )
                    .child(
                        div()
                            .min_w(px(0.0))
                            .whitespace_normal()
                            .text_color(p.text_secondary)
                            .text_size(px(tokens::MONO_SM.size))
                            .line_height(px(tokens::MONO_SM.line))
                            .font_family(tokens::MONO_FONT)
                            .child(
                                approval
                                    .command
                                    .clone()
                                    .unwrap_or_else(|| approval.args_preview.clone()),
                            ),
                    ),
            )
            .child(time_bar(theme, ratio, warning));

        let footer = dialog_footer(theme).child(deny).child(allow);
        scrim(theme)
            .child(
                dialog_card(theme, tokens::size::DIALOG_MD)
                    .id(card_id)
                    .role(gpui::Role::AlertDialog)
                    .aria_label(title_text(&approval))
                    .aria_description(format!("{consequence} — {expiry}"))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(header)
                    .child(body)
                    .child(footer),
            )
            .into_any_element()
    }
}

fn title_text(approval: &crate::backend::view_models::ApprovalVm) -> String {
    t!(
        "O agente “%{client}” quer %{action}",
        client = approval.client,
        action = approval.action_label
    )
    .to_string()
}

fn kv_line(theme: &Theme, label: String, value: String) -> gpui::Div {
    let p = theme.palette;
    div()
        .flex()
        .items_start()
        .gap(px(tokens::space::LG))
        .child(
            div()
                .flex_none()
                .w(px(80.0))
                .text_color(p.text_muted)
                .text_size(px(tokens::MONO_SM.size))
                .font_family(UI_FONT)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_color(p.text_primary)
                .text_size(px(tokens::MONO_SM.size))
                .line_height(px(tokens::MONO_SM.line))
                .font_family(tokens::MONO_FONT)
                .child(value),
        )
}

pub fn _keep(theme: &Theme) -> gpui::Div {
    div()
        .child(divider_v(theme))
        .child(format_decimal(0.0, 1, true))
}
