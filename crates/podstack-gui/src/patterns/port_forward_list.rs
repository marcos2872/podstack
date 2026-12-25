// SPDX-License-Identifier: GPL-3.0-or-later
//! `PortForwardList` (§4.16): SSH fixo + portas da máquina com remoção.

use crate::backend::view_models::MachinePortVm;
use crate::components::badge::{badge, BadgeKind};
use crate::theme::tokens::{self, radius, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, IntoElement};
use rust_i18n::t;

pub fn port_forward_table<F>(
    theme: &Theme,
    ssh_target: &str,
    ports: &[MachinePortVm],
    mut render_actions: F,
) -> AnyElement
where
    F: FnMut(u16) -> Option<AnyElement>,
{
    let p = theme.palette;
    let mut body = div()
        .flex()
        .flex_col()
        .w_full()
        .border_1()
        .border_color(p.border_subtle)
        .rounded(px(radius::SM))
        .overflow_hidden();
    // Linha SSH fixa (cadeado, sem remover)
    body = body.child(
        div()
            .flex()
            .items_center()
            .gap(px(tokens::space::LG))
            .h(px(32.0))
            .px(px(tokens::space::LG))
            .border_b_1()
            .border_color(p.border_subtle)
            .bg(p.bg_raised)
            .text_size(px(tokens::SMALL.size))
            .font_family(UI_FONT)
            .text_color(p.text_secondary)
            .child(
                div()
                    .flex_none()
                    .w(px(92.0))
                    .whitespace_nowrap()
                    .child("SSH"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .child(ssh_target.to_string()),
            )
            .child(badge(theme, "fixo", BadgeKind::Neutral)),
    );
    if ports.is_empty() {
        body = body.child(
            div()
                .p(px(tokens::space::XL))
                .text_color(p.text_secondary)
                .text_size(px(tokens::SMALL.size))
                .font_family(UI_FONT)
                .child(t!("Nenhuma porta encaminhada além do SSH.").to_string()),
        );
    }
    for port in ports {
        let host = port.host_port;
        let mut row = div()
            .flex()
            .items_center()
            .gap(px(tokens::space::LG))
            .h(px(32.0))
            .px(px(tokens::space::LG))
            .border_b_1()
            .border_color(p.border_subtle)
            .text_size(px(tokens::MONO_SM.size))
            .font_family(tokens::MONO_FONT)
            .text_color(p.text_primary)
            .child(
                div()
                    .flex_none()
                    .w(px(92.0))
                    .whitespace_nowrap()
                    .child(format!("{} → {}", port.host_port, port.guest_port)),
            )
            .child(div().flex_none().w(px(48.0)).child(badge(
                theme,
                port.protocol.to_uppercase(),
                BadgeKind::Neutral,
            )))
            .child(div().flex_none().w(px(86.0)).child(if port.bind_lan {
                badge(theme, "⚠ LAN", BadgeKind::Warning)
            } else {
                badge(theme, "localhost", BadgeKind::Neutral)
            }))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .font_family(UI_FONT)
                    .text_color(p.text_secondary)
                    .truncate()
                    .child(port.label.clone()),
            );
        if let Some(action) = render_actions(host) {
            row = row.child(action);
        }
        body = body.child(row);
    }
    body.into_any_element()
}
