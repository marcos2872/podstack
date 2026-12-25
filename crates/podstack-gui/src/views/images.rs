// SPDX-License-Identifier: GPL-3.0-or-later
//! Imagens: lista, puxar/tag/remover/prune com confirmação e inspetor.

use crate::app::{AppModel, ConfirmAction, ContextMenuTarget, DialogState, MenuKind, Route};
use crate::backend::rpc::ResourceKind;
use crate::backend::view_models::ImageVm;
use crate::components::button::{button, ButtonSize, ButtonVariant};
use crate::components::empty_state::{empty_state, empty_state_compact};
use crate::components::key_value::{key_value_copy_row, key_value_row};
use crate::components::segmented::{segment, segmented_bar};
use crate::components::skeleton::skeleton_table;
use crate::components::tooltip::with_tooltip;
use crate::filter::{filter_images, ImageSort, UsageFilter};
use crate::format::{format_bytes, format_relative_age, short_id};
use crate::icons::{icon_action_button, Icon};
use crate::patterns::listener_cb;
use crate::patterns::page_header::page_header;
use crate::patterns::resource_row::{col_cell, name_cell, row_frame};
use crate::patterns::toolbar::{spacer, toolbar, toolbar_count};
use crate::theme::tokens::{self, UI_FONT};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement, MouseButton, Window};
use rust_i18n::t;

