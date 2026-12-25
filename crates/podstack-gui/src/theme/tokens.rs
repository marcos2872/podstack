// SPDX-License-Identifier: GPL-3.0-or-later
//! Tokens do design system (`docs/port/05-design-system.md` §8.2).
//!
//! Nenhum hex literal, duração ou pixel mágico deve existir fora deste módulo
//! (e de `theme/code.rs`, para a paleta ANSI).

pub use gpui::Rgba;
use gpui::{px, FontWeight, Pixels};
use std::time::Duration;

/// Constrói uma cor sRGB a partir de um inteiro `0xRRGGBB` e alfa linear.
pub const fn rgba(v: u32, a: f32) -> Rgba {
    Rgba {
        r: ((v >> 16) & 0xFF) as f32 / 255.0,
        g: ((v >> 8) & 0xFF) as f32 / 255.0,
        b: (v & 0xFF) as f32 / 255.0,
        a,
    }
}

/// Cor opaca a partir de `0xRRGGBB`.
pub const fn hex(v: u32) -> Rgba {
    rgba(v, 1.0)
}

/// Modo de tema selecionável nas Configurações.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    /// Tema escuro (assinatura).
    Dark,
    /// Tema claro.
    Light,
    /// Segue a preferência do sistema.
    #[default]
    System,
}

/// Densidade da interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Density {
    /// Linhas de 36 px.
    #[default]
    Comfortable,
    /// Linhas de 30 px.
    Compact,
}

/// Resolve o modo efetivo do tema (`System` consulta a aparência do sistema).
pub fn resolve_mode(mode: ThemeMode, system_dark: bool) -> ThemeMode {
    match mode {
        ThemeMode::System => {
            if system_dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            }
        }
        other => other,
    }
}

/// Uma linha por token: `campo: dark_hex => light_hex`.
macro_rules! palette {
    ($($name:ident: $dark:literal => $light:literal),* $(,)?) => {
        /// Paleta semântica do tema (dark e light são pares completos).
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Palette { $(pub $name: Rgba,)* }
        /// Paleta dark (assinatura).
        pub const DARK: Palette = Palette { $($name: hex($dark),)* };
        /// Paleta light.
        pub const LIGHT: Palette = Palette { $($name: hex($light),)* };
    };
}

palette!(
    bg_canvas: 0x0E1116 => 0xF2F4F8,  bg_surface: 0x151920 => 0xFFFFFF,
    bg_raised: 0x1B2029 => 0xF8FAFC,  bg_overlay: 0x222833 => 0xFFFFFF,
    bg_hover: 0x1F2530 => 0xF1F3F7,   bg_active: 0x28303D => 0xE8ECF2,
    bg_selection: 0x1E2244 => 0xE7E9FB,
    border_subtle: 0x252C37 => 0xE4E8EF, border_default: 0x303845 => 0xD3DAE4,
    border_control: 0x606C80 => 0x7F8C9E, border_strong: 0x8A96A8 => 0x5E6B7D,
    text_primary: 0xE7EBF2 => 0x1A1F27, text_secondary: 0x9CA6B5 => 0x525D6D,
    text_muted: 0x909BAD => 0x5C6778, text_disabled: 0x4B5565 => 0xA4AEBC,
    text_on_accent: 0xFFFFFF => 0xFFFFFF,
    accent_text: 0xA5B4FC => 0x3730A3, accent_fill: 0x4F46E5 => 0x3730A3,
    accent_fill_hover: 0x5B5FEF => 0x4341C0, accent_fill_pressed: 0x4338CA => 0x2E2890,
    accent_brand: 0x6366F1 => 0x6366F1, accent_strong: 0x3730A3 => 0x3730A3,
    accent_soft: 0x23264A => 0xE7E9FB, focus_ring: 0xA5B4FC => 0x3730A3,
    running: 0x22D3EE => 0x0891B2, running_text: 0x22D3EE => 0x0B6E8A,
    success_fg: 0x3FB950 => 0x1A7F37, success_text: 0x3FB950 => 0x146C2E, success_soft: 0x12261A => 0xE6F4EA,
    warning_fg: 0xD29922 => 0x9A6700, warning_text: 0xD29922 => 0x7A5200, warning_soft: 0x2A2110 => 0xFFF4D6,
    danger_fg: 0xF85149 => 0xCF222E, danger_text: 0xF85149 => 0xB42318, danger_soft: 0x2E1717 => 0xFCE8E8,
    danger_fill: 0xC93C37 => 0xCF222E,
    info_fg: 0x58A6FF => 0x0969DA, info_text: 0x58A6FF => 0x0A5BBD, info_soft: 0x12233A => 0xE5F0FB,
);

