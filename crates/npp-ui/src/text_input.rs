//! Minimal single-line text input entity used by the find/replace and
//! go-to-line dialogs.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, Focusable, Font, GlobalElementId, Hsla,
    InspectorElementId, IntoElement, LayoutId, PaintQuad, ParentElement, Pixels, Point, Render,
    ShapedLine, SharedString, Style, Styled, TextAlign, TextRun, UTF16Selection, Window, actions,
    div, fill, point, prelude::*, px, relative, rgb, size,
};

use crate::theme;

actions!(
    text_input,
    [
        InputBackspace,
        InputDelete,
        InputLeft,
        InputRight,
        InputHome,
        InputEnd,
        InputSelectAll,
        InputCopy,
        InputCut,
        InputPaste,
    ]
);

pub const INPUT_FONT_SIZE: f32 = 13.0;
pub const INPUT_HEIGHT: f32 = 22.0;

pub struct TextInput {
    focus_handle: FocusHandle,
    value: String,
    cursor: usize,
    anchor: usize,
    placeholder: SharedString,
    last_bounds: Option<Bounds<Pixels>>,
    last_char_width: Pixels,
    /// Character range of the active IME composition text.
    marked_range: Option<Range<usize>>,
    /// True while the primary mouse button is held for text selection.
    selecting: bool,
    /// Use the monospaced UI font (Find dialog option).
    monospace: bool,
    /// Render bullets instead of the real characters (passwords/passphrases).
    masked: bool,
}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            value: String::new(),
            cursor: 0,
            anchor: 0,
            placeholder: placeholder.into(),
            last_bounds: None,
            last_char_width: px(8.0),
            marked_range: None,
            selecting: false,
            monospace: true,
            masked: false,
        }
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    /// Replace the placeholder shown while the input is empty.
    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let placeholder = placeholder.into();
        if self.placeholder != placeholder {
            self.placeholder = placeholder;
            cx.notify();
        }
    }

    pub fn set_value(&mut self, value: impl Into<String>, cx: &mut Context<Self>) {
        self.value = value.into();
        self.cursor = self.value.chars().count();
        self.anchor = self.cursor;
        self.marked_range = None;
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.set_value(String::new(), cx);
    }

    /// Toggle between the monospaced and proportional UI font.
    pub fn set_monospace(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.monospace != on {
            self.monospace = on;
            cx.notify();
        }
    }

    /// Mask the displayed characters while keeping the real value intact.
    pub fn set_masked(&mut self, masked: bool, cx: &mut Context<Self>) {
        if self.masked != masked {
            self.masked = masked;
            cx.notify();
        }
    }

    /// Text shown in the input, with one bullet per real character when masked.
    fn display_text(&self) -> String {
        if self.masked {
            "\u{2022}".repeat(self.value.chars().count())
        } else {
            self.value.clone()
        }
    }

    fn input_font(&self) -> Font {
        if self.monospace {
            crate::fonts::mono_font()
        } else {
            crate::fonts::ui_font()
        }
    }

    fn selection(&self) -> (usize, usize) {
        if self.anchor <= self.cursor {
            (self.anchor, self.cursor)
        } else {
            (self.cursor, self.anchor)
        }
    }

    fn clamp_cursor(&mut self) {
        let len = self.value.chars().count();
        self.cursor = self.cursor.min(len);
        self.anchor = self.anchor.min(len);
    }

    fn replace_chars(&mut self, start: usize, end: usize, text: &str) {
        let len = self.value.chars().count();
        let start = start.min(len);
        let end = end.min(len).max(start);
        let byte_start = char_to_byte(&self.value, start);
        let byte_end = char_to_byte(&self.value, end);
        let clean: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
        self.value.replace_range(byte_start..byte_end, &clean);
        self.cursor = start + clean.chars().count();
        self.anchor = self.cursor;
    }

    fn on_backspace(&mut self, _: &InputBackspace, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        let (start, end) = self.selection();
        if start != end {
            self.replace_chars(start, end, "");
        } else if self.cursor > 0 {
            self.replace_chars(self.cursor - 1, self.cursor, "");
        }
        self.changed(window, cx);
    }

    fn on_delete(&mut self, _: &InputDelete, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        let (start, end) = self.selection();
        if start != end {
            self.replace_chars(start, end, "");
        } else if self.cursor < self.value.chars().count() {
            self.replace_chars(self.cursor, self.cursor + 1, "");
        }
        self.changed(window, cx);
    }

    fn on_left(&mut self, _: &InputLeft, _window: &mut Window, cx: &mut Context<Self>) {
        let (start, end) = self.selection();
        self.cursor = if start != end {
            start
        } else {
            self.cursor.saturating_sub(1)
        };
        self.anchor = self.cursor;
        cx.notify();
    }

    fn on_right(&mut self, _: &InputRight, _window: &mut Window, cx: &mut Context<Self>) {
        let (start, end) = self.selection();
        let len = self.value.chars().count();
        self.cursor = if start != end {
            end
        } else {
            (self.cursor + 1).min(len)
        };
        self.anchor = self.cursor;
        cx.notify();
    }

    fn on_home(&mut self, _: &InputHome, _window: &mut Window, cx: &mut Context<Self>) {
        self.cursor = 0;
        self.anchor = 0;
        cx.notify();
    }

    fn on_end(&mut self, _: &InputEnd, _window: &mut Window, cx: &mut Context<Self>) {
        self.cursor = self.value.chars().count();
        self.anchor = self.cursor;
        cx.notify();
    }

    fn on_select_all(&mut self, _: &InputSelectAll, _window: &mut Window, cx: &mut Context<Self>) {
        self.anchor = 0;
        self.cursor = self.value.chars().count();
        cx.notify();
    }

    fn on_copy(&mut self, _: &InputCopy, _window: &mut Window, cx: &mut Context<Self>) {
        let (start, end) = self.selection();
        if start != end {
            let text = self
                .value
                .chars()
                .skip(start)
                .take(end - start)
                .collect::<String>();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn on_cut(&mut self, _: &InputCut, window: &mut Window, cx: &mut Context<Self>) {
        let (start, end) = self.selection();
        if start != end {
            let text = self
                .value
                .chars()
                .skip(start)
                .take(end - start)
                .collect::<String>();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.marked_range = None;
            self.replace_chars(start, end, "");
            self.changed(window, cx);
        }
    }

    fn on_paste(&mut self, _: &InputPaste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let (start, end) = self.selection();
            self.marked_range = None;
            self.replace_chars(start, end, &text);
            self.changed(window, cx);
        }
    }

    /// Fallback for platforms where modified keys are routed to character
    /// input instead of key bindings (notably Ctrl+V on Windows).
    fn on_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modifiers = event.keystroke.modifiers;
        let primary = modifiers.secondary(cx);
        if !primary || modifiers.alt || modifiers.shift {
            return;
        }
        match event.keystroke.key.to_ascii_lowercase().as_str() {
            "v" => {
                self.on_paste(&InputPaste, window, cx);
                cx.stop_propagation();
            }
            "c" => {
                self.on_copy(&InputCopy, window, cx);
                cx.stop_propagation();
            }
            "x" => {
                self.on_cut(&InputCut, window, cx);
                cx.stop_propagation();
            }
            "a" => {
                self.on_select_all(&InputSelectAll, window, cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    fn set_cursor_from_point(
        &mut self,
        position: Point<Pixels>,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(utf16_idx) = self.character_index_for_point(position, window, cx) {
            let idx = utf16_to_char(&self.value, utf16_idx);
            self.cursor = idx;
            if !extend {
                self.anchor = idx;
            }
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        self.set_cursor_from_point(event.position, event.modifiers.shift, window, cx);
        self.selecting = true;
        cx.notify();
    }

    fn on_mouse_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selecting {
            return;
        }
        self.set_cursor_from_point(event.position, true, window, cx);
        cx.notify();
    }

    fn on_mouse_up(
        &mut self,
        _: &gpui::MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selecting = false;
        cx.notify();
    }

    fn on_mouse_up_out(
        &mut self,
        _: &gpui::MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selecting {
            self.selecting = false;
            cx.notify();
        }
    }

    fn changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.clamp_cursor();
        window.notify_text_input_changed(&self.focus_handle);
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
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
        let start = utf16_to_char(&self.value, range_utf16.start);
        let end = utf16_to_char(&self.value, range_utf16.end);
        let actual = char_to_utf16(&self.value, start)..char_to_utf16(&self.value, end);
        actual_range.replace(actual);
        Some(self.value.chars().skip(start).take(end - start).collect())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let (start, end) = self.selection();
        Some(UTF16Selection {
            range: char_to_utf16(&self.value, start)..char_to_utf16(&self.value, end),
            reversed: self.anchor > self.cursor,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = utf16_to_char(&self.value, range_utf16.start);
        let end = utf16_to_char(&self.value, range_utf16.end);
        self.anchor = start;
        self.cursor = end;
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.value.chars().map(char::len_utf16).sum())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|r| char_to_utf16(&self.value, r.start)..char_to_utf16(&self.value, r.end))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.marked_range.take().is_some() {
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (start, end) = if let Some(range) = range_utf16 {
            (
                utf16_to_char(&self.value, range.start),
                utf16_to_char(&self.value, range.end),
            )
        } else if let Some(marked) = self.marked_range.clone() {
            (marked.start, marked.end)
        } else {
            self.selection()
        };
        self.marked_range = None;
        self.replace_chars(start, end, new_text);
        self.changed(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (start, end) = if let Some(range) = range_utf16 {
            (
                utf16_to_char(&self.value, range.start),
                utf16_to_char(&self.value, range.end),
            )
        } else if let Some(marked) = self.marked_range.clone() {
            (marked.start, marked.end)
        } else {
            self.selection()
        };
        let clean = strip_line_breaks(new_text);
        self.replace_chars(start, end, &clean);
        let inserted_chars = clean.chars().count();
        self.marked_range = if inserted_chars > 0 {
            Some(start..start + inserted_chars)
        } else {
            None
        };
        if let Some(sel) = new_selected_range_utf16 {
            let s = start + utf16_to_char(&clean, sel.start);
            let e = start + utf16_to_char(&clean, sel.end);
            self.anchor = s.min(self.value.chars().count());
            self.cursor = e.min(self.value.chars().count());
        }
        self.changed(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _bounds: Bounds<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_bounds = self.last_bounds?;
        let start = utf16_to_char(&self.value, range_utf16.start);
        let end = utf16_to_char(&self.value, range_utf16.end);
        let font = self.input_font();
        let displayed = self.display_text();
        let shaped = shape_input(&displayed, &font, rgb(theme::text()).into(), window);
        let b1 = char_to_byte(&displayed, start);
        let b2 = char_to_byte(&displayed, end);
        let x1 = last_bounds.left() + px(4.0) + shaped.x_for_index(b1);
        let x2 = last_bounds.left() + px(4.0) + shaped.x_for_index(b2);
        Some(Bounds::new(
            point(x1, last_bounds.top()),
            size((x2 - x1).max(px(1.0)), last_bounds.size.height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.last_bounds?;
        let rel_x = position.x - bounds.left() - px(4.0);
        if self.value.is_empty() || rel_x <= px(0.0) {
            return Some(0);
        }
        let font = self.input_font();
        let displayed = self.display_text();
        let shaped = shape_input(&displayed, &font, rgb(theme::text()).into(), window);
        let byte_idx = shaped.closest_index_for_x(rel_x);
        let char_idx = displayed
            .get(..byte_idx.min(displayed.len()))
            .map(|s| s.chars().count())
            .unwrap_or(0);
        Some(char_to_utf16(&self.value, char_idx))
    }
}

impl Render for TextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("TextInput")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .size_full()
            .overflow_hidden()
            .bg(rgb(theme::surface()))
            .text_color(rgb(theme::text()))
            .on_action(cx.listener(Self::on_backspace))
            .on_action(cx.listener(Self::on_delete))
            .on_action(cx.listener(Self::on_left))
            .on_action(cx.listener(Self::on_right))
            .on_action(cx.listener(Self::on_home))
            .on_action(cx.listener(Self::on_end))
            .on_action(cx.listener(Self::on_select_all))
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_cut))
            .on_action(cx.listener(Self::on_paste))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(Self::on_mouse_up_out))
            .child(InputElement { view: cx.entity() })
    }
}

struct InputElement {
    view: Entity<TextInput>,
}

struct InputPrepaint {
    text: Option<ShapedLine>,
    selection: Option<PaintQuad>,
    cursor: Option<PaintQuad>,
    focus_handle: FocusHandle,
    char_width: Pixels,
}

impl Element for InputElement {
    type RequestLayoutState = ();
    type PrepaintState = InputPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let view = self.view.read(cx);
        let editor_font: Font = view.input_font();
        let measure = shape_input(
            "MMMMMMMMMM",
            &editor_font,
            rgb(theme::text()).into(),
            window,
        );
        let char_width = measure.width() / 10.0;
        let text_color: Hsla = rgb(theme::text()).into();
        let placeholder_color: Hsla = rgb(theme::text_muted()).into();

        let (start, end) = view.selection();
        let value_len = view.value.chars().count();
        let cursor = view.cursor.min(value_len);
        let displayed = view.display_text();

        let (shaped, text_x) = if view.value.is_empty() {
            let shaped = shape_input(&view.placeholder, &editor_font, placeholder_color, window);
            (shaped, bounds.left() + px(4.0))
        } else {
            let shaped = shape_input(&displayed, &editor_font, text_color, window);
            (shaped, bounds.left() + px(4.0))
        };

        let mut selection = None;
        if start != end && !view.value.is_empty() {
            let b1 = char_to_byte(&displayed, start);
            let b2 = char_to_byte(&displayed, end);
            let x1 = text_x + shaped.x_for_index(b1);
            let x2 = text_x + shaped.x_for_index(b2);
            selection = Some(fill(
                Bounds::new(
                    point(x1, bounds.top() + px(2.0)),
                    size(x2 - x1, bounds.size.height - px(4.0)),
                ),
                gpui::rgba(theme::selection()),
            ));
        }
        let cursor_quad = if view.focus_handle.is_focused(window) {
            let byte = char_to_byte(&displayed, cursor);
            let x = text_x + shaped.x_for_index(byte);
            Some(fill(
                Bounds::new(
                    point(x, bounds.top() + px(2.0)),
                    size(px(1.5), bounds.size.height - px(4.0)),
                ),
                rgb(theme::cursor()),
            ))
        } else {
            None
        };

        InputPrepaint {
            text: Some(shaped),
            selection,
            cursor: cursor_quad,
            focus_handle: view.focus_handle.clone(),
            char_width,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.handle_input(
            &prepaint.focus_handle,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );
        if let Some(sel) = prepaint.selection.take() {
            window.paint_quad(sel);
        }
        if let Some(line) = prepaint.text.take() {
            let _ = line.paint(
                point(bounds.left() + px(4.0), bounds.top()),
                bounds.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        if let Some(cursor) = prepaint.cursor.take() {
            window.paint_quad(cursor);
        }
        let char_width = prepaint.char_width;
        self.view.update(cx, |view, _cx| {
            view.last_bounds = Some(bounds);
            view.last_char_width = char_width;
        });
    }
}

fn shape_input(text: &str, font: &Font, color: Hsla, window: &mut Window) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let runs: &[TextRun] = if text.is_empty() {
        &[]
    } else {
        std::slice::from_ref(&run)
    };
    window.text_system().shape_line(
        SharedString::from(text.to_owned()),
        px(INPUT_FONT_SIZE),
        runs,
        None,
    )
}

/// Remove line breaks so a single-line input never holds multi-line text.
fn strip_line_breaks(text: &str) -> String {
    text.chars().filter(|c| *c != '\n' && *c != '\r').collect()
}

fn char_to_byte(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(text.len())
}

fn char_to_utf16(text: &str, char_idx: usize) -> usize {
    text.chars().take(char_idx).map(char::len_utf16).sum()
}

fn utf16_to_char(text: &str, utf16_idx: usize) -> usize {
    let mut utf16 = 0;
    for (i, ch) in text.chars().enumerate() {
        if utf16 >= utf16_idx {
            return i;
        }
        utf16 += ch.len_utf16();
    }
    text.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_line_breaks_from_composition_text() {
        assert_eq!(strip_line_breaks("ab\r\nc\nd"), "abcd");
        assert_eq!(strip_line_breaks("漢字"), "漢字");
    }

    #[test]
    fn utf16_and_char_offsets_round_trip_with_surrogate_pairs() {
        let text = "a漢😀b";
        let total_utf16: usize = text.chars().map(char::len_utf16).sum();
        assert_eq!(total_utf16, 5);
        for (char_idx, (byte_idx, _)) in text.char_indices().enumerate() {
            assert_eq!(char_to_byte(text, char_idx), byte_idx);
            let u16 = char_to_utf16(text, char_idx);
            assert_eq!(utf16_to_char(text, u16), char_idx);
        }
        assert_eq!(utf16_to_char(text, 4), 3);
        assert_eq!(utf16_to_char(text, 999), 4);
    }
}
