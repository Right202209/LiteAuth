use std::{borrow::Cow, time::Duration};

use gpui::{div, prelude::*, px, Context, Entity, Subscription, Task, Window};
use liteauth_core::base64::{
    decode_base64, encode_base64, format_bytes_as_hex, sanitize_base64_input, try_format_json,
    Base64Alphabet, Base64DecodeResult, Base64EncodeError, MAX_BASE64_ENCODE_BYTES,
    MAX_BASE64_INPUT_CHARS,
};
use liteauth_core::format::format_error_message;
use zeroize::{Zeroize, Zeroizing};

use crate::app_controller::{
    AppController, Base64Mode, Base64OutputFormat, Base64SessionState, Base64Settings,
};
use crate::theme::ThemePalette;
use crate::ui::primitives::button::{md_button, ButtonVariant};
use crate::ui::primitives::select::md_choice_bar;
use crate::ui::primitives::text_input::{TextInput, TextInputEvent, TextInputOptions};

const DEBOUNCE_THRESHOLD_BYTES: usize = 16_384;
const CONVERSION_DEBOUNCE: Duration = Duration::from_millis(150);
const TEXT_PREVIEW_CHUNK_CHARS: usize = 32_768;
const HEX_PREVIEW_CHUNK_BYTES: usize = 8_192;
const DECODE_LIMIT_MESSAGE: &str = "输入内容超过 1 MB 上限（1,048,576 个字符），请分段解码";

#[derive(Default)]
enum Conversion {
    #[default]
    Empty,
    Decoded(Base64DecodeResult, Option<String>),
    Encoded(Result<String, Base64EncodeError>),
}

impl Conversion {
    fn run(raw: &str, settings: Base64Settings) -> Self {
        match settings.mode {
            Base64Mode::Encode if raw.is_empty() => Self::Empty,
            Base64Mode::Encode => Self::Encoded(encode_base64(
                raw.as_bytes(),
                settings.alphabet,
                settings.padded,
            )),
            Base64Mode::Decode => {
                let result = decode_base64(raw);
                let pretty = match &result {
                    Base64DecodeResult::Ok(ok) if !ok.has_binary_bytes => try_format_json(&ok.text),
                    _ => None,
                };
                Self::Decoded(result, pretty)
            }
        }
    }
}

impl Drop for Conversion {
    fn drop(&mut self) {
        match self {
            Self::Encoded(Ok(text)) => text.zeroize(),
            Self::Decoded(result, pretty) => {
                pretty.zeroize();
                match result {
                    Base64DecodeResult::Ok(ok) => {
                        ok.bytes.zeroize();
                        ok.text.zeroize();
                    }
                    Base64DecodeResult::Error(err) => {
                        err.message.zeroize();
                        err.error_char.zeroize();
                    }
                    Base64DecodeResult::Empty => {}
                }
            }
            _ => {}
        }
    }
}

/// Offline Base64 converter. Its session stays in memory and is reset on vault lock.
pub struct Base64DecoderView {
    controller: Entity<AppController>,
    input: Entity<TextInput>,
    settings: Base64Settings,
    compact: bool,
    notice: Option<String>,
    input_size: usize,
    result: Conversion,
    preview_limit: usize,
    conversion_task: Option<Task<()>>,
    _input_sub: Subscription,
}

impl Base64DecoderView {
    pub fn new(
        controller: Entity<AppController>,
        palette: ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_layout(controller, palette, window, cx, false)
    }

    /// Creates a compact, scrollable Base64 editor for the tray quick popup.
    pub(crate) fn new_compact(
        controller: Entity<AppController>,
        palette: ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_layout(controller, palette, window, cx, true)
    }

