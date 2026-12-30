use std::ops::Range;

use gpui::{
    div, fill, point, prelude::*, px, relative, size, App, Bounds, ClipboardItem, Context,
    CursorStyle, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, GlobalElementId, Hsla, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style,
    TextRun, UTF16Selection, UnderlineStyle, Window,
};
use unicode_segmentation::UnicodeSegmentation;
use zeroize::{Zeroize, Zeroizing};

use crate::actions::{
    InputBackspace, InputCopy, InputCut, InputDelete, InputEnd, InputHome, InputLeft, InputPaste,
    InputRight, InputSelectAll, InputSelectLeft, InputSelectRight, InputSubmit,
};
use crate::theme::ThemePalette;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextInputEvent {
    Change,
    Submit,
    MaxLengthExceeded { limit: usize },
}

#[derive(Debug, Clone, Default)]
pub struct TextInputOptions {
    pub placeholder: SharedString,
    pub masked: bool,
    pub sensitive: bool,
    /// Wipe stored text on replacement and drop without disabling clipboard shortcuts.
    pub zeroize_content: bool,
    pub multiline: bool,
    pub monospace: bool,
    pub max_chars: Option<usize>,
    pub max_bytes: Option<usize>,
}

/// Pure-GPUI MD3 text input with full `EntityInputHandler` IME support, CJK grapheme navigation,
/// mouse & keyboard selection, password masking, multiline mode, and `zeroize` hygiene for
/// sensitive fields (master passwords, Base32 secrets, backup passphrases).
pub struct TextInput {
    focus_handle: FocusHandle,
    content: String,
    options: TextInputOptions,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    palette: ThemePalette,
    scroll_offset_x: Pixels,
}

impl Drop for TextInput {
    fn drop(&mut self) {
        if self.options.sensitive || self.options.zeroize_content {
            self.content.zeroize();
        }
    }
}

impl EventEmitter<TextInputEvent> for TextInput {}

