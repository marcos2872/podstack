// SPDX-License-Identifier: GPL-3.0-or-later
//! Paleta ANSI do terminal (dark/light) e superfície de código
//! (`docs/port/05-design-system.md` §4.10 e §8.2).

use super::tokens::{hex, Rgba};
use crate::theme::Theme;

pub const ANSI_DARK: [u32; 16] = [
    0x1B2029, 0xF85149, 0x3FB950, 0xD29922, 0x6366F1, 0xBC8CFF, 0x22D3EE, 0xE7EBF2, 0x3B4452,
    0xFF7B72, 0x56D364, 0xE3B341, 0xA5B4FC, 0xD2A8FF, 0x6EE7F9, 0xFFFFFF,
];

pub const ANSI_LIGHT: [u32; 16] = [
    0x1A1F27, 0xCF222E, 0x1A7F37, 0x9A6700, 0x3730A3, 0x8250DF, 0x0891B2, 0xF6F8FA, 0x525D6D,
    0xB42318, 0x146C2E, 0x7A5200, 0x6366F1, 0xA475F9, 0x0E7490, 0xFFFFFF,
];

pub const CODE_TEXT_DARK: Rgba = hex(0xE7EBF2);
pub const CODE_TEXT_LIGHT: Rgba = hex(0x1A1F27);

/// Converte a paleta ANSI (16 cores) para `Rgba`.
pub fn ansi_colors(dark: bool) -> [Rgba; 16] {
    let source = if dark { ANSI_DARK } else { ANSI_LIGHT };
    let mut out = [hex(0x000000); 16];
    for (slot, value) in out.iter_mut().zip(source) {
        *slot = hex(value);
    }
    out
}

/// Cor de texto sobre `code.bg` coerente com o tema.
pub fn code_text(theme: &Theme) -> Rgba {
    if theme.is_dark() {
        CODE_TEXT_DARK
    } else {
        CODE_TEXT_LIGHT
    }
}

/// Cor ANSI de índice `idx` (0–15) no tema atual.
pub fn ansi(theme: &Theme, idx: usize) -> Rgba {
    ansi_colors(theme.is_dark())[idx % 16]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::tokens::contrast_ratio;

    #[test]
    fn ansi_tables_have_16_distinct_slots() {
        assert_eq!(ansi_colors(true).len(), 16);
        assert_eq!(ansi_colors(false).len(), 16);
        assert_ne!(ANSI_DARK, ANSI_LIGHT);
        // Preto/branco ANSI e primeiro plano têm contraste suficiente sobre code.bg.
        let bg_dark = hex(0x0B0D11);
        let bg_light = hex(0xF6F8FA);
        assert!(contrast_ratio(ansi_colors(true)[7], bg_dark) >= 7.0);
        assert!(contrast_ratio(ansi_colors(true)[1], bg_dark) >= 4.5);
        assert!(contrast_ratio(ansi_colors(false)[0], bg_light) >= 7.0);
        assert!(contrast_ratio(CODE_TEXT_LIGHT, bg_light) >= 7.0);
    }
}
