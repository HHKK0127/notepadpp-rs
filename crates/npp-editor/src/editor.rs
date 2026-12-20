use std::io;
use std::path::{Path, PathBuf};

use npp_core::{Document, Encoding, Eol, Language, detect_language};
use ropey::Rope;

/// Cursor motion, mirroring the basic Scintilla caret commands used by
/// Notepad++ key bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    DocStart,
    DocEnd,
    WordLeft,
    WordRight,
    PageUp,
    PageDown,
}

#[derive(Debug, Clone)]
struct Edit {
    /// Character index where the edit starts.
    start: usize,
    removed: String,
    inserted: String,
}

/// Editing state for one tab: text buffer + selection + undo history +
/// document metadata.
pub struct EditorState {
    rope: Rope,
    anchor: usize,
    head: usize,
    preferred_col: Option<usize>,
    undo_stack: Vec<Edit>,
    redo_stack: Vec<Edit>,
    path: Option<PathBuf>,
    encoding: Encoding,
    eol: Eol,
    language: Language,
    dirty: bool,
}

impl EditorState {
    pub fn new() -> Self {
        Self {
            rope: Rope::new(),
            anchor: 0,
            head: 0,
            preferred_col: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            path: None,
            encoding: Encoding::Utf8,
            eol: Eol::default_for_platform(),
            language: Language::PLAIN,
            dirty: false,
        }
    }

    pub fn from_document(doc: Document) -> Self {
        let mut state = Self::new();
        state.rope = Rope::from_str(doc.text());
        state.path = doc.path().map(Path::to_path_buf);
        state.encoding = doc.encoding();
        state.eol = doc.eol();
        state.language = doc.language();
        state
    }

