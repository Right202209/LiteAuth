use gpui::{div, prelude::*, px, Context, Entity, EventEmitter, Window};
use liteauth_core::format::{
    format_account_title, format_error_message, normalize_secret_preview,
    validate_base32_secret_input,
};
use liteauth_core::otp::{OtpAlgorithm, OtpType};
use liteauth_core::state::ParsedAccountPreview;
use liteauth_core::vault::model::{AddAccountInput, SkippedImportItem};
use zeroize::Zeroizing;

use crate::app_controller::AppController;
use crate::desktop::clipboard_import::recognize_clipboard;
use crate::desktop::file_dialog::{pick_backup_file_bytes, pick_qr_image_bytes};
use crate::theme::ThemePalette;
use crate::ui::primitives::button::{md_button, ButtonVariant};
use crate::ui::primitives::checkbox::md_checkbox_row;
use crate::ui::primitives::modal::md_modal;
use crate::ui::primitives::select::md_choice_bar;
use crate::ui::primitives::text_input::{TextInput, TextInputOptions};
use crate::ui::views::fab_menu::AddMode;

pub struct AddModalClosed;

/// 4-tab account creation & import modal:
/// - `Manual`: Custom account name, issuer, Base32 secret (live validation + zeroize), note, advanced OTP options
/// - `Uri`: Standard `otpauth://` and Google Authenticator `otpauth-migration://` URI parser
/// - `Qr`: Native QR image file picker & clipboard QR image decoder
/// - `Batch`: Parsed migration preview list (with optional skip-invalid) & `.liteauth` encrypted backup import
pub struct AddAccountModal {
    controller: Entity<AppController>,
    mode: AddMode,
    issuer_input: Entity<TextInput>,
    name_input: Entity<TextInput>,
    secret_input: Entity<TextInput>,
    note_input: Entity<TextInput>,
    show_advanced: bool,
    otp_type: OtpType,
    algorithm: OtpAlgorithm,
    digits: u8,
    period_input: Entity<TextInput>,
    counter_input: Entity<TextInput>,
    uri_input: Entity<TextInput>,
    previews: Vec<ParsedAccountPreview>,
    parse_skipped: Vec<SkippedImportItem>,
    submit_skipped: Vec<SkippedImportItem>,
    skip_invalid_on_batch: bool,
    backup_filename: Option<String>,
    backup_bytes: Option<Vec<u8>>,
    backup_pass_input: Entity<TextInput>,
    replace_existing: bool,
    busy: bool,
    closed: bool,
    error: Option<String>,
}

impl EventEmitter<AddModalClosed> for AddAccountModal {}

