use std::collections::HashSet;
use std::ops::Range;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, uniform_list, App, Context, ElementId, Entity, FocusHandle, Focusable,
    ScrollStrategy, SharedString, Subscription, Task, UniformListScrollHandle, Window,
};
use liteauth_core::format::{
    format_account_title, format_error_message, format_otp_code, sort_accounts_for_popup,
};
use liteauth_core::otp::OtpType;
use liteauth_core::vault::model::{AccountOtpView, AuthMode};
use zeroize::Zeroizing;

use crate::actions::{
    ActivateSelected, DismissOrHide, SelectNext, SelectPrev, SwitchQuickPopupBase64,
};
use crate::app_controller::{AppController, AppEvent, MainWindowAction};
use crate::theme::ThemePalette;
use crate::ui::primitives::button::{md_button, md_icon_button, ButtonVariant};
use crate::ui::primitives::countdown_timer::countdown_timer;
use crate::ui::primitives::icon::render_icon;
use crate::ui::primitives::text_input::{TextInput, TextInputEvent, TextInputOptions};
use crate::ui::views::base64_view::Base64DecoderView;

const HOTP_COOLDOWN_MS: u64 = 1_000;
const COPY_AUTO_HIDE_MS: u64 = 320;

/// Borderless 344×410 tray quick-search popup window.
/// - Instant search across issuer, account name, and note
/// - Click or `↑`/`↓` + `Enter` copies unspaced OTP and auto-hides after 320 ms
/// - In-place HOTP refresh with 1-second cooldown (keeps popup open)
/// - Inline master-password unlock when locked (wipes password on blur/hide)
pub struct QuickPopupWindow {
    controller: Entity<AppController>,
    focus_handle: FocusHandle,
    search_input: Entity<TextInput>,
    unlock_input: Entity<TextInput>,
    base64_view: Entity<Base64DecoderView>,
    showing_base64: bool,
    selected_index: usize,
    copied_id: Option<String>,
    hotp_cooling_ids: HashSet<String>,
    unlocking: bool,
    unlock_error: Option<String>,
    scroll_handle: UniformListScrollHandle,
    hide_task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl Focusable for QuickPopupWindow {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl QuickPopupWindow {
    pub fn new(
        controller: Entity<AppController>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let theme = controller.read(cx).settings().theme;
        let palette = ThemePalette::resolve(theme, window.appearance());
        let focus_handle = cx.focus_handle();

        let search_input = cx.new(|cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "搜索 2FA 账号，Enter 复制...".into(),
                    ..Default::default()
                },
                palette,
                cx,
            )
        });
        let unlock_input = cx.new(|cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "输入主密码解锁...".into(),
                    masked: true,
                    sensitive: true,
                    ..Default::default()
                },
                palette,
                cx,
            )
        });
        let base64_view =
            cx.new(|cx| Base64DecoderView::new_compact(controller.clone(), palette, window, cx));

        let unlocked = controller.read(cx).status().unlocked;
        if unlocked {
            let fh = search_input.focus_handle(cx);
            fh.focus(window, cx);
        } else {
            let fh = unlock_input.focus_handle(cx);
            fh.focus(window, cx);
        }

        let mut subs = Vec::new();
        subs.push(cx.observe(&controller, |_, _, cx| cx.notify()));
        subs.push(cx.subscribe_in(
            &controller,
            window,
            |this, _, event: &AppEvent, window, cx| match event {
                AppEvent::VaultLocked => {
                    this.reset_sensitive_state(cx);
                    this.base64_view
                        .update(cx, |view, cx| view.sync_from_controller_session(cx));
                    let fh = this.unlock_input.focus_handle(cx);
                    fh.focus(window, cx);
                    cx.notify();
                }
                AppEvent::VaultUnlocked => {
                    this.unlock_input.update(cx, |i, cx| i.clear(cx));
                    this.unlock_error = None;
                    let fh = this.search_input.focus_handle(cx);
                    fh.focus(window, cx);
                    cx.notify();
                }
                _ => {}
            },
        ));
        subs.push(cx.subscribe_in(
            &search_input,
            window,
            |this, _, ev: &TextInputEvent, window, cx| match ev {
                TextInputEvent::Change => {
                    this.selected_index = 0;
                    cx.notify();
                }
                TextInputEvent::Submit => {
                    this.on_activate_selected(&ActivateSelected, window, cx);
                }
                TextInputEvent::MaxLengthExceeded { .. } => {}
            },
        ));
        subs.push(cx.subscribe_in(
            &unlock_input,
            window,
            |this, _, ev: &TextInputEvent, _window, cx| match ev {
                TextInputEvent::Change => {
                    if this.unlock_error.is_some() {
                        this.unlock_error = None;
                        cx.notify();
                    }
                }
                TextInputEvent::Submit => {
                    this.submit_inline_unlock(cx);
                }
                TextInputEvent::MaxLengthExceeded { .. } => {}
            },
        ));
        subs.push(cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.controller
                    .read(cx)
                    .core_state()
                    .mark_popup_blur_hidden();
                this.reset_sensitive_state(cx);
                this.controller
                    .update(cx, |c, cx| c.request_hide_quick_popup(cx));
            }
        }));

        Self {
            controller,
            focus_handle,
            search_input,
            unlock_input,
            base64_view,
            showing_base64: false,
            selected_index: 0,
            copied_id: None,
            hotp_cooling_ids: HashSet::new(),
            unlocking: false,
            unlock_error: None,
            scroll_handle: UniformListScrollHandle::new(),
            hide_task: None,
            _subs: subs,
        }
    }

    pub fn reset_sensitive_state(&mut self, cx: &mut Context<Self>) {
        self.hide_task = None;
        self.copied_id = None;
        self.selected_index = 0;
        self.unlock_error = None;
        self.unlocking = false;
        self.showing_base64 = false;
        self.search_input.update(cx, |i, cx| i.clear(cx));
        self.unlock_input.update(cx, |i, cx| i.clear(cx));
    }

    pub fn visible_accounts(&self, cx: &App) -> Vec<AccountOtpView> {
        let controller = self.controller.read(cx);
        let sort_recent = controller.settings().popup_sort_recent;
        let sorted = sort_accounts_for_popup(controller.accounts(), sort_recent);
        let query = self.search_input.read(cx).text().trim().to_lowercase();
        if query.is_empty() {
            return sorted;
        }
        sorted
            .into_iter()
            .filter(|acc| {
                let hay = format!("{} {} {}", acc.issuer, acc.name, acc.note).to_lowercase();
                hay.contains(&query)
            })
            .collect()
    }

    fn copy_and_auto_hide(&mut self, id: String, cx: &mut Context<Self>) {
        let res = self
            .controller
            .update(cx, |c, cx| c.copy_account_otp(&id, false, cx));
        if res.is_ok() {
            self.copied_id = Some(id);
            cx.notify();
            let controller = self.controller.clone();
            self.hide_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(COPY_AUTO_HIDE_MS))
                    .await;
                let _ = this.update(cx, |popup, cx| {
                    popup.copied_id = None;
                    popup.hide_task = None;
                    controller.update(cx, |c, cx| c.request_hide_quick_popup(cx));
                    cx.notify();
                });
            }));
        }
    }

    fn refresh_hotp_in_place(&mut self, id: String, cx: &mut Context<Self>) {
        if self.hotp_cooling_ids.contains(&id) {
            return;
        }
        let ok = self
            .controller
            .update(cx, |c, cx| c.increment_hotp(&id, cx))
            .is_ok();
        if ok {
            self.hotp_cooling_ids.insert(id.clone());
            cx.notify();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(HOTP_COOLDOWN_MS))
                    .await;
                let _ = this.update(cx, |popup, cx| {
                    popup.hotp_cooling_ids.remove(&id);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn submit_inline_unlock(&mut self, cx: &mut Context<Self>) {
        if self.unlocking {
            return;
        }
        let pw = Zeroizing::new(self.unlock_input.read(cx).text().to_string());
        if pw.is_empty() {
            self.unlock_error = Some("请输入主密码".to_string());
            cx.notify();
            return;
        }
        self.unlocking = true;
        self.unlock_error = None;
        cx.notify();

        let core_state = self.controller.read(cx).core_state();
        let controller = self.controller.clone();
        let unlock_input = self.unlock_input.clone();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { core_state.unlock_vault(Some((*pw).clone())) })
                .await;

            // Update AppController unconditionally even if QuickPopup lost focus during Argon2id
            let err_opt = match res {
                Ok(status) => {
                    controller.update(cx, |c, cx| c.apply_unlocked_status(status, cx));
                    None
                }
                Err(err) => Some(err),
            };

            let _ = this.update(cx, |popup, cx| {
                popup.unlocking = false;
                unlock_input.update(cx, |i, cx| i.clear(cx));
                if let Some(err) = err_opt {
                    popup.unlock_error = Some(format_error_message(&err));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn on_select_next(&mut self, _: &SelectNext, _window: &mut Window, cx: &mut Context<Self>) {
        if self.showing_base64 {
            return;
        }
        let len = self.visible_accounts(cx).len();
        if len == 0 {
            return;
        }
        self.selected_index = (self.selected_index + 1).min(len - 1);
        self.scroll_handle
            .scroll_to_item(self.selected_index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_select_prev(&mut self, _: &SelectPrev, _window: &mut Window, cx: &mut Context<Self>) {
        if self.showing_base64 {
            return;
        }
        let len = self.visible_accounts(cx).len();
        if len == 0 {
            return;
        }
        self.selected_index = self.selected_index.saturating_sub(1);
        self.scroll_handle
            .scroll_to_item(self.selected_index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_switch_base64(
        &mut self,
        _: &SwitchQuickPopupBase64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.controller.read(cx).status().unlocked {
            return;
        }
        self.hide_task = None;
        self.copied_id = None;
        self.showing_base64 = !self.showing_base64;
        if self.showing_base64 {
            self.base64_view.update(cx, |view, cx| {
                view.sync_from_controller_session(cx);
                view.focus_input(window, cx);
            });
        } else {
            let fh = self.search_input.focus_handle(cx);
            fh.focus(window, cx);
        }
        cx.notify();
    }

    fn on_activate_selected(
        &mut self,
        _: &ActivateSelected,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.showing_base64 {
            return;
        }
        let list = self.visible_accounts(cx);
        if list.is_empty() {
            return;
        }
        let idx = self.selected_index.min(list.len() - 1);
        self.selected_index = idx;
        if let Some(acc) = list.get(idx) {
            self.copy_and_auto_hide(acc.id.clone(), cx);
        }
    }

    fn on_dismiss(&mut self, _: &DismissOrHide, window: &mut Window, cx: &mut Context<Self>) {
        if self.showing_base64 {
            self.showing_base64 = false;
            self.hide_task = None;
            self.copied_id = None;
            let fh = self.search_input.focus_handle(cx);
            fh.focus(window, cx);
            cx.notify();
            return;
        }
        if !self.search_input.read(cx).is_empty() {
            self.search_input.update(cx, |i, cx| i.clear(cx));
            self.selected_index = 0;
            cx.notify();
        } else {
            self.reset_sensitive_state(cx);
            self.controller
                .update(cx, |c, cx| c.request_hide_quick_popup(cx));
        }
    }
}

impl Render for QuickPopupWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.controller.read(cx).status().clone();
        let palette = ThemePalette::resolve(status.settings.theme, window.appearance());
        self.search_input.update(cx, |i, _| i.set_palette(palette));
        self.unlock_input.update(cx, |i, _| i.set_palette(palette));
        let showing_base64 = self.showing_base64 && status.unlocked && !status.corrupted;

        let body = if status.corrupted {
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .flex_1()
                .p(px(20.0))
                .gap(px(12.0))
                .child(render_icon("icons/shield-key.svg", 30.0, palette.warning))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(palette.text_primary)
                        .text_center()
                        .child("密钥库文件异常，请在主窗口执行备份恢复或重建。"),
                )
                .child(md_button(
                    "popup-open-recovery",
                    "打开恢复界面",
                    ButtonVariant::Primary,
                    false,
                    palette,
                    cx.listener(|this, _, _, cx| {
                        this.controller
                            .update(cx, |c, cx| c.request_show_main_window(cx));
                    }),
                ))
                .into_any_element()
        } else if !status.unlocked {
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .flex_1()
                .p(px(18.0))
                .gap(px(10.0))
                .child(render_icon("icons/lock.svg", 26.0, palette.primary))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(palette.text_primary)
                        .child("LiteAuth 已锁定"),
                )
                .when_some(self.unlock_error.clone(), |this, err| {
                    this.child(
                        div()
                            .w_full()
                            .p(px(8.0))
                            .rounded(px(8.0))
                            .bg(palette.warning_bg)
                            .text_size(px(12.0))
                            .text_color(palette.warning)
                            .child(err),
                    )
                })
                .child(self.unlock_input.clone())
                .child(md_button(
                    "popup-inline-unlock-btn",
                    if self.unlocking {
                        "正在验证..."
                    } else {
                        "立即解锁"
                    },
                    ButtonVariant::Primary,
                    self.unlocking,
                    palette,
                    cx.listener(|this, _, _, cx| this.submit_inline_unlock(cx)),
                ))
                .into_any_element()
        } else {
            let accounts = self.visible_accounts(cx);
            let selected_index = self.selected_index.min(accounts.len().saturating_sub(1));
            let copied_id = self.copied_id.clone();
            let cooling_ids = self.hotp_cooling_ids.clone();
            let privacy_mask = status.settings.privacy_mask;
            let popup_entity = cx.entity();

            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(if showing_base64 {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .p(px(6.0))
                        .border_b_1()
                        .border_color(palette.divider)
                        .child(md_button(
                            "popup-base64-back",
                            "‹ 2FA",
                            ButtonVariant::Text,
                            false,
                            palette,
                            cx.listener(|this, _, window, cx| {
                                this.showing_base64 = false;
                                this.hide_task = None;
                                this.copied_id = None;
                                let fh = this.search_input.focus_handle(cx);
                                fh.focus(window, cx);
                                cx.notify();
                            }),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(13.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child("Base64 编解码"),
                        )
                        .when(status.auth_mode == AuthMode::MasterPassword, |this| {
                            this.child(md_icon_button(
                                "popup-lock-btn",
                                "icons/lock.svg",
                                16.0,
                                false,
                                palette,
                                cx.listener(|this, _, _, cx| {
                                    this.controller.update(cx, |c, cx| c.lock_vault(cx));
                                }),
                            ))
                        })
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .p(px(10.0))
                        .border_b_1()
                        .border_color(palette.divider)
                        .child(div().flex_1().child(self.search_input.clone()))
                        .child(md_button(
                            "popup-base64-open",
                            "Base64",
                            ButtonVariant::Secondary,
                            false,
                            palette,
                            cx.listener(|this, _, window, cx| {
                                this.hide_task = None;
                                this.copied_id = None;
                                this.showing_base64 = true;
                                this.base64_view.update(cx, |view, cx| {
                                    view.sync_from_controller_session(cx);
                                    view.focus_input(window, cx);
                                });
                                cx.notify();
                            }),
                        ))
                        .when(status.auth_mode == AuthMode::MasterPassword, |this| {
                            this.child(md_icon_button(
                                "popup-lock-btn",
                                "icons/lock.svg",
                                16.0,
                                false,
                                palette,
                                cx.listener(|this, _, _, cx| {
                                    this.controller.update(cx, |c, cx| c.lock_vault(cx));
                                }),
                            ))
                        })
                        .into_any_element()
                })
                .child(if showing_base64 {
                    self.base64_view.clone().into_any_element()
                } else if accounts.is_empty() {
                    div()
                        .flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.0))
                        .text_color(palette.text_tertiary)
                        .child("没有匹配的 2FA 账号")
                        .into_any_element()
                } else {
                    let count = accounts.len();
                    uniform_list(
                        "quick-popup-list",
                        count,
                        move |range: Range<usize>, _window, _cx| {
                            let mut rows = Vec::with_capacity(range.len());
                            for idx in range {
                                let acc = accounts[idx].clone();
                                let title = format_account_title(&acc.issuer, &acc.name);
                                let is_selected = idx == selected_index;
                                let is_copied = copied_id.as_deref() == Some(acc.id.as_str());
                                let is_cooling = cooling_ids.contains(&acc.id);
                                let code_str = format_otp_code(&acc.code, privacy_mask);
                                let code_color =
                                    if acc.otp_type == OtpType::Totp && acc.is_expiring {
                                        palette.warning
                                    } else {
                                        palette.primary
                                    };

                                let id_copy = acc.id.clone();
                                let id_hotp = acc.id.clone();
                                let ent_copy = popup_entity.clone();
                                let ent_hotp = popup_entity.clone();

                                rows.push(
                                    div().w_full().px(px(6.0)).py(px(2.0)).child(
                                        div()
                                            .id(ElementId::Name(SharedString::from(format!(
                                                "quick-row-{idx}"
                                            ))))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .h(px(40.0))
                                            .px(px(10.0))
                                            .rounded(px(8.0))
                                            .bg(if is_selected {
                                                palette.surface_hover
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(palette.surface_hover))
                                            .on_click(move |_, _, cx| {
                                                ent_copy.update(cx, |p, cx| {
                                                    p.copy_and_auto_hide(id_copy.clone(), cx);
                                                });
                                            })
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(13.0))
                                                    .text_color(palette.text_primary)
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .flex_shrink_0()
                                                    .child(if is_copied {
                                                        div()
                                                            .px(px(6.0))
                                                            .py(px(2.0))
                                                            .rounded(px(6.0))
                                                            .bg(palette.primary_container)
                                                            .text_size(px(11.0))
                                                            .text_color(
                                                                palette.on_primary_container,
                                                            )
                                                            .child("已复制")
                                                            .into_any_element()
                                                    } else {
                                                        div()
                                                            .font_family("monospace")
                                                            .text_size(px(14.0))
                                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                                            .text_color(code_color)
                                                            .child(code_str)
                                                            .into_any_element()
                                                    })
                                                    .child(match acc.otp_type {
                                                        OtpType::Totp => div()
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .size(px(24.0))
                                                            .child(countdown_timer(
                                                                acc.remaining_ms,
                                                                acc.period_ms,
                                                                acc.is_expiring,
                                                                16.0,
                                                                palette,
                                                            ))
                                                            .into_any_element(),
                                                        OtpType::Hotp => {
                                                            let mut btn = div()
                                                                .id(ElementId::Name(
                                                                    SharedString::from(format!(
                                                                        "quick-hotp-{idx}"
                                                                    )),
                                                                ))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .size(px(24.0))
                                                                .rounded(px(12.0))
                                                                .child(render_icon(
                                                                    "icons/refresh.svg",
                                                                    14.0,
                                                                    palette.text_secondary,
                                                                ));
                                                            if is_cooling {
                                                                btn = btn.opacity(0.4);
                                                            } else {
                                                                btn = btn
                                                                    .cursor_pointer()
                                                                    .hover(move |s| {
                                                                        s.bg(palette.surface)
                                                                    })
                                                                    .on_click(move |_, _, cx| {
                                                                        cx.stop_propagation();
                                                                        ent_hotp.update(
                                                                            cx,
                                                                            |p, cx| {
                                                                                p.refresh_hotp_in_place(
                                                                                    id_hotp.clone(),
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        );
                                                                    });
                                                            }
                                                            btn.into_any_element()
                                                        }
                                                    }),
                                            ),
                                    ),
                                );
                            }
                            rows
                        },
                    )
                    .track_scroll(&self.scroll_handle)
                    .flex_1()
                    .w_full()
                    .py(px(4.0))
                    .into_any_element()
                })
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(palette.bg)
            .border_1()
            .border_color(palette.border)
            .rounded(px(12.0))
            .overflow_hidden()
            .key_context("QuickPopup")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_select_next))
            .on_action(cx.listener(Self::on_select_prev))
            .on_action(cx.listener(Self::on_activate_selected))
            .on_action(cx.listener(Self::on_switch_base64))
            .on_action(cx.listener(Self::on_dismiss))
            .child(body)
            // Compact footer bar
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.0))
                    .py(px(6.0))
                    .border_t_1()
                    .border_color(palette.divider)
                    .bg(palette.surface)
                    .child(footer_btn(
                        "popup-footer-open",
                        "主窗口",
                        palette,
                        cx.listener(|this, _, _, cx| {
                            this.controller
                                .update(cx, |c, cx| c.request_show_main_window(cx));
                        }),
                    ))
                    .when(!showing_base64, |footer| {
                        footer.child(footer_btn(
                            "popup-footer-add",
                            "+ 添加",
                            palette,
                            cx.listener(|this, _, _, cx| {
                                this.controller.update(cx, |c, cx| {
                                    c.request_show_main_window(cx);
                                    c.request_main_action(MainWindowAction::OpenAddAccount, cx);
                                });
                            }),
                        ))
                    })
                    .when(!showing_base64, |footer| {
                        footer.child(footer_btn(
                            "popup-footer-settings",
                            "设置",
                            palette,
                            cx.listener(|this, _, _, cx| {
                                this.controller.update(cx, |c, cx| {
                                    c.request_show_main_window(cx);
                                    c.request_main_action(MainWindowAction::OpenSettings, cx);
                                });
                            }),
                        ))
                    })
                    .child(footer_btn(
                        "popup-footer-quit",
                        "退出",
                        palette,
                        cx.listener(|this, _, _, cx| {
                            this.controller.update(cx, |c, cx| c.request_quit_app(cx));
                        }),
                    )),
            )
    }
}

fn footer_btn(
    id: &'static str,
    label: &'static str,
    palette: ThemePalette,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .debug_selector(|| id.into())
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .px(px(8.0))
        .py(px(4.0))
        .rounded(px(6.0))
        .text_size(px(12.0))
        .text_color(palette.text_secondary)
        .cursor_pointer()
        .hover(move |s| s.bg(palette.surface_hover).text_color(palette.text_primary))
        .on_click(on_click)
        .child(label)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::app_controller::Base64Mode;
    use gpui::{AppContext, TestAppContext};
    use liteauth_core::otp::OtpAlgorithm;
    use liteauth_core::state::AppState;
    use liteauth_core::system::clipboard::{ClipboardBackend, InMemoryClipboardBackend};
    use liteauth_core::vault::crypto::{default_key_protector, KdfParams};
    use liteauth_core::vault::model::AddAccountInput;
    use liteauth_core::vault::storage::VaultStorage;

    fn make_test_state() -> (
        tempfile::TempDir,
        Arc<AppState>,
        Arc<InMemoryClipboardBackend>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let cb = Arc::new(InMemoryClipboardBackend::default());
        let state = Arc::new(
            AppState::new_with_deps(
                VaultStorage::new(dir.path().join("vault.dat")),
                default_key_protector(),
                KdfParams {
                    m_cost_kib: 1_024,
                    t_cost: 1,
                    p_cost: 1,
                },
                cb.clone(),
            )
            .unwrap(),
        );
        (dir, state, cb)
    }

    #[gpui::test]
    fn quick_popup_footer_buttons_have_equal_widths(cx: &mut TestAppContext) {
        let (_dir, state, _) = make_test_state();
        let controller = cx.new(|cx| AppController::new(state, cx));
        let (_, visual_cx) =
            cx.add_window_view(|window, cx| QuickPopupWindow::new(controller, window, cx));
        visual_cx.simulate_resize(gpui::size(px(344.0), px(410.0)));
        visual_cx.run_until_parked();

        let widths = [
            "popup-footer-open",
            "popup-footer-add",
            "popup-footer-settings",
            "popup-footer-quit",
        ]
        .map(|selector| visual_cx.debug_bounds(selector).unwrap().size.width);
        assert_eq!(
            widths, [widths[0]; 4],
            "footer buttons must share one width"
        );
    }

    #[gpui::test]
    fn quick_popup_filters_copies_and_enforces_hotp_cooldown(cx: &mut TestAppContext) {
        let (_dir, state, cb) = make_test_state();
        let hotp = state
            .add_account(AddAccountInput {
                issuer: "YubiCo".into(),
                name: "token".into(),
                note: String::new(),
                secret: "JBSWY3DPEHPK3PXP".into(),
                otp_type: OtpType::Hotp,
                algorithm: OtpAlgorithm::Sha1,
                digits: 6,
                period: 30,
                counter: 0,
            })
            .unwrap();
        let initial_code = hotp.code.clone();

        let controller = cx.new(|cx| AppController::new(state, cx));
        let (popup, visual_cx) =
            cx.add_window_view(|window, cx| QuickPopupWindow::new(controller.clone(), window, cx));

        visual_cx.update(|window, app| {
            popup.update(app, |p, cx| {
                assert_eq!(p.visible_accounts(cx).len(), 1);

                // In-place HOTP refresh increments once, then cools down for 1s
                p.refresh_hotp_in_place(hotp.id.clone(), cx);
                assert!(p.hotp_cooling_ids.contains(&hotp.id));
                let after_first = p.visible_accounts(cx)[0].code.clone();
                assert_ne!(after_first, initial_code);

                // Second call during cooldown is ignored
                p.refresh_hotp_in_place(hotp.id.clone(), cx);
                assert_eq!(p.visible_accounts(cx)[0].code, after_first);

                // Enter copies OTP to clipboard
                p.on_activate_selected(&ActivateSelected, window, cx);
                assert_eq!(
                    cb.get_text().unwrap().as_deref(),
                    Some(after_first.as_str())
                );
            });
        });
    }

    #[gpui::test]
    fn quick_popup_base64_decodes_encodes_copies_and_returns_to_accounts(cx: &mut TestAppContext) {
        cx.update(crate::actions::bind_keys);
        let (_dir, state, clipboard) = make_test_state();
        let controller = cx.new(|cx| AppController::new(state, cx));
        let (popup, visual_cx) =
            cx.add_window_view(|window, cx| QuickPopupWindow::new(controller.clone(), window, cx));
        visual_cx.simulate_resize(gpui::size(px(344.0), px(410.0)));
        visual_cx.run_until_parked();

        let base64_button = visual_cx
            .debug_bounds("popup-base64-open")
            .expect("Base64 entry should be visible")
            .center();
        visual_cx.simulate_click(base64_button, gpui::Modifiers::none());
        visual_cx.run_until_parked();
        visual_cx.update(|_, app| {
            popup.update(app, |popup, cx| {
                assert!(popup.showing_base64);
                popup
                    .base64_view
                    .update(cx, |view, cx| view.set_mode(Base64Mode::Encode, cx));
            });
        });
        visual_cx.run_until_parked();
        let paste_button = visual_cx
            .debug_bounds("b64-paste-btn")
            .expect("Base64 paste button should be visible")
            .center();
        clipboard.set_text(" Hello\n").unwrap();
        visual_cx.simulate_click(paste_button, gpui::Modifiers::none());
        visual_cx.run_until_parked();

        visual_cx.update(|_, app| {
            popup.update(app, |popup, cx| {
                assert!(popup.showing_base64);
                let base64 = popup.base64_view.clone();
                base64.update(cx, |view, cx| {
                    assert_eq!(view.input_entity().read(cx).text(), " Hello\n");
                    assert_eq!(view.encoded_output(), Some("IEhlbGxvCg=="));
                    view.set_mode(Base64Mode::Decode, cx);
                    clipboard.set_text("SGVsbG8sIEdQVUkh").unwrap();
                    view.paste_from_clipboard(cx);
                    assert!(matches!(
                        view.decode_result(),
                        liteauth_core::base64::Base64DecodeResult::Ok(ok)
                            if ok.text == "Hello, GPUI!"
                    ));
                    view.copy_full_output(cx);
                });
                assert_eq!(
                    clipboard.get_text().unwrap().as_deref(),
                    Some("Hello, GPUI!")
                );

                clipboard.set_text(" Hello\n").unwrap();
                base64.update(cx, |view, cx| {
                    view.set_mode(Base64Mode::Encode, cx);
                    view.paste_from_clipboard(cx);
                    assert_eq!(view.encoded_output(), Some("IEhlbGxvCg=="));
                    view.copy_full_output(cx);
                });
                assert_eq!(
                    clipboard.get_text().unwrap().as_deref(),
                    Some("IEhlbGxvCg==")
                );
            });
        });

        // Escape returns to account search; Ctrl+B restores the Base64 editor and its input.
        visual_cx.simulate_keystrokes("escape");
        visual_cx.update(|_, app| {
            popup.update(app, |popup, cx| {
                assert!(!popup.showing_base64);
                assert!(popup.search_input.read(cx).is_empty());
            });
        });
        visual_cx.simulate_keystrokes("ctrl-b");
        visual_cx.update(|_, app| {
            popup.update(app, |popup, cx| {
                assert!(popup.showing_base64);
                let base64 = popup.base64_view.clone();
                base64.update(cx, |view, cx| {
                    assert_eq!(view.input_entity().read(cx).text(), " Hello\n");
                    assert!(view.encoded_output().is_some());
                });
                popup.reset_sensitive_state(cx);
                assert!(!popup.showing_base64);
                assert_eq!(
                    popup.base64_view.read(cx).input_entity().read(cx).text(),
                    " Hello\n"
                );
            });
        });
        visual_cx.update(|_, app| {
            controller.update(app, |controller, cx| controller.lock_vault(cx));
        });
        visual_cx.run_until_parked();
        visual_cx.update(|_, app| {
            popup.update(app, |popup, cx| {
                assert!(!popup.showing_base64);
                assert!(popup
                    .base64_view
                    .read(cx)
                    .input_entity()
                    .read(cx)
                    .is_empty());
                assert!(popup.base64_view.read(cx).encoded_output().is_none());
            });
        });
        visual_cx.simulate_keystrokes("ctrl-b");
        visual_cx.update(|_, app| assert!(!popup.read(app).showing_base64));
    }
}