impl AppModel {
    pub fn render_images(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let width = window.viewport_size().width.as_f32();
        let wide = width >= tokens::size::COMPACT_BREAKPOINT;
        let unused: Vec<ImageVm> = self
            .images
            .iter()
            .filter(|i| !i.in_use())
            .cloned()
            .collect();

        let header = page_header(
            theme,
            t!("Imagens").to_string(),
            t!(
                "%{count} imagens locais · %{size}",
                count = self.images.len(),
                size = format_bytes(
                    self.images.iter().map(|i| i.size_bytes).sum(),
                    crate::i18n::is_pt_br()
                )
            )
            .to_string(),
            vec![
                button(
                    theme,
                    "images-prune",
                    t!("Limpar não usadas…").to_string(),
                    ButtonVariant::Ghost,
                    ButtonSize::Md,
                    unused.is_empty(),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.images.iter().any(|i| !i.in_use()) {
                        let count = this.images.iter().filter(|i| !i.in_use()).count();
                        let reclaimable: u64 = this
                            .images
                            .iter()
                            .filter(|i| !i.in_use())
                            .map(|i| i.size_bytes)
                            .sum();
                        this.open_confirm(ConfirmAction::PruneImages { count, reclaimable }, cx);
                    }
                }))
                .into_any_element(),
                button(
                    theme,
                    "images-pull",
                    t!("Puxar imagem").to_string(),
                    ButtonVariant::Primary,
                    ButtonSize::Md,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_dialog(
                        DialogState::PullImage {
                            reference: String::new(),
                            error: None,
                            busy: false,
                        },
                        cx,
                    );
                }))
                .into_any_element(),
            ],
        );

        let focus = self.search_focus.clone();
        let placeholder = t!("Buscar imagens…").to_string();
        let on_clear = crate::patterns::listener_cb(cx, |this, _, _, cx| {
            this.search_query.clear();
            this.on_search_changed(cx);
        });
        let on_focus: crate::views::SearchFocusHandler = {
            let focus = focus.clone();
            std::rc::Rc::new(
                move |_ev: &gpui::MouseDownEvent, window: &mut Window, cx: &mut gpui::App| {
                    window.focus(&focus, cx);
                },
            )
        };
        let search = crate::components::search_field::search_field(
            theme,
            "images-search",
            &self.search_query,
            &placeholder,
            &focus,
            Some(on_clear),
            Some(on_focus),
        )
        .on_key_down(cx.listener(|this, ev, window, cx| this.on_search_key(ev, window, cx)));
        let filter_bar = segmented_bar(theme)
            .child(
                segment(
                    theme,
                    "img-all",
                    t!("Todas").to_string(),
                    Some(self.images.len()),
                    self.image_filter == UsageFilter::All,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.image_filter = UsageFilter::All;
                    this.image_sel.clear();
                    cx.notify();
                })),
            )
            .child(
                segment(
                    theme,
                    "img-used",
                    t!("Em uso").to_string(),
                    Some(self.images.iter().filter(|i| i.in_use()).count()),
                    self.image_filter == UsageFilter::InUse,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.image_filter = UsageFilter::InUse;
                    this.image_sel.clear();
                    cx.notify();
                })),
            )
            .child(
                segment(
                    theme,
                    "img-unused",
                    t!("Sem uso").to_string(),
                    Some(self.images.iter().filter(|i| !i.in_use()).count()),
                    self.image_filter == UsageFilter::Unused,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.image_filter = UsageFilter::Unused;
                    this.image_sel.clear();
                    cx.notify();
                })),
            );
        let sort_label = match self.image_sort.key {
            ImageSort::Name => t!("Nome"),
            ImageSort::Size => t!("Tamanho"),
            ImageSort::Usage => t!("Uso"),
        };
        let bar = toolbar(theme)
            .child(search)
            .child(filter_bar)
            .child(
                button(
                    theme,
                    "image-sort",
                    format!("{}: {}", t!("Ordenar"), sort_label),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                    this.open_toolbar_menu_at(
                        MenuKind::ImageSort,
                        ev.position().x.as_f32(),
                        ev.position().y.as_f32() + 4.0,
                        cx,
                    );
                })),
            )
            .child(spacer())
            .child(toolbar_count(
                theme,
                t!(
                    "%{visible} de %{total} imagens",
                    visible = filter_images(
                        &self.images,
                        &self.search_query,
                        self.image_filter,
                        self.image_sort.key,
                        self.image_sort.order
                    )
                    .len(),
                    total = self.images.len()
                )
                .to_string(),
            ));

        let visible: Vec<ImageVm> = filter_images(
            &self.images,
            &self.search_query,
            self.image_filter,
            self.image_sort.key,
            self.image_sort.order,
        )
        .into_iter()
        .cloned()
        .collect();

        let mut table = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .bg(p.bg_surface);
        let mut head = crate::patterns::resource_list::table_header(theme, Vec::new());
        head = head
            .child(crate::patterns::resource_list::header_cell(
                theme,
                &t!("REPOSITÓRIO:TAG"),
                true,
                200.0,
                false,
            ))
            .child(crate::patterns::resource_list::header_cell(
                theme,
                &t!("ID"),
                false,
                88.0,
                true,
            ))
            .child(crate::patterns::resource_list::header_cell(
                theme,
                &t!("TAMANHO"),
                false,
                88.0,
                true,
            ))
            .child(crate::patterns::resource_list::header_cell(
                theme,
                &t!("USO"),
                false,
                64.0,
                true,
            ))
            .child(div().w(px(48.0)).flex_none());
        table = table.child(head);

        let body: AnyElement = if !self.images_loaded
            && self.inflight.contains(&ResourceKind::Images)
        {
            skeleton_table(theme, "images-skeleton", &[220.0, 80.0, 80.0, 40.0])
        } else if self.images.is_empty() {
            empty_state(
                theme,
                t!("Nenhuma imagem local").to_string(),
                t!("Puxe uma imagem para começar, por exemplo `nginx:1.27`.").to_string(),
            )
            .child(
                button(
                    theme,
                    "empty-pull-image",
                    t!("Puxar imagem").to_string(),
                    ButtonVariant::Primary,
                    ButtonSize::Md,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_dialog(
                        DialogState::PullImage {
                            reference: String::new(),
                            error: None,
                            busy: false,
                        },
                        cx,
                    );
                })),
            )
            .into_any_element()
        } else if visible.is_empty() {
            empty_state_compact(
                theme,
                t!("Nenhuma imagem corresponde aos filtros").to_string(),
                t!("Limpe a busca ou ajuste o filtro de uso.").to_string(),
            )
            .child(
                button(
                    theme,
                    "images-clear",
                    t!("Limpar filtros").to_string(),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.search_query.clear();
                    this.image_filter = UsageFilter::All;
                    this.image_sel.clear();
                    cx.notify();
                })),
            )
            .into_any_element()
        } else {
            let scroll = self.image_scroll.clone();
            let mut rows = div()
                .id("images-list")
                .role(gpui::Role::ListBox)
                .aria_label(t!("Lista de imagens").to_string())
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .track_scroll(&scroll);
            let ids: Vec<String> = visible.iter().map(|i| i.id.clone()).collect();
            for (idx, image) in visible.iter().enumerate() {
                let id = image.id.clone();
                let select_id = id.clone();
                let ctx_id = id.clone();
                let selected = self.image_sel.is_selected(&id);
                let focused = self.image_sel.focused == Some(idx);
                let hovered = self.hovered_row.as_deref() == Some(id.as_str());
                let show_actions = selected || focused || hovered;
                let hover_id = id.clone();
                let hover_id_leave = id.clone();
                let ids_for_click = ids.clone();
                let aria_usage = usage_label(image.containers.max(image.used_by.len()));
                let mut row = row_frame(
                    theme,
                    ("image-row", idx),
                    theme.row_h().as_f32(),
                    selected,
                    focused,
                    true,
                )
                .aria_label(format!(
                    "{}, {}, {}",
                    image.repo_tag(),
                    format_bytes(image.size_bytes, crate::i18n::is_pt_br()),
                    aria_usage
                ))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        if this.hovered_row.as_deref() != Some(hover_id.as_str()) {
                            this.hovered_row = Some(hover_id.clone());
                            cx.notify();
                        }
                    } else if this.hovered_row.as_deref() == Some(hover_id_leave.as_str()) {
                        this.hovered_row = None;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                    let mods = ev.modifiers();
                    let index = ids_for_click
                        .iter()
                        .position(|candidate| candidate == &select_id)
                        .unwrap_or(idx);
                    this.image_sel.click(
                        &select_id,
                        index,
                        &ids_for_click,
                        mods.control || mods.platform,
                        mods.shift,
                    );
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        this.image_sel.right_click(&ctx_id, idx);
                        this.open_context_menu(
                            ContextMenuTarget::Image(ctx_id.clone()),
                            MenuKind::Context,
                            ev.position.x.as_f32(),
                            ev.position.y.as_f32(),
                            cx,
                        );
                    }),
                );
                row = row.child(name_cell(theme, image.repo_tag(), true));
                row = row.child(
                    col_cell(theme, 88.0, true)
                        .text_color(p.text_secondary)
                        .child(short_id(&image.id)),
                );
                row = row.child(
                    col_cell(theme, 88.0, true)
                        .text_right()
                        .child(format_bytes(image.size_bytes, crate::i18n::is_pt_br())),
                );
                row = row.child(
                    col_cell(theme, 64.0, true)
                        .text_right()
                        .child(image.containers.to_string()),
                );
                let remove_id = image.id.clone();
                let remove_label = image_remove_label(image.in_use());
                if show_actions {
                    row = row.child(with_tooltip(
                        icon_action_button(
                            theme,
                            ("image-remove", idx),
                            Icon::Trash,
                            remove_label.clone(),
                            26.0,
                            ButtonVariant::DangerGhost,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(image) =
                                this.images.iter().find(|i| i.id == remove_id).cloned()
                            {
                                if image.in_use() {
                                    let visible_ids = this.visible_image_ids();
                                    let index = visible_ids
                                        .iter()
                                        .position(|id| id == &image.id)
                                        .unwrap_or(0);
                                    this.image_sel.click(
                                        &image.id,
                                        index,
                                        &visible_ids,
                                        false,
                                        false,
                                    );
                                    this.inspector_open = true;
                                }
                                let action = crate::app::confirm_remove_image(&image);
                                this.open_confirm(action, cx);
                            }
                        })),
                        remove_label,
                    ));
                } else {
                    row = row.child(div().w(px(48.0)).flex_none());
                }
                rows = rows.child(row);
            }
            rows.into_any_element()
        };
        table = table.child(body);

        let selected_image = self
            .image_sel
            .selected
            .iter()
            .next()
            .and_then(|id| self.images.iter().find(|i| &i.id == id).cloned());

        let mut content = div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .overflow_hidden();
        content = content.child(table);
        if !wide && self.inspector_open {
            if let Some(image) = selected_image.clone() {
                content = content.child(self.render_image_inspector(theme, Some(image), true, cx));
            }
        } else if wide
            && crate::app::inspector_visible(self.inspector_open, selected_image.is_some())
        {
            content = content.child(self.render_image_inspector(theme, selected_image, false, cx));
        }

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(bar)
            .child(content)
            .into_any_element()
    }

    fn render_image_inspector(
        &mut self,
        theme: &Theme,
        image: Option<ImageVm>,
        drawer: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let mut panel =
            crate::patterns::inspector::inspector_panel(theme, tokens::size::INSPECTOR, drawer);
        if self.active_panel == crate::app::PanelFocus::Inspector {
            panel = panel.border_l_2().border_color(p.focus_ring);
        }
        let Some(image) = image else {
            panel = panel.child(crate::patterns::inspector::inspector_empty_hint(theme));
            return panel.into_any_element();
        };
        let name = image.repo_tag();
        let run_id = image.id.clone();
        let remove_image = image.clone();
        let view_containers_query = name.clone();
        let full_id = image.id.clone();
        let full_digest = image.digest.clone();
        let id_key = format!("image-id:{full_id}");
        let copied_id = self.copied_key.as_deref() == Some(id_key.as_str());
        let digest_key = full_digest
            .as_deref()
            .map(|d| format!("image-digest:{d}"))
            .unwrap_or_default();
        let copied_digest =
            !digest_key.is_empty() && self.copied_key.as_deref() == Some(digest_key.as_str());
        let id_cb = listener_cb(cx, {
            let full_id = full_id.clone();
            move |this, _, _, cx| {
                this.copy_to_clipboard(format!("image-id:{full_id}"), full_id.clone(), cx);
            }
        });
        let digest_cb = listener_cb(cx, {
            let digest = full_digest.clone().unwrap_or_default();
            move |this, _, _, cx| {
                this.copy_to_clipboard(format!("image-digest:{digest}"), digest.clone(), cx);
            }
        });
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(tokens::space::MD))
            .h(px(44.0))
            .flex_none()
            .px(px(tokens::space::XL))
            .border_b_1()
            .border_color(p.border_subtle)
            .child(
                div()
                    .min_w(px(0.0))
                    .text_color(p.text_primary)
                    .text_size(px(tokens::TITLE_CARD.size))
                    .font_weight(tokens::TITLE_CARD.weight)
                    .font_family(UI_FONT)
                    .truncate()
                    .child(name.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .child(
                        button(
                            theme,
                            "image-run-container",
                            t!("Executar container").to_string(),
                            ButtonVariant::Primary,
                            ButtonSize::Sm,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let image = this
                                .images
                                .iter()
                                .find(|i| i.id == run_id)
                                .map(|img| img.repo_tag())
                                .unwrap_or_default();
                            let form = crate::app::ContainerForm {
                                image,
                                ..crate::app::ContainerForm::default()
                            };
                            this.open_dialog(DialogState::NewContainer(form), cx);
                        })),
                    )
                    .child(
                        icon_action_button(
                            theme,
                            "image-inspector-close",
                            Icon::X,
                            t!("Fechar inspetor").to_string(),
                            28.0,
                            ButtonVariant::Ghost,
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.inspector_open = false;
                            cx.notify();
                        })),
                    ),
            );
        panel = panel.child(header);
        let mut body = crate::patterns::inspector::inspector_body(theme);
        body = body.child(
            div()
                .text_color(p.text_secondary)
                .text_size(px(tokens::SMALL.size))
                .font_family(UI_FONT)
                .child(usage_label(image.containers.max(image.used_by.len()))),
        );
        body = body.child(key_value_copy_row(
            theme,
            "image-id-row",
            &t!("ID"),
            &short_id(&image.id),
            true,
            copied_id,
            Some(id_cb),
        ));
        if let Some(digest) = &image.digest {
            body = body.child(key_value_copy_row(
                theme,
                "image-digest-row",
                &t!("Digest"),
                &short_id(digest),
                true,
                copied_digest,
                Some(digest_cb),
            ));
        }
        body = body.child(key_value_row(
            theme,
            &t!("Tamanho"),
            &format_bytes(image.size_bytes, crate::i18n::is_pt_br()),
            true,
        ));
        body = body.child(key_value_row(
            theme,
            &t!("Criada"),
            &format_relative_age(image.created_at, self.now, crate::i18n::is_pt_br()),
            false,
        ));
        if image.tags.len() > 1 {
            body = body.child(key_value_row(
                theme,
                &t!("Tags"),
                &image.tags.join(", "),
                true,
            ));
        }
        if !image.used_by.is_empty() {
            body = body.child(key_value_row(
                theme,
                &t!("Usada por"),
                &image.used_by.join(", "),
                true,
            ));
        }
        let in_use = image.in_use();
        let remove_label = image_remove_label(in_use);
        let remove_variant = if in_use {
            ButtonVariant::Danger
        } else {
            ButtonVariant::DangerGhost
        };
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens::space::MD))
                .child(
                    button(
                        theme,
                        "image-inspector-remove",
                        remove_label,
                        remove_variant,
                        ButtonSize::Sm,
                        false,
                    )
                    .aria_description(if in_use {
                        image_in_use_aria(image.containers.max(image.used_by.len()))
                    } else {
                        String::new()
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let action = crate::app::confirm_remove_image(&remove_image);
                        this.open_confirm(action, cx);
                    })),
                )
                .when(in_use, |el| {
                    el.child(
                        button(
                            theme,
                            "image-view-containers",
                            t!("Ver containers").to_string(),
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.search_query = view_containers_query.clone();
                            this.navigate(Route::Containers, cx);
                            this.search_query = view_containers_query.clone();
                            cx.notify();
                        })),
                    )
                }),
        );
        panel = panel.child(body);
        panel.into_any_element()
    }
}

