use gpui::{div, prelude::*, px, Context, Entity, EventEmitter, Window};
use liteauth_core::format::format_error_message;
use liteauth_core::vault::model::{AuthMode, ThemeMode, VaultSettings};
use zeroize::Zeroizing;

use crate::app_controller::AppController;
use crate::desktop::file_dialog::save_backup_file_bytes;
use crate::theme::ThemePalette;
use crate::ui::primitives::button::{md_button, ButtonVariant};
use crate::ui::primitives::checkbox::md_checkbox_row;
use crate::ui::primitives::modal::md_modal_with_banner;
use crate::ui::primitives::select::md_choice_bar;
use crate::ui::primitives::text_input::{TextInput, TextInputOptions};

pub struct SettingsModalClosed;

/// Settings, Master Password management, and AES-256-GCM `.liteauth` encrypted backup export modal.
pub struct SettingsModal {
    controller: Entity<AppController>,
    draft: VaultSettings,
    hotkey_input: Entity<TextInput>,
    current_pw_input: Entity<TextInput>,
    new_pw_input: Entity<TextInput>,
    confirm_pw_input: Entity<TextInput>,
    backup_pass_input: Entity<TextInput>,
    backup_confirm_input: Entity<TextInput>,
    busy: bool,
    error: Option<String>,
}

impl EventEmitter<SettingsModalClosed> for SettingsModal {}

