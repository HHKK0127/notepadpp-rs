use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use npp_core::config::AutoIndentMode;
use npp_core::filevars::FileVariables;
use npp_core::find::{self, Direction, FindError, SearchOptions};
use npp_core::{Document, Encoding, Eol, Language, detect_language};
use ropey::Rope;

/// Cursor motion, mirroring the basic Scintilla caret commands used by
/// Notepad++ key bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

/// One recorded macro step (Notepad++'s macro recording).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MacroStep {
    /// Text typed/inserted.
    Insert(String),
    Backspace,
    Delete,
    Enter,
    Tab,
    Unindent,
    /// A caret motion (the `bool` is "extend selection").
    Motion(Motion, bool),
    SelectAll,
    Undo,
    Redo,
    DuplicateLine,
    DeleteLine,
    MoveLineUp,
    MoveLineDown,
    /// Clipboard operations.
    Cut,
    Copy,
    Paste(String),
}

/// Snapshot of the primary caret position and virtual columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PrimaryCaret {
    anchor: usize,
    head: usize,
    anchor_virtual: usize,
    head_virtual: usize,
}

#[derive(Debug, Clone)]
struct Edit {
    /// Character index where the edit starts.
    start: usize,
    removed: String,
    inserted: String,
    /// Line endings removed/inserted by this edit, so undo restores the exact
    /// per-line endings even in mixed-EOL documents.
    removed_endings: Vec<Eol>,
    inserted_endings: Vec<Eol>,
    /// Changed lines at the time of the edit, so undo/redo restores the
    /// change-history marks correctly.
    changed_lines: BTreeSet<usize>,
    /// Primary caret before and after the edit.
    caret_before: PrimaryCaret,
    caret_after: PrimaryCaret,
    /// Extra carets before and after the edit.
    extra_carets_before: Vec<usize>,
    extra_carets_after: Vec<usize>,
    /// Virtual spaces of the extra carets before and after the edit.
    extra_caret_virtuals_before: Vec<usize>,
    extra_caret_virtuals_after: Vec<usize>,
    /// Bookmarked lines before and after the edit.
    bookmarks_before: BTreeSet<usize>,
    bookmarks_after: BTreeSet<usize>,
    /// Document EOL mode before/after the edit (differs only for
    /// `set_eol`, which records a line-ending-only undo entry).
    eol_before: Eol,
    eol_after: Eol,
}

/// One undo/redo entry: a single contiguous edit or a batch of edits that
/// must be undone/redone together (column edits, multi-cursor typing, …).
#[derive(Debug, Clone)]
enum HistoryEntry {
    Single(Box<Edit>),
    Batch(Vec<Edit>),
}

/// Editing state for one tab: text buffer + selection + undo history +
/// document metadata.
pub struct EditorState {
    rope: Rope,
    anchor: usize,
    head: usize,
    /// Virtual spaces beyond the line end for the anchor / head (Scintilla
    /// `SCVS_USERACCESSIBLE`). Always zero unless the position is at a line end.
    anchor_virtual: usize,
    head_virtual: usize,
    preferred_col: Option<usize>,
    undo_stack: Vec<HistoryEntry>,
    redo_stack: Vec<HistoryEntry>,
    /// When set, edits made inside `run_batch` are collected here.
    edit_batch: Option<Vec<Edit>>,
    path: Option<PathBuf>,
    encoding: Encoding,
    eol: Eol,
    /// Line ending for each line break in `rope` (Scintilla's line-end model).
    line_endings: Vec<Eol>,
    language: Language,
    dirty: bool,
    tab_width: usize,
    use_spaces: bool,
    auto_indent: AutoIndentMode,
    /// Backspace removes leading whitespace up to the previous tab stop.
    backspace_unindent: bool,
    /// Bumped on every text change (used to invalidate the syntax cache).
    version: u64,
    /// Lowest line affected by the most recent change.
    change_line: usize,
    /// Highest line affected by the most recent change.
    change_end_line: usize,
    /// Accumulates the changed line range across a batch (multi-caret edit,
    /// undo/redo batch) before publishing it to `change_line`/`change_end_line`.
    batch_change_range: Option<(usize, usize)>,
    /// Whether the current selection is rectangular (column mode).
    rectangular: bool,
    /// Secondary caret positions (character indices), sorted ascending.
    extra_carets: Vec<usize>,
    /// Virtual spaces beyond the line end for each secondary caret (parallel
    /// to `extra_carets`).
    extra_caret_virtuals: Vec<usize>,
    /// Bookmarked line numbers.
    bookmarks: BTreeSet<usize>,
    /// Lines changed since the last save (change-history marks).
    changed_lines: BTreeSet<usize>,
    /// File content flags read with the document (tab width, wrap, mode).
    file_variables: FileVariables,
    /// View-level read-only flag ("Read-Only in Notepad++").
    read_only: bool,
    /// Original file bytes snapshot (preserves lossily decoded files on save).
    original: Option<npp_core::OriginalFile>,
    /// Whether the last `save_as` fell back to UTF-8.
    last_save_fell_back: bool,
}

impl EditorState {
    pub fn new() -> Self {
        Self {
            rope: Rope::new(),
            anchor: 0,
            head: 0,
            anchor_virtual: 0,
            head_virtual: 0,
            preferred_col: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            edit_batch: None,
            path: None,
            encoding: Encoding::Utf8,
            eol: Eol::default_for_platform(),
            line_endings: Vec::new(),
            language: Language::plain(),
            dirty: false,
            tab_width: 4,
            use_spaces: false,
            auto_indent: AutoIndentMode::Advanced,
            backspace_unindent: false,
            version: 0,
            change_line: 0,
            change_end_line: 0,
            batch_change_range: None,
            rectangular: false,
            extra_carets: Vec::new(),
            extra_caret_virtuals: Vec::new(),
            bookmarks: BTreeSet::new(),
            changed_lines: BTreeSet::new(),
            file_variables: FileVariables::default(),
            read_only: false,
            original: None,
            last_save_fell_back: false,
        }
    }

    pub fn from_document(doc: Document) -> Self {
        let mut state = Self::new();
        state.rope = Rope::from_str(doc.text());
        let newline_count = doc.text().bytes().filter(|&b| b == b'\n').count();
        state.line_endings = if doc.line_endings().len() == newline_count {
            doc.line_endings().to_vec()
        } else {
            vec![doc.eol(); newline_count]
        };
        state.path = doc.path().map(Path::to_path_buf);
        state.encoding = doc.encoding();
        state.eol = doc.eol();
        state.language = doc.language();
        state.file_variables = doc.file_variables().clone();
        state.original = doc.original().cloned();
        state
    }