/// Cor totalmente transparente (mantém o layout de bordas/fundos sem pintar).
pub const TRANSPARENT: Rgba = rgba(0x000000, 0.0);

pub const SCRIM_DARK: Rgba = rgba(0x05070A, 0.60);
pub const SCRIM_LIGHT: Rgba = rgba(0x1A1F27, 0.40);
pub const CODE_BG_DARK: Rgba = hex(0x0B0D11);
pub const CODE_BG_LIGHT: Rgba = hex(0xF6F8FA);

/// Retorna a paleta do modo efetivo (Dark/Light).
pub fn palette_for(mode: ThemeMode) -> Palette {
    match mode {
        ThemeMode::Light => LIGHT,
        _ => DARK,
    }
}

pub mod space {
    pub const TWO_XS: f32 = 2.0;
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 6.0;
    pub const MD: f32 = 8.0;
    pub const LG: f32 = 12.0;
    pub const XL: f32 = 16.0;
    pub const XXL: f32 = 20.0;
    pub const XXXL: f32 = 24.0;
    pub const GAP: f32 = 32.0;
    pub const XGAP: f32 = 40.0;
    pub const HUGE: f32 = 48.0;
}

pub mod radius {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 6.0;
    pub const MD: f32 = 10.0;
    pub const LG: f32 = 14.0;
    pub const PILL: f32 = 999.0;
}

pub mod size {
    pub const SIDEBAR: f32 = 224.0;
    pub const RAIL: f32 = 56.0;
    pub const INSPECTOR: f32 = 360.0;
    pub const INSPECTOR_WIDE: f32 = 400.0;
    pub const INSPECTOR_MIN: f32 = 320.0;
    pub const INSPECTOR_MAX: f32 = 480.0;
    pub const HEADER: f32 = 56.0;
    pub const TOOLBAR: f32 = 44.0;
    pub const TOOLBAR_COMPACT: f32 = 38.0;
    pub const STATUSBAR: f32 = 26.0;
    pub const ROW: f32 = 36.0;
    pub const ROW_COMPACT: f32 = 30.0;
    pub const TABLE_HEADER: f32 = 30.0;
    pub const TABLE_HEADER_COMPACT: f32 = 26.0;
    pub const CONTROL: f32 = 32.0;
    pub const CONTROL_SM: f32 = 28.0;
    pub const CONTROL_LG: f32 = 40.0;
    pub const NAV_ITEM: f32 = 34.0;
    pub const NAV_ITEM_COMPACT: f32 = 30.0;
    pub const MENU_ITEM: f32 = 30.0;
    pub const MENU_ITEM_COMPACT: f32 = 26.0;
    pub const TABS: f32 = 34.0;
    pub const DIALOG_HEADER: f32 = 56.0;
    pub const DIALOG_FOOTER: f32 = 56.0;
    pub const SETTINGS_CONTENT_MAX: f32 = 760.0;
    pub const HOME_MAX: f32 = 1120.0;
    pub const EMPTY_MAX: f32 = 420.0;
    pub const PALETTE: f32 = 560.0;
    pub const TARGET_MIN: f32 = 28.0;
    pub const CHECKBOX: f32 = 16.0;
    pub const STATUS_DOT: f32 = 8.0;
    pub const PROGRESS: f32 = 4.0;
    pub const DIALOG_SM: f32 = 440.0;
    pub const DIALOG_MD: f32 = 520.0;
    pub const DIALOG_LG: f32 = 680.0;
    pub const DIALOG_XL: f32 = 840.0;
    pub const SIDEBAR_NAV: f32 = 200.0;
    pub const SEARCH_WIDTH: f32 = 280.0;
    pub const TOAST_WIDTH: f32 = 340.0;
    pub const APPROVAL_CARD: f32 = 340.0;
    pub const SPARKLINE_W: f32 = 64.0;
    pub const SPARKLINE_H: f32 = 20.0;
    pub const COMPACT_BREAKPOINT: f32 = 1100.0;
    pub const WIDE_BREAKPOINT: f32 = 1500.0;
    pub const WINDOW_MIN_W: f32 = 960.0;
    pub const WINDOW_MIN_H: f32 = 600.0;
    pub const WINDOW_DEFAULT_W: f32 = 1280.0;
    pub const WINDOW_DEFAULT_H: f32 = 800.0;
    pub const MENU_MIN_W: f32 = 180.0;
    pub const MENU_MAX_W: f32 = 320.0;
    pub const ICON_SM: f32 = 14.0;
    pub const ICON: f32 = 16.0;
    pub const ICON_NAV: f32 = 18.0;
    pub const ICON_LG: f32 = 20.0;
    pub const ICON_XL: f32 = 24.0;
    pub const ILLUSTRATION: f32 = 48.0;
}