impl TextInput {
    pub fn new(options: TextInputOptions, palette: ThemePalette, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: String::new(),
            options,
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
            palette,
            scroll_offset_x: px(0.0),
        }
    }

    pub fn set_palette(&mut self, palette: ThemePalette) {
        self.palette = palette;
    }

    pub fn set_placeholder(&mut self, placeholder: impl Into<SharedString>) {
        self.options.placeholder = placeholder.into();
    }

    pub fn set_max_bytes(&mut self, limit: Option<usize>) {
        self.options.max_bytes = limit;
    }

    fn exceeded_limit(&self, range: &Range<usize>, inserted: &str) -> Option<usize> {
        let removed = &self.content[range.clone()];
        if let Some(limit) = self.options.max_bytes {
            let next = self.content.len() - removed.len() + inserted.len();
            if next > limit && next >= self.content.len() {
                return Some(limit);
            }
        }
        self.options.max_chars.filter(|&limit| {
            self.content.chars().count() - removed.chars().count() + inserted.chars().count()
                > limit
        })
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
    }

    pub fn is_composing(&self) -> bool {
        self.marked_range.is_some()
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        if self.options.sensitive || self.options.zeroize_content {
            self.content.zeroize();
        }
        self.content = text.into();
        let end = self.content.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        self.last_layout = None;
        self.scroll_offset_x = px(0.0);
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.options.sensitive || self.options.zeroize_content {
            self.content.zeroize();
        }
        self.content.clear();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        self.last_layout = None;
        self.scroll_offset_x = px(0.0);
        cx.emit(TextInputEvent::Change);
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus_handle.focus(window, cx);
    }

    /// Selects the single Unicode character at 0-based `char_idx` (used by Base64 error locator).
    pub fn select_char_index(
        &mut self,
        char_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut iter = self.content.char_indices();
        if let Some((start, ch)) = iter.nth(char_idx) {
            let end = start + ch.len_utf8();
            self.selected_range = start..end;
            self.selection_reversed = false;
            self.marked_range = None;
            self.focus_handle.focus(window, cx);
            window.notify_text_selection_changed(&self.focus_handle);
            cx.notify();
        }
    }

    fn display_text_and_map(&self) -> (SharedString, bool) {
        if self.content.is_empty() {
            return (self.options.placeholder.clone(), true);
        }
        if self.options.masked {
            let count = self.content.chars().count();
            return (SharedString::from("•".repeat(count)), false);
        }
        if self.options.multiline {
            // Single-line renderer displays newlines as visible space separator in compact field
            return (
                SharedString::from(self.content.replace(['\r', '\n'], " ")),
                false,
            );
        }
        (SharedString::from(self.content.clone()), false)
    }

    /// Converts a byte index in `self.content` to a byte index in the rendered display text.
    fn content_to_display_offset(&self, byte_offset: usize) -> usize {
        let clamped = self.clamp_to_char_boundary(byte_offset);
        if self.options.masked {
            let chars_before = self.content[..clamped].chars().count();
            chars_before * '•'.len_utf8()
        } else if self.options.multiline {
            // Each '\r' or '\n' (1 byte) is replaced with ' ' (1 byte), so byte lengths match!
            clamped
        } else {
            clamped
        }
    }

    /// Converts a byte index in the rendered display text back to a byte index in `self.content`.
    fn display_to_content_offset(&self, display_offset: usize) -> usize {
        if self.options.masked {
            let bullet_len = '•'.len_utf8();
            let char_idx = display_offset / bullet_len;
            self.content
                .char_indices()
                .nth(char_idx)
                .map(|(i, _)| i)
                .unwrap_or(self.content.len())
        } else {
            self.clamp_to_char_boundary(display_offset)
        }
    }

    fn clamp_to_char_boundary(&self, idx: usize) -> usize {
        let mut i = idx.min(self.content.len());
        while i > 0 && !self.content.is_char_boundary(i) {
            i -= 1;
        }
        i
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        let a = self.offset_from_utf16(range_utf16.start);
        let b = self.offset_from_utf16(range_utf16.end);
        a.min(b)..a.max(b)
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        let clamped = self.clamp_to_char_boundary(offset);
        self.selected_range = clamped..clamped;
        self.selection_reversed = false;
        self.marked_range = None;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        let clamped = self.clamp_to_char_boundary(offset);
        self.marked_range = None;
        if self.selection_reversed {
            self.selected_range.start = clamped;
        } else {
            self.selected_range.end = clamped;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        let local_x = position.x - bounds.left() + self.scroll_offset_x;
        let display_idx = line.closest_index_for_x(local_x.max(px(0.0)));
        self.display_to_content_offset(display_idx)
    }

    fn on_left(&mut self, _: &InputLeft, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx);
        }
    }

    fn on_right(&mut self, _: &InputRight, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx);
        }
    }

    fn on_select_left(&mut self, _: &InputSelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }

    fn on_select_right(
        &mut self,
        _: &InputSelectRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
    }

    fn on_select_all(&mut self, _: &InputSelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx);
    }

    fn on_home(&mut self, _: &InputHome, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    fn on_end(&mut self, _: &InputEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), window, cx);
    }

    fn on_backspace(&mut self, _: &InputBackspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            if prev == self.cursor_offset() {
                return;
            }
            self.select_to(prev, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn on_delete(&mut self, _: &InputDelete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if next == self.cursor_offset() {
                return;
            }
            self.select_to(next, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn on_copy(&mut self, _: &InputCopy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.options.masked && !self.options.sensitive && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn on_cut(&mut self, _: &InputCut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            if !self.options.masked && !self.options.sensitive {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    self.content[self.selected_range.clone()].to_string(),
                ));
            }
            self.marked_range = None;
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn paste_from_clipboard_for_test(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.on_paste(&InputPaste, window, cx);
    }

    fn on_paste(&mut self, _: &InputPaste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .map(Zeroizing::new)
        {
            let inserted = Zeroizing::new(if self.options.multiline {
                (*text).clone()
            } else {
                text.replace(['\r', '\n'], " ")
            });
            self.replace_text_in_range(None, &inserted, window, cx);
        }
    }

    fn on_submit(&mut self, _: &InputSubmit, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing() {
            return;
        }
        if self.options.multiline {
            self.replace_text_in_range(None, "\n", window, cx);
        } else {
            cx.emit(TextInputEvent::Submit);
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_selecting = true;
        self.focus_handle.focus(window, cx);
        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), window, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            if event.pressed_button == Some(MouseButton::Left) {
                self.select_to(self.index_for_mouse_position(event.position), window, cx);
            } else {
                self.is_selecting = false;
            }
        }
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        if self.options.masked {
            // Never expose plaintext passwords/passphrases to OS IME or accessibility queries
            let char_len = self.content[range].chars().count();
            return Some("•".repeat(char_len));
        }
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());

        let sanitized = Zeroizing::new(if self.options.multiline {
            new_text.to_string()
        } else {
            new_text.replace(['\r', '\n'], "")
        });

        if let Some(limit) = self.exceeded_limit(&range, &sanitized) {
            cx.emit(TextInputEvent::MaxLengthExceeded { limit });
            return;
        }

        let mut next = String::with_capacity(self.content.len() + sanitized.len());
        next.push_str(&self.content[..range.start]);
        next.push_str(&sanitized);
        next.push_str(&self.content[range.end..]);

        if self.options.sensitive || self.options.zeroize_content {
            self.content.zeroize();
        }
        self.content = next;
        let new_cursor = range.start + sanitized.len();
        self.selected_range = new_cursor..new_cursor;
        self.selection_reversed = false;
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(TextInputEvent::Change);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());

        let sanitized = Zeroizing::new(if self.options.multiline {
            new_text.to_string()
        } else {
            new_text.replace(['\r', '\n'], "")
        });

        if let Some(limit) = self.exceeded_limit(&range, &sanitized) {
            cx.emit(TextInputEvent::MaxLengthExceeded { limit });
            return;
        }

        let mut next = String::with_capacity(self.content.len() + sanitized.len());
        next.push_str(&self.content[..range.start]);
        next.push_str(&sanitized);
        next.push_str(&self.content[range.end..]);
        if self.options.sensitive || self.options.zeroize_content {
            self.content.zeroize();
        }
        self.content = next;

        if !sanitized.is_empty() {
            self.marked_range = Some(range.start..range.start + sanitized.len());
        } else {
            self.marked_range = None;
        }
        let insertion_start_utf16 = self.offset_to_utf16(range.start);
        let inserted_len_utf16 = sanitized.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|sel| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + sel.start.min(inserted_len_utf16)
                        ..insertion_start_utf16 + sel.end.min(inserted_len_utf16)),
                )
            })
            .unwrap_or_else(|| range.start + sanitized.len()..range.start + sanitized.len());
        self.selection_reversed = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(TextInputEvent::Change);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let disp_start = self.content_to_display_offset(range.start);
        let disp_end = self.content_to_display_offset(range.end);
        Some(Bounds::from_corners(
            point(
                bounds.left() + last_layout.x_for_index(disp_start) - self.scroll_offset_x,
                bounds.top(),
            ),
            point(
                bounds.left() + last_layout.x_for_index(disp_end) - self.scroll_offset_x,
                bounds.bottom(),
            ),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;
        let disp_idx =
            last_layout.closest_index_for_x((line_point.x + self.scroll_offset_x).max(px(0.0)));
        let utf8_idx = self.display_to_content_offset(disp_idx);
        Some(self.offset_to_utf16(utf8_idx))
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

struct TextElement {
    input: Entity<TextInput>,
    placeholder_color: Hsla,
    selection_color: Hsla,
    cursor_color: Hsla,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    scroll_offset_x: Pixels,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let (display_text, is_placeholder) = input.display_text_and_map();
        let selected_range = input.selected_range.clone();
        let cursor_byte = input.cursor_offset();
        let style = window.text_style();
        let text_color = if is_placeholder {
            self.placeholder_color
        } else {
            style.color
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };

        let runs = if !is_placeholder {
            if let Some(marked) = input.marked_range.as_ref() {
                let m_start = input
                    .content_to_display_offset(marked.start)
                    .min(display_text.len());
                let m_end = input
                    .content_to_display_offset(marked.end)
                    .min(display_text.len());
                vec![
                    TextRun {
                        len: m_start,
                        ..run.clone()
                    },
                    TextRun {
                        len: m_end.saturating_sub(m_start),
                        underline: Some(UnderlineStyle {
                            color: Some(run.color),
                            thickness: px(1.0),
                            wavy: false,
                        }),
                        ..run.clone()
                    },
                    TextRun {
                        len: display_text.len().saturating_sub(m_end),
                        ..run
                    },
                ]
                .into_iter()
                .filter(|r| r.len > 0)
                .collect()
            } else {
                vec![run]
            }
        } else {
            vec![run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let disp_cursor = if is_placeholder {
            0
        } else {
            input.content_to_display_offset(cursor_byte)
        };
        let cursor_x = line.x_for_index(disp_cursor);

        // Keep cursor visible horizontally inside `bounds.size.width`
        let mut scroll_offset_x = input.scroll_offset_x;
        let visible_width = (bounds.size.width - px(4.0)).max(px(1.0));
        if cursor_x < scroll_offset_x {
            scroll_offset_x = cursor_x;
        } else if cursor_x > scroll_offset_x + visible_width {
            scroll_offset_x = cursor_x - visible_width;
        }
        if is_placeholder {
            scroll_offset_x = px(0.0);
        }

        let (selection, cursor) = if selected_range.is_empty() || is_placeholder {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + cursor_x - scroll_offset_x, bounds.top()),
                        size(px(1.5), bounds.bottom() - bounds.top()),
                    ),
                    self.cursor_color,
                )),
            )
        } else {
            let sel_start = input.content_to_display_offset(selected_range.start);
            let sel_end = input.content_to_display_offset(selected_range.end);
            let left = (bounds.left() + line.x_for_index(sel_start) - scroll_offset_x)
                .clamp(bounds.left(), bounds.right());
            let right = (bounds.left() + line.x_for_index(sel_end) - scroll_offset_x)
                .clamp(bounds.left(), bounds.right());
            (
                Some(fill(
                    Bounds::from_corners(point(left, bounds.top()), point(right, bounds.bottom())),
                    self.selection_color,
                )),
                None,
            )
        };

        PrepaintState {
            line: Some(line),
            cursor,
            selection,
            scroll_offset_x,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );

        let scroll_offset_x = prepaint.scroll_offset_x;
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }
        let line = prepaint.line.take().unwrap();
        let _ = line.paint(
            point(bounds.origin.x - scroll_offset_x, bounds.origin.y),
            window.line_height(),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        );

        if focus_handle.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        }

        self.input.update(cx, |input, _cx| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll_offset_x = scroll_offset_x;
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let border_color = if focused {
            self.palette.primary
        } else {
            self.palette.border
        };

        let mut container = div()
            .flex()
            .items_center()
            .w_full()
            .min_h(if self.options.multiline {
                px(68.0)
            } else {
                px(36.0)
            })
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(8.0))
            .bg(self.palette.surface)
            .border_1()
            .border_color(border_color)
            .text_size(px(13.0))
            .line_height(px(20.0))
            .text_color(self.palette.text_primary)
            .overflow_hidden()
            .key_context("TextInput")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::on_backspace))
            .on_action(cx.listener(Self::on_delete))
            .on_action(cx.listener(Self::on_left))
            .on_action(cx.listener(Self::on_right))
            .on_action(cx.listener(Self::on_select_left))
            .on_action(cx.listener(Self::on_select_right))
            .on_action(cx.listener(Self::on_select_all))
            .on_action(cx.listener(Self::on_home))
            .on_action(cx.listener(Self::on_end))
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_cut))
            .on_action(cx.listener(Self::on_paste))
            .on_action(cx.listener(Self::on_submit))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move));

        if self.options.monospace {
            container = container.font_family("monospace");
        }

        container.child(TextElement {
            input: cx.entity(),
            placeholder_color: self.palette.text_tertiary,
            selection_color: self.palette.selection_fill,
            cursor_color: self.palette.primary,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn text_input_supports_ascii_cjk_selection_masking_and_clear(cx: &mut TestAppContext) {
        let palette = ThemePalette::light();
        let (input, visual_cx) = cx.add_window_view(|_window, cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "输入内容".into(),
                    masked: false,
                    sensitive: true,
                    zeroize_content: false,
                    multiline: false,
                    monospace: false,
                    max_chars: None,
                    max_bytes: None,
                },
                palette,
                cx,
            )
        });

        visual_cx.update(|window, app| {
            input.update(app, |ti, cx| {
                ti.replace_text_in_range(None, "你好GitHub", window, cx);
                assert_eq!(ti.text(), "你好GitHub");
                ti.on_backspace(&InputBackspace, window, cx);
                assert_eq!(ti.text(), "你好GitHu");
                ti.select_char_index(1, window, cx);
                ti.replace_text_in_range(None, "啊", window, cx);
                assert_eq!(ti.text(), "你啊GitHu");
                ti.clear(cx);
                assert!(ti.is_empty());
            });
        });
    }

    #[gpui::test]
    fn masked_password_input_renders_bullets_and_blocks_copy(cx: &mut TestAppContext) {
        let palette = ThemePalette::dark();
        let (input, visual_cx) = cx.add_window_view(|_window, cx| {
            TextInput::new(
                TextInputOptions {
                    placeholder: "主密码".into(),
                    masked: true,
                    sensitive: true,
                    ..Default::default()
                },
                palette,
                cx,
            )
        });

        visual_cx.update(|window, app| {
            input.update(app, |ti, cx| {
                ti.replace_text_in_range(None, "s3cr3t", window, cx);
                let (disp, is_placeholder) = ti.display_text_and_map();
                assert!(!is_placeholder);
                assert_eq!(disp.as_ref(), "••••••");
                ti.on_select_all(&InputSelectAll, window, cx);
                ti.on_copy(&InputCopy, window, cx);
                // Masked inputs must never copy plaintext secret to clipboard
                assert!(cx.read_from_clipboard().is_none());
                // EntityInputHandler::text_for_range must never leak plaintext for masked inputs
                let mut adjusted = None;
                let ime_text = ti.text_for_range(0..6, &mut adjusted, window, cx);
                assert_eq!(ime_text.as_deref(), Some("••••••"));
                // Reversed UTF-16 range must normalize safely without panicking
                let rev_range = Range { start: 4, end: 1 };
                let reversed = ti.text_for_range(rev_range, &mut adjusted, window, cx);
                assert_eq!(reversed.as_deref(), Some("•••"));
            });
        });
    }

    #[gpui::test]
    fn text_input_emits_max_length_exceeded_on_oversized_paste(cx: &mut TestAppContext) {
        use std::cell::Cell;
        use std::rc::Rc;

        let exceeded = Rc::new(Cell::new(None));
        let palette = ThemePalette::light();
        let (input, visual_cx) = cx.add_window_view(|_window, cx| {
            TextInput::new(
                TextInputOptions {
                    max_chars: Some(4),
                    ..Default::default()
                },
                palette,
                cx,
            )
        });

        let exceeded_clone = Rc::clone(&exceeded);
        let _sub = visual_cx.update(|_window, app| {
            app.subscribe(&input, move |_, ev: &TextInputEvent, _| {
                if let TextInputEvent::MaxLengthExceeded { limit } = *ev {
                    exceeded_clone.set(Some(limit));
                }
            })
        });

        visual_cx.update(|window, app| {
            app.write_to_clipboard(ClipboardItem::new_string("12345".into()));
            input.update(app, |ti, cx| {
                ti.on_paste(&InputPaste, window, cx);
                assert!(ti.is_empty());
            });
        });
        assert_eq!(exceeded.get(), Some(4));
    }
}
