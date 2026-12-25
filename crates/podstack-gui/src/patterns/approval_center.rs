// SPDX-License-Identifier: GPL-3.0-or-later
//! Cartões persistentes de aprovação (§9.5): máx. 2 visíveis, não roubam
//! foco, `role=alert` anunciado uma vez, countdown e ações.

use crate::app::AppModel;
use crate::components::button::{button, ButtonSize, ButtonVariant};
use crate::format::format_countdown;
use crate::theme::tokens::{self, radius, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, relative, AnyElement, Context, IntoElement, Window};
use podstack_core::policy::ApprovalDecision;
use rust_i18n::t;

impl AppModel {
    pub fn render_approval_cards(
        &mut self,
        theme: &Theme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pending: Vec<_> = self
            .approvals
            .iter()
            .filter(|a| self.approval_dialog_id.as_deref() != Some(a.id.as_str()))
            .take(2)
            .cloned()
            .collect();
        if pending.is_empty() {
            return div().into_any_element();
        }
        let p = theme.palette;
        let now = self.now;
        let total = self.policy.approval_timeout_secs.max(1) as f32;
        let mut col = div().flex().flex_col().gap(px(tokens::space::MD));
        for approval in pending {
            let remaining = approval.remaining_secs(now);
            let destructive = approval.is_destructive();
            let ratio = (remaining as f32 / total).clamp(0.0, 1.0);
            let id_open = approval.id.clone();
            let id_deny = approval.id.clone();
            let id_allow = approval.id.clone();
            let title = format!("{} · {}", t!("Aprovação pendente"), approval.client);
            let card = div()
                .id(gpui::SharedString::from(format!(
                    "approval-card-{}",
                    approval.id
                )))
                .role(gpui::Role::Alert)
                .aria_label(approval.title())
                .flex()
                .flex_col()
                .gap(px(tokens::space::SM))
                .w(px(size::APPROVAL_CARD))
                .rounded(px(radius::MD))
                .border_1()
                .border_color(p.border_default)
                .bg(p.bg_overlay)
                .shadow_lg()
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(tokens::space::XS))
                        .p(px(tokens::space::LG))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(tokens::space::MD))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .truncate()
                                        .text_color(p.warning_text)
                                        .text_size(px(tokens::BODY_MEDIUM.size))
                                        .font_weight(tokens::BODY_MEDIUM.weight)
                                        .font_family(UI_FONT)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .whitespace_nowrap()
                                        .text_color(if remaining <= 20 {
                                            p.danger_text
                                        } else {
                                            p.text_secondary
                                        })
                                        .text_size(px(tokens::MONO_SM.size))
                                        .font_family(tokens::MONO_FONT)
                                        .child(format_countdown(remaining)),
                                ),
                        )
                        .child(
                            div()
                                .min_w(px(0.0))
                                .whitespace_normal()
                                .text_color(p.text_primary)
                                .text_size(px(tokens::BODY.size))
                                .font_family(UI_FONT)
                                .child(approval.title()),
                        )
                        .child(
                            div()
                                .text_color(p.text_secondary)
                                .text_size(px(tokens::SMALL.size))
                                .font_family(UI_FONT)
                                .child(format!("{} · {}", approval.capability, approval.target)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(tokens::space::SM))
                                .child(
                                    button(
                                        theme,
                                        gpui::SharedString::from(format!(
                                            "approval-card-review-{}",
                                            approval.id
                                        )),
                                        t!("Revisar").to_string(),
                                        ButtonVariant::Secondary,
                                        ButtonSize::Sm,
                                        false,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.open_approval_dialog(id_open.clone(), cx);
                                        },
                                    )),
                                )
                                .child(
                                    button(
                                        theme,
                                        gpui::SharedString::from(format!(
                                            "approval-card-deny-{}",
                                            approval.id
                                        )),
                                        t!("Negar").to_string(),
                                        ButtonVariant::Ghost,
                                        ButtonSize::Sm,
                                        false,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.decide_approval(
                                                id_deny.clone(),
                                                ApprovalDecision::Deny,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                                .when(!destructive, |el| {
                                    el.child(
                                        button(
                                            theme,
                                            gpui::SharedString::from(format!(
                                                "approval-card-allow-{}",
                                                approval.id
                                            )),
                                            t!("Permitir").to_string(),
                                            ButtonVariant::Primary,
                                            ButtonSize::Sm,
                                            false,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.decide_approval(
                                                    id_allow.clone(),
                                                    ApprovalDecision::AllowOnce,
                                                    cx,
                                                );
                                            }),
                                        ),
                                    )
                                }),
                        ),
                )
                .child(div().w_full().h(px(2.0)).bg(p.bg_active).child(
                    div().h_full().w(relative(ratio)).bg(if remaining <= 20 {
                        p.danger_fg
                    } else {
                        p.warning_fg
                    }),
                ));
            col = col.child(card);
        }
        if self.approvals.len() > 2 {
            col = col.child(
                div()
                    .text_color(p.warning_text)
                    .text_size(px(tokens::SMALL.size))
                    .font_family(UI_FONT)
                    .child(
                        t!("Mais %{count} em Agentes", count = self.approvals.len() - 2)
                            .to_string(),
                    ),
            );
        }
        col.into_any_element()
    }
}