pub const UI_FONT: &str = "Inter";
pub const MONO_FONT: &str = "JetBrains Mono";

/// Estilo tipográfico (tamanho, entrelinha, peso, tracking).
#[derive(Clone, Copy, Debug)]
pub struct TypeStyle {
    pub size: f32,
    pub line: f32,
    pub weight: FontWeight,
    pub tracking: f32,
}

pub const DISPLAY: TypeStyle = TypeStyle {
    size: 28.0,
    line: 34.0,
    weight: FontWeight::BOLD,
    tracking: -0.02,
};
pub const TITLE_PAGE: TypeStyle = TypeStyle {
    size: 22.0,
    line: 28.0,
    weight: FontWeight::SEMIBOLD,
    tracking: -0.02,
};
pub const TITLE_SECTION: TypeStyle = TypeStyle {
    size: 17.0,
    line: 24.0,
    weight: FontWeight::SEMIBOLD,
    tracking: -0.01,
};
pub const TITLE_CARD: TypeStyle = TypeStyle {
    size: 15.0,
    line: 20.0,
    weight: FontWeight::SEMIBOLD,
    tracking: 0.0,
};
pub const BODY: TypeStyle = TypeStyle {
    size: 13.0,
    line: 19.0,
    weight: FontWeight::NORMAL,
    tracking: 0.0,
};
pub const BODY_MEDIUM: TypeStyle = TypeStyle {
    size: 13.0,
    line: 19.0,
    weight: FontWeight::MEDIUM,
    tracking: 0.0,
};
pub const SMALL: TypeStyle = TypeStyle {
    size: 12.0,
    line: 17.0,
    weight: FontWeight::NORMAL,
    tracking: 0.0,
};
pub const LABEL: TypeStyle = TypeStyle {
    size: 11.0,
    line: 15.0,
    weight: FontWeight::SEMIBOLD,
    tracking: 0.06,
};
pub const MONO: TypeStyle = TypeStyle {
    size: 12.0,
    line: 18.0,
    weight: FontWeight::NORMAL,
    tracking: 0.0,
};
pub const MONO_SM: TypeStyle = TypeStyle {
    size: 11.0,
    line: 16.0,
    weight: FontWeight::NORMAL,
    tracking: 0.0,
};
pub const STAT: TypeStyle = TypeStyle {
    size: 20.0,
    line: 24.0,
    weight: FontWeight::SEMIBOLD,
    tracking: -0.01,
};
pub const BUTTON_SM: TypeStyle = TypeStyle {
    size: 12.0,
    line: 16.0,
    weight: FontWeight::MEDIUM,
    tracking: 0.0,
};
pub const BUTTON_MD: TypeStyle = TypeStyle {
    size: 13.0,
    line: 16.0,
    weight: FontWeight::MEDIUM,
    tracking: 0.0,
};
pub const BUTTON_LG: TypeStyle = TypeStyle {
    size: 14.0,
    line: 20.0,
    weight: FontWeight::MEDIUM,
    tracking: 0.0,
};

