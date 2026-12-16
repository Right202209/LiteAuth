use std::sync::Arc;

use gpui::{canvas, fill, point, px, rgb, size, Bounds, Pixels, Styled};

/// Crisp pixel-aligned QR code canvas with white quiet zone (used for single-account export).
pub fn qr_matrix_canvas(
    width: usize,
    modules: Arc<Vec<bool>>,
    display_size_px: f32,
) -> impl gpui::IntoElement {
    canvas(
        move |_bounds, _window, _cx| (),
        move |bounds: Bounds<Pixels>, (), window, _cx| {
            // White quiet zone background
            window.paint_quad(fill(bounds, rgb(0xffffff)));
            if width == 0 || modules.len() < width * width {
                return;
            }
            let quiet_modules = 4usize;
            let total_modules = width + quiet_modules * 2;
            let side = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
            let cell = (side / total_modules as f32).floor().max(1.0);
            let drawn = cell * total_modules as f32;
            let offset_x =
                f32::from(bounds.origin.x) + ((f32::from(bounds.size.width) - drawn) * 0.5).floor();
            let offset_y = f32::from(bounds.origin.y)
                + ((f32::from(bounds.size.height) - drawn) * 0.5).floor();
            let dark_color = rgb(0x000000);

            for row in 0..width {
                let row_offset = row * width;
                for col in 0..width {
                    if modules[row_offset + col] {
                        let x = offset_x + (col + quiet_modules) as f32 * cell;
                        let y = offset_y + (row + quiet_modules) as f32 * cell;
                        window.paint_quad(fill(
                            Bounds::new(point(px(x), px(y)), size(px(cell), px(cell))),
                            dark_color,
                        ));
                    }
                }
            }
        },
    )
    .size(px(display_size_px))
    .flex_shrink_0()
}
