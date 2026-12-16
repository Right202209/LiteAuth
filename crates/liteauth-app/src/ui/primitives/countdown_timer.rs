use std::f32::consts::{FRAC_PI_2, TAU};

use gpui::{canvas, point, px, Bounds, PathBuilder, Pixels, Styled};

use crate::theme::ThemePalette;

/// Google Authenticator style circular countdown pie timer.
/// Paints a subtle circular track and a clockwise shrinking pie wedge starting from 12 o'clock,
/// switching to `palette.warning` when `is_expiring` (`<= 5s`).
pub fn countdown_timer(
    remaining_ms: u64,
    period_ms: u64,
    is_expiring: bool,
    size_px: f32,
    palette: ThemePalette,
) -> impl gpui::IntoElement {
    let progress = if period_ms == 0 {
        0.0f32
    } else {
        (remaining_ms as f32 / period_ms as f32).clamp(0.0, 1.0)
    };
    let fill_color = if is_expiring {
        palette.warning
    } else {
        palette.primary
    };
    let track_color = palette.timer_track;

    canvas(
        move |_bounds, _window, _cx| (),
        move |bounds: Bounds<Pixels>, (), window, _cx| {
            let cx_px = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy_px = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let radius = (f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5
                - 1.0)
                .max(2.0);

            // Background circle track
            if let Some(track_path) = build_circle_path(cx_px, cy_px, radius) {
                window.paint_path(track_path, track_color);
            }

            // Remaining time pie wedge (sweeping clockwise from 12 o'clock)
            if progress >= 0.999 {
                if let Some(full_path) = build_circle_path(cx_px, cy_px, radius) {
                    window.paint_path(full_path, fill_color);
                }
            } else if progress > 0.005 {
                if let Some(wedge_path) = build_pie_wedge_path(cx_px, cy_px, radius, progress) {
                    window.paint_path(wedge_path, fill_color);
                }
            }
        },
    )
    .size(px(size_px))
    .flex_shrink_0()
}

fn build_circle_path(cx: f32, cy: f32, radius: f32) -> Option<gpui::Path> {
    const SEGMENTS: usize = 36;
    let mut builder = PathBuilder::fill();
    for i in 0..=SEGMENTS {
        let angle = -FRAC_PI_2 + TAU * (i as f32 / SEGMENTS as f32);
        let pt = point(px(cx + radius * angle.cos()), px(cy + radius * angle.sin()));
        if i == 0 {
            builder.move_to(pt);
        } else {
            builder.line_to(pt);
        }
    }
    builder.close();
    builder.build().ok()
}

fn build_pie_wedge_path(cx: f32, cy: f32, radius: f32, progress: f32) -> Option<gpui::Path> {
    let sweep = TAU * progress;
    let start_angle = -FRAC_PI_2 + (TAU - sweep);
    let end_angle = -FRAC_PI_2 + TAU;
    let steps = ((sweep / TAU) * 40.0).ceil().clamp(4.0, 40.0) as usize;

    let mut builder = PathBuilder::fill();
    builder.move_to(point(px(cx), px(cy)));
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let angle = start_angle + (end_angle - start_angle) * t;
        let pt = point(px(cx + radius * angle.cos()), px(cy + radius * angle.sin()));
        builder.line_to(pt);
    }
    builder.close();
    builder.build().ok()
}
