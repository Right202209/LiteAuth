use gpui::{div, px, IntoElement, ParentElement, SharedString, Styled};

use crate::theme::ThemePalette;

/// Bottom-floating Material Design 3 SnackBar notification (never displays secrets or OTP codes).
pub fn md_snackbar(message: impl Into<SharedString>, palette: ThemePalette) -> impl IntoElement {
    div()
        .absolute()
        .left(px(16.0))
        .right(px(16.0))
        .bottom(px(16.0))
        .flex()
        .justify_center()
        .child(
            div()
                .px(px(14.0))
                .py(px(10.0))
                .rounded(px(10.0))
                .bg(palette.snackbar_bg)
                .text_color(palette.snackbar_text)
                .text_size(px(13.0))
                .shadow_md()
                .max_w_full()
                .child(message.into()),
        )
}
