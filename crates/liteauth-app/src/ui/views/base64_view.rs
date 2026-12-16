use std::time::Duration;

use gpui::{div, prelude::*, px, Context, Entity, Subscription, Task, Window};
use liteauth_core::base64::{
    decode_base64, format_bytes_as_hex, sanitize_base64_input, try_format_json, Base64DecodeResult,
    MAX_BASE64_INPUT_CHARS,
};
use liteauth_core::format::format_error_message;

use crate::app_controller::{AppController, Base64OutputFormat, Base64SessionState};
use crate::theme::ThemePalette;
use crate::ui::primitives::button::{md_button, ButtonVariant};
use crate::ui::primitives::icon::render_icon;
use crate::ui::primitives::text_input::{TextInput, TextInputEvent, TextInputOptions};

const DEBOUNCE_THRESHOLD_BYTES: usize = 16_384;
const UTF8_PREVIEW_CHUNK_CHARS: usize = 32_768;
const HEX_PREVIEW_CHUNK_BYTES: usize = 8_192;

/// Offline Base64 / Base64URL / Data URI decoder view.
/// Preserves session state across TopBar view switches and clears automatically on vault lock.
pub struct Base64DecoderView {
    controller: Entity<AppController>,
    input: Entity<TextInput>,
    output_format: Base64OutputFormat,
    pretty_json: bool,
    input_char_count: usize,
    decode_result: Base64DecodeResult,
    cached_pretty_json: Option<String>,
    utf8_preview_limit: usize,
    hex_preview_limit: usize,
    decoding_async: bool,
    decode_task: Option<Task<()>>,
    _input_sub: Subscription,
}

impl Base64DecoderView {
    pub fn new(
        controller: Entity<AppController>,
        palette: ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = controller.read(cx).base64_session().clone();
        let initial_char_count = session.raw_input.chars().count();
        let initial_result = decode_base64(&session.raw_input);
        let initial_pretty = match &initial_result {
            Base64DecodeResult::Ok(ok) => try_format_json(&ok.text),
            _ => None,
        };

        let initial_raw = session.raw_input.clone();
        let input = cx.new(|cx| {
            let mut ti = TextInput::new(
                TextInputOptions {
                    placeholder: "输入或粘贴 Base64 / Base64URL / Data URI...".into(),
                    multiline: true,
                    monospace: true,
                    max_chars: Some(MAX_BASE64_INPUT_CHARS),
                    ..Default::default()
                },
                palette,
                cx,
            );
            if !initial_raw.is_empty() {
                ti.set_text(initial_raw, cx);
            }
            ti
        });

        let _input_sub = cx.subscribe_in(
            &input,
            window,
            |this, _, ev: &TextInputEvent, _window, cx| match ev {
                TextInputEvent::Change => {
                    this.on_input_changed(cx);
                }
                TextInputEvent::MaxLengthExceeded { .. } => {
                    this.controller.update(cx, |c, cx| {
                        c.notify_toast("输入内容超过 1 MB 上限，请分段解码".to_string(), cx);
                    });
                }
                TextInputEvent::Submit => {}
            },
        );

        Self {
            controller,
            input,
            output_format: session.output_format,
            pretty_json: session.pretty_json,
            input_char_count: initial_char_count,
            decode_result: initial_result,
            cached_pretty_json: initial_pretty,
            utf8_preview_limit: UTF8_PREVIEW_CHUNK_CHARS,
            hex_preview_limit: HEX_PREVIEW_CHUNK_BYTES,
            decoding_async: false,
            decode_task: None,
            _input_sub,
        }
    }

    pub fn sync_from_controller_session(&mut self, cx: &mut Context<Self>) {
        // Cancel any in-flight async decode so stale plaintext can never repopulate after lock
        self.decode_task = None;
        self.decoding_async = false;
        let session = self.controller.read(cx).base64_session().clone();
        if self.input.read(cx).text() != session.raw_input {
            self.input
                .update(cx, |ti, cx| ti.set_text(session.raw_input.clone(), cx));
            self.input_char_count = session.raw_input.chars().count();
            let res = decode_base64(&session.raw_input);
            self.set_decode_result(res);
        }
        self.output_format = session.output_format;
        self.pretty_json = session.pretty_json;
    }

