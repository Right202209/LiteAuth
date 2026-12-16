use gpui::{div, prelude::*, px, App, ClickEvent, IntoElement, Window};
use liteauth_core::format::format_account_title;
use liteauth_core::vault::model::AccountOtpView;

use crate::theme::ThemePalette;
use crate::ui::primitives::button::{md_button, ButtonVariant};
use crate::ui::primitives::modal::md_modal;

/// Irreversible account deletion confirmation dialog.
pub fn render_confirm_delete_dialog(
    account: &AccountOtpView,
    palette: ThemePalette,
    on_cancel: impl Fn(&ClickEvent, &mut Window, &mut App) + Clone + 'static,
    on_confirm: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let title = format_account_title(&account.issuer, &account.name);
    let cancel_btn = on_cancel.clone();

    let body = div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .text_size(px(13.0))
                .text_color(palette.text_primary)
                .child(format!("确定要永久删除 “{title}” 吗？")),
        )
        .child(
            div()
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(palette.warning_bg)
                .text_size(px(12.0))
                .text_color(palette.warning)
                .child("此操作不可撤销。删除前请确认您已在对应服务关闭 2FA 或保留了加密备份。"),
        )
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.0))
                .child(md_button(
                    "delete-cancel-btn",
                    "取消",
                    ButtonVariant::Secondary,
                    false,
                    palette,
                    cancel_btn,
                ))
                .child(md_button(
                    "delete-confirm-btn",
                    "确认删除",
                    ButtonVariant::Danger,
                    false,
                    palette,
                    on_confirm,
                )),
        )
        .into_any_element();

    md_modal("confirm-delete-modal", "删除账号", palette, on_cancel, body)
}
