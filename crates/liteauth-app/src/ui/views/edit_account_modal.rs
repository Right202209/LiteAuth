use std::sync::Arc;

use gpui::{div, prelude::*, px, Context, Entity, EventEmitter, Window};
use liteauth_core::format::format_error_message;
use liteauth_core::qr::generate_qr_matrix;
use liteauth_core::vault::model::{
    AccountOtpView, AuthMode, RevealedAccountSecret, UpdateAccountInput,
};
use zeroize::Zeroizing;

use crate::app_controller::AppController;
use crate::theme::ThemePalette;
use crate::ui::primitives::button::{md_button, ButtonVariant};
use crate::ui::primitives::checkbox::md_checkbox_row;
use crate::ui::primitives::modal::md_modal;
use crate::ui::primitives::qr_render::qr_matrix_canvas;
use crate::ui::primitives::text_input::{TextInput, TextInputOptions};

pub struct EditModalClosed;

/// Metadata-only account editor with secondary-confirmed (and master-password gated)
/// raw secret & single-account `otpauth://` QR export.
pub struct EditAccountModal {
    controller: Entity<AppController>,
    account: AccountOtpView,
    issuer_input: Entity<TextInput>,
    name_input: Entity<TextInput>,
    note_input: Entity<TextInput>,
    pinned: bool,
    reveal_section_open: bool,
    reveal_pw_input: Entity<TextInput>,
    revealed: Option<(RevealedAccountSecret, usize, Arc<Vec<bool>>)>,
    busy: bool,
    error: Option<String>,
}

impl EventEmitter<EditModalClosed> for EditAccountModal {}