    fn new_with_layout(
        controller: Entity<AppController>,
        palette: ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
        compact: bool,
    ) -> Self {
        let session = controller.read(cx).base64_session().clone();
        let settings = session.settings;
        let input = cx.new(|cx| {
            let mut ti = TextInput::new(
                TextInputOptions {
                    placeholder: input_placeholder(settings.mode).into(),
                    multiline: true,
                    monospace: true,
                    max_chars: Some(MAX_BASE64_INPUT_CHARS),
                    max_bytes: encode_limit(settings.mode),
                    zeroize_content: true,
                    ..Default::default()
                },
                palette,
                cx,
            );
            ti.set_text(session.raw_input.clone(), cx);
            ti
        });
        let input_sub = cx.subscribe_in(&input, window, |this, _, ev, _, cx| match ev {
            TextInputEvent::Change => {
                let raw = Zeroizing::new(this.input.read(cx).text().to_owned());
                this.apply_raw_input(&raw, cx);
            }
            TextInputEvent::MaxLengthExceeded { .. } => {
                let message = this.limit_message();
                this.toast(message, cx);
            }
            TextInputEvent::Submit => {}
        });
        Self {
            controller,
            input,
            settings,
            compact,
            notice: None,
            input_size: input_size(&session.raw_input, settings.mode),
            result: Conversion::run(&session.raw_input, settings),
            preview_limit: preview_chunk(settings),
            conversion_task: None,
            _input_sub: input_sub,
        }
    }

    pub fn sync_from_controller_session(&mut self, cx: &mut Context<Self>) {
        let controller = self.controller.read(cx);
        let session = controller.base64_session();
        let locked = !controller.status().unlocked;
        if locked {
            self.notice = None;
        }
        // Keep work in flight when returning to an unchanged session. Lock always cancels it.
        if !locked
            && self.settings == session.settings
            && self.input.read(cx).text() == session.raw_input
        {
            return;
        }
        let session = if locked {
            Base64SessionState::default()
        } else {
            session.clone()
        };
        self.settings = session.settings;
        self.input.update(cx, |ti, cx| {
            ti.set_placeholder(input_placeholder(self.settings.mode));
            ti.set_max_bytes(encode_limit(self.settings.mode));
            ti.set_text(session.raw_input.clone(), cx);
        });
        self.schedule_conversion(Zeroizing::new(session.raw_input.clone()), cx);
    }

    #[cfg(test)]
    pub(crate) fn decode_result(&self) -> &Base64DecodeResult {
        match &self.result {
            Conversion::Decoded(result, _) => result,
            _ => &Base64DecodeResult::Empty,
        }
    }

