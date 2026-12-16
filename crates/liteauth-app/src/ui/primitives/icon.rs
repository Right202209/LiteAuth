use gpui::{px, svg, Hsla, IntoElement, Styled};

/// Renders an embedded monochrome SVG icon tinted with `color`.
pub fn render_icon(path: &'static str, size_px: f32, color: Hsla) -> impl IntoElement {
    svg()
        .path(path)
        .size(px(size_px))
        .text_color(color)
        .flex_shrink_0()
}