impl SettingsModal {
    pub fn new(
        controller: Entity<AppController>,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> Self {
        let draft = controller.read(cx).settings().clone();
        let initial_hotkey = draft.global_hotkey.clone();

        let hotkey_input = cx.new(|cx| {
            let mut ti = TextInput::new(
                TextInputOptions {
                    placeholder: "Ctrl+Shift+A".into(),
                    monospace: true,
                    ..Default::default()
                },
                palette,
                cx,
            );
            ti.set_text(initial_hotkey, cx);
            ti
        });
        let current_pw_input = cx.new(|cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "当前主密码".into(),
                    masked: true,
                    sensitive: true,
                    ..Default::default()
                },
                palette,
                cx,
            )
        });
        let new_pw_input = cx.new(|cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "新主密码（至少 6 位）".into(),
                    masked: true,
                    sensitive: true,
                    ..Default::default()
                },
                palette,
                cx,
            )
        });
        let confirm_pw_input = cx.new(|cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "再次确认新主密码".into(),
                    masked: true,
                    sensitive: true,
                    ..Default::default()
                },
                palette,
                cx,
            )
        });
        let backup_pass_input = cx.new(|cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "备份加密口令（至少 6 位）".into(),
                    masked: true,
                    sensitive: true,
                    ..Default::default()
                },
                palette,
                cx,
            )
        });
        let backup_confirm_input = cx.new(|cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "再次确认备份口令".into(),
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
            draft,
            hotkey_input,
            current_pw_input,
            new_pw_input,
            confirm_pw_input,
            backup_pass_input,
            backup_confirm_input,
            busy: false,
            error: None,
        }
    }

    pub fn clear_sensitive(&mut self, cx: &mut Context<Self>) {
        self.current_pw_input.update(cx, |i, cx| i.clear(cx));
        self.new_pw_input.update(cx, |i, cx| i.clear(cx));
        self.confirm_pw_input.update(cx, |i, cx| i.clear(cx));
        self.backup_pass_input.update(cx, |i, cx| i.clear(cx));
        self.backup_confirm_input.update(cx, |i, cx| i.clear(cx));
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.error = None;
        let portable = self.controller.read(cx).status().portable_mode;
        let mut next = self.draft.clone();
        next.global_hotkey = self.hotkey_input.read(cx).text().trim().to_string();
        if portable {
            next.autostart = false;
        }

        match self
            .controller
            .update(cx, |c, cx| c.update_settings(next, cx))
        {
            Ok(_) => {
                self.controller
                    .update(cx, |c, cx| c.notify_toast("设置已保存".to_string(), cx));
                self.clear_sensitive(cx);
                cx.emit(SettingsModalClosed);
            }
            Err(err) => {
                self.error = Some(format_error_message(&err));
                cx.notify();
            }
        }
    }

    fn update_master_password(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.error = None;
        let auth_mode = self.controller.read(cx).status().auth_mode;
        let new_pw = Zeroizing::new(self.new_pw_input.read(cx).text().to_string());
        let confirm_pw = Zeroizing::new(self.confirm_pw_input.read(cx).text().to_string());
        if new_pw.chars().count() < 6 {
            self.error = Some("主密码长度至少为 6 位".to_string());
            cx.notify();
            return;
        }
        if *new_pw != *confirm_pw {
            self.error = Some("两次输入的新主密码不一致".to_string());
            cx.notify();
            return;
        }
        let current_pw = if auth_mode == AuthMode::MasterPassword {
            Some(Zeroizing::new(
                self.current_pw_input.read(cx).text().to_string(),
            ))
        } else {
            None
        };

        self.busy = true;
        cx.notify();

        let core_state = self.controller.read(cx).core_state();
        let controller = self.controller.clone();
        let was_mp = auth_mode == AuthMode::MasterPassword;

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    core_state
                        .set_master_password(current_pw.map(|z| (*z).clone()), (*new_pw).clone())
                })
                .await;

            // Update AppController unconditionally even if SettingsModal was closed while Argon2id ran
            let err_opt = match res {
                Ok(status) => {
                    controller.update(cx, |c, cx| {
                        c.apply_unlocked_status(status, cx);
                        c.notify_toast(
                            if was_mp {
                                "主密码已更新".to_string()
                            } else {
                                "已启用主密码保护".to_string()
                            },
                            cx,
                        );
                    });
                    None
                }
                Err(err) => Some(err),
            };

            let _ = this.update(cx, |modal, cx| {
                modal.busy = false;
                modal.current_pw_input.update(cx, |i, cx| i.clear(cx));
                modal.new_pw_input.update(cx, |i, cx| i.clear(cx));
                modal.confirm_pw_input.update(cx, |i, cx| i.clear(cx));
                if let Some(err) = err_opt {
                    modal.error = Some(format_error_message(&err));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn remove_master_password(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.error = None;
        let current_pw = Zeroizing::new(self.current_pw_input.read(cx).text().to_string());
        if current_pw.is_empty() {
            self.error = Some("请输入当前主密码以关闭主密码模式".to_string());
            cx.notify();
            return;
        }

        self.busy = true;
        cx.notify();

        let core_state = self.controller.read(cx).core_state();
        let controller = self.controller.clone();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { core_state.remove_master_password((*current_pw).clone()) })
                .await;

            let err_opt = match res {
                Ok(status) => {
                    controller.update(cx, |c, cx| {
                        c.apply_unlocked_status(status, cx);
                        c.notify_toast("已切回本机设备密钥免密保护".to_string(), cx);
                    });
                    None
                }
                Err(err) => Some(err),
            };

            let _ = this.update(cx, |modal, cx| {
                modal.busy = false;
                modal.current_pw_input.update(cx, |i, cx| i.clear(cx));
                if let Some(err) = err_opt {
                    modal.error = Some(format_error_message(&err));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn export_backup(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.error = None;
        let pass = Zeroizing::new(self.backup_pass_input.read(cx).text().to_string());
        let confirm = Zeroizing::new(self.backup_confirm_input.read(cx).text().to_string());
        if pass.chars().count() < 6 {
            self.error = Some("备份口令长度至少为 6 位".to_string());
            cx.notify();
            return;
        }
        if *pass != *confirm {
            self.error = Some("两次输入的备份口令不一致".to_string());
            cx.notify();
            return;
        }

        self.busy = true;
        cx.notify();

        let core_state = self.controller.read(cx).core_state();
        cx.spawn(async move |this, cx| {
            let enc = cx
                .background_executor()
                .spawn(async move { core_state.export_backup_bytes(&pass) })
                .await;

            let outcome = match enc {
                Ok(bytes) => {
                    let secs = liteauth_core::vault::service::current_unix_ms() / 1_000;
                    let filename = format!("liteauth-backup-{secs}.liteauth");
                    match save_backup_file_bytes(&filename, bytes).await {
                        Ok(Some(_)) => Ok(true),
                        Ok(None) => Ok(false),
                        Err(err) => Err(err.user_message()),
                    }
                }
                Err(err) => Err(format_error_message(&err)),
            };

            let _ = this.update(cx, |modal, cx| modal.finish_export(outcome, cx));
        })
        .detach();
    }

    fn finish_export(&mut self, outcome: Result<bool, String>, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = None;
        match outcome {
            Ok(true) => {
                self.backup_pass_input.update(cx, |i, cx| i.clear(cx));
                self.backup_confirm_input.update(cx, |i, cx| i.clear(cx));
                self.controller.update(cx, |c, cx| {
                    c.notify_toast("已导出加密备份文件".to_string(), cx);
                });
            }
            Ok(false) => {}
            Err(msg) => self.error = Some(msg),
        }
        cx.notify();
    }
}

impl Render for SettingsModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.controller.read(cx).status().clone();
        let palette = ThemePalette::resolve(status.settings.theme, window.appearance());
        self.hotkey_input.update(cx, |i, _| i.set_palette(palette));
        self.current_pw_input
            .update(cx, |i, _| i.set_palette(palette));
        self.new_pw_input.update(cx, |i, _| i.set_palette(palette));
        self.confirm_pw_input
            .update(cx, |i, _| i.set_palette(palette));
        self.backup_pass_input
            .update(cx, |i, _| i.set_palette(palette));
        self.backup_confirm_input
            .update(cx, |i, _| i.set_palette(palette));

        let portable = status.portable_mode;
        let auth_mode = status.auth_mode;
        let ent_theme = cx.entity();
        let ent_clip = cx.entity();
        let ent_autolock = cx.entity();
        let utc_secs = self.controller.read(cx).now_ms() / 1_000;

        let banner = self.error.clone().map(|err| {
            div()
                .debug_selector(|| "settings-error".into())
                .flex_shrink_0()
                .mx(px(16.0))
                .mt(px(12.0))
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(palette.warning_bg)
                .text_size(px(12.0))
                .text_color(palette.warning)
                .child(err)
                .into_any_element()
        });

        let body = div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .when(portable, |this| {
                let mut msg = "便携模式（Portable）已启用：数据保存在程序同级 data/ 目录，不写入宿主机开机自启。".to_string();
                if auth_mode == AuthMode::Dpapi {
                    msg.push_str(" 如需跨电脑携带，请先启用下方主密码保护。");
                }
                this.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .bg(palette.primary_container)
                        .text_size(px(12.0))
                        .text_color(palette.on_primary_container)
                        .child(msg),
                )
            })
            // Section 1: Appearance & Tray
            .child(
                section_card("外观、托盘与快捷浮窗", palette)
                    .child(small_label("主题模式", palette))
                    .child(md_choice_bar(
                        "settings-theme",
                        &[
                            (ThemeMode::System, "跟随系统"),
                            (ThemeMode::Light, "浅色"),
                            (ThemeMode::Dark, "深色"),
                        ],
                        self.draft.theme,
                        palette,
                        move |mode, _, _, cx| {
                            ent_theme.update(cx, |s, cx| {
                                s.draft.theme = mode;
                                cx.notify();
                            });
                        },
                    ))
                    .child(md_checkbox_row(
                        "set-close-tray",
                        "关闭窗口时最小化至系统托盘",
                        self.draft.close_to_tray,
                        self.busy,
                        palette,
                        cx.listener(|this, _, _, cx| {
                            this.draft.close_to_tray = !this.draft.close_to_tray;
                            cx.notify();
                        }),
                    ))
                    .child(md_checkbox_row(
                        "set-popup-recent",
                        "浮窗优先显示最近使用账号",
                        self.draft.popup_sort_recent,
                        self.busy,
                        palette,
                        cx.listener(|this, _, _, cx| {
                            this.draft.popup_sort_recent = !this.draft.popup_sort_recent;
                            cx.notify();
                        }),
                    ))
                    .child(md_checkbox_row(
                        "set-swap-clicks",
                        "互换托盘左右键（左键弹出快捷浮窗）",
                        self.draft.tray_swap_clicks,
                        self.busy,
                        palette,
                        cx.listener(|this, _, _, cx| {
                            this.draft.tray_swap_clicks = !this.draft.tray_swap_clicks;
                            cx.notify();
                        }),
                    ))
                    .child(md_checkbox_row(
                        "set-autostart",
                        if portable {
                            "开机静默启动至托盘（便携模式不可用）"
                        } else {
                            "开机自动静默启动至托盘"
                        },
                        !portable && self.draft.autostart,
                        self.busy || portable,
                        palette,
                        cx.listener(|this, _, _, cx| {
                            this.draft.autostart = !this.draft.autostart;
                            cx.notify();
                        }),
                    ))
                    .child(small_label("全局唤起快捷键", palette))
                    .child(self.hotkey_input.clone()),
            )
            // Section 2: Privacy & Security
            .child(
                section_card("隐私与安全", palette)
                    .child(md_checkbox_row(
                        "set-privacy-mask",
                        "隐私遮罩模式（默认隐藏为 ••• •••）",
                        self.draft.privacy_mask,
                        self.busy,
                        palette,
                        cx.listener(|this, _, _, cx| {
                            this.draft.privacy_mask = !this.draft.privacy_mask;
                            cx.notify();
                        }),
                    ))
                    .child(md_checkbox_row(
                        "set-anti-capture",
                        "防录屏 / 防截屏保护（Windows）",
                        self.draft.anti_screen_capture,
                        self.busy,
                        palette,
                        cx.listener(|this, _, _, cx| {
                            this.draft.anti_screen_capture = !this.draft.anti_screen_capture;
                            cx.notify();
                        }),
                    ))
                    .child(md_checkbox_row(
                        "set-lock-win",
                        "Windows 锁屏时自动锁定",
                        self.draft.lock_on_windows_lock,
                        self.busy,
                        palette,
                        cx.listener(|this, _, _, cx| {
                            this.draft.lock_on_windows_lock = !this.draft.lock_on_windows_lock;
                            cx.notify();
                        }),
                    ))
                    .child(small_label("复制后自动清空剪贴板", palette))
                    .child(md_choice_bar(
                        "settings-clip-clear",
                        &[(0u32, "关闭"), (15, "15秒"), (30, "30秒"), (60, "60秒")],
                        self.draft.clipboard_clear_seconds,
                        palette,
                        move |secs, _, _, cx| {
                            ent_clip.update(cx, |s, cx| {
                                s.draft.clipboard_clear_seconds = secs;
                                cx.notify();
                            });
                        },
                    ))
                    .child(small_label("空闲自动锁定（主密码模式生效）", palette))
                    .child(md_choice_bar(
                        "settings-autolock",
                        &[(0u32, "关闭"), (5, "5分钟"), (15, "15分钟"), (30, "30分钟")],
                        self.draft.auto_lock_minutes,
                        palette,
                        move |mins, _, _, cx| {
                            ent_autolock.update(cx, |s, cx| {
                                s.draft.auto_lock_minutes = mins;
                                cx.notify();
                            });
                        },
                    ))
                    .child(
                        div().flex().justify_end().pt(px(4.0)).child(md_button(
                            "settings-save-btn",
                            "保存偏好设置",
                            ButtonVariant::Primary,
                            self.busy,
                            palette,
                            cx.listener(|this, _, _, cx| this.save_settings(cx)),
                        )),
                    ),
            )
            // Section 3: Master Password
            .child(
                section_card(
                    if auth_mode == AuthMode::MasterPassword {
                        "主密码保护（已启用 Argon2id）"
                    } else {
                        "主密码保护（当前为本机免密加密）"
                    },
                    palette,
                )
                .when(auth_mode == AuthMode::MasterPassword, |s| {
                    s.child(self.current_pw_input.clone())
                })
                .child(self.new_pw_input.clone())
                .child(self.confirm_pw_input.clone())
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(md_button(
                            "settings-set-mp-btn",
                            if auth_mode == AuthMode::MasterPassword {
                                "修改主密码"
                            } else {
                                "启用主密码"
                            },
                            ButtonVariant::Primary,
                            self.busy,
                            palette,
                            cx.listener(|this, _, _, cx| this.update_master_password(cx)),
                        ))
                        .when(auth_mode == AuthMode::MasterPassword, |row| {
                            row.child(md_button(
                                "settings-remove-mp-btn",
                                "关闭主密码",
                                ButtonVariant::Danger,
                                self.busy,
                                palette,
                                cx.listener(|this, _, _, cx| this.remove_master_password(cx)),
                            ))
                        }),
                ),
            )
            // Section 4: Encrypted Backup Export
            .child(
                section_card("导出加密备份（.liteauth）", palette)
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(palette.text_secondary)
                            .child("使用 AES-256-GCM 与 Argon2id 导出全部账号（含命名、备注与排序），可跨设备安全恢复。"),
                    )
                    .child(self.backup_pass_input.clone())
                    .child(self.backup_confirm_input.clone())
                    .child(md_button(
                        "settings-export-backup-btn",
                        if self.busy {
                            "正在加密导出..."
                        } else {
                            "导出 .liteauth 加密备份"
                        },
                        ButtonVariant::Secondary,
                        self.busy,
                        palette,
                        cx.listener(|this, _, _, cx| this.export_backup(cx)),
                    )),
            )
            // System Clock Sync notice
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(palette.surface)
                    .border_1()
                    .border_color(palette.divider)
                    .text_size(px(11.0))
                    .text_color(palette.text_secondary)
                    .child(format!(
                        "TOTP 验证码依赖系统时钟（当前 Unix 秒：{utc_secs}）。若验证码与网站不匹配，请检查系统时间自动同步。"
                    )),
            )
            .into_any_element();

        md_modal_with_banner(
            "settings-modal",
            "设置与备份",
            palette,
            cx.listener(|this, _, _, cx| {
                this.clear_sensitive(cx);
                cx.emit(SettingsModalClosed);
            }),
            banner,
            body,
        )
    }
}