    #[cfg(test)]
    pub(crate) fn encoded_output(&self) -> Option<&str> {
        match &self.result {
            Conversion::Encoded(Ok(text)) => Some(text),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn input_entity(&self) -> Entity<TextInput> {
        self.input.clone()
    }

    pub(crate) fn focus_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn limit_message(&self) -> String {
        match self.settings.mode {
            Base64Mode::Decode => DECODE_LIMIT_MESSAGE.to_owned(),
            Base64Mode::Encode => Base64EncodeError.to_string(),
        }
    }

    fn toast(&mut self, message: String, cx: &mut Context<Self>) {
        if self.compact {
            self.notice = Some(message);
            cx.notify();
        } else {
            self.controller
                .update(cx, |c, cx| c.notify_toast(message, cx));
        }
    }

    fn persist_session(&self, cx: &mut Context<Self>) {
        let session = Base64SessionState {
            raw_input: self.input.read(cx).text().to_owned(),
            settings: self.settings,
        };
        self.controller
            .update(cx, |c, _| c.set_base64_session(session));
    }

    fn apply_raw_input(&mut self, raw: &str, cx: &mut Context<Self>) {
        if !self.controller.read(cx).status().unlocked {
            return;
        }
        self.notice = None;
        let value = match self.settings.mode {
            Base64Mode::Decode => {
                let sanitized = sanitize_base64_input(raw);
                if sanitized.rejected_oversized {
                    self.toast(self.limit_message(), cx);
                    return;
                }
                if sanitized.collapsed_whitespace {
                    self.toast("检测到大量换行，已自动折叠空白字符".to_owned(), cx);
                }
                Zeroizing::new(sanitized.value)
            }
            Base64Mode::Encode => Zeroizing::new(raw.to_owned()),
        };
        if self.input.read(cx).text() != value.as_str() {
            self.input
                .update(cx, |ti, cx| ti.set_text(value.as_str(), cx));
        }
        self.persist_session(cx);
        self.schedule_conversion(value, cx);
    }

    pub(crate) fn set_mode(&mut self, mode: Base64Mode, cx: &mut Context<Self>) {
        if self.settings.mode != mode {
            self.settings.mode = mode;
            self.input.update(cx, |ti, cx| {
                ti.set_placeholder(input_placeholder(mode));
                ti.set_max_bytes(encode_limit(mode));
                cx.notify();
            });
            self.recalculate(cx);
        }
    }

    pub(crate) fn set_alphabet(&mut self, alphabet: Base64Alphabet, cx: &mut Context<Self>) {
        if self.settings.alphabet != alphabet {
            self.settings.alphabet = alphabet;
            self.recalculate(cx);
        }
    }

    pub(crate) fn toggle_padding(&mut self, cx: &mut Context<Self>) {
        self.settings.padded = !self.settings.padded;
        self.recalculate(cx);
    }

    fn recalculate(&mut self, cx: &mut Context<Self>) {
        self.persist_session(cx);
        let raw = Zeroizing::new(self.input.read(cx).text().to_owned());
        self.schedule_conversion(raw, cx);
    }

    fn schedule_conversion(&mut self, value: Zeroizing<String>, cx: &mut Context<Self>) {
        self.conversion_task = None;
        self.result = Conversion::Empty;
        let settings = self.settings;
        self.input_size = input_size(&value, settings.mode);
        self.preview_limit = preview_chunk(settings);
        if value.len() <= DEBOUNCE_THRESHOLD_BYTES
            || (settings.mode == Base64Mode::Encode && value.len() > MAX_BASE64_ENCODE_BYTES)
        {
            self.result = Conversion::run(&value, settings);
        } else {
            self.conversion_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(CONVERSION_DEBOUNCE).await;
                let result = cx
                    .background_executor()
                    .spawn(async move { Conversion::run(&value, settings) })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    view.conversion_task = None;
                    if view.controller.read(cx).status().unlocked {
                        view.result = result;
                    }
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    pub(crate) fn paste_from_clipboard(&mut self, cx: &mut Context<Self>) {
        let core_state = self.controller.read(cx).core_state();
        match core_state.read_clipboard_text() {
            Ok(Some(text)) if !text.is_empty() => {
                let text = Zeroizing::new(text);
                if self.settings.mode == Base64Mode::Encode && text.len() > MAX_BASE64_ENCODE_BYTES
                {
                    self.toast(self.limit_message(), cx);
                } else {
                    self.apply_raw_input(&text, cx);
                }
            }
            Ok(_) => self.toast("剪贴板中没有可粘贴的文本".to_owned(), cx),
            Err(err) => self.toast(format_error_message(&err), cx),
        }
    }

    fn clear_input(&mut self, cx: &mut Context<Self>) {
        self.apply_raw_input("", cx);
    }

    pub(crate) fn copy_full_output(&mut self, cx: &mut Context<Self>) {
        let (text, message) = match &self.result {
            Conversion::Encoded(Ok(text)) => (Cow::Borrowed(text.as_str()), "已复制编码结果"),
            Conversion::Decoded(Base64DecodeResult::Ok(ok), pretty) => (
                match self.settings.output_format {
                    Base64OutputFormat::Hex => Cow::Owned(format_bytes_as_hex(&ok.bytes, None)),
                    Base64OutputFormat::Utf8 => Cow::Borrowed(self.selected_text(&ok.text, pretty)),
                },
                "已复制解码结果",
            ),
            _ => return,
        };
        let copied = self.controller.read(cx).core_state().copy_plain_text(&text);
        if let Cow::Owned(mut formatted_hex) = text {
            formatted_hex.zeroize();
        }
        match copied {
            Ok(()) => self.toast(message.to_owned(), cx),
            Err(err) => self.toast(format_error_message(&err), cx),
        }
    }

    fn selected_text<'a>(&self, text: &'a str, pretty: &'a Option<String>) -> &'a str {
        if self.settings.pretty_json {
            pretty.as_deref().unwrap_or(text)
        } else {
            text
        }
    }
}

impl Render for Base64DecoderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_mode = self.controller.read(cx).settings().theme;
        let palette = ThemePalette::resolve(theme_mode, window.appearance());
        self.input.update(cx, |ti, _| ti.set_palette(palette));

        let view = cx.entity().downgrade();
        let (padding, gap) = if self.compact {
            (8.0, 8.0)
        } else {
            (12.0, 12.0)
        };
        div()
            .id("base64-view-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .overflow_y_scroll()
            .p(px(padding))
            .gap(px(gap))
            .child(md_choice_bar(
                "b64-mode",
                &[(Base64Mode::Decode, "解码"), (Base64Mode::Encode, "编码")],
                self.settings.mode,
                palette,
                move |mode, _, _, cx| {
                    let _ = view.update(cx, |this, cx| this.set_mode(mode, cx));
                },
            ))
            .child(self.render_input_card(palette, cx))
            .child(self.render_options(palette, cx))
            .child(self.render_output_card(palette, cx))
            .when_some(self.notice.clone(), |view, notice| {
                view.child(
                    div()
                        .p(px(if self.compact { 6.0 } else { 8.0 }))
                        .rounded(px(8.0))
                        .bg(palette.primary_container)
                        .text_size(px(11.0))
                        .text_color(palette.on_primary_container)
                        .child(notice),
                )
            })
    }
}

impl Base64DecoderView {
    fn render_input_card(&self, palette: ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let (label, limit, unit) = match self.settings.mode {
            Base64Mode::Decode => ("Base64 输入", MAX_BASE64_INPUT_CHARS, "字符"),
            Base64Mode::Encode => ("UTF-8 原文输入", MAX_BASE64_ENCODE_BYTES, "字节"),
        };
        let badges = div().flex().flex_wrap().gap(px(4.0));
        let badges = match &self.result {
            Conversion::Decoded(Base64DecodeResult::Ok(ok), _) => badges
                .when(ok.is_url_safe, |r| r.child(badge_pill("URL-Safe", palette)))
                .when(ok.is_data_uri, |r| r.child(badge_pill("Data URI", palette)))
                .when(ok.padding_added, |r| {
                    r.child(badge_pill("已补齐 =", palette))
                }),
            _ => badges,
        };
        card(palette, self.compact)
            .child(
                toolbar()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(label))
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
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
                                self.input_size == 0,
                                palette,
                                cx.listener(|this, _, _, cx| this.clear_input(cx)),
                            )),
                    ),
            )
            .child(self.input.clone())
            .child(
                toolbar().child(badges).child(
                    div()
                        .text_size(px(11.0))
                        .text_color(if self.input_size >= (limit * 4) / 5 {
                            palette.warning
                        } else {
                            palette.text_tertiary
                        })
                        .child(format!("{} / {limit} {unit}", self.input_size)),
                ),
            )
    }

    fn render_options(&self, palette: ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        match self.settings.mode {
            Base64Mode::Encode => toolbar()
                .child(md_choice_bar(
                    "b64-alphabet",
                    &[
                        (Base64Alphabet::Standard, "标准 Base64"),
                        (Base64Alphabet::UrlSafe, "Base64URL"),
                    ],
                    self.settings.alphabet,
                    palette,
                    move |alphabet, _, _, cx| {
                        let _ = view.update(cx, |this, cx| this.set_alphabet(alphabet, cx));
                    },
                ))
                .child(md_button(
                    "b64-padding",
                    if self.settings.padded {
                        "保留 = 填充"
                    } else {
                        "省略 = 填充"
                    },
                    ButtonVariant::Secondary,
                    false,
                    palette,
                    cx.listener(|this, _, _, cx| this.toggle_padding(cx)),
                )),
            Base64Mode::Decode => {
                let can_prettify = matches!(&self.result, Conversion::Decoded(_, Some(_)))
                    && self.settings.output_format == Base64OutputFormat::Utf8;
                toolbar()
                    .child(md_choice_bar(
                        "b64-output-format",
                        &[
                            (Base64OutputFormat::Utf8, "UTF-8 文本"),
                            (Base64OutputFormat::Hex, "Hex 十六进制"),
                        ],
                        self.settings.output_format,
                        palette,
                        move |format, _, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.settings.output_format = format;
                                this.preview_limit = preview_chunk(this.settings);
                                this.persist_session(cx);
                                cx.notify();
                            });
                        },
                    ))
                    .when(can_prettify, |row| {
                        row.child(md_button(
                            "b64-json-toggle",
                            if self.settings.pretty_json {
                                "JSON 已美化"
                            } else {
                                "JSON 美化"
                            },
                            if self.settings.pretty_json {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            },
                            false,
                            palette,
                            cx.listener(|this, _, _, cx| {
                                this.settings.pretty_json = !this.settings.pretty_json;
                                this.preview_limit = preview_chunk(this.settings);
                                this.persist_session(cx);
                                cx.notify();
                            }),
                        ))
                    })
            }
        }
    }

    fn render_output_card(
        &self,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if self.conversion_task.is_some() {
            let message = match self.settings.mode {
                Base64Mode::Decode => "正在离线解码大文本…",
                Base64Mode::Encode => "正在离线编码大文本…",
            };
            return card(palette, self.compact)
                .text_color(palette.text_secondary)
                .child(message)
                .into_any_element();
        }
        match &self.result {
            Conversion::Empty | Conversion::Decoded(Base64DecodeResult::Empty, _) => {
                let message = match self.settings.mode {
                    Base64Mode::Decode => "输入或粘贴 Base64 字符串后，将实时显示解码结果",
                    Base64Mode::Encode => "输入或粘贴 UTF-8 原文后，将实时显示编码结果",
                };
                card(palette, self.compact)
                    .text_color(palette.text_tertiary)
                    .text_center()
                    .child(message)
                    .into_any_element()
            }
            Conversion::Encoded(Err(err)) => self.render_error(err.to_string(), None, palette, cx),
            Conversion::Decoded(Base64DecodeResult::Error(err), _) => {
                self.render_error(err.message.clone(), err.error_index, palette, cx)
            }
            Conversion::Encoded(Ok(text)) => self.render_preview(
                text_preview(text, self.preview_limit),
                format!("{} 个字符", text.len()),
                None,
                palette,
                cx,
            ),
            Conversion::Decoded(Base64DecodeResult::Ok(ok), pretty) => {
                let (preview, warning) = match self.settings.output_format {
                    Base64OutputFormat::Hex => (
                        (
                            format_bytes_as_hex(&ok.bytes, Some(self.preview_limit)),
                            ok.bytes.len() > self.preview_limit,
                        ),
                        None,
                    ),
                    Base64OutputFormat::Utf8 => (
                        text_preview(self.selected_text(&ok.text, pretty), self.preview_limit),
                        if ok.has_invalid_utf8 {
                            Some("解码结果包含非 UTF-8 字节，请切换至 Hex 查看原始字节。")
                        } else if ok.has_binary_bytes {
                            Some("解码结果包含控制字符，请切换至 Hex 查看原始字节。")
                        } else {
                            None
                        },
                    ),
                };
                self.render_preview(
                    preview,
                    format!("{} 字节", ok.byte_length),
                    warning,
                    palette,
                    cx,
                )
            }
        }
    }

    fn render_error(
        &self,
        message: String,
        index: Option<usize>,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        card(palette, self.compact)
            .bg(palette.warning_bg)
            .border_color(palette.warning)
            .text_color(palette.warning)
            .child(message)
            .when_some(index, |card, idx| {
                card.child(div().flex().justify_end().child(md_button(
                    "b64-locate-err-btn",
                    "定位错误字符",
                    ButtonVariant::Secondary,
                    false,
                    palette,
                    cx.listener(move |this, _, window, cx| {
                        this.input
                            .update(cx, |ti, cx| ti.select_char_index(idx, window, cx));
                    }),
                )))
            })
            .into_any_element()
    }

    fn render_preview(
        &self,
        (preview, truncated): (String, bool),
        label: String,
        warning: Option<&str>,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        card(palette, self.compact)
            .child(toolbar().child(badge_pill(label, palette)).child(md_button(
                "b64-copy-output-btn",
                "复制结果",
                ButtonVariant::Primary,
                false,
                palette,
                cx.listener(|this, _, _, cx| this.copy_full_output(cx)),
            )))
            .when_some(warning, |card, warning| {
                card.child(
                    div()
                        .p(px(8.0))
                        .rounded(px(8.0))
                        .bg(palette.warning_bg)
                        .text_size(px(12.0))
                        .text_color(palette.warning)
                        .child(warning.to_owned()),
                )
            })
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
                    .whitespace_normal()
                    .child(preview),
            )
            .when(truncated, |card| {
                card.child(
                    toolbar()
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(palette.text_secondary)
                                .child("预览已截断，复制仍包含全部内容"),
                        )
                        .child(md_button(
                            "b64-load-more-btn",
                            "加载更多",
                            ButtonVariant::Secondary,
                            false,
                            palette,
                            cx.listener(|this, _, _, cx| {
                                this.preview_limit += preview_chunk(this.settings);
                                cx.notify();
                            }),
                        )),
                )
            })
            .into_any_element()
    }
}