/// Durações de movimento.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub fast: Duration,
    pub base: Duration,
    pub slow: Duration,
    pub overlay: Duration,
    pub spinner: Duration,
    pub shimmer: Duration,
    pub indeterminate: Duration,
}

pub const MOTION_FULL: Motion = Motion {
    fast: Duration::from_millis(90),
    base: Duration::from_millis(140),
    slow: Duration::from_millis(180),
    overlay: Duration::from_millis(220),
    spinner: Duration::from_millis(700),
    shimmer: Duration::from_millis(1400),
    indeterminate: Duration::from_millis(1500),
};

/// `reduced motion`: tudo vira 1 ms; loops deixam de rodar (ver `Motion::is_reduced`).
pub const MOTION_REDUCED: Motion = Motion {
    fast: Duration::from_millis(1),
    base: Duration::from_millis(1),
    slow: Duration::from_millis(1),
    overlay: Duration::from_millis(1),
    spinner: Duration::from_millis(1),
    shimmer: Duration::from_millis(1),
    indeterminate: Duration::from_millis(1),
};

impl Motion {
    /// Verdadeiro quando o movimento foi reduzido a 1 ms.
    pub fn is_reduced(&self) -> bool {
        self.fast <= Duration::from_millis(1)
    }
}

/// Tema efetivo (Global do GPUI).
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub mode: ThemeMode,
    pub palette: Palette,
    pub density: Density,
    pub motion: Motion,
}

impl gpui::Global for Theme {}

impl Theme {
    pub fn dark() -> Self {
        Self {
            mode: ThemeMode::Dark,
            palette: DARK,
            density: Density::Comfortable,
            motion: MOTION_FULL,
        }
    }

    pub fn light() -> Self {
        Self {
            mode: ThemeMode::Light,
            palette: LIGHT,
            density: Density::Comfortable,
            motion: MOTION_FULL,
        }
    }

    /// Tema resolvido a partir do modo pedido + aparência do sistema.
    pub fn resolve(
        mode: ThemeMode,
        density: Density,
        reduced_motion: bool,
        system_dark: bool,
    ) -> Self {
        let resolved = resolve_mode(mode, system_dark);
        let palette = palette_for(resolved);
        let motion = if reduced_motion {
            MOTION_REDUCED
        } else {
            MOTION_FULL
        };
        Self {
            mode: resolved,
            palette,
            density,
            motion,
        }
    }

    pub fn with_density(mut self, density: Density) -> Self {
        self.density = density;
        self
    }

    pub fn is_dark(&self) -> bool {
        self.mode == ThemeMode::Dark
    }

    pub fn row_h(&self) -> Pixels {
        px(match self.density {
            Density::Comfortable => size::ROW,
            Density::Compact => size::ROW_COMPACT,
        })
    }

    pub fn toolbar_h(&self) -> Pixels {
        px(match self.density {
            Density::Comfortable => size::TOOLBAR,
            Density::Compact => size::TOOLBAR_COMPACT,
        })
    }

    pub fn control_h(&self) -> Pixels {
        px(match self.density {
            Density::Comfortable => size::CONTROL,
            Density::Compact => size::CONTROL_SM,
        })
    }

