use gpui::{div, prelude::*, px, Context, Entity, Focusable, Subscription, Window};
use liteauth_core::format::format_error_message;
use zeroize::Zeroizing;

use crate::app_controller::AppController;
use crate::theme::ThemePalette;
use crate::ui::primitives::button::{md_button, ButtonVariant};
use crate::ui::primitives::icon::render_icon;
use crate::ui::primitives::text_input::{TextInput, TextInputEvent, TextInputOptions};

/// Full-window master password lock screen.
/// Executes Argon2id key derivation on GPUI's background executor so the UI stays responsive.
pub struct LockScreen {
    controller: Entity<AppController>,
    password_input: Entity<TextInput>,
    busy: bool,
    error: Option<String>,
    _input_sub: Subscription,
}

impl LockScreen {
    pub fn new(
        controller: Entity<AppController>,
        palette: ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let password_input = cx.new(|cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "输入主密码".into(),
                    masked: true,
                    sensitive: true,
                    ..Default::default()
                },
                palette,
                cx,
            )
        });
        let focus_handle = password_input.focus_handle(cx);
        focus_handle.focus(window, cx);

        let _input_sub = cx.subscribe_in(
            &password_input,
            window,
            |this, _, event: &TextInputEvent, _window, cx| match event {
                TextInputEvent::Change => {
                    if this.error.is_some() {
                        this.error = None;
                        cx.notify();
                    }
                }
                TextInputEvent::Submit => {
                    this.submit_unlock(cx);
                }
                TextInputEvent::MaxLengthExceeded { .. } => {}
            },
        );

        Self {
            controller,
            password_input,
            busy: false,
            error: None,
            _input_sub,
        }
    }

    pub fn clear_sensitive(&mut self, cx: &mut Context<Self>) {
        self.password_input.update(cx, |input, cx| input.clear(cx));
        self.error = None;
        self.busy = false;
    }

    pub fn focus_handle_for_input(&self, cx: &gpui::App) -> gpui::FocusHandle {
        self.password_input.focus_handle(cx)
    }

    fn submit_unlock(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let raw_pw = Zeroizing::new(self.password_input.read(cx).text().to_string());
        if raw_pw.is_empty() {
            self.error = Some("请输入主密码".to_string());
            cx.notify();
            return;
        }

        self.busy = true;
        self.error = None;
        cx.notify();

        let core_state = self.controller.read(cx).core_state();
        let controller = self.controller.clone();
        let password_input = self.password_input.clone();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { core_state.unlock_vault(Some((*raw_pw).clone())) })
                .await;

            let _ = this.update(cx, |screen, cx| {
                screen.busy = false;
                password_input.update(cx, |input, cx| input.clear(cx));
                match result {
                    Ok(status) => {
                        controller.update(cx, |c, cx| c.apply_unlocked_status(status, cx));
                    }
                    Err(err) => {
                        screen.error = Some(format_error_message(&err));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for LockScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_mode = self.controller.read(cx).settings().theme;
        let palette = ThemePalette::resolve(theme_mode, window.appearance());
        self.password_input
            .update(cx, |input, _| input.set_palette(palette));

        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .size_full()
            .p(px(24.0))
            .bg(palette.bg)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(14.0))
                    .w_full()
                    .max_w(px(300.0))
                    .p(px(20.0))
                    .rounded(px(16.0))
                    .bg(palette.surface)
                    .border_1()
                    .border_color(palette.divider)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(52.0))
                            .rounded(px(26.0))
                            .bg(palette.primary_container)
                            .child(render_icon(
                                "icons/lock.svg",
                                26.0,
                                palette.on_primary_container,
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child("LiteAuth 已锁定"),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(palette.text_secondary)
                            .text_center()
                            .child("请输入主密码以解锁本地 2FA 密钥库"),
                    )
                    .when_some(self.error.clone(), |this, err| {
                        this.child(
                            div()
                                .w_full()
                                .px(px(10.0))
                                .py(px(8.0))
                                .rounded(px(8.0))
                                .bg(palette.warning_bg)
                                .text_color(palette.warning)
                                .text_size(px(12.0))
                                .child(err),
                        )
                    })
                    .child(self.password_input.clone())
                    .child(div().w_full().child(md_button(
                        "lock-screen-unlock-btn",
                        if self.busy {
                            "正在验证..."
                        } else {
                            "解锁"
                        },
                        ButtonVariant::Primary,
                        self.busy,
                        palette,
                        cx.listener(|this, _, _, cx| this.submit_unlock(cx)),
                    ))),
            )
    }
}