fn section_card(title: &'static str, palette: ThemePalette) -> gpui::Div {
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
                .child(title),
        )
}

fn small_label(label: &'static str, palette: ThemePalette) -> impl IntoElement {
    div()
        .text_size(px(12.0))
        .text_color(palette.text_secondary)
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size, Modifiers, ScrollDelta, ScrollEvent, TestAppContext};
    use liteauth_core::state::AppState;
    use liteauth_core::system::clipboard::InMemoryClipboardBackend;
    use liteauth_core::vault::crypto::{default_key_protector, KdfParams};
    use liteauth_core::vault::storage::VaultStorage;
    use std::sync::Arc;

    #[gpui::test]
    fn export_errors_stay_visible_and_only_success_clears_passphrases(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new_with_deps(
            VaultStorage::new(dir.path().join("vault.dat")),
            default_key_protector(),
            KdfParams::default(),
            Arc::new(InMemoryClipboardBackend::default()),
        )
        .unwrap();
        let controller = cx.new(|cx| AppController::new(Arc::new(state), cx));
        let (modal, cx) =
            cx.add_window_view(|_, cx| SettingsModal::new(controller, ThemePalette::light(), cx));

        for (width, height) in [(380.0, 640.0), (340.0, 480.0)] {
            cx.simulate_resize(size(px(width), px(height)));
            cx.run_until_parked();
            let viewport = cx.debug_bounds("modal-body-scroll").unwrap();
            cx.simulate_event(ScrollEvent {
                position: viewport.center(),
                delta: ScrollDelta::Pixels(point(px(0.0), px(-4000.0))),
                ..Default::default()
            });
            cx.run_until_parked();
            let button = cx.debug_bounds("settings-export-backup-btn").unwrap();
            assert!(button.top() >= viewport.top() && button.bottom() <= viewport.bottom());
            cx.simulate_click(button.center(), Modifiers::none());
            cx.run_until_parked();
            let banner = cx.debug_bounds("settings-error").unwrap();
            let header = cx.debug_bounds("modal-header").unwrap();
            let body = cx.debug_bounds("modal-body-scroll").unwrap();
            assert!(header.bottom() <= banner.top());
            assert!(banner.bottom() <= body.top());

            cx.update(|_, app| {
                modal.update(app, |m, cx| {
                    assert_eq!(m.error.as_deref(), Some("备份口令长度至少为 6 位"));
                    for input in [&m.backup_pass_input, &m.backup_confirm_input] {
                        input.update(cx, |i, cx| i.set_text("test-passphrase", cx));
                    }
                    m.busy = true;
                    m.finish_export(
                        Err("保存备份文件失败：No such file or directory (os error 2)".into()),
                        cx,
                    );
                    assert!(!m.busy);
                    assert!(m.error.is_some());
                    for input in [&m.backup_pass_input, &m.backup_confirm_input] {
                        assert!(input.read(cx).text() == "test-passphrase");
                    }
                });
            });
            cx.run_until_parked();
            let banner = cx.debug_bounds("settings-error").unwrap();
            let header = cx.debug_bounds("modal-header").unwrap();
            let body = cx.debug_bounds("modal-body-scroll").unwrap();
            assert!(header.bottom() <= banner.top());
            assert!(banner.bottom() <= body.top());
            assert!(banner.bottom() <= px(height));

            cx.update(|_, app| {
                modal.update(app, |m, cx| {
                    m.finish_export(Ok(false), cx);
                    assert!(m.error.is_none());
                    for input in [&m.backup_pass_input, &m.backup_confirm_input] {
                        assert!(input.read(cx).text() == "test-passphrase");
                    }
                    m.finish_export(Ok(true), cx);
                    assert!(m.backup_pass_input.read(cx).is_empty());
                    assert!(m.backup_confirm_input.read(cx).is_empty());
                });
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("settings-error").is_none());
        }
    }
}