    pub fn table_header_h(&self) -> Pixels {
        px(match self.density {
            Density::Comfortable => size::TABLE_HEADER,
            Density::Compact => size::TABLE_HEADER_COMPACT,
        })
    }

    pub fn nav_item_h(&self) -> Pixels {
        px(match self.density {
            Density::Comfortable => size::NAV_ITEM,
            Density::Compact => size::NAV_ITEM_COMPACT,
        })
    }

    pub fn menu_item_h(&self) -> Pixels {
        px(match self.density {
            Density::Comfortable => size::MENU_ITEM,
            Density::Compact => size::MENU_ITEM_COMPACT,
        })
    }

    pub fn scrim(&self) -> Rgba {
        if self.is_dark() {
            SCRIM_DARK
        } else {
            SCRIM_LIGHT
        }
    }

    pub fn code_bg(&self) -> Rgba {
        if self.is_dark() {
            CODE_BG_DARK
        } else {
            CODE_BG_LIGHT
        }
    }

    pub fn accent_hover(&self) -> Rgba {
        self.palette.accent_fill_hover
    }
}

/// Aproximação do easing padrão `cubic-bezier(0.2, 0.0, 0.0, 1.0)`.
///
/// Usa bisseção em x(t) e devolve y(t); `t` é saturado em `[0, 1]`.
pub fn ease_standard(t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let t = t.clamp(0.0, 1.0);
    let x1 = 0.2_f32;
    let x2 = 1.0_f32;
    // x(u) = 3(1-u)^2 u x1 + 3(1-u)u^2 x2 + u^3
    let bezier_x = |u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * x1 + 3.0 * inv * u * u * x2 + u * u * u
    };
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    for _ in 0..20 {
        let mid = 0.5 * (lo + hi);
        if bezier_x(mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let u = 0.5 * (lo + hi);
    let inv = 1.0 - u;
    // y1 = 0, y2 = 1
    3.0 * inv * u * u + u * u * u
}

/// Luminância relativa WCAG 2.2 (sRGB).
pub fn relative_luminance(color: Rgba) -> f32 {
    fn linear(channel: f32) -> f32 {
        let c = channel.clamp(0.0, 1.0);
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

/// Razão de contraste entre duas cores opacas (1.0–21.0).
pub fn contrast_ratio(a: Rgba, b: Rgba) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Indica se o contraste atinge o mínimo WCAG AA para texto normal.
pub fn passes_aa_text(a: Rgba, b: Rgba) -> bool {
    contrast_ratio(a, b) >= 4.5
}

/// Indica se o contraste atinge o mínimo WCAG AA para controles/ícones (3:1).
pub fn passes_aa_control(a: Rgba, b: Rgba) -> bool {
    contrast_ratio(a, b) >= 3.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn require_text(a: Rgba, b: Rgba, label: &str) {
        let ratio = contrast_ratio(a, b);
        assert!(ratio >= 4.5, "{label}: contraste {ratio:.2} < 4.5");
    }

    #[test]
    fn palettes_cover_semantic_pairs_and_contrast() {
        for (name, p) in [("dark", DARK), ("light", LIGHT)] {
            require_text(
                p.text_primary,
                p.bg_surface,
                &format!("{name} primary/surface"),
            );
            require_text(
                p.text_primary,
                p.bg_canvas,
                &format!("{name} primary/canvas"),
            );
            require_text(
                p.text_secondary,
                p.bg_surface,
                &format!("{name} secondary/surface"),
            );
            require_text(p.text_muted, p.bg_surface, &format!("{name} muted/surface"));
            require_text(p.text_muted, p.bg_canvas, &format!("{name} muted/canvas"));
            require_text(p.text_muted, p.bg_raised, &format!("{name} muted/raised"));
            require_text(p.text_muted, p.bg_overlay, &format!("{name} muted/overlay"));
            require_text(p.text_muted, p.bg_hover, &format!("{name} muted/hover"));
            require_text(p.text_muted, p.bg_active, &format!("{name} muted/active"));
            require_text(
                p.text_muted,
                p.bg_selection,
                &format!("{name} muted/selection"),
            );
            require_text(
                p.text_secondary,
                p.bg_selection,
                &format!("{name} secondary/selection"),
            );
            require_text(
                p.danger_text,
                p.bg_selection,
                &format!("{name} danger/selection"),
            );
            // Placeholder de campos usa text.muted sobre bg.raised.
            require_text(
                p.text_muted,
                p.bg_raised,
                &format!("{name} placeholder/raised"),
            );
            require_text(
                p.accent_text,
                p.bg_surface,
                &format!("{name} accent/surface"),
            );
            require_text(
                p.text_on_accent,
                p.accent_fill,
                &format!("{name} on-accent/fill"),
            );
            require_text(
                p.text_on_accent,
                p.accent_fill_hover,
                &format!("{name} on-accent/hover"),
            );
            require_text(
                p.text_on_accent,
                p.danger_fill,
                &format!("{name} on-accent/danger"),
            );
            require_text(
                p.success_text,
                p.success_soft,
                &format!("{name} success/soft"),
            );
            require_text(
                p.warning_text,
                p.warning_soft,
                &format!("{name} warning/soft"),
            );
            require_text(p.danger_text, p.danger_soft, &format!("{name} danger/soft"));
            require_text(p.info_text, p.info_soft, &format!("{name} info/soft"));
            require_text(p.focus_ring, p.bg_surface, &format!("{name} focus/surface"));
            require_text(
                p.running_text,
                p.accent_soft,
                &format!("{name} running_text/soft"),
            );
            assert!(
                passes_aa_control(p.border_control, p.bg_surface),
                "{name} border_control/surface < 3:1"
            );
            assert!(
                passes_aa_control(p.border_control, p.bg_raised),
                "{name} border_control/raised < 3:1"
            );
        }
    }

    #[test]
    fn theme_resolution_and_density_sizes() {
        assert_eq!(resolve_mode(ThemeMode::System, true), ThemeMode::Dark);
        assert_eq!(resolve_mode(ThemeMode::System, false), ThemeMode::Light);
        assert_eq!(resolve_mode(ThemeMode::Dark, false), ThemeMode::Dark);
        let theme = Theme::resolve(ThemeMode::System, Density::Compact, true, true);
        assert_eq!(theme.mode, ThemeMode::Dark);
        assert_eq!(theme.density, Density::Compact);
        assert!(theme.motion.is_reduced());
        assert_eq!(theme.row_h(), px(size::ROW_COMPACT));
        let default_theme = Theme::dark();
        assert_eq!(default_theme.row_h(), px(size::ROW));
        assert_eq!(default_theme.toolbar_h(), px(size::TOOLBAR));
        assert!(matches!(theme.palette, Palette { .. }));
        assert_ne!(DARK, LIGHT);
    }

    #[test]
    fn ease_standard_is_bounded_and_monotonic() {
        assert_eq!(ease_standard(-1.0), 0.0);
        assert_eq!(ease_standard(0.0), 0.0);
        assert!((ease_standard(1.0) - 1.0).abs() < 0.01);
        let mut last = 0.0;
        for i in 0..=20 {
            let v = ease_standard(i as f32 / 20.0);
            assert!(v >= last - 1e-4, "não monotônico em {i}");
            last = v;
        }
    }

    #[test]
    fn luminance_reference_values() {
        assert!((relative_luminance(hex(0x000000))).abs() < 1e-6);
        assert!((relative_luminance(hex(0xFFFFFF)) - 1.0).abs() < 1e-4);
        assert!(contrast_ratio(hex(0x000000), hex(0xFFFFFF)) > 20.0);
        assert!(passes_aa_text(hex(0xFFFFFF), hex(0x000000)));
        assert!(!passes_aa_text(hex(0x777777), hex(0x666666)));
    }
}
