// SPDX-License-Identifier: GPL-3.0-or-later
//! `PortForwardList` (§4.16): SSH fixo + portas da máquina com remoção.

use crate::backend::view_models::MachinePortVm;
use crate::components::badge::{badge, BadgeKind};
use crate::theme::tokens::{self, radius, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Div, ElementId, IntoElement};
use rust_i18n::t;

/// Larguras fixas das colunas (compartilhadas entre cabeçalho e linhas).
const COL_FORWARD_W: f32 = 120.0;
const COL_PROTOCOL_W: f32 = 78.0;
const COL_BIND_W: f32 = 86.0;
const COL_ACTION_W: f32 = size::TARGET_MIN + 16.0;
const COL_GAP: f32 = tokens::space::LG;

fn column_header(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<gpui::SharedString>,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .role(gpui::Role::ColumnHeader)
        .text_color(theme.palette.text_muted)
        .text_size(px(tokens::LABEL.size))
        .font_weight(tokens::LABEL.weight)
        .font_family(UI_FONT)
        .whitespace_nowrap()
        .child(label.into())
}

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
        .id("port-forward-table")
        .flex()
        .flex_col()
        .w_full()
        .border_1()
        .border_color(p.border_subtle)
        .rounded(px(radius::SM))
        .overflow_hidden()
        .bg(p.bg_surface)
        .role(gpui::Role::Table)
        .aria_label(t!("Portas encaminhadas").to_string());

    // Cabeçalho de colunas alinhado às linhas (SSH + portas).
    body = body.child(
        div()
            .id("port-forward-header")
            .role(gpui::Role::Row)
            .flex()
            .items_center()
            .gap(px(COL_GAP))
            .h(theme.table_header_h())
            .px(px(tokens::space::LG))
            .border_b_1()
            .border_color(p.border_subtle)
            .bg(p.bg_raised)
            .child(div().flex_none().w(px(COL_FORWARD_W)).child(column_header(
                theme,
                "port-col-forward",
                t!("LOCAL → DESTINO").to_string(),
            )))
            .child(div().flex_none().w(px(COL_PROTOCOL_W)).child(column_header(
                theme,
                "port-col-protocol",
                t!("PROTOCOLO").to_string(),
            )))
            .child(div().flex_none().w(px(COL_BIND_W)).child(column_header(
                theme,
                "port-col-bind",
                t!("REDE").to_string(),
            )))
            .child(div().flex_1().min_w(px(0.0)).child(column_header(
                theme,
                "port-col-label",
                t!("RÓTULO").to_string(),
            )))
            .child(
                div()
                    .flex_none()
                    .w(px(COL_ACTION_W))
                    .flex()
                    .justify_end()
                    .child(column_header(
                        theme,
                        "port-col-action",
                        t!("AÇÃO").to_string(),
                    )),
            ),
    );

    // Linha SSH fixa (sem remover)
    body = body.child(
        div()
            .id("port-forward-ssh")
            .role(gpui::Role::Row)
            .flex()
            .items_center()
            .gap(px(COL_GAP))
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
                    .w(px(COL_FORWARD_W))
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
            .child(badge(theme, t!("fixo").to_string(), BadgeKind::Neutral)),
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
    for (port_index, port) in ports.iter().enumerate() {
        let host = port.host_port;
        let mut row = div()
            .id(("port-forward-row", port_index))
            .role(gpui::Role::Row)
            .flex()
            .items_center()
            .gap(px(COL_GAP))
            .h(px(32.0))
            .px(px(tokens::space::LG))
            .border_b_1()
            .border_color(p.border_subtle)
            .text_size(px(tokens::MONO_SM.size))
            .font_family(tokens::MONO_FONT)
            .text_color(p.text_primary)
            .child(
                div()
                    .id(("port-cell-forward", port_index))
                    .role(gpui::Role::Cell)
                    .flex_none()
                    .w(px(COL_FORWARD_W))
                    .whitespace_nowrap()
                    .child(format!("{} → {}", port.host_port, port.guest_port)),
            )
            .child(
                div()
                    .id(("port-cell-protocol", port_index))
                    .role(gpui::Role::Cell)
                    .flex_none()
                    .w(px(COL_PROTOCOL_W))
                    .child(badge(
                        theme,
                        port.protocol.to_uppercase(),
                        BadgeKind::Neutral,
                    )),
            )
            .child(
                div()
                    .id(("port-cell-bind", port_index))
                    .role(gpui::Role::Cell)
                    .flex_none()
                    .w(px(COL_BIND_W))
                    .child(if port.bind_lan {
                        badge(theme, t!("LAN").to_string(), BadgeKind::Warning)
                    } else {
                        badge(theme, t!("localhost").to_string(), BadgeKind::Neutral)
                    }),
            )
            .child(
                div()
                    .id(("port-cell-label", port_index))
                    .role(gpui::Role::Cell)
                    .flex_1()
                    .min_w(px(0.0))
                    .font_family(UI_FONT)
                    .text_color(p.text_secondary)
                    .truncate()
                    .child(port.label.clone()),
            );
        let action = render_actions(host);
        row = row.child(
            div()
                .flex_none()
                .w(px(COL_ACTION_W))
                .flex()
                .justify_end()
                .when_some(action, |el, action| el.child(action)),
        );
        body = body.child(row);
    }
    body.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_columns_leave_room_for_label() {
        // No detalhe da máquina (>= ~700 px úteis) o rótulo flexível mantém espaço.
        let fixed = COL_FORWARD_W
            + COL_PROTOCOL_W
            + COL_BIND_W
            + COL_ACTION_W
            + COL_GAP * 4.0
            + tokens::space::LG * 2.0;
        assert!(fixed < 480.0, "colunas fixas somam {fixed} px");
        const { assert!(COL_FORWARD_W >= 100.0, "host → guest cabe em uma linha") };
        const { assert!(COL_ACTION_W >= size::TARGET_MIN) };
    }
}