    pub fn to_document(&self) -> Document {
        let mut doc = Document::from_text(self.text());
        doc.set_path(self.path.clone());
        doc.set_encoding(self.encoding);
        doc.set_eol(self.eol);
        doc.set_language(self.language);
        doc
    }

    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        Ok(Self::from_document(Document::load(path)?))
    }

    /// Save to the current path. Fails if the document has never been saved.
    pub fn save(&mut self) -> io::Result<()> {
        let path = self
            .path
            .clone()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "document has no path"))?;
        self.save_as(path)
    }

    pub fn save_as(&mut self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        let mut doc = self.to_document();
        doc.save_to(path)?;
        self.path = Some(path.to_path_buf());
        self.language = detect_language(Some(path));
        self.dirty = false;
        Ok(())
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn file_name(&self) -> Option<String> {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
    }

    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    pub fn set_encoding(&mut self, encoding: Encoding) {
        if self.encoding != encoding {
            self.encoding = encoding;
            self.dirty = true;
        }
    }

    pub fn eol(&self) -> Eol {
        self.eol
    }

    pub fn set_eol(&mut self, eol: Eol) {
        if self.eol != eol {
            self.eol = eol;
            self.dirty = true;
        }
    }

    pub fn language(&self) -> Language {
        self.language
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn char_len(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    /// Text of line `line` (0-based) without its trailing newline.
    pub fn line(&self, line: usize) -> Option<String> {
        if line >= self.rope.len_lines() {
            return None;
        }
        let slice = self.rope.line(line);
        let mut text = slice.to_string();
        if text.ends_with('\n') {
            text.pop();
        }
        Some(text)
    }

    /// Character range of line `line` excluding the newline character.
    pub fn line_char_range(&self, line: usize) -> Option<(usize, usize)> {
        if line >= self.rope.len_lines() {
            return None;
        }
        let start = self.rope.line_to_char(line);
        let mut end = start + self.rope.line(line).len_chars();
        if end > start && self.rope.char(end - 1) == '\n' {
            end -= 1;
        }
        Some((start, end))
    }

    /// Ordered selection range (start..end) in character indices.
    pub fn selection(&self) -> (usize, usize) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    pub fn has_selection(&self) -> bool {
        self.anchor != self.head
    }

    pub fn anchor(&self) -> usize {
        self.anchor
    }

    pub fn head(&self) -> usize {
        self.head
    }

    /// Whether the selection is reversed (anchor after head).
    pub fn selection_reversed(&self) -> bool {
        self.anchor > self.head
    }

    pub fn selected_text(&self) -> String {
        let (start, end) = self.selection();
        self.text_in_char_range(start, end)
    }

    pub fn text_in_char_range(&self, start: usize, end: usize) -> String {
        let len = self.char_len();
        let start = start.min(len);
        let end = end.min(len).max(start);
        self.rope.slice(start..end).to_string()
    }

    /// 0-based (line, column in characters) of the cursor.
    pub fn line_col(&self) -> (usize, usize) {
        self.line_col_for_char(self.head)
    }

    /// 0-based (line, column in characters) of an arbitrary character index.
    pub fn line_col_for_char(&self, char_idx: usize) -> (usize, usize) {
        let idx = char_idx.min(self.char_len());
        let line = self.rope.char_to_line(idx);
        let col = idx - self.rope.line_to_char(line);
        (line, col)
    }

    /// UTF-16 offset for a character index (used at the GPUI boundary).
    pub fn char_to_utf16(&self, char_idx: usize) -> usize {
        let char_idx = char_idx.min(self.char_len());
        self.rope
            .slice(0..char_idx)
            .chars()
            .map(char::len_utf16)
            .sum()
    }

    /// Character index for a UTF-16 offset (used at the GPUI boundary).
    pub fn utf16_to_char(&self, utf16_idx: usize) -> usize {
        let mut utf16 = 0;
        for (i, ch) in self.rope.chars().enumerate() {
            if utf16 >= utf16_idx {
                return i;
            }
            utf16 += ch.len_utf16();
        }
        self.char_len()
    }

    /// Set the selection anchor and head directly (character indices).
    pub fn set_selection(&mut self, anchor: usize, head: usize) {
        let len = self.char_len();
        self.anchor = anchor.min(len);
        self.head = head.min(len);
        self.preferred_col = None;
    }

    /// Move the cursor to `char_idx`. With `extend`, keeps the anchor.
    pub fn set_cursor(&mut self, char_idx: usize, extend: bool) {
        let len = self.char_len();
        let idx = char_idx.min(len);
        self.head = idx;
        if !extend {
            self.anchor = idx;
        }
        self.preferred_col = None;
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.head = self.char_len();
        self.preferred_col = None;
    }

    /// Insert `text` at the cursor, replacing the selection.
    pub fn insert_str(&mut self, text: &str) {
        let normalized = normalize_input(text);
        if normalized.is_empty() {
            return;
        }
        let (start, end) = self.selection();
        if start == end {
            // Coalesce consecutive single-line typing into one undo step.
            if !normalized.contains('\n') {
                if let Some(last) = self.undo_stack.last_mut() {
                    let last_len = last.inserted.chars().count();
                    if last.removed.is_empty()
                        && !last.inserted.contains('\n')
                        && last.start + last_len == self.head
                    {
                        self.rope.insert(self.head, &normalized);
                        last.inserted.push_str(&normalized);
                        self.head += normalized.chars().count();
                        self.anchor = self.head;
                        self.redo_stack.clear();
                        self.dirty = true;
                        self.preferred_col = None;
                        return;
                    }
                }
            }
        }
        let new_head = self.replace_range_internal(start, end, &normalized);
        self.anchor = new_head;
        self.head = new_head;
        self.preferred_col = None;
    }

    /// Replace a character range with `text` and put the cursor after it.
    pub fn replace_chars(&mut self, start: usize, end: usize, text: &str) {
        let normalized = normalize_input(text);
        let new_head = self.replace_range_internal(start, end, &normalized);
        self.anchor = new_head;
        self.head = new_head;
        self.preferred_col = None;
    }

    fn replace_range_internal(&mut self, start: usize, end: usize, inserted: &str) -> usize {
        let len = self.char_len();
        let start = start.min(len);
        let end = end.min(len).max(start);
        let removed: String = self.rope.slice(start..end).to_string();
        if !removed.is_empty() {
            self.rope.remove(start..end);
        }
        if !inserted.is_empty() {
            self.rope.insert(start, inserted);
        }
        let inserted_chars = inserted.chars().count();
        self.undo_stack.push(Edit {
            start,
            removed,
            inserted: inserted.to_owned(),
        });
        self.redo_stack.clear();
        self.dirty = true;
        start + inserted_chars
    }

    pub fn backspace(&mut self) {
        let (start, end) = self.selection();
        if start != end {
            let new_head = self.replace_range_internal(start, end, "");
            self.anchor = new_head;
            self.head = new_head;
            self.preferred_col = None;
        } else if self.head > 0 {
            let new_head = self.replace_range_internal(self.head - 1, self.head, "");
            self.anchor = new_head;
            self.head = new_head;
            self.preferred_col = None;
        }
    }

    pub fn delete_forward(&mut self) {
        let (start, end) = self.selection();
        if start != end {
            let new_head = self.replace_range_internal(start, end, "");
            self.anchor = new_head;
            self.head = new_head;
            self.preferred_col = None;
        } else if self.head < self.char_len() {
            let new_head = self.replace_range_internal(self.head, self.head + 1, "");
            self.anchor = new_head;
            self.head = new_head;
            self.preferred_col = None;
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(edit) = self.undo_stack.pop() else {
            return false;
        };
        let inserted_chars = edit.inserted.chars().count();
        if inserted_chars > 0 {
            self.rope.remove(edit.start..edit.start + inserted_chars);
        }
        if !edit.removed.is_empty() {
            self.rope.insert(edit.start, &edit.removed);
        }
        let removed_chars = edit.removed.chars().count();
        self.head = edit.start + removed_chars;
        self.anchor = self.head;
        self.preferred_col = None;
        self.dirty = true;
        self.redo_stack.push(edit);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(edit) = self.redo_stack.pop() else {
            return false;
        };
        let removed_chars = edit.removed.chars().count();
        if removed_chars > 0 {
            self.rope.remove(edit.start..edit.start + removed_chars);
        }
        if !edit.inserted.is_empty() {
            self.rope.insert(edit.start, &edit.inserted);
        }
        self.head = edit.start + edit.inserted.chars().count();
        self.anchor = self.head;
        self.preferred_col = None;
        self.dirty = true;
        self.undo_stack.push(edit);
        true
    }

    /// Move the cursor. `page_lines` is how many lines PageUp/PageDown jump.
    pub fn move_cursor(&mut self, motion: Motion, extend: bool, page_lines: usize) {
        let len = self.char_len();
        let (sel_start, sel_end) = self.selection();

        // Collapse selection for horizontal movement when not extending.
        if !extend && sel_start != sel_end {
            match motion {
                Motion::Left => {
                    self.head = sel_start;
                    self.anchor = sel_start;
                    self.preferred_col = None;
                    return;
                }
                Motion::Right => {
                    self.head = sel_end;
                    self.anchor = sel_end;
                    self.preferred_col = None;
                    return;
                }
                _ => {}
            }
        }

        let (line, col) = self.line_col();
        let new_head: usize;

        match motion {
            Motion::Left => new_head = self.head.saturating_sub(1),
            Motion::Right => new_head = (self.head + 1).min(len),
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => {
                let preferred = self.preferred_col.unwrap_or(col);
                let line_count = self.line_count();
                let target_line = match motion {
                    Motion::Up => line.saturating_sub(1),
                    Motion::Down => (line + 1).min(line_count - 1),
                    Motion::PageUp => line.saturating_sub(page_lines.max(1)),
                    Motion::PageDown => (line + page_lines.max(1)).min(line_count - 1),
                    _ => line,
                };
                let (line_start, line_end) = self.line_char_range(target_line).unwrap_or((0, 0));
                let line_len = line_end - line_start;
                new_head = line_start + preferred.min(line_len);
            }
            Motion::Home => {
                let (line_start, _) = self.line_char_range(line).unwrap_or((0, 0));
                new_head = line_start;
            }
            Motion::End => {
                let (_, line_end) = self.line_char_range(line).unwrap_or((0, 0));
                new_head = line_end;
            }
            Motion::DocStart => new_head = 0,
            Motion::DocEnd => new_head = len,
            Motion::WordLeft => {
                let mut idx = self.head;
                while idx > 0 && !is_word_char(self.rope.char(idx - 1)) {
                    idx -= 1;
                }
                while idx > 0 && is_word_char(self.rope.char(idx - 1)) {
                    idx -= 1;
                }
                new_head = idx;
            }
            Motion::WordRight => {
                let mut idx = self.head;
                while idx < len && !is_word_char(self.rope.char(idx)) {
                    idx += 1;
                }
                while idx < len && is_word_char(self.rope.char(idx)) {
                    idx += 1;
                }
                new_head = idx;
            }
        }

        self.head = new_head.min(len);
        if !extend {
            self.anchor = self.head;
        }
        let keep_preferred = matches!(
            motion,
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown
        );
        self.preferred_col = if keep_preferred {
            Some(self.preferred_col.unwrap_or(col))
        } else {
            None
        };
    }
}

impl Default for EditorState {
    fn default() -> Self {
        Self::new()
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn normalize_input(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_owned();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor_with(text: &str) -> EditorState {
        EditorState::from_document(Document::from_text(text))
    }

    #[test]
    fn inserts_and_moves() {
        let mut ed = editor_with("hello");
        ed.set_cursor(5, false);
        ed.insert_str(" world");
        assert_eq!(ed.text(), "hello world");
        assert_eq!(ed.head(), 11);
    }

    #[test]
    fn typing_is_coalesced_and_undoable() {
        let mut ed = EditorState::new();
        for ch in ["a", "b", "c"] {
            ed.insert_str(ch);
        }
        assert_eq!(ed.text(), "abc");
        assert!(ed.undo());
        assert_eq!(ed.text(), "");
        assert!(ed.redo());
        assert_eq!(ed.text(), "abc");
    }

    #[test]
    fn selection_replace_and_delete() {
        let mut ed = editor_with("abcdef");
        ed.set_selection(1, 4);
        assert_eq!(ed.selected_text(), "bcd");
        ed.insert_str("X");
        assert_eq!(ed.text(), "aXef");
        assert_eq!(ed.head(), 2);
        ed.set_cursor(0, false);
        ed.delete_forward();
        assert_eq!(ed.text(), "Xef");
        ed.set_cursor(3, false);
        ed.backspace();
        assert_eq!(ed.text(), "Xe");
    }

    #[test]
    fn vertical_movement_keeps_preferred_column() {
        let mut ed = editor_with("long line\nshort\nanother long line");
        ed.set_cursor(9, false); // end of first line ("long line")
        assert_eq!(ed.line_col(), (0, 9));
        ed.move_cursor(Motion::Down, false, 10);
        assert_eq!(ed.line_col(), (1, 5)); // clamped to "short"
        ed.move_cursor(Motion::Down, false, 10);
        assert_eq!(ed.line_col(), (2, 9)); // preferred column restored
    }

    #[test]
    fn home_end_and_document_moves() {
        let mut ed = editor_with("abc\ndef");
        ed.set_cursor(5, false); // line 1, col 1
        ed.move_cursor(Motion::Home, false, 10);
        assert_eq!(ed.head(), 4);
        ed.move_cursor(Motion::End, false, 10);
        assert_eq!(ed.head(), 7);
        ed.move_cursor(Motion::DocStart, false, 10);
        assert_eq!(ed.head(), 0);
        ed.move_cursor(Motion::DocEnd, false, 10);
        assert_eq!(ed.head(), 7);
    }

    #[test]
    fn word_movement() {
        let mut ed = editor_with("foo bar_baz qux");
        ed.set_cursor(0, false);
        ed.move_cursor(Motion::WordRight, false, 10);
        assert_eq!(ed.head(), 3);
        ed.move_cursor(Motion::WordRight, false, 10);
        assert_eq!(ed.head(), 11);
        ed.move_cursor(Motion::WordLeft, false, 10);
        assert_eq!(ed.head(), 4);
    }

    #[test]
    fn extend_selection() {
        let mut ed = editor_with("hello");
        ed.set_cursor(1, false);
        ed.move_cursor(Motion::Right, true, 10);
        ed.move_cursor(Motion::Right, true, 10);
        assert_eq!(ed.selection(), (1, 3));
        assert_eq!(ed.selected_text(), "el");
    }

    #[test]
    fn utf16_conversion_handles_surrogate_pairs() {
        let ed = editor_with("a🙂b");
        assert_eq!(ed.char_len(), 3);
        assert_eq!(ed.char_to_utf16(1), 1);
        assert_eq!(ed.char_to_utf16(2), 3);
        assert_eq!(ed.utf16_to_char(3), 2);
        assert_eq!(ed.utf16_to_char(1), 1);
    }

    #[test]
    fn save_preserves_encoding_and_eol() {
        let dir = std::env::temp_dir().join(format!("npp-editor-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("crlf.txt");
        let mut ed = editor_with("a\nb");
        ed.set_eol(Eol::CrLf);
        ed.set_encoding(Encoding::Utf8Bom);
        ed.save_as(&path).unwrap();
        assert!(!ed.is_dirty());
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
        assert!(bytes.windows(2).any(|w| w == b"\r\n"));
        let loaded = EditorState::load(&path).unwrap();
        assert_eq!(loaded.text(), "a\nb");
        assert_eq!(loaded.eol(), Eol::CrLf);
        assert_eq!(loaded.encoding(), Encoding::Utf8Bom);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
