// SPDX-License-Identifier: GPL-3.0-or-later
//! GUI GPUI do PodStack (port Rust+GPUI). Ver `docs/port/14-gui.md`.

#[macro_use]
extern crate rust_i18n;

rust_i18n::i18n!("locales", fallback = "pt-BR");

mod app;
mod backend;
mod components;
mod filter;
mod format;
mod i18n;
mod patterns;
mod selection;
mod theme;
mod validation;
mod views;

use app::AppModel;
use gpui::prelude::*;
use gpui::{size, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use gpui_platform::application;

fn main() {
    application().run(|cx: &mut gpui::App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(
            None,
            size(
                gpui::px(theme::tokens::size::WINDOW_DEFAULT_W),
                gpui::px(theme::tokens::size::WINDOW_DEFAULT_H),
            ),
            cx,
        );
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("PodStack".into()),
                    ..Default::default()
                }),
                app_id: Some("dev.podstack.PodStack".into()),
                window_min_size: Some(size(
                    gpui::px(theme::tokens::size::WINDOW_MIN_W),
                    gpui::px(theme::tokens::size::WINDOW_MIN_H),
                )),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| AppModel::new(window, cx)),
        );
        if let Err(err) = opened {
            eprintln!("podstack-gui: falha ao abrir janela: {err}");
            cx.quit();
            return;
        }
        cx.activate(true);
    });
}
