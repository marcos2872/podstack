// SPDX-License-Identifier: GPL-3.0-or-later
//! Composições reutilizáveis (`app_shell`, `sidebar`, `toolbar`, `inspector`,
//! `resource_list`, `log_view`, `approval_*`, ...). Ver §8.3 do design system.

pub mod agents_overview;
pub mod announcer;
pub mod app_shell;
pub mod approval_center;
pub mod approval_dialog;
pub mod audit_log;
pub mod command_palette;
pub mod confirm_dialog;
pub mod connections_table;
pub mod file_browser;
pub mod inspector;
pub mod log_view;
pub mod page_header;
pub mod port_forward_list;
pub mod resource_list;
pub mod resource_row;
pub mod sidebar;
pub mod sparkline;
pub mod stat_card;
pub mod toolbar;

use gpui::{App, ClickEvent, Window};
use std::rc::Rc;

/// Callback de clique reutilizável em patterns.
pub type ClickCb = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

use gpui::Context;

/// Converte um `Context::listener` em `ClickCb` para props de components/patterns.
pub fn listener_cb<T: 'static>(
    cx: &Context<T>,
    f: impl Fn(&mut T, &ClickEvent, &mut Window, &mut Context<T>) + 'static,
) -> ClickCb {
    Rc::new(cx.listener(f))
}
