// SPDX-License-Identifier: GPL-3.0-or-later
//! Overlays de diálogo (criar/puxar/editar) e menus (contexto/ordenação).

use crate::app::{AppModel, ContextMenuAction, ContextMenuTarget, DialogState, MenuKind, OpenMenu};
use crate::backend::view_models::SettingsCategory;
use crate::backend::BackendCommand;
use crate::components::banner::{banner, BannerKind};
use crate::components::button::{button, dialog_button, ButtonSize, ButtonVariant};
use crate::components::checkbox::checkbox;
use crate::components::dialog::{dialog_body, dialog_card, dialog_footer, dialog_header, scrim};
use crate::components::input::{field_shell, input_box};
use crate::components::menu::{menu_item, menu_panel, menu_separator};
use crate::components::progress::progress_bar;
use crate::theme::tokens::{self, size, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, MouseButton, SharedString, Window};
use rust_i18n::t;

impl AppModel {
    pub fn render_dialog_overlay(
        &mut self,
        theme: &Theme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(dialog) = self.dialog.clone() else {
            return div().into_any_element();
        };
        let dialog_busy = matches!(&dialog, DialogState::PullImage { busy: true, .. });
        let p = theme.palette;
        let title = match &dialog {
            DialogState::NewContainer(_) => t!("Novo container").to_string(),
            DialogState::PullImage { .. } => t!("Puxar imagem").to_string(),
            DialogState::NewVolume { .. } => t!("Criar volume").to_string(),
            DialogState::NewNetwork { .. } => t!("Criar rede").to_string(),
            DialogState::NewMachine(_) => t!("Criar máquina").to_string(),
            DialogState::CreateSnapshot { .. } => t!("Criar snapshot").to_string(),
            DialogState::AddPort { .. } => t!("Adicionar porta").to_string(),
            DialogState::CloneMachine { .. } => t!("Clonar máquina").to_string(),
            DialogState::EditMachine { .. } => t!("Editar recursos").to_string(),
            DialogState::EditSetting { .. } => t!("Editar configuração").to_string(),
        };
        let form_focus = self.form_focus.clone();
        let mut body = dialog_body(theme);
        let width: f32;
        let mut can_submit = true;

        macro_rules! field {
            ($cx:expr, $idx:expr, $value:expr, $placeholder:expr, $mono:expr, $invalid:expr) => {{
                let focus = form_focus
                    .get($idx)
                    .cloned()
                    .unwrap_or_else(|| form_focus[0].clone());
                let focus_click = focus.clone();
                let idx = $idx;
                input_box(
                    theme,
                    ("dialog-field", idx),
                    $value,
                    $placeholder,
                    &focus,
                    $mono,
                    $invalid,
                    true,
                )
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    window.focus(&focus_click, cx)
                })
                .on_key_down($cx.listener(
                    move |this, event: &gpui::KeyDownEvent, window, cx| {
                        this.on_dialog_key(idx, event, window, cx);
                    },
                ))
            }};
        }

        match dialog.clone() {
            DialogState::NewContainer(form) => {
                width = size::DIALOG_LG;
                let err = form.error.clone();
                let err_field = form.error_field;
                let err_text = |field: usize| -> Option<String> {
                    if err_field == field {
                        err.as_ref().map(crate::i18n::field_error_text)
                    } else {
                        None
                    }
                };
                let mut grid = div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(tokens::space::XL))
                    .w_full();
                grid = grid.child(field_shell(
                    theme,
                    &t!("Imagem"),
                    err_text(0).as_deref(),
                    Some(t!("Obrigatória (nome:tag)").to_string().as_str()),
                    field!(cx, 0, &form.image, "nginx:1.27", true, err_field == 0),
                    None,
                ));
                grid = grid.child(field_shell(
                    theme,
                    &t!("Nome"),
                    err_text(1).as_deref(),
                    Some(t!("Opcional, RFC 1123").to_string().as_str()),
                    field!(cx, 1, &form.name, "api", false, err_field == 1),
                    None,
                ));
                grid = grid.child(field_shell(
                    theme,
                    &t!("Portas"),
                    err_text(2).as_deref(),
                    Some(
                        t!("host:container, separadas por vírgula")
                            .to_string()
                            .as_str(),
                    ),
                    field!(cx, 2, &form.ports, "8080:80", true, err_field == 2),
                    None,
                ));
                grid = grid.child(field_shell(
                    theme,
                    &t!("Volumes"),
                    err_text(3).as_deref(),
                    Some(
                        t!("/host/path:/container/path[:ro], separados por vírgula")
                            .to_string()
                            .as_str(),
                    ),
                    field!(
                        cx,
                        3,
                        &form.volumes,
                        "/home/user/src:/src",
                        true,
                        err_field == 3
                    ),
                    None,
                ));
                grid = grid.child(field_shell(
                    theme,
                    &t!("Variáveis"),
                    err_text(4).as_deref(),
                    Some(
                        t!("CHAVE=valor, separadas por vírgula")
                            .to_string()
                            .as_str(),
                    ),
                    field!(cx, 4, &form.env, "PORT=8080", true, err_field == 4),
                    None,
                ));
                body = body.child(grid);
                let more_label = if form.show_more {
                    t!("▾ Mais opções").to_string()
                } else {
                    t!("▸ Mais opções").to_string()
                };
                body = body.child(
                    button(
                        theme,
                        "container-more-options",
                        more_label,
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(DialogState::NewContainer(f)) = this.dialog.as_mut() {
                            f.show_more = !f.show_more;
                        }
                        cx.notify();
                    })),
                );
                if form.show_more {
                    let mut more = div()
                        .grid()
                        .grid_cols(2)
                        .gap(px(tokens::space::XL))
                        .w_full();
                    more = more.child(field_shell(
                        theme,
                        &t!("Comando"),
                        err_text(5).as_deref(),
                        None,
                        field!(cx, 5, &form.command, "/bin/sh", true, err_field == 5),
                        None,
                    ));
                    more = more.child(field_shell(
                        theme,
                        &t!("Diretório de trabalho"),
                        err_text(6).as_deref(),
                        None,
                        field!(cx, 6, &form.workdir, "/app", true, err_field == 6),
                        None,
                    ));
                    more = more.child(field_shell(
                        theme,
                        &t!("Usuário"),
                        err_text(7).as_deref(),
                        None,
                        field!(cx, 7, &form.user, "root", true, err_field == 7),
                        None,
                    ));
                    more = more.child(field_shell(
                        theme,
                        &t!("Política de reinício"),
                        err_text(8).as_deref(),
                        Some(
                            t!("no, on-failure, always, unless-stopped")
                                .to_string()
                                .as_str(),
                        ),
                        field!(
                            cx,
                            8,
                            &form.restart_policy,
                            "unless-stopped",
                            true,
                            err_field == 8
                        ),
                        None,
                    ));
                    more = more.child(field_shell(
                        theme,
                        &t!("CPUs"),
                        err_text(9).as_deref(),
                        None,
                        field!(cx, 9, &form.cpus, "1.0", true, err_field == 9),
                        None,
                    ));
                    more = more.child(field_shell(
                        theme,
                        &t!("Memória (MB)"),
                        err_text(10).as_deref(),
                        None,
                        field!(cx, 10, &form.memory_mb, "512", true, err_field == 10),
                        Some("MB"),
                    ));
                    body = body.child(more);
                }
                if let Some(err) = form.error.as_ref() {
                    body = body.child(
                        banner(
                            theme,
                            BannerKind::Danger,
                            t!("Verifique o formulário").to_string(),
                            crate::i18n::field_error_text(err),
                        )
                        .into_any_element(),
                    );
                }
            }
            DialogState::PullImage {
                reference,
                error,
                busy,
            } => {
                width = size::DIALOG_MD;
                can_submit = !busy;
                body = body.child(field_shell(
                    theme,
                    &t!("Imagem"),
                    error.as_deref(),
                    Some(t!("Formato nome:tag").to_string().as_str()),
                    field!(cx, 0, &reference, "nginx:1.27", true, error.is_some()),
                    None,
                ));
                if let Some(err) = error {
                    body = body.child(
                        banner(
                            theme,
                            BannerKind::Danger,
                            t!("Falha ao puxar imagem").to_string(),
                            err.clone(),
                        )
                        .into_any_element(),
                    );
                }
                if busy
                    || self
                        .inflight
                        .contains(&crate::backend::rpc::ResourceKind::Images)
                {
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(tokens::space::SM))
                            .w_full()
                            .child(
                                div()
                                    .text_color(p.text_secondary)
                                    .text_size(px(tokens::SMALL.size))
                                    .font_family(UI_FONT)
                                    .child(t!("Puxando camadas…").to_string()),
                            )
                            .child(progress_bar(theme, None, None)),
                    );
                }
            }
            DialogState::NewVolume {
                name,
                driver,
                error,
            } => {
                width = size::DIALOG_SM;
                body = body
                    .child(field_shell(
                        theme,
                        &t!("Nome"),
                        error.as_ref().map(crate::i18n::field_error_text).as_deref(),
                        Some(
                            t!("RFC 1123: minúsculas, números e hífen")
                                .to_string()
                                .as_str(),
                        ),
                        field!(cx, 0, &name, "pgdata", false, error.is_some()),
                        None,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(tokens::space::SM))
                            .child(
                                div()
                                    .text_color(p.text_secondary)
                                    .text_size(px(tokens::SMALL.size))
                                    .font_family(UI_FONT)
                                    .child(t!("Driver").to_string()),
                            )
                            .child(segmented_driver(
                                theme,
                                "volume-driver",
                                &driver,
                                &["local"],
                                cx,
                            )),
                    );
            }
            DialogState::NewNetwork {
                name,
                driver,
                subnet,
                gateway,
                error,
                error_field,
            } => {
                width = size::DIALOG_MD;
                let mut grid = div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(tokens::space::XL))
                    .w_full();
                let err_for = |field: usize| -> Option<String> {
                    if error_field == field {
                        error.as_ref().map(crate::i18n::field_error_text)
                    } else {
                        None
                    }
                };
                grid = grid.child(field_shell(
                    theme,
                    &t!("Nome"),
                    err_for(0).as_deref(),
                    None,
                    field!(cx, 0, &name, "backend", false, error_field == 0),
                    None,
                ));
                grid = grid.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(tokens::space::SM))
                        .w_full()
                        .child(
                            div()
                                .text_color(p.text_secondary)
                                .text_size(px(tokens::SMALL.size))
                                .font_family(UI_FONT)
                                .child(t!("Driver").to_string()),
                        )
                        .child(segmented_driver(
                            theme,
                            "network-driver",
                            &driver,
                            &["bridge", "macvlan", "ipvlan"],
                            cx,
                        )),
                );
                grid = grid.child(field_shell(
                    theme,
                    &t!("Subnet (CIDR)"),
                    err_for(2).as_deref(),
                    Some(t!("Opcional; CIDR IPv4").to_string().as_str()),
                    field!(cx, 2, &subnet, "10.88.0.0/24", true, error_field == 2),
                    None,
                ));
                grid = grid.child(field_shell(
                    theme,
                    &t!("Gateway"),
                    err_for(3).as_deref(),
                    Some(t!("Opcional, IPv4").to_string().as_str()),
                    field!(cx, 3, &gateway, "10.88.0.1", true, error_field == 3),
                    None,
                ));
                body = body.child(grid);
                if let Some(err) = error.as_ref() {
                    body = body.child(
                        banner(
                            theme,
                            BannerKind::Danger,
                            t!("Verifique o formulário").to_string(),
                            crate::i18n::field_error_text(err),
                        )
                        .into_any_element(),
                    );
                }
            }
            DialogState::NewMachine(form) => {
                width = size::DIALOG_XL;
                let err_text = |field: usize| -> Option<String> {
                    if form.error_field == field {
                        form.error.as_ref().map(crate::i18n::field_error_text)
                    } else {
                        None
                    }
                };
                let mut grid = div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(tokens::space::XL))
                    .w_full();
                grid = grid.child(field_shell(
                    theme,
                    &t!("Nome"),
                    err_text(0).as_deref(),
                    Some(t!("RFC 1123 único").to_string().as_str()),
                    field!(cx, 0, &form.name, "web-01", false, form.error_field == 0),
                    None,
                ));
                grid = grid.child(field_shell(
                    theme,
                    &t!("Distro / versão"),
                    err_text(1).as_deref(),
                    Some(t!("Formato distro:versão").to_string().as_str()),
                    field!(
                        cx,
                        1,
                        &form.distro,
                        "ubuntu:24.04",
                        true,
                        form.error_field == 1
                    ),
                    None,
                ));
                grid = grid.child(field_shell(
                    theme,
                    &t!("CPUs"),
                    err_text(2).as_deref(),
                    None,
                    field!(cx, 2, &form.cpus, "2", true, form.error_field == 2),
                    None,
                ));
                grid = grid.child(field_shell(
                    theme,
                    &t!("Memória"),
                    err_text(3).as_deref(),
                    None,
                    field!(cx, 3, &form.memory_gib, "4", true, form.error_field == 3),
                    Some("GiB"),
                ));
                grid = grid.child(field_shell(
                    theme,
                    &t!("Disco"),
                    err_text(4).as_deref(),
                    None,
                    field!(cx, 4, &form.disk_gib, "40", true, form.error_field == 4),
                    Some("GiB"),
                ));
                grid = grid.child(field_shell(
                    theme,
                    &t!("Usuário"),
                    err_text(5).as_deref(),
                    None,
                    field!(cx, 5, &form.user, "dev", false, form.error_field == 5),
                    None,
                ));
                body = body.child(grid);
                body = body.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(tokens::space::XL))
                        .child(
                            checkbox(
                                theme,
                                "machine-ssh",
                                form.ssh,
                                false,
                                t!("Acesso SSH").to_string(),
                                false,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(DialogState::NewMachine(f)) = this.dialog.as_mut() {
                                    f.ssh = !f.ssh;
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            checkbox(
                                theme,
                                "machine-agent",
                                form.forward_ssh_agent && !form.isolated,
                                false,
                                t!("Encaminhar SSH agent").to_string(),
                                form.isolated,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(DialogState::NewMachine(f)) = this.dialog.as_mut() {
                                    if !f.isolated {
                                        f.forward_ssh_agent = !f.forward_ssh_agent;
                                    }
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            checkbox(
                                theme,
                                "machine-isolated",
                                form.isolated,
                                false,
                                t!("Modo isolado").to_string(),
                                false,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(DialogState::NewMachine(f)) = this.dialog.as_mut() {
                                    f.isolated = !f.isolated;
                                    if f.isolated {
                                        f.forward_ssh_agent = false;
                                    }
                                }
                                cx.notify();
                            })),
                        ),
                );
                if form.isolated {
                    body = body.child(
                        div()
                            .px(px(tokens::space::LG))
                            .py(px(tokens::space::SM))
                            .rounded(px(tokens::radius::SM))
                            .bg(p.info_soft)
                            .text_color(p.info_text)
                            .text_size(px(tokens::SMALL.size))
                            .font_family(UI_FONT)
                            .child(
                                t!("Sem rede externa e sem compartilhamentos; SSH continua em 127.0.0.1.")
                                    .to_string(),
                            ),
                    );
                }
                let adv = if form.show_advanced {
                    t!("▾ Opções avançadas").to_string()
                } else {
                    t!("▸ Opções avançadas").to_string()
                };
                body = body.child(
                    button(
                        theme,
                        "machine-advanced",
                        adv,
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(DialogState::NewMachine(f)) = this.dialog.as_mut() {
                            f.show_advanced = !f.show_advanced;
                        }
                        cx.notify();
                    })),
                );
                if form.show_advanced {
                    body = body.child(field_shell(
                        theme,
                        &t!("cloud-init (user-data)"),
                        None,
                        Some(t!("Opcional; texto YAML").to_string().as_str()),
                        field!(cx, 6, &form.cloud_init, "#cloud-config", true, false),
                        None,
                    ));
                }
                if let Some(err) = form.error.as_ref() {
                    body = body.child(
                        banner(
                            theme,
                            BannerKind::Danger,
                            t!("Verifique o formulário").to_string(),
                            crate::i18n::field_error_text(err),
                        )
                        .into_any_element(),
                    );
                }
            }
            DialogState::CreateSnapshot {
                machine_id: _,
                name,
                error,
            } => {
                width = size::DIALOG_SM;
                body = body.child(field_shell(
                    theme,
                    &t!("Nome do snapshot"),
                    error.as_ref().map(crate::i18n::field_error_text).as_deref(),
                    Some(t!("letras, números, . _ -").to_string().as_str()),
                    field!(cx, 0, &name, "antes-upgrade", false, error.is_some()),
                    None,
                ));
            }
            DialogState::AddPort {
                machine_id: _,
                host,
                guest,
                protocol,
                lan,
                label,
                error,
                error_field,
            } => {
                width = size::DIALOG_MD;
                let err_for = |field: usize| -> Option<String> {
                    if error_field == field {
                        error.as_ref().map(crate::i18n::field_error_text)
                    } else {
                        None
                    }
                };
                let mut grid = div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(tokens::space::XL))
                    .w_full();
                grid = grid.child(field_shell(
                    theme,
                    &t!("Porta no host"),
                    err_for(0).as_deref(),
                    None,
                    field!(cx, 0, &host, "8080", true, error_field == 0),
                    None,
                ));
                grid = grid.child(field_shell(
                    theme,
                    &t!("Porta na máquina"),
                    err_for(1).as_deref(),
                    None,
                    field!(cx, 1, &guest, "80", true, error_field == 1),
                    None,
                ));
                grid = grid.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(tokens::space::SM))
                        .child(
                            div()
                                .text_color(p.text_secondary)
                                .text_size(px(tokens::SMALL.size))
                                .font_family(UI_FONT)
                                .child(t!("Protocolo").to_string()),
                        )
                        .child(segmented_driver(
                            theme,
                            "port-protocol",
                            &protocol,
                            &["tcp", "udp"],
                            cx,
                        )),
                );
                grid = grid.child(field_shell(
                    theme,
                    &t!("Rótulo"),
                    err_for(3).as_deref(),
                    None,
                    field!(cx, 3, &label, "web", false, error_field == 3),
                    None,
                ));
                body = body.child(grid);
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(tokens::space::XS))
                        .child(
                            checkbox(
                                theme,
                                "port-lan",
                                lan,
                                false,
                                t!("Expor na LAN").to_string(),
                                false,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(DialogState::AddPort { lan, .. }) = this.dialog.as_mut() {
                                    *lan = !*lan;
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            div()
                                .text_color(p.warning_text)
                                .text_size(px(tokens::SMALL.size))
                                .font_family(UI_FONT)
                                .child(
                                    t!("A porta ficará acessível na rede local (sem abrir firewall).")
                                        .to_string(),
                                ),
                        ),
                );
                if let Some(err) = error.as_ref() {
                    body = body.child(
                        banner(
                            theme,
                            BannerKind::Danger,
                            t!("Porta inválida").to_string(),
                            crate::i18n::field_error_text(err),
                        )
                        .into_any_element(),
                    );
                }
            }
            DialogState::CloneMachine {
                machine_id: _,
                source_name,
                name,
                error,
            } => {
                width = size::DIALOG_SM;
                body = body
                    .child(
                        div()
                            .text_color(p.text_secondary)
                            .text_size(px(tokens::SMALL.size))
                            .font_family(UI_FONT)
                            .child(t!("Clonar “%{name}”", name = source_name).to_string()),
                    )
                    .child(field_shell(
                        theme,
                        &t!("Nome da cópia"),
                        error.as_ref().map(crate::i18n::field_error_text).as_deref(),
                        Some(t!("RFC 1123 único").to_string().as_str()),
                        field!(cx, 0, &name, "web-02", false, error.is_some()),
                        None,
                    ));
            }
            DialogState::EditMachine {
                machine_id: _,
                name,
                cpus,
                memory_gib,
                disk_gib,
                error,
                error_field,
            } => {
                width = size::DIALOG_MD;
                let err_for = |field: usize| -> Option<String> {
                    if error_field == field {
                        error.as_ref().map(crate::i18n::field_error_text)
                    } else {
                        None
                    }
                };
                body = body.child(
                    div()
                        .text_color(p.text_secondary)
                        .text_size(px(tokens::SMALL.size))
                        .font_family(UI_FONT)
                        .child(t!("Máquina: %{name}", name = name).to_string()),
                );
                let mut grid = div()
                    .grid()
                    .grid_cols(3)
                    .gap(px(tokens::space::XL))
                    .w_full();
                grid = grid
                    .child(field_shell(
                        theme,
                        &t!("CPUs"),
                        err_for(0).as_deref(),
                        None,
                        field!(cx, 0, &cpus, "2", true, error_field == 0),
                        None,
                    ))
                    .child(field_shell(
                        theme,
                        &t!("Memória"),
                        err_for(1).as_deref(),
                        None,
                        field!(cx, 1, &memory_gib, "4", true, error_field == 1),
                        Some("GiB"),
                    ))
                    .child(field_shell(
                        theme,
                        &t!("Disco"),
                        err_for(2).as_deref(),
                        None,
                        field!(cx, 2, &disk_gib, "40", true, error_field == 2),
                        Some("GiB"),
                    ));
                body = body.child(grid);
            }
            DialogState::EditSetting {
                key: _,
                label,
                value,
                error,
                ..
            } => {
                width = size::DIALOG_MD;
                body = body.child(field_shell(
                    theme,
                    &label,
                    error.as_ref().map(crate::i18n::field_error_text).as_deref(),
                    Some(
                        t!("Separar listas por vírgula; JSON para objetos")
                            .to_string()
                            .as_str(),
                    ),
                    field!(cx, 0, &value, "", true, error.is_some()),
                    None,
                ));
            }
        }

        let close = div()
            .id("dialog-close")
            .role(gpui::Role::Button)
            .aria_label(t!("Fechar").to_string())
            .flex()
            .items_center()
            .justify_center()
            .size(px(size::TARGET_MIN))
            .rounded(px(tokens::radius::SM))
            .cursor_pointer()
            .hover(move |s| s.bg(p.bg_hover))
            .on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx)))
            .child(crate::icons::icon(
                crate::icons::Icon::X,
                14.0,
                theme.palette.text_secondary,
            ));
        let header = dialog_header(theme, title.clone()).child(close);
        let cancel = dialog_button(
            theme,
            "dialog-cancel",
            t!("Cancelar").to_string(),
            ButtonVariant::Secondary,
            false,
        )
        .on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx)));
        let submit_label = match dialog {
            DialogState::PullImage { .. } => t!("Puxar").to_string(),
            DialogState::NewVolume { .. } => t!("Criar volume").to_string(),
            DialogState::NewNetwork { .. } => t!("Criar rede").to_string(),
            DialogState::NewMachine(_) => t!("Criar").to_string(),
            DialogState::CreateSnapshot { .. } => t!("Criar snapshot").to_string(),
            DialogState::AddPort { .. } => t!("Adicionar").to_string(),
            DialogState::CloneMachine { .. } => t!("Clonar").to_string(),
            DialogState::EditMachine { .. } => t!("Salvar").to_string(),
            DialogState::EditSetting { .. } => t!("Aplicar").to_string(),
            DialogState::NewContainer(_) => t!("Criar").to_string(),
        };
        let submit = dialog_button(
            theme,
            "dialog-submit",
            submit_label,
            ButtonVariant::Primary,
            !can_submit,
        )
        .when(can_submit, |el| {
            el.on_click(cx.listener(|this, _, window, cx| {
                this.submit_dialog(window, cx);
            }))
        });
        let footer = dialog_footer(theme).child(cancel).child(submit);

        scrim(theme)
            .child(
                dialog_card(theme, width)
                    .id("modal-dialog")
                    .role(gpui::Role::Dialog)
                    .aria_label(title)
                    // GPUI 0.3 não expõe aria-busy; a condição vai em aria_description.
                    .when(dialog_busy, |el| {
                        el.aria_description(t!("Puxando camadas…").to_string())
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(header)
                    .child(body)
                    .child(footer),
            )
            .into_any_element()
    }
}