    fn set_decode_result(&mut self, res: Base64DecodeResult) {
        self.cached_pretty_json = match &res {
            Base64DecodeResult::Ok(ok) => try_format_json(&ok.text),
            _ => None,
        };
        self.decode_result = res;
    }

    pub fn decode_result(&self) -> &Base64DecodeResult {
        &self.decode_result
    }

    #[cfg(test)]
    pub(crate) fn input_entity(&self) -> Entity<TextInput> {
        self.input.clone()
    }

    fn persist_session(&self, raw: String, cx: &mut Context<Self>) {
        let session = Base64SessionState {
            raw_input: raw,
            output_format: self.output_format,
            pretty_json: self.pretty_json,
        };
        self.controller
            .update(cx, |c, _| c.set_base64_session(session));
    }

    fn apply_raw_input(&mut self, raw: &str, cx: &mut Context<Self>) {
        let outcome = sanitize_base64_input(raw);
        if outcome.rejected_oversized {
            self.controller.update(cx, |c, cx| {
                c.notify_toast("输入内容超过 1 MB 上限，请分段解码".to_string(), cx);
            });
            return;
        }
        if outcome.collapsed_whitespace {
            self.input
                .update(cx, |ti, cx| ti.set_text(outcome.value.clone(), cx));
            self.controller.update(cx, |c, cx| {
                c.notify_toast("检测到大量换行，已自动折叠空白字符".to_string(), cx);
            });
        } else if self.input.read(cx).text() != outcome.value {
            self.input
                .update(cx, |ti, cx| ti.set_text(outcome.value.clone(), cx));
        }

        self.utf8_preview_limit = UTF8_PREVIEW_CHUNK_CHARS;
        self.hex_preview_limit = HEX_PREVIEW_CHUNK_BYTES;
        self.persist_session(outcome.value.clone(), cx);
        self.schedule_decode(outcome.value, cx);
    }

    fn on_input_changed(&mut self, cx: &mut Context<Self>) {
        let raw = self.input.read(cx).text().to_string();
        let outcome = sanitize_base64_input(&raw);
        if outcome.rejected_oversized {
            self.input_char_count = outcome.original_length;
            self.set_decode_result(Base64DecodeResult::Error(
                liteauth_core::base64::Base64DecodeError {
                    message: "输入内容超过 1 MB 上限，请分段解码".to_string(),
                    error_index: None,
                    error_char: None,
                },
            ));
            cx.notify();
            return;
        }
        let value = if outcome.collapsed_whitespace {
            self.input
                .update(cx, |ti, cx| ti.set_text(outcome.value.clone(), cx));
            self.controller.update(cx, |c, cx| {
                c.notify_toast("检测到大量换行，已自动折叠空白字符".to_string(), cx);
            });
            outcome.value
        } else {
            raw
        };
        self.input_char_count = value.chars().count();
        self.utf8_preview_limit = UTF8_PREVIEW_CHUNK_CHARS;
        self.hex_preview_limit = HEX_PREVIEW_CHUNK_BYTES;
        self.persist_session(value.clone(), cx);
        self.schedule_decode(value, cx);
    }