impl EditAccountModal {
    pub fn new(
        controller: Entity<AppController>,
        account: AccountOtpView,
        reveal_open: bool,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> Self {
        let issuer_val = account.issuer.clone();
        let name_val = account.name.clone();
        let note_val = account.note.clone();
        let pinned = account.pinned;

        let issuer_input = cx.new(|cx| {
            let mut ti = TextInput::new(
                TextInputOptions {
                    placeholder: "服务 / 发行方（选填，例如 GitHub）".into(),
                    ..Default::default()
                },
                palette,
                cx,
            );
            ti.set_text(issuer_val, cx);
            ti
        });
        let name_input = cx.new(|cx| {
            let mut ti = TextInput::new(
                TextInputOptions {
                    placeholder: "账号名 / 自定义别名（必填）".into(),
                    ..Default::default()
                },
                palette,
                cx,
            );
            ti.set_text(name_val, cx);
            ti
        });
        let note_input = cx.new(|cx| {
            let mut ti = TextInput::new(
                TextInputOptions {
                    placeholder: "备注（选填）".into(),
                    ..Default::default()
                },
                palette,
                cx,
            );
            ti.set_text(note_val, cx);
            ti
        });
        let reveal_pw_input = cx.new(|cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "输入主密码以验证身份".into(),
                    masked: true,
                    sensitive: true,
                    ..Default::default()
                },
                palette,
                cx,
            )
        });

        Self {
            controller,
            account,
            issuer_input,
            name_input,
            note_input,
            pinned,
            reveal_section_open: reveal_open,
            reveal_pw_input,
            revealed: None,
            busy: false,
            error: None,
        }
    }

    pub fn hide_secret(&mut self, cx: &mut Context<Self>) {
        // Dropping `RevealedAccountSecret` automatically zeroizes secret & URI buffers
        self.revealed = None;
        self.reveal_pw_input.update(cx, |input, cx| input.clear(cx));
        cx.notify();
    }

    fn save_metadata(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let name = self.name_input.read(cx).text().trim().to_string();
        if name.is_empty() {
            self.error = Some("请填写账号名 / 自定义别名".to_string());
            cx.notify();
            return;
        }
        let issuer = self.issuer_input.read(cx).text().trim().to_string();
        let note = self.note_input.read(cx).text().trim().to_string();

        let input = UpdateAccountInput {
            id: self.account.id.clone(),
            issuer,
            name,
            note,
            pinned: self.pinned,
        };
        match self
            .controller
            .update(cx, |c, cx| c.update_account(input, cx))
        {
            Ok(_) => {
                self.hide_secret(cx);
                cx.emit(EditModalClosed);
            }
            Err(err) => {
                self.error = Some(format_error_message(&err));
                cx.notify();
            }
        }
    }

    fn request_reveal_secret(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let auth_mode = self.controller.read(cx).status().auth_mode;
        let password = if auth_mode == AuthMode::MasterPassword {
            let pw = Zeroizing::new(self.reveal_pw_input.read(cx).text().to_string());
            if pw.is_empty() {
                self.error = Some("请输入主密码以查看原始密钥".to_string());
                cx.notify();
                return;
            }
            Some(pw)
        } else {
            None
        };

        self.busy = true;
        self.error = None;
        cx.notify();

        let core_state = self.controller.read(cx).core_state();
        let account_id = self.account.id.clone();
        let pw_input = self.reveal_pw_input.clone();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let revealed = core_state
                        .reveal_account_secret(&account_id, password.map(|z| (*z).clone()))?;
                    let (width, modules) = generate_qr_matrix(&revealed.otpauth_uri)
                        .map_err(liteauth_core::error::IpcError::from)?;
                    Ok::<_, liteauth_core::error::IpcError>((revealed, width, Arc::new(modules)))
                })
                .await;

            let _ = this.update(cx, |modal, cx| {
                modal.busy = false;
                pw_input.update(cx, |input, cx| input.clear(cx));
                match result {
                    Ok(data) => {
                        // Ignore stale reveal completion if the user collapsed the section or locked the vault
                        if modal.reveal_section_open && modal.controller.read(cx).status().unlocked
                        {
                            modal.revealed = Some(data);
                        }
                    }
                    Err(err) => {
                        modal.error = Some(format_error_message(&err));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for EditAccountModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.controller.read(cx).status().clone();
        let palette = ThemePalette::resolve(status.settings.theme, window.appearance());
        self.issuer_input.update(cx, |i, _| i.set_palette(palette));
        self.name_input.update(cx, |i, _| i.set_palette(palette));
        self.note_input.update(cx, |i, _| i.set_palette(palette));
        self.reveal_pw_input
            .update(cx, |i, _| i.set_palette(palette));

        let needs_password = status.auth_mode == AuthMode::MasterPassword;

        let body =
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .when_some(self.error.clone(), |this, err| {
                    this.child(
                        div()
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(palette.warning_bg)
                            .text_size(px(12.0))
                            .text_color(palette.warning)
                            .child(err),
                    )
                })
                .child(field_block(
                    "发行方 / 服务名",
                    self.issuer_input.clone(),
                    palette,
                ))
                .child(field_block(
                    "账号名 / 别名 *",
                    self.name_input.clone(),
                    palette,
                ))
                .child(field_block("备注", self.note_input.clone(), palette))
                .child(md_checkbox_row(
                    "edit-pinned-toggle",
                    "置顶显示在列表顶部",
                    self.pinned,
                    self.busy,
                    palette,
                    cx.listener(|this, _, _, cx| {
                        this.pinned = !this.pinned;
                        cx.notify();
                    }),
                ))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.0))
                        .child(md_button(
                            "edit-cancel-btn",
                            "取消",
                            ButtonVariant::Secondary,
                            self.busy,
                            palette,
                            cx.listener(|this, _, _, cx| {
                                this.hide_secret(cx);
                                cx.emit(EditModalClosed);
                            }),
                        ))
                        .child(md_button(
                            "edit-save-btn",
                            "保存更改",
                            ButtonVariant::Primary,
                            self.busy,
                            palette,
                            cx.listener(|this, _, _, cx| this.save_metadata(cx)),
                        )),
                )
                // Divider + Gated Secret / QR Export Section
                .child(div().h(px(1.0)).my(px(2.0)).bg(palette.divider))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child("密钥与迁移二维码"),
                        )
                        .child(md_button(
                            "edit-toggle-reveal-section",
                            if self.reveal_section_open {
                                "收起"
                            } else {
                                "展开导出"
                            },
                            ButtonVariant::Text,
                            false,
                            palette,
                            cx.listener(|this, _, _, cx| {
                                this.reveal_section_open = !this.reveal_section_open;
                                if !this.reveal_section_open {
                                    this.hide_secret(cx);
                                }
                                cx.notify();
                            }),
                        )),
                )
                .when(self.reveal_section_open, |this| {
                    if let Some((revealed, qr_w, qr_modules)) = self.revealed.as_ref() {
                        let secret_display = revealed.secret.clone();
                        this.child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(10.0))
                                .p(px(12.0))
                                .rounded(px(10.0))
                                .bg(palette.surface)
                                .border_1()
                                .border_color(palette.divider)
                                .child(
                                    div().p(px(6.0)).rounded(px(8.0)).bg(palette.qr_bg).child(
                                        qr_matrix_canvas(*qr_w, Arc::clone(qr_modules), 176.0),
                                    ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .p(px(8.0))
                                        .rounded(px(8.0))
                                        .bg(palette.bg)
                                        .border_1()
                                        .border_color(palette.border)
                                        .font_family("monospace")
                                        .text_size(px(12.0))
                                        .text_color(palette.text_primary)
                                        .child(secret_display),
                                )
                                .child(md_button(
                                    "edit-hide-secret-btn",
                                    "隐藏密钥",
                                    ButtonVariant::Secondary,
                                    false,
                                    palette,
                                    cx.listener(|this, _, _, cx| this.hide_secret(cx)),
                                )),
                        )
                    } else {
                        this.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .p(px(10.0))
                            .rounded(px(10.0))
                            .bg(palette.surface)
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(palette.text_secondary)
                                    .child(
                                        "请确认周围无人窥屏后再显示原始 Base32 密钥与迁移二维码。",
                                    ),
                            )
                            .when(needs_password, |inner| {
                                inner.child(self.reveal_pw_input.clone())
                            })
                            .child(md_button(
                                "edit-confirm-reveal-btn",
                                if self.busy {
                                    "正在验证..."
                                } else {
                                    "确认查看密钥与二维码"
                                },
                                ButtonVariant::Secondary,
                                self.busy,
                                palette,
                                cx.listener(|this, _, _, cx| this.request_reveal_secret(cx)),
                            )),
                    )
                    }
                })
                .into_any_element();

        md_modal(
            "edit-account-modal",
            "编辑账号",
            palette,
            cx.listener(|this, _, _, cx| {
                this.hide_secret(cx);
                cx.emit(EditModalClosed);
            }),
            body,
        )
    }
}

fn field_block(
    label: &'static str,
    input: Entity<TextInput>,
    palette: ThemePalette,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(palette.text_secondary)
                .child(label),
        )
        .child(input)
}