fn segmented_driver(
    theme: &Theme,
    id: &'static str,
    current: &str,
    options: &[&'static str],
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let p = theme.palette;
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(tokens::space::XS))
        .p(px(tokens::space::TWO_XS))
        .rounded(px(tokens::radius::SM))
        .border_1()
        .border_color(p.border_subtle)
        .bg(p.bg_surface);
    for option in options {
        let selected = *option == current;
        let option_string = option.to_string();
        let option_value = option_string.clone();
        let hover = p.bg_hover;
        row = row.child(
            div()
                .id(SharedString::from(format!("{id}-{option}")))
                .role(gpui::Role::Button)
                .aria_selected(selected)
                .aria_label(option_string.clone())
                .flex()
                .items_center()
                .h(px(theme.control_h().as_f32() - 8.0))
                .px(px(tokens::space::LG))
                .rounded(px(tokens::radius::XS))
                .bg(if selected { p.bg_active } else { p.bg_surface })
                .text_color(if selected {
                    p.text_primary
                } else {
                    p.text_secondary
                })
                .text_size(px(tokens::SMALL.size))
                .font_family(UI_FONT)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    match this.dialog.as_mut() {
                        Some(DialogState::NewVolume { driver, .. }) if id == "volume-driver" => {
                            *driver = option_value.clone();
                        }
                        Some(DialogState::NewNetwork { driver, .. }) if id == "network-driver" => {
                            *driver = option_value.clone();
                        }
                        Some(DialogState::AddPort { protocol, .. }) if id == "port-protocol" => {
                            *protocol = option_value.clone();
                        }
                        _ => {}
                    }
                    cx.notify();
                }))
                .child(option_string),
        );
    }
    row.into_any_element()
}