    fn schedule_decode(&mut self, value: String, cx: &mut Context<Self>) {
        self.input_char_count = value.chars().count();
        if value.len() <= DEBOUNCE_THRESHOLD_BYTES {
            self.decode_task = None;
            self.decoding_async = false;
            self.set_decode_result(decode_base64(&value));
            cx.notify();
            return;
        }

        self.decoding_async = true;
        cx.notify();
        self.decode_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let result = cx
                .background_executor()
                .spawn(async move {
                    let decoded = decode_base64(&value);
                    let pretty = match &decoded {
                        Base64DecodeResult::Ok(ok) => try_format_json(&ok.text),
                        _ => None,
                    };
                    (decoded, pretty)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if !view.controller.read(cx).status().unlocked {
                    view.decoding_async = false;
                    return;
                }
                view.decoding_async = false;
                view.decode_result = result.0;
                view.cached_pretty_json = result.1;
                cx.notify();
            });
        }));
    }

    fn paste_from_clipboard(&mut self, cx: &mut Context<Self>) {
        let core_state = self.controller.read(cx).core_state();
        match core_state.read_clipboard_text() {
            Ok(Some(text)) if !text.is_empty() => {
                self.apply_raw_input(&text, cx);
            }
            Ok(_) => {
                self.controller.update(cx, |c, cx| {
                    c.notify_toast("剪贴板中没有可粘贴的文本".to_string(), cx);
                });
            }
            Err(err) => {
                self.controller.update(cx, |c, cx| {
                    c.notify_toast(format_error_message(&err), cx);
                });
            }
        }
    }

    fn clear_input(&mut self, cx: &mut Context<Self>) {
        self.decode_task = None;
        self.decoding_async = false;
        self.input_char_count = 0;
        self.input.update(cx, |ti, cx| ti.clear(cx));
        self.set_decode_result(Base64DecodeResult::Empty);
        self.persist_session(String::new(), cx);
        cx.notify();
    }

    fn copy_full_output(&mut self, cx: &mut Context<Self>) {
        let Base64DecodeResult::Ok(ok) = &self.decode_result else {
            return;
        };
        let full_text = match self.output_format {
            Base64OutputFormat::Hex => format_bytes_as_hex(&ok.bytes, None),
            Base64OutputFormat::Utf8 => {
                if self.pretty_json {
                    try_format_json(&ok.text).unwrap_or_else(|| ok.text.clone())
                } else {
                    ok.text.clone()
                }
            }
        };
        let core_state = self.controller.read(cx).core_state();
        match core_state.copy_plain_text(&full_text) {
            Ok(()) => {
                self.controller.update(cx, |c, cx| {
                    c.notify_toast("已复制解码结果".to_string(), cx);
                });
            }
            Err(err) => {
                self.controller.update(cx, |c, cx| {
                    c.notify_toast(format_error_message(&err), cx);
                });
            }
        }
    }
}

