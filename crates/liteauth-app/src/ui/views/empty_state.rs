use gpui::{div, prelude::*, px, App, ClickEvent, IntoElement, Window};

use crate::theme::ThemePalette;
use crate::ui::primitives::button::{md_button, ButtonVariant};
use crate::ui::primitives::icon::render_icon;

/// Empty vault or empty search-result placeholder centered in the main list area.
pub fn empty_state_view(
    has_query: bool,
    palette: ThemePalette,
    on_add_first: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .flex_1()
        .p(px(28.0))
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(56.0))
                .rounded(px(28.0))
                .bg(palette.surface)
                .child(render_icon(
                    if has_query {
                        "icons/search.svg"
                    } else {
                        "icons/shield-key.svg"
                    },
                    28.0,
                    palette.text_tertiary,
                )),
        )
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(palette.text_primary)
                .child(if has_query {
                    "没有匹配的账号"
                } else {
                    "暂无 2FA 验证账号"
                }),
        )
        .child(
            div()
                .text_size(px(13.0))
                .text_color(palette.text_secondary)
                .text_center()
                .child(if has_query {
                    "请尝试其他发行方、账号名或备注关键字"
                } else {
                    "点击下方按钮或右下角 + 号添加您的首个 2FA 密钥"
                }),
        )
        .when(!has_query, |this| {
            this.child(div().pt(px(4.0)).child(md_button(
                "empty-add-first-btn",
                "添加首个账号",
                ButtonVariant::Primary,
                false,
                palette,
                on_add_first,
            )))
        })
}
