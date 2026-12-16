use gpui::{div, prelude::*, px, Context, Entity, Subscription, Window};
use liteauth_core::format::format_error_message;
use zeroize::Zeroizing;

use crate::app_controller::AppController;
use crate::desktop::file_dialog::pick_backup_file_bytes;
use crate::theme::ThemePalette;
use crate::ui::primitives::button::{md_button, ButtonVariant};
use crate::ui::primitives::checkbox::md_checkbox_row;
use crate::ui::primitives::icon::render_icon;
use crate::ui::primitives::text_input::{TextInput, TextInputEvent, TextInputOptions};

/// Recoverable corrupted-vault screen when both `vault.dat` and `vault.dat.bak` fail integrity checks.
/// Offers (1) restore from `.liteauth` encrypted backup or (2) archive corrupted files to `.corrupted`
/// and reinitialize an empty vault.
pub struct VaultRecoveryView {
    controller: Entity<AppController>,
    backup_filename: Option<String>,
    backup_bytes: Option<Vec<u8>>,
    passphrase_input: Entity<TextInput>,
    confirm_reset: bool,
    busy: bool,
    error: Option<String>,
    _pass_sub: Subscription,
}

impl VaultRecoveryView {
    pub fn new(
        controller: Entity<AppController>,
        palette: ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let passphrase_input = cx.new(|cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "输入备份口令".into(),
                    masked: true,
                    sensitive: true,
                    ..Default::default()
                },
                palette,
                cx,
            )
        });
        let _pass_sub = cx.subscribe_in(
            &passphrase_input,
            window,
            |this, _, ev: &TextInputEvent, _, cx| {
                if matches!(ev, TextInputEvent::Submit) {
                    this.restore_from_backup(cx);
                }
            },
        );

        Self {
            controller,
            backup_filename: None,
            backup_bytes: None,
            passphrase_input,
            confirm_reset: false,
            busy: false,
            error: None,
            _pass_sub,
        }
    }

    fn pick_backup_file(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let picked = pick_backup_file_bytes().await;
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                match picked {
                    Ok(Some((name, bytes))) => {
                        view.backup_filename = Some(name);
                        view.backup_bytes = Some(bytes);
                        view.error = None;
                    }
                    Ok(None) => {}
                    Err(err) => {
                        view.error = Some(err.user_message());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn restore_from_backup(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(bytes) = self.backup_bytes.clone() else {
            self.error = Some("请先选择 .liteauth 加密备份文件".to_string());
            cx.notify();
            return;
        };
        let passphrase = Zeroizing::new(self.passphrase_input.read(cx).text().to_string());
        if passphrase.is_empty() {
            self.error = Some("请输入该备份文件的加密口令".to_string());
            cx.notify();
            return;
        }

        self.busy = true;
        self.error = None;
        cx.notify();

        let core_state = self.controller.read(cx).core_state();
        let controller = self.controller.clone();
        let passphrase_input = self.passphrase_input.clone();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(
                    async move { core_state.recover_vault_from_backup_bytes(&bytes, &passphrase) },
                )
                .await;
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                passphrase_input.update(cx, |input, cx| input.clear(cx));
                match res {
                    Ok(status) => {
                        view.backup_bytes = None;
                        view.backup_filename = None;
                        controller.update(cx, |c, cx| {
                            c.apply_unlocked_status(status, cx);
                            c.notify_toast("已从备份恢复密钥库".to_string(), cx);
                        });
                    }
                    Err(err) => {
                        view.error = Some(format_error_message(&err));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reset_corrupted_vault(&mut self, cx: &mut Context<Self>) {
        if self.busy || !self.confirm_reset {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();

        let core_state = self.controller.read(cx).core_state();
        let controller = self.controller.clone();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { core_state.reset_corrupted_vault() })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                match res {
                    Ok(status) => {
                        view.confirm_reset = false;
                        view.backup_bytes = None;
                        view.backup_filename = None;
                        view.passphrase_input
                            .update(cx, |input, cx| input.clear(cx));
                        controller.update(cx, |c, cx| {
                            c.apply_unlocked_status(status, cx);
                            c.notify_toast("已归档损坏文件并初始化空密钥库".to_string(), cx);
                        });
                    }
                    Err(err) => {
                        view.error = Some(format_error_message(&err));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for VaultRecoveryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.controller.read(cx).status().clone();
        let palette = ThemePalette::resolve(status.settings.theme, window.appearance());
        self.passphrase_input
            .update(cx, |input, _| input.set_palette(palette));

        let reason = status
            .corruption_message
            .unwrap_or_else(|| "主数据文件与 .bak 备份均无法通过完整性校验。".to_string());

        div()
            .id("vault-recovery-scroll")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .p(px(18.0))
            .gap(px(14.0))
            .bg(palette.bg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(render_icon("icons/shield-key.svg", 28.0, palette.warning))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .child("密钥库文件异常"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(palette.text_secondary)
                                    .child("为避免覆盖现有文件，LiteAuth 已暂停自动写入"),
                            ),
                    ),
            )
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(palette.warning_bg)
                    .text_color(palette.warning)
                    .text_size(px(12.0))
                    .child(reason),
            )
            .when_some(self.error.clone(), |this, err| {
                this.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .bg(palette.warning_bg)
                        .text_color(palette.warning)
                        .text_size(px(12.0))
                        .child(err),
                )
            })
            // Option 1: Restore from backup
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .p(px(14.0))
                    .rounded(px(12.0))
                    .bg(palette.surface)
                    .border_1()
                    .border_color(palette.divider)
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child("方式 1：从 .liteauth 加密备份恢复"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(md_button(
                                "recovery-pick-file",
                                "选择备份文件",
                                ButtonVariant::Secondary,
                                self.busy,
                                palette,
                                cx.listener(|this, _, _, cx| this.pick_backup_file(cx)),
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(12.0))
                                    .text_color(palette.text_secondary)
                                    .truncate()
                                    .child(
                                        self.backup_filename
                                            .clone()
                                            .unwrap_or_else(|| "未选择文件".to_string()),
                                    ),
                            ),
                    )
                    .child(self.passphrase_input.clone())
                    .child(md_button(
                        "recovery-restore-btn",
                        if self.busy {
                            "正在恢复..."
                        } else {
                            "验证并恢复备份"
                        },
                        ButtonVariant::Primary,
                        self.busy || self.backup_bytes.is_none(),
                        palette,
                        cx.listener(|this, _, _, cx| this.restore_from_backup(cx)),
                    )),
            )
            // Option 2: Archive & Reset
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .p(px(14.0))
                    .rounded(px(12.0))
                    .bg(palette.surface)
                    .border_1()
                    .border_color(palette.divider)
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child("方式 2：归档损坏文件并重建空密钥库"),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(palette.text_secondary)
                            .child("原有损坏文件将被保留并重命名为 .corrupted 后缀，随后创建新的空密钥库。"),
                    )
                    .child(md_checkbox_row(
                        "recovery-confirm-reset",
                        "我已知晓将创建空密钥库并保留损坏归档",
                        self.confirm_reset,
                        self.busy,
                        palette,
                        cx.listener(|this, _, _, cx| {
                            this.confirm_reset = !this.confirm_reset;
                            cx.notify();
                        }),
                    ))
                    .child(md_button(
                        "recovery-reset-btn",
                        "归档并重建空密钥库",
                        ButtonVariant::Danger,
                        self.busy || !self.confirm_reset,
                        palette,
                        cx.listener(|this, _, _, cx| this.reset_corrupted_vault(cx)),
                    )),
            )
    }
}