fn input_placeholder(mode: Base64Mode) -> &'static str {
    match mode {
        Base64Mode::Decode => "输入或粘贴 Base64 / Base64URL / Data URI…",
        Base64Mode::Encode => "输入或粘贴 UTF-8 原文（保留空格和换行）…",
    }
}

fn encode_limit(mode: Base64Mode) -> Option<usize> {
    (mode == Base64Mode::Encode).then_some(MAX_BASE64_ENCODE_BYTES)
}

fn input_size(raw: &str, mode: Base64Mode) -> usize {
    match mode {
        Base64Mode::Decode => raw.chars().count(),
        Base64Mode::Encode => raw.len(),
    }
}

fn preview_chunk(settings: Base64Settings) -> usize {
    if settings.mode == Base64Mode::Decode && settings.output_format == Base64OutputFormat::Hex {
        HEX_PREVIEW_CHUNK_BYTES
    } else {
        TEXT_PREVIEW_CHUNK_CHARS
    }
}

fn text_preview(text: &str, limit: usize) -> (String, bool) {
    let end = text.char_indices().nth(limit).map(|(index, _)| index);
    (text[..end.unwrap_or(text.len())].to_owned(), end.is_some())
}

fn card(palette: ThemePalette, compact: bool) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(if compact { 6.0 } else { 8.0 }))
        .p(px(if compact { 8.0 } else { 12.0 }))
        .rounded(px(12.0))
        .bg(palette.surface)
        .border_1()
        .border_color(palette.divider)
        .text_size(px(13.0))
        .text_color(palette.text_primary)
}

fn toolbar() -> gpui::Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(6.0))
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