impl AppModel {
    pub fn render_menu_overlay(
        &mut self,
        theme: &Theme,
        menu: &OpenMenu,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected_bg = theme.palette.bg_selection;
        let menu_index = self.menu_index;
        let mut panel = menu_panel(theme)
            .id("open-menu")
            .role(gpui::Role::Menu)
            .aria_label(t!("Menu").to_string())
            .absolute()
            .top(px(menu.y))
            .left(px(menu.x))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.close_menu(cx);
            }));
        match menu.kind {
            MenuKind::Context => {
                let Some(target) = menu.target.clone() else {
                    return div().into_any_element();
                };
                match target {
                    ContextMenuTarget::Container(id) => {
                        let container = self.containers.iter().find(|c| c.id == id).cloned();
                        let running = container
                            .as_ref()
                            .map(|c| c.state.is_active())
                            .unwrap_or(false);
                        let mut entries: Vec<(String, ContextMenuAction, bool)> = vec![];
                        if running {
                            entries.push((
                                t!("Parar").to_string(),
                                ContextMenuAction::ContainerStop(id.clone()),
                                false,
                            ));
                            entries.push((
                                t!("Reiniciar").to_string(),
                                ContextMenuAction::ContainerRestart(id.clone()),
                                false,
                            ));
                        } else {
                            entries.push((
                                t!("Iniciar").to_string(),
                                ContextMenuAction::ContainerStart(id.clone()),
                                false,
                            ));
                        }
                        entries.push((
                            t!("Logs").to_string(),
                            ContextMenuAction::ContainerLogs(id.clone()),
                            false,
                        ));
                        entries.push((
                            t!("Abrir terminal").to_string(),
                            ContextMenuAction::ContainerTerminal(id.clone()),
                            false,
                        ));
                        entries.push((
                            t!("Ver JSON").to_string(),
                            ContextMenuAction::ContainerJson(id.clone()),
                            false,
                        ));
                        let remove_idx = entries.len();
                        for (idx, (label, action, _)) in entries.into_iter().enumerate() {
                            let action_clone = action.clone();
                            panel = panel.child(
                                menu_item(theme, ("ctx-container", idx), label, None, false, false)
                                    .when(idx == menu_index, |el| el.bg(selected_bg))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.execute_context_action(action_clone.clone(), cx);
                                    })),
                            );
                        }
                        panel = panel.child(menu_separator(theme));
                        let action = ContextMenuAction::ContainerRemove(id);
                        panel = panel.child(
                            menu_item(
                                theme,
                                "ctx-container-remove",
                                t!("Remover…").to_string(),
                                None,
                                true,
                                false,
                            )
                            .when(remove_idx == menu_index, |el| el.bg(selected_bg))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.execute_context_action(action.clone(), cx);
                                },
                            )),
                        );
                    }
                    ContextMenuTarget::Image(id) => {
                        for (idx, (label, action, danger)) in [
                            (
                                t!("Executar container").to_string(),
                                ContextMenuAction::ImageRun(id.clone()),
                                false,
                            ),
                            (
                                t!("Remover…").to_string(),
                                ContextMenuAction::ImageRemove(id.clone()),
                                true,
                            ),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            panel = panel.child(
                                menu_item(theme, ("ctx-image", idx), label, None, danger, false)
                                    .when(idx == menu_index, |el| el.bg(selected_bg))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.execute_context_action(action.clone(), cx);
                                    })),
                            );
                        }
                    }
                    ContextMenuTarget::Volume(name) => {
                        let action = ContextMenuAction::VolumeRemove(name);
                        panel = panel.child(
                            menu_item(
                                theme,
                                "ctx-volume-remove",
                                t!("Remover…").to_string(),
                                None,
                                true,
                                false,
                            )
                            .when(menu_index == 0, |el| el.bg(selected_bg))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.execute_context_action(action.clone(), cx);
                                },
                            )),
                        );
                    }
                    ContextMenuTarget::Network(id) => {
                        let is_default = self
                            .networks
                            .iter()
                            .find(|n| n.id == id)
                            .map(|n| n.is_default)
                            .unwrap_or(false);
                        if is_default {
                            panel = panel.child(menu_item(
                                theme,
                                "ctx-network-default",
                                t!("Rede padrão não pode ser removida"),
                                None,
                                false,
                                true,
                            ));
                        } else {
                            let action = ContextMenuAction::NetworkRemove(id);
                            panel = panel.child(
                                menu_item(
                                    theme,
                                    "ctx-network-remove",
                                    t!("Remover…").to_string(),
                                    None,
                                    true,
                                    false,
                                )
                                .when(menu_index == 0, |el| el.bg(selected_bg))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.execute_context_action(action.clone(), cx);
                                    },
                                )),
                            );
                        }
                    }
                    ContextMenuTarget::Machine(id) => {
                        let machine = self
                            .machines
                            .iter()
                            .find(|m| m.effective_id() == id)
                            .cloned();
                        let running = machine
                            .as_ref()
                            .map(|m| m.state.is_running())
                            .unwrap_or(false);
                        let mut entries: Vec<(String, ContextMenuAction, bool)> = vec![(
                            t!("Abrir detalhe").to_string(),
                            ContextMenuAction::MachineOpen(id.clone()),
                            false,
                        )];
                        if running {
                            entries.push((
                                t!("Parar").to_string(),
                                ContextMenuAction::MachineStop(id.clone()),
                                false,
                            ));
                            entries.push((
                                t!("Reiniciar").to_string(),
                                ContextMenuAction::MachineRestart(id.clone()),
                                false,
                            ));
                        } else {
                            entries.push((
                                t!("Iniciar").to_string(),
                                ContextMenuAction::MachineStart(id.clone()),
                                false,
                            ));
                        }
                        entries.push((
                            t!("SSH (terminal externo)").to_string(),
                            ContextMenuAction::MachineSsh(id.clone()),
                            false,
                        ));
                        entries.push((
                            t!("Excluir…").to_string(),
                            ContextMenuAction::MachineDelete(id.clone()),
                            true,
                        ));
                        for (idx, (label, action, danger)) in entries.into_iter().enumerate() {
                            panel = panel.child(
                                menu_item(theme, ("ctx-machine", idx), label, None, danger, false)
                                    .when(idx == menu_index, |el| el.bg(selected_bg))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.execute_context_action(action.clone(), cx);
                                    })),
                            );
                        }
                    }
                }
            }
            MenuKind::ContainerSort => {
                for (idx, key) in crate::filter::ContainerSort::all().into_iter().enumerate() {
                    let active = self.container_sort.key == key;
                    let order = if active {
                        self.container_sort.order.toggle()
                    } else {
                        crate::filter::SortOrder::Asc
                    };
                    panel = panel.child(
                        menu_item(
                            theme,
                            ("sort-container", idx),
                            match key {
                                crate::filter::ContainerSort::Name => t!("Nome").to_string(),
                                crate::filter::ContainerSort::Created => t!("Criado").to_string(),
                                crate::filter::ContainerSort::Status => t!("Status").to_string(),
                                crate::filter::ContainerSort::Image => t!("Imagem").to_string(),
                            },
                            Some(if active {
                                if self.container_sort.order == crate::filter::SortOrder::Asc {
                                    "▲"
                                } else {
                                    "▼"
                                }
                            } else {
                                ""
                            }),
                            false,
                            false,
                        )
                        .when(idx == menu_index, |el| el.bg(selected_bg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.container_sort.key = key;
                            this.container_sort.order = order;
                            this.open_menu = None;
                            this.container_sel.clear();
                            cx.notify();
                        })),
                    );
                }
            }
            MenuKind::ImageSort => {
                for (idx, (key, label)) in [
                    (crate::filter::ImageSort::Name, t!("Nome").to_string()),
                    (crate::filter::ImageSort::Size, t!("Tamanho").to_string()),
                    (crate::filter::ImageSort::Usage, t!("Uso").to_string()),
                ]
                .into_iter()
                .enumerate()
                {
                    let active = self.image_sort.key == key;
                    let order = if active {
                        self.image_sort.order.toggle()
                    } else {
                        crate::filter::SortOrder::Asc
                    };
                    panel = panel.child(
                        menu_item(theme, ("sort-image", idx), label, None, false, false)
                            .when(idx == menu_index, |el| el.bg(selected_bg))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.image_sort.key = key;
                                this.image_sort.order = order;
                                this.open_menu = None;
                                cx.notify();
                            })),
                    );
                }
            }
            MenuKind::MachineSort => {
                for (idx, (key, label)) in [
                    (crate::filter::MachineSort::Name, t!("Nome").to_string()),
                    (crate::filter::MachineSort::State, t!("Estado").to_string()),
                    (
                        crate::filter::MachineSort::Created,
                        t!("Criado").to_string(),
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let active = self.machine_sort.key == key;
                    let order = if active {
                        self.machine_sort.order.toggle()
                    } else {
                        crate::filter::SortOrder::Asc
                    };
                    panel = panel.child(
                        menu_item(theme, ("sort-machine", idx), label, None, false, false)
                            .when(idx == menu_index, |el| el.bg(selected_bg))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.machine_sort.key = key;
                                this.machine_sort.order = order;
                                this.open_menu = None;
                                cx.notify();
                            })),
                    );
                }
            }
            MenuKind::ProjectFilter => {
                let projects = crate::filter::compose_projects(&self.containers);
                panel = panel.child(
                    menu_item(
                        theme,
                        "project-all",
                        t!("Todos os projetos").to_string(),
                        None,
                        false,
                        false,
                    )
                    .when(menu_index == 0, |el| el.bg(selected_bg))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.container_project = None;
                        this.open_menu = None;
                        this.container_sel.clear();
                        cx.notify();
                    })),
                );
                for (idx, project) in projects.into_iter().enumerate() {
                    let selected = self.container_project.as_deref() == Some(project.as_str());
                    let project_clone = project.clone();
                    panel = panel.child(
                        menu_item(
                            theme,
                            ("project", idx),
                            project,
                            Some(if selected { "✓" } else { "" }),
                            false,
                            false,
                        )
                        .when(idx + 1 == menu_index, |el| el.bg(selected_bg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.container_project = Some(project_clone.clone());
                            this.open_menu = None;
                            this.container_sel.clear();
                            cx.notify();
                        })),
                    );
                }
            }
            MenuKind::AuditClient => {
                let mut clients: Vec<String> = self
                    .audit
                    .iter()
                    .map(|e| e.client.clone())
                    .filter(|c| !c.is_empty() && c != "—")
                    .collect();
                clients.sort();
                clients.dedup();
                panel = panel.child(
                    menu_item(
                        theme,
                        "audit-client-all",
                        t!("Todos os agentes").to_string(),
                        None,
                        false,
                        false,
                    )
                    .when(menu_index == 0, |el| el.bg(selected_bg))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.audit_client = None;
                        this.open_menu = None;
                        this.request(BackendCommand::AuditQuery {
                            since: None,
                            actor: None,
                            result: None,
                        });
                        cx.notify();
                    })),
                );
                for (idx, client) in clients.into_iter().enumerate() {
                    let selected = self.audit_client.as_deref() == Some(client.as_str());
                    let client_clone = client.clone();
                    panel = panel.child(
                        menu_item(
                            theme,
                            ("audit-client", idx),
                            client,
                            Some(if selected { "✓" } else { "" }),
                            false,
                            false,
                        )
                        .when(idx + 1 == menu_index, |el| el.bg(selected_bg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.audit_client = Some(client_clone.clone());
                            this.open_menu = None;
                            this.request(BackendCommand::AuditQuery {
                                since: None,
                                actor: Some(client_clone.clone()),
                                result: None,
                            });
                            cx.notify();
                        })),
                    );
                }
            }
            MenuKind::MachineOverflow => {
                if let Some(ContextMenuTarget::Machine(id)) = menu.target.clone() {
                    let entries = [
                        (
                            t!("Clonar").to_string(),
                            ContextMenuAction::MachineClone(id.clone()),
                            false,
                        ),
                        (
                            t!("Editar recursos").to_string(),
                            ContextMenuAction::MachineEdit(id.clone()),
                            false,
                        ),
                        (
                            t!("Portas").to_string(),
                            ContextMenuAction::MachinePorts(id.clone()),
                            false,
                        ),
                        (
                            t!("Excluir…").to_string(),
                            ContextMenuAction::MachineDelete(id.clone()),
                            true,
                        ),
                    ];
                    for (idx, (label, action, danger)) in entries.into_iter().enumerate() {
                        panel = panel.child(
                            menu_item(theme, ("machine-overflow", idx), label, None, danger, false)
                                .when(idx == menu_index, |el| el.bg(selected_bg))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.execute_context_action(action.clone(), cx);
                                })),
                        );
                    }
                }
            }
        }
        panel.into_any_element()
    }
}