impl Render for Base64DecoderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_mode = self.controller.read(cx).settings().theme;
        let palette = ThemePalette::resolve(theme_mode, window.appearance());
        self.input.update(cx, |ti, _| ti.set_palette(palette));

        let char_count = self.input_char_count;
        let near_limit = char_count >= (MAX_BASE64_INPUT_CHARS * 4) / 5;

        let has_pretty_json = self.cached_pretty_json.is_some();
        let ok_meta = match &self.decode_result {
            Base64DecodeResult::Ok(ok) => Some((
                ok.is_url_safe,
                ok.is_data_uri,
                ok.padding_added,
                ok.byte_length,
                ok.has_binary_bytes,
                ok.has_invalid_utf8,
                has_pretty_json,
            )),
            _ => None,
        };

        div()
            .id("base64-view-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .overflow_y_scroll()
            .p(px(12.0))
            .gap(px(12.0))
            // Input card
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(12.0))
                    .rounded(px(12.0))
                    .bg(palette.surface)
                    .border_1()
                    .border_color(palette.divider)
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
                                    .child("Base64 编码输入"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(md_button(
                                        "b64-paste-btn",
                                        "粘贴",
                                        ButtonVariant::Secondary,
                                        false,
                                        palette,
                                        cx.listener(|this, _, _, cx| this.paste_from_clipboard(cx)),
                                    ))
                                    .child(md_button(
                                        "b64-clear-btn",
                                        "清空",
                                        ButtonVariant::Text,
                                        char_count == 0,
                                        palette,
                                        cx.listener(|this, _, _, cx| this.clear_input(cx)),
                                    )),
                            ),
                    )
                    .child(self.input.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(div().flex().flex_wrap().gap(px(4.0)).when_some(
                                ok_meta,
                                |row, (url_safe, data_uri, padded, _, _, _, _)| {
                                    row.when(url_safe, |r| r.child(badge_pill("URL-Safe", palette)))
                                        .when(data_uri, |r| {
                                            r.child(badge_pill("Data URI", palette))
                                        })
                                        .when(padded, |r| r.child(badge_pill("已补齐 =", palette)))
                                },
                            ))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(if near_limit {
                                        palette.warning
                                    } else {
                                        palette.text_tertiary
                                    })
                                    .child(format!("{char_count} / {MAX_BASE64_INPUT_CHARS}")),
                            ),
                    ),
            )
            // Output toolbar: UTF-8 / Hex tabs + JSON pretty toggle
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .gap(px(4.0))
                            .p(px(3.0))
                            .rounded(px(10.0))
                            .bg(palette.surface)
                            .border_1()
                            .border_color(palette.divider)
                            .child(format_tab(
                                "b64-tab-utf8",
                                "UTF-8 文本",
                                self.output_format == Base64OutputFormat::Utf8,
                                palette,
                                cx.listener(|this, _, _, cx| {
                                    this.output_format = Base64OutputFormat::Utf8;
                                    let raw = this.input.read(cx).text().to_string();
                                    this.persist_session(raw, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(format_tab(
                                "b64-tab-hex",
                                "Hex 十六进制",
                                self.output_format == Base64OutputFormat::Hex,
                                palette,
                                cx.listener(|this, _, _, cx| {
                                    this.output_format = Base64OutputFormat::Hex;
                                    let raw = this.input.read(cx).text().to_string();
                                    this.persist_session(raw, cx);
                                    cx.notify();
                                }),
                            )),
                    )
                    .when(
                        self.output_format == Base64OutputFormat::Utf8
                            && ok_meta.is_some_and(|m| m.6),
                        |this| {
                            this.child(md_button(
                                "b64-json-toggle",
                                if self.pretty_json {
                                    "JSON 已美化"
                                } else {
                                    "JSON 美化"
                                },
                                if self.pretty_json {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                false,
                                palette,
                                cx.listener(|this, _, _, cx| {
                                    this.pretty_json = !this.pretty_json;
                                    let raw = this.input.read(cx).text().to_string();
                                    this.persist_session(raw, cx);
                                    cx.notify();
                                }),
                            ))
                        },
                    ),
            )
            // Output card
            .child(self.render_output_card(palette, cx))
    }
}

impl Base64DecoderView {
    fn render_output_card(
        &self,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if self.decoding_async {
            return div()
                .p(px(16.0))
                .rounded(px(12.0))
                .bg(palette.surface)
                .border_1()
                .border_color(palette.divider)
                .text_size(px(13.0))
                .text_color(palette.text_secondary)
                .child("正在离线解码大文本...")
                .into_any_element();
        }

        match &self.decode_result {
            Base64DecodeResult::Empty => div()
                .p(px(18.0))
                .rounded(px(12.0))
                .bg(palette.surface)
                .border_1()
                .border_color(palette.divider)
                .text_size(px(13.0))
                .text_color(palette.text_tertiary)
                .text_center()
                .child("在上方输入或粘贴 Base64 字符串后将在此实时显示解码结果")
                .into_any_element(),
            Base64DecodeResult::Error(err) => {
                let err_idx = err.error_index;
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .p(px(12.0))
                    .rounded(px(12.0))
                    .bg(palette.warning_bg)
                    .border_1()
                    .border_color(palette.warning)
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(palette.warning)
                            .child(err.message.clone()),
                    )
                    .when_some(err_idx, |this, idx| {
                        this.child(div().flex().justify_end().child(md_button(
                            "b64-locate-err-btn",
                            "定位错误字符",
                            ButtonVariant::Secondary,
                            false,
                            palette,
                            cx.listener(move |this, _, window, cx| {
                                this.input.update(cx, |ti, cx| {
                                    ti.select_char_index(idx, window, cx);
                                });
                            }),
                        )))
                    })
                    .into_any_element()
            }
            Base64DecodeResult::Ok(ok) => {
                let (preview, truncated) = match self.output_format {
                    Base64OutputFormat::Hex => {
                        let shown = ok.bytes.len().min(self.hex_preview_limit);
                        (
                            format_bytes_as_hex(&ok.bytes, Some(shown)),
                            shown < ok.bytes.len(),
                        )
                    }
                    Base64OutputFormat::Utf8 => {
                        let full_ref: &str = if self.pretty_json {
                            self.cached_pretty_json.as_deref().unwrap_or(&ok.text)
                        } else {
                            &ok.text
                        };
                        let mut chars = full_ref.chars();
                        let preview_str: String =
                            chars.by_ref().take(self.utf8_preview_limit).collect();
                        let truncated = chars.next().is_some();
                        (preview_str, truncated)
                    }
                };

                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .p(px(12.0))
                    .rounded(px(12.0))
                    .bg(palette.surface)
                    .border_1()
                    .border_color(palette.divider)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(badge_pill(format!("{} 字节", ok.byte_length), palette))
                            .child(
                                div()
                                    .id("b64-copy-output-btn")
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .rounded(px(16.0))
                                    .bg(palette.primary)
                                    .text_color(palette.on_primary)
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(palette.primary_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.copy_full_output(cx);
                                    }))
                                    .child(render_icon("icons/copy.svg", 14.0, palette.on_primary))
                                    .child("复制结果"),
                            ),
                    )
                    .when(
                        ok.has_binary_bytes && self.output_format == Base64OutputFormat::Utf8,
                        |this| {
                            this.child(
                                div()
                                    .p(px(8.0))
                                    .rounded(px(8.0))
                                    .bg(palette.warning_bg)
                                    .text_size(px(12.0))
                                    .text_color(palette.warning)
                                    .child(if ok.has_invalid_utf8 {
                                        "解码结果包含非 UTF-8 二进制字节，建议切换至 Hex 十六进制视图查看。"
                                    } else {
                                        "解码结果包含控制字符/二进制字节，建议切换至 Hex 视图查看完整字节。"
                                    }),
                            )
                        },
                    )
                    .child(
                        div()
                            .w_full()
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(palette.bg)
                            .border_1()
                            .border_color(palette.border)
                            .font_family("monospace")
                            .text_size(px(12.0))
                            .text_color(palette.text_primary)
                            .child(preview),
                    )
                    .when(truncated, |this| {
                        let is_hex = self.output_format == Base64OutputFormat::Hex;
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(palette.text_secondary)
                                        .child("预览已分片截断（点击“复制结果”仍会复制全部内容）"),
                                )
                                .child(md_button(
                                    "b64-load-more-btn",
                                    "加载更多",
                                    ButtonVariant::Secondary,
                                    false,
                                    palette,
                                    cx.listener(move |this, _, _, cx| {
                                        if is_hex {
                                            this.hex_preview_limit += HEX_PREVIEW_CHUNK_BYTES;
                                        } else {
                                            this.utf8_preview_limit += UTF8_PREVIEW_CHUNK_CHARS;
                                        }
                                        cx.notify();
                                    }),
                                )),
                        )
                    })
                    .into_any_element()
            }
        }
    }
}

fn badge_pill(label: impl Into<gpui::SharedString>, palette: ThemePalette) -> impl IntoElement {
    div()
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(10.0))
        .bg(palette.primary_container)
        .text_size(px(11.0))
        .text_color(palette.on_primary_container)
        .child(label.into())
}

fn format_tab(
    id: &'static str,
    label: &'static str,
    active: bool,
    palette: ThemePalette,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(8.0))
        .bg(if active {
            palette.primary_container
        } else {
            gpui::transparent_black()
        })
        .text_size(px(12.0))
        .font_weight(if active {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::NORMAL
        })
        .text_color(if active {
            palette.on_primary_container
        } else {
            palette.text_secondary
        })
        .cursor_pointer()
        .on_click(on_click)
        .child(label)
}
