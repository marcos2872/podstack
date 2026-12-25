// SPDX-License-Identifier: GPL-3.0-or-later
//! Biblioteca da GUI GPUI do PodStack (port Rust+GPUI).
//! O binário `podstack-gui` apenas chama [`run`]; os testes unitários puros
//! vivem nos módulos desta biblioteca. Ver `docs/port/14-gui.md`.

#![allow(dead_code)]

pub mod app;
pub mod backend;
pub mod components;
pub mod filter;
pub mod format;
pub mod i18n;
pub mod icons;
pub mod patterns;
pub mod selection;
pub mod theme;
pub mod validation;
pub mod views;

rust_i18n::i18n!("locales", fallback = "pt-BR");

use app::AppModel;
use gpui::prelude::*;
use gpui::{size, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use gpui_platform::application;

/// Inicia a aplicação GPUI (uma janela 1280×800; mínima 960×600).
pub fn run() {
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
        cx.open_window(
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
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
