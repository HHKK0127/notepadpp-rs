//! GPUI text editor view backed by `npp_editor::EditorState`.
//!
//! M0 scope: multi-line editing, line numbers, selection, clipboard,
//! undo/redo, mouse click/drag caret placement, IME/text input hook.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, Focusable, Font, GlobalElementId, Hsla,
    InspectorElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, ParentElement, Pixels, Point, Render, ShapedLine, SharedString, Style,
    Styled, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill, font,
    point, prelude::*, px, relative, rgb, rgba, size,
};
use npp_editor::{EditorState, Motion};

use crate::theme;

actions!(
    editor,
    [
        Backspace,
        Delete,
        Enter,
        Tab,
        Left,
        Right,
        Up,
        Down,
        Home,
        End,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectHome,
        SelectEnd,
        DocStart,
        DocEnd,
        SelectDocStart,
        SelectDocEnd,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        PageUp,
        PageDown,
        SelectPageUp,
        SelectPageDown,
        SelectAll,
        Undo,
        Redo,
        Copy,
        Cut,
        Paste,
    ]
);

pub const FONT_SIZE: f32 = 14.0;
pub const LINE_HEIGHT: f32 = 20.0;
pub const GUTTER_WIDTH: f32 = 56.0;
pub const PAGE_LINES: usize = 30;

pub struct EditorView {
    pub state: EditorState,
    focus_handle: FocusHandle,
    last_bounds: Option<Bounds<Pixels>>,
    last_char_width: Pixels,
    /// IME marked text range, in character indices.
    marked_range: Option<Range<usize>>,
    is_selecting: bool,
}

impl EditorView {
    pub fn new(state: EditorState, cx: &mut Context<Self>) -> Self {
        Self {
            state,
            focus_handle: cx.focus_handle(),
            last_bounds: None,
            last_char_width: px(8.0),
            marked_range: None,
            is_selecting: false,
        }
    }

    fn after_edit(&mut self, window: &Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus_handle);
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    // ---- action handlers -------------------------------------------------

