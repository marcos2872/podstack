// SPDX-License-Identifier: GPL-3.0-or-later
//! Tokens de cor do design system (subconjunto inicial da §8.2 do
//! `docs/port/05-design-system.md`). Nenhum hex literal fora de `theme/`.

pub const BG_CANVAS_DARK: u32 = 0x0E1116;
pub const BG_SURFACE_DARK: u32 = 0x151920;
pub const BG_OVERLAY_DARK: u32 = 0x222833;
pub const TEXT_PRIMARY_DARK: u32 = 0xE7EBF2;
pub const TEXT_SECONDARY_DARK: u32 = 0x9CA6B5;
pub const ACCENT_BRAND_DARK: u32 = 0x6366F1;
pub const ACCENT_TEXT_DARK: u32 = 0xA5B4FC;
pub const RUNNING_DARK: u32 = 0x22D3EE;
pub const DANGER_FG_DARK: u32 = 0xF85149;
pub const WARNING_SOLID_DARK: u32 = 0xD29922;

pub const BG_CANVAS_LIGHT: u32 = 0xF2F4F8;
pub const BG_SURFACE_LIGHT: u32 = 0xFFFFFF;
pub const TEXT_PRIMARY_LIGHT: u32 = 0x1A1F27;

/// Converte pixels lógicos em `f32` (o GPUI aplica a escala de DPI).
pub fn px_f32(value: f32) -> f32 {
    value
}

// Espaçamento (grade de 4 px)
pub const SPACE_2XS: f32 = 2.0;
pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 6.0;
pub const SPACE_MD: f32 = 8.0;
pub const SPACE_LG: f32 = 12.0;
pub const SPACE_XL: f32 = 16.0;
pub const SPACE_2XL: f32 = 20.0;
pub const SPACE_3XL: f32 = 24.0;

// Raios
pub const RADIUS_XS: f32 = 4.0;
pub const RADIUS_SM: f32 = 6.0;
pub const RADIUS_MD: f32 = 10.0;
pub const RADIUS_LG: f32 = 14.0;