pub fn _dialog_size_hint() -> f32 {
    size::DIALOG_SM
}

pub fn setting_category_label(category: SettingsCategory) -> String {
    match category {
        SettingsCategory::General => t!("Geral").to_string(),
        SettingsCategory::Appearance => t!("Aparência").to_string(),
        SettingsCategory::Engine => t!("Engine").to_string(),
        SettingsCategory::Containers => t!("Containers").to_string(),
        SettingsCategory::Machines => t!("Máquinas").to_string(),
        SettingsCategory::Agents => t!("Agentes e MCP").to_string(),
        SettingsCategory::Shortcuts => t!("Atalhos").to_string(),
        SettingsCategory::Advanced => t!("Avançado").to_string(),
    }
}

/// Indica se a ajuda do campo repete o texto do placeholder (defeito visual).
pub fn hint_repeats_placeholder(hint: &str, placeholder: &str) -> bool {
    let hint = hint.trim().to_ascii_lowercase();
    let placeholder = placeholder.trim().to_ascii_lowercase();
    !placeholder.is_empty() && hint.contains(&placeholder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_hints_do_not_repeat_placeholders() {
        let _guard = crate::i18n::locale_guard();
        crate::i18n::set_locale("pt-BR");
        let pairs = [
            (t!("Obrigatória (nome:tag)").to_string(), "nginx:1.27"),
            (t!("Opcional, RFC 1123").to_string(), "api"),
            (
                t!("host:container, separadas por vírgula").to_string(),
                "8080:80",
            ),
            (
                t!("origem:destino[:ro], separados por vírgula").to_string(),
                "data:/data",
            ),
            (
                t!("CHAVE=valor, separadas por vírgula").to_string(),
                "PORT=8080",
            ),
            (t!("Formato nome:tag").to_string(), "nginx:1.27"),
            (t!("Opcional; CIDR IPv4").to_string(), "10.88.0.0/24"),
            (t!("Formato distro:versão").to_string(), "ubuntu:24.04"),
        ];
        for (hint, placeholder) in pairs {
            assert!(
                !hint_repeats_placeholder(&hint, placeholder),
                "hint repetiu placeholder: {hint:?} / {placeholder:?}"
            );
        }
        assert!(hint_repeats_placeholder(
            "Obrigatória, ex.: nginx:1.27",
            "nginx:1.27"
        ));
    }
}