/// Rótulo da ação de remoção de imagem: em uso exige confirmação explícita.
pub fn image_remove_label(in_use: bool) -> String {
    if in_use {
        t!("Remover mesmo assim…").to_string()
    } else {
        t!("Remover imagem").to_string()
    }
}

fn usage_label(count: usize) -> String {
    match count {
        0 => t!("Nenhum container usa esta imagem").to_string(),
        1 => t!("1 container usa esta imagem").to_string(),
        n => t!("%{count} containers usam esta imagem", count = n).to_string(),
    }
}

/// Descrição acessível do botão de remoção de imagem em uso (plural real).
pub fn image_in_use_aria(count: usize) -> String {
    match count {
        1 => {
            t!("1 container usa esta imagem. Remover a imagem não remove o container.").to_string()
        }
        n => t!(
            "%{count} containers usam esta imagem. Remover a imagem não remove os containers.",
            count = n
        )
        .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_label_pluralizes() {
        let _guard = crate::i18n::locale_guard();
        crate::i18n::set_locale("pt-BR");
        assert_eq!(usage_label(0), "Nenhum container usa esta imagem");
        assert_eq!(usage_label(1), "1 container usa esta imagem");
        assert_eq!(usage_label(3), "3 containers usam esta imagem");
    }

    #[test]
    fn in_use_aria_uses_real_plural() {
        let _guard = crate::i18n::locale_guard();
        crate::i18n::set_locale("pt-BR");
        let one = image_in_use_aria(1);
        assert!(one.starts_with("1 container usa esta imagem."), "{one}");
        assert!(!one.contains("containers"), "{one}");
        let many = image_in_use_aria(2);
        assert!(many.starts_with("2 containers usam esta imagem."), "{many}");
    }

    #[test]
    fn in_use_image_requires_explicit_remove_anyway() {
        let _guard = crate::i18n::locale_guard();
        crate::i18n::set_locale("pt-BR");
        assert_eq!(image_remove_label(false), "Remover imagem");
        assert_eq!(image_remove_label(true), "Remover mesmo assim…");
        let img = ImageVm {
            id: "sha256:abc".into(),
            tags: vec!["caddy:2.8".into()],
            repository: "caddy".into(),
            tag: "2.8".into(),
            size_bytes: 1,
            created_at: None,
            containers: 2,
            used_by: vec!["a".into(), "b".into()],
            digest: None,
        };
        match crate::app::confirm_remove_image(&img) {
            ConfirmAction::RemoveImage {
                in_use, used_by, ..
            } => {
                assert!(in_use);
                assert_eq!(used_by, 2);
            }
            _ => panic!("expected RemoveImage"),
        }
    }
}
