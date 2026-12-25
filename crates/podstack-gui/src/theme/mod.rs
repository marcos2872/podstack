// SPDX-License-Identifier: GPL-3.0-or-later
//! Tema do PodStack (`docs/port/05-design-system.md` §8.1).
//!
//! Tokens de cor/espaço/tipografia ficam em [`tokens`], a paleta ANSI do
//! terminal em [`code`]. Toda cor/tamanho/duração da UI vem daqui.

pub mod code;
pub mod tokens;

pub use tokens::{
    contrast_ratio, ease_standard, palette_for, passes_aa_control, passes_aa_text,
    relative_luminance, resolve_mode, Density, Motion, Palette, Theme, ThemeMode, DARK, LIGHT,
    MOTION_FULL, MOTION_REDUCED,
};

use gpui::{App, BorrowAppContext as _};

/// Instala/atualiza o `Theme` no Global do GPUI.
pub fn install(cx: &mut App, theme: Theme) {
    cx.set_global(theme);
}

/// Atualiza o `Theme` global (preserva o resto do estado).
pub fn update(cx: &mut App, f: impl FnOnce(&mut Theme)) {
    cx.update_global::<Theme, _>(|theme, _| f(theme));
}