    pub fn to_document(&self) -> Document {
        let mut doc = Document::from_text(self.text());
        doc.set_path(self.path.clone());
        doc.set_encoding(self.encoding);
        doc.set_eol(self.eol);
        doc.set_line_endings(self.line_endings.clone());
        doc.set_language(self.language);
        doc.set_original(self.original.clone());
        doc
    }

    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        Ok(Self::from_document(Document::load(path)?))
    }

    /// Load a file honoring the configured encoding-detection switch.
    pub fn load_with_options(
        path: impl AsRef<Path>,
        detect_encoding: bool,
        fallback_encoding: Encoding,
    ) -> io::Result<Self> {
        let path = path.as_ref();
        if detect_encoding {
            return Self::load(path);
        }
        let bytes = std::fs::read(path)?;
        let doc = Document::from_bytes_with_encoding(&bytes, fallback_encoding);
        let mut state = Self::from_document(doc);
        state.set_path(path.to_path_buf());
        if let Some(mode) = state.file_variables.mode.clone()
            && let Some(language) = npp_core::filevars::resolve_mode(&mode)
        {
            state.language = language;
        } else if state.language == Language::plain()
            && let Some(language) = npp_core::filevars::shebang_language(&state.text())
        {
            state.language = language;
        }
        Ok(state)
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
        let fell_back = doc.would_fallback_to_utf8();
        doc.save_to(path)?;
        self.last_save_fell_back = fell_back;
        self.path = Some(path.to_path_buf());
        // Saving may fall back to UTF-8 for an unrepresentable code page.
        self.encoding = doc.encoding();
        self.original = doc.original().cloned();
        self.dirty = false;
        self.changed_lines.clear();
        Ok(())
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Set the file path (used by backup recovery without triggering save).
    pub fn set_path(&mut self, path: PathBuf) {
        self.language = detect_language(Some(&path));
        self.path = Some(path);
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

    /// Whether saving would fall back from the selected code page to UTF-8
    /// (the configured encoding cannot represent the current text).
    pub fn would_fallback_to_utf8(&self) -> bool {
        self.to_document().would_fallback_to_utf8()
    }

    pub fn set_encoding(&mut self, encoding: Encoding) {
        if self.read_only {
            return;
        }
        if self.encoding != encoding {
            self.encoding = encoding;
            self.dirty = true;
        }
    }

    pub fn eol(&self) -> Eol {
        self.eol
    }

    /// Change the document EOL mode: converts every line ending to `eol`.
    /// The conversion is recorded on the undo stack (Ctrl+Z restores the
    /// previous per-line endings and the EOL mode).
    pub fn set_eol(&mut self, eol: Eol) {
        if self.read_only {
            return;
        }
        let newline_count = self.text().bytes().filter(|&b| b == b'\n').count();
        let old_endings = if self.line_endings.len() == newline_count {
            self.line_endings.clone()
        } else {
            vec![self.eol; newline_count]
        };
        if self.eol != eol || old_endings.iter().any(|&e| e != eol) {
            let new_endings = vec![eol; newline_count];
            self.undo_stack.push(HistoryEntry::Single(Box::new(Edit {
                start: 0,
                removed: String::new(),
                inserted: String::new(),
                removed_endings: old_endings,
                inserted_endings: new_endings.clone(),
                changed_lines: self.changed_lines.clone(),
                caret_before: PrimaryCaret {
                    anchor: self.anchor,
                    head: self.head,
                    anchor_virtual: self.anchor_virtual,
                    head_virtual: self.head_virtual,
                },
                caret_after: PrimaryCaret {
                    anchor: self.anchor,
                    head: self.head,
                    anchor_virtual: self.anchor_virtual,
                    head_virtual: self.head_virtual,
                },
                extra_carets_before: self.extra_carets.clone(),
                extra_carets_after: self.extra_carets.clone(),
                extra_caret_virtuals_before: self.extra_caret_virtuals.clone(),
                extra_caret_virtuals_after: self.extra_caret_virtuals.clone(),
                bookmarks_before: self.bookmarks.clone(),
                bookmarks_after: self.bookmarks.clone(),
                eol_before: self.eol,
                eol_after: eol,
            })));
            self.redo_stack.clear();
            self.eol = eol;
            self.line_endings = new_endings;
            self.dirty = true;
        }
    }

    /// Line ending of `line` (0-based), or `None` if the line has no terminator.
    pub fn line_ending(&self, line: usize) -> Option<Eol> {
        self.line_endings.get(line).copied()
    }

    /// Whether the document mixes line endings.
    pub fn has_mixed_eol(&self) -> bool {
        self.line_endings.iter().any(|&e| e != self.eol)
    }

    pub fn tab_width(&self) -> usize {
        self.tab_width
    }

    pub fn set_tab_width(&mut self, tab_width: usize) {
        self.tab_width = tab_width.max(1);
    }

    pub fn use_spaces(&self) -> bool {
        self.use_spaces
    }

    pub fn set_use_spaces(&mut self, use_spaces: bool) {
        self.use_spaces = use_spaces;
    }

    /// Current auto-indent mode.
    pub fn auto_indent(&self) -> AutoIndentMode {
        self.auto_indent
    }

    /// Set the auto-indent mode.
    pub fn set_auto_indent(&mut self, auto_indent: AutoIndentMode) {
        self.auto_indent = auto_indent;
    }

    /// Whether Backspace unindents to the previous tab stop in leading space.
    pub fn set_backspace_unindent(&mut self, backspace_unindent: bool) {
        self.backspace_unindent = backspace_unindent;
    }

    pub fn language(&self) -> Language {
        self.language
    }

    /// Set the language (model name resolved through the language table).
    pub fn set_language(&mut self, language: Language) {
        self.language = language;
    }

    /// Set the language by model name (e.g. `"cpp"`).
    pub fn set_language_by_name(&mut self, name: &str) {
        self.language = Language::from_name(name);
    }

    /// File content flags read with the document.
    pub fn file_variables(&self) -> &FileVariables {
        &self.file_variables
    }

    /// Apply the document's file variables (Emacs/Vim `tab-width` and
    /// `indent-tabs-mode`) on top of the current settings. Call this *after*
    /// the configured defaults have been set, so the file's own values win.
    pub fn apply_file_variables(&mut self) {
        if let Some(tab_width) = self.file_variables.tab_width {
            self.set_tab_width(tab_width);
        }
        if let Some(tabs_as_spaces) = self.file_variables.tabs_as_spaces {
            self.set_use_spaces(tabs_as_spaces);
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Mark the document as having unsaved changes (used by backup recovery).
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// Whether the last `save_as` wrote UTF-8 because the selected code page
    /// could not represent the document.
    pub fn last_save_fell_back(&self) -> bool {
        self.last_save_fell_back
    }

    /// Whether editing is blocked by the view-level read-only flag.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Toggle the view-level read-only flag (does not touch the file).
    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    /// Monotonic counter bumped on every text change.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Lowest line affected by the most recent change.
    pub fn change_line(&self) -> usize {
        self.change_line
    }

    /// Highest line affected by the most recent change.
    pub fn change_end_line(&self) -> usize {
        self.change_end_line
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn char_len(&self) -> usize {
        self.rope.len_chars()
    }

    /// Number of words (whitespace-separated runs of non-space characters).
    pub fn word_count(&self) -> usize {
        let mut count = 0usize;
        let mut in_word = false;
        for chunk in self.rope.chunks() {
            for c in chunk.chars() {
                if c.is_whitespace() {
                    in_word = false;
                } else if !in_word {
                    count += 1;
                    in_word = true;
                }
            }
        }
        count
    }

    /// Number of paragraphs (runs of non-blank lines).
    pub fn paragraph_count(&self) -> usize {
        let mut count = 0usize;
        let mut in_para = false;
        for line in self.rope.lines() {
            let blank = line.chars().all(|c| c.is_whitespace());
            if blank {
                in_para = false;
            } else if !in_para {
                count += 1;
                in_para = true;
            }
        }
        count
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

    /// Leading-whitespace width of `line`, or `None` when the line is blank
    /// (only whitespace). Avoids allocating the line text (used by fold
    /// computation, which runs over every line).
    pub fn line_indent(&self, line: usize) -> Option<usize> {
        if line >= self.rope.len_lines() {
            return None;
        }
        let mut indent = 0usize;
        for c in self.rope.line(line).chars() {
            match c {
                ' ' | '\t' => indent += 1,
                '\n' | '\r' => return None, // blank line
                _ => return Some(indent),
            }
        }
        // Line with no trailing newline and only whitespace.
        None
    }

    /// Indentation width of every line (bounded allocation, no per-line text).
    pub fn line_indents(&self) -> Vec<Option<usize>> {
        let n = self.rope.len_lines();
        (0..n).map(|i| self.line_indent(i)).collect()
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
        let ((start, _), (end, _)) = self.ordered_selection();
        (start, end)
    }

    pub fn has_selection(&self) -> bool {
        self.anchor != self.head || self.anchor_virtual != self.head_virtual
    }

    pub fn anchor(&self) -> usize {
        self.anchor
    }

    pub fn head(&self) -> usize {
        self.head
    }

    /// Virtual columns beyond the line end for the head / anchor.
    pub fn head_virtual(&self) -> usize {
        self.head_virtual
    }

    pub fn anchor_virtual(&self) -> usize {
        self.anchor_virtual
    }

    /// Whether either endpoint currently has virtual spaces.
    pub fn has_virtual_space(&self) -> bool {
        self.head_virtual > 0 || self.anchor_virtual > 0
    }

    /// Remove virtual spaces from the endpoints and every secondary caret
    /// (e.g. when the preference is disabled or before a non-virtual
    /// operation).
    pub fn clear_virtual_space(&mut self) {
        self.head_virtual = 0;
        self.anchor_virtual = 0;
        let pairs = self
            .extra_caret_pairs()
            .into_iter()
            .map(|(position, _)| (position, 0))
            .collect();
        self.set_extra_carets(pairs);
    }

    /// Ordered selection endpoints with their virtual spaces.
    fn ordered_selection(&self) -> ((usize, usize), (usize, usize)) {
        let anchor = (self.anchor, self.anchor_virtual);
        let head = (self.head, self.head_virtual);
        if anchor <= head {
            (anchor, head)
        } else {
            (head, anchor)
        }
    }

    /// Virtual spaces of the ordered selection start and end.
    pub fn selection_virtual(&self) -> (usize, usize) {
        let ((_, sv), (_, ev)) = self.ordered_selection();
        (sv, ev)
    }

    /// Line-end character index for the line containing `pos`.
    fn line_end_at(&self, pos: usize) -> usize {
        self.line_char_range(self.line_of_char(pos))
            .map(|(_, end)| end)
            .unwrap_or(pos)
    }

    fn clamp_virtual(&self, pos: usize, virtual_space: usize) -> usize {
        if virtual_space > 0 && pos == self.line_end_at(pos) {
            virtual_space
        } else {
            0
        }
    }

    /// Whether the selection is reversed (anchor after head, including virtual
    /// space ordering).
    pub fn selection_reversed(&self) -> bool {
        (self.head, self.head_virtual) < (self.anchor, self.anchor_virtual)
    }

    pub fn selected_text(&self) -> String {
        if let Some((l1, c1, l2, c2)) = self.rect_bounds() {
            if c1 == c2 {
                return String::new();
            }
            let mut out = Vec::new();
            for line in l1..=l2 {
                if let Some((start, end)) = self.line_char_range(line) {
                    let len = end - start;
                    let a = start + c1.min(len);
                    let b = start + c2.min(len).max(c1.min(len));
                    let mut piece = self.text_in_char_range(a, b);
                    let width = c2.saturating_sub(c1);
                    let actual = b - a;
                    if actual < width {
                        piece.push_str(&" ".repeat(width - actual));
                    }
                    out.push(piece);
                }
            }
            return out.join("\n");
        }
        let ((spos, sv), (epos, ev)) = self.ordered_selection();
        if spos == epos {
            return " ".repeat(ev.saturating_sub(sv));
        }
        let mut text = self.text_in_char_range(spos, epos);
        if ev > 0 {
            text.push_str(&" ".repeat(ev));
        }
        text
    }

    /// Number of selected characters including virtual spaces (and newlines
    /// between rectangular rows), without allocating the selected string.
    pub fn selected_char_count(&self) -> usize {
        if let Some((l1, c1, l2, c2)) = self.rect_bounds() {
            if c2 <= c1 {
                return 0;
            }
            let width = c2 - c1;
            let rows = l2 - l1 + 1;
            return width * rows + (rows - 1);
        }
        let ((spos, sv), (epos, ev)) = self.ordered_selection();
        if spos == epos {
            ev.saturating_sub(sv)
        } else {
            (epos - spos) + ev
        }
    }

    /// Endpoints of the selection ordered by position and virtual space.
    pub fn selection_positions(&self) -> ((usize, usize), (usize, usize)) {
        self.ordered_selection()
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
        self.anchor_virtual = 0;
        self.head_virtual = 0;
        self.preferred_col = None;
        self.rectangular = false;
        self.clear_extra_carets();
    }

    /// Set a selection with explicit virtual spaces at either endpoint.
    pub fn set_selection_virtual(
        &mut self,
        anchor: usize,
        anchor_virtual: usize,
        head: usize,
        head_virtual: usize,
    ) {
        let len = self.char_len();
        self.anchor = anchor.min(len);
        self.head = head.min(len);
        self.anchor_virtual = self.clamp_virtual(self.anchor, anchor_virtual);
        self.head_virtual = self.clamp_virtual(self.head, head_virtual);
        self.preferred_col = None;
        self.rectangular = false;
        self.clear_extra_carets();
    }

    /// Set a rectangular (column-mode) selection from `anchor` to `head`.
    pub fn set_rect_selection(&mut self, anchor: usize, head: usize) {
        self.set_rect_selection_virtual(anchor, 0, head, 0);
    }

    /// Set a rectangular selection with explicit virtual columns.
    pub fn set_rect_selection_virtual(
        &mut self,
        anchor: usize,
        anchor_virtual: usize,
        head: usize,
        head_virtual: usize,
    ) {
        let len = self.char_len();
        self.anchor = anchor.min(len);
        self.head = head.min(len);
        self.anchor_virtual = self.clamp_virtual(self.anchor, anchor_virtual);
        self.head_virtual = self.clamp_virtual(self.head, head_virtual);
        self.preferred_col = None;
        self.rectangular = true;
        self.clear_extra_carets();
    }

    /// Whether the selection is rectangular (column mode).
    pub fn is_rectangular(&self) -> bool {
        self.rectangular
    }

    /// Rectangular selection bounds `(first_line, first_col, last_line, last_col)`.
    pub fn rect_bounds(&self) -> Option<(usize, usize, usize, usize)> {
        if !self.rectangular {
            return None;
        }
        let (a_line, a_col) = self.line_col_for_char(self.anchor);
        let (h_line, h_col) = self.line_col_for_char(self.head);
        let a_col = a_col + self.anchor_virtual;
        let h_col = h_col + self.head_virtual;
        Some((
            a_line.min(h_line),
            a_col.min(h_col),
            a_line.max(h_line),
            a_col.max(h_col),
        ))
    }

    /// Delete the rectangular selection, returning the first line/column.
    fn delete_rect_selection(&mut self) -> Option<(usize, usize)> {
        let (l1, c1, l2, c2) = self.rect_bounds()?;
        if c1 == c2 {
            // Width-zero rectangular selection: nothing to delete; never fall
            // back to deleting the linear character range. Collapse to the
            // first line's column so it does not turn into a linear selection.
            let caret = self
                .line_char_range(l1)
                .map(|(s, e)| s + c1.min(e - s))
                .unwrap_or(0);
            self.anchor = caret;
            self.head = caret;
            self.rectangular = false;
            self.anchor_virtual = 0;
            self.head_virtual = 0;
            self.preferred_col = None;
            return Some((l1, c1));
        }
        self.run_batch(|ed| {
            for line in (l1..=l2).rev() {
                let Some((start, end)) = ed.line_char_range(line) else {
                    continue;
                };
                let len = end - start;
                let a = start + c1.min(len);
                let b = start + c2.min(len);
                if b > a {
                    ed.replace_chars(a, b, "");
                }
            }
        });
        let caret = self
            .line_char_range(l1)
            .map(|(s, e)| s + c1.min(e - s))
            .unwrap_or(0);
        self.anchor = caret;
        self.head = caret;
        self.anchor_virtual = 0;
        self.head_virtual = 0;
        self.rectangular = false;
        Some((l1, c1))
    }

    /// Move the cursor to `char_idx`. With `extend`, keeps the anchor.
    pub fn set_cursor(&mut self, char_idx: usize, extend: bool) {
        let len = self.char_len();
        let idx = char_idx.min(len);
        self.head = idx;
        self.head_virtual = 0;
        if !extend {
            self.anchor = idx;
            self.anchor_virtual = 0;
            self.rectangular = false;
        }
        self.preferred_col = None;
        self.clear_extra_carets();
    }

    /// Move the cursor to `char_idx` plus virtual spaces beyond a line end.
    pub fn set_cursor_virtual(&mut self, char_idx: usize, virtual_space: usize, extend: bool) {
        let len = self.char_len();
        let idx = char_idx.min(len);
        let virtual_space = self.clamp_virtual(idx, virtual_space);
        self.head = idx;
        self.head_virtual = virtual_space;
        if !extend {
            self.anchor = idx;
            self.anchor_virtual = virtual_space;
            self.rectangular = false;
        }
        self.preferred_col = None;
        self.clear_extra_carets();
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.head = self.char_len();
        self.anchor_virtual = 0;
        self.head_virtual = 0;
        self.preferred_col = None;
        self.rectangular = false;
        self.clear_extra_carets();
    }

    /// Insert `text` at the cursor, replacing the selection.
    pub fn insert_str(&mut self, text: &str) {
        if self.read_only {
            return;
        }
        let normalized = normalize_input(text);
        if normalized.is_empty() {
            return;
        }
        if let Some((l1, c1, l2, c2)) = self.rect_bounds() {
            // Replace the rectangular block with the text on every line,
            // padding lines shorter than the left column with spaces.
            self.run_batch(|ed| {
                for line in (l1..=l2).rev() {
                    if let Some((start, end)) = ed.line_char_range(line) {
                        let len = end - start;
                        let a = start + c1.min(len);
                        let b = start + c2.min(len).max(c1.min(len));
                        let pad = " ".repeat(c1.saturating_sub(len));
                        let replacement = format!("{pad}{normalized}");
                        ed.replace_chars(a, b, &replacement);
                    }
                }
            });
            let caret = self
                .line_char_range(l1)
                .map(|(s, e)| {
                    let col = c1 + normalized.chars().count();
                    s + col.min(e - s)
                })
                .unwrap_or(0);
            self.anchor = caret;
            self.head = caret;
            self.anchor_virtual = 0;
            self.head_virtual = 0;
            self.rectangular = false;
            self.preferred_col = None;
            return;
        }
        let was_virtual = self.has_virtual_space();
        let leading = self.take_virtual_insert_spaces();
        let had_virtual = was_virtual || !leading.is_empty();
        let insertion = if leading.is_empty() {
            normalized
        } else {
            format!("{leading}{normalized}")
        };
        let (start, end) = self.selection();
        if start == end {
            // Coalesce consecutive single-line typing into one undo step unless
            // virtual spaces were realized (those must not merge with a prior
            // edit before the caret moved into virtual space).
            if self.edit_batch.is_none()
                && !had_virtual
                && !insertion.contains('\n')
                && let Some(HistoryEntry::Single(last)) = self.undo_stack.last_mut()
            {
                let last_len = last.inserted.chars().count();
                if last.removed.is_empty()
                    && !last.inserted.contains('\n')
                    && last.start + last_len == self.head
                    && last.eol_before == last.eol_after
                    && last.removed_endings == last.inserted_endings
                {
                    self.rope.insert(self.head, &insertion);
                    last.inserted.push_str(&insertion);
                    self.head += insertion.chars().count();
                    self.anchor = self.head;
                    last.caret_after = PrimaryCaret {
                        anchor: self.head,
                        head: self.head,
                        anchor_virtual: 0,
                        head_virtual: 0,
                    };
                    self.redo_stack.clear();
                    self.dirty = true;
                    self.preferred_col = None;
                    // Must bump the version so UI caches (lexer,
                    // autocomplete, smart-match, outline) re-compute.
                    self.version = self.version.wrapping_add(1);
                    let line = self.rope.char_to_line(self.head);
                    self.record_changed_line_range(line, line);
                    self.changed_lines.insert(line);
                    return;
                }
            }
        }
        let new_head = self.replace_range_internal(start, end, &insertion);
        self.anchor = new_head;
        self.head = new_head;
        self.anchor_virtual = 0;
        self.head_virtual = 0;
        self.preferred_col = None;
    }

    /// Replace a character range with `text` and put the cursor after it.
    pub fn replace_chars(&mut self, start: usize, end: usize, text: &str) {
        if self.read_only {
            return;
        }
        let normalized = normalize_input(text);
        let new_head = self.replace_range_internal(start, end, &normalized);
        self.anchor = new_head;
        self.head = new_head;
        self.anchor_virtual = 0;
        self.head_virtual = 0;
        self.preferred_col = None;
    }

    /// Replace a range, routing through [`Self::insert_str`] when the range
    /// matches a selection/caret that is currently in virtual space (so
    /// virtual spaces are realized and a pure virtual selection is replaced).
    /// Returns the new caret position.
    pub fn replace_chars_virtual_aware(&mut self, start: usize, end: usize, text: &str) -> usize {
        if self.read_only {
            return self.head;
        }
        let normalized = normalize_input(text);
        if self.is_rectangular() && self.selection() == (start, end) {
            if normalized.is_empty() {
                self.delete_rect_selection();
                self.anchor_virtual = 0;
                self.head_virtual = 0;
                return self.head;
            }
            self.insert_str(text);
            return self.head;
        }
        if self.has_virtual_space() && self.selection() == (start, end) {
            if normalized.is_empty() {
                if self.has_selection() {
                    let ((spos, sv), (epos, _)) = self.ordered_selection();
                    if spos < epos {
                        let new_head = self.replace_range_internal(spos, epos, "");
                        self.anchor = new_head;
                        self.head = new_head;
                        self.anchor_virtual = 0;
                        self.head_virtual = 0;
                    } else {
                        // Pure virtual selection: collapse to its start.
                        self.anchor = spos;
                        self.head = spos;
                        self.anchor_virtual = sv;
                        self.head_virtual = sv;
                    }
                    self.preferred_col = None;
                }
                return self.head;
            }
            self.insert_str(text);
            return self.head;
        }
        self.replace_chars(start, end, text);
        self.head
    }

    fn splice_endings(&mut self, line: usize, remove_count: usize, insert: &[Eol]) -> Vec<Eol> {
        let line = line.min(self.line_endings.len());
        let end = (line + remove_count).min(self.line_endings.len());
        let removed: Vec<Eol> = self.line_endings[line..end].to_vec();
        self.line_endings.splice(line..end, insert.iter().copied());
        removed
    }

    /// Shift bookmarked line numbers to follow their lines after a text
    /// change that removed `removed_lines` and inserted `inserted_lines` line
    /// breaks starting at `line`.
    fn shift_bookmarks(&mut self, line: usize, removed_lines: usize, inserted_lines: usize) {
        if self.bookmarks.is_empty() || removed_lines == inserted_lines {
            return;
        }
        let delta = inserted_lines as isize - removed_lines as isize;
        let removed_end = line + removed_lines;
        let last_line = self.rope.len_lines().saturating_sub(1);
        let mut shifted = BTreeSet::new();
        for &b in &self.bookmarks {
            let nb = if b < line {
                b
            } else if b <= removed_end {
                line
            } else {
                (b as isize + delta).max(0) as usize
            };
            shifted.insert(nb.min(last_line));
        }
        self.bookmarks = shifted;
    }

    /// Pairs of `(position, virtual_space)` for every secondary caret.
    fn extra_caret_pairs(&self) -> Vec<(usize, usize)> {
        self.extra_carets
            .iter()
            .copied()
            .zip(self.extra_caret_virtuals.iter().copied())
            .collect()
    }

    /// Replace the secondary carets from `(position, virtual_space)` pairs,
    /// clamping both to the current document and keeping them sorted.
    fn set_extra_carets(&mut self, mut pairs: Vec<(usize, usize)>) {
        let len = self.char_len();
        for pair in &mut pairs {
            pair.0 = pair.0.min(len);
            pair.1 = self.clamp_virtual(pair.0, pair.1);
        }
        pairs.sort_unstable();
        pairs.dedup();
        self.extra_carets = pairs.iter().map(|pair| pair.0).collect();
        self.extra_caret_virtuals = pairs.iter().map(|pair| pair.1).collect();
    }

    /// Clamp secondary caret positions and virtual spaces to the current text.
    fn clamp_extra_carets(&mut self) {
        let pairs = self.extra_caret_pairs();
        self.set_extra_carets(pairs);
    }

    /// Run `f`, grouping every edit it performs into one undo step.
    fn run_batch<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let outer = self.edit_batch.is_none();
        if outer {
            self.edit_batch = Some(Vec::new());
            self.batch_change_range = None;
        }
        let result = f(self);
        if outer {
            let edits = self.edit_batch.take().unwrap_or_default();
            if !edits.is_empty() {
                self.undo_stack.push(HistoryEntry::Batch(edits));
                self.redo_stack.clear();
            }
            self.flush_batch_change_range();
        }
        result
    }

    /// Record the inclusive line range changed by the current edit.
    fn record_changed_line_range(&mut self, start_line: usize, end_line: usize) {
        let lo = start_line.min(end_line);
        let hi = start_line.max(end_line);
        if self.edit_batch.is_some() || self.batch_change_range.is_some() {
            let (cur_lo, cur_hi) = self.batch_change_range.unwrap_or((usize::MAX, 0));
            self.batch_change_range = Some((cur_lo.min(lo), cur_hi.max(hi)));
        } else {
            self.change_line = lo;
            self.change_end_line = hi;
        }
    }

    fn flush_batch_change_range(&mut self) {
        if let Some((lo, hi)) = self.batch_change_range.take()
            && lo != usize::MAX
        {
            self.change_line = lo;
            self.change_end_line = hi;
        }
    }

    fn replace_range_internal(&mut self, start: usize, end: usize, inserted: &str) -> usize {
        self.replace_range_internal_with_endings(start, end, inserted, None)
    }

    fn replace_range_internal_with_endings(
        &mut self,
        start: usize,
        end: usize,
        inserted: &str,
        forced_endings: Option<Vec<Eol>>,
    ) -> usize {
        if self.read_only {
            return start.min(self.char_len());
        }
        let caret_before = PrimaryCaret {
            anchor: self.anchor,
            head: self.head,
            anchor_virtual: self.anchor_virtual,
            head_virtual: self.head_virtual,
        };
        let len = self.char_len();
        let start = start.min(len);
        let end = end.min(len).max(start);
        let removed: String = self.rope.slice(start..end).to_string();
        let removed_newlines = removed.bytes().filter(|&b| b == b'\n').count();
        let inserted_newlines = inserted.bytes().filter(|&b| b == b'\n').count();
        let line = self.rope.char_to_line(start);
        // Reuse the removed line endings for inserted lines where possible so
        // mixed-EOL documents keep their endings across edits.
        let inserted_endings = if let Some(endings) = forced_endings {
            endings
        } else if inserted_newlines == 0 {
            Vec::new()
        } else if removed_newlines > 0 {
            let mut endings: Vec<Eol> = self
                .line_endings
                .iter()
                .copied()
                .skip(line)
                .take(removed_newlines)
                .collect();
            let fallback = endings
                .last()
                .copied()
                .or_else(|| self.line_endings.get(line).copied())
                .unwrap_or(self.eol);
            while endings.len() < inserted_newlines {
                endings.push(fallback);
            }
            endings.truncate(inserted_newlines);
            endings
        } else {
            let fallback = self.line_endings.get(line).copied().unwrap_or(self.eol);
            vec![fallback; inserted_newlines]
        };
        let removed_endings = self.splice_endings(line, removed_newlines, &inserted_endings);
        if !removed.is_empty() {
            self.rope.remove(start..end);
        }
        if !inserted.is_empty() {
            self.rope.insert(start, inserted);
        }
        let bookmarks_before = self.bookmarks.clone();
        self.shift_bookmarks(line, removed_newlines, inserted_newlines);
        let bookmarks_after = self.bookmarks.clone();
        let inserted_chars = inserted.chars().count();
        let extra_carets_before = self.extra_carets.clone();
        let extra_caret_virtuals_before = self.extra_caret_virtuals.clone();
        let delta = inserted_chars as isize - (end - start) as isize;
        let mapped_pairs: Vec<(usize, usize)> = self
            .extra_carets
            .iter()
            .copied()
            .zip(self.extra_caret_virtuals.iter().copied())
            .map(|(caret, virtual_space)| {
                if start == end {
                    if caret == start && inserted_chars > 0 {
                        let consumed = virtual_space.min(inserted_chars);
                        (caret + consumed, virtual_space - consumed)
                    } else if caret > start {
                        (caret + inserted_chars, virtual_space)
                    } else {
                        (caret, virtual_space)
                    }
                } else if caret < start {
                    (caret, virtual_space)
                } else if caret >= end {
                    ((caret as isize + delta).max(0) as usize, virtual_space)
                } else if caret > start {
                    (start + inserted_chars, 0)
                } else {
                    (caret, 0)
                }
            })
            .collect();
        self.set_extra_carets(mapped_pairs);
        let result_pos = start + inserted_chars;
        let kept: Vec<(usize, usize)> = self
            .extra_caret_pairs()
            .into_iter()
            .filter(|&(position, virtual_space)| !(position == result_pos && virtual_space == 0))
            .collect();
        self.set_extra_carets(kept);
        let result_pos = start + inserted_chars;
        let caret_after = PrimaryCaret {
            anchor: result_pos,
            head: result_pos,
            anchor_virtual: 0,
            head_virtual: 0,
        };
        let edit = Edit {
            start,
            removed,
            inserted: inserted.to_owned(),
            removed_endings,
            inserted_endings,
            changed_lines: self.changed_lines.clone(),
            caret_before,
            caret_after,
            extra_carets_before,
            extra_carets_after: self.extra_carets.clone(),
            extra_caret_virtuals_before,
            extra_caret_virtuals_after: self.extra_caret_virtuals.clone(),
            bookmarks_before,
            bookmarks_after,
            eol_before: self.eol,
            eol_after: self.eol,
        };
        if let Some(batch) = self.edit_batch.as_mut() {
            batch.push(edit);
        } else {
            self.undo_stack.push(HistoryEntry::Single(Box::new(edit)));
            self.redo_stack.clear();
        }
        self.dirty = true;
        self.version = self.version.wrapping_add(1);
        // Change-history marks: the lines touched by this edit.
        let end_line = self
            .rope
            .char_to_line((start + inserted_chars).min(self.rope.len_chars()));
        let last = end_line.max(line);
        self.record_changed_line_range(line, last);
        for l in line..=last {
            self.changed_lines.insert(l);
        }
        self.head_virtual = 0;
        self.anchor_virtual = 0;
        start + inserted_chars
    }

    /// Resolve virtual space before inserting text: a virtual caret / pure
    /// virtual selection collapses to its start and returns the leading spaces
    /// that must be inserted with the text; a real selection drops its virtual
    /// tail. Combining the spaces with the edit keeps them in one undo step.
    fn take_virtual_insert_spaces(&mut self) -> String {
        if !self.has_virtual_space() {
            return String::new();
        }
        let ((spos, sv), (epos, ev)) = self.ordered_selection();
        if spos < epos {
            self.anchor_virtual = 0;
            self.head_virtual = 0;
            return String::new();
        }
        let v = sv.min(ev);
        self.anchor = spos;
        self.head = spos;
        self.anchor_virtual = 0;
        self.head_virtual = 0;
        self.preferred_col = None;
        " ".repeat(v)
    }

    pub fn backspace(&mut self) {
        if self.read_only {
            return;
        }
        if self.delete_rect_selection().is_some() {
            return;
        }
        if self.has_virtual_space() {
            let ((spos, sv), (epos, _)) = self.ordered_selection();
            if spos == epos && self.has_selection() {
                // Pure virtual selection: collapse to its start.
                self.anchor = spos;
                self.head = spos;
                self.anchor_virtual = sv;
                self.head_virtual = sv;
                return;
            }
            if !self.has_selection() && self.head_virtual > 0 {
                self.head_virtual -= 1;
                self.anchor_virtual = self.head_virtual;
                return;
            }
            self.anchor_virtual = 0;
            self.head_virtual = 0;
        }
        let (start, end) = self.selection();
        if start != end {
            let new_head = self.replace_range_internal(start, end, "");
            self.anchor = new_head;
            self.head = new_head;
            self.preferred_col = None;
        } else if self.head > 0 {
            let mut start = self.head - 1;
            if self.backspace_unindent {
                let (line, col) = self.line_col();
                let (line_start, _) = self.line_char_range(line).unwrap_or((0, 0));
                let prefix = self.text_in_char_range(line_start, self.head);
                if !prefix.is_empty() && prefix.chars().all(|c| c == ' ' || c == '\t') {
                    let width = self.tab_width.max(1);
                    let mut visual = 0usize;
                    for c in prefix.chars() {
                        if c == '\t' {
                            visual += width - (visual % width);
                        } else {
                            visual += 1;
                        }
                    }
                    // Distance back to the previous tab stop.
                    let target = if visual == 0 {
                        0
                    } else if visual.is_multiple_of(width) {
                        width
                    } else {
                        visual % width
                    };
                    let mut removed_visual = 0usize;
                    let mut remove_chars = 0usize;
                    for c in prefix.chars().rev() {
                        remove_chars += 1;
                        removed_visual += if c == '\t' { width } else { 1 };
                        if removed_visual >= target {
                            break;
                        }
                    }
                    if remove_chars > 0 && remove_chars <= prefix.chars().count() {
                        start = self.head - remove_chars;
                    }
                    let _ = col;
                }
            }
            let new_head = self.replace_range_internal(start, self.head, "");
            self.anchor = new_head;
            self.head = new_head;
            self.preferred_col = None;
        }
    }

    pub fn delete_forward(&mut self) {
        if self.read_only {
            return;
        }
        if self.delete_rect_selection().is_some() {
            return;
        }
        if self.has_virtual_space() {
            let ((spos, sv), (epos, _)) = self.ordered_selection();
            if spos == epos && self.has_selection() {
                self.anchor = spos;
                self.head = spos;
                self.anchor_virtual = sv;
                self.head_virtual = sv;
                return;
            }
            if !self.has_selection() && self.head_virtual > 0 {
                // Scintilla `Editor::Clear`: realize the virtual spaces, then
                // delete the following character (or just realize them at the
                // end of the document).
                let pos = self.head;
                let spaces = " ".repeat(self.head_virtual);
                let delete_end = (pos + 1).min(self.char_len());
                let new_head = self.replace_range_internal(pos, delete_end, &spaces);
                self.anchor = new_head;
                self.head = new_head;
                self.anchor_virtual = 0;
                self.head_virtual = 0;
                self.preferred_col = None;
                return;
            }
            self.anchor_virtual = 0;
            self.head_virtual = 0;
        }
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

    /// Line index containing `char_idx`.
    pub fn line_of_char(&self, char_idx: usize) -> usize {
        self.rope.char_to_line(char_idx.min(self.char_len()))
    }

    /// Character range of line `line` including its trailing newline (if any).
    pub fn line_full_char_range(&self, line: usize) -> Option<(usize, usize)> {
        if line >= self.rope.len_lines() {
            return None;
        }
        let start = self.rope.line_to_char(line);
        let end = start + self.rope.line(line).len_chars();
        Some((start, end))
    }

    /// First and last (inclusive) lines touched by the selection or caret.
    pub fn selected_line_range(&self) -> (usize, usize) {
        let (start, end) = self.selection();
        let first = self.line_of_char(start);
        let mut last = self.line_of_char(end);
        if last > first && end == self.rope.line_to_char(last) {
            last -= 1;
        }
        (first, last)
    }

    /// Duplicate the current line below itself (Notepad++ Ctrl+D).
    pub fn duplicate_line(&mut self) {
        let (line, col) = self.line_col();
        let Some((start, end)) = self.line_char_range(line) else {
            return;
        };
        let text = self.text_in_char_range(start, end);
        let text_len = text.chars().count();
        let full_end = self
            .line_full_char_range(line)
            .map(|(_, e)| e)
            .unwrap_or(end);
        let has_newline = full_end > end;
        let (insert_at, inserted, dup_start) = if has_newline {
            (full_end, format!("{text}\n"), full_end)
        } else {
            (end, format!("\n{text}"), end + 1)
        };
        let new_head = dup_start + col.min(text_len);
        if has_newline {
            let eol = self.line_endings.get(line).copied().unwrap_or(self.eol);
            self.replace_range_internal_with_endings(
                insert_at,
                insert_at,
                &inserted,
                Some(vec![eol]),
            );
            self.anchor = new_head;
            self.head = new_head;
            self.preferred_col = None;
        } else {
            self.replace_chars(insert_at, insert_at, &inserted);
        }
        self.set_cursor(new_head, false);
    }

    /// Delete the current line including its line break (Notepad++ Ctrl+L).
    pub fn delete_line(&mut self) {
        let (line, _) = self.line_col();
        let Some((start, full_end)) = self.line_full_char_range(line) else {
            return;
        };
        let has_newline = full_end > start && self.rope.char(full_end - 1) == '\n';
        let (del_start, del_end) = if has_newline || line == 0 {
            (start, full_end)
        } else {
            (start - 1, full_end)
        };
        if del_start < del_end {
            self.replace_chars(del_start, del_end, "");
        }
    }

    /// Move the current line (or selected lines) up/down (Ctrl+Shift+Up/Down).
    pub fn move_lines(&mut self, up: bool) -> bool {
        if self.read_only {
            return false;
        }
        let (first, last) = self.selected_line_range();
        let line_count = self.line_count();
        if up {
            if first == 0 {
                return false;
            }
            let prev = first - 1;
            let span_start = self.rope.line_to_char(prev);
            let span_end = self
                .line_full_char_range(last)
                .map(|(_, e)| e)
                .unwrap_or(span_start);
            let prev_text = self.line(prev).unwrap_or_default();
            let block: Vec<String> = (first..=last)
                .map(|l| self.line(l).unwrap_or_default())
                .collect();
            let block = block.join("\n");
            let last_trailing = self
                .line_full_char_range(last)
                .map(|(s, e)| e > s && self.rope.char(e - 1) == '\n')
                .unwrap_or(false);
            let mut new_span = format!("{block}\n{prev_text}");
            if last_trailing {
                new_span.push('\n');
            }
            let delta = -((prev_text.chars().count() + 1) as isize);
            let removed_nl = self
                .text_in_char_range(span_start, span_end)
                .matches('\n')
                .count();
            let mut endings = self.span_line_endings(span_start, removed_nl);
            if !endings.is_empty() {
                endings.rotate_left(1);
            }
            self.apply_block_replace(span_start, span_end, &new_span, delta, Some(endings));
            true
        } else {
            if last + 1 >= line_count {
                return false;
            }
            let next = last + 1;
            let span_start = self.rope.line_to_char(first);
            let span_end = self
                .line_full_char_range(next)
                .map(|(_, e)| e)
                .unwrap_or(span_start);
            let next_text = self.line(next).unwrap_or_default();
            let block: Vec<String> = (first..=last)
                .map(|l| self.line(l).unwrap_or_default())
                .collect();
            let block = block.join("\n");
            let next_trailing = self
                .line_full_char_range(next)
                .map(|(s, e)| e > s && self.rope.char(e - 1) == '\n')
                .unwrap_or(false);
            let mut new_span = format!("{next_text}\n{block}");
            if next_trailing {
                new_span.push('\n');
            }
            let delta = (next_text.chars().count() + 1) as isize;
            let removed_nl = self
                .text_in_char_range(span_start, span_end)
                .matches('\n')
                .count();
            let mut endings = self.span_line_endings(span_start, removed_nl);
            if !endings.is_empty() {
                endings.rotate_right(1);
            }
            self.apply_block_replace(span_start, span_end, &new_span, delta, Some(endings));
            true
        }
    }

    fn apply_block_replace(
        &mut self,
        start: usize,
        end: usize,
        text: &str,
        delta: isize,
        endings: Option<Vec<Eol>>,
    ) {
        let anchor_rel = self.anchor as isize - start as isize;
        let head_rel = self.head as isize - start as isize;
        self.replace_range_internal_with_endings(start, end, &normalize_input(text), endings);
        let len = self.char_len() as isize;
        self.anchor = (start as isize + anchor_rel + delta).clamp(0, len) as usize;
        self.head = (start as isize + head_rel + delta).clamp(0, len) as usize;
    }

    /// Line endings currently attached to the newline range beginning at
    /// `start` (for `count` line breaks).
    fn span_line_endings(&self, start: usize, count: usize) -> Vec<Eol> {
        let line = self.rope.char_to_line(start.min(self.char_len()));
        let fallback = self.line_endings.get(line).copied().unwrap_or(self.eol);
        let mut out: Vec<Eol> = self
            .line_endings
            .iter()
            .skip(line)
            .take(count)
            .copied()
            .collect();
        while out.len() < count {
            out.push(fallback);
        }
        out
    }

    /// Insert a line break, copying the current line's leading whitespace
    /// (Notepad++ auto-indent).
    pub fn insert_newline_auto_indent(&mut self) {
        if self.read_only {
            return;
        }
        if self.auto_indent == AutoIndentMode::None {
            self.insert_str("\n");
            return;
        }
        let leading = self.take_virtual_insert_spaces();
        let (line, col) = self.line_col();
        let (line_start, line_end) = self.line_char_range(line).unwrap_or((0, 0));
        let before = format!(
            "{}{}",
            self.text_in_char_range(line_start, line_start + col),
            leading
        );
        let indent: String = before
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        // Increase the indent when the line opens a block (brace or, for
        // Python, a trailing colon).
        let last = before.trim_end().chars().last();
        let is_python = self.language.lexer() == "python";
        let opens = self.auto_indent == AutoIndentMode::Advanced
            && (matches!(last, Some('{') | Some('[') | Some('('))
                || (is_python && last == Some(':')));
        let unit = self.indent_unit();
        // When a matching closer follows the caret (`{|}`), split the braces
        // onto their own lines and leave the caret on the indented middle line.
        let after = self.text_in_char_range(line_start + col, line_end);
        let matching_close = match last {
            Some('{') => Some('}'),
            Some('[') => Some(']'),
            Some('(') => Some(')'),
            _ => None,
        };
        if !is_python && opens && after.chars().next() == matching_close && self.anchor == self.head
        {
            let start = self.head;
            let text = format!("{leading}\n{indent}{unit}\n{indent}");
            self.insert_str(&text);
            let caret =
                start + leading.chars().count() + 1 + indent.chars().count() + unit.chars().count();
            self.set_cursor(caret, false);
            return;
        }
        let mut text = String::with_capacity(leading.len() + indent.len() + unit.len() + 1);
        text.push_str(&leading);
        text.push('\n');
        text.push_str(&indent);
        if opens {
            text.push_str(&unit);
        }
        self.insert_str(&text);
    }

    /// One indent unit: a tab, or `tab_width` spaces when "use spaces" is on.
    pub fn indent_unit(&self) -> String {
        if self.use_spaces {
            " ".repeat(self.tab_width.max(1))
        } else {
            "\t".to_string()
        }
    }

    /// Remove one indent unit from the current line when a closing brace is
    /// typed on a line that otherwise contains only whitespace. Returns whether
    /// anything changed.
    pub fn dedent_for_closing(&mut self) -> bool {
        if self.read_only || self.auto_indent != AutoIndentMode::Advanced {
            return false;
        }
        let (line, col) = self.line_col();
        let (line_start, _) = self.line_char_range(line).unwrap_or((0, 0));
        let before = self.text_in_char_range(line_start, line_start + col);
        // Only dedent when the line so far is whitespace only.
        if !before.chars().all(|c| c == ' ' || c == '\t') || before.is_empty() {
            return false;
        }
        let unit = self.indent_unit();
        if let Some(stripped) = before.strip_suffix(&unit) {
            let new_len = stripped.chars().count();
            let start = line_start + new_len;
            self.replace_chars(start, line_start + before.chars().count(), "");
            true
        } else if before.ends_with('\t') {
            let start = line_start + before.chars().count() - 1;
            self.replace_chars(start, line_start + before.chars().count(), "");
            true
        } else {
            false
        }
    }

    /// Number of spaces needed to reach the next tab stop from `col`.
    pub fn spaces_to_tab_stop(&self, col: usize) -> usize {
        let width = self.tab_width.max(1);
        let (line, _) = self.line_col();
        let (line_start, _) = self.line_char_range(line).unwrap_or((0, 0));
        let mut visual = 0;
        for c in self
            .text_in_char_range(line_start, line_start + col)
            .chars()
        {
            if c == '\t' {
                visual += width - (visual % width);
            } else {
                visual += 1;
            }
        }
        visual += self.head_virtual;
        width - (visual % width)
    }

    /// Tab key: indent selected lines, or insert a tab / spaces at the caret.
    pub fn insert_tab(&mut self) {
        let (start, end) = self.selection();
        if start != end {
            let (first, last) = self.selected_line_range();
            if first != last {
                self.indent_lines();
                return;
            }
        }
        if self.use_spaces {
            let (_, col) = self.line_col();
            let n = self.spaces_to_tab_stop(col);
            self.insert_str(&" ".repeat(n));
        } else {
            self.insert_str("\t");
        }
    }

    /// Indent all selected lines (or the current line) by one tab stop.
    pub fn indent_lines(&mut self) {
        if self.read_only {
            return;
        }
        let (first, last) = self.selected_line_range();
        let Some((span_start, _)) = self.line_full_char_range(first) else {
            return;
        };
        let span_end = self
            .line_full_char_range(last)
            .map(|(_, e)| e)
            .unwrap_or(span_start);
        let indent = if self.use_spaces {
            " ".repeat(self.tab_width)
        } else {
            "\t".to_string()
        };
        let indent_chars = indent.chars().count();
        let span_text = self.text_in_char_range(span_start, span_end);
        let (body, trailing) = match span_text.strip_suffix('\n') {
            Some(body) => (body, true),
            None => (span_text.as_str(), false),
        };
        let new_body = body
            .split('\n')
            .map(|l| format!("{indent}{l}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut new_span = new_body;
        if trailing {
            new_span.push('\n');
        }
        let map = |pos: usize| -> usize {
            let line = self.line_of_char(pos);
            if line < first {
                pos
            } else if line > last {
                pos + indent_chars * (last - first + 1)
            } else {
                pos + indent_chars * (line - first + 1)
            }
        };
        let anchor = map(self.anchor);
        let head = map(self.head);
        self.replace_chars(span_start, span_end, &new_span);
        self.anchor = anchor.min(self.char_len());
        self.head = head.min(self.char_len());
        self.preferred_col = None;
    }

    /// Remove one indent level from all selected lines (Shift+Tab).
    /// Insert `text` at the caret column on every line in the selected line
    /// range (Notepad++'s Column Editor).
    ///
    /// When `start_number` is `Some`, every `\i` in `text` is replaced by a
    /// number that starts at `start_number` and increases by `increment` per
    /// line (top to bottom). Returns the number of lines changed.
    pub fn insert_column(
        &mut self,
        text: &str,
        start_number: Option<i64>,
        increment: i64,
    ) -> usize {
        if self.read_only {
            return 0;
        }
        let (first, last) = self.selected_line_range();
        let col = self.line_col().1;
        let (anchor, head) = (self.anchor, self.head);
        let anchor_line = self.line_of_char(anchor);
        let head_line = self.line_of_char(head);
        let anchor_start = self
            .line_char_range(anchor_line)
            .map(|(s, _)| s)
            .unwrap_or(0);
        let head_start = self.line_char_range(head_line).map(|(s, _)| s).unwrap_or(0);
        let old_lines: Vec<(usize, usize)> = (first..=last)
            .map(|line| self.line_char_range(line).unwrap_or((0, 0)))
            .collect();
        let mut pieces = Vec::new();
        let mut number = start_number.unwrap_or(0);
        for _ in first..=last {
            let mut piece = text.to_string();
            if start_number.is_some() {
                piece = piece.replace("\\i", &number.to_string());
                number += increment;
            }
            pieces.push(piece);
        }
        let mut changed = 0;
        self.run_batch(|ed| {
            for (offset, piece) in pieces.iter().enumerate().rev() {
                let line = first + offset;
                let Some((line_start, line_end)) = ed.line_char_range(line) else {
                    continue;
                };
                let line_len = line_end - line_start;
                let at = line_start + col.min(line_len);
                if !piece.is_empty() {
                    ed.replace_chars(at, at, piece);
                    changed += 1;
                }
            }
        });
        let map_pos = |pos: usize, line: usize, line_start: usize| -> usize {
            if line < first {
                return pos;
            }
            let offset = pos.saturating_sub(line_start);
            let mut shift = 0usize;
            for (idx, &(start, len)) in old_lines.iter().enumerate() {
                let l = first + idx;
                let plen = pieces[idx].chars().count();
                if l < line {
                    shift += plen;
                } else if l == line {
                    let insert_col = col.min(len);
                    let _ = start;
                    if offset > insert_col {
                        shift += plen;
                    }
                }
            }
            pos + shift
        };
        let len = self.char_len();
        self.anchor = map_pos(anchor, anchor_line, anchor_start).min(len);
        self.head = map_pos(head, head_line, head_start).min(len);
        self.preferred_col = None;
        changed
    }

    /// The bracket at/next to the caret and its match, as `(open, close)` char
    /// indices.
    pub fn matching_bracket(&self) -> Option<(usize, usize)> {
        let len = self.char_len();
        for pos in [self.head.checked_sub(1), Some(self.head)] {
            let Some(pos) = pos else { continue };
            if pos >= len {
                continue;
            }
            let c = self.rope.char(pos);
            if let Some(close) = opener_for(c)
                && let Some(m) = self.find_bracket_match(pos, c, close, true)
            {
                return Some((pos, m));
            }
            if let Some(open) = closer_for(c)
                && let Some(m) = self.find_bracket_match(pos, open, c, false)
            {
                return Some((m, pos));
            }
        }
        None
    }

    fn find_bracket_match(
        &self,
        pos: usize,
        open: char,
        close: char,
        forward: bool,
    ) -> Option<usize> {
        let len = self.char_len();
        let mut depth = 0i32;
        if forward {
            for i in pos..len {
                let c = self.rope.char(i);
                if c == open {
                    depth += 1;
                } else if c == close {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
            }
        } else {
            for i in (0..=pos).rev() {
                let c = self.rope.char(i);
                if c == close {
                    depth += 1;
                } else if c == open {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
            }
        }
        None
    }

    /// Move the caret to the matching bracket. Returns whether it moved.
    pub fn move_to_matching_bracket(&mut self) -> bool {
        if let Some((_, m)) = self.matching_bracket() {
            self.set_cursor(m, false);
            true
        } else {
            false
        }
    }

    /// Insert an opening bracket together with its closing pair, leaving the
    /// caret between them. Returns `false` when `ch` is not an opener or there
    /// is a selection.
    pub fn insert_auto_close(&mut self, ch: char) -> bool {
        if self.read_only {
            return false;
        }
        if self.has_selection() {
            return false;
        }
        let Some(close) = opener_for(ch) else {
            return false;
        };
        let leading = self.take_virtual_insert_spaces();
        let (start, _) = self.selection();
        let text = format!("{leading}{ch}{close}");
        let new_head = self.replace_range_internal(start, start, &text);
        if new_head <= start {
            return false;
        }
        let caret = new_head - 1;
        self.anchor = caret;
        self.head = caret;
        self.anchor_virtual = 0;
        self.head_virtual = 0;
        self.rectangular = false;
        self.preferred_col = None;
        true
    }

    /// If the character after the caret is `ch`, step over it instead of
    /// inserting. Returns whether it skipped.
    pub fn skip_closer(&mut self, ch: char) -> bool {
        if closer_for(ch).is_none() || self.head_virtual > 0 {
            return false;
        }
        let (start, end) = self.selection();
        if start != end || self.has_selection() {
            return false;
        }
        if self.head < self.char_len() && self.rope.char(self.head) == ch {
            self.set_cursor(self.head + 1, false);
            true
        } else {
            false
        }
    }

    /// Secondary caret positions (character indices).
    pub fn extra_carets(&self) -> &[usize] {
        &self.extra_carets
    }

    /// Virtual spaces beyond the line end for each secondary caret (parallel
    /// to [`Self::extra_carets`]).
    pub fn extra_caret_virtuals(&self) -> &[usize] {
        &self.extra_caret_virtuals
    }

    /// Secondary carets as `(position, virtual_space)` pairs.
    pub fn extra_carets_with_virtual(&self) -> Vec<(usize, usize)> {
        self.extra_caret_pairs()
    }

    /// Whether any secondary caret exists.
    pub fn has_extra_carets(&self) -> bool {
        !self.extra_carets.is_empty()
    }

    /// All carets as `(position, virtual_space)` pairs (primary head plus
    /// secondary), sorted and deduped.
    fn all_carets(&self) -> Vec<(usize, usize)> {
        let mut carets = self.extra_caret_pairs();
        carets.push((self.head, self.head_virtual));
        carets.sort_unstable();
        carets.dedup();
        carets
    }

    /// Add a caret on the line below (`below = true`) or above the outermost
    /// caret, keeping the visual column (including virtual space). Returns
    /// whether one was added.
    pub fn add_caret(&mut self, below: bool) -> bool {
        self.add_caret_virtual(below, true)
    }

    /// Add a caret above/below, optionally creating virtual space when the
    /// target line is shorter than the desired visual column.
    pub fn add_caret_virtual(&mut self, below: bool, virtual_space: bool) -> bool {
        let all = self.all_carets();
        let &(base, base_virtual) = if below { all.last().unwrap() } else { &all[0] };
        let (line, col) = self.line_col_for_char(base);
        let target = if below {
            line + 1
        } else {
            match line.checked_sub(1) {
                Some(l) => l,
                None => return false,
            }
        };
        let Some((ls, le)) = self.line_char_range(target) else {
            return false;
        };
        let target_len = le - ls;
        let desired_col = col + base_virtual;
        let (idx, caret_virtual) = if !virtual_space {
            (ls + col.min(target_len), 0)
        } else if desired_col <= target_len {
            (ls + desired_col, 0)
        } else {
            (le, desired_col - target_len)
        };
        self.add_caret_at_virtual(idx, caret_virtual)
    }

    /// Add a secondary caret at `idx`. Returns whether it was added.
    pub fn add_caret_at(&mut self, idx: usize) -> bool {
        self.add_caret_at_virtual(idx, 0)
    }

    /// Add a secondary caret at `idx` plus `virtual_space` beyond a line end.
    /// Returns whether it was added.
    pub fn add_caret_at_virtual(&mut self, idx: usize, virtual_space: usize) -> bool {
        let idx = idx.min(self.char_len());
        let virtual_space = self.clamp_virtual(idx, virtual_space);
        let caret = (idx, virtual_space);
        if caret == (self.head, self.head_virtual) || self.extra_caret_pairs().contains(&caret) {
            return false;
        }
        let mut pairs = self.extra_caret_pairs();
        pairs.push(caret);
        self.set_extra_carets(pairs);
        true
    }

    /// Remove all secondary carets.
    pub fn clear_extra_carets(&mut self) {
        self.extra_carets.clear();
        self.extra_caret_virtuals.clear();
    }

    /// Insert `normalized` at every caret, realizing each caret's own virtual
    /// spaces first (multi-cursor typing).
    fn insert_at_all_carets(&mut self, normalized: &str) {
        let added = normalized.chars().count();
        let carets = self.all_carets();
        let mut shift = 0isize;
        let mut positions = Vec::with_capacity(carets.len());
        self.run_batch(|ed| {
            for (pos, virtual_space) in carets {
                let cur = (pos as isize + shift).max(0) as usize;
                let insertion = if virtual_space > 0 {
                    format!("{}{normalized}", " ".repeat(virtual_space))
                } else {
                    normalized.to_owned()
                };
                let new_head = ed.replace_range_internal(cur, cur, &insertion);
                shift += (virtual_space + added) as isize;
                positions.push((new_head, 0));
            }
        });
        self.finish_multi_virtual(positions);
    }

    /// Insert `text` at every caret (multi-cursor typing).
    pub fn insert_str_multi(&mut self, text: &str) {
        if self.read_only {
            return;
        }
        let normalized = normalize_input(text);
        if normalized.is_empty() {
            return;
        }
        if self.extra_carets.is_empty() {
            self.insert_str(text);
            return;
        }
        self.insert_at_all_carets(&normalized);
    }

    /// Insert a newline with auto-indent at every caret.
    pub fn insert_newline_multi(&mut self) {
        if self.read_only {
            return;
        }
        if self.extra_carets.is_empty() {
            self.insert_newline_auto_indent();
            return;
        }
        self.insert_at_all_carets("\n");
        // Re-indent: find indent of original line for each new position.
        // (Simplified: each caret gets a basic newline.)
    }

    /// Backspace at every caret (multi-cursor). Each caret removes its own
    /// virtual spaces first; otherwise it deletes the preceding character.
    pub fn backspace_multi(&mut self) {
        if self.read_only {
            return;
        }
        if self.extra_carets.is_empty() {
            self.backspace();
            return;
        }
        let carets = self.all_carets();
        let mut shift = 0isize;
        let mut positions = Vec::with_capacity(carets.len());
        self.run_batch(|ed| {
            for (pos, virtual_space) in carets {
                let cur = ((pos as isize + shift).max(0) as usize).min(ed.char_len());
                if virtual_space > 0 {
                    positions.push((cur, virtual_space - 1));
                } else if cur > 0 {
                    ed.replace_range_internal(cur - 1, cur, "");
                    shift -= 1;
                    positions.push((cur - 1, 0));
                } else {
                    positions.push((0, 0));
                }
            }
        });
        self.finish_multi_virtual(positions);
    }

    /// Delete forward at every caret (multi-cursor). Virtual spaces are
    /// realized before deleting; with multiple carets line ends are kept
    /// (matching Scintilla `Editor::Clear`).
    pub fn delete_forward_multi(&mut self) {
        if self.read_only {
            return;
        }
        if self.extra_carets.is_empty() {
            self.delete_forward();
            return;
        }
        let carets = self.all_carets();
        let mut shift = 0isize;
        let mut positions = Vec::with_capacity(carets.len());
        self.run_batch(|ed| {
            for (pos, virtual_space) in carets {
                let cur = ((pos as isize + shift).max(0) as usize).min(ed.char_len());
                let mut caret_pos = cur;
                if virtual_space > 0 {
                    let spaces = " ".repeat(virtual_space);
                    caret_pos = ed.replace_range_internal(cur, cur, &spaces);
                    shift += virtual_space as isize;
                }
                let at_line_end = ed.line_end_at(caret_pos) == caret_pos;
                if caret_pos < ed.char_len() && !at_line_end {
                    ed.replace_range_internal(caret_pos, caret_pos + 1, "");
                    shift -= 1;
                }
                positions.push((caret_pos, 0));
            }
        });
        self.finish_multi_virtual(positions);
    }

    /// Store the sorted caret positions with virtual spaces, keeping the last
    /// as the primary.
    fn finish_multi_virtual(&mut self, mut positions: Vec<(usize, usize)>) {
        let len = self.char_len();
        positions.retain(|&(p, _)| p <= len);
        for pair in &mut positions {
            pair.1 = self.clamp_virtual(pair.0, pair.1);
        }
        positions.sort_unstable();
        positions.dedup();
        let Some(&(head, head_virtual)) = positions.last() else {
            self.head = 0;
            self.anchor = 0;
            self.anchor_virtual = 0;
            self.head_virtual = 0;
            self.preferred_col = None;
            self.clear_extra_carets();
            self.update_last_batch_after_carets();
            return;
        };
        positions.pop();
        self.head = head;
        self.anchor = head;
        self.anchor_virtual = head_virtual;
        self.head_virtual = head_virtual;
        self.preferred_col = None;
        self.set_extra_carets(positions);
        self.update_last_batch_after_carets();
    }

    /// Restore primary and secondary caret positions/virtual columns.
    fn restore_caret_snapshot(
        &mut self,
        primary: PrimaryCaret,
        extra_carets: &[usize],
        extra_virtuals: &[usize],
    ) {
        let len = self.char_len();
        self.anchor = primary.anchor.min(len);
        self.head = primary.head.min(len);
        self.anchor_virtual = self.clamp_virtual(self.anchor, primary.anchor_virtual);
        self.head_virtual = self.clamp_virtual(self.head, primary.head_virtual);
        let mut pairs = Vec::with_capacity(extra_carets.len());
        for (index, &position) in extra_carets.iter().enumerate() {
            let position = position.min(len);
            let virtual_space = extra_virtuals.get(index).copied().unwrap_or(0);
            pairs.push((position, self.clamp_virtual(position, virtual_space)));
        }
        self.set_extra_carets(pairs);
        self.preferred_col = None;
    }

    /// Update the last batch edit's after-caret snapshot once
    /// `finish_multi_virtual` has installed the final multi-caret positions.
    fn update_last_batch_after_carets(&mut self) {
        let caret_after = PrimaryCaret {
            anchor: self.anchor,
            head: self.head,
            anchor_virtual: self.anchor_virtual,
            head_virtual: self.head_virtual,
        };
        let extra_carets_after = self.extra_carets.clone();
        let extra_caret_virtuals_after = self.extra_caret_virtuals.clone();
        if let Some(HistoryEntry::Batch(edits)) = self.undo_stack.last_mut()
            && let Some(last) = edits.last_mut()
        {
            last.caret_after = caret_after;
            last.extra_carets_after = extra_carets_after;
            last.extra_caret_virtuals_after = extra_caret_virtuals_after;
        }
    }

    /// Bookmarked line numbers, ascending.
    pub fn bookmark_lines(&self) -> Vec<usize> {
        self.bookmarks.iter().copied().collect()
    }

    /// Lines changed since the last save, ascending.
    pub fn changed_lines(&self) -> Vec<usize> {
        self.changed_lines.iter().copied().collect()
    }

    /// Whether `line` changed since the last save.
    pub fn is_changed(&self, line: usize) -> bool {
        self.changed_lines.contains(&line)
    }

    /// Next changed line strictly after `line`, wrapping to the top.
    pub fn next_changed_line(&self, line: usize) -> Option<usize> {
        self.changed_lines
            .range((line + 1)..)
            .next()
            .copied()
            .or_else(|| self.changed_lines.iter().next().copied())
    }

    /// Previous changed line strictly before `line`, wrapping to the bottom.
    pub fn prev_changed_line(&self, line: usize) -> Option<usize> {
        self.changed_lines
            .range(..line)
            .next_back()
            .copied()
            .or_else(|| self.changed_lines.iter().next_back().copied())
    }

    /// Clear the change-history marks (called after a successful save).
    pub fn clear_changed_lines(&mut self) {
        self.changed_lines.clear();
    }

    /// Whether `line` is bookmarked.
    pub fn is_bookmarked(&self, line: usize) -> bool {
        self.bookmarks.contains(&line)
    }

    /// Toggle the bookmark on `line`. Returns the new state.
    pub fn toggle_bookmark(&mut self, line: usize) -> bool {
        if self.bookmarks.remove(&line) {
            false
        } else {
            self.bookmarks.insert(line);
            true
        }
    }

    /// Add a bookmark to `line` without toggling an existing one off.
    /// Returns `true` when the line was newly bookmarked.
    pub fn add_bookmark(&mut self, line: usize) -> bool {
        if line >= self.line_count() {
            return false;
        }
        self.bookmarks.insert(line)
    }

    /// Bookmark every line spanned by `matches` (character ranges), matching
    /// Notepad++ `ProcessMarkAll` with "Bookmark line": a zero-length match
    /// bookmarks only the line at its start, and a multi-line match bookmarks
    /// every touched line. Returns the number of newly bookmarked lines.
    pub fn bookmark_match_lines(&mut self, matches: &[(usize, usize)]) -> usize {
        let mut added = 0;
        for &(start, end) in matches {
            let first = self.line_of_char(start);
            let last = if end > start {
                self.line_of_char(end - 1)
            } else {
                first
            };
            for line in first..=last {
                if self.add_bookmark(line) {
                    added += 1;
                }
            }
        }
        added
    }

    /// Remove bookmarks on every line touched by the non-empty character
    /// range `start..end`. An empty range removes nothing (matching upstream
    /// `clearMarks` with an empty In-selection range).
    pub fn clear_bookmarks_in_range(&mut self, start: usize, end: usize) {
        if end <= start {
            return;
        }
        let first = self.line_of_char(start);
        let last = self.line_of_char(end - 1);
        self.bookmarks.retain(|&line| line < first || line > last);
    }

    /// Remove all bookmarks.
    pub fn clear_bookmarks(&mut self) {
        self.bookmarks.clear();
    }

    /// First bookmark strictly after `line`, wrapping to the top.
    pub fn next_bookmark(&self, line: usize) -> Option<usize> {
        self.bookmarks
            .range((line + 1)..)
            .next()
            .copied()
            .or_else(|| self.bookmarks.iter().next().copied())
    }

    /// Last bookmark strictly before `line`, wrapping to the bottom.
    pub fn prev_bookmark(&self, line: usize) -> Option<usize> {
        self.bookmarks
            .range(..line)
            .next_back()
            .copied()
            .or_else(|| self.bookmarks.iter().next_back().copied())
    }

    /// Move the selected text to `target` (a character index). Returns `false`
    /// when there is no selection. The moved text stays selected.
    pub fn move_selection_to(&mut self, target: usize) -> bool {
        if self.read_only {
            return false;
        }
        let (start, end) = self.selection();
        if start == end {
            return false;
        }
        let target = target.min(self.char_len());
        let text = self.text_in_char_range(start, end);
        let sel_len = text.chars().count();
        if target == start || target == end {
            // Dropping the selection at either edge leaves the text unchanged.
            return true;
        }
        let (span_start, span_end, replacement, new_start) = if target < start {
            let middle = self.text_in_char_range(target, start);
            (target, end, format!("{text}{middle}"), target)
        } else if target > end {
            let middle = self.text_in_char_range(end, target);
            (start, target, format!("{middle}{text}"), target - sel_len)
        } else {
            // Target lies inside the selection: moving onto itself is a no-op.
            return true;
        };
        self.replace_range_internal(span_start, span_end, &replacement);
        self.set_selection(new_start, (new_start + sel_len).min(self.char_len()));
        true
    }

    pub fn unindent_lines(&mut self) {
        if self.read_only {
            return;
        }
        let (first, last) = self.selected_line_range();
        let Some((span_start, _)) = self.line_full_char_range(first) else {
            return;
        };
        let span_end = self
            .line_full_char_range(last)
            .map(|(_, e)| e)
            .unwrap_or(span_start);
        let span_text = self.text_in_char_range(span_start, span_end);
        let (body, trailing) = match span_text.strip_suffix('\n') {
            Some(body) => (body, true),
            None => (span_text.as_str(), false),
        };
        let mut removed = Vec::with_capacity(last - first + 1);
        let mut new_lines = Vec::with_capacity(last - first + 1);
        for line in body.split('\n') {
            let mut count = 0;
            if line.starts_with('\t') {
                count = 1;
            } else {
                for c in line.chars().take(self.tab_width) {
                    if c == ' ' {
                        count += 1;
                    } else {
                        break;
                    }
                }
            }
            removed.push(count);
            let byte_offset = line.chars().take(count).map(char::len_utf8).sum();
            new_lines.push(&line[byte_offset..]);
        }
        let total_removed: usize = removed.iter().sum();
        if total_removed == 0 {
            return;
        }
        let mut new_span = new_lines.join("\n");
        if trailing {
            new_span.push('\n');
        }
        let map = |pos: usize| -> usize {
            let line = self.line_of_char(pos);
            if line < first {
                pos
            } else if line > last {
                pos - total_removed
            } else {
                let idx = line - first;
                let line_start = self.rope.line_to_char(line);
                let col = pos - line_start;
                let before: usize = removed[..idx].iter().sum();
                let new_col = col.saturating_sub(removed[idx]);
                line_start - before + new_col
            }
        };
        let anchor = map(self.anchor);
        let head = map(self.head);
        self.replace_chars(span_start, span_end, &new_span);
        self.anchor = anchor.min(self.char_len());
        self.head = head.min(self.char_len());
        self.preferred_col = None;
    }

    // ---- search / replace -------------------------------------------------

    pub fn char_to_byte(&self, char_idx: usize) -> usize {
        self.rope.char_to_byte(char_idx.min(self.char_len()))
    }

    pub fn byte_to_char(&self, byte_idx: usize) -> usize {
        self.rope.byte_to_char(byte_idx.min(self.rope.len_bytes()))
    }

    /// Find the next match from `from` (character index), optionally restricted
    /// to `range_chars`.
    pub fn find_next_from(
        &self,
        pattern: &str,
        opts: &SearchOptions,
        from: usize,
        range_chars: Option<(usize, usize)>,
    ) -> Result<Option<(usize, usize)>, FindError> {
        let text = self.text();
        let from = self.char_to_byte(from);
        let range = range_chars.map(|(s, e)| (self.char_to_byte(s), self.char_to_byte(e)));
        let m = find::find_next(&text, pattern, from, opts, range)?;
        Ok(m.map(|m| (self.byte_to_char(m.start), self.byte_to_char(m.end))))
    }

    /// Find the next match starting at the caret (character indices).
    pub fn find_next(
        &self,
        pattern: &str,
        opts: &SearchOptions,
    ) -> Result<Option<(usize, usize)>, FindError> {
        let range = if opts.search_in_selection && self.has_selection() {
            Some(self.selection())
        } else {
            None
        };
        let from = if opts.direction == Direction::Backward {
            self.selection().0
        } else {
            self.head
        };
        self.find_next_from(pattern, opts, from, range)
    }

    /// All matches in the document (or selection), in character indices.
    pub fn find_all(
        &self,
        pattern: &str,
        opts: &SearchOptions,
    ) -> Result<Vec<(usize, usize)>, FindError> {
        let range = if opts.search_in_selection && self.has_selection() {
            Some(self.selection())
        } else {
            None
        };
        self.find_all_in_range(pattern, opts, range)
    }

    /// All matches within an explicit character range (or the whole document).
    pub fn find_all_in_range(
        &self,
        pattern: &str,
        opts: &SearchOptions,
        range_chars: Option<(usize, usize)>,
    ) -> Result<Vec<(usize, usize)>, FindError> {
        let text = self.text();
        let range = range_chars.map(|(s, e)| (self.char_to_byte(s), self.char_to_byte(e)));
        let matches = find::find_all(&text, pattern, opts, range)?;
        Ok(matches
            .into_iter()
            .map(|m| (self.byte_to_char(m.start), self.byte_to_char(m.end)))
            .collect())
    }

    /// Replace every match (one undo step). Returns the number of replacements.
    pub fn replace_all(
        &mut self,
        pattern: &str,
        replacement: &str,
        opts: &SearchOptions,
    ) -> Result<usize, FindError> {
        let range = if opts.search_in_selection && self.has_selection() {
            Some(self.selection())
        } else {
            None
        };
        self.replace_all_in_range(pattern, replacement, opts, range)
    }

    /// Replace every match inside an explicit character range (or the whole
    /// document) as a single undo step.
    pub fn replace_all_in_range(
        &mut self,
        pattern: &str,
        replacement: &str,
        opts: &SearchOptions,
        range_chars: Option<(usize, usize)>,
    ) -> Result<usize, FindError> {
        if self.read_only {
            return Ok(0);
        }
        let text = self.text();
        let head = self.head;
        let range = range_chars.map(|(s, e)| (self.char_to_byte(s), self.char_to_byte(e)));
        let (new_text, count) = find::replace_all(&text, pattern, replacement, opts, range)?;
        if count > 0 {
            // Map the caret through the replacements that occur at or before it.
            let head_byte = self.char_to_byte(head);
            let map_range = match range {
                Some((rs, re)) if head_byte > rs => {
                    let e = re.min(head_byte);
                    (e > rs).then_some((rs, e))
                }
                Some(_) => None,
                None => None,
            };
            let mapped_head = if range.is_some() && map_range.is_none() {
                head
            } else {
                let (prefix, _) =
                    find::replace_all(&text[..head_byte], pattern, replacement, opts, map_range)?;
                prefix.chars().count()
            };
            let len = self.char_len();
            self.replace_chars(0, len, &new_text);
            let new_len = self.char_len();
            self.set_cursor(mapped_head.min(new_len), false);
        }
        Ok(count)
    }

    pub fn undo(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        let Some(entry) = self.undo_stack.pop() else {
            return false;
        };
        match &entry {
            HistoryEntry::Single(edit) => {
                self.apply_undo_edit(edit);
                self.restore_caret_snapshot(
                    edit.caret_before,
                    &edit.extra_carets_before,
                    &edit.extra_caret_virtuals_before,
                );
            }
            HistoryEntry::Batch(edits) => {
                self.batch_change_range = Some((usize::MAX, 0));
                for edit in edits.iter().rev() {
                    self.apply_undo_edit(edit);
                }
                self.flush_batch_change_range();
                if let Some(first) = edits.first() {
                    self.restore_caret_snapshot(
                        first.caret_before,
                        &first.extra_carets_before,
                        &first.extra_caret_virtuals_before,
                    );
                }
            }
        }
        self.redo_stack.push(entry);
        true
    }

    fn apply_undo_edit(&mut self, edit: &Edit) {
        self.anchor_virtual = 0;
        self.head_virtual = 0;
        let eol_only = edit.inserted.is_empty() && edit.removed.is_empty();
        let len = self.char_len();
        let start = edit.start.min(len);
        let line = self.rope.char_to_line(start);
        let inserted_chars = edit.inserted.chars().count();
        let remove_end = (start + inserted_chars).min(len);
        if remove_end > start {
            self.rope.remove(start..remove_end);
        }
        if !edit.removed.is_empty() {
            self.rope.insert(start, &edit.removed);
        }
        self.splice_endings(line, edit.inserted_endings.len(), &edit.removed_endings);
        let removed_chars = edit.removed.chars().count();
        if !eol_only {
            let new_len = self.rope.len_chars();
            self.head = (start + removed_chars).min(new_len);
            self.anchor = self.head;
            self.preferred_col = None;
        }
        self.eol = edit.eol_before;
        self.bookmarks = edit.bookmarks_before.clone();
        self.dirty = true;
        self.version = self.version.wrapping_add(1);
        let end_line = self
            .rope
            .char_to_line((start + removed_chars).min(self.rope.len_chars()));
        self.record_changed_line_range(line, end_line.max(line));
        self.changed_lines = edit.changed_lines.clone();
        self.extra_carets = edit.extra_carets_before.clone();
        self.extra_caret_virtuals = edit.extra_caret_virtuals_before.clone();
        self.clamp_extra_carets();
    }

    pub fn redo(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        let Some(entry) = self.redo_stack.pop() else {
            return false;
        };
        match &entry {
            HistoryEntry::Single(edit) => {
                self.apply_redo_edit(edit);
                self.restore_caret_snapshot(
                    edit.caret_after,
                    &edit.extra_carets_after,
                    &edit.extra_caret_virtuals_after,
                );
            }
            HistoryEntry::Batch(edits) => {
                self.batch_change_range = Some((usize::MAX, 0));
                for edit in edits {
                    self.apply_redo_edit(edit);
                }
                self.flush_batch_change_range();
                if let Some(last) = edits.last() {
                    self.restore_caret_snapshot(
                        last.caret_after,
                        &last.extra_carets_after,
                        &last.extra_caret_virtuals_after,
                    );
                }
            }
        }
        self.undo_stack.push(entry);
        true
    }

    fn apply_redo_edit(&mut self, edit: &Edit) {
        self.anchor_virtual = 0;
        self.head_virtual = 0;
        let eol_only = edit.inserted.is_empty() && edit.removed.is_empty();
        let len = self.char_len();
        let start = edit.start.min(len);
        let line = self.rope.char_to_line(start);
        let removed_chars = edit.removed.chars().count();
        let remove_end = (start + removed_chars).min(len);
        if remove_end > start {
            self.rope.remove(start..remove_end);
        }
        if !edit.inserted.is_empty() {
            self.rope.insert(start, &edit.inserted);
        }
        self.splice_endings(line, edit.removed_endings.len(), &edit.inserted_endings);
        if !eol_only {
            let new_len = self.rope.len_chars();
            self.head = (start + edit.inserted.chars().count()).min(new_len);
            self.anchor = self.head;
            self.preferred_col = None;
        }
        self.eol = edit.eol_after;
        self.bookmarks = edit.bookmarks_after.clone();
        self.dirty = true;
        self.version = self.version.wrapping_add(1);
        // Mark the lines touched by the re-applied edit.
        let end_line = self
            .rope
            .char_to_line((start + edit.inserted.chars().count()).min(self.rope.len_chars()));
        let last = end_line.max(line);
        self.record_changed_line_range(line, last);
        for l in line..=last {
            self.changed_lines.insert(l);
        }
        self.extra_carets = edit.extra_carets_after.clone();
        self.extra_caret_virtuals = edit.extra_caret_virtuals_after.clone();
        self.clamp_extra_carets();
    }

    /// Move the cursor. `page_lines` is how many lines PageUp/PageDown jump.
    pub fn move_cursor(&mut self, motion: Motion, extend: bool, page_lines: usize) {
        self.move_cursor_virtual(motion, extend, page_lines, false);
    }

    /// Move the cursor, optionally allowing user-accessible virtual space
    /// beyond line ends (Notepad++ `virtualSpace` / Scintilla
    /// `SCVS_USERACCESSIBLE`).
    pub fn move_cursor_virtual(
        &mut self,
        motion: Motion,
        extend: bool,
        page_lines: usize,
        virtual_space: bool,
    ) {
        let len = self.char_len();
        if !virtual_space {
            self.anchor_virtual = 0;
            self.head_virtual = 0;
        }
        if !extend {
            self.rectangular = false;
        }
        self.clear_extra_carets();
        let had_selection = self.has_selection();

        // Collapse selection for horizontal movement when not extending.
        if !extend && had_selection {
            let ((start, start_v), (end, end_v)) = self.ordered_selection();
            match motion {
                Motion::Left => {
                    self.head = start;
                    self.anchor = start;
                    self.head_virtual = start_v;
                    self.anchor_virtual = start_v;
                    self.preferred_col = None;
                    return;
                }
                Motion::Right => {
                    self.head = end;
                    self.anchor = end;
                    self.head_virtual = end_v;
                    self.anchor_virtual = end_v;
                    self.preferred_col = None;
                    return;
                }
                _ => {}
            }
        }

        let (line, col) = self.line_col();
        let current_visual = col + self.head_virtual;
        let line_end = self.line_end_at(self.head);
        match motion {
            Motion::Left => {
                if self.head_virtual > 0 {
                    self.head_virtual -= 1;
                } else {
                    self.head = self.head.saturating_sub(1);
                }
            }
            Motion::Right => {
                if virtual_space && self.head == line_end {
                    self.head_virtual = self.head_virtual.saturating_add(1);
                } else if self.head == line_end && self.head_virtual == 0 {
                    // Not in virtual mode: step over the line break normally.
                    self.head = (self.head + 1).min(len);
                } else if self.head < len {
                    self.head = (self.head + 1).min(len);
                    self.head_virtual = 0;
                }
            }
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => {
                let preferred = if virtual_space {
                    self.preferred_col.unwrap_or(current_visual)
                } else {
                    self.preferred_col.unwrap_or(col)
                };
                let line_count = self.line_count();
                let target_line = match motion {
                    Motion::Up => line.saturating_sub(1),
                    Motion::Down => (line + 1).min(line_count - 1),
                    Motion::PageUp => line.saturating_sub(page_lines.max(1)),
                    Motion::PageDown => (line + page_lines.max(1)).min(line_count - 1),
                    _ => line,
                };
                let (target_start, target_end) =
                    self.line_char_range(target_line).unwrap_or((0, 0));
                let target_len = target_end - target_start;
                if preferred <= target_len {
                    self.head = target_start + preferred;
                    self.head_virtual = 0;
                } else if virtual_space {
                    self.head = target_end;
                    self.head_virtual = preferred - target_len;
                } else {
                    self.head = target_end;
                    self.head_virtual = 0;
                }
                self.preferred_col = Some(preferred);
                if !extend {
                    self.anchor = self.head;
                    self.anchor_virtual = self.head_virtual;
                }
                return;
            }
            Motion::Home => {
                let (line_start, _) = self.line_char_range(line).unwrap_or((0, 0));
                self.head = line_start;
                self.head_virtual = 0;
            }
            Motion::End => {
                let (_, line_end) = self.line_char_range(line).unwrap_or((0, 0));
                self.head = line_end;
                self.head_virtual = 0;
            }
            Motion::DocStart => {
                self.head = 0;
                self.head_virtual = 0;
            }
            Motion::DocEnd => {
                self.head = len;
                self.head_virtual = 0;
            }
            Motion::WordLeft => {
                let mut idx = self.head;
                while idx > 0 && !is_word_char(self.rope.char(idx - 1)) {
                    idx -= 1;
                }
                while idx > 0 && is_word_char(self.rope.char(idx - 1)) {
                    idx -= 1;
                }
                self.head = idx;
                self.head_virtual = 0;
            }
            Motion::WordRight => {
                let mut idx = self.head;
                while idx < len && !is_word_char(self.rope.char(idx)) {
                    idx += 1;
                }
                while idx < len && is_word_char(self.rope.char(idx)) {
                    idx += 1;
                }
                self.head = idx;
                self.head_virtual = 0;
            }
        }
        self.head = self.head.min(len);
        self.head_virtual = self.clamp_virtual(self.head, self.head_virtual);
        if !extend {
            self.anchor = self.head;
            self.anchor_virtual = self.head_virtual;
        } else if !virtual_space {
            self.anchor_virtual = 0;
        }
        self.preferred_col = None;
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

/// Bracket pairs used for matching and auto-close.
const BRACKET_PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];

/// The closing bracket for an opening one.
fn opener_for(c: char) -> Option<char> {
    BRACKET_PAIRS
        .iter()
        .find(|(o, _)| *o == c)
        .map(|(_, cl)| *cl)
}

/// The opening bracket for a closing one.
fn closer_for(c: char) -> Option<char> {
    BRACKET_PAIRS
        .iter()
        .find(|(_, cl)| *cl == c)
        .map(|(o, _)| *o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor_with(text: &str) -> EditorState {
        EditorState::from_document(Document::from_text(text))
    }

    #[test]
    fn auto_indent_after_opening_brace() {
        let mut ed = editor_with("fn f() {");
        ed.set_use_spaces(true);
        ed.set_tab_width(4);
        ed.set_cursor(8, false); // end of line
        ed.insert_newline_auto_indent();
        assert_eq!(ed.text(), "fn f() {\n    ");
    }

    #[test]
    fn enter_between_braces_splits_lines() {
        let mut ed = editor_with("{}");
        ed.set_use_spaces(true);
        ed.set_tab_width(4);
        ed.set_cursor(1, false); // between { and }
        ed.insert_newline_auto_indent();
        assert_eq!(ed.text(), "{\n    \n}");
        // Caret sits at the end of the indented middle line.
        assert_eq!(ed.line_col(), (1, 4));
    }

    #[test]
    fn closing_brace_dedents() {
        let mut ed = editor_with("if x {");
        ed.set_use_spaces(true);
        ed.set_tab_width(4);
        ed.set_cursor(6, false);
        ed.insert_newline_auto_indent();
        assert_eq!(ed.text(), "if x {\n    ");
        assert!(ed.dedent_for_closing());
        assert_eq!(ed.text(), "if x {\n");
    }

    #[test]
    fn read_only_blocks_edits_and_undo() {
        let mut ed = EditorState::new();
        ed.insert_str("hello");
        assert_eq!(ed.text(), "hello");
        ed.set_read_only(true);
        ed.insert_str("X");
        ed.replace_chars(0, 1, "Y");
        ed.set_selection(0, 5);
        ed.backspace();
        assert!(!ed.undo());
        assert_eq!(ed.text(), "hello");
        ed.set_eol(Eol::CrLf);
        // The document remains read-only until explicitly toggled.
        assert!(ed.is_read_only());
        ed.set_read_only(false);
        // The blocked backspace must not have collapsed the selection.
        assert_eq!(ed.selection(), (0, 5));
        ed.insert_str("!");
        assert_eq!(ed.text(), "!");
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
    fn save_keeps_user_selected_language() {
        let dir = std::env::temp_dir().join(format!("npp-editor-lang-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("notes.txt");
        let mut ed = editor_with("int main() {}\n");
        ed.set_language_by_name("cpp");
        ed.save_as(&path).unwrap();
        assert_eq!(ed.language().name(), "cpp");
        ed.set_cursor(ed.char_len(), false);
        ed.insert_str("// x");
        ed.save().unwrap();
        assert_eq!(ed.language().name(), "cpp");
        let _ = std::fs::remove_dir_all(&dir);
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

    #[test]
    fn mixed_eol_is_preserved_across_edits_and_undo() {
        let doc = Document::from_bytes(b"a\r\nb\nc\r\n");
        let mut ed = EditorState::from_document(doc);
        ed.set_cursor(ed.char_len(), false);
        ed.insert_str("d");
        assert_eq!(ed.to_document().to_bytes(), b"a\r\nb\nc\r\nd");
        ed.set_cursor(1, false); // end of line 0
        ed.delete_forward(); // remove CRLF after line 0
        assert_eq!(ed.text(), "ab\nc\nd");
        assert_eq!(ed.to_document().to_bytes(), b"ab\nc\r\nd");
        assert!(ed.undo());
        assert_eq!(ed.to_document().to_bytes(), b"a\r\nb\nc\r\nd");
        assert!(ed.undo());
        assert_eq!(ed.to_document().to_bytes(), b"a\r\nb\nc\r\n");
        // New lines use the dominant EOL.
        ed.set_cursor(ed.char_len(), false);
        ed.insert_str("\nnew");
        assert_eq!(ed.to_document().to_bytes(), b"a\r\nb\nc\r\n\r\nnew");
        assert!(ed.has_mixed_eol());
    }

    #[test]
    fn duplicate_and_delete_line() {
        let mut ed = editor_with("one\ntwo\nthree");
        ed.set_cursor(5, false); // "two", col 1
        ed.duplicate_line();
        assert_eq!(ed.text(), "one\ntwo\ntwo\nthree");
        assert_eq!(ed.line_col(), (2, 1));
        ed.delete_line();
        assert_eq!(ed.text(), "one\ntwo\nthree");
        // Last line without trailing newline.
        ed.set_cursor(ed.char_len(), false);
        ed.duplicate_line();
        assert_eq!(ed.text(), "one\ntwo\nthree\nthree");
        ed.set_cursor(ed.char_len(), false);
        ed.delete_line();
        assert_eq!(ed.text(), "one\ntwo\nthree");
    }

    #[test]
    fn move_lines_up_and_down() {
        let mut ed = editor_with("A\nB\nC");
        ed.set_cursor(0, false);
        assert!(ed.move_lines(false));
        assert_eq!(ed.text(), "B\nA\nC");
        assert_eq!(ed.head(), 2);
        assert!(ed.move_lines(true));
        assert_eq!(ed.text(), "A\nB\nC");
        assert_eq!(ed.head(), 0);
        ed.set_cursor(4, false); // C
        assert!(ed.move_lines(true));
        assert_eq!(ed.text(), "A\nC\nB");
        assert!(ed.move_lines(false));
        assert_eq!(ed.text(), "A\nB\nC");
        // Single undo restores the previous text.
        assert!(ed.undo());
        assert_eq!(ed.text(), "A\nC\nB");
        assert!(ed.undo());
        assert_eq!(ed.text(), "A\nB\nC");
    }

    #[test]
    fn auto_indent_and_tab_stops() {
        let mut ed = editor_with("    foo");
        ed.set_cursor(7, false);
        ed.insert_newline_auto_indent();
        assert_eq!(ed.text(), "    foo\n    ");
        let mut ed = EditorState::new();
        ed.set_use_spaces(true);
        ed.set_tab_width(4);
        ed.insert_str("ab");
        ed.insert_tab();
        assert_eq!(ed.text(), "ab  ");
        ed.insert_tab();
        assert_eq!(ed.text(), "ab      ");
        ed.insert_newline_auto_indent();
        assert_eq!(ed.text(), "ab      \n");
    }

    #[test]
    fn search_and_replace_in_editor() {
        let mut ed = editor_with("foo bar foo\nbaz foo");
        let mut opts = SearchOptions::default();
        ed.set_cursor(0, false);
        let m = ed.find_next("foo", &opts).unwrap().unwrap();
        assert_eq!(m, (0, 3));
        ed.set_selection(m.0, m.1);
        ed.set_cursor(3, false);
        let m = ed.find_next("foo", &opts).unwrap().unwrap();
        assert_eq!(m, (8, 11));
        // Backward from the end of the document.
        opts.direction = npp_core::Direction::Backward;
        ed.set_cursor(ed.char_len(), false);
        let m = ed.find_next("foo", &opts).unwrap().unwrap();
        assert_eq!(m, (16, 19));
        // In selection only.
        opts.search_in_selection = true;
        opts.wrap_around = false;
        ed.set_selection(0, 7);
        let all = ed.find_all("foo", &opts).unwrap();
        assert_eq!(all, vec![(0, 3)]);
        // Replace all is a single undo step.
        opts.search_in_selection = false;
        let count = ed.replace_all("foo", "qux", &opts).unwrap();
        assert_eq!(count, 3);
        assert_eq!(ed.text(), "qux bar qux\nbaz qux");
        assert!(ed.undo());
        assert_eq!(ed.text(), "foo bar foo\nbaz foo");
        // Regex + unicode (char index vs byte offset).
        let re = SearchOptions {
            regex: true,
            ..SearchOptions::default()
        };
        let ed2 = editor_with("日本語123テスト");
        let m = ed2.find_next(r"\d+", &re).unwrap().unwrap();
        assert_eq!(m, (3, 6));
        assert_eq!(ed2.text_in_char_range(m.0, m.1), "123");
    }

    #[test]
    fn search_and_replace_in_explicit_range() {
        let mut ed = editor_with("foo foo foo");
        let opts = SearchOptions::default();
        let all = ed.find_all_in_range("foo", &opts, Some((4, 11))).unwrap();
        assert_eq!(all, vec![(4, 7), (8, 11)]);
        let count = ed
            .replace_all_in_range("foo", "x", &opts, Some((4, 11)))
            .unwrap();
        assert_eq!(count, 2);
        assert_eq!(ed.text(), "foo x x");
        assert!(ed.undo());
        assert_eq!(ed.text(), "foo foo foo");
        let backward = SearchOptions {
            direction: npp_core::Direction::Backward,
            ..SearchOptions::default()
        };
        let m = ed
            .find_next_from("foo", &backward, 8, None)
            .unwrap()
            .unwrap();
        assert_eq!(m, (4, 7));
    }

    #[test]
    fn indent_and_unindent_selected_lines() {
        let mut ed = editor_with("a\nb\nc");
        ed.set_selection(0, 3); // lines 0..=1
        ed.indent_lines();
        assert_eq!(ed.text(), "\ta\n\tb\nc");
        ed.unindent_lines();
        assert_eq!(ed.text(), "a\nb\nc");
        ed.set_use_spaces(true);
        ed.set_tab_width(2);
        ed.set_selection(0, 0);
        ed.indent_lines();
        assert_eq!(ed.text(), "  a\nb\nc");
        ed.set_selection(0, 0);
        ed.unindent_lines();
        assert_eq!(ed.text(), "a\nb\nc");
    }

    #[test]
    fn move_selection_to_target() {
        let mut ed = editor_with("hello world");
        ed.set_selection(0, 5); // "hello"
        assert!(ed.move_selection_to(11)); // after "world"
        assert_eq!(ed.text(), " worldhello");
        assert_eq!(ed.selection(), (6, 11));
        // No selection -> no-op.
        let mut ed2 = editor_with("abc");
        ed2.set_cursor(1, false);
        assert!(!ed2.move_selection_to(2));
        assert_eq!(ed2.text(), "abc");
    }

    #[test]
    fn insert_column_with_numbers() {
        // Select all three lines with the caret at column 0.
        let mut ed = editor_with("a\nbb\nccc");
        let end = ed.char_len();
        ed.set_selection(end, 0);
        let n = ed.insert_column("x", None, 0);
        assert_eq!(n, 3);
        assert_eq!(ed.text(), "xa\nxbb\nxccc");
        // Numbered column at column 1.
        let mut ed = editor_with("a\nbb\nccc");
        let end = ed.char_len();
        ed.set_selection(end, 1);
        let n = ed.insert_column("\\i-", Some(1), 1);
        assert_eq!(n, 3);
        assert_eq!(ed.text(), "a1-\nb2-b\nc3-cc");
    }

    #[test]
    fn rectangular_selection_text_and_delete() {
        let mut ed = editor_with("abcd\nefgh\nijkl");
        // Select columns 1..3 across lines 0..=2.
        let start = ed.line_char_range(0).unwrap().0 + 1;
        let end = ed.line_char_range(2).unwrap().0 + 3;
        ed.set_rect_selection(start, end);
        assert_eq!(ed.selected_text(), "bc\nfg\njk");
        ed.backspace();
        assert_eq!(ed.text(), "ad\neh\nil");
        assert!(!ed.is_rectangular());
    }

    #[test]
    fn rectangular_insert_replaces_block_on_each_line() {
        let mut ed = editor_with("1234\n5678");
        let start = ed.line_char_range(0).unwrap().0 + 1;
        let end = ed.line_char_range(1).unwrap().0 + 3;
        ed.set_rect_selection(start, end);
        ed.insert_str("X");
        assert_eq!(ed.text(), "1X4\n5X8");
    }

    #[test]
    fn bracket_matching_and_auto_close() {
        let mut ed = editor_with("f(a[b]c)");
        // Caret right after '(' at index 1.
        ed.set_cursor(2, false);
        assert_eq!(ed.matching_bracket(), Some((1, 7)));
        assert!(ed.move_to_matching_bracket());
        assert_eq!(ed.head(), 7);
        // Auto-close inserts the pair and leaves the caret inside.
        let mut ed = editor_with("");
        assert!(ed.insert_auto_close('('));
        assert_eq!(ed.text(), "()");
        assert_eq!(ed.head(), 1);
        // Skip over a closing bracket the user types.
        assert!(ed.skip_closer(')'));
        assert_eq!(ed.head(), 2);
        assert!(!ed.insert_auto_close('x'));
    }

    #[test]
    fn multi_caret_insert_and_backspace() {
        let mut ed = editor_with("aa\nbb\ncc");
        ed.set_cursor(2, false);
        assert!(ed.add_caret_at(5));
        ed.insert_str_multi("X");
        assert_eq!(ed.text(), "aaX\nbbX\ncc");
        assert_eq!(ed.head(), 7);
        assert_eq!(ed.extra_carets(), &[3]);
        // The change range covers every line touched by the batch.
        assert_eq!(ed.change_line(), 0);
        assert_eq!(ed.change_end_line(), 1);
        ed.backspace_multi();
        assert_eq!(ed.text(), "aa\nbb\ncc");
        assert!(!ed.has_extra_carets() || ed.extra_carets().len() == 1);
        assert_eq!(ed.change_line(), 0);
        assert_eq!(ed.change_end_line(), 1);
        ed.undo();
        assert_eq!(ed.text(), "aaX\nbbX\ncc");
        assert_eq!(ed.change_line(), 0);
        assert_eq!(ed.change_end_line(), 1);
    }

    #[test]
    fn add_caret_below_follows_column() {
        let mut ed = editor_with("abcd\nef\nghij");
        ed.set_cursor(2, false);
        assert!(ed.add_caret(true));
        assert_eq!(ed.extra_carets(), &[7]);
        assert!(ed.add_caret(true));
        assert_eq!(ed.extra_carets(), &[7, 10]);
        // Moving the cursor clears the extra carets.
        ed.move_cursor(Motion::Left, false, 10);
        assert!(!ed.has_extra_carets());
    }

    #[test]
    fn backspace_unindent_to_tab_stop() {
        let mut ed = editor_with("        x");
        ed.set_tab_width(4);
        ed.set_backspace_unindent(true);
        ed.set_cursor(8, false);
        ed.backspace();
        assert_eq!(ed.text(), "    x");
        ed.backspace();
        assert_eq!(ed.text(), "x");
    }

    #[test]
    fn backspace_unindent_disabled_deletes_one_char() {
        let mut ed = editor_with("    x");
        ed.set_tab_width(4);
        ed.set_backspace_unindent(false);
        ed.set_cursor(4, false);
        ed.backspace();
        assert_eq!(ed.text(), "   x");
    }

    #[test]
    fn change_marks_track_edits() {
        let mut ed = editor_with("a\nb\nc");
        ed.replace_chars(0, 0, "x");
        assert!(ed.is_changed(0));
        assert!(!ed.is_changed(2));
        assert_eq!(ed.changed_lines(), vec![0]);
        ed.clear_changed_lines();
        assert!(ed.changed_lines().is_empty());
    }

    #[test]
    fn word_and_paragraph_counts() {
        let ed = editor_with("hello world\n\nfoo bar baz\n");
        assert_eq!(ed.word_count(), 5);
        assert_eq!(ed.paragraph_count(), 2);
        let ed = editor_with("   \n\n  \n");
        assert_eq!(ed.word_count(), 0);
        assert_eq!(ed.paragraph_count(), 0);
    }

    #[test]
    fn changed_line_navigation_wraps() {
        let mut ed = editor_with("a\nb\nc\nd\ne");
        ed.replace_chars(0, 0, "x"); // line 0 changed
        ed.replace_chars(4, 4, "y"); // line 2 changed
        let changed = ed.changed_lines();
        assert!(changed.len() >= 2, "{changed:?}");
        let first = changed[0];
        let last = *changed.last().unwrap();
        // Forward from the first goes to the second; backward wraps to last.
        assert_eq!(ed.next_changed_line(first), Some(changed[1]));
        assert_eq!(ed.prev_changed_line(first), Some(last));
        // Backward from the last goes to the second-to-last.
        assert_eq!(ed.prev_changed_line(last), Some(changed[changed.len() - 2]));
    }

    #[test]
    fn bookmarks_navigation() {
        let mut ed = editor_with("a\nb\nc\nd");
        assert!(ed.toggle_bookmark(0));
        assert!(ed.toggle_bookmark(2));
        assert!(ed.is_bookmarked(2));
        assert_eq!(ed.bookmark_lines(), vec![0, 2]);
        assert_eq!(ed.next_bookmark(0), Some(2));
        assert_eq!(ed.next_bookmark(2), Some(0)); // wraps
        assert_eq!(ed.prev_bookmark(0), Some(2)); // wraps
        assert!(!ed.toggle_bookmark(2));
        ed.clear_bookmarks();
        assert!(ed.bookmark_lines().is_empty());
    }

    #[test]
    fn bookmark_match_lines_and_clear_range() {
        let mut ed = editor_with("alpha\nbeta\ngamma\ndelta");
        // Whole-line matches bookmark each matching line idempotently.
        assert_eq!(ed.bookmark_match_lines(&[(0, 5), (6, 10)]), 2);
        assert_eq!(ed.bookmark_lines(), vec![0, 1]);
        assert_eq!(ed.bookmark_match_lines(&[(0, 5)]), 0);
        // A multi-line range bookmarks every touched line, while a
        // zero-length match bookmarks only its starting line.
        assert_eq!(ed.bookmark_match_lines(&[(11, 18)]), 2); // "gamma\nd" spans lines 2..=3
        assert_eq!(ed.bookmark_lines(), vec![0, 1, 2, 3]);
        ed.clear_bookmarks();
        assert_eq!(ed.bookmark_match_lines(&[(19, 19)]), 1); // line 3 only
        assert_eq!(ed.bookmark_lines(), vec![3]);
        // clear_bookmarks_in_range removes only touched lines.
        ed.add_bookmark(0);
        ed.add_bookmark(1);
        ed.clear_bookmarks_in_range(7, 12); // "eta\nga" = lines 1..=2
        assert_eq!(ed.bookmark_lines(), vec![0, 3]);
        ed.clear_bookmarks_in_range(19, 19);
        assert_eq!(ed.bookmark_lines(), vec![0, 3]);
    }

    #[test]
    fn bookmarks_shift_with_inserted_and_deleted_lines() {
        let mut ed = editor_with("a\nb\nc\nd");
        ed.toggle_bookmark(3); // line "d"
        ed.set_cursor(0, false);
        ed.insert_str("\nnew\nline"); // insert 2 newlines at the top
        assert_eq!(ed.bookmark_lines(), vec![5]);
        assert!(ed.undo());
        assert_eq!(ed.bookmark_lines(), vec![3]);
        assert!(ed.redo());
        assert_eq!(ed.bookmark_lines(), vec![5]);
        // Deleting the two inserted lines above shifts the bookmark up.
        ed.set_cursor(0, false);
        ed.replace_chars(0, 5, "");
        assert_eq!(ed.bookmark_lines(), vec![3]);
        assert!(ed.undo());
        assert_eq!(ed.bookmark_lines(), vec![5]);
    }

    #[test]
    fn set_eol_is_undoable_and_restores_mixed_endings() {
        let doc = Document::from_bytes(b"a\r\nb\nc\r\n");
        let mut ed = EditorState::from_document(doc);
        ed.set_cursor(2, false);
        let before = ed.to_document().to_bytes();
        let before_eol = ed.eol();
        ed.set_eol(Eol::CrLf);
        assert_eq!(ed.eol(), Eol::CrLf);
        assert_eq!(ed.to_document().to_bytes(), b"a\r\nb\r\nc\r\n");
        assert!(ed.undo());
        assert_eq!(ed.eol(), before_eol);
        assert_eq!(ed.to_document().to_bytes(), before);
        // The cursor is not moved by an EOL-only undo/redo.
        assert_eq!(ed.head(), 2);
        assert!(ed.redo());
        assert_eq!(ed.eol(), Eol::CrLf);
        assert_eq!(ed.to_document().to_bytes(), b"a\r\nb\r\nc\r\n");
        assert_eq!(ed.head(), 2);
    }

    #[test]
    fn undo_and_redo_restore_clamped_extra_carets() {
        let mut ed = editor_with("aa\nbb\ncc");
        ed.set_cursor(2, false);
        assert!(ed.add_caret_at(5));
        ed.replace_chars(2, 2, "X");
        assert_eq!(ed.extra_carets(), &[6]);
        assert!(ed.undo());
        assert_eq!(ed.extra_carets(), &[5]);
        assert!(ed.redo());
        assert_eq!(ed.extra_carets(), &[6]);

        // A redo that deletes the text containing an extra caret drops it.
        let mut ed = editor_with("abcdef");
        ed.set_cursor(0, false);
        assert!(ed.add_caret_at(5));
        ed.replace_chars(0, 6, "");
        assert!(ed.undo());
        assert_eq!(ed.extra_carets(), &[5]);
        assert!(ed.redo());
        assert!(ed.extra_carets().is_empty());
    }

    #[test]
    fn regression_auto_close_is_noop_when_read_only() {
        let mut ed = editor_with("abc");
        ed.set_read_only(true);
        assert!(!ed.insert_auto_close('('));
        assert_eq!(ed.text(), "abc");
        assert_eq!(ed.head(), 0);
    }

    #[test]
    fn regression_select_all_clears_rectangular_mode() {
        let mut ed = editor_with("abc\ndef\n");
        ed.set_rect_selection(0, 5);
        ed.select_all();
        assert!(!ed.is_rectangular());
        assert_eq!(ed.selected_text(), "abc\ndef\n");
    }

    #[test]
    fn regression_zero_width_rect_selection_does_not_delete_linear_range() {
        let mut ed = editor_with("abcd\nefgh");
        ed.set_rect_selection(2, 7);
        assert_eq!(ed.selected_text(), "");
        ed.backspace();
        assert_eq!(ed.text(), "abcd\nefgh");
    }

    #[test]
    fn regression_range_replace_preserves_mixed_eol() {
        let doc = Document::from_bytes(b"a\r\nb\nc\r\n");
        let mut ed = EditorState::from_document(doc);
        assert_eq!(
            ed.replace_all_in_range("b", "B", &SearchOptions::default(), None),
            Ok(1)
        );
        assert_eq!(ed.to_document().to_bytes(), b"a\r\nB\nc\r\n");
    }

    #[test]
    fn regression_replace_all_moves_caret_with_length_change() {
        let mut ed = editor_with("foo bar foo");
        ed.set_cursor(11, false);
        assert_eq!(
            ed.replace_all_in_range("foo", "quux", &SearchOptions::default(), None),
            Ok(2)
        );
        assert_eq!(ed.text(), "quux bar quux");
        assert_eq!(ed.head(), 13);
    }

    #[test]
    fn regression_extra_carets_follow_single_edit() {
        let mut ed = editor_with("abcdef");
        ed.set_cursor(0, false);
        assert!(ed.add_caret_at(5));
        ed.replace_chars(0, 0, "XX");
        assert_eq!(ed.extra_carets(), &[7]);
        ed.insert_str_multi("!");
        assert_eq!(ed.text(), "XX!abcde!f");
    }

    #[test]
    fn regression_backspace_unindent_uses_previous_tab_stop() {
        let mut ed = editor_with("     x");
        ed.set_tab_width(4);
        ed.set_cursor(5, false);
        ed.backspace();
        assert_eq!(ed.text(), "    x");
    }

    #[test]
    fn regression_set_eol_undo_is_not_merged_with_typing() {
        let mut ed = editor_with("a\nb");
        ed.set_cursor(0, false);
        ed.set_eol(Eol::CrLf);
        ed.insert_str("X");
        assert_eq!(ed.text(), "Xa\nb");
        assert!(ed.undo());
        assert_eq!(ed.text(), "a\nb");
        assert_eq!(ed.eol(), Eol::CrLf);
    }

    #[test]
    fn regression_backward_find_next_skips_current_selection() {
        let mut ed = editor_with("foo bar foo");
        ed.set_selection(8, 11);
        let opts = SearchOptions {
            direction: Direction::Backward,
            ..SearchOptions::default()
        };
        assert_eq!(ed.find_next("foo", &opts).unwrap(), Some((0, 3)));
    }

    #[test]
    fn regression_from_document_normalizes_line_endings() {
        let ed = EditorState::from_document(Document::from_text("a\nb\n"));
        assert_eq!(ed.line_ending(0), Some(Eol::default_for_platform()));
        assert_eq!(ed.line_ending(1), Some(Eol::default_for_platform()));
    }

    #[test]
    fn regression_move_selection_is_one_undo_step() {
        let mut ed = editor_with("hello world");
        ed.set_selection(0, 5);
        assert!(ed.move_selection_to(11));
        assert_eq!(ed.text(), " worldhello");
        assert!(ed.undo());
        assert_eq!(ed.text(), "hello world");
    }

    #[test]
    fn regression_rect_and_column_edits_are_single_undo_steps() {
        let mut ed = editor_with("1234\n5678");
        ed.set_rect_selection(1, 8);
        ed.insert_str("X");
        assert_eq!(ed.text(), "1X4\n5X8");
        assert!(ed.undo());
        assert_eq!(ed.text(), "1234\n5678");

        let mut ed = editor_with("a\nbb\nccc");
        let end = ed.char_len();
        ed.set_selection(end, 0);
        assert_eq!(ed.insert_column("x", None, 0), 3);
        assert_eq!(ed.text(), "xa\nxbb\nxccc");
        assert!(ed.undo());
        assert_eq!(ed.text(), "a\nbb\nccc");
    }

    #[test]
    fn regression_multi_caret_insert_is_single_undo_step() {
        let mut ed = editor_with("abcdef");
        ed.set_cursor(0, false);
        assert!(ed.add_caret_at(3));
        ed.insert_str_multi("X");
        assert_eq!(ed.text(), "XabcXdef");
        assert!(ed.undo());
        assert_eq!(ed.text(), "abcdef");
    }

    #[test]
    fn regression_bookmarks_survive_replacement_and_undo() {
        let mut ed = editor_with("a\nb\nc\nd");
        ed.toggle_bookmark(1);
        ed.toggle_bookmark(3);
        assert_eq!(
            ed.replace_all_in_range("b", "B", &SearchOptions::default(), None),
            Ok(1)
        );
        assert_eq!(ed.bookmark_lines(), vec![1, 3]);
        assert!(ed.undo());
        assert_eq!(ed.bookmark_lines(), vec![1, 3]);
    }

    #[test]
    fn regression_move_lines_preserves_mixed_eol() {
        let doc = Document::from_bytes(b"a\r\nb\nc");
        let mut ed = EditorState::from_document(doc);
        ed.set_cursor(0, false);
        assert!(ed.move_lines(false));
        assert_eq!(ed.to_document().to_bytes(), b"b\na\r\nc");

        let doc = Document::from_bytes(b"a\r\nb\nc");
        let mut ed = EditorState::from_document(doc);
        let line1 = ed.line_char_range(1).unwrap().0;
        ed.set_cursor(line1, false);
        assert!(ed.move_lines(true));
        assert_eq!(ed.to_document().to_bytes(), b"b\na\r\nc");
    }

    #[test]
    fn duplicate_line_preserves_source_line_ending() {
        let doc = Document::from_bytes(b"a\r\nb\nc\r\n");
        let mut ed = EditorState::from_document(doc);
        ed.set_cursor(0, false);
        ed.duplicate_line();
        assert_eq!(ed.to_document().to_bytes(), b"a\r\na\r\nb\nc\r\n");
    }

    #[test]
    fn regression_editor_save_preserves_unedited_lossy_code_page() {
        let dir = std::env::temp_dir().join(format!("npp-ed-lossy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cp857.txt");
        let original = b"# coding: cp857\n\xD5\n".to_vec();
        std::fs::write(&path, &original).unwrap();
        let mut ed = EditorState::load(&path).unwrap();
        ed.save().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn language_and_encoding_switching() {
        let mut ed = editor_with("a\nb\n");
        ed.set_language_by_name("cpp");
        assert_eq!(ed.language().name(), "cpp");
        assert_eq!(ed.language().comment_line(), Some("//"));
        ed.set_eol(Eol::CrLf);
        assert_eq!(ed.eol(), Eol::CrLf);
        assert_eq!(ed.to_document().to_bytes(), b"a\r\nb\r\n");
        // Code pages round-trip through the document bytes when decoded with
        // the same explicit encoding.
        ed.set_encoding(Encoding::CodePage(932));
        let bytes = ed.to_document().to_bytes();
        let decoded = npp_core::encoding::decode(&bytes, Encoding::CodePage(932));
        assert_eq!(decoded, "a\r\nb\r\n");
        // Changing EOL/encoding marks the document modified.
        assert!(ed.is_dirty());
    }

    #[test]
    fn virtual_space_moves_past_line_end_and_realizes_on_type() {
        let mut ed = editor_with("ab\ncd");
        ed.set_cursor(2, false);
        ed.move_cursor_virtual(Motion::Right, false, 10, true);
        assert_eq!(ed.selection(), (2, 2));
        assert_eq!(ed.head_virtual(), 1);
        ed.move_cursor_virtual(Motion::Right, false, 10, true);
        assert_eq!(ed.head_virtual(), 2);
        ed.move_cursor_virtual(Motion::Left, false, 10, true);
        assert_eq!(ed.head_virtual(), 1);
        ed.insert_str("X");
        assert_eq!(ed.text(), "ab X\ncd");
        assert_eq!((ed.head(), ed.head_virtual()), (4, 0));
        assert!(!ed.has_virtual_space());
        ed.undo();
        assert_eq!(ed.text(), "ab\ncd");
        ed.redo();
        assert_eq!(ed.text(), "ab X\ncd");
    }

    #[test]
    fn virtual_space_vertical_keeps_desired_column() {
        let mut ed = editor_with("abcd\nx\nabcdef");
        ed.set_cursor(3, false);
        ed.move_cursor_virtual(Motion::Down, false, 10, true);
        assert_eq!((ed.head(), ed.head_virtual()), (6, 2));
        ed.move_cursor_virtual(Motion::Down, false, 10, true);
        assert_eq!((ed.head(), ed.head_virtual()), (10, 0));
        ed.move_cursor_virtual(Motion::Up, false, 10, true);
        assert_eq!((ed.head(), ed.head_virtual()), (6, 2));
        ed.move_cursor_virtual(Motion::Up, false, 10, true);
        assert_eq!((ed.head(), ed.head_virtual()), (3, 0));
        // Without virtual space the up/down move clamps to the line end.
        ed.move_cursor(Motion::Down, false, 10);
        assert_eq!((ed.head(), ed.head_virtual()), (6, 0));
        // A non-line-end position ignores virtual space.
        ed.set_cursor_virtual(5, 3, false);
        assert_eq!(ed.head_virtual(), 0);
    }

    #[test]
    fn virtual_space_backspace_delete_and_newline() {
        let mut ed = editor_with("ab\ncd");
        ed.set_cursor(2, false);
        ed.move_cursor_virtual(Motion::Right, false, 10, true);
        ed.move_cursor_virtual(Motion::Right, false, 10, true);
        ed.backspace();
        assert_eq!(ed.head_virtual(), 1);
        assert_eq!(ed.text(), "ab\ncd");
        // Delete at a virtual position realizes the space and removes the
        // following newline (joining the lines).
        ed.delete_forward();
        assert_eq!(ed.head_virtual(), 0);
        assert_eq!(ed.text(), "ab cd");
        assert_eq!((ed.head(), ed.head_virtual()), (3, 0));
        ed.insert_str("!");
        assert_eq!(ed.text(), "ab !cd");
        assert_eq!((ed.head(), ed.head_virtual()), (4, 0));

        let mut ed = editor_with("ab\ncd");
        ed.set_cursor(2, false);
        ed.move_cursor_virtual(Motion::Right, false, 10, true);
        ed.move_cursor_virtual(Motion::Right, false, 10, true);
        ed.insert_newline_auto_indent();
        assert_eq!(ed.text(), "ab  \n\ncd");
        assert_eq!((ed.head(), ed.head_virtual()), (5, 0));
        ed.undo();
        assert_eq!(ed.text(), "ab\ncd");

        // Multi-line paste and empty input keep the virtual spaces in the
        // same undo entry (or do nothing for empty input).
        let mut ed = editor_with("ab\ncd");
        ed.set_cursor(2, false);
        ed.move_cursor_virtual(Motion::Right, false, 10, true);
        ed.move_cursor_virtual(Motion::Right, false, 10, true);
        ed.insert_str_multi("");
        assert_eq!(ed.text(), "ab\ncd");
        assert_eq!(ed.head_virtual(), 2);
        ed.insert_str_multi("a\nb");
        assert_eq!(ed.text(), "ab  a\nb\ncd");
        ed.undo();
        assert_eq!(ed.text(), "ab\ncd");
    }

    #[test]
    fn delete_forward_at_virtual_position_realizes_and_deletes() {
        // Virtual spaces are realized before deleting the next character.
        let mut ed = editor_with("ab\ncd");
        ed.set_cursor_virtual(2, 2, false);
        ed.delete_forward();
        assert_eq!(ed.text(), "ab  cd");
        assert_eq!((ed.head(), ed.head_virtual()), (4, 0));
        assert!(!ed.has_virtual_space());
        // Realization and deletion form a single undo step.
        assert!(ed.undo());
        assert_eq!(ed.text(), "ab\ncd");

        // At the end of the document the spaces are realized and no
        // following character is deleted.
        let mut ed = editor_with("ab");
        ed.set_cursor_virtual(2, 3, false);
        ed.delete_forward();
        assert_eq!(ed.text(), "ab   ");
        assert_eq!((ed.head(), ed.head_virtual()), (5, 0));
        assert!(ed.undo());
        assert_eq!(ed.text(), "ab");

        // Read-only blocks realization.
        let mut ed = editor_with("ab");
        ed.set_cursor_virtual(2, 1, false);
        ed.set_read_only(true);
        ed.delete_forward();
        assert_eq!(ed.text(), "ab");
        assert_eq!(ed.head_virtual(), 1);
    }

    #[test]
    fn multi_caret_independent_virtual_columns_are_kept() {
        let mut ed = editor_with("ab\ncd");
        ed.set_cursor_virtual(2, 2, false);
        assert!(ed.add_caret_at_virtual(5, 3));
        assert_eq!(ed.extra_carets(), &[5]);
        assert_eq!(ed.extra_caret_virtuals(), &[3]);
        assert_eq!(ed.extra_carets_with_virtual(), vec![(5, 3)]);
        // Reject an identical caret but allow a different virtual column.
        assert!(!ed.add_caret_at_virtual(5, 3));
        assert!(ed.add_caret_at_virtual(5, 1));
        assert_eq!(ed.extra_carets(), &[5, 5]);
        assert_eq!(ed.extra_caret_virtuals(), &[1, 3]);

        // Clearing virtual space drops every caret's virtual column and
        // merges carets that become identical.
        ed.clear_virtual_space();
        assert_eq!(ed.extra_carets(), &[5]);
        assert_eq!(ed.extra_caret_virtuals(), &[0]);
        assert_eq!(ed.head_virtual(), 0);

        // Invalid virtual space (not at a line end) is clamped to zero.
        let mut ed = editor_with("ab\ncd");
        assert!(ed.add_caret_at_virtual(1, 4));
        assert_eq!(ed.extra_caret_virtuals(), &[0]);
    }

    #[test]
    fn add_caret_below_keeps_virtual_desired_column() {
        let mut ed = editor_with("abcd\nx\nabcdef");
        ed.set_cursor_virtual(4, 2, false);
        assert!(ed.add_caret(true));
        // Desired column 4 + 2 = 6: "x" has length 1, so 5 virtual spaces.
        assert_eq!(ed.extra_carets(), &[6]);
        assert_eq!(ed.extra_caret_virtuals(), &[5]);
        // Adding again reaches a long enough line: no virtual space.
        assert!(ed.add_caret(true));
        assert_eq!(ed.extra_carets(), &[6, 13]);
        assert_eq!(ed.extra_caret_virtuals(), &[5, 0]);

        // A real column beyond a shorter target line becomes virtual space.
        let mut ed = editor_with("abcd\nx");
        ed.set_cursor(4, false);
        assert!(ed.add_caret(true));
        assert_eq!(ed.extra_carets(), &[6]);
        assert_eq!(ed.extra_caret_virtuals(), &[3]);
        // With virtual space disabled the caret clamps to the shorter line.
        let mut ed = editor_with("abcd\nx");
        ed.set_cursor(4, false);
        assert!(ed.add_caret_virtual(true, false));
        assert_eq!(ed.extra_carets(), &[6]);
        assert_eq!(ed.extra_caret_virtuals(), &[0]);
    }

    #[test]
    fn multi_caret_insert_realizes_each_virtual_column() {
        let mut ed = editor_with("ab\nc\ndef");
        ed.set_cursor_virtual(2, 2, false);
        assert!(ed.add_caret_at_virtual(4, 3));
        ed.insert_str_multi("X");
        assert_eq!(ed.text(), "ab  X\nc   X\ndef");
        assert_eq!((ed.head(), ed.head_virtual()), (11, 0));
        assert_eq!(ed.extra_carets(), &[5]);
        assert_eq!(ed.extra_caret_virtuals(), &[0]);
        assert!(ed.undo());
        assert_eq!(ed.text(), "ab\nc\ndef");
        assert_eq!((ed.head(), ed.head_virtual()), (2, 2));
        assert_eq!(ed.extra_carets(), &[4]);
        assert_eq!(ed.extra_caret_virtuals(), &[3]);
        assert!(ed.redo());
        assert_eq!(ed.text(), "ab  X\nc   X\ndef");
        assert_eq!((ed.head(), ed.head_virtual()), (11, 0));
        assert_eq!(ed.extra_carets(), &[5]);
        assert_eq!(ed.extra_caret_virtuals(), &[0]);
    }

    #[test]
    fn multi_caret_delete_realizes_virtual_and_keeps_line_ends() {
        let mut ed = editor_with("ab\ncd");
        ed.set_cursor_virtual(2, 2, false);
        assert!(ed.add_caret_at_virtual(5, 3));
        ed.delete_forward_multi();
        // Both virtual columns are realized; neither line end is removed.
        assert_eq!(ed.text(), "ab  \ncd   ");
        assert_eq!((ed.head(), ed.head_virtual()), (10, 0));
        assert_eq!(ed.extra_carets(), &[4]);
        assert_eq!(ed.extra_caret_virtuals(), &[0]);
        assert!(ed.undo());
        assert_eq!(ed.text(), "ab\ncd");
        assert_eq!((ed.head(), ed.head_virtual()), (2, 2));
        assert_eq!(ed.extra_carets(), &[5]);
        assert_eq!(ed.extra_caret_virtuals(), &[3]);
        assert!(ed.redo());
        assert_eq!(ed.text(), "ab  \ncd   ");
        assert_eq!((ed.head(), ed.head_virtual()), (10, 0));
        assert_eq!(ed.extra_carets(), &[4]);
        assert_eq!(ed.extra_caret_virtuals(), &[0]);

        // A non-virtual caret still deletes its following character while a
        // virtual caret realizes spaces independently.
        let mut ed = editor_with("ab\ncd\nef");
        ed.set_cursor(4, false);
        assert!(ed.add_caret_at_virtual(2, 1));
        ed.delete_forward_multi();
        assert_eq!(ed.text(), "ab \nc\nef");
        assert_eq!(ed.extra_carets(), &[3]);
        assert_eq!(ed.extra_caret_virtuals(), &[0]);
    }

    #[test]
    fn multi_caret_backspace_decrements_each_virtual_column() {
        let mut ed = editor_with("ab\ncd");
        ed.set_cursor_virtual(2, 2, false);
        assert!(ed.add_caret_at_virtual(5, 2));
        ed.backspace_multi();
        assert_eq!(ed.text(), "ab\ncd");
        assert_eq!((ed.head(), ed.head_virtual()), (5, 1));
        assert_eq!(ed.extra_carets(), &[2]);
        assert_eq!(ed.extra_caret_virtuals(), &[1]);

        ed.backspace_multi();
        assert_eq!((ed.head(), ed.head_virtual()), (5, 0));
        assert_eq!(ed.extra_caret_virtuals(), &[0]);
        ed.backspace_multi();
        assert_eq!(ed.text(), "a\nc");
        // The real deletion is recorded; undo/redo restore virtual columns.
        ed.undo();
        assert_eq!(ed.text(), "ab\ncd");
        ed.redo();
        assert_eq!(ed.text(), "a\nc");
    }

    #[test]
    fn edit_mapping_updates_and_undoes_extra_caret_virtual_columns() {
        let mut ed = editor_with("ab\ncd");
        ed.set_cursor(0, false);
        assert!(ed.add_caret_at_virtual(5, 2));
        // Inserting on an earlier line shifts the virtual caret but keeps its
        // virtual column beyond the still-terminated line end.
        ed.replace_chars(0, 0, "XX");
        assert_eq!(ed.extra_carets(), &[7]);
        assert_eq!(ed.extra_caret_virtuals(), &[2]);
        assert!(ed.undo());
        assert_eq!(ed.extra_carets(), &[5]);
        assert_eq!(ed.extra_caret_virtuals(), &[2]);
        assert!(ed.redo());
        assert_eq!(ed.extra_carets(), &[7]);
        assert_eq!(ed.extra_caret_virtuals(), &[2]);
    }

    #[test]
    fn virtual_space_selection_copy_and_replace() {
        let mut ed = editor_with("ab\ncd");
        ed.set_cursor(2, false);
        ed.move_cursor_virtual(Motion::Right, true, 10, true);
        assert!(ed.has_selection());
        assert_eq!(ed.selection(), (2, 2));
        assert_eq!(ed.selection_virtual(), (0, 1));
        assert_eq!(ed.selected_text(), " ");
        ed.move_cursor_virtual(Motion::Right, true, 10, true);
        assert_eq!(ed.selected_text(), "  ");
        ed.backspace();
        assert!(!ed.has_selection());
        assert_eq!((ed.head(), ed.head_virtual()), (2, 0));

        ed.move_cursor_virtual(Motion::Right, true, 10, true);
        ed.move_cursor_virtual(Motion::Right, true, 10, true);
        assert_eq!(ed.selected_text(), "  ");
        ed.insert_str("Z");
        assert_eq!(ed.text(), "abZ\ncd");
        assert_eq!((ed.head(), ed.head_virtual()), (3, 0));

        let mut ed = editor_with("ab\ncd");
        ed.set_cursor(2, false);
        for _ in 0..4 {
            ed.move_cursor_virtual(Motion::Right, false, 10, true);
        }
        ed.set_cursor_virtual(2, 2, false);
        ed.move_cursor_virtual(Motion::Right, true, 10, true);
        ed.move_cursor_virtual(Motion::Right, true, 10, true);
        assert_eq!(ed.selection_virtual(), (2, 4));
        assert_eq!(ed.selected_char_count(), 2);
        ed.replace_chars_virtual_aware(2, 2, "Q");
        assert_eq!(ed.text(), "ab  Q\ncd");
        assert_eq!((ed.head(), ed.head_virtual()), (5, 0));
    }

    #[test]
    fn virtual_space_move_breaks_typing_undo_group() {
        let mut ed = editor_with("ab");
        ed.set_cursor(2, false);
        ed.insert_str("A");
        assert_eq!(ed.text(), "abA");
        ed.move_cursor_virtual(Motion::Right, false, 10, true);
        ed.insert_str("B");
        assert_eq!(ed.text(), "abA B");
        ed.undo();
        assert_eq!(ed.text(), "abA");

        // Pure virtual selection (start virtual 0) also breaks the undo group.
        let mut ed = editor_with("ab");
        ed.set_cursor(2, false);
        ed.insert_str("A");
        ed.move_cursor_virtual(Motion::Right, true, 10, true);
        ed.move_cursor_virtual(Motion::Right, true, 10, true);
        assert_eq!(ed.selection_virtual(), (0, 2));
        ed.insert_str("B");
        assert_eq!(ed.text(), "abAB");
        ed.undo();
        assert_eq!(ed.text(), "abA");
    }

    #[test]
    fn width_zero_rectangular_delete_collapses_to_first_line_column() {
        let mut ed = editor_with("ab\ncd");
        ed.set_rect_selection_virtual(2, 0, 5, 0);
        assert_eq!(ed.rect_bounds(), Some((0, 2, 1, 2)));
        ed.backspace();
        assert_eq!(ed.text(), "ab\ncd");
        assert!(!ed.is_rectangular());
        assert!(!ed.has_selection());
        assert_eq!(ed.selection(), (2, 2));
    }

    #[test]
    fn virtual_aware_replace_handles_empty_and_rectangular_selection() {
        let mut ed = editor_with("ab\ncd");
        ed.set_selection_virtual(0, 0, 2, 2);
        ed.replace_chars_virtual_aware(0, 2, "");
        assert_eq!(ed.text(), "\ncd");
        assert!(!ed.has_virtual_space());

        let mut ed = editor_with("1234\n5678");
        let end = ed.line_char_range(1).unwrap().0 + 3;
        ed.set_rect_selection(1, end);
        ed.replace_chars_virtual_aware(1, end, "X");
        assert_eq!(ed.text(), "1X4\n5X8");

        let mut ed = editor_with("1234\n5678");
        let end = ed.line_char_range(1).unwrap().0 + 3;
        ed.set_rect_selection(1, end);
        ed.replace_chars_virtual_aware(1, end, "");
        assert_eq!(ed.text(), "14\n58");
    }

    #[test]
    fn virtual_space_auto_close_inserts_spaces_and_pair() {
        let mut ed = editor_with("ab");
        ed.set_cursor(2, false);
        ed.move_cursor_virtual(Motion::Right, false, 10, true);
        ed.move_cursor_virtual(Motion::Right, false, 10, true);
        assert!(ed.insert_auto_close('('));
        assert_eq!(ed.text(), "ab  ()");
        assert_eq!((ed.head(), ed.head_virtual()), (5, 0));
    }

    #[test]
    fn auto_close_clears_rectangular_selection_mode() {
        let mut ed = editor_with("ab");
        ed.set_rect_selection(2, 2);
        assert!(ed.is_rectangular());
        assert!(ed.insert_auto_close('('));
        assert_eq!(ed.text(), "ab()");
        assert!(!ed.is_rectangular());
        assert_eq!((ed.head(), ed.head_virtual()), (3, 0));
    }

    #[test]
    fn virtual_space_rectangular_selection_uses_virtual_columns() {
        let mut ed = editor_with("ab\ncdef");
        ed.set_rect_selection_virtual(2, 0, 7, 2);
        assert_eq!(ed.rect_bounds(), Some((0, 2, 1, 6)));
        assert_eq!(ed.selected_text(), "    \nef  ");
        ed.insert_str("X");
        assert_eq!(ed.text(), "abX\ncdX");
        assert_eq!(ed.rect_bounds(), None);
        assert_eq!((ed.head(), ed.head_virtual()), (3, 0));

        let mut ed = editor_with("ab\ncdefgh");
        ed.set_rect_selection_virtual(2, 2, 9, 0);
        // Anchor at line 0 end (col 2) + virtual 2 = column 4; head at line 1
        // end (col 6) = column 6.
        assert_eq!(ed.rect_bounds(), Some((0, 4, 1, 6)));
        assert_eq!(ed.selected_text(), "  \ngh");
        assert_eq!(ed.selected_char_count(), 5);
        ed.insert_str("X");
        assert_eq!(ed.text(), "ab  X\ncdefX");
        assert_eq!((ed.head(), ed.head_virtual()), (5, 0));
    }

    #[test]
    fn auto_indent_modes_none_basic_advanced() {
        let mut ed = editor_with("    if (x) {");
        ed.set_cursor(ed.text().len(), false);
        ed.set_auto_indent(AutoIndentMode::None);
        ed.insert_newline_auto_indent();
        assert_eq!(ed.text(), "    if (x) {\n");

        let mut ed = editor_with("    if (x) {");
        ed.set_cursor(ed.text().len(), false);
        ed.set_auto_indent(AutoIndentMode::Basic);
        ed.insert_newline_auto_indent();
        assert_eq!(ed.text(), "    if (x) {\n    ");

        let mut ed = editor_with("    if (x) {");
        ed.set_use_spaces(true);
        ed.set_tab_width(4);
        ed.set_cursor(ed.text().len(), false);
        ed.set_auto_indent(AutoIndentMode::Advanced);
        ed.insert_newline_auto_indent();
        assert_eq!(ed.text(), "    if (x) {\n        ");
    }
}