    fn on_backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.state.backspace();
        self.marked_range = None;
        self.after_edit(window, cx);
    }

    fn on_delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        self.state.delete_forward();
        self.marked_range = None;
        self.after_edit(window, cx);
    }

    fn on_enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        self.state.insert_str("\n");
        self.marked_range = None;
        self.after_edit(window, cx);
    }

    fn on_tab(&mut self, _: &Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.state.insert_str("\t");
        self.marked_range = None;
        self.after_edit(window, cx);
    }

    fn move_to(
        &mut self,
        motion: Motion,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.move_cursor(motion, extend, PAGE_LINES);
        self.after_edit(window, cx);
    }

    fn on_left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::Left, false, window, cx);
    }
    fn on_right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::Right, false, window, cx);
    }
    fn on_up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::Up, false, window, cx);
    }
    fn on_down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::Down, false, window, cx);
    }
    fn on_home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::Home, false, window, cx);
    }
    fn on_end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::End, false, window, cx);
    }
    fn on_select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::Left, true, window, cx);
    }
    fn on_select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::Right, true, window, cx);
    }
    fn on_select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::Up, true, window, cx);
    }
    fn on_select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::Down, true, window, cx);
    }
    fn on_select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::Home, true, window, cx);
    }
    fn on_select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::End, true, window, cx);
    }
    fn on_doc_start(&mut self, _: &DocStart, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::DocStart, false, window, cx);
    }
    fn on_doc_end(&mut self, _: &DocEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::DocEnd, false, window, cx);
    }
    fn on_select_doc_start(
        &mut self,
        _: &SelectDocStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to(Motion::DocStart, true, window, cx);
    }
    fn on_select_doc_end(&mut self, _: &SelectDocEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::DocEnd, true, window, cx);
    }
    fn on_word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::WordLeft, false, window, cx);
    }
    fn on_word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::WordRight, false, window, cx);
    }
    fn on_select_word_left(
        &mut self,
        _: &SelectWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to(Motion::WordLeft, true, window, cx);
    }
    fn on_select_word_right(
        &mut self,
        _: &SelectWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to(Motion::WordRight, true, window, cx);
    }
    fn on_page_up(&mut self, _: &PageUp, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::PageUp, false, window, cx);
    }
    fn on_page_down(&mut self, _: &PageDown, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::PageDown, false, window, cx);
    }
    fn on_select_page_up(&mut self, _: &SelectPageUp, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::PageUp, true, window, cx);
    }
    fn on_select_page_down(
        &mut self,
        _: &SelectPageDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to(Motion::PageDown, true, window, cx);
    }

    fn on_select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.state.select_all();
        self.after_edit(window, cx);
    }

    fn on_undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        self.state.undo();
        self.marked_range = None;
        self.after_edit(window, cx);
    }

    fn on_redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        self.state.redo();
        self.marked_range = None;
        self.after_edit(window, cx);
    }

    fn on_copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<Self>) {
        let text = self.state.selected_text();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn on_cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.state.selected_text();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.state.backspace();
            self.after_edit(window, cx);
        }
    }

    fn on_paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.state.insert_str(&text);
            self.marked_range = None;
            self.after_edit(window, cx);
        }
    }

    // ---- mouse -----------------------------------------------------------

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        if let Some(idx) = self.char_index_for_point(event.position, window) {
            self.state.set_cursor(idx, event.modifiers.shift);
            self.is_selecting = true;
            self.after_edit(window, cx);
        }
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_selecting {
            return;
        }
        if let Some(idx) = self.char_index_for_point(event.position, window) {
            let anchor = self.state.anchor();
            self.state.set_selection(anchor, idx);
            self.after_edit(window, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _cx: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn char_index_for_point(&self, position: Point<Pixels>, window: &mut Window) -> Option<usize> {
        let bounds = self.last_bounds?;
        let line_height = px(LINE_HEIGHT);
        let rel_y = position.y - bounds.top();
        let line_count = self.state.line_count().max(1);
        let line = if rel_y <= px(0.) {
            0
        } else {
            ((rel_y / line_height).floor() as usize).min(line_count - 1)
        };
        let (line_start, line_end) = self.state.line_char_range(line)?;
        let line_text = self.state.line(line).unwrap_or_default();
        let rel_x = position.x - bounds.left() - px(GUTTER_WIDTH);
        let char_col = if line_text.is_empty() || rel_x <= px(0.) {
            0
        } else {
            let font = font("monospace");
            let color: Hsla = rgb(theme::EDITOR_FG).into();
            let run = TextRun {
                len: line_text.len(),
                font,
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped = window.text_system().shape_line(
                SharedString::from(line_text.clone()),
                px(FONT_SIZE),
                &[run],
                None,
            );
            let byte_idx = shaped.closest_index_for_x(rel_x);
            line_text
                .get(..byte_idx.min(line_text.len()))
                .map(|s| s.chars().count())
                .unwrap_or(0)
        };
        Some(line_start + char_col.min(line_end - line_start))
    }
}

impl Focusable for EditorView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EntityInputHandler for EditorView {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let start = self.state.utf16_to_char(range_utf16.start);
        let end = self.state.utf16_to_char(range_utf16.end);
        actual_range.replace(self.state.char_to_utf16(start)..self.state.char_to_utf16(end));
        Some(self.state.text_in_char_range(start, end))
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let (start, end) = self.state.selection();
        Some(UTF16Selection {
            range: self.state.char_to_utf16(start)..self.state.char_to_utf16(end),
            reversed: self.state.selection_reversed(),
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = self.state.utf16_to_char(range_utf16.start);
        let end = self.state.utf16_to_char(range_utf16.end);
        self.state.set_selection(start, end);
        self.after_edit(window, cx);
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.state.char_to_utf16(self.state.char_len()))
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|r| self.state.char_to_utf16(r.start)..self.state.char_to_utf16(r.end))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        self.after_edit(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(range) = range_utf16 {
            let start = self.state.utf16_to_char(range.start);
            let end = self.state.utf16_to_char(range.end);
            self.state.replace_chars(start, end, new_text);
        } else {
            self.state.insert_str(new_text);
        }
        self.marked_range = None;
        self.after_edit(window, cx);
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
                self.state.utf16_to_char(range.start),
                self.state.utf16_to_char(range.end),
            )
        } else if let Some(marked) = self.marked_range.clone() {
            (marked.start, marked.end)
        } else {
            self.state.selection()
        };
        self.state.replace_chars(start, end, new_text);
        let inserted_chars = new_text.chars().count();
        if inserted_chars > 0 {
            self.marked_range = Some(start..start + inserted_chars);
        } else {
            self.marked_range = None;
        }
        if let Some(sel) = new_selected_range_utf16 {
            let s = start + utf16_offset_to_char(new_text, sel.start);
            let e = start + utf16_offset_to_char(new_text, sel.end);
            self.state.set_selection(s, e);
        }
        self.after_edit(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let start = self.state.utf16_to_char(range_utf16.start);
        let end = self.state.utf16_to_char(range_utf16.end);
        let last_bounds = self.last_bounds?;
        let (line, col) = self.state.line_col_for_char(start);
        let x = last_bounds.left() + px(GUTTER_WIDTH) + self.last_char_width * col as f32;
        let y = last_bounds.top() + px(LINE_HEIGHT * line as f32);
        Some(Bounds::new(
            point(x, y),
            size(
                self.last_char_width * end.saturating_sub(start) as f32,
                px(LINE_HEIGHT),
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
        position: Point<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let idx = self.char_index_for_point(position, window)?;
        Some(self.state.char_to_utf16(idx))
    }
}

impl Render for EditorView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("Editor")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .size_full()
            .bg(rgb(theme::EDITOR_BG))
            .on_action(cx.listener(Self::on_backspace))
            .on_action(cx.listener(Self::on_delete))
            .on_action(cx.listener(Self::on_enter))
            .on_action(cx.listener(Self::on_tab))
            .on_action(cx.listener(Self::on_left))
            .on_action(cx.listener(Self::on_right))
            .on_action(cx.listener(Self::on_up))
            .on_action(cx.listener(Self::on_down))
            .on_action(cx.listener(Self::on_select_left))
            .on_action(cx.listener(Self::on_select_right))
            .on_action(cx.listener(Self::on_select_up))
            .on_action(cx.listener(Self::on_select_down))
            .on_action(cx.listener(Self::on_home))
            .on_action(cx.listener(Self::on_end))
            .on_action(cx.listener(Self::on_select_home))
            .on_action(cx.listener(Self::on_select_end))
            .on_action(cx.listener(Self::on_doc_start))
            .on_action(cx.listener(Self::on_doc_end))
            .on_action(cx.listener(Self::on_select_doc_start))
            .on_action(cx.listener(Self::on_select_doc_end))
            .on_action(cx.listener(Self::on_word_left))
            .on_action(cx.listener(Self::on_word_right))
            .on_action(cx.listener(Self::on_select_word_left))
            .on_action(cx.listener(Self::on_select_word_right))
            .on_action(cx.listener(Self::on_page_up))
            .on_action(cx.listener(Self::on_page_down))
            .on_action(cx.listener(Self::on_select_page_up))
            .on_action(cx.listener(Self::on_select_page_down))
            .on_action(cx.listener(Self::on_select_all))
            .on_action(cx.listener(Self::on_undo))
            .on_action(cx.listener(Self::on_redo))
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_cut))
            .on_action(cx.listener(Self::on_paste))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .child(
                div()
                    .id("editor-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .child(EditorElement { view: cx.entity() }),
            )
    }
}

// ---- custom element ------------------------------------------------------

struct EditorElement {
    view: Entity<EditorView>,
}

struct PrepaintState {
    lines: Vec<ShapedLine>,
    numbers: Vec<ShapedLine>,
    selections: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    active_line: Option<PaintQuad>,
    char_width: Pixels,
    focus_handle: FocusHandle,
}

impl Element for EditorElement {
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
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let line_count = self.view.read(cx).state.line_count().max(1);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = px(LINE_HEIGHT * line_count as f32).into();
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
        let state = &view.state;
        let line_count = state.line_count().max(1);
        let editor_font = font("monospace");
        let font_size = px(FONT_SIZE);
        let line_height = px(LINE_HEIGHT);
        let text_color: Hsla = rgb(theme::EDITOR_FG).into();
        let gutter_color: Hsla = rgb(theme::GUTTER_FG).into();
        let gutter_active_color: Hsla = rgb(theme::GUTTER_ACTIVE_FG).into();
        let (sel_start, sel_end) = state.selection();
        let has_selection = sel_start != sel_end;
        let cursor_char = state.head();
        let (cursor_line, _) = state.line_col();
        let marked = view.marked_range.clone();
        let text_left = bounds.left() + px(GUTTER_WIDTH);

        let measure_run = TextRun {
            len: 10,
            font: editor_font.clone(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let measure =
            window
                .text_system()
                .shape_line("MMMMMMMMMM".into(), font_size, &[measure_run], None);
        let char_width = measure.width() / 10.0;

        let mut lines = Vec::with_capacity(line_count);
        let mut numbers = Vec::with_capacity(line_count);
        let mut selections = Vec::new();
        let mut cursor = None;
        let mut active_line = None;

        for i in 0..line_count {
            let line_text = state.line(i).unwrap_or_default();
            let (line_start_char, line_end_char) = state.line_char_range(i).unwrap_or((0, 0));
            let line_char_len = line_text.chars().count();
            let runs = build_runs(
                &line_text,
                line_start_char,
                marked.as_ref(),
                &editor_font,
                text_color,
            );
            let shaped = window.text_system().shape_line(
                SharedString::from(line_text.clone()),
                font_size,
                &runs,
                None,
            );

            let number_text = (i + 1).to_string();
            let number_color = if i == cursor_line {
                gutter_active_color
            } else {
                gutter_color
            };
            let number_run = TextRun {
                len: number_text.len(),
                font: editor_font.clone(),
                color: number_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let number_shaped = window.text_system().shape_line(
                SharedString::from(number_text),
                font_size,
                &[number_run],
                None,
            );

            let line_top = bounds.top() + px(LINE_HEIGHT * i as f32);

            if i == cursor_line {
                active_line = Some(fill(
                    Bounds::new(
                        point(text_left, line_top),
                        size(bounds.size.width - px(GUTTER_WIDTH), line_height),
                    ),
                    rgba(theme::ACTIVE_LINE),
                ));
            }

            if has_selection && sel_end > line_start_char && sel_start <= line_end_char {
                let content_start = sel_start.max(line_start_char).min(line_end_char);
                let content_end = sel_end.min(line_end_char);
                let b1 = byte_index_of_char(&line_text, content_start - line_start_char);
                let b2 = byte_index_of_char(&line_text, content_end - line_start_char);
                let x1 = shaped.x_for_index(b1);
                let mut x2 = shaped.x_for_index(b2);
                let has_newline = line_end_char < state.char_len();
                if sel_end > line_end_char && has_newline {
                    x2 = x2.max(x1 + px(4.0));
                }
                if x2 > x1 {
                    selections.push(fill(
                        Bounds::new(point(text_left + x1, line_top), size(x2 - x1, line_height)),
                        rgba(theme::SELECTION),
                    ));
                }
            }

            if !has_selection && i == cursor_line {
                let rel = cursor_char
                    .saturating_sub(line_start_char)
                    .min(line_char_len);
                let byte = byte_index_of_char(&line_text, rel);
                let x = shaped.x_for_index(byte);
                cursor = Some(fill(
                    Bounds::new(point(text_left + x, line_top), size(px(2.0), line_height)),
                    rgb(theme::CURSOR),
                ));
            }

            lines.push(shaped);
            numbers.push(number_shaped);
        }

        PrepaintState {
            lines,
            numbers,
            selections,
            cursor,
            active_line,
            char_width,
            focus_handle: view.focus_handle.clone(),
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

        window.paint_quad(fill(
            Bounds::new(bounds.origin, size(px(GUTTER_WIDTH), bounds.size.height)),
            rgb(theme::GUTTER_BG),
        ));

        if let Some(active) = prepaint.active_line.take() {
            window.paint_quad(active);
        }
        for quad in prepaint.selections.drain(..) {
            window.paint_quad(quad);
        }

        let line_height = px(LINE_HEIGHT);
        let text_left = bounds.left() + px(GUTTER_WIDTH);
        for (i, (line, number)) in prepaint
            .lines
            .iter()
            .zip(prepaint.numbers.iter())
            .enumerate()
        {
            let top = bounds.top() + px(LINE_HEIGHT * i as f32);
            let _ = number.paint(
                point(bounds.left(), top),
                line_height,
                TextAlign::Right,
                Some(px(GUTTER_WIDTH - 8.0)),
                window,
                cx,
            );
            let _ = line.paint(
                point(text_left, top),
                line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        if prepaint.focus_handle.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        }

        let char_width = prepaint.char_width;
        self.view.update(cx, |view, _cx| {
            view.last_bounds = Some(bounds);
            view.last_char_width = char_width;
        });
    }
}

fn build_runs(
    text: &str,
    line_start_char: usize,
    marked: Option<&Range<usize>>,
    font: &Font,
    color: Hsla,
) -> Vec<TextRun> {
    if text.is_empty() {
        return Vec::new();
    }
    let base = TextRun {
        len: text.len(),
        font: font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let Some(m) = marked else {
        return vec![base];
    };
    let line_char_len = text.chars().count();
    let rel_start = m.start.saturating_sub(line_start_char).min(line_char_len);
    let rel_end = m.end.saturating_sub(line_start_char).min(line_char_len);
    if rel_start >= rel_end {
        return vec![base];
    }
    let b_start = byte_index_of_char(text, rel_start);
    let b_end = byte_index_of_char(text, rel_end);
    let underline = Some(UnderlineStyle {
        color: Some(color),
        thickness: px(1.0),
        wavy: false,
    });
    let mut runs = Vec::new();
    if b_start > 0 {
        runs.push(TextRun {
            len: b_start,
            ..base.clone()
        });
    }
    runs.push(TextRun {
        len: b_end - b_start,
        underline,
        ..base.clone()
    });
    if b_end < text.len() {
        runs.push(TextRun {
            len: text.len() - b_end,
            ..base
        });
    }
    runs
}

fn byte_index_of_char(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(text.len())
}

fn utf16_offset_to_char(text: &str, utf16_idx: usize) -> usize {
    let mut utf16 = 0;
    for (i, ch) in text.chars().enumerate() {
        if utf16 >= utf16_idx {
            return i;
        }
        utf16 += ch.len_utf16();
    }
    text.chars().count()
}
