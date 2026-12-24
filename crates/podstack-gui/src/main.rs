// SPDX-License-Identifier: GPL-3.0-or-later
//! Esqueleto mínimo da GUI PodStack em GPUI.
//!
//! Compila separadamente (gpui + gpui-component são pesados): use
//! `CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 cargo check -p podstack-gui`
//! apenas quando houver recursos para isso. O agente de GUI substitui esta
//! janela vazia pelo app shell (ver `docs/port/05-design-system.md`).

mod theme;

use gpui::{
    div, prelude::*, px, rgb, size, App, Bounds, Context, Render, Window, WindowBounds,
    WindowOptions,
};
use gpui_platform::application;

struct PodStackApp;

impl Render for PodStackApp {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(theme::tokens::BG_CANVAS_DARK))
            .text_color(rgb(theme::tokens::TEXT_PRIMARY_DARK))
            .child("PodStack")
    }
}

fn main() {
    application().run(|cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
        if let Err(err) = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(|_| PodStackApp),
        ) {
            eprintln!("podstack-gui: falha ao abrir janela: {err}");
            cx.quit();
            return;
        }
        cx.activate(true);
    });
}
