// SPDX-License-Identifier: GPL-3.0-or-later
//! `ResourceRow` (§4.4): linha 36/30, hover, seleção e foco internos.

use crate::components::status::{status_dot, StatusTone};
use crate::components::{focus_ring_shadow_inner, focus_ring_visible_inner};
use crate::icons::{icon, Icon};
use crate::theme::tokens::{self, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Div, ElementId, SharedString, Stateful};

pub fn container_tone(state: crate::backend::view_models::ContainerState) -> StatusTone {
    use crate::backend::view_models::ContainerState as S;
    match state {
        S::Running => StatusTone::Running,
        S::Stopped | S::Created | S::Unknown => StatusTone::Neutral,
        S::Paused | S::Starting | S::Restarting | S::Stopping => StatusTone::Warning,
        S::Error => StatusTone::Danger,
    }
}

pub fn machine_tone(state: crate::backend::view_models::MachineState) -> StatusTone {
    use crate::backend::view_models::MachineState as S;
    match state {
        S::Running => StatusTone::Running,
        S::Stopped => StatusTone::Neutral,
        S::Starting | S::Stopping | S::Provisioning | S::Unknown => StatusTone::Warning,
        S::Error => StatusTone::Danger,
    }
}

/// Container da linha com estados selected/focused/hover. O chamador anexa
/// `on_click`/`on_mouse_down` e filhos (células).
pub fn row_frame(
    theme: &Theme,
    id: impl Into<ElementId>,
    height: f32,
    selected: bool,
    focused: bool,
    interactive: bool,
) -> Stateful<Div> {
    let p = theme.palette;
    let hover_bg = p.bg_hover;
    let focus = p.focus_ring;
    let base = div()
        .id(id)
        .role(gpui::Role::ListItem)
        .aria_selected(selected)
        .group("resource-row")
        .flex()
        .items_center()
        .gap(px(tokens::space::LG))
        .h(px(height))
        .w_full()
        .px(px(tokens::space::LG))
        .border_b_1()
        .border_color(p.border_subtle)
        .bg(if selected {
            p.bg_selection
        } else {
            p.bg_surface
        })
        .text_color(p.text_primary)
        .text_size(px(tokens::BODY.size))
        .font_family(UI_FONT)
        .focusable()
        .focus_visible(focus_ring_visible_inner(focus));
    let base = if focused {
        base.shadow(focus_ring_shadow_inner(focus))
            .aria_active_descendant()
    } else {
        base
    };
    if interactive {
        // Hover nunca sobrescreve a seleção: linha selecionada permanece com
        // bg.selection; apenas linhas normais ganham bg.hover.
        base.cursor_pointer()
            .when(!selected, move |el| el.hover(move |s| s.bg(hover_bg)))
    } else {
        base
    }
}

/// Coluna de ações da linha com a mesma largura do cabeçalho; ações aparecem
/// em hover/foco/seleção (reveladas pelo chamador), sem overflow.
pub fn actions_cell(children: Vec<AnyElement>, revealed: bool) -> Div {
    let mut el = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_end()
        .gap(px(tokens::space::XS))
        .w(px(crate::patterns::resource_list::ACTIONS_WIDTH));
    for child in children {
        el = el.child(child);
    }
    if revealed {
        el
    } else {
        el.opacity(0.0)
    }
}

/// Célula de nome flexível com truncamento.
pub fn name_cell(theme: &Theme, name: impl Into<SharedString>, medium: bool) -> Div {
    let p = theme.palette;
    div()
        .flex_1()
        .min_w(px(120.0))
        .flex()
        .items_center()
        .gap(px(tokens::space::MD))
        .text_color(p.text_primary)
        .text_size(px(tokens::BODY.size))
        .line_height(px(tokens::BODY.line))
        .font_weight(if medium {
            tokens::BODY_MEDIUM.weight
        } else {
            tokens::BODY.weight
        })
        .truncate()
        .child(name.into())
}

/// Célula de coluna fixa (direita/centro).
pub fn col_cell(theme: &Theme, width: f32, mono: bool) -> Div {
    let p = theme.palette;
    div()
        .flex_none()
        .w(px(width))
        .overflow_hidden()
        .text_color(p.text_secondary)
        .text_size(px(if mono {
            tokens::MONO_SM.size
        } else {
            tokens::SMALL.size
        }))
        .line_height(px(tokens::SMALL.line))
        .whitespace_nowrap()
        .font_family(if mono { tokens::MONO_FONT } else { UI_FONT })
        .truncate()
}

/// Dot + rótulo de status (forma + texto).
pub fn status_cell(
    theme: &Theme,
    tone: StatusTone,
    label: impl Into<SharedString>,
    paused: bool,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(tokens::space::SM))
        .child(status_dot(theme, tone, paused))
        .child(
            div()
                .text_size(px(tokens::SMALL.size))
                .line_height(px(tokens::SMALL.line))
                .text_color(match tone {
                    StatusTone::Danger => theme.palette.danger_text,
                    StatusTone::Running => theme.palette.text_primary,
                    StatusTone::Warning => theme.palette.warning_text,
                    _ => theme.palette.text_secondary,
                })
                .font_family(UI_FONT)
                .truncate()
                .child(label.into()),
        )
}

/// Checkbox visual de 16 px (a seleção é controlada pela linha).
pub fn row_checkbox(theme: &Theme, checked: bool) -> Div {
    let p = theme.palette;
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(size::CHECKBOX))
        .rounded(px(tokens::radius::XS))
        .border_1()
        .border_color(if checked {
            p.accent_fill
        } else {
            p.border_control
        })
        .bg(if checked { p.accent_fill } else { p.bg_raised })
        .text_color(p.text_on_accent)
        .when(checked, |el| {
            el.child(icon(Icon::Check, 12.0, p.text_on_accent))
        })
}