impl AddAccountModal {
    pub fn new(
        controller: Entity<AppController>,
        initial_mode: AddMode,
        initial_previews: Vec<ParsedAccountPreview>,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> Self {
        let single = if initial_previews.len() == 1 {
            Some(initial_previews[0].clone())
        } else {
            None
        };
        let mode = if initial_previews.len() > 1 {
            AddMode::Batch
        } else if single.is_some() {
            AddMode::Manual
        } else {
            initial_mode
        };

        let issuer_val = single
            .as_ref()
            .map(|p| p.issuer.clone())
            .unwrap_or_default();
        let name_val = single.as_ref().map(|p| p.name.clone()).unwrap_or_default();
        let secret_val = single
            .as_ref()
            .map(|p| p.secret.clone())
            .unwrap_or_default();
        let otp_type = single.as_ref().map(|p| p.otp_type).unwrap_or(OtpType::Totp);
        let algorithm = single
            .as_ref()
            .map(|p| p.algorithm)
            .unwrap_or(OtpAlgorithm::Sha1);
        let digits = single.as_ref().map(|p| p.digits).unwrap_or(6);
        let period_str = single
            .as_ref()
            .map(|p| p.period.to_string())
            .unwrap_or_else(|| "30".to_string());
        let counter_str = single
            .as_ref()
            .map(|p| p.counter.to_string())
            .unwrap_or_else(|| "0".to_string());

        let issuer_input = cx.new(|cx| {
            let mut ti = TextInput::new(
                TextInputOptions {
                    placeholder: "例如 GitHub、Google（选填）".into(),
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
                    placeholder: "例如 alice@example.com（必填）".into(),
                    ..Default::default()
                },
                palette,
                cx,
            );
            ti.set_text(name_val, cx);
            ti
        });
        let secret_input = cx.new(|cx| {
            let mut ti = TextInput::new(
                TextInputOptions {
                    placeholder: "Base32 密钥（A-Z, 2-7，至少 16 位）".into(),
                    sensitive: true,
                    monospace: true,
                    ..Default::default()
                },
                palette,
                cx,
            );
            ti.set_text(secret_val, cx);
            ti
        });
        let note_input = cx.new(|cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "备注（选填）".into(),
                    ..Default::default()
                },
                palette,
                cx,
            )
        });
        let period_input = cx.new(|cx| {
            let mut ti = TextInput::new(
                TextInputOptions {
                    placeholder: "30".into(),
                    monospace: true,
                    ..Default::default()
                },
                palette,
                cx,
            );
            ti.set_text(period_str, cx);
            ti
        });
        let counter_input = cx.new(|cx| {
            let mut ti = TextInput::new(
                TextInputOptions {
                    placeholder: "0".into(),
                    monospace: true,
                    ..Default::default()
                },
                palette,
                cx,
            );
            ti.set_text(counter_str, cx);
            ti
        });
        let uri_input = cx.new(|cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "粘贴 otpauth:// 或 otpauth-migration:// 链接...".into(),
                    multiline: true,
                    sensitive: true,
                    monospace: true,
                    ..Default::default()
                },
                palette,
                cx,
            )
        });
        let backup_pass_input = cx.new(|cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "输入备份加密口令".into(),
                    masked: true,
                    sensitive: true,
                    ..Default::default()
                },
                palette,
                cx,
            )
        });

        let batch_previews = if initial_previews.len() > 1 {
            initial_previews
        } else {
            Vec::new()
        };

        Self {
            controller,
            mode,
            issuer_input,
            name_input,
            secret_input,
            note_input,
            show_advanced: false,
            otp_type,
            algorithm,
            digits,
            period_input,
            counter_input,
            uri_input,
            previews: batch_previews,
            parse_skipped: Vec::new(),
            submit_skipped: Vec::new(),
            skip_invalid_on_batch: false,
            backup_filename: None,
            backup_bytes: None,
            backup_pass_input,
            replace_existing: false,
            busy: false,
            closed: false,
            error: None,
        }
    }

    pub fn clear_sensitive(&mut self, cx: &mut Context<Self>) {
        self.closed = true;
        self.busy = false;
        self.secret_input.update(cx, |i, cx| i.clear(cx));
        self.uri_input.update(cx, |i, cx| i.clear(cx));
        self.backup_pass_input.update(cx, |i, cx| i.clear(cx));
        self.previews.clear();
        self.backup_bytes = None;
    }

    fn apply_parsed_previews(
        &mut self,
        items: Vec<ParsedAccountPreview>,
        skipped: Vec<SkippedImportItem>,
        cx: &mut Context<Self>,
    ) {
        if self.closed {
            return;
        }
        self.error = None;
        self.parse_skipped = skipped;
        self.submit_skipped.clear();
        if items.len() == 1 && self.parse_skipped.is_empty() {
            let p = &items[0];
            self.issuer_input
                .update(cx, |i, cx| i.set_text(p.issuer.clone(), cx));
            self.name_input
                .update(cx, |i, cx| i.set_text(p.name.clone(), cx));
            self.secret_input
                .update(cx, |i, cx| i.set_text(p.secret.clone(), cx));
            self.otp_type = p.otp_type;
            self.algorithm = p.algorithm;
            self.digits = p.digits;
            self.period_input
                .update(cx, |i, cx| i.set_text(p.period.to_string(), cx));
            self.counter_input
                .update(cx, |i, cx| i.set_text(p.counter.to_string(), cx));
            self.mode = AddMode::Manual;
        } else {
            self.previews = items;
            self.mode = AddMode::Batch;
        }
        cx.notify();
    }

    fn submit_manual(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.error = None;
        let name = self.name_input.read(cx).text().trim().to_string();
        if name.is_empty() {
            self.error = Some("请填写自定义账号名称".to_string());
            cx.notify();
            return;
        }
        let raw_secret = Zeroizing::new(self.secret_input.read(cx).text().to_string());
        if let Some(secret_err) = validate_base32_secret_input(&raw_secret) {
            self.error = Some(secret_err.to_string());
            cx.notify();
            return;
        }
        let clean_secret = normalize_secret_preview(&raw_secret);
        let period = if self.otp_type == OtpType::Totp {
            let p_str = self.period_input.read(cx).text().trim().to_string();
            match p_str.parse::<u32>() {
                Ok(p) if (5..=300).contains(&p) => p,
                _ => {
                    self.error = Some("周期必须为 5 ~ 300 之间的整数（秒）".to_string());
                    cx.notify();
                    return;
                }
            }
        } else {
            30
        };
        let counter = if self.otp_type == OtpType::Hotp {
            let c_str = self.counter_input.read(cx).text().trim().to_string();
            match c_str.parse::<u64>() {
                Ok(c) => c,
                Err(_) => {
                    self.error = Some("初始计数器必须为非负整数".to_string());
                    cx.notify();
                    return;
                }
            }
        } else {
            0
        };

        let input = AddAccountInput {
            issuer: self.issuer_input.read(cx).text().trim().to_string(),
            name,
            note: self.note_input.read(cx).text().trim().to_string(),
            secret: clean_secret,
            otp_type: self.otp_type,
            algorithm: self.algorithm,
            digits: self.digits,
            period,
            counter,
        };

        match self.controller.update(cx, |c, cx| c.add_account(input, cx)) {
            Ok(_) => {
                self.clear_sensitive(cx);
                cx.emit(AddModalClosed);
            }
            Err(err) => {
                self.error = Some(format_error_message(&err));
                cx.notify();
            }
        }
    }

    fn parse_uri(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let raw = Zeroizing::new(self.uri_input.read(cx).text().trim().to_string());
        if raw.is_empty() {
            self.error = Some("请粘贴 otpauth:// 或 otpauth-migration:// 链接".to_string());
            cx.notify();
            return;
        }
        let core_state = self.controller.read(cx).core_state();
        match core_state.parse_uri_detailed(&raw) {
            Ok(report) => {
                self.uri_input.update(cx, |i, cx| i.clear(cx));
                self.apply_parsed_previews(report.accounts, report.skipped_invalid, cx);
            }
            Err(err) => {
                self.error = Some(format_error_message(&err));
                cx.notify();
            }
        }
    }

    fn decode_qr_file(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let core_state = self.controller.read(cx).core_state();

        cx.spawn(async move |this, cx| {
            let picked = pick_qr_image_bytes().await;
            let outcome = match picked {
                Ok(Some(bytes)) => {
                    let bytes = Zeroizing::new(bytes);
                    Some(
                        cx.background_executor()
                            .spawn(async move { core_state.decode_qr_image_bytes(&bytes) })
                            .await
                            .map_err(|err| format_error_message(&err)),
                    )
                }
                Ok(None) => None,
                Err(err) => Some(Err(err.user_message())),
            };
            let _ = this.update(cx, |modal, cx| {
                if modal.closed {
                    return;
                }
                modal.busy = false;
                if let Some(res) = outcome {
                    match res {
                        Ok(items) => modal.apply_parsed_previews(items, Vec::new(), cx),
                        Err(msg) => modal.error = Some(msg),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn is_qr_mode(&self) -> bool {
        self.mode == AddMode::Qr
    }

    pub(crate) fn decode_clipboard_qr(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let task = recognize_clipboard(self.controller.read(cx).core_state(), cx);

        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |modal, cx| {
                if modal.closed {
                    return;
                }
                modal.busy = false;
                match res {
                    Ok(items) => modal.apply_parsed_previews(items, Vec::new(), cx),
                    Err(err) => modal.error = Some(format_error_message(&err)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm_batch_import(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.previews.is_empty() {
            return;
        }
        self.error = None;
        let inputs: Vec<AddAccountInput> = self
            .previews
            .iter()
            .map(|p| AddAccountInput {
                issuer: p.issuer.clone(),
                name: p.name.clone(),
                note: String::new(),
                secret: p.secret.clone(),
                otp_type: p.otp_type,
                algorithm: p.algorithm,
                digits: p.digits,
                period: p.period,
                counter: p.counter,
            })
            .collect();
        let skip = self.skip_invalid_on_batch;

        match self
            .controller
            .update(cx, |c, cx| c.add_accounts_batch_detailed(inputs, skip, cx))
        {
            Ok(report) => {
                if !report.imported.is_empty() && report.skipped_invalid.is_empty() {
                    let msg = if report.duplicate_count > 0 {
                        format!(
                            "已导入 {} 条账号（跳过 {} 条重复）",
                            report.imported.len(),
                            report.duplicate_count
                        )
                    } else {
                        format!("已批量导入 {} 条账号", report.imported.len())
                    };
                    self.controller.update(cx, |c, cx| c.notify_toast(msg, cx));
                    self.clear_sensitive(cx);
                    cx.emit(AddModalClosed);
                } else if !report.skipped_invalid.is_empty() {
                    self.submit_skipped = report.skipped_invalid;
                    if !report.imported.is_empty() {
                        let count = report.imported.len();
                        self.previews.clear();
                        self.controller.update(cx, |c, cx| {
                            c.notify_toast(
                                format!("已导入 {count} 条账号，部分无效条目已跳过"),
                                cx,
                            );
                        });
                    } else {
                        self.error = Some(format!(
                            "共跳过 {} 条无效账号，未导入任何新账号",
                            self.submit_skipped.len()
                        ));
                    }
                    cx.notify();
                } else {
                    self.controller.update(cx, |c, cx| {
                        c.notify_toast("所有账号均已存在，未重复导入".to_string(), cx);
                    });
                    self.clear_sensitive(cx);
                    cx.emit(AddModalClosed);
                }
            }
            Err(err) => {
                self.error = Some(format_error_message(&err));
                cx.notify();
            }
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
            let _ = this.update(cx, |modal, cx| {
                modal.busy = false;
                match picked {
                    Ok(Some((name, bytes))) => {
                        modal.backup_filename = Some(name);
                        modal.backup_bytes = Some(bytes);
                        modal.error = None;
                    }
                    Ok(None) => {}
                    Err(err) => {
                        modal.error = Some(err.user_message());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn submit_backup_import(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(bytes) = self.backup_bytes.clone() else {
            self.error = Some("请先选择 .liteauth 加密备份文件".to_string());
            cx.notify();
            return;
        };
        let passphrase = Zeroizing::new(self.backup_pass_input.read(cx).text().to_string());
        if passphrase.is_empty() {
            self.error = Some("请输入备份加密口令".to_string());
            cx.notify();
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();

        let core_state = self.controller.read(cx).core_state();
        let controller = self.controller.clone();
        let replace = self.replace_existing;
        let pass_input = self.backup_pass_input.clone();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { core_state.import_backup_bytes(&bytes, &passphrase, replace) })
                .await;

            // Update AppController unconditionally even if AddAccountModal closed during Argon2id
            let err_opt = match res {
                Ok(count) => {
                    controller.update(cx, |c, cx| {
                        c.sync_vault_state(cx);
                        c.notify_toast(format!("已从加密备份导入 {count} 条账号"), cx);
                    });
                    None
                }
                Err(err) => Some(err),
            };

            let _ = this.update(cx, |modal, cx| {
                modal.busy = false;
                pass_input.update(cx, |i, cx| i.clear(cx));
                if let Some(err) = err_opt {
                    modal.error = Some(format_error_message(&err));
                    cx.notify();
                } else {
                    modal.clear_sensitive(cx);
                    cx.emit(AddModalClosed);
                }
            });
        })
        .detach();
    }
}

impl Render for AddAccountModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.controller.read(cx).settings().theme;
        let palette = ThemePalette::resolve(theme, window.appearance());
        self.issuer_input.update(cx, |i, _| i.set_palette(palette));
        self.name_input.update(cx, |i, _| i.set_palette(palette));
        self.secret_input.update(cx, |i, _| i.set_palette(palette));
        self.note_input.update(cx, |i, _| i.set_palette(palette));
        self.period_input.update(cx, |i, _| i.set_palette(palette));
        self.counter_input.update(cx, |i, _| i.set_palette(palette));
        self.uri_input.update(cx, |i, _| i.set_palette(palette));
        self.backup_pass_input
            .update(cx, |i, _| i.set_palette(palette));

        let ent_tab = cx.entity();
        let tabs = md_choice_bar(
            "add-mode-tabs",
            &[
                (AddMode::Manual, "手动"),
                (AddMode::Uri, "链接"),
                (AddMode::Qr, "图片"),
                (AddMode::Batch, "批量"),
            ],
            self.mode,
            palette,
            move |mode, _, _, cx| {
                ent_tab.update(cx, |m, cx| {
                    m.mode = mode;
                    m.error = None;
                    cx.notify();
                });
            },
        );

        let content = match self.mode {
            AddMode::Manual => self.render_manual_tab(palette, cx).into_any_element(),
            AddMode::Uri => self.render_uri_tab(palette, cx).into_any_element(),
            AddMode::Qr => self.render_qr_tab(palette, cx).into_any_element(),
            AddMode::Batch => self.render_batch_tab(palette, cx).into_any_element(),
        };

        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(tabs)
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
            .child(content)
            .into_any_element();

        md_modal(
            "add-account-modal",
            "添加 2FA 账号",
            palette,
            cx.listener(|this, _, _, cx| {
                this.clear_sensitive(cx);
                cx.emit(AddModalClosed);
            }),
            body,
        )
    }
}

impl AddAccountModal {
    fn render_manual_tab(&self, palette: ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let ent_type = cx.entity();
        let ent_algo = cx.entity();
        let ent_digits = cx.entity();

        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(labeled_field(
                "自定义账号名 *",
                self.name_input.clone(),
                palette,
            ))
            .child(labeled_field(
                "发行方 / 服务名",
                self.issuer_input.clone(),
                palette,
            ))
            .child(labeled_field(
                "Base32 密钥 *",
                self.secret_input.clone(),
                palette,
            ))
            .child(labeled_field("备注", self.note_input.clone(), palette))
            .child(div().flex().justify_start().child(md_button(
                "add-toggle-advanced",
                if self.show_advanced {
                    "收起高级选项"
                } else {
                    "展开高级选项（类型 / 算法 / 位数）"
                },
                ButtonVariant::Text,
                false,
                palette,
                cx.listener(|this, _, _, cx| {
                    this.show_advanced = !this.show_advanced;
                    cx.notify();
                }),
            )))
            .when(self.show_advanced, |this| {
                this.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .p(px(10.0))
                        .rounded(px(10.0))
                        .bg(palette.surface)
                        .border_1()
                        .border_color(palette.divider)
                        .child(choice_label("类型", palette))
                        .child(md_choice_bar(
                            "add-otp-type",
                            &[
                                (OtpType::Totp, "TOTP（基于时间）"),
                                (OtpType::Hotp, "HOTP（基于计数）"),
                            ],
                            self.otp_type,
                            palette,
                            move |val, _, _, cx| {
                                ent_type.update(cx, |m, cx| {
                                    m.otp_type = val;
                                    cx.notify();
                                });
                            },
                        ))
                        .child(choice_label("算法", palette))
                        .child(md_choice_bar(
                            "add-otp-algo",
                            &[
                                (OtpAlgorithm::Sha1, "SHA1"),
                                (OtpAlgorithm::Sha256, "SHA256"),
                                (OtpAlgorithm::Sha512, "SHA512"),
                            ],
                            self.algorithm,
                            palette,
                            move |val, _, _, cx| {
                                ent_algo.update(cx, |m, cx| {
                                    m.algorithm = val;
                                    cx.notify();
                                });
                            },
                        ))
                        .child(choice_label("位数", palette))
                        .child(md_choice_bar(
                            "add-otp-digits",
                            &[(6u8, "6 位"), (8u8, "8 位")],
                            self.digits,
                            palette,
                            move |val, _, _, cx| {
                                ent_digits.update(cx, |m, cx| {
                                    m.digits = val;
                                    cx.notify();
                                });
                            },
                        ))
                        .child(if self.otp_type == OtpType::Totp {
                            labeled_field("周期（秒）", self.period_input.clone(), palette)
                                .into_any_element()
                        } else {
                            labeled_field("初始计数器", self.counter_input.clone(), palette)
                                .into_any_element()
                        }),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.0))
                    .pt(px(4.0))
                    .child(md_button(
                        "add-manual-cancel",
                        "取消",
                        ButtonVariant::Secondary,
                        self.busy,
                        palette,
                        cx.listener(|this, _, _, cx| {
                            this.clear_sensitive(cx);
                            cx.emit(AddModalClosed);
                        }),
                    ))
                    .child(md_button(
                        "add-manual-submit",
                        "添加账号",
                        ButtonVariant::Primary,
                        self.busy,
                        palette,
                        cx.listener(|this, _, _, cx| this.submit_manual(cx)),
                    )),
            )
    }

    fn render_uri_tab(&self, palette: ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(palette.text_secondary)
                    .child("支持标准 otpauth:// 链接以及 Google Authenticator 导出的 otpauth-migration:// 批量迁移链接。"),
            )
            .child(self.uri_input.clone())
            .child(
                div().flex().justify_end().child(md_button(
                    "add-parse-uri-btn",
                    "解析链接",
                    ButtonVariant::Primary,
                    self.busy,
                    palette,
                    cx.listener(|this, _, _, cx| this.parse_uri(cx)),
                )),
            )
    }

    fn render_qr_tab(&self, palette: ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(palette.text_secondary)
                    .child(
                        "支持 PNG、JPEG、BMP、WebP 图片，也可从剪贴板识别二维码或 otpauth 链接。",
                    ),
            )
            .child(md_button(
                "add-qr-pick-file",
                if self.busy {
                    "正在识别..."
                } else {
                    "选择本地二维码图片"
                },
                ButtonVariant::Primary,
                self.busy,
                palette,
                cx.listener(|this, _, _, cx| this.decode_qr_file(cx)),
            ))
            .child(md_button(
                "add-qr-clipboard",
                "识别剪贴板二维码或链接 (Ctrl+V)",
                ButtonVariant::Secondary,
                self.busy,
                palette,
                cx.listener(|this, _, _, cx| this.decode_clipboard_qr(cx)),
            ))
    }

    fn render_batch_tab(&self, palette: ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let skipped_all: Vec<&SkippedImportItem> = self
            .parse_skipped
            .iter()
            .chain(self.submit_skipped.iter())
            .collect();

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            // Parsed migration previews
            .when(!self.previews.is_empty(), |this| {
                let mut list = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .p(px(8.0))
                    .rounded(px(8.0))
                    .bg(palette.surface)
                    .border_1()
                    .border_color(palette.divider);
                for (i, item) in self.previews.iter().take(20).enumerate() {
                    let title = format_account_title(&item.issuer, &item.name);
                    list = list.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(palette.text_primary)
                            .truncate()
                            .child(format!("{}. {}", i + 1, title)),
                    );
                }
                if self.previews.len() > 20 {
                    list = list.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(palette.text_secondary)
                            .child(format!("... 共 {} 条账号", self.previews.len())),
                    );
                }

                this.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child(format!("待导入账号（{} 条）", self.previews.len())),
                        )
                        .child(list)
                        .child(md_checkbox_row(
                            "batch-skip-invalid",
                            "跳过无效条目并导入其余有效账号",
                            self.skip_invalid_on_batch,
                            self.busy,
                            palette,
                            cx.listener(|this, _, _, cx| {
                                this.skip_invalid_on_batch = !this.skip_invalid_on_batch;
                                cx.notify();
                            }),
                        ))
                        .child(md_button(
                            "batch-confirm-import",
                            format!("确认导入 {} 条账号", self.previews.len()),
                            ButtonVariant::Primary,
                            self.busy,
                            palette,
                            cx.listener(|this, _, _, cx| this.confirm_batch_import(cx)),
                        )),
                )
            })
            // 1-based skipped invalid items report
            .when(!skipped_all.is_empty(), |this| {
                let mut report = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(palette.warning_bg);
                report = report.child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(palette.warning)
                        .child(format!("已跳过 {} 条无效条目：", skipped_all.len())),
                );
                for item in skipped_all.iter().take(10) {
                    let title = format_account_title(&item.issuer, &item.name);
                    report =
                        report.child(div().text_size(px(11.0)).text_color(palette.warning).child(
                            format!("第 {} 条（{}）：{}", item.index, title, item.reason),
                        ));
                }
                this.child(report)
            })
            // Encrypted `.liteauth` backup import section
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .bg(palette.surface)
                    .border_1()
                    .border_color(palette.divider)
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child("导入 .liteauth 加密备份"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(md_button(
                                "batch-pick-backup",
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
                    .child(self.backup_pass_input.clone())
                    .child(md_checkbox_row(
                        "batch-replace-existing",
                        "覆盖现有全部账号（不勾选则合并去重）",
                        self.replace_existing,
                        self.busy,
                        palette,
                        cx.listener(|this, _, _, cx| {
                            this.replace_existing = !this.replace_existing;
                            cx.notify();
                        }),
                    ))
                    .child(md_button(
                        "batch-import-backup-btn",
                        if self.busy {
                            "正在解密导入..."
                        } else {
                            "解密并导入备份"
                        },
                        ButtonVariant::Primary,
                        self.busy || self.backup_bytes.is_none(),
                        palette,
                        cx.listener(|this, _, _, cx| this.submit_backup_import(cx)),
                    )),
            )
    }
}

fn choice_label(label: &'static str, palette: ThemePalette) -> impl IntoElement {
    div()
        .text_size(px(12.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(palette.text_secondary)
        .child(label)
}

fn labeled_field(
    label: &'static str,
    input: Entity<TextInput>,
    palette: ThemePalette,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(choice_label(label, palette))
        .child(input)
}
