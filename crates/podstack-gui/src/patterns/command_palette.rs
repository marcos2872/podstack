// SPDX-License-Identifier: GPL-3.0-or-later
//! Paleta de comandos (`Ctrl+K`, §2.5): overlay 560 px no topo 80 px.

use crate::app::AppModel;
use crate::components::focus_ring_visible_inner;
use crate::components::input::input_box;
use crate::theme::tokens::{self, radius, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, MouseButton, Window};
use rust_i18n::t;

impl AppModel {
    pub fn render_command_palette(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.palette_open {
            return div().into_any_element();
        }
        let p = theme.palette;
        let entries = self.filtered_palette();
        let selected = self.palette_index;
        let count = entries.len();
        let palette_focus = self.palette_focus.clone();

        let placeholder = t!("Digite um comando ou recurso…").to_string();
        let input = input_box(
            theme,
            "palette-input",
            &self.palette_query,
            &placeholder,
            &palette_focus,
            false,
            false,
            true,
        )
        .h(px(44.0))
        .border_0()
        .bg(p.bg_overlay)
        .on_mouse_down(MouseButton::Left, {
            let focus = palette_focus.clone();
            move |_, window, cx| window.focus(&focus, cx)
        })
        .on_key_down(cx.listener(|this, event, window, cx| {
            this.on_palette_key(event, window, cx);
        }));

        let max_list_h = (window.viewport_size().height.as_f32() - 180.0).clamp(120.0, 380.0);
        let mut list = div()
            .id("palette-list")
            .role(gpui::Role::List)
            .aria_label(t!("Paleta de comandos").to_string())
            .flex()
            .flex_col()
            .w_full()
            .max_h(px(max_list_h))
            .overflow_y_scroll()
            .scrollbar_width(px(4.0))
            .pb(px(tokens::space::SM));
        if entries.is_empty() {
            list = list.child(
                div()
                    .p(px(tokens::space::XL))
                    .text_color(p.text_secondary)
                    .text_size(px(tokens::BODY.size))
                    .font_family(UI_FONT)
                    .child(
                        t!(
                            "Nenhum comando ou recurso encontrado para “%{query}”.",
                            query = self.palette_query
                        )
                        .to_string(),
                    ),
            );
        }
        let mut last_group = "";
        for (idx, entry) in entries.into_iter().enumerate() {
            if entry.group != last_group {
                last_group = entry.group;
                list = list.child(
                    div()
                        .px(px(tokens::space::LG))
                        .pt(px(tokens::space::MD))
                        .pb(px(tokens::space::XS))
                        .text_color(p.text_muted)
                        .text_size(px(tokens::LABEL.size))
                        .font_weight(tokens::LABEL.weight)
                        .font_family(UI_FONT)
                        .child(entry.group.to_string()),
                );
            }
            let active = idx == selected;
            let hover = p.bg_hover;
            let focus = p.focus_ring;
            let command = entry.command.clone();
            list = list.child(
                div()
                    .id(("palette-entry", idx))
                    .role(gpui::Role::MenuItem)
                    .aria_selected(active)
                    .when(active, |el| el.aria_active_descendant())
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .h(px(size::ROW))
                    .mx(px(tokens::space::SM))
                    .px(px(tokens::space::MD))
                    .rounded(px(radius::SM))
                    .bg(if active { p.bg_selection } else { p.bg_overlay })
                    .text_color(p.text_primary)
                    .text_size(px(tokens::BODY.size))
                    .font_family(UI_FONT)
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(focus_ring_visible_inner(focus))
                    .when(!active, move |el| el.hover(move |s| s.bg(hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.execute_palette(command.clone(), cx);
                    }))
                    .child(div().flex_1().min_w(px(0.0)).truncate().child(entry.label))
                    .child(
                        div()
                            .flex_none()
                            .text_color(if active {
                                p.text_secondary
                            } else {
                                p.text_muted
                            })
                            .text_size(px(tokens::MONO_SM.size))
                            .font_family(tokens::MONO_FONT)
                            .child(entry.hint),
                    ),
            );
        }

        let card = div()
            .id("palette-card")
            .role(gpui::Role::Dialog)
            .aria_label(t!("Paleta de comandos").to_string())
            .flex()
            .flex_col()
            .w(px(size::PALETTE))
            .rounded(px(radius::MD))
            .border_1()
            .border_color(p.border_default)
            .bg(p.bg_overlay)
            .shadow_2xl()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .h(px(44.0))
                    .px(px(tokens::space::LG))
                    .border_b_1()
                    .border_color(p.border_subtle)
                    .child(
                        div()
                            .text_color(p.text_muted)
                            .text_size(px(tokens::size::ICON))
                            .child("⌕"),
                    )
                    .child(input.flex_1()),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::LG))
                    .h(px(28.0))
                    .px(px(tokens::space::LG))
                    .border_t_1()
                    .border_color(p.border_subtle)
                    .text_color(p.text_secondary)
                    .text_size(px(tokens::MONO_SM.size))
                    .font_family(tokens::MONO_FONT)
                    .whitespace_nowrap()
                    .child(format!(
                        "↑↓ {} · Enter {} · Tab {} · Esc {}",
                        t!("navegar"),
                        t!("abrir"),
                        t!("grupo"),
                        t!("fechar")
                    ))
                    .child(div().flex_1())
                    .child(format!(
                        "{}/{}",
                        if count == 0 { 0 } else { selected + 1 },
                        count
                    )),
            );

        div()
            .id("palette-scrim")
            .absolute()
            .top(px(0.0))
            .left(px(0.0))
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(80.0))
            .bg(theme.scrim())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close_palette(cx);
                }),
            )
            .child(card)
            .into_any_element()
    }
}
