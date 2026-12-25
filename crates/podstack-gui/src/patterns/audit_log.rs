// SPDX-License-Identifier: GPL-3.0-or-later
//! Tabela de auditoria + inspetor do evento (§9.3).

use crate::backend::view_models::{AuditEventVm, AuditResult};
use crate::components::badge::{badge, BadgeKind};
use crate::components::focus_ring_visible_inner;
use crate::components::key_value::key_value_row;
use crate::format::{format_audit_time, format_duration_ms, short_id};
use crate::patterns::ClickCb;
use crate::theme::tokens::{self, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, Div, SharedString};
use rust_i18n::t;

pub fn audit_result_badge(theme: &Theme, result: AuditResult) -> Div {
    let kind = match result {
        AuditResult::AllowedAuto => BadgeKind::Success,
        AuditResult::AllowedUser => BadgeKind::Accent,
        AuditResult::DeniedUser | AuditResult::DeniedTimeout | AuditResult::DeniedPolicy => {
            BadgeKind::Warning
        }
        AuditResult::Error => BadgeKind::Danger,
    };
    let label = match result {
        AuditResult::AllowedAuto => t!("Permitida · automática").to_string(),
        AuditResult::AllowedUser => t!("Permitida por você").to_string(),
        AuditResult::DeniedUser => t!("Negada · você").to_string(),
        AuditResult::DeniedTimeout => t!("Negada · tempo esgotado").to_string(),
        AuditResult::DeniedPolicy => t!("Negada · política").to_string(),
        AuditResult::Error => t!("Erro").to_string(),
    };
    badge(theme, label, kind)
}

pub fn audit_header(theme: &Theme) -> Div {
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
        .child(div().flex_none().w(px(132.0)).child(t!("HORA").to_string()))
        .child(
            div()
                .flex_none()
                .w(px(120.0))
                .child(t!("AGENTE").to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(140.0))
                .child(t!("AÇÃO").to_string()),
        )
        .child(
            div()
                .flex_none()
                .w(px(110.0))
                .child(t!("RECURSO").to_string()),
        )
        .child(
            div()
                .flex_none()
                .w(px(160.0))
                .child(t!("RESULTADO").to_string()),
        )
}

pub fn audit_row(
    theme: &Theme,
    event: &AuditEventVm,
    selected: bool,
    now: chrono::DateTime<chrono::Utc>,
    on_select: ClickCb,
) -> gpui::Stateful<Div> {
    let p = theme.palette;
    let hover = p.bg_hover;
    let focus = p.focus_ring;
    div()
        .id(SharedString::from(format!("audit-row-{}", event.id)))
        .role(gpui::Role::ListItem)
        .aria_selected(selected)
        .aria_label(format!(
            "{} {} {} {}",
            event.agent_identity(),
            event.action_label,
            event.resource,
            event.result.label_key()
        ))
        .flex()
        .items_center()
        .gap(px(tokens::space::LG))
        .h(px(theme.row_h().as_f32()))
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
                .flex_none()
                .w(px(132.0))
                .whitespace_nowrap()
                .text_color(p.text_secondary)
                .text_size(px(tokens::MONO_SM.size))
                .font_family(tokens::MONO_FONT)
                .child(format_audit_time(event.ts, now)),
        )
        .child(
            div()
                .flex_none()
                .w(px(120.0))
                .text_color(p.text_primary)
                .truncate()
                .child(event.agent_identity()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(140.0))
                .truncate()
                .child(event.action_label.clone()),
        )
        .child(
            div()
                .flex_none()
                .w(px(110.0))
                .text_color(p.text_secondary)
                .text_size(px(tokens::MONO_SM.size))
                .font_family(tokens::MONO_FONT)
                .truncate()
                .child(event.resource.clone()),
        )
        .child(
            div()
                .flex_none()
                .w(px(160.0))
                .overflow_hidden()
                .child(audit_result_badge(theme, event.result)),
        )
}

/// Corpo do inspetor do evento de auditoria (valores redigidos).
pub fn audit_event_detail(
    theme: &Theme,
    event: &AuditEventVm,
    now: chrono::DateTime<chrono::Utc>,
) -> Div {
    let p = theme.palette;
    let time = event
        .ts
        .map(|ts| {
            format!(
                "{} ({})",
                ts.with_timezone(&chrono::Local).format("%H:%M:%S"),
                format_audit_time(Some(ts), now)
            )
        })
        .unwrap_or_else(|| "—".to_string());
    div()
        .flex()
        .flex_col()
        .gap(px(tokens::space::XS))
        .w_full()
        .child(
            div()
                .text_color(p.text_muted)
                .text_size(px(tokens::LABEL.size))
                .font_weight(tokens::LABEL.weight)
                .font_family(UI_FONT)
                .child(t!("DETALHES DO EVENTO").to_string()),
        )
        .child(key_value_row(theme, &t!("ID"), &short_id(&event.id), true))
        .child(key_value_row(theme, &t!("Hora"), &time, false))
        .child(key_value_row(
            theme,
            &t!("Origem"),
            &format!("{} · {}", event.agent_identity(), event.origin),
            false,
        ))
        .child(key_value_row(
            theme,
            &t!("Ação"),
            event
                .command
                .as_deref()
                .unwrap_or(&format!("{} ({})", event.action_label, event.capability)),
            true,
        ))
        .child(key_value_row(theme, &t!("Política"), &event.policy, false))
        .child(key_value_row(theme, &t!("Decisão"), &event.decision, false))
        .child(key_value_row(
            theme,
            &t!("Args"),
            &event.args_redacted,
            true,
        ))
        .child(key_value_row(
            theme,
            &t!("Resultado"),
            &format!(
                "{} · {}",
                event.result.label_key(),
                event
                    .duration_ms
                    .map(|ms| format_duration_ms(ms, crate::i18n::is_pt_br()))
                    .unwrap_or_else(|| "—".to_string())
            ),
            false,
        ))
        .when_some(event.exit_code, |el, code| {
            el.child(key_value_row(
                theme,
                &t!("Código de saída"),
                &code.to_string(),
                true,
            ))
        })
        .when_some(event.trace_id.as_ref(), |el, trace| {
            el.child(key_value_row(theme, &t!("Trace"), &short_id(trace), true))
        })
}
