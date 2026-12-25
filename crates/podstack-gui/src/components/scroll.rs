// SPDX-License-Identifier: GPL-3.0-or-later
//! Indicador de rolagem fino (o GPUI 0.3 reserva `scrollbar_width`, mas não
//! pinta thumb nativo). Lê `ScrollHandle` no prepaint, depois do prepaint do
//! container rolável, e desenha track + thumb proporcionais ao viewport.

use crate::theme::Theme;
use gpui::{
    canvas, point, px, quad, BorderStyle, Bounds, Canvas, Corners, Edges, Hsla, Pixels, Rgba,
    ScrollHandle,
};

pub type ScrollIndicatorState = Option<(Bounds<Pixels>, Bounds<Pixels>)>;

/// Calcula topo/altura do thumb em px dentro do track.
/// `offset_y` é negativo conforme desce; `max_offset_y` é a distância máxima.
pub fn scroll_thumb_metrics(
    offset_y: f32,
    max_offset_y: f32,
    viewport_h: f32,
    track_h: f32,
) -> Option<(f32, f32)> {
    if max_offset_y <= 0.0 || viewport_h <= 0.0 || track_h <= 0.0 {
        return None;
    }
    let content_h = viewport_h + max_offset_y;
    let thumb_h = (track_h * (viewport_h / content_h)).clamp(16.0_f32.min(track_h), track_h);
    let ratio = (-offset_y / max_offset_y).clamp(0.0, 1.0);
    Some(((track_h - thumb_h) * ratio, thumb_h))
}

/// Pinta track e thumb finos (4 px) sobre a área estilizada do canvas.
pub fn scroll_indicator(
    theme: &Theme,
    handle: ScrollHandle,
    track_color: Rgba,
    thumb_color: Rgba,
) -> Canvas<ScrollIndicatorState> {
    let _ = theme;
    canvas(
        move |bounds, _window, _cx| {
            let offset_y = handle.offset().y.as_f32();
            let max_offset_y = handle.max_offset().y.as_f32();
            let viewport_h = handle.bounds().size.height.as_f32();
            let track_h = bounds.size.height.as_f32();
            let (top, thumb_h) = scroll_thumb_metrics(offset_y, max_offset_y, viewport_h, track_h)?;
            let thumb = Bounds::new(
                point(bounds.left(), bounds.top() + px(top)),
                gpui::size(bounds.size.width, px(thumb_h)),
            );
            Some((bounds, thumb))
        },
        move |_bounds, state, window, _cx| {
            let Some((track, thumb)) = state else {
                return;
            };
            let radii = Corners::all(px(2.0));
            window.paint_quad(quad(
                track,
                radii,
                track_color,
                Edges::default(),
                Hsla::default(),
                BorderStyle::default(),
            ));
            window.paint_quad(quad(
                thumb,
                radii,
                thumb_color,
                Edges::default(),
                Hsla::default(),
                BorderStyle::default(),
            ));
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_metrics_follow_scroll_ratio() {
        assert_eq!(scroll_thumb_metrics(0.0, 0.0, 300.0, 292.0), None);
        let (top0, h) = scroll_thumb_metrics(0.0, 900.0, 380.0, 372.0).unwrap();
        assert_eq!(top0, 0.0);
        assert!((16.0..372.0).contains(&h));
        let (top1, h1) = scroll_thumb_metrics(-450.0, 900.0, 380.0, 372.0).unwrap();
        assert_eq!(h, h1);
        assert!((top1 - ((372.0 - h) * 0.5)).abs() < 0.01);
        let (top_end, _) = scroll_thumb_metrics(-900.0, 900.0, 380.0, 372.0).unwrap();
        assert!((top_end + h - 372.0).abs() < 0.01);
        // Offset além do máximo (overscroll) fica preso ao fim do track.
        let (top_over, _) = scroll_thumb_metrics(-1200.0, 900.0, 380.0, 372.0).unwrap();
        assert_eq!(top_over, top_end);
    }
}
