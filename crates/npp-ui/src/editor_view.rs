//! GPUI text editor view backed by `npp_editor::EditorState`.
//!
//! M1 scope: virtualized line rendering (only visible lines are shaped and
//! painted), vertical/horizontal scrolling with a custom scrollbar, caret
//! auto-scroll, line operations, tab/space indentation and auto-indent.

use std::ops::{Range, RangeInclusive};
use std::path::Path;
use std::rc::Rc;

use unicode_segmentation::UnicodeSegmentation;

mod text_metrics;
use self::text_metrics::{
    GlyphStyle, GraphemeWidthSource, GutterLayout, LINE_NUMBER_PADDING, LineWidthCache,
    LineWidthKey, MIN_LINE_NUMBER_WIDTH, RunKey, StyleSpan, TextMetrics, WrapKey,
    can_incrementally_update_line_widths, edge_line_x, fallback_grapheme_width,
    follow_caret_scroll_x, glyph_style_at, horizontal_scroll_extent,
    max_scroll_x as measured_max_scroll_x, slice_style_spans, virtual_caret_x,
    wrap_cache_is_current,
};

use gpui::{
    App, Bounds, ClickEvent, ClipboardItem, Context, CursorStyle, Div, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, FocusHandle, Focusable, Font, FontFallbacks,
    FontStyle, FontWeight, GlobalElementId, Hsla, InspectorElementId, IntoElement, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, ParentElement, Pixels,
    Point, Render, ScrollDelta, ScrollEvent, ShapedLine, SharedString, Style, Styled, StyledText,
    TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill, point,
    prelude::*, px, relative, rgb, rgba, size,
};
use npp_core::config::HighlightActiveLineMode;
use npp_core::{
    ApiEnvironment, ApiFile, FunctionOverload, FunctionSignature, Language, LexState, Lexer,
    LexerStyle, StyleTable, Token,
};
use npp_editor::{EditorState, MacroStep, Motion};

use crate::markdown_preview::{fallback_token_color, fallback_token_weight};
use crate::syntax::SyntaxStyles;
use crate::theme;

actions!(
    editor,
    [
        Backspace,
        Delete,
        Enter,
        Tab,
        Unindent,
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
        DuplicateLine,
        DeleteLine,
        MoveLineUp,
        MoveLineDown,
        MatchBracket,
        DismissCompletion,
        FunctionCallTip,
        FunctionCallTipPrev,
        FunctionCallTipNext,
        ToggleFold,
        FoldAll,
        UnfoldAll,
        AddCaretBelow,
        AddCaretAbove,
        ToggleBookmark,
        NextBookmark,
        PrevBookmark,
        ClearBookmarks,
        NextChange,
        PrevChange,
        ClearChangeHistory,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        TogglePreview,
    ]
);

pub const FONT_SIZE: f32 = 14.0;
pub const LINE_HEIGHT: f32 = 20.0;
pub const GUTTER_WIDTH: f32 = 56.0;
/// Fallback font chain shared by the editor and the Markdown preview.
pub(crate) fn fallback_fonts() -> FontFallbacks {
    let list = CJK_FALLBACKS
        .iter()
        .chain(FONT_FALLBACKS.iter())
        .map(|s| (*s).to_string())
        .collect::<Vec<_>>();
    FontFallbacks(std::sync::Arc::new(list))
}

// CJK fallback font families, tried when the primary font lacks glyphs.
const CJK_FALLBACKS: &[&str] = &[
    "Noto Sans Mono CJK JP",
    "Noto Sans Mono CJK SC",
    "Noto Sans CJK JP",
    "Noto Sans CJK SC",
    "IPAGothic",
    "IPAPGothic",
    "Meiryo",
    "Yu Gothic",
    "MS Gothic",
    "Malgun Gothic",
    "Microsoft YaHei",
    "SimSun",
    "Hiragino Kaku Gothic ProN",
    "Apple SD Gothic Neo",
];

/// Fallback font families for any script, tried after CJK.
const FONT_FALLBACKS: &[&str] = &["Noto Sans", "DejaVu Sans", "Segoe UI", "Arial"];

// Default editor font size (used when `stylers.model.xml` has none).
const DEFAULT_FONT_SIZE: f32 = 14.0;
/// Line height as a multiple of the font size.
const LINE_RATIO: f32 = LINE_HEIGHT / DEFAULT_FONT_SIZE;
/// Maximum number of rows shown in the autocomplete popup.
const MAX_COMPLETION: usize = 12;
/// Width of the bookmark strip at the left of the gutter.
const BOOKMARK_WIDTH: f32 = 12.0;
/// Width of the fold-marker strip (after the bookmark strip).
const FOLD_MARKER_WIDTH: f32 = 14.0;
pub const SCROLLBAR_WIDTH: f32 = 12.0;
pub const PAGE_LINES: usize = 30;
/// Extra lines shaped above/below the viewport to smooth scrolling.
const OVERSCAN_LINES: usize = 2;
/// Documents larger than this many characters skip the extracted-signature
/// fallback (API XML lookups still work).
const DOCUMENT_SIGNATURE_CHAR_LIMIT: usize = 2 * 1024 * 1024;

pub struct EditorView {
    pub state: EditorState,
    focus_handle: FocusHandle,
    last_bounds: Option<Bounds<Pixels>>,
    last_char_width: Pixels,
    /// Measured grapheme advances and tab stops for the active font.
    text_metrics: TextMetrics,
    /// Source of measured advances (GPUI text system once painted).
    width_source: EditorTextWidthSource,
    /// Resolved font family + size the width source was measured for.
    text_source_key: Option<(String, u32)>,
    /// Revision of language / UDL / style overrides / theme / IME mark for
    /// styled measurements and paint-run boundaries.
    style_rev: u64,
    /// Language the style revision was synchronised for.
    style_language: Option<npp_core::Language>,
    /// UDL revision the style revision was synchronised for.
    style_udl_rev: u64,
    /// Active dark/light theme the style revision was synchronised for.
    style_dark: Option<bool>,
    /// IME marked range the style revision was synchronised for.
    style_marked: Option<Range<usize>>,
    /// Per-line measured widths cached for the current document version.
    line_width_cache: Option<LineWidthCache>,
    /// IME marked text range, in character indices.
    marked_range: Option<Range<usize>>,
    is_selecting: bool,
    /// Where a possible text drag started (mouse down inside the selection).
    drag_start: Option<Point<Pixels>>,
    /// Whether the pointer moved far enough to be a real text drag.
    dragging_text: bool,
    /// Whether the current mouse selection is rectangular (Alt+drag).
    rect_selecting: bool,
    scroll_y: Pixels,
    scroll_x: Pixels,
    viewport_height: Pixels,
    viewport_width: Pixels,
    /// Search matches as character ranges, sorted by start.
    search_matches: Vec<(usize, usize)>,
    /// Index into `search_matches` of the current match.
    search_current: Option<usize>,
    /// Persistent search marks (all matches), character ranges.
    mark_matches: Vec<(usize, usize)>,
    /// Smart-highlight word (the current single-word selection).
    smart_word: Option<String>,
    /// Occurrences of `smart_word`, character ranges.
    smart_matches: Vec<(usize, usize)>,
    /// Cache for `smart_matches`, keyed by `(version, word)`.
    #[allow(clippy::type_complexity)]
    smart_cache: Option<(u64, String, Vec<(usize, usize)>)>,
    /// Open context menu: view-relative position and items.
    context_menu: Option<(Point<Pixels>, Vec<ContextAction>)>,
    /// Spelling suggestions shown at the top of the context menu.
    context_suggestions: Vec<ContextSuggestion>,
    /// Whether misspelled words are underlined.
    spell_check: bool,
    /// Show spaces/tabs as visible symbols.
    show_whitespace: bool,
    /// Show end-of-line markers (¶).
    show_eol: bool,
    /// Allow the caret and selections to move beyond line ends (virtual space).
    virtual_space: bool,
    /// Auto-close brackets and quotes while typing.
    auto_close: bool,
    auto_close_parens: bool,
    auto_close_square: bool,
    auto_close_braces: bool,
    /// Vertical-scrollbar drag: offset from the thumb top to the pointer (px).
    scrollbar_drag: Option<f32>,
    /// User style overrides (Style Configurator).
    style_overrides: npp_core::UserStyles,
    /// Whether the line-number gutter is shown.
    show_line_numbers: bool,
    /// Show continuation markers on wrapped rows.
    show_wrap_marker: bool,
    /// Delimiter pair for Ctrl+double-click selection.
    delimiter_left: char,
    delimiter_right: char,
    delimiter_on_entire_document: bool,
    /// Clickable link options.
    clickable_link_enabled: bool,
    /// Requested clickable-link setting before large-file restrictions.
    clickable_link_requested: bool,
    clickable_link_no_underline: bool,
    clickable_link_fullbox: bool,
    uri_schemes: Vec<String>,
    /// Show the border/edge vertical line.
    show_border_edge: bool,
    /// Show bookmark markers in the gutter.
    show_bookmark_margin: bool,
    /// Expand the line-number margin with the current line count.
    line_number_dynamic_width: bool,
    /// Folding margin marker style.
    folder_style: npp_core::config::FolderStyle,
    /// Highlight matching XML/HTML tags around the caret.
    tag_match_highlight: bool,
    /// Highlight attributes of matched tags.
    tag_attr_highlight: bool,
    /// Cache for tag match spans `(version, caret, language, match)`.
    tag_match_cache: Option<(u64, usize, &'static str, npp_core::TagMatch)>,
    /// Show change-history markers in the gutter.
    show_change_history_margin: bool,
    /// Show change-history line indicators.
    show_change_history_indicator: bool,
    /// Enable smart highlighting of the selected word.
    smart_highlighting: bool,
    /// Requested smart-highlight setting before large-file restrictions.
    smart_highlight_requested: bool,
    /// Smart highlight matches case.
    smart_highlight_case_sensitive: bool,
    /// Smart highlight matches whole words only.
    smart_highlight_word_only: bool,
    /// Take smart-highlight match options from the Find dialog.
    smart_use_find_settings: bool,
    /// Find dialog "Match case" option.
    find_match_case: bool,
    /// Find dialog "Whole word" option.
    find_whole_word: bool,
    /// Enable extra carets via multi-editing commands.
    multi_editing: bool,
    /// Keep the selection when right-clicking outside it.
    right_click_keeps_selection: bool,
    /// Allow column selection in multi-editing.
    column_to_multi_editing: bool,
    /// Copy/Cut current line when there is no selection.
    line_cut_copy_without_selection: bool,
    /// Disable drag-and-drop of selected text.
    disable_selected_text_drag_drop: bool,
    /// How the caret's line is highlighted.
    highlight_active_line: HighlightActiveLineMode,
    /// Frame width in pixels for [`HighlightActiveLineMode::Frame`].
    highlight_active_line_frame_width: usize,
    /// Whether the autocomplete popup is enabled.
    auto_completion: bool,
    /// Requested autocomplete setting before large-file restrictions.
    auto_completion_requested: bool,
    auto_completion_min_chars: usize,
    completion_enter_confirm: bool,
    completion_tab_confirm: bool,
    completion_ignore_numbers: bool,
    completion_source: npp_core::config::AutoCompletionSource,
    /// Show a brief autocomplete candidate list.
    completion_brief: bool,
    /// Show function parameter hints while typing calls.
    auto_completion_func_params: bool,
    /// Allow scrolling past the last line.
    scroll_beyond_last_line: bool,
    /// Column number for the edge/print-margin indicator (0 = disabled).
    edge_column: usize,
    /// Whether long lines wrap to the viewport width.
    word_wrap: bool,
    /// Requested word-wrap setting before large-file restrictions.
    word_wrap_requested: bool,
    /// Effective large-file feature policy (all allowed by default).
    large_file_policy: npp_core::config::LargeFilePolicy,
    /// UI localization shared from the application.
    loc: npp_core::Localization,
    /// Whether the Markdown split-pane preview is shown.
    show_markdown_preview: bool,
    /// Enlarged-image overlay state for the Markdown preview.
    image_viewer: crate::markdown_preview::ImageViewerState,
    /// Scroll handle and document identity for the Markdown preview.
    markdown_scroll: crate::markdown_preview::MarkdownScrollState,
    /// Last painted bounds of the editor view root, used to map overlay
    /// pointer coordinates and size the zoom/pan viewport.
    image_viewer_area: Option<Bounds<Pixels>>,
    /// Closes the enlarged-image overlay when the editor loses focus.
    image_viewer_blur_subscription: Option<gpui::Subscription>,
    /// Clipboard storage for macro Cut/Copy/Paste playback.
    clipboard: Option<String>,
    /// Visual-row cache keyed by document version, wrap width, font, tab
    /// setting, wrap mode and fold revision.
    wrap_cache: Option<WrapCache>,
    /// Preferred x offset (px) preserved across wrapped vertical moves.
    wrap_preferred_x: Option<f32>,
    /// Macro recording state.
    macro_recording: bool,
    macro_playing: bool,
    macro_steps: Vec<MacroStep>,
    /// Cached syntax state per line (invalidated on edit / language change).
    lex_cache: LexCache,
    /// Autocomplete candidate words (invalidated on edit / language change).
    word_cache: Option<WordCache>,
    /// The open autocomplete popup, if any.
    completion: Option<Completion>,
    /// The open parameter hint, if any.
    call_tip: Option<CallTip>,
    /// Cached API signature file for the active language/UDL.
    signature_cache: Option<SignatureCache>,
    /// Cached signatures extracted from the current document.
    document_signature_cache: Option<DocumentSignatureCache>,
    /// Folded region start lines.
    collapsed: std::collections::BTreeSet<usize>,
    /// Cached fold regions `(start_line, end_line)` per document version.
    fold_cache: Option<(u64, Vec<(usize, usize)>)>,
    /// Bumped when folds change (invalidates the visual-row cache).
    fold_rev: u64,
    /// Editor font family (from `stylers.model.xml` or a fallback).
    font_family: String,
    /// Editor font size in px.
    font_size: f32,
    /// Zoom multiplier applied to the font size (1.0 = 100%).
    zoom: f32,
    /// Language the font was resolved for.
    font_language: Option<npp_core::Language>,
    /// UDL revision the font was resolved for.
    font_udl_rev: u64,
    /// Active User Defined Language, if any.
    udl: Option<npp_core::udl::UdlDef>,
    /// Bumped when the UDL changes (invalidates lexer/word caches).
    udl_rev: u64,
}

/// Measured grapheme advances from GPUI's text system, or a conservative
/// column-based fallback before the first frame has attached a window.
struct EditorTextWidthSource {
    text_system: Option<Rc<gpui::WindowTextSystem>>,
    font: Font,
    font_size: f32,
    fallback_space_width: f32,
    fallback_reference_width: f32,
}

impl EditorTextWidthSource {
    fn fallback(width: f32) -> Self {
        Self {
            text_system: None,
            font: editor_font("monospace"),
            font_size: DEFAULT_FONT_SIZE,
            fallback_space_width: width,
            fallback_reference_width: width,
        }
    }

    /// Shaped width of a normal-style text fragment measured with the GPUI
    /// text system, or `None` before the text system is attached.
    fn measured_text_width(&self, text: &str, style: GlyphStyle) -> Option<f32> {
        if text.is_empty() || text.chars().any(|ch| matches!(ch, '\t' | '\n' | '\r')) {
            return None;
        }
        let text_system = self.text_system.as_ref()?;
        let run = TextRun {
            len: text.len(),
            font: styled_editor_font(&self.font, style),
            color: rgb(0).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let layout =
            text_system.layout_line(text, px(self.font_size), std::slice::from_ref(&run), None);
        Some(layout_width_px(layout.width))
    }

    /// Shaped width of a whole line-number label (normal style), matching the
    /// `shape_line` call used to paint line numbers and including inter-digit
    /// kerning/ligatures.
    fn measured_label_width(&self, label: &str) -> Option<f32> {
        if label.is_empty() {
            return Some(0.0);
        }
        self.measured_text_width(label, GlyphStyle::NORMAL)
    }
}

/// Font for a styled run, matching the font construction in
/// `build_line_runs` so measurement and painting shape the same run.
fn styled_editor_font(font: &Font, style: GlyphStyle) -> Font {
    let mut font = font.clone();
    if style.bold {
        font = font.bold();
    }
    if style.italic {
        font = font.italic();
    }
    font
}

fn layout_width_px(width: Pixels) -> f32 {
    let width = width.as_f32();
    if width.is_finite() {
        width.max(0.0)
    } else {
        0.0
    }
}

impl GraphemeWidthSource for EditorTextWidthSource {
    fn grapheme_width(&mut self, grapheme: &str) -> f32 {
        self.styled_grapheme_width(grapheme, GlyphStyle::NORMAL)
    }

    fn styled_grapheme_width(&mut self, grapheme: &str, style: GlyphStyle) -> f32 {
        if let Some(text_system) = &self.text_system {
            let run = TextRun {
                len: grapheme.len(),
                font: styled_editor_font(&self.font, style),
                color: rgb(0).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let layout = text_system.layout_line(
                grapheme,
                px(self.font_size),
                std::slice::from_ref(&run),
                None,
            );
            return layout_width_px(layout.width);
        }
        fallback_grapheme_width(
            grapheme,
            self.fallback_space_width,
            self.fallback_reference_width,
        )
    }

    fn shaped_run_advances(&mut self, text: &str, style: GlyphStyle) -> Option<Vec<f32>> {
        if text.is_empty() || text.chars().any(|ch| matches!(ch, '\t' | '\n' | '\r')) {
            return None;
        }
        let text_system = self.text_system.as_ref()?;
        let run = TextRun {
            len: text.len(),
            font: styled_editor_font(&self.font, style),
            color: rgb(0).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let layout =
            text_system.layout_line(text, px(self.font_size), std::slice::from_ref(&run), None);
        let total = layout_width_px(layout.width);
        let mut advances = Vec::new();
        let mut prev_x = 0.0f32;
        for (byte_start, grapheme) in text.grapheme_indices(true) {
            let end = byte_start + grapheme.len();
            let next_x = if end >= text.len() {
                total
            } else {
                layout.x_for_index(end).as_f32()
            };
            let advance = if next_x.is_finite() {
                (next_x - prev_x).max(0.0)
            } else {
                0.0
            };
            advances.push(advance);
            prev_x = next_x;
        }
        // Keep the per-grapheme advances summing to layout.width even when
        // the first glyph carries a non-zero x offset.
        let sum: f32 = advances.iter().sum();
        if let Some(last) = advances.last_mut() {
            let diff = total - sum;
            if diff.is_finite() && diff.abs() > 0.001 {
                *last = (*last + diff).max(0.0);
            }
        }
        Some(advances)
    }
}

/// Visual rows for one layout key.
struct WrapCache {
    key: WrapKey,
    /// `(line, start_char, end_char)` per visual row. Unwrapped rows use
    /// `end_char == usize::MAX` to mean the whole line.
    rows: Vec<(usize, usize, usize)>,
    /// `line_start[line]` is the first row index of `line` (length = lines + 1).
    line_start: Vec<usize>,
}

impl WrapCache {
    /// Number of document lines covered by `line_start`.
    fn line_count(&self) -> usize {
        self.line_start.len().saturating_sub(1)
    }

    /// Visual row range belonging to document line `line`.
    fn line_rows(&self, line: usize) -> Range<usize> {
        let start = self.line_start.get(line).copied().unwrap_or(line);
        let end = self
            .line_start
            .get(line + 1)
            .copied()
            .unwrap_or(self.rows.len());
        start.min(self.rows.len())..end.min(self.rows.len())
    }

    /// Visual row containing character column `col` of `line`.
    fn row_for_col(&self, line: usize, col: usize) -> Option<usize> {
        let rows = self.line_rows(line);
        if rows.is_empty() {
            return None;
        }
        if col == 0 {
            return Some(rows.start);
        }
        rows.clone()
            .find(|&row| {
                let (_, start, end) = self.rows[row];
                col > start && (col <= end || end == usize::MAX)
            })
            .or_else(|| Some(rows.end - 1))
    }

    /// Rebuild rows for the inclusive `changed` line range from
    /// `rows_for_line`, keeping the cached rows of earlier and later lines
    /// and shifting later `line_start` entries by the row-count delta.
    ///
    /// Returns false without modifying the cache when `changed` is outside the
    /// cached document, so the caller can fall back to a full rebuild.
    fn update_lines(
        &mut self,
        key: WrapKey,
        changed: RangeInclusive<usize>,
        mut rows_for_line: impl FnMut(usize) -> Vec<(usize, usize)>,
    ) -> bool {
        let start = *changed.start();
        let end = *changed.end();
        let line_count = self.line_count();
        if line_count == 0 || start > end || end >= line_count {
            return false;
        }
        let row_start = self.line_start[start];
        let row_end = self.line_start[end + 1];
        if row_start > row_end || row_end > self.rows.len() {
            return false;
        }
        let mut replacement = Vec::new();
        let mut rebuilt_starts = Vec::with_capacity(end - start + 1);
        for line in start..=end {
            for (start_char, end_char) in rows_for_line(line) {
                replacement.push((line, start_char, end_char));
            }
            rebuilt_starts.push(row_start + replacement.len());
        }
        let new_end = row_start + replacement.len();
        let mut rows =
            Vec::with_capacity(self.rows.len() - (row_end - row_start) + replacement.len());
        rows.extend_from_slice(&self.rows[..row_start]);
        rows.extend_from_slice(&replacement);
        rows.extend_from_slice(&self.rows[row_end..]);
        for line in start + 1..=end + 1 {
            self.line_start[line] = rebuilt_starts[line - start - 1];
        }
        for line_start in &mut self.line_start[end + 2..] {
            let offset = *line_start - row_end;
            *line_start = new_end + offset;
        }
        self.rows = rows;
        self.key = key;
        true
    }
}

/// Inclusive document-line range changed by the latest edit, or `None` when
/// the range is malformed or outside the current document.
fn wrap_change_line_range(
    change_line: usize,
    change_end_line: usize,
    line_count: usize,
) -> Option<RangeInclusive<usize>> {
    if line_count == 0 || change_line > change_end_line || change_end_line >= line_count {
        return None;
    }
    Some(change_line..=change_end_line)
}

/// Whether `cache` can be updated incrementally for `key` and `changed`.
///
/// Reuse requires the cache to be exactly one document version behind (a
/// single edit), the same document line count, and identical layout inputs
/// other than the document version (available width, font family / effective
/// size, tab width, wrap mode and fold revision). Version jumps from macro
/// playback or batched edits and layout/fold/line-count changes fall back to a
/// full rebuild, matching [`can_incrementally_update_line_widths`].
fn can_incrementally_update_wrap_cache(
    cache: &WrapCache,
    key: &WrapKey,
    line_count: usize,
    changed: &RangeInclusive<usize>,
) -> bool {
    let start = *changed.start();
    let end = *changed.end();
    cache.line_start.len() == line_count + 1
        && cache.line_count() == line_count
        && cache.key.same_layout(key)
        && cache.key.version.wrapping_add(1) == key.version
        && start <= end
        && end < line_count
        && cache.line_start[start] <= cache.line_start[end + 1]
        && cache.line_start[end + 1] <= cache.rows.len()
}

/// Changed line range to update incrementally, or `None` for a full rebuild.
fn incremental_wrap_change_range(
    cache: &WrapCache,
    key: &WrapKey,
    line_count: usize,
    change_line: usize,
    change_end_line: usize,
) -> Option<RangeInclusive<usize>> {
    let changed = wrap_change_line_range(change_line, change_end_line, line_count)?;
    can_incrementally_update_wrap_cache(cache, key, line_count, &changed).then_some(changed)
}

/// Line-start lexer states for the current document version.
struct LexCache {
    language: npp_core::Language,
    version: u64,
    udl_rev: u64,
    line_count: usize,
    change_line: usize,
    lexer: Option<Lexer>,
    /// Line-start lexer states for the current document version.
    ///
    /// `states[k]` is the lexer state at the **end** of line `k` (equivalently,
    /// the start of line `k + 1`). Line 0 starts from [`LexState::default`].
    states: Vec<LexState>,
    /// `(line, last_line)` pairs for cached lines whose tokenization consulted
    /// later lines (LaTeX command optional-argument and YAML flow-key
    /// lookahead).
    lookahead_deps: Vec<(usize, usize)>,
    /// Inclusive line range whose tokens may differ from the previous cached
    /// document version after the latest edit, including lookahead dependents
    /// and downstream lines whose lexer end state changed. `None` when a full
    /// re-tokenization is required or no incremental range was computed.
    changed_lines: Option<RangeInclusive<usize>>,
}

/// First line that must be re-tokenized after a change at `change_line`,
/// including lines whose lookahead decision reached into the changed line.
fn lex_cache_keep_line(
    states_len: usize,
    change_line: usize,
    lookahead_deps: &[(usize, usize)],
) -> usize {
    let mut keep = change_line.min(states_len);
    for &(line, end) in lookahead_deps {
        if end >= change_line && line < keep {
            keep = line;
        }
    }
    keep
}

/// Number of following lines consulted while tokenizing a line (LaTeX
/// optional-argument lookahead and YAML flow-key lookahead).
fn lex_state_lookahead_span(state: &LexState) -> usize {
    state.latex_lookahead_span.max(state.yaml_lookahead_span) as usize
}

/// Record a lookahead dependency for `line_idx` so later edits inside the
/// inspected span rewind tokenization to this line.
fn record_lex_lookahead_dep(next: &LexState, line_idx: usize, deps: &mut Vec<(usize, usize)>) {
    let span = lex_state_lookahead_span(next);
    if span > 0 {
        deps.push((line_idx, line_idx + span));
    }
}

/// Synchronise cached lexer line states with the document version/language.
///
/// For a single edit (`version` one ahead of the cached version), the changed
/// line range and lookahead dependents are re-tokenized, then tokenization
/// continues downstream until the new line-start state matches the cached
/// state again. That downstream extent is stored in [`LexCache::changed_lines`]
/// so line-width and wrap caches also refresh lines whose syntax colours or
/// bold/italic runs changed (for example after opening or closing a multi-line
/// comment or string). When the edit changed the document line count, cached
/// states no longer line up with the new line numbers, so reuse is disabled
/// and every remaining line is re-tokenized.
fn sync_lex_cache_identity(
    state: &EditorState,
    lex_cache: &mut LexCache,
    language: npp_core::Language,
    udl_rev: u64,
    udl: Option<&npp_core::udl::UdlDef>,
) {
    if lex_cache.language != language || lex_cache.udl_rev != udl_rev {
        lex_cache.language = language;
        lex_cache.udl_rev = udl_rev;
        lex_cache.version = u64::MAX;
        lex_cache.states.clear();
        lex_cache.lookahead_deps.clear();
        lex_cache.changed_lines = None;
    }
    let line_count = state.line_count();
    let version = state.version();
    if lex_cache.version == version {
        return;
    }
    let previous_version = lex_cache.version;
    let previous_line_count = lex_cache.line_count;
    lex_cache.version = version;
    lex_cache.line_count = line_count;
    lex_cache.change_line = state.change_line();
    lex_cache.lexer = udl
        .map(Lexer::for_udl)
        .or_else(|| Lexer::for_language(language));
    lex_cache.changed_lines = None;
    if previous_version == u64::MAX || previous_version.wrapping_add(1) != version {
        lex_cache.states.clear();
        lex_cache.lookahead_deps.clear();
        return;
    }
    let change_line = state.change_line();
    let change_end_line = state.change_end_line();
    if line_count == 0 || change_line > change_end_line || change_end_line >= line_count {
        lex_cache.states.clear();
        lex_cache.lookahead_deps.clear();
        return;
    }
    if lex_cache.lexer.is_none() {
        lex_cache.states.clear();
        lex_cache.lookahead_deps.clear();
        lex_cache.changed_lines = Some(change_line..=change_end_line);
        return;
    }

    let old_states = std::mem::take(&mut lex_cache.states);
    let old_deps = std::mem::take(&mut lex_cache.lookahead_deps);
    let keep = lex_cache_keep_line(old_states.len(), change_line, &old_deps);
    let mut new_states: Vec<LexState> = old_states[..keep].to_vec();
    let mut new_deps: Vec<(usize, usize)> = old_deps
        .iter()
        .copied()
        .filter(|&(line, _)| line < keep)
        .collect();
    let line_count_changed = previous_line_count != line_count;
    let mut recompute_end = change_end_line;
    let lexer = lex_cache.lexer.as_ref().expect("lexer presence checked");
    let mut line_idx = keep;
    while line_idx < line_count {
        if line_idx > change_end_line && !line_count_changed && old_states.len() >= line_idx {
            let old_start = if line_idx == 0 {
                LexState::default()
            } else {
                old_states[line_idx - 1].clone()
            };
            let new_start = new_states.last().cloned().unwrap_or_default();
            if old_start == new_start {
                for &dep in &old_deps {
                    if dep.0 >= line_idx {
                        new_deps.push(dep);
                    }
                }
                new_states.extend(old_states[line_idx..].iter().cloned());
                recompute_end = line_idx - 1;
                break;
            }
        }
        let text = state.line(line_idx).unwrap_or_default();
        let start_state = new_states.last().cloned().unwrap_or_default();
        let (_, next) = lexer.tokenize_line_with_lookahead(&text, start_state, |offset| {
            state.line(line_idx + 1 + offset)
        });
        record_lex_lookahead_dep(&next, line_idx, &mut new_deps);
        new_states.push(next);
        recompute_end = line_idx;
        line_idx += 1;
    }
    lex_cache.states = new_states;
    lex_cache.lookahead_deps = new_deps;
    if keep < line_count && recompute_end >= keep {
        lex_cache.changed_lines = Some(keep..=recompute_end.min(line_count - 1));
    }
}

/// Effective line range to refresh in an incremental width/wrap cache after a
/// single edit: the edited lines plus lookahead dependents and downstream
/// lines whose lexer end state changed. Falls back to `text_changed` when
/// styling is disabled or the lexer change range is unavailable.
fn lex_cache_effective_change_range(
    state: &EditorState,
    lex_cache: &mut LexCache,
    language: npp_core::Language,
    udl_rev: u64,
    udl: Option<&npp_core::udl::UdlDef>,
    styling_allowed: bool,
    text_changed: RangeInclusive<usize>,
) -> RangeInclusive<usize> {
    if !styling_allowed {
        return text_changed;
    }
    sync_lex_cache_identity(state, lex_cache, language, udl_rev, udl);
    let Some(lex_changed) = lex_cache.changed_lines.clone() else {
        return text_changed;
    };
    let line_count = state.line_count();
    if line_count == 0
        || *lex_changed.start() > *lex_changed.end()
        || *lex_changed.end() >= line_count
    {
        return text_changed;
    }
    let start = (*text_changed.start()).min(*lex_changed.start());
    let end = (*text_changed.end())
        .max(*lex_changed.end())
        .min(line_count - 1);
    if start <= end {
        start..=end
    } else {
        text_changed
    }
}

/// Tokenize `line` using the cached lexer states, extending the cache through
/// `line` when necessary.
fn lex_tokens_for_line(
    state: &EditorState,
    lex_cache: &mut LexCache,
    language: npp_core::Language,
    udl_rev: u64,
    udl: Option<&npp_core::udl::UdlDef>,
    styling_allowed: bool,
    line: usize,
) -> Vec<Token> {
    if !styling_allowed {
        return Vec::new();
    }
    sync_lex_cache_identity(state, lex_cache, language, udl_rev, udl);
    let LexCache {
        lexer,
        states,
        lookahead_deps,
        ..
    } = lex_cache;
    let Some(lexer) = lexer.as_ref() else {
        return Vec::new();
    };
    let mut captured = None;
    while states.len() <= line {
        let line_idx = states.len();
        let text = state.line(line_idx).unwrap_or_default();
        let start_state = states.last().cloned().unwrap_or_default();
        let (tokens, next) = lexer.tokenize_line_with_lookahead(&text, start_state, |offset| {
            state.line(line_idx + 1 + offset)
        });
        record_lex_lookahead_dep(&next, line_idx, lookahead_deps);
        if line_idx == line {
            captured = Some(tokens);
        }
        states.push(next);
    }
    if let Some(tokens) = captured {
        return tokens;
    }
    let text = state.line(line).unwrap_or_default();
    let start_state = if line == 0 {
        LexState::default()
    } else {
        states[line - 1].clone()
    };
    lexer
        .tokenize_line_with_lookahead(&text, start_state, |offset| state.line(line + 1 + offset))
        .0
}

/// Owned lexer style tables for the current language, UDL and overrides.
struct LineStyleTables {
    language: npp_core::Language,
    udl_style: Option<LexerStyle>,
    overridden: Option<LexerStyle>,
}

impl LineStyleTables {
    fn new(
        language: npp_core::Language,
        udl: Option<&npp_core::udl::UdlDef>,
        overrides: &npp_core::UserStyles,
    ) -> Self {
        let udl_style = udl.map(LexerStyle::from_udl);
        let base_style = udl_style
            .as_ref()
            .or_else(|| StyleTable::embedded().lexer(language.lexer()));
        let overridden = base_style.and_then(|base| {
            overrides.get(language.lexer()).map(|overrides| {
                let mut style = base.clone();
                style.apply_overrides(overrides);
                style
            })
        });
        Self {
            language,
            udl_style,
            overridden,
        }
    }

    fn syntax_styles<'a>(&'a self, overrides: &'a npp_core::UserStyles) -> SyntaxStyles<'a> {
        let base_style = self
            .overridden
            .as_ref()
            .or(self.udl_style.as_ref())
            .or_else(|| StyleTable::embedded().lexer(self.language.lexer()));
        SyntaxStyles::new(base_style, Some(overrides))
    }
}

/// Whether inputs that affect measured paint-run boundaries differ from the
/// values the current style revision was synchronised for.
#[allow(clippy::too_many_arguments)]
fn style_revision_changed(
    prev_language: Option<npp_core::Language>,
    prev_udl_rev: u64,
    prev_dark: Option<bool>,
    prev_marked: Option<&Range<usize>>,
    language: npp_core::Language,
    udl_rev: u64,
    dark: bool,
    marked: Option<&Range<usize>>,
) -> bool {
    prev_language != Some(language)
        || prev_udl_rev != udl_rev
        || prev_dark != Some(dark)
        || prev_marked != marked
}

/// Convert resolved paint runs into character-range style spans.
fn style_spans_from_run_segments(segments: &[RunSeg]) -> Vec<StyleSpan> {
    segments
        .iter()
        .map(|seg| StyleSpan {
            start: seg.start,
            end: seg.end,
            style: GlyphStyle {
                bold: seg.bold,
                italic: seg.italic,
            },
            run: RunKey {
                color: seg.color,
                background: seg.background,
                underline: seg.underline,
            },
        })
        .collect()
}

/// Measured style spans for `text`, built from the same paint-run segments
/// (`resolve_run_segments`) as `build_line_runs`. Spans keep colour, explicit
/// background, underline and bold/italic for painting; shaped-run grouping
/// ignores background-only boundaries (matching GPUI's font-run grouping) via
/// [`RunKey::same_shaping_run`] in `text_metrics`.
fn style_spans_from_tokens(
    text: &str,
    tokens: &[Token],
    styles: &SyntaxStyles<'_>,
    marked: Option<&Range<usize>>,
    line_start_char: usize,
) -> Vec<StyleSpan> {
    let default_rgb = theme::editor_fg();
    let merged = resolve_run_segments(text, tokens, styles, marked, line_start_char, default_rgb);
    style_spans_from_run_segments(&merged)
}

/// Candidate words for autocomplete, cached per document version and language.
struct WordCache {
    language: npp_core::Language,
    version: u64,
    udl_rev: u64,
    keywords: Vec<String>,
    words: Vec<String>,
}

/// An item in the editor's right-click context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContextAction {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    DuplicateLine,
    DeleteLine,
    MoveLineUp,
    MoveLineDown,
    ToggleBookmark,
}

impl ContextAction {
    /// Localization key for the menu label.
    fn label_key(self) -> &'static str {
        match self {
            ContextAction::Undo => "menu.undo",
            ContextAction::Redo => "menu.redo",
            ContextAction::Cut => "menu.cut",
            ContextAction::Copy => "menu.copy",
            ContextAction::Paste => "menu.paste",
            ContextAction::SelectAll => "menu.select_all",
            ContextAction::DuplicateLine => "menu.duplicate_line",
            ContextAction::DeleteLine => "menu.delete_line",
            ContextAction::MoveLineUp => "menu.move_line_up",
            ContextAction::MoveLineDown => "menu.move_line_down",
            ContextAction::ToggleBookmark => "menu.toggle_bookmark",
        }
    }
}

/// A spelling replacement offered in the context menu.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ContextSuggestion {
    /// Absolute character range of the misspelled word.
    start: usize,
    end: usize,
    replacement: String,
}

/// An open autocomplete popup.
struct Completion {
    /// Character index where the typed word starts (replaced on accept).
    word_start: usize,
    /// The typed prefix.
    prefix: String,
    /// Filtered candidate words, sorted.
    items: Vec<String>,
    /// Index of the highlighted candidate.
    selected: usize,
}

/// An open function-parameter hint (calltip).
#[derive(Clone)]
struct CallTip {
    /// Function name as typed in the document.
    function_name: String,
    /// Overloads of the matched function.
    overloads: Vec<FunctionOverload>,
    /// Highlighted overload, also cycled by the user.
    overload_index: usize,
    /// 0-based active parameter index.
    param_index: usize,
    /// Call syntax matching the active language/API file.
    env: ApiEnvironment,
    /// Language the signature was resolved for.
    language: Language,
    /// UDL revision the signature was resolved for.
    udl_rev: u64,
}

impl CallTip {
    fn matches_function(&self, name: &str) -> bool {
        if self.env.ignore_case {
            self.function_name.eq_ignore_ascii_case(name)
        } else {
            self.function_name == name
        }
    }

    /// Overload index after shifting by `delta` (wrapping modulo the overload
    /// count), constrained to an overload that fits the current parameter
    /// count like upstream `FunctionCallTip::showCalltip`.
    fn shifted_overload_index(&self, delta: isize) -> Option<usize> {
        if self.overloads.is_empty() {
            return None;
        }
        let count = self.overloads.len() as isize;
        let proposed = (self.overload_index as isize + delta).rem_euclid(count) as usize;
        Some(npp_core::choose_overload_index(
            &self.overloads,
            self.param_index,
            proposed,
        ))
    }
}

/// Overload arrow clicked in the parameter hint. Mirrors Scintilla's
/// `SCN_CALLTIPCLICK` positions (up arrow = previous, down arrow = next).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CallTipArrow {
    /// Up arrow: show the previous overload (position 1).
    Prev,
    /// Down arrow: show the next overload (position 2).
    Next,
}

impl CallTipArrow {
    /// Overload index delta for this arrow click.
    fn index_delta(self) -> isize {
        match self {
            Self::Prev => -1,
            Self::Next => 1,
        }
    }
}

/// API signature file cache for the active language/UDL.
struct SignatureCache {
    language: Language,
    udl_rev: u64,
    api: Option<ApiFile>,
}

/// Signatures extracted from the current document (fallback when no API
/// entry matches the called function).
struct DocumentSignatureCache {
    language: Language,
    udl_rev: u64,
    version: u64,
    signatures: Vec<FunctionSignature>,
}

impl Default for LexCache {
    fn default() -> Self {
        Self {
            language: npp_core::Language::plain(),
            version: u64::MAX,
            udl_rev: u64::MAX,
            line_count: 0,
            change_line: 0,
            lexer: None,
            states: Vec::new(),
            lookahead_deps: Vec::new(),
            changed_lines: None,
        }
    }
}

impl EditorView {
    pub fn new(state: EditorState, cx: &mut Context<Self>) -> Self {
        Self {
            state,
            focus_handle: cx.focus_handle(),
            last_bounds: None,
            last_char_width: px(8.0),
            text_metrics: TextMetrics::new(8.0, 8.0),
            width_source: EditorTextWidthSource::fallback(8.0),
            text_source_key: None,
            style_rev: 0,
            style_language: None,
            style_udl_rev: u64::MAX,
            style_dark: None,
            style_marked: None,
            line_width_cache: None,
            marked_range: None,
            is_selecting: false,
            drag_start: None,
            dragging_text: false,
            rect_selecting: false,
            scroll_y: px(0.0),
            scroll_x: px(0.0),
            viewport_height: px(0.0),
            viewport_width: px(0.0),
            search_matches: Vec::new(),
            search_current: None,
            mark_matches: Vec::new(),
            smart_word: None,
            smart_matches: Vec::new(),
            smart_cache: None,
            context_menu: None,
            context_suggestions: Vec::new(),
            spell_check: false,
            show_whitespace: false,
            show_eol: false,
            virtual_space: false,
            auto_close: true,
            auto_close_parens: true,
            auto_close_square: true,
            auto_close_braces: true,
            scroll_beyond_last_line: false,
            edge_column: 0,
            scrollbar_drag: None,
            style_overrides: npp_core::UserStyles::new(),
            show_line_numbers: true,
            show_wrap_marker: false,
            delimiter_left: '(',
            delimiter_right: ')',
            delimiter_on_entire_document: false,
            clickable_link_enabled: false,
            clickable_link_requested: false,
            clickable_link_no_underline: false,
            clickable_link_fullbox: false,
            uri_schemes: vec![
                "http://".to_string(),
                "https://".to_string(),
                "ftp://".to_string(),
            ],
            show_border_edge: true,
            show_bookmark_margin: true,
            line_number_dynamic_width: true,
            folder_style: npp_core::config::FolderStyle::Box,
            tag_match_highlight: true,
            tag_attr_highlight: true,
            tag_match_cache: None,
            show_change_history_margin: true,
            show_change_history_indicator: false,
            smart_highlighting: true,
            smart_highlight_requested: true,
            smart_highlight_case_sensitive: false,
            smart_highlight_word_only: true,
            smart_use_find_settings: false,
            find_match_case: false,
            find_whole_word: false,
            multi_editing: true,
            right_click_keeps_selection: true,
            column_to_multi_editing: true,
            line_cut_copy_without_selection: false,
            disable_selected_text_drag_drop: false,
            highlight_active_line: HighlightActiveLineMode::Highlight,
            highlight_active_line_frame_width: 1,
            auto_completion: true,
            auto_completion_requested: true,
            auto_completion_min_chars: 2,
            completion_enter_confirm: true,
            completion_tab_confirm: true,
            completion_ignore_numbers: true,
            completion_source: npp_core::config::AutoCompletionSource::Both,
            completion_brief: false,
            auto_completion_func_params: true,
            word_wrap: false,
            word_wrap_requested: false,
            large_file_policy: npp_core::config::LargeFilePolicy::unrestricted(),
            loc: npp_core::Localization::english(),
            show_markdown_preview: false,
            image_viewer: crate::markdown_preview::ImageViewerState::default(),
            markdown_scroll: crate::markdown_preview::MarkdownScrollState::default(),
            image_viewer_area: None,
            image_viewer_blur_subscription: None,
            clipboard: None,
            wrap_cache: None,
            wrap_preferred_x: None,
            macro_recording: false,
            macro_playing: false,
            macro_steps: Vec::new(),
            lex_cache: LexCache::default(),
            word_cache: None,
            completion: None,
            call_tip: None,
            signature_cache: None,
            document_signature_cache: None,
            collapsed: std::collections::BTreeSet::new(),
            fold_cache: None,
            fold_rev: 0,
            font_family: "monospace".to_string(),
            font_size: DEFAULT_FONT_SIZE,
            zoom: 1.0,
            font_language: None,
            font_udl_rev: u64::MAX,
            udl: None,
            udl_rev: 0,
        }
    }

    /// Replace the buffer after a reload from disk, clearing transient state
    /// (search highlights, marks, folds, caches, scroll offset).
    pub fn set_reloaded_state(&mut self, state: EditorState, cx: &mut Context<Self>) {
        self.state = state;
        self.marked_range = None;
        self.is_selecting = false;
        self.drag_start = None;
        self.dragging_text = false;
        self.rect_selecting = false;
        self.scroll_y = px(0.0);
        self.scroll_x = px(0.0);
        self.line_width_cache = None;
        self.search_matches.clear();
        self.search_current = None;
        self.mark_matches.clear();
        self.smart_word = None;
        self.smart_matches.clear();
        self.smart_cache = None;
        self.context_menu = None;
        self.context_suggestions.clear();
        self.completion = None;
        self.call_tip = None;
        self.signature_cache = None;
        self.document_signature_cache = None;
        self.image_viewer.reset();
        self.markdown_scroll.reset();
        self.collapsed.clear();
        self.fold_cache = None;
        self.fold_rev += 1;
        self.wrap_cache = None;
        self.wrap_preferred_x = None;
        self.lex_cache = LexCache::default();
        self.style_language = None;
        self.style_udl_rev = u64::MAX;
        self.style_dark = None;
        self.style_marked = None;
        self.bump_style_revision();
        self.word_cache = None;
        self.tag_match_cache = None;
        self.scrollbar_drag = None;
        cx.notify();
    }

    /// Record a macro step when recording is active.
    fn record(&mut self, step: MacroStep) {
        if self.macro_recording && !self.macro_playing {
            self.macro_steps.push(step);
        }
    }

    /// Bump the revision of syntax-style data used in width cache keys.
    fn bump_style_revision(&mut self) {
        self.style_rev = self.style_rev.wrapping_add(1);
    }

    /// Current style revision, bumping it when inputs that affect paint-run
    /// boundaries changed: language, UDL, style overrides (bumped by their
    /// setters), active theme (colour adaptation can merge/split runs) or the
    /// IME marked underline range.
    fn current_style_revision(&mut self) -> u64 {
        let language = self.state.language();
        let udl_rev = self.udl_rev;
        let dark = theme::is_dark();
        let marked = self.marked_range.clone();
        if style_revision_changed(
            self.style_language,
            self.style_udl_rev,
            self.style_dark,
            self.style_marked.as_ref(),
            language,
            udl_rev,
            dark,
            marked.as_ref(),
        ) {
            self.style_language = Some(language);
            self.style_udl_rev = udl_rev;
            self.style_dark = Some(dark);
            self.style_marked = marked;
            self.style_rev = self.style_rev.wrapping_add(1);
        }
        self.style_rev
    }

    /// Styled-run spans for one document line, matching the paint path's
    /// colour/background/underline/bold/italic run boundaries.
    fn line_style_spans(&mut self, line: usize) -> Vec<StyleSpan> {
        let language = self.state.language();
        let udl_rev = self.udl_rev;
        let styling_allowed = self.large_file_policy.styling_allowed;
        let line_start = self
            .state
            .line_char_range(line)
            .map(|(s, _)| s)
            .unwrap_or(0);
        let marked = self.marked_range.clone();
        let text = self.state.line(line).unwrap_or_default();
        let tokens = lex_tokens_for_line(
            &self.state,
            &mut self.lex_cache,
            language,
            udl_rev,
            self.udl.as_ref(),
            styling_allowed,
            line,
        );
        let tables = LineStyleTables::new(language, self.udl.as_ref(), &self.style_overrides);
        let styles = tables.syntax_styles(&self.style_overrides);
        style_spans_from_tokens(&text, &tokens, &styles, marked.as_ref(), line_start)
    }

    /// Ensure the autocomplete word list is current (per version/language).
    fn ensure_words(&mut self) {
        let language = self.state.language();
        let version = self.state.version();
        let udl_rev = self.udl_rev;
        if let Some(c) = &self.word_cache
            && c.language == language
            && c.version == version
            && c.udl_rev == udl_rev
        {
            return;
        }
        let mut keywords: Vec<String> = Vec::new();
        let mut words: Vec<String> = Vec::new();
        let lexer = self
            .udl
            .as_ref()
            .map(Lexer::for_udl)
            .or_else(|| Lexer::for_language(language));
        if let Some(lexer) = lexer {
            keywords.extend(lexer.words().map(str::to_string));
        }
        keywords.sort();
        keywords.dedup();
        let mut cur = String::new();
        for ch in self.state.text().chars() {
            if ch.is_alphanumeric() || ch == '_' {
                cur.push(ch);
            } else if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            words.push(cur);
        }
        words.sort();
        words.dedup();
        self.word_cache = Some(WordCache {
            language,
            version,
            udl_rev,
            keywords,
            words,
        });
    }

    /// The word being typed before the caret (its start index and text).
    fn current_word(&self) -> (usize, String) {
        let head = self.state.head();
        let (line, _) = self.state.line_col_for_char(head);
        let Some((line_start, _)) = self.state.line_char_range(line) else {
            return (head, String::new());
        };
        let mut start = head;
        while start > line_start {
            let prev = self.state.text_in_char_range(start - 1, start);
            match prev.chars().next() {
                Some(c) if c.is_alphanumeric() || c == '_' => start -= 1,
                _ => break,
            }
        }
        (start, self.state.text_in_char_range(start, head))
    }

    /// Set margin and edge display options.
    pub fn set_margin_options(
        &mut self,
        show_border_edge: bool,
        show_bookmark_margin: bool,
        show_change_history_margin: bool,
        show_change_history_indicator: bool,
        cx: &mut Context<Self>,
    ) {
        self.show_border_edge = show_border_edge;
        self.show_bookmark_margin = show_bookmark_margin;
        self.show_change_history_margin = show_change_history_margin;
        self.show_change_history_indicator = show_change_history_indicator;
        cx.notify();
    }

    /// Set Editing preferences that affect editor behavior.
    pub fn set_editing_options(
        &mut self,
        multi_editing: bool,
        line_cut_copy_without_selection: bool,
        disable_selected_text_drag_drop: bool,
        right_click_keeps_selection: bool,
        column_to_multi_editing: bool,
        cx: &mut Context<Self>,
    ) {
        self.multi_editing = multi_editing;
        self.line_cut_copy_without_selection = line_cut_copy_without_selection;
        self.disable_selected_text_drag_drop = disable_selected_text_drag_drop;
        self.right_click_keeps_selection = right_click_keeps_selection;
        self.column_to_multi_editing = column_to_multi_editing;
        if !multi_editing {
            self.state.clear_extra_carets();
        }
        cx.notify();
    }

    /// Configure delimiter selection (Ctrl+double-click).
    pub fn set_delimiter_options(
        &mut self,
        left: &str,
        right: &str,
        entire_document: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(left) = left.chars().next() {
            self.delimiter_left = left;
        }
        if let Some(right) = right.chars().next() {
            self.delimiter_right = right;
        }
        self.delimiter_on_entire_document = entire_document;
        cx.notify();
    }

    /// Configure clickable link behavior.
    pub fn set_link_options(
        &mut self,
        enabled: bool,
        no_underline: bool,
        fullbox: bool,
        schemes: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.clickable_link_requested = enabled;
        self.clickable_link_enabled = enabled && self.large_file_policy.clickable_link_allowed;
        self.clickable_link_no_underline = no_underline;
        self.clickable_link_fullbox = fullbox;
        let mut combined = vec![
            "http://".to_string(),
            "https://".to_string(),
            "ftp://".to_string(),
        ];
        for scheme in schemes {
            if !scheme.is_empty() && !combined.iter().any(|s| s == &scheme) {
                combined.push(scheme);
            }
        }
        self.uri_schemes = combined;
        cx.notify();
    }

    /// Force re-tokenization (e.g. after lexer-affecting settings change).
    pub fn invalidate_lex_cache(&mut self, cx: &mut Context<Self>) {
        self.lex_cache.version = u64::MAX;
        self.lex_cache.udl_rev = u64::MAX;
        self.lex_cache.states.clear();
        self.lex_cache.lookahead_deps.clear();
        self.bump_style_revision();
        self.line_width_cache = None;
        self.wrap_cache = None;
        cx.notify();
    }

    /// Show or hide wrapped-row continuation markers.
    pub fn set_show_wrap_marker(&mut self, on: bool, cx: &mut Context<Self>) {
        self.show_wrap_marker = on;
        cx.notify();
    }

    /// Enable or disable the brief autocomplete candidate list.
    pub fn set_completion_brief(&mut self, on: bool, cx: &mut Context<Self>) {
        self.completion_brief = on;
        if on {
            self.completion = None;
        }
        cx.notify();
    }

    /// Enable or disable automatic function parameter hints while typing.
    pub fn set_auto_completion_func_params(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.auto_completion_func_params == on {
            return;
        }
        self.auto_completion_func_params = on;
        if !on {
            self.call_tip = None;
        }
        cx.notify();
    }

    /// Set smart-highlight matching options and recompute the highlight.
    #[allow(clippy::too_many_arguments)]
    pub fn set_smart_highlight_options(
        &mut self,
        enabled: bool,
        case_sensitive: bool,
        whole_word: bool,
        use_find_settings: bool,
        find_match_case: bool,
        find_whole_word: bool,
        cx: &mut Context<Self>,
    ) {
        self.smart_highlight_requested = enabled;
        self.smart_highlighting = enabled && self.large_file_policy.smart_highlight_allowed;
        self.smart_highlight_case_sensitive = case_sensitive;
        self.smart_highlight_word_only = whole_word;
        self.smart_use_find_settings = use_find_settings;
        self.find_match_case = find_match_case;
        self.find_whole_word = find_whole_word;
        self.smart_cache = None;
        self.refresh_smart_highlight();
        cx.notify();
    }

    /// Apply the effective large-file feature policy.
    pub fn set_large_file_policy(
        &mut self,
        policy: npp_core::config::LargeFilePolicy,
        cx: &mut Context<Self>,
    ) {
        if self.large_file_policy == policy {
            return;
        }
        self.large_file_policy = policy;
        let wrap = self.word_wrap_requested && policy.word_wrap_allowed;
        if self.word_wrap != wrap {
            self.word_wrap = wrap;
            self.scroll_x = px(0.0);
            self.wrap_cache = None;
            self.line_width_cache = None;
        }
        let auto_completion = self.auto_completion_requested && policy.auto_completion_allowed;
        if self.auto_completion != auto_completion {
            self.auto_completion = auto_completion;
            if !auto_completion {
                self.completion = None;
            }
        }
        if !policy.auto_completion_allowed {
            self.call_tip = None;
        }
        self.clickable_link_enabled =
            self.clickable_link_requested && policy.clickable_link_allowed;
        let smart = self.smart_highlight_requested && policy.smart_highlight_allowed;
        if self.smart_highlighting != smart {
            self.smart_highlighting = smart;
            self.refresh_smart_highlight();
        }
        self.lex_cache = LexCache::default();
        self.bump_style_revision();
        self.line_width_cache = None;
        self.wrap_cache = None;
        self.tag_match_cache = None;
        cx.notify();
    }

    /// Set whether the line-number margin grows with the line count.
    pub fn set_line_number_dynamic_width(&mut self, on: bool, cx: &mut Context<Self>) {
        self.line_number_dynamic_width = on;
        cx.notify();
    }

    /// Set the folding-margin marker style.
    pub fn set_folder_style(
        &mut self,
        style: npp_core::config::FolderStyle,
        cx: &mut Context<Self>,
    ) {
        self.folder_style = style;
        cx.notify();
    }

    /// Enable/disable XML/HTML tag and attribute matching highlights.
    pub fn set_tag_highlight_options(
        &mut self,
        tag_match: bool,
        tag_attr: bool,
        cx: &mut Context<Self>,
    ) {
        self.tag_match_highlight = tag_match;
        self.tag_attr_highlight = tag_attr;
        self.tag_match_cache = None;
        cx.notify();
    }

    /// Recompute the smart highlight (occurrences of the selected word).
    fn refresh_smart_highlight(&mut self) {
        if !self.smart_highlighting {
            self.smart_word = None;
            self.smart_matches.clear();
            return;
        }
        let (start, end) = self.state.selection();
        if start == end || self.state.char_len() > 2_000_000 {
            self.smart_word = None;
            self.smart_matches.clear();
            return;
        }
        let text = self.state.text_in_char_range(start, end);
        let is_word = !text.is_empty()
            && text.chars().count() <= 64
            && text.chars().all(|c| c.is_alphanumeric() || c == '_');
        if !is_word {
            self.smart_word = None;
            self.smart_matches.clear();
            return;
        }
        let version = self.state.version();
        if let Some((v, w, matches)) = &self.smart_cache
            && *v == version
            && w == &text
        {
            self.smart_word = Some(text);
            self.smart_matches = matches.clone();
            return;
        }
        let (match_case, whole_word) = if self.smart_use_find_settings {
            (self.find_match_case, self.find_whole_word)
        } else {
            (
                self.smart_highlight_case_sensitive,
                self.smart_highlight_word_only,
            )
        };
        let opts = npp_core::SearchOptions {
            match_case,
            whole_word,
            ..Default::default()
        };
        let matches = self.state.find_all(&text, &opts).unwrap_or_default();
        self.smart_cache = Some((version, text.clone(), matches.clone()));
        self.smart_word = Some(text);
        self.smart_matches = matches;
    }

    /// Recompute the autocomplete popup from the word before the caret.
    fn refresh_completion(&mut self, cx: &mut Context<Self>) {
        if !self.auto_completion {
            self.completion = None;
            return;
        }
        self.ensure_words();
        if self.state.has_selection() {
            self.completion = None;
            cx.notify();
            return;
        }
        let (word_start, prefix) = self.current_word();
        if prefix.chars().count() < self.auto_completion_min_chars.max(1) {
            self.completion = None;
            cx.notify();
            return;
        }
        if self.completion_ignore_numbers && prefix.chars().all(|c| c.is_ascii_digit()) {
            self.completion = None;
            cx.notify();
            return;
        }
        // Rank candidates by fuzzy score (a contiguous substring match, scored
        // with word-boundary/case bonuses) so the closest completions come
        // first. Prefix matches win because the start of a word is boosted.
        let items: Vec<String> = match &self.word_cache {
            Some(cache) => {
                let candidates: Vec<&String> = match self.completion_source {
                    npp_core::config::AutoCompletionSource::Function => {
                        cache.keywords.iter().collect()
                    }
                    npp_core::config::AutoCompletionSource::Word => cache.words.iter().collect(),
                    npp_core::config::AutoCompletionSource::Both => {
                        cache.keywords.iter().chain(cache.words.iter()).collect()
                    }
                };
                let mut scored: Vec<(i32, &String)> = candidates
                    .into_iter()
                    .filter_map(|w| {
                        if w.eq_ignore_ascii_case(&prefix) {
                            return None;
                        }
                        let score = npp_core::fuzzy::score(w, &prefix);
                        (score > 0).then_some((score, w))
                    })
                    .collect();
                scored.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
                let limit = if self.completion_brief {
                    5
                } else {
                    MAX_COMPLETION
                };
                scored
                    .into_iter()
                    .take(limit)
                    .map(|(_, w)| w.clone())
                    .collect()
            }
            None => Vec::new(),
        };
        self.completion = if items.is_empty() {
            None
        } else {
            Some(Completion {
                word_start,
                prefix,
                items,
                selected: 0,
            })
        };
        cx.notify();
    }

    /// Accept the highlighted completion. Returns whether one was accepted.
    fn accept_completion(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(c) = self.completion.take() else {
            return false;
        };
        let Some(item) = c.items.get(c.selected).cloned() else {
            return false;
        };
        let prefix_len = c.prefix.chars().count();
        for _ in 0..prefix_len {
            self.record(MacroStep::Backspace);
        }
        self.record(MacroStep::Insert(item.clone()));
        let end = c.word_start + c.prefix.chars().count();
        self.state.replace_chars(c.word_start, end, &item);
        self.state
            .set_cursor(c.word_start + item.chars().count(), false);
        self.marked_range = None;
        self.after_content_change(window, cx);
        true
    }

    /// Move the highlighted completion by `delta` (wrapping).
    fn completion_select(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(c) = &mut self.completion {
            let n = c.items.len();
            if n > 0 {
                c.selected = ((c.selected as isize + delta).rem_euclid(n as isize)) as usize;
                cx.notify();
            }
        }
    }

    /// Whether the autocomplete popup is open.
    pub fn completion_open(&self) -> bool {
        self.completion.is_some()
    }

    /// View-relative position (top-left) for the autocomplete popup, below the
    /// caret.
    fn completion_anchor(&mut self) -> Point<Pixels> {
        let head = self.state.head();
        let (line, col) = self.state.line_col_for_char(head);
        let (row, _, caret_x) = self.caret_row_geometry(line, col, self.state.head_virtual());
        let x = self.gutter_width() - self.scroll_x + px(caret_x);
        let y = self.line_height() * (row as f32 + 1.0) - self.scroll_y;
        point(x, y)
    }

    /// Highlight the candidate at `index` and accept it (popup click).
    fn accept_completion_index(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(c) = &mut self.completion
            && index < c.items.len()
        {
            c.selected = index;
        }
        self.accept_completion(window, cx);
    }

    /// Close the autocomplete popup.
    pub fn dismiss_completion(&mut self, cx: &mut Context<Self>) {
        if self.completion.take().is_some() {
            cx.notify();
        }
    }

    /// Ensure the API signature file for the active language/UDL is loaded.
    fn ensure_signature_cache(&mut self) {
        let language = self.state.language();
        let udl_rev = self.udl_rev;
        if let Some(cache) = &self.signature_cache
            && cache.language == language
            && cache.udl_rev == udl_rev
        {
            return;
        }
        let udl_name = self.udl.as_ref().map(|udl| udl.name.clone());
        let api = npp_core::load_api_file(
            &npp_core::Config::config_dir(),
            language,
            udl_name.as_deref(),
        );
        self.signature_cache = Some(SignatureCache {
            language,
            udl_rev,
            api,
        });
        self.document_signature_cache = None;
    }

    /// Call syntax for the active language (API environment or defaults).
    fn call_tip_environment(&mut self) -> ApiEnvironment {
        self.ensure_signature_cache();
        self.signature_cache
            .as_ref()
            .and_then(|cache| cache.api.as_ref())
            .map(|api| api.environment.clone())
            .unwrap_or_else(|| npp_core::default_environment_for(self.state.language()))
    }

    /// Look up a function's overloads: API XML first, then definitions in the
    /// current document.
    fn lookup_overloads(
        &mut self,
        function_name: &str,
        env: &ApiEnvironment,
    ) -> Option<Vec<FunctionOverload>> {
        self.ensure_signature_cache();
        let api_overloads = self
            .signature_cache
            .as_ref()
            .and_then(|cache| cache.api.as_ref())
            .and_then(|api| api.overloads_for(function_name))
            .map(|overloads| overloads.to_vec());
        if api_overloads.is_some() {
            return api_overloads;
        }
        let language = self.state.language();
        if self.udl.is_none() && language == Language::plain() {
            return None;
        }
        if !self.large_file_policy.auto_completion_allowed
            || self.state.char_len() > DOCUMENT_SIGNATURE_CHAR_LIMIT
        {
            return None;
        }
        let udl_rev = self.udl_rev;
        let version = self.state.version();
        let cache_fresh = self.document_signature_cache.as_ref().is_some_and(|cache| {
            cache.language == language && cache.udl_rev == udl_rev && cache.version == version
        });
        if !cache_fresh {
            let text = self.state.text();
            let signatures = npp_core::extract_signatures(&text, language);
            self.document_signature_cache = Some(DocumentSignatureCache {
                language,
                udl_rev,
                version,
                signatures,
            });
        }
        let found = self.document_signature_cache.as_ref().and_then(|cache| {
            npp_core::find_signature(&cache.signatures, function_name, env.ignore_case).or_else(
                || {
                    // Dotted languages (e.g. Python) parse `obj.method` as one
                    // identifier; match the method definition when present.
                    if env.additional_word_chars.contains('.')
                        && let Some((_, method)) = function_name.rsplit_once('.')
                    {
                        npp_core::find_signature(&cache.signatures, method, env.ignore_case)
                    } else {
                        None
                    }
                },
            )
        });
        found.map(|signature| signature.overloads.clone())
    }

    /// Recompute the parameter hint at the caret. Returns whether a hint is
    /// shown (used to suppress word completion while typing arguments).
    fn recompute_parameter_hint(&mut self, cx: &mut Context<Self>) -> bool {
        if self.state.has_extra_carets() {
            let had = self.call_tip.take().is_some();
            if had {
                cx.notify();
            }
            return false;
        }
        let env = self.call_tip_environment();
        let (line, col) = self.state.line_col();
        let line_text = self.state.line(line).unwrap_or_default();
        let prefix: String = line_text.chars().take(col).collect();
        let Some((function_name, param_index)) = npp_core::call_context_at(&prefix, &env) else {
            let had = self.call_tip.take().is_some();
            if had {
                cx.notify();
            }
            return false;
        };
        let language = self.state.language();
        let udl_rev = self.udl_rev;
        let reusable = self.call_tip.as_ref().is_some_and(|tip| {
            tip.language == language
                && tip.udl_rev == udl_rev
                && tip.env == env
                && tip.matches_function(&function_name)
        });
        if reusable {
            if let Some(tip) = self.call_tip.as_mut() {
                tip.function_name = function_name;
                tip.param_index = param_index;
                let overload_index = npp_core::choose_overload_index(
                    &tip.overloads,
                    param_index,
                    tip.overload_index,
                );
                tip.overload_index = overload_index;
            }
        } else {
            let Some(overloads) = self.lookup_overloads(&function_name, &env) else {
                let had = self.call_tip.take().is_some();
                if had {
                    cx.notify();
                }
                return false;
            };
            if overloads.is_empty() {
                let had = self.call_tip.take().is_some();
                if had {
                    cx.notify();
                }
                return false;
            }
            let overload_index = npp_core::choose_overload_index(&overloads, param_index, 0);
            self.call_tip = Some(CallTip {
                function_name,
                overloads,
                overload_index,
                param_index,
                env,
                language,
                udl_rev,
            });
        }
        self.completion = None;
        cx.notify();
        true
    }

    /// Update the hint after a typed character, following upstream's
    /// `AutoCompletion::update` gating.
    fn on_parameter_hint_input(&mut self, ch: char, cx: &mut Context<Self>) -> bool {
        if self.macro_recording || self.macro_playing {
            if self.call_tip.take().is_some() {
                cx.notify();
            }
            return false;
        }
        if !self.large_file_policy.auto_completion_allowed {
            if self.call_tip.take().is_some() {
                cx.notify();
            }
            return false;
        }
        if !self.auto_completion_func_params && self.call_tip.is_none() {
            return false;
        }
        if self.state.has_extra_carets() {
            if self.call_tip.take().is_some() {
                cx.notify();
            }
            return false;
        }
        let env = self.call_tip_environment();
        if self.call_tip.is_none() && ch != env.start && ch != env.param {
            return false;
        }
        self.recompute_parameter_hint(cx)
    }

    /// Show/refresh the hint on demand (`Function Parameters Hint`).
    fn show_parameter_hint_manual(&mut self, cx: &mut Context<Self>) {
        self.recompute_parameter_hint(cx);
    }

    /// Cycle the displayed overload (wrapping) and keep it fitting the
    /// current parameter count like upstream `FunctionCallTip::showCalltip`.
    fn shift_parameter_hint(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(tip) = self.call_tip.as_mut() else {
            return;
        };
        let Some(fitted) = tip.shifted_overload_index(delta) else {
            return;
        };
        tip.overload_index = fitted;
        cx.notify();
    }

    /// Click on an overload arrow in the parameter hint. Mirrors upstream
    /// `AutoCompletion::callTipClick`: up shows the previous overload, down
    /// shows the next, and clicks elsewhere do nothing.
    fn click_parameter_hint_arrow(&mut self, arrow: CallTipArrow, cx: &mut Context<Self>) {
        if self.parameter_hint_can_cycle() {
            self.shift_parameter_hint(arrow.index_delta(), cx);
        }
    }

    /// Start/stop macro recording. Starting clears any previous recording.
    pub fn toggle_macro_recording(&mut self, cx: &mut Context<Self>) {
        if self.macro_recording {
            self.macro_recording = false;
        } else {
            self.macro_steps.clear();
            self.macro_recording = true;
        }
        cx.notify();
    }

    pub fn is_macro_recording(&self) -> bool {
        self.macro_recording
    }

    pub fn macro_len(&self) -> usize {
        self.macro_steps.len()
    }

    /// Replay the recorded macro.
    pub fn play_macro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.macro_steps.is_empty() {
            return;
        }
        let steps = self.macro_steps.clone();
        self.macro_playing = true;
        for step in steps {
            self.apply_macro_step(step);
        }
        self.macro_playing = false;
        self.after_content_change(window, cx);
    }

    /// The steps recorded so far (used to save a named macro).
    pub fn recorded_macro(&self) -> Vec<MacroStep> {
        self.macro_steps.clone()
    }

    /// Play an externally stored macro (a named macro).
    pub fn play_steps(&mut self, steps: &[MacroStep], window: &mut Window, cx: &mut Context<Self>) {
        if steps.is_empty() {
            return;
        }
        self.macro_playing = true;
        for step in steps {
            self.apply_macro_step(step.clone());
        }
        self.macro_playing = false;
        self.after_content_change(window, cx);
    }

    fn apply_macro_step(&mut self, step: MacroStep) {
        match step {
            MacroStep::Insert(text) => self.state.insert_str(&text),
            MacroStep::Backspace => self.state.backspace(),
            MacroStep::Delete => self.state.delete_forward(),
            MacroStep::Enter => self.state.insert_newline_auto_indent(),
            MacroStep::Tab => self.state.insert_tab(),
            MacroStep::Unindent => self.state.unindent_lines(),
            MacroStep::Motion(motion, extend) => {
                self.state
                    .move_cursor_virtual(motion, extend, PAGE_LINES, self.virtual_space)
            }
            MacroStep::SelectAll => self.state.select_all(),
            MacroStep::Undo => {
                let _ = self.state.undo();
            }
            MacroStep::Redo => {
                let _ = self.state.redo();
            }
            MacroStep::DuplicateLine => self.state.duplicate_line(),
            MacroStep::DeleteLine => self.state.delete_line(),
            MacroStep::MoveLineUp => {
                let _ = self.state.move_lines(true);
            }
            MacroStep::MoveLineDown => {
                let _ = self.state.move_lines(false);
            }
            MacroStep::Cut => {
                if self.state.has_selection() {
                    let selected = self.state.selected_text();
                    self.state.backspace();
                    self.clipboard = Some(selected);
                }
            }
            MacroStep::Copy => {
                self.clipboard = Some(self.state.selected_text());
            }
            MacroStep::Paste(text) => {
                self.state.insert_str(&text);
            }
        }
    }

    /// Width of the bookmark strip (collapses when hidden).
    fn bookmark_margin_width(&self) -> Pixels {
        if self.show_bookmark_margin {
            px(BOOKMARK_WIDTH)
        } else {
            px(0.0)
        }
    }

    /// Attach/refresh the GPUI text system used to measure glyph advances.
    /// Returns true when the font configuration changed and cached metrics
    /// were rebuilt.
    fn sync_text_source(&mut self, window: &mut Window, font: Font, font_size: Pixels) -> bool {
        let size_px = font_size.as_f32();
        let key = (font.family.to_string(), size_px.to_bits());
        if self.width_source.text_system.is_some() && self.text_source_key.as_ref() == Some(&key) {
            return false;
        }
        let text_system = window.text_system().clone();
        let fallback = self.last_char_width.as_f32().max(1.0);
        let mut source = EditorTextWidthSource {
            text_system: Some(text_system),
            font,
            font_size: size_px,
            fallback_space_width: fallback,
            fallback_reference_width: fallback,
        };
        let space = source.grapheme_width(" ").max(1.0);
        let reference = source.grapheme_width("M").max(1.0);
        source.fallback_space_width = space;
        source.fallback_reference_width = reference;
        self.width_source = source;
        self.text_metrics.configure(space, reference);
        self.text_metrics
            .preload_styled_spaces(&mut self.width_source);
        self.text_metrics.preload_digits(&mut self.width_source);
        self.last_char_width = px(reference);
        self.text_source_key = Some(key);
        self.line_width_cache = None;
        self.wrap_cache = None;
        true
    }

    /// Measured caret x offset (including virtual columns) and the caret
    /// grapheme's advance width.
    fn caret_geometry_at(&mut self, line: usize, col: usize, virtual_columns: usize) -> (f32, f32) {
        let tab_width = self.state.tab_width();
        let text = self.state.line(line).unwrap_or_default();
        let spans = self.line_style_spans(line);
        let (x, advance) = self.text_metrics.caret_geometry_styled(
            &text,
            col,
            tab_width,
            &spans,
            &mut self.width_source,
        );
        (
            virtual_caret_x(x, self.text_metrics.space_width(), virtual_columns),
            advance,
        )
    }

    /// Resolved `(line, start_char, end_char)` of visual row `row`, with the
    /// unwrapped sentinel replaced by the line's character length.
    fn visual_row_range(&self, row: usize) -> Option<(usize, usize, usize)> {
        let cache = self.wrap_cache.as_ref()?;
        let (line, start, end) = *cache.rows.get(row)?;
        let line_len = self
            .state
            .line_char_range(line)
            .map(|(s, e)| e.saturating_sub(s))
            .unwrap_or(0);
        let start = start.min(line_len);
        let end = if end == usize::MAX {
            line_len
        } else {
            end.min(line_len)
        };
        Some((line, start, end))
    }

    /// Visual row, row start character and caret x offset (px relative to the
    /// row's left edge) for `(line, col, virtual_columns)`.
    fn caret_row_geometry(
        &mut self,
        line: usize,
        col: usize,
        virtual_columns: usize,
    ) -> (usize, usize, f32) {
        self.ensure_wrap();
        let row = self
            .wrap_cache
            .as_ref()
            .and_then(|cache| cache.row_for_col(line, col));
        let Some(row) = row else {
            let (x, _) = self.caret_geometry_at(line, col, virtual_columns);
            return (line, 0, x);
        };
        let Some((row_line, start, end)) = self.visual_row_range(row) else {
            let (x, _) = self.caret_geometry_at(line, col, virtual_columns);
            return (row, 0, x);
        };
        let line_text = self.state.line(row_line).unwrap_or_default();
        let line_len = line_text.chars().count();
        let row_text: String = if start == 0 && end >= line_len {
            line_text
        } else {
            line_text
                .chars()
                .skip(start)
                .take(end.saturating_sub(start))
                .collect()
        };
        let rel_col = col.saturating_sub(start).min(end.saturating_sub(start));
        let tab_width = self.state.tab_width();
        let line_spans = self.line_style_spans(row_line);
        let row_spans = slice_style_spans(&line_spans, start, end.min(line_len));
        let (mut x, _) = self.text_metrics.caret_geometry_styled(
            &row_text,
            rel_col,
            tab_width,
            &row_spans,
            &mut self.width_source,
        );
        if col >= end && virtual_columns > 0 {
            x += self.text_metrics.space_width() * virtual_columns as f32;
        }
        (row, start, x)
    }

    /// Move the caret by visual rows when word wrap is active. Returns false
    /// for non-vertical motions and when wrapping is off.
    fn move_wrap_vertical(&mut self, motion: Motion, extend: bool, virtual_space: bool) -> bool {
        if !self.word_wrap {
            return false;
        }
        let delta: isize = match motion {
            Motion::Up => -1,
            Motion::Down => 1,
            Motion::PageUp => -(self.viewport_rows().max(1) as isize),
            Motion::PageDown => self.viewport_rows().max(1) as isize,
            _ => return false,
        };
        self.ensure_wrap();
        let Some(total) = self.wrap_cache.as_ref().map(|cache| cache.rows.len()) else {
            return false;
        };
        if total == 0 {
            return false;
        }
        let (line, col) = self.state.line_col();
        let (current_row, _, current_x) =
            self.caret_row_geometry(line, col, self.state.head_virtual());
        let preferred_x = *self.wrap_preferred_x.get_or_insert(current_x);
        let target_row = (current_row as isize + delta).clamp(0, total as isize - 1) as usize;
        let Some((target_line, row_start, row_end)) = self.visual_row_range(target_row) else {
            return false;
        };
        let line_text = self.state.line(target_line).unwrap_or_default();
        let line_len = line_text.chars().count();
        let row_text: String = if row_start == 0 && row_end >= line_len {
            line_text
        } else {
            line_text
                .chars()
                .skip(row_start)
                .take(row_end.saturating_sub(row_start))
                .collect()
        };
        let tab_width = self.state.tab_width();
        let line_spans = self.line_style_spans(target_line);
        let row_spans = slice_style_spans(&line_spans, row_start, row_end.min(line_len));
        let mut col_in_row = self.text_metrics.char_col_at_x_styled(
            &row_text,
            preferred_x,
            tab_width,
            &row_spans,
            &mut self.width_source,
        );
        let row_width = self.text_metrics.measure_line_styled(
            &row_text,
            tab_width,
            &row_spans,
            &mut self.width_source,
        );
        let at_line_end = row_end >= line_len;
        let mut virtual_cols = 0usize;
        if at_line_end && preferred_x > row_width {
            col_in_row = row_text.chars().count();
            if virtual_space {
                virtual_cols = virtual_columns_from_extra_width(
                    preferred_x - row_width,
                    self.text_metrics.space_width(),
                );
            }
        }
        let target_col = (row_start + col_in_row).min(row_end.max(row_start));
        let (line_start, _) = self.state.line_char_range(target_line).unwrap_or((0, 0));
        let idx = line_start + target_col.min(line_len);
        self.state.set_cursor_virtual(idx, virtual_cols, extend);
        true
    }

    /// Widest line in the document using measured advances. Cached per
    /// document version, font, tab width and syntax-style revision, and updated
    /// only for the changed line range after a single edit.
    fn measured_max_line_width(&mut self) -> f32 {
        let style_rev = self.current_style_revision();
        let version = self.state.version();
        let tab_width = self.state.tab_width();
        let line_count = self.state.line_count().max(1);
        let key = LineWidthKey::new(
            version,
            self.font_family.clone(),
            self.font_size * self.zoom,
            tab_width,
            style_rev,
        );
        if let Some(cache) = &self.line_width_cache
            && cache.line_count == line_count
            && cache.widths.len() == line_count
            && cache.key == key
        {
            return cache.max_width;
        }
        let reuse = self
            .line_width_cache
            .as_ref()
            .is_some_and(|cache| can_incrementally_update_line_widths(cache, &key, line_count));
        let language = self.state.language();
        let udl_rev = self.udl_rev;
        let styling_allowed = self.large_file_policy.styling_allowed;
        let text_changed = {
            let lo = self.state.change_line().min(line_count - 1);
            let hi = self.state.change_end_line().min(line_count - 1);
            lo.min(hi)..=hi.max(lo)
        };
        let changed_range = if reuse {
            lex_cache_effective_change_range(
                &self.state,
                &mut self.lex_cache,
                language,
                udl_rev,
                self.udl.as_ref(),
                styling_allowed,
                text_changed,
            )
        } else {
            text_changed
        };
        let tables = LineStyleTables::new(language, self.udl.as_ref(), &self.style_overrides);
        let styles = tables.syntax_styles(&self.style_overrides);
        let state = &self.state;
        let udl = self.udl.as_ref();
        let marked = self.marked_range.clone();
        let lex_cache = &mut self.lex_cache;
        let metrics = &mut self.text_metrics;
        let source = &mut self.width_source;
        let mut measure = |line: usize| -> f32 {
            let text = state.line(line).unwrap_or_default();
            let tokens = lex_tokens_for_line(
                state,
                lex_cache,
                language,
                udl_rev,
                udl,
                styling_allowed,
                line,
            );
            let line_start = state.line_char_range(line).map(|(s, _)| s).unwrap_or(0);
            let spans =
                style_spans_from_tokens(&text, &tokens, &styles, marked.as_ref(), line_start);
            metrics.measure_line_styled(&text, tab_width, &spans, source)
        };
        if reuse {
            let mut cache = self
                .line_width_cache
                .take()
                .expect("reuse requires cached widths");
            cache.update_range(
                *changed_range.start()..*changed_range.end() + 1,
                &mut measure,
            );
            cache.key = key;
            let max_width = cache.max_width;
            self.line_width_cache = Some(cache);
            max_width
        } else {
            let cache = LineWidthCache::new(key, line_count, &mut measure);
            let max_width = cache.max_width;
            self.line_width_cache = Some(cache);
            max_width
        }
    }

    /// Width of the line-number gutter (0 when hidden), sized from the widest
    /// GPUI-shaped line-number label (falling back to measured digit advances
    /// before the text system is attached).
    fn gutter_width(&self) -> Pixels {
        let layout = GutterLayout {
            show_line_numbers: self.show_line_numbers,
            dynamic_width: self.line_number_dynamic_width,
            line_count: self.state.line_count(),
            bookmark_visible: self.show_bookmark_margin,
            bookmark_width: BOOKMARK_WIDTH,
            fold_marker_width: FOLD_MARKER_WIDTH,
            number_padding: LINE_NUMBER_PADDING,
            min_number_width: MIN_LINE_NUMBER_WIDTH,
        };
        px(self
            .text_metrics
            .line_number_gutter_width(&layout, |label| {
                self.text_metrics.digit_label_width_shaped(label, |text| {
                    self.width_source.measured_label_width(text)
                })
            }))
    }

    /// Vertical scrollbar geometry `(thumb_top, thumb_h, max_scroll)` in the
    /// view's coordinate space, or `None` when there is nothing to scroll.
    fn vscroll_geometry(&self) -> Option<(f32, f32, f32)> {
        let vh = self.viewport_height.as_f32();
        if vh <= 0.0 {
            return None;
        }
        let mut content_h = self.line_height().as_f32() * self.total_rows().max(1) as f32;
        if self.scroll_beyond_last_line {
            content_h += self.line_height().as_f32() * 3.0;
        }
        if content_h <= vh {
            return None;
        }
        let thumb_h = (vh * vh / content_h).max(24.0).min(vh);
        let max_scroll = (content_h - vh).max(1.0);
        let thumb_top = (self.scroll_y.as_f32() / max_scroll) * (vh - thumb_h);
        Some((thumb_top, thumb_h, max_scroll))
    }

    /// Whether `pos` (view-relative) is on the vertical scrollbar.
    fn on_scrollbar(&self, pos: Point<Pixels>) -> bool {
        pos.x >= self.viewport_width - px(SCROLLBAR_WIDTH)
    }

    /// Line height for the current font size.
    fn line_height(&self) -> Pixels {
        px(self.font_size * self.zoom * LINE_RATIO)
    }

    /// Current zoom multiplier (1.0 = 100%).
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Set the zoom multiplier (clamped to 0.4–4.0) and repaint.
    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom.clamp(0.4, 4.0);
        self.text_source_key = None;
        self.line_width_cache = None;
        self.wrap_cache = None;
        self.wrap_preferred_x = None;
        self.ensure_cursor_visible();
        cx.notify();
    }

    /// Zoom in one step.
    pub fn zoom_in(&mut self, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom * 1.1, cx);
    }

    /// Zoom out one step.
    pub fn zoom_out(&mut self, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom / 1.1, cx);
    }

    /// Reset the zoom to 100%.
    pub fn zoom_reset(&mut self, cx: &mut Context<Self>) {
        self.set_zoom(1.0, cx);
    }

    /// Resolve the editor font from `stylers.model.xml` when the language
    /// changed (`fontName` / `fontSize`).
    fn refresh_font_if_needed(&mut self) {
        let language = self.state.language();
        let udl_rev = self.udl_rev;
        if self.font_language == Some(language) && self.font_udl_rev == udl_rev {
            return;
        }
        self.font_language = Some(language);
        self.font_udl_rev = udl_rev;
        let (name, size) = if let Some(udl) = &self.udl {
            let default = udl
                .styles
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case("DEFAULT"));
            (
                default.and_then(|s| s.font_name.clone()),
                default.and_then(|s| s.font_size),
            )
        } else {
            let table = StyleTable::embedded();
            let lexer_default = table
                .lexer(language.lexer())
                .and_then(|lexer| lexer.default_style());
            let global = table.global("default");
            (
                lexer_default
                    .and_then(|s| s.font_name.clone())
                    .or_else(|| global.and_then(|s| s.font_name.clone())),
                lexer_default
                    .and_then(|s| s.font_size)
                    .or_else(|| global.and_then(|s| s.font_size)),
            )
        };
        if let Some(name) = name.filter(|n| !n.trim().is_empty()) {
            self.font_family = name;
        }
        if let Some(size) = size.filter(|s| *s > 0.0) {
            self.font_size = size;
        }
    }

    /// Set (or clear) the active User Defined Language.
    /// Drop cached signature data and any visible hint after a language
    /// switch so hidden state cannot capture Alt+Up/Down.
    pub fn reset_parameter_hint_state(&mut self, cx: &mut Context<Self>) {
        let had_tip = self.call_tip.take().is_some();
        self.signature_cache = None;
        self.document_signature_cache = None;
        if had_tip {
            cx.notify();
        }
    }

    /// Update the UI localization used by the editor's context menu.
    pub fn set_localization(&mut self, loc: npp_core::Localization, cx: &mut Context<Self>) {
        if self.loc != loc {
            self.loc = loc;
            cx.notify();
        }
    }

    pub fn set_udl(&mut self, udl: Option<npp_core::udl::UdlDef>, cx: &mut Context<Self>) {
        self.udl = udl;
        self.udl_rev = self.udl_rev.wrapping_add(1);
        self.lex_cache.version = u64::MAX;
        self.lex_cache.udl_rev = u64::MAX;
        self.lex_cache.states.clear();
        self.lex_cache.lookahead_deps.clear();
        self.word_cache = None;
        self.call_tip = None;
        self.signature_cache = None;
        self.document_signature_cache = None;
        self.font_language = None;
        self.font_udl_rev = u64::MAX;
        cx.notify();
    }

    /// Current editor font family (used for PDF font embedding).
    pub fn font_family(&self) -> &str {
        &self.font_family
    }

    /// Set the editor font explicitly (from the config / settings dialog).
    pub fn set_font(&mut self, family: &str, size: f32, cx: &mut Context<Self>) {
        self.font_family = if family.trim().is_empty() {
            "monospace".to_string()
        } else {
            family.to_string()
        };
        self.font_size = if size > 0.0 { size } else { DEFAULT_FONT_SIZE };
        // Keep stylers from overriding the explicit choice for this language.
        self.font_language = Some(self.state.language());
        self.text_source_key = None;
        self.line_width_cache = None;
        self.wrap_cache = None;
        self.wrap_preferred_x = None;
        cx.notify();
    }

    /// Show or hide the line-number gutter.
    /// Enable or disable virtual space beyond line ends.
    pub fn set_virtual_space(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.virtual_space != enabled {
            self.virtual_space = enabled;
            if !enabled {
                self.state.clear_virtual_space();
            }
            cx.notify();
        }
    }

    pub fn set_show_line_numbers(&mut self, show: bool, cx: &mut Context<Self>) {
        self.show_line_numbers = show;
        cx.notify();
    }

    /// Whether long lines wrap to the viewport width.
    pub fn word_wrap(&self) -> bool {
        self.word_wrap
    }

    /// Configured word-wrap preference before large-file restrictions.
    pub fn word_wrap_requested(&self) -> bool {
        self.word_wrap_requested
    }

    /// Whether the line-number gutter is shown.
    pub fn show_line_numbers(&self) -> bool {
        self.show_line_numbers
    }

    /// Whether the split-pane Markdown preview is visible.
    pub fn markdown_preview(&self) -> bool {
        self.show_markdown_preview
    }

    /// Show or hide the split-pane Markdown preview.
    pub fn set_markdown_preview(&mut self, on: bool, cx: &mut Context<Self>) {
        self.show_markdown_preview = on;
        if !on {
            self.image_viewer.reset();
            self.markdown_scroll.reset();
        }
        cx.notify();
    }

    /// Close any open Markdown image enlargement overlay.
    pub fn close_markdown_image_viewer(&mut self, cx: &mut Context<Self>) {
        if self.image_viewer.close() {
            cx.notify();
        }
    }

    /// Replace the user style overrides (Style Configurator).
    pub fn set_style_overrides(&mut self, styles: npp_core::UserStyles, cx: &mut Context<Self>) {
        self.style_overrides = styles;
        self.bump_style_revision();
        self.line_width_cache = None;
        self.wrap_cache = None;
        cx.notify();
    }

    /// Set the caret-line highlight style.
    pub fn set_highlight_active_line(
        &mut self,
        mode: HighlightActiveLineMode,
        cx: &mut Context<Self>,
    ) {
        self.highlight_active_line = mode;
        cx.notify();
    }

    /// Set the frame width for the caret-line outline (clamped to 1..=6).
    pub fn set_highlight_active_line_frame_width(&mut self, width: usize, cx: &mut Context<Self>) {
        self.highlight_active_line_frame_width = width.clamp(1, 6);
        cx.notify();
    }

    /// Enable/disable the keyword autocomplete popup.
    pub fn set_auto_completion(&mut self, on: bool, cx: &mut Context<Self>) {
        self.auto_completion_requested = on;
        self.auto_completion = on && self.large_file_policy.auto_completion_allowed;
        if !self.auto_completion {
            self.completion = None;
        }
        cx.notify();
    }

    /// Set the minimum prefix length required for autocomplete candidates.
    pub fn set_auto_completion_min_chars(&mut self, min_chars: usize, cx: &mut Context<Self>) {
        self.auto_completion_min_chars = min_chars.clamp(1, 9);
        cx.notify();
    }

    /// Whether Enter confirms the highlighted autocomplete candidate.
    pub fn set_completion_enter_confirm(&mut self, on: bool, cx: &mut Context<Self>) {
        self.completion_enter_confirm = on;
        cx.notify();
    }

    /// Whether Tab confirms the highlighted autocomplete candidate.
    pub fn set_completion_tab_confirm(&mut self, on: bool, cx: &mut Context<Self>) {
        self.completion_tab_confirm = on;
        cx.notify();
    }

    /// Whether purely numeric prefixes are ignored by autocomplete.
    pub fn set_auto_completion_ignore_numbers(&mut self, on: bool, cx: &mut Context<Self>) {
        self.completion_ignore_numbers = on;
        cx.notify();
    }

    /// Set which candidate source autocomplete uses.
    pub fn set_completion_source(
        &mut self,
        source: npp_core::config::AutoCompletionSource,
        cx: &mut Context<Self>,
    ) {
        self.completion_source = source;
        self.completion = None;
        cx.notify();
    }

    /// Enable/disable misspelled-word underlining.
    pub fn set_spell_check(&mut self, on: bool, cx: &mut Context<Self>) {
        self.spell_check = on;
        cx.notify();
    }

    /// Show spaces/tabs and end-of-line markers.
    pub fn set_show_whitespace(&mut self, whitespace: bool, eol: bool, cx: &mut Context<Self>) {
        self.show_whitespace = whitespace;
        self.show_eol = eol;
        cx.notify();
    }

    /// Enable/disable auto-closing of brackets and quotes.
    pub fn set_auto_close(&mut self, on: bool) {
        self.auto_close = on;
    }

    /// Enable/disable individual auto-close pairs.
    pub fn set_auto_close_pairs(&mut self, parens: bool, square: bool, braces: bool) {
        self.auto_close_parens = parens;
        self.auto_close_square = square;
        self.auto_close_braces = braces;
    }

    fn auto_close_pair_enabled(&self, ch: char) -> bool {
        match ch {
            '(' | ')' => self.auto_close_parens,
            '[' | ']' => self.auto_close_square,
            '{' | '}' => self.auto_close_braces,
            _ => false,
        }
    }

    /// Set whether scrolling past the last line is allowed.
    pub fn set_scroll_beyond_last_line(&mut self, on: bool) {
        self.scroll_beyond_last_line = on;
    }

    /// Set the edge/print-margin column (0 = disabled).
    pub fn set_edge_column(&mut self, col: usize, cx: &mut Context<Self>) {
        self.edge_column = col;
        cx.notify();
    }

    /// Turn word wrap on or off.
    pub fn set_word_wrap(&mut self, on: bool, cx: &mut Context<Self>) {
        self.word_wrap_requested = on;
        let effective = on && self.large_file_policy.word_wrap_allowed;
        if self.word_wrap != effective {
            self.word_wrap = effective;
            self.scroll_x = px(0.0);
            self.wrap_cache = None;
            self.wrap_preferred_x = None;
            self.line_width_cache = None;
        }
        cx.notify();
    }

    /// Scroll so that `line` is at the top of the viewport.
    pub fn scroll_to_line(&mut self, line: usize, cx: &mut Context<Self>) {
        self.ensure_wrap();
        let row = self
            .wrap_cache
            .as_ref()
            .and_then(|c| c.line_start.get(line).copied())
            .unwrap_or(line);
        self.scroll_y = self.line_height() * row as f32;
        self.clamp_scroll();
        cx.notify();
    }

    /// First visible visual row.
    pub fn scroll_row(&self) -> usize {
        (self.scroll_y / self.line_height()).floor().max(0.0) as usize
    }

    /// Number of visual rows that fit in the viewport.
    pub fn viewport_rows(&self) -> usize {
        if self.viewport_height <= px(0.0) {
            return 1;
        }
        (self.viewport_height / self.line_height()).ceil() as usize
    }

    /// Total visual rows in the document.
    pub fn total_row_count(&self) -> usize {
        self.total_rows().max(1)
    }

    /// Width available to text when wrapping, in pixels.
    fn wrap_available_width(&self) -> f32 {
        (self.viewport_width - self.gutter_width() - px(SCROLLBAR_WIDTH))
            .max(px(1.0))
            .as_f32()
    }

    /// Identity of the visual-row layout for the current view state.
    fn wrap_key(&self, style_rev: u64) -> WrapKey {
        WrapKey::new(
            self.state.version(),
            self.wrap_available_width(),
            self.font_family.clone(),
            self.font_size * self.zoom,
            self.state.tab_width(),
            self.word_wrap,
            self.fold_rev,
            style_rev,
        )
    }

    /// Rebuild the visual-row cache when its layout key changed.
    ///
    /// A single edit whose document line count and layout inputs did not change
    /// (version is exactly one ahead of the cached key) only re-splits the
    /// changed line range and shifts later `line_start` offsets, reusing rows
    /// of all other lines. Layout changes (available width, font
    /// family/size/zoom, tab setting, wrap mode, fold revision), line-count
    /// changes and version jumps (macro playback, batched undo/redo, multiple
    /// edits) rebuild every visible line. Cached per-grapheme advances in
    /// `TextMetrics` are reused in both cases, and unchanged frames hit the key
    /// check and do no work.
    fn ensure_wrap(&mut self) {
        let style_rev = self.current_style_revision();
        let key = self.wrap_key(style_rev);
        if wrap_cache_is_current(self.wrap_cache.as_ref().map(|cache| &cache.key), &key) {
            return;
        }
        let line_count = self.state.line_count();
        self.ensure_folds();
        let hidden = self.hidden_lines(line_count);
        let available_width = self.wrap_available_width();
        let tab_width = self.state.tab_width();
        let word_wrap = self.word_wrap;
        let language = self.state.language();
        let udl_rev = self.udl_rev;
        let styling_allowed = self.large_file_policy.styling_allowed;
        let incremental = self
            .wrap_cache
            .as_ref()
            .and_then(|cache| {
                incremental_wrap_change_range(
                    cache,
                    &key,
                    line_count,
                    self.state.change_line(),
                    self.state.change_end_line(),
                )
            })
            .map(|text_changed| {
                lex_cache_effective_change_range(
                    &self.state,
                    &mut self.lex_cache,
                    language,
                    udl_rev,
                    self.udl.as_ref(),
                    styling_allowed,
                    text_changed,
                )
            })
            .filter(|changed| {
                self.wrap_cache.as_ref().is_some_and(|cache| {
                    can_incrementally_update_wrap_cache(cache, &key, line_count, changed)
                })
            });
        let tables = LineStyleTables::new(language, self.udl.as_ref(), &self.style_overrides);
        let styles = tables.syntax_styles(&self.style_overrides);
        let state = &self.state;
        let udl = self.udl.as_ref();
        let marked = self.marked_range.clone();
        let lex_cache = &mut self.lex_cache;
        let metrics = &mut self.text_metrics;
        let source = &mut self.width_source;
        let mut rows_for_line = |ln: usize| -> Vec<(usize, usize)> {
            if hidden.get(ln).copied().unwrap_or(true) {
                return Vec::new();
            }
            if !word_wrap {
                return vec![(0, usize::MAX)];
            }
            let text = state.line(ln).unwrap_or_default();
            let tokens = lex_tokens_for_line(
                state,
                lex_cache,
                language,
                udl_rev,
                udl,
                styling_allowed,
                ln,
            );
            let line_start = state.line_char_range(ln).map(|(s, _)| s).unwrap_or(0);
            let spans =
                style_spans_from_tokens(&text, &tokens, &styles, marked.as_ref(), line_start);
            metrics.wrap_line_styled(&text, available_width, tab_width, &spans, source)
        };
        if let Some(changed) = incremental
            && let Some(mut cache) = self.wrap_cache.take()
            && cache.update_lines(key.clone(), changed, &mut rows_for_line)
        {
            self.wrap_cache = Some(cache);
            return;
        }
        let mut rows = Vec::new();
        let mut line_start = Vec::with_capacity(line_count + 1);
        for ln in 0..line_count {
            line_start.push(rows.len());
            for (start, end) in rows_for_line(ln) {
                rows.push((ln, start, end));
            }
        }
        line_start.push(rows.len());
        self.wrap_cache = Some(WrapCache {
            key,
            rows,
            line_start,
        });
    }

    /// Recompute the foldable regions (indentation based) for the current
    /// document version.
    fn ensure_folds(&mut self) {
        let version = self.state.version();
        if let Some((v, _)) = &self.fold_cache
            && *v == version
        {
            return;
        }
        let indents = self.state.line_indents();
        let regions = compute_fold_regions(&indents);
        self.fold_cache = Some((version, regions));
    }

    /// Fold regions for the current document.
    fn fold_regions(&self) -> &[(usize, usize)] {
        self.fold_cache
            .as_ref()
            .map(|(_, r)| r.as_slice())
            .unwrap_or(&[])
    }

    /// Whether `line` starts a foldable region.
    fn is_fold_start(&self, line: usize) -> bool {
        self.fold_regions().iter().any(|(s, _)| *s == line)
    }

    /// End line of the region starting at `line`, if any.
    fn fold_end(&self, line: usize) -> Option<usize> {
        self.fold_regions()
            .iter()
            .find(|(s, _)| *s == line)
            .map(|(_, e)| *e)
    }

    /// Per-line hidden flags from the collapsed regions.
    fn hidden_lines(&self, n: usize) -> Vec<bool> {
        let mut hidden = vec![false; n];
        for &start in &self.collapsed {
            if let Some(end) = self.fold_end(start) {
                for h in hidden.iter_mut().take((end + 1).min(n)).skip(start + 1) {
                    *h = true;
                }
            }
        }
        hidden
    }

    /// Toggle the fold that starts at `line`.
    pub fn toggle_fold(&mut self, line: usize, cx: &mut Context<Self>) {
        self.ensure_folds();
        if self.fold_end(line).is_none() {
            return;
        }
        if self.collapsed.contains(&line) {
            self.collapsed.remove(&line);
        } else {
            self.collapsed.insert(line);
            // Move the caret out of the now-hidden region.
            let (caret_line, _) = self.state.line_col();
            if caret_line > line
                && caret_line <= self.fold_end(line).unwrap_or(line)
                && let Some((_, end)) = self.state.line_char_range(line)
            {
                self.state.set_cursor(end, false);
            }
        }
        self.fold_rev += 1;
        self.wrap_cache = None;
        self.ensure_cursor_visible();
        cx.notify();
    }

    /// Document line shown at visual row `row`.
    fn line_at_row(&self, row: usize) -> Option<usize> {
        self.wrap_cache
            .as_ref()
            .and_then(|c| c.rows.get(row).map(|r| r.0))
    }

    /// Visual row index of the cursor.
    fn cursor_row(&self) -> usize {
        let (line, col) = self.state.line_col();
        let Some(cache) = &self.wrap_cache else {
            return line;
        };
        let base = cache.line_start.get(line).copied().unwrap_or(line);
        let line_rows_end = cache
            .line_start
            .get(line + 1)
            .copied()
            .unwrap_or(cache.rows.len());
        if line_rows_end <= base {
            return base;
        }
        if col == 0 {
            return base;
        }
        for (offset, &(_, start, end)) in cache.rows[base..line_rows_end].iter().enumerate() {
            // A caret at a row boundary belongs to the row ending there,
            // matching the rendering/hit-test rules.
            if col > start && (col <= end || end == usize::MAX) {
                return base + offset;
            }
        }
        line_rows_end - 1
    }

    /// Total number of visual rows (uses the cache; call `ensure_wrap` first).
    fn total_rows(&self) -> usize {
        self.wrap_cache
            .as_ref()
            .map(|c| c.rows.len())
            .unwrap_or_else(|| self.state.line_count().max(1))
    }

    /// Tokenize lines `first..=last` (inclusive), using the cached line states.
    /// Extends the cache as needed; only re-lexes from the last changed line.
    fn lex_lines(&mut self, first: usize, last: usize) -> Vec<Vec<Token>> {
        if !self.large_file_policy.styling_allowed {
            return vec![Vec::new(); last.saturating_sub(first) + 1];
        }
        let language = self.state.language();
        let udl_rev = self.udl_rev;
        sync_lex_cache_identity(
            &self.state,
            &mut self.lex_cache,
            language,
            udl_rev,
            self.udl.as_ref(),
        );

        let editor_state = &self.state;
        let LexCache {
            lexer,
            states,
            lookahead_deps,
            ..
        } = &mut self.lex_cache;
        let Some(lexer) = lexer.as_ref() else {
            return vec![Vec::new(); last.saturating_sub(first) + 1];
        };
        // Ensure `states[0..=last]` exists, keeping tokens for the visible
        // range so each line is tokenized only once.
        let mut fresh: Vec<Option<Vec<Token>>> = vec![None; last.saturating_sub(first) + 1];
        while states.len() <= last {
            let line_idx = states.len();
            let line = editor_state.line(line_idx).unwrap_or_default();
            let state = states.last().cloned().unwrap_or_default();
            let (tokens, next) = lexer.tokenize_line_with_lookahead(&line, state, |offset| {
                editor_state.line(line_idx + 1 + offset)
            });
            record_lex_lookahead_dep(&next, line_idx, lookahead_deps);
            if line_idx >= first {
                fresh[line_idx - first] = Some(tokens);
            }
            states.push(next);
        }
        fresh
            .into_iter()
            .enumerate()
            .map(|(offset, cached)| {
                let i = first + offset;
                cached.unwrap_or_else(|| {
                    let line = editor_state.line(i).unwrap_or_default();
                    // `states[k]` is the state at the *end* of line k, i.e. the
                    // start of line k+1, so line i starts from `states[i-1]`.
                    let state = match i.checked_sub(1) {
                        Some(prev) => states.get(prev).cloned().unwrap_or_default(),
                        None => LexState::default(),
                    };
                    lexer
                        .tokenize_line_with_lookahead(&line, state, |offset| {
                            editor_state.line(i + 1 + offset)
                        })
                        .0
                })
            })
            .collect()
    }

    /// Character ranges for the current XML/HTML tag match highlight.
    fn tag_match(&mut self) -> npp_core::TagMatch {
        if !self.tag_match_highlight || !self.large_file_policy.styling_allowed {
            return npp_core::TagMatch::default();
        }
        let name = self.state.language().name();
        if !matches!(name, "xml" | "html" | "php" | "asp" | "jsp") {
            return npp_core::TagMatch::default();
        }
        let version = self.state.version();
        let caret = self.state.head();
        let mut result = if let Some((v, c, lang, cached)) = &self.tag_match_cache
            && *v == version
            && *c == caret
            && *lang == name
        {
            cached.clone()
        } else {
            let text = self.state.text();
            let result = npp_core::match_tags_at_for_language(&text, caret, name);
            self.tag_match_cache = Some((version, caret, name, result.clone()));
            result
        };
        if !self.tag_attr_highlight {
            result.attr_spans.clear();
        }
        result
    }

    pub fn set_search_highlights(
        &mut self,
        matches: Vec<(usize, usize)>,
        current: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.search_matches = matches;
        self.search_current = current;
        cx.notify();
    }

    pub fn clear_search_highlights(&mut self, cx: &mut Context<Self>) {
        if !self.search_matches.is_empty() || self.search_current.is_some() {
            self.search_matches.clear();
            self.search_current = None;
            cx.notify();
        }
    }

    /// Set the persistent search marks (all matches of a search).
    pub fn set_marks(&mut self, matches: Vec<(usize, usize)>, cx: &mut Context<Self>) {
        self.mark_matches = matches;
        self.mark_matches.sort_unstable_by_key(|m| (m.0, m.1));
        cx.notify();
    }

    /// Add persistent search marks without removing existing marks, mirroring
    /// Notepad++ Mark All when "Purge for each search" is off.
    pub fn add_marks(&mut self, matches: &[(usize, usize)], cx: &mut Context<Self>) {
        if matches.is_empty() {
            return;
        }
        self.mark_matches.extend_from_slice(matches);
        self.mark_matches.sort_unstable_by_key(|m| (m.0, m.1));
        self.mark_matches.dedup();
        cx.notify();
    }

    /// Remove persistent search marks overlapping `range` (all when `None`),
    /// clipping partially overlapping marks to the surviving sides. Mirrors
    /// `FindReplaceDlg::clearMarks` clearing a selection when "In selection"
    /// is enabled.
    pub fn clear_marks_in_range(&mut self, range: Option<(usize, usize)>, cx: &mut Context<Self>) {
        match range {
            None => self.mark_matches.clear(),
            Some((start, end)) => {
                self.mark_matches = remove_marks_in_range(&self.mark_matches, start, end);
            }
        }
        cx.notify();
    }

    /// Remove all search marks.
    pub fn clear_marks(&mut self, cx: &mut Context<Self>) {
        if !self.mark_matches.is_empty() {
            self.mark_matches.clear();
            cx.notify();
        }
    }

    /// Number of active search marks.
    pub fn mark_count(&self) -> usize {
        self.mark_matches.len()
    }

    /// Replace the current selection with `text` (used by the replace panel).
    pub fn replace_selection(&mut self, text: &str, cx: &mut Context<Self>) {
        let (start, end) = self.state.selection();
        self.state.replace_chars_virtual_aware(start, end, text);
        self.marked_range = None;
        self.after_programmatic_change(cx);
    }

    /// Invalidate caches after a programmatic text modification.
    pub fn after_programmatic_change(&mut self, cx: &mut Context<Self>) {
        self.completion = None;
        self.call_tip = None;
        self.search_matches.clear();
        self.search_current = None;
        self.mark_matches.clear();
        self.collapsed.clear();
        self.fold_rev += 1;
        self.wrap_cache = None;
        self.wrap_preferred_x = None;
        self.refresh_smart_highlight();
        self.ensure_cursor_visible();
        cx.notify();
    }

    /// Scroll so the caret is visible and repaint (used after programmatic
    /// cursor moves such as find / go-to-line).
    pub fn reveal_cursor(&mut self, cx: &mut Context<Self>) {
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn after_edit(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.after_edit_with_hint(window, cx, true);
    }

    fn after_edit_with_hint(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        clear_call_tip: bool,
    ) {
        self.completion = None;
        if clear_call_tip {
            self.call_tip = None;
        }
        self.refresh_smart_highlight();
        self.ensure_cursor_visible();
        window.notify_text_input_changed(&self.focus_handle);
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    /// Text changed: drop stale search highlights and notify IME/clipboard.
    fn after_content_change(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.search_matches.clear();
        self.search_current = None;
        self.mark_matches.clear();
        // Line-shifting edits invalidate fold start indices. Keeping
        // `fold_rev` unchanged when nothing is collapsed lets a single edit
        // update the visual-row cache incrementally.
        if !self.collapsed.is_empty() {
            self.collapsed.clear();
            self.fold_rev += 1;
        }
        self.wrap_preferred_x = None;
        self.after_edit(window, cx);
    }

    /// Text input changed while editing: preserve the calltip so it can be
    /// updated for the typed character (upstream `AutoCompletion::update`).
    fn after_text_input_change(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.search_matches.clear();
        self.search_current = None;
        self.mark_matches.clear();
        if !self.collapsed.is_empty() {
            self.collapsed.clear();
            self.fold_rev += 1;
        }
        self.wrap_preferred_x = None;
        self.after_edit_with_hint(window, cx, false);
    }

    fn clamp_scroll(&mut self) {
        let line_height = self.line_height();
        self.ensure_wrap();
        let mut total = line_height * self.total_rows().max(1) as f32;
        if self.scroll_beyond_last_line {
            total += line_height * 3.0;
        }
        let max_y = (total - self.viewport_height).max(px(0.0));
        self.scroll_y = self.scroll_y.clamp(px(0.0), max_y);
        if self.word_wrap {
            self.scroll_x = px(0.0);
        } else {
            let max_line_width = self.measured_max_line_width();
            let space_width = self.text_metrics.space_width();
            let (line, col) = self.state.line_col();
            let (caret_x, _) = self.caret_geometry_at(line, col, self.state.head_virtual());
            let mut max_caret_x = caret_x;
            for (index, virtual_space) in self.state.extra_carets_with_virtual() {
                let (line, col) = self.state.line_col_for_char(index);
                let (x, _) = self.caret_geometry_at(line, col, virtual_space);
                max_caret_x = max_caret_x.max(x);
            }
            let extent = horizontal_scroll_extent(max_line_width, &[max_caret_x], space_width);
            let visible_w =
                (self.viewport_width - self.gutter_width() - px(SCROLLBAR_WIDTH)).max(px(0.0));
            let max_x = measured_max_scroll_x(extent, visible_w.as_f32());
            self.scroll_x = self.scroll_x.clamp(px(0.0), px(max_x));
        }
    }

    /// Keep the caret line/column inside the visible viewport.
    fn ensure_cursor_visible(&mut self) {
        let line_height = self.line_height();
        self.ensure_wrap();
        let row = self.cursor_row();
        let row_top = line_height * row as f32;
        let row_bottom = row_top + line_height;
        let vh = self.viewport_height;
        if vh > px(0.0) {
            if row_top < self.scroll_y {
                self.scroll_y = row_top;
            } else if row_bottom > self.scroll_y + vh {
                self.scroll_y = row_bottom - vh;
            }
            if !self.word_wrap {
                let (line, col) = self.state.line_col();
                let (caret_x, caret_advance) =
                    self.caret_geometry_at(line, col, self.state.head_virtual());
                let visible_w =
                    (self.viewport_width - self.gutter_width() - px(SCROLLBAR_WIDTH)).max(px(0.0));
                let scroll_x = follow_caret_scroll_x(
                    caret_x,
                    caret_advance,
                    self.scroll_x.as_f32(),
                    visible_w.as_f32(),
                );
                self.scroll_x = px(scroll_x);
            }
        }
        self.clamp_scroll();
    }

    // ---- action handlers -------------------------------------------------

    fn on_backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            return;
        }
        self.record(MacroStep::Backspace);
        self.state.backspace_multi();
        self.marked_range = None;
        self.after_content_change(window, cx);
        self.refresh_completion(cx);
    }

    fn on_delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            return;
        }
        self.record(MacroStep::Delete);
        self.state.delete_forward_multi();
        self.marked_range = None;
        self.after_content_change(window, cx);
    }

    fn on_enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            return;
        }
        if self.completion_enter_confirm && self.accept_completion(window, cx) {
            return;
        }
        self.record(MacroStep::Enter);
        if self.state.has_extra_carets() {
            self.state.insert_newline_multi();
        } else {
            self.state.insert_newline_auto_indent();
        }
        self.marked_range = None;
        self.after_content_change(window, cx);
    }

    fn on_tab(&mut self, _: &Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            return;
        }
        if self.completion_tab_confirm && self.accept_completion(window, cx) {
            return;
        }
        self.record(MacroStep::Tab);
        if self.state.has_extra_carets() {
            let unit = self.state.indent_unit();
            self.state.insert_str_multi(&unit);
        } else {
            self.state.insert_tab();
        }
        self.marked_range = None;
        self.after_content_change(window, cx);
    }

    fn on_unindent(&mut self, _: &Unindent, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            return;
        }
        self.record(MacroStep::Unindent);
        self.state.unindent_lines();
        self.marked_range = None;
        self.after_content_change(window, cx);
    }

    fn on_duplicate_line(
        &mut self,
        _: &DuplicateLine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.image_viewer.is_open() {
            return;
        }
        self.record(MacroStep::DuplicateLine);
        self.state.duplicate_line();
        self.marked_range = None;
        self.after_content_change(window, cx);
    }

    fn on_delete_line(&mut self, _: &DeleteLine, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            return;
        }
        self.record(MacroStep::DeleteLine);
        self.state.delete_line();
        self.marked_range = None;
        self.after_content_change(window, cx);
    }

    fn on_move_line_up(&mut self, _: &MoveLineUp, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            return;
        }
        self.record(MacroStep::MoveLineUp);
        if self.state.move_lines(true) {
            self.marked_range = None;
            self.after_content_change(window, cx);
        }
    }

    fn on_move_line_down(&mut self, _: &MoveLineDown, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            return;
        }
        self.record(MacroStep::MoveLineDown);
        if self.state.move_lines(false) {
            self.marked_range = None;
            self.after_content_change(window, cx);
        }
    }

    fn on_match_bracket(&mut self, _: &MatchBracket, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            return;
        }
        if self.state.move_to_matching_bracket() {
            self.after_edit(window, cx);
        }
    }

    fn on_right_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((idx, virtual_space)) =
            self.char_position_for_point(event.position, window, self.virtual_space)
        {
            let ((s, sv), (e, ev)) = self.state.selection_positions();
            let has_selection = self.state.has_selection();
            let target = (idx, virtual_space);
            let inside = has_selection && target >= (s, sv) && target <= (e, ev);
            let keep = has_selection && self.right_click_keeps_selection;
            if !inside && !keep {
                self.state.set_cursor_virtual(idx, virtual_space, false);
            }
        }
        self.context_suggestions = if self.spell_check {
            self.spell_suggestions_at_cursor()
        } else {
            Vec::new()
        };
        let origin = self.last_bounds.map(|b| b.origin).unwrap_or_default();
        let pos = event.position - origin;
        self.context_menu = Some((
            pos,
            vec![
                ContextAction::Undo,
                ContextAction::Redo,
                ContextAction::Cut,
                ContextAction::Copy,
                ContextAction::Paste,
                ContextAction::SelectAll,
                ContextAction::DuplicateLine,
                ContextAction::DeleteLine,
                ContextAction::MoveLineUp,
                ContextAction::MoveLineDown,
                ContextAction::ToggleBookmark,
            ],
        ));
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    /// Suggestions for the misspelled word under the caret (if any).
    fn spell_suggestions_at_cursor(&self) -> Vec<ContextSuggestion> {
        let (line, col) = self.state.line_col();
        let Some(text) = self.state.line(line) else {
            return Vec::new();
        };
        let Some((cs, ce, word)) = npp_core::spell::word_at(&text, col) else {
            return Vec::new();
        };
        let dict = npp_core::spell::default_dictionary();
        if word.chars().count() < 2 || dict.is_correct(word) {
            return Vec::new();
        }
        let Some((line_start, _)) = self.state.line_char_range(line) else {
            return Vec::new();
        };
        dict.suggest(word, 6)
            .into_iter()
            .map(|replacement| ContextSuggestion {
                start: line_start + cs,
                end: line_start + ce,
                replacement,
            })
            .collect()
    }

    /// Replace a misspelled word with the chosen suggestion.
    fn apply_spell_suggestion(
        &mut self,
        suggestion: ContextSuggestion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        self.context_suggestions.clear();
        self.state
            .replace_chars(suggestion.start, suggestion.end, &suggestion.replacement);
        self.state.set_cursor(
            suggestion.start + suggestion.replacement.chars().count(),
            false,
        );
        self.after_content_change(window, cx);
        cx.notify();
    }

    fn run_context_action(
        &mut self,
        action: ContextAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        self.context_suggestions.clear();
        match action {
            ContextAction::Undo => self.on_undo(&Undo, window, cx),
            ContextAction::Redo => self.on_redo(&Redo, window, cx),
            ContextAction::Cut => self.on_cut(&Cut, window, cx),
            ContextAction::Copy => self.on_copy(&Copy, window, cx),
            ContextAction::Paste => self.on_paste(&Paste, window, cx),
            ContextAction::SelectAll => self.on_select_all(&SelectAll, window, cx),
            ContextAction::DuplicateLine => self.on_duplicate_line(&DuplicateLine, window, cx),
            ContextAction::DeleteLine => self.on_delete_line(&DeleteLine, window, cx),
            ContextAction::MoveLineUp => self.on_move_line_up(&MoveLineUp, window, cx),
            ContextAction::MoveLineDown => self.on_move_line_down(&MoveLineDown, window, cx),
            ContextAction::ToggleBookmark => self.on_toggle_bookmark(&ToggleBookmark, window, cx),
        }
        cx.notify();
    }

    fn render_context_menu(&mut self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (pos, items) = self.context_menu.clone()?;
        let loc = self.loc.clone();
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        if !self.context_suggestions.is_empty() {
            for (i, suggestion) in self.context_suggestions.iter().enumerate() {
                let suggestion = suggestion.clone();
                let label = suggestion.replacement.clone();
                rows.push(
                    div()
                        .id(("ctx-suggest", i))
                        .w_full()
                        .px(px(10.0))
                        .py(px(3.0))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::hover_bg())))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.apply_spell_suggestion(suggestion.clone(), window, cx);
                        }))
                        .child(label)
                        .into_any_element(),
                );
            }
            rows.push(
                div()
                    .w_full()
                    .h(px(1.0))
                    .my(px(2.0))
                    .bg(rgb(theme::chrome_border()))
                    .into_any_element(),
            );
        }
        rows.extend(items.into_iter().map(|action| {
            div()
                .id(gpui::SharedString::from(format!(
                    "ctx-{}",
                    action.label_key()
                )))
                .w_full()
                .px(px(10.0))
                .py(px(3.0))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::hover_bg())))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.run_context_action(action, window, cx);
                }))
                .child(loc.get(action.label_key()).to_string())
                .into_any_element()
        }));
        Some(
            div()
                .id("ctx-menu-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.context_menu = None;
                    this.context_suggestions.clear();
                    cx.notify();
                }))
                .child(
                    div()
                        .id("ctx-menu")
                        .absolute()
                        .left(pos.x)
                        .top(pos.y)
                        .w(px(200.0))
                        .py(px(4.0))
                        .bg(rgb(theme::panel_bg()))
                        .border_1()
                        .border_color(rgb(theme::chrome_border()))
                        .rounded(px(4.0))
                        .flex()
                        .flex_col()
                        .text_sm()
                        .text_color(rgb(theme::text()))
                        .children(rows),
                )
                .into_any_element(),
        )
    }

    fn on_dismiss_completion(
        &mut self,
        _: &DismissCompletion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.image_viewer.close() {
            cx.notify();
            return;
        }
        if self.context_menu.take().is_some() {
            self.context_suggestions.clear();
            cx.notify();
        } else if self.completion.is_some() {
            self.dismiss_completion(cx);
        } else if self.call_tip.take().is_some() {
            cx.notify();
        } else {
            // Preserve the global "Escape closes the panel" behavior.
            window.dispatch_action(Box::new(crate::app::ClosePanel), cx);
        }
    }

    fn on_toggle_fold(&mut self, _: &ToggleFold, _window: &mut Window, cx: &mut Context<Self>) {
        let (line, _) = self.state.line_col();
        // Prefer the innermost region starting at or above the caret line.
        self.ensure_folds();
        let target = self
            .fold_regions()
            .iter()
            .filter(|(s, e)| *s <= line && line <= *e)
            .map(|(s, _)| *s)
            .max()
            .or(Some(line));
        if let Some(target) = target {
            self.toggle_fold(target, cx);
        }
    }

    fn on_fold_all(&mut self, _: &FoldAll, _window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_folds();
        let starts: Vec<usize> = self.fold_regions().iter().map(|(s, _)| *s).collect();
        self.collapsed = starts.into_iter().collect();
        // Move the caret out of any now-hidden region.
        let (caret_line, _) = self.state.line_col();
        let enclosing = self
            .collapsed
            .iter()
            .copied()
            .filter(|&s| caret_line > s && self.fold_end(s).is_some_and(|e| caret_line <= e))
            .max();
        if let Some(start) = enclosing
            && let Some((_, end)) = self.state.line_char_range(start)
        {
            self.state.set_cursor(end, false);
        }
        self.fold_rev += 1;
        self.wrap_cache = None;
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn on_unfold_all(&mut self, _: &UnfoldAll, _window: &mut Window, cx: &mut Context<Self>) {
        self.collapsed.clear();
        self.fold_rev += 1;
        self.wrap_cache = None;
        cx.notify();
    }

    fn on_add_caret_below(
        &mut self,
        _: &AddCaretBelow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.image_viewer.is_open() {
            return;
        }
        if !self.multi_editing {
            return;
        }
        if self.state.add_caret_virtual(true, self.virtual_space) {
            self.after_edit(window, cx);
        }
    }

    fn on_add_caret_above(
        &mut self,
        _: &AddCaretAbove,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.image_viewer.is_open() {
            return;
        }
        if !self.multi_editing {
            return;
        }
        if self.state.add_caret_virtual(false, self.virtual_space) {
            self.after_edit(window, cx);
        }
    }

    fn on_toggle_bookmark(
        &mut self,
        _: &ToggleBookmark,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (line, _) = self.state.line_col();
        self.state.toggle_bookmark(line);
        cx.notify();
    }

    fn on_next_bookmark(&mut self, _: &NextBookmark, window: &mut Window, cx: &mut Context<Self>) {
        let (line, _) = self.state.line_col();
        if let Some(target) = self.state.next_bookmark(line) {
            self.goto_line(target, window, cx);
        }
    }

    fn on_prev_bookmark(&mut self, _: &PrevBookmark, window: &mut Window, cx: &mut Context<Self>) {
        let (line, _) = self.state.line_col();
        if let Some(target) = self.state.prev_bookmark(line) {
            self.goto_line(target, window, cx);
        }
    }

    fn on_next_change(&mut self, _: &NextChange, window: &mut Window, cx: &mut Context<Self>) {
        let (line, _) = self.state.line_col();
        if let Some(target) = self.state.next_changed_line(line) {
            self.goto_line(target, window, cx);
        }
    }

    fn on_prev_change(&mut self, _: &PrevChange, window: &mut Window, cx: &mut Context<Self>) {
        let (line, _) = self.state.line_col();
        if let Some(target) = self.state.prev_changed_line(line) {
            self.goto_line(target, window, cx);
        }
    }

    fn on_clear_change_history(
        &mut self,
        _: &ClearChangeHistory,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.clear_changed_lines();
        cx.notify();
    }

    fn on_clear_bookmarks(
        &mut self,
        _: &ClearBookmarks,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.clear_bookmarks();
        cx.notify();
    }

    fn on_zoom_in(&mut self, _: &ZoomIn, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            let viewport = self.image_viewer_viewport(window);
            if self.image_viewer.apply_scroll_zoom(1.0, None, viewport) {
                cx.notify();
            }
            return;
        }
        self.zoom_in(cx);
    }

    fn on_zoom_out(&mut self, _: &ZoomOut, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            let viewport = self.image_viewer_viewport(window);
            if self.image_viewer.apply_scroll_zoom(-1.0, None, viewport) {
                cx.notify();
            }
            return;
        }
        self.zoom_out(cx);
    }

    fn on_zoom_reset(&mut self, _: &ZoomReset, _window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            if self.image_viewer.reset_view() {
                cx.notify();
            }
            return;
        }
        self.zoom_reset(cx);
    }

    fn on_toggle_preview(
        &mut self,
        _: &TogglePreview,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on = !self.show_markdown_preview;
        self.set_markdown_preview(on, cx);
    }

    fn on_function_call_tip(
        &mut self,
        _: &FunctionCallTip,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_parameter_hint_manual(cx);
    }

    /// Whether the visible hint belongs to the current language and offers
    /// more than one overload to cycle through.
    fn parameter_hint_can_cycle(&self) -> bool {
        self.call_tip.as_ref().is_some_and(|tip| {
            tip.language == self.state.language()
                && tip.udl_rev == self.udl_rev
                && tip.overloads.len() > 1
        })
    }

    fn on_function_call_tip_prev(
        &mut self,
        _: &FunctionCallTipPrev,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.parameter_hint_can_cycle() {
            self.shift_parameter_hint(-1, cx);
        } else {
            if self.call_tip.take().is_some() {
                cx.notify();
            }
            self.on_prev_change(&PrevChange, window, cx);
        }
    }

    fn on_function_call_tip_next(
        &mut self,
        _: &FunctionCallTipNext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.parameter_hint_can_cycle() {
            self.shift_parameter_hint(1, cx);
        } else {
            if self.call_tip.take().is_some() {
                cx.notify();
            }
            self.on_next_change(&NextChange, window, cx);
        }
    }

    /// Move the caret to the start of `line` and reveal it.
    fn goto_line(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((start, _)) = self.state.line_char_range(line) {
            self.state.set_cursor(start, false);
            self.wrap_preferred_x = None;
            self.after_edit(window, cx);
        }
    }

    fn move_to(
        &mut self,
        motion: Motion,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.image_viewer.is_open() {
            return;
        }
        self.record(MacroStep::Motion(motion, extend));
        let vertical = matches!(
            motion,
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown
        );
        if vertical && self.move_wrap_vertical(motion, extend, self.virtual_space) {
            self.after_edit(window, cx);
            return;
        }
        self.wrap_preferred_x = None;
        self.state
            .move_cursor_virtual(motion, extend, PAGE_LINES, self.virtual_space);
        self.after_edit(window, cx);
    }

    fn on_left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::Left, false, window, cx);
    }
    fn on_right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Motion::Right, false, window, cx);
    }
    fn on_up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        if self.completion.is_some() {
            self.completion_select(-1, cx);
            return;
        }
        self.move_to(Motion::Up, false, window, cx);
    }
    fn on_down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        if self.completion.is_some() {
            self.completion_select(1, cx);
            return;
        }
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
        if self.image_viewer.is_open() {
            return;
        }
        self.record(MacroStep::SelectAll);
        self.state.select_all();
        self.after_edit(window, cx);
    }

    fn on_undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            return;
        }
        self.record(MacroStep::Undo);
        self.state.undo();
        self.marked_range = None;
        self.after_content_change(window, cx);
    }

    fn on_redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            return;
        }
        self.record(MacroStep::Redo);
        self.state.redo();
        self.marked_range = None;
        self.after_content_change(window, cx);
    }

    fn copy_to_clipboard(&mut self, text: String, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        let mut history = crate::app::CLIP_HISTORY
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        history.push_back(text);
        while history.len() > 30 {
            history.pop_front();
        }
    }

    fn current_line_text(&self) -> Option<String> {
        let (line, _) = self.state.line_col();
        let (start, end) = self.state.line_full_char_range(line)?;
        let text = self.state.text_in_char_range(start, end);
        (!text.is_empty()).then_some(text)
    }

    fn on_copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.state.selected_text();
        let text = if !selected.is_empty() {
            selected
        } else if self.line_cut_copy_without_selection {
            self.current_line_text().unwrap_or_default()
        } else {
            String::new()
        };
        if !text.is_empty() {
            self.copy_to_clipboard(text, cx);
            self.record(MacroStep::Copy);
        }
    }

    fn on_cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            return;
        }
        let selected = self.state.selected_text();
        if !selected.is_empty() {
            self.copy_to_clipboard(selected, cx);
            self.record(MacroStep::Cut);
            self.state.backspace();
            self.after_content_change(window, cx);
        } else if self.line_cut_copy_without_selection
            && let Some(text) = self.current_line_text()
        {
            self.copy_to_clipboard(text, cx);
            self.record(MacroStep::Cut);
            self.state.delete_line();
            self.after_content_change(window, cx);
        }
    }

    fn on_paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            return;
        }
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.record(MacroStep::Paste(text.clone()));
            self.state.insert_str_multi(&text);
            self.marked_range = None;
            self.after_content_change(window, cx);
        }
    }

    // ---- scrolling -------------------------------------------------------

    fn on_scroll(&mut self, event: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.image_viewer.is_open() {
            return;
        }
        if event.modifiers.control {
            let step = match event.delta {
                ScrollDelta::Lines(p) => p.y,
                ScrollDelta::Pixels(p) => p.y.as_f32(),
            };
            if step > 0.0 {
                self.zoom_in(cx);
            } else if step < 0.0 {
                self.zoom_out(cx);
            }
            return;
        }
        let (mut dx, mut dy) = match event.delta {
            ScrollDelta::Lines(p) => {
                let lh = self.line_height().as_f32();
                (p.x * lh, p.y * lh)
            }
            ScrollDelta::Pixels(p) => (p.x.as_f32(), p.y.as_f32()),
        };
        if event.modifiers.shift && dx == 0.0 {
            dx = dy;
            dy = 0.0;
        }
        self.scroll_x = (self.scroll_x + px(-dx)).max(px(0.0));
        self.scroll_y = (self.scroll_y + px(-dy)).max(px(0.0));
        self.clamp_scroll();
        cx.notify();
    }

    // ---- mouse -----------------------------------------------------------

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        self.wrap_preferred_x = None;
        if self.context_menu.take().is_some() {
            self.context_suggestions.clear();
            cx.notify();
            return;
        }
        // Vertical scrollbar: drag the thumb or jump on the track.
        if let Some(origin) = self.last_bounds.map(|b| b.origin) {
            let pos = event.position - origin;
            if self.on_scrollbar(pos)
                && let Some((thumb_top, thumb_h, max_scroll)) = self.vscroll_geometry()
            {
                let vh = self.viewport_height.as_f32();
                let y = pos.y.as_f32();
                let offset = if y >= thumb_top && y <= thumb_top + thumb_h {
                    y - thumb_top
                } else {
                    // Jump so the pointer is at the thumb centre.
                    let new_top = (y - thumb_h / 2.0).clamp(0.0, vh - thumb_h);
                    self.scroll_y = px((new_top / (vh - thumb_h).max(1.0)) * max_scroll);
                    self.clamp_scroll();
                    thumb_h / 2.0
                };
                self.scrollbar_drag = Some(offset);
                cx.notify();
                return;
            }
        }
        // Clicking the fold marker in the gutter toggles the fold.
        if let Some(bounds) = self.last_bounds
            && self.show_line_numbers
        {
            let rel_x = event.position.x - bounds.left();
            let bookmark_w = self.bookmark_margin_width();
            let strips_w = bookmark_w + px(FOLD_MARKER_WIDTH);
            if rel_x >= px(0.0) && rel_x < strips_w {
                let rel_y = event.position.y - bounds.top() + self.scroll_y;
                let row = (rel_y / self.line_height()).floor().max(0.0) as usize;
                if let Some(line) = self.line_at_row(row) {
                    if rel_x < bookmark_w {
                        self.state.toggle_bookmark(line);
                        cx.notify();
                        return;
                    }
                    if self.folder_style != npp_core::config::FolderStyle::None
                        && self.is_fold_start(line)
                    {
                        self.toggle_fold(line, cx);
                        return;
                    }
                }
            }
        }
        let allow_virtual = self.virtual_space || event.modifiers.alt;
        let Some((idx, virtual_space)) =
            self.char_position_for_point(event.position, window, allow_virtual)
        else {
            return;
        };
        if event.modifiers.control && !event.modifiers.alt {
            let (line, col) = self.state.line_col_for_char(idx);
            let line_text = self
                .state
                .line_char_range(line)
                .map(|(start, end)| self.state.text_in_char_range(start, end))
                .unwrap_or_default();
            if self.clickable_link_enabled && event.click_count == 1 {
                let byte_col = line_text
                    .char_indices()
                    .nth(col)
                    .map(|(offset, _)| offset)
                    .unwrap_or(line_text.len());
                if let Some((start, end)) = find_url_spans(&line_text, &self.uri_schemes)
                    .into_iter()
                    .find(|(start, end)| byte_col >= *start && byte_col < *end)
                {
                    let url = &line_text[start..end];
                    let _ =
                        crate::app::shell_open::open_with_default_app(std::path::Path::new(url));
                    return;
                }
            }
            if event.click_count >= 2 {
                let line_start = self
                    .state
                    .line_char_range(line)
                    .map(|(start, _)| start)
                    .unwrap_or(0);
                if !self.delimiter_on_entire_document {
                    let line_chars: Vec<char> = line_text.chars().collect();
                    let pos_in_line = col.min(line_chars.len().saturating_sub(1));
                    if let Some((left, right)) = find_enclosing_delimiter(
                        &line_chars,
                        pos_in_line,
                        self.delimiter_left,
                        self.delimiter_right,
                    ) {
                        self.state
                            .set_selection(line_start + left, line_start + right + 1);
                        self.after_edit(window, cx);
                        return;
                    }
                } else {
                    let all: Vec<char> = self.state.text().chars().collect();
                    let pos = idx.min(all.len().saturating_sub(1));
                    if let Some((left, right)) = find_enclosing_delimiter(
                        &all,
                        pos,
                        self.delimiter_left,
                        self.delimiter_right,
                    ) {
                        self.state.set_selection(left, right + 1);
                        self.after_edit(window, cx);
                        return;
                    }
                }
            }
        }
        if event.modifiers.control && !event.modifiers.alt && self.multi_editing {
            // Ctrl+click adds a secondary caret (including virtual columns).
            if self.state.add_caret_at_virtual(idx, virtual_space) {
                self.after_edit(window, cx);
            }
            return;
        }
        let ((sel_start, sel_start_v), (sel_end, sel_end_v)) = self.state.selection_positions();
        let target = (idx, virtual_space);
        let inside = self.state.has_selection()
            && target >= (sel_start, sel_start_v)
            && target <= (sel_end, sel_end_v);
        if event.modifiers.alt {
            // Alt+drag starts a rectangular (column-mode) selection.
            self.state
                .set_rect_selection_virtual(idx, virtual_space, idx, virtual_space);
            self.drag_start = None;
            self.dragging_text = false;
            self.is_selecting = true;
            self.rect_selecting = true;
            self.after_edit(window, cx);
            return;
        }
        self.rect_selecting = false;
        if inside && !event.modifiers.shift && !self.disable_selected_text_drag_drop {
            // Pressing inside the selection may start a drag-move.
            self.drag_start = Some(event.position);
            self.dragging_text = false;
            self.is_selecting = false;
            return;
        }
        self.drag_start = None;
        self.dragging_text = false;
        self.state
            .set_cursor_virtual(idx, virtual_space, event.modifiers.shift);
        self.is_selecting = true;
        self.after_edit(window, cx);
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(offset) = self.scrollbar_drag {
            if let Some(origin) = self.last_bounds.map(|b| b.origin)
                && let Some((_, thumb_h, max_scroll)) = self.vscroll_geometry()
            {
                let vh = self.viewport_height.as_f32();
                let y = (event.position.y - origin.y).as_f32();
                let thumb_top = (y - offset).clamp(0.0, (vh - thumb_h).max(0.0));
                self.scroll_y = px((thumb_top / (vh - thumb_h).max(1.0)) * max_scroll);
                self.clamp_scroll();
                cx.notify();
            }
            return;
        }
        if let Some(start) = self.drag_start {
            if !self.dragging_text {
                let dx = (event.position.x - start.x).as_f32().abs();
                let dy = (event.position.y - start.y).as_f32().abs();
                if dx + dy > 4.0 {
                    self.dragging_text = true;
                }
            }
            return;
        }
        if !self.is_selecting {
            return;
        }
        if let Some((idx, virtual_space)) = self.char_position_for_point(
            event.position,
            window,
            self.virtual_space || self.rect_selecting,
        ) {
            let anchor = self.state.anchor();
            let anchor_virtual = self.state.anchor_virtual();
            if self.rect_selecting {
                self.state
                    .set_rect_selection_virtual(anchor, anchor_virtual, idx, virtual_space);
            } else {
                self.state
                    .set_selection_virtual(anchor, anchor_virtual, idx, virtual_space);
            }
            self.after_edit(window, cx);
        }
    }

    fn on_mouse_up_out(
        &mut self,
        _event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting
            || self.rect_selecting
            || self.scrollbar_drag.is_some()
            || self.drag_start.is_some()
            || self.dragging_text
        {
            self.is_selecting = false;
            self.rect_selecting = false;
            self.scrollbar_drag = None;
            self.drag_start = None;
            self.dragging_text = false;
            let _ = window;
            cx.notify();
        }
    }

    fn on_mouse_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.dragging_text {
            if let Some(idx) = self.char_index_for_point(event.position, window) {
                self.state.move_selection_to(idx);
                self.marked_range = None;
            }
            self.drag_start = None;
            self.dragging_text = false;
            self.after_content_change(window, cx);
            return;
        }
        if self.drag_start.take().is_some() {
            // A click inside the selection without movement collapses it.
            if let Some(idx) = self.char_index_for_point(event.position, window) {
                self.state.set_cursor(idx, false);
                self.after_edit(window, cx);
            }
            return;
        }
        self.is_selecting = false;
        self.rect_selecting = false;
        self.scrollbar_drag = None;
    }

    fn char_index_for_point(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
    ) -> Option<usize> {
        self.char_position_for_point(position, window, self.virtual_space)
            .map(|(index, _)| index)
    }

    /// Map a point to `(character index, virtual spaces beyond the line end)`.
    fn char_position_for_point(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        allow_virtual: bool,
    ) -> Option<(usize, usize)> {
        let bounds = self.last_bounds?;
        let line_height = self.line_height();
        let rel_y = position.y - bounds.top() + self.scroll_y;
        let total_rows = self.total_rows().max(1);
        let row = if rel_y <= px(0.0) {
            0
        } else {
            ((rel_y / line_height).floor() as usize).min(total_rows - 1)
        };
        let (line, row_start, row_end) = self
            .wrap_cache
            .as_ref()
            .and_then(|c| c.rows.get(row).copied())
            .unwrap_or((0, 0, usize::MAX));
        let (line_start, line_end) = self.state.line_char_range(line)?;
        let line_text = self.state.line(line).unwrap_or_default();
        let line_char_len = line_text.chars().count();
        let start = row_start.min(line_char_len);
        let end = if row_end == usize::MAX {
            line_char_len
        } else {
            row_end.min(line_char_len)
        };
        let row_text: String = line_text
            .chars()
            .skip(start)
            .take(end.saturating_sub(start))
            .collect();
        let rel_x = position.x - bounds.left() - self.gutter_width() + self.scroll_x;
        let font = editor_font(&self.font_family);
        let font_size = px(self.font_size * self.zoom);
        let color: gpui::Hsla = rgb(theme::editor_fg()).into();
        let tab_width = self.state.tab_width();
        let marked = self.marked_range.clone();
        let shaped = if row_text.is_empty() {
            None
        } else {
            let language = self.state.language();
            let udl_rev = self.udl_rev;
            let styling_allowed = self.large_file_policy.styling_allowed;
            let tokens = lex_tokens_for_line(
                &self.state,
                &mut self.lex_cache,
                language,
                udl_rev,
                self.udl.as_ref(),
                styling_allowed,
                line,
            );
            let row_tokens: Vec<Token> = tokens
                .iter()
                .filter_map(|t| {
                    let ts = t.start.max(start);
                    let te = t.end.min(end);
                    (te > ts).then_some(Token {
                        start: ts - start,
                        end: te - start,
                        kind: t.kind,
                        embedded: t.embedded,
                    })
                })
                .collect();
            let tables = LineStyleTables::new(language, self.udl.as_ref(), &self.style_overrides);
            let styles = tables.syntax_styles(&self.style_overrides);
            let (runs, spans) = build_line_runs_and_spans(
                &row_text,
                &row_tokens,
                &styles,
                marked.as_ref(),
                line_start + start,
                &font,
                color,
            );
            Some(shape_row_segments(
                &row_text,
                &runs,
                &spans,
                window,
                font.clone(),
                color,
                font_size,
                &self.text_metrics,
                tab_width,
            ))
        };
        let text_end_x = shaped
            .as_ref()
            .map(|s| s.x_for_index(row_text.len()))
            .unwrap_or(px(0.0));
        let at_line_end = end >= line_char_len;
        if allow_virtual && at_line_end && rel_x > text_end_x {
            let space_w = {
                let measured = shape_line(" ", &[], window, font, color, font_size).width();
                if measured > px(0.0) {
                    measured
                } else {
                    self.last_char_width.max(px(1.0))
                }
            };
            let virtual_space =
                virtual_columns_from_extra_width((rel_x - text_end_x).as_f32(), space_w.as_f32());
            return Some((line_start + line_char_len, virtual_space));
        }
        let char_col = if row_text.is_empty() || rel_x <= px(0.0) {
            0
        } else {
            let shaped = shaped.as_ref().expect("shaped non-empty row");
            let byte_idx = shaped.closest_index_for_x(rel_x);
            row_text
                .get(..byte_idx.min(row_text.len()))
                .map(|s| s.chars().count())
                .unwrap_or(0)
        };
        let _ = line_end;
        Some((line_start + (start + char_col).min(line_char_len), 0))
    }
}

/// Convert a horizontal offset beyond the end of a line into virtual columns.
fn virtual_columns_from_extra_width(extra_px: f32, space_width_px: f32) -> usize {
    if extra_px <= 0.0 || space_width_px <= 0.0 {
        return 0;
    }
    ((extra_px / space_width_px).round() as usize).min(10_000)
}

/// Glyph used for a folding-margin marker in `style`.
fn fold_marker_glyph(
    style: npp_core::config::FolderStyle,
    collapsed: bool,
) -> Option<&'static str> {
    use npp_core::config::FolderStyle;
    match style {
        FolderStyle::None => None,
        FolderStyle::Simple => Some(if collapsed { "+" } else { "-" }),
        FolderStyle::Arrow => Some(if collapsed { "▸" } else { "▾" }),
        FolderStyle::Circle => Some(if collapsed { "⊕" } else { "⊖" }),
        FolderStyle::Box => Some(if collapsed { "⊞" } else { "⊟" }),
    }
}

fn shape_line(
    text: &str,
    runs: &[TextRun],
    window: &mut Window,
    font: Font,
    color: Hsla,
    font_size: Pixels,
) -> ShapedLine {
    let fallback;
    let runs = if runs.is_empty() && !text.is_empty() {
        fallback = [TextRun {
            len: text.len(),
            font,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        }];
        &fallback[..]
    } else {
        runs
    };
    window
        .text_system()
        .shape_line(SharedString::from(text.to_owned()), font_size, runs, None)
}

/// One horizontal segment of a visual row.
///
/// Tabs are kept as advance-only segments so they use the document's tab
/// width instead of GPUI's fixed four-space tab shaping. Non-tab text is
/// shaped in contiguous runs with the original syntax/IME `TextRun`s.
struct RowSegment {
    start_byte: usize,
    end_byte: usize,
    x: f32,
    width: f32,
    shaped: Option<ShapedLine>,
    /// Background colour covering a tab (there is no glyph to paint it).
    tab_background: Option<Hsla>,
}

/// A visual row split at tab boundaries and measured with the active tab width.
struct ShapedRow {
    segments: Vec<RowSegment>,
    width: f32,
}

impl ShapedRow {
    /// X offset of a byte boundary within the row.
    fn x_for_index(&self, byte_index: usize) -> Pixels {
        for segment in &self.segments {
            if byte_index < segment.end_byte {
                if byte_index <= segment.start_byte {
                    return px(segment.x);
                }
                if let Some(shaped) = &segment.shaped {
                    let local = byte_index - segment.start_byte;
                    return px(segment.x) + shaped.x_for_index(local);
                }
                return px(segment.x);
            }
        }
        px(self.width)
    }

    /// Byte boundary nearest to `x` within the row.
    fn closest_index_for_x(&self, x: Pixels) -> usize {
        let target = x.as_f32();
        for segment in &self.segments {
            if target < segment.x {
                return segment.start_byte;
            }
            if target < segment.x + segment.width {
                if let Some(shaped) = &segment.shaped {
                    let local = shaped.closest_index_for_x(px((target - segment.x).max(0.0)));
                    return segment.start_byte + local.min(segment.end_byte - segment.start_byte);
                }
                let half = segment.x + segment.width * 0.5;
                return if target < half {
                    segment.start_byte
                } else {
                    segment.end_byte
                };
            }
        }
        self.segments.last().map(|s| s.end_byte).unwrap_or(0)
    }

    fn paint_background(
        &self,
        origin: Point<Pixels>,
        line_height: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        for segment in &self.segments {
            let segment_origin = point(origin.x + px(segment.x), origin.y);
            if let Some(shaped) = &segment.shaped {
                let _ = shaped.paint_background(
                    segment_origin,
                    line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            } else if let Some(color) = segment.tab_background {
                window.paint_quad(fill(
                    Bounds::new(segment_origin, size(px(segment.width), line_height)),
                    color,
                ));
            }
        }
    }

    fn paint(&self, origin: Point<Pixels>, line_height: Pixels, window: &mut Window, cx: &mut App) {
        for segment in &self.segments {
            if let Some(shaped) = &segment.shaped {
                let _ = shaped.paint(
                    point(origin.x + px(segment.x), origin.y),
                    line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        }
    }
}

/// Slice runs to the byte range `start..end`, preserving their styling.
fn slice_text_runs(runs: &[TextRun], start: usize, end: usize) -> Vec<TextRun> {
    let mut result = Vec::new();
    let mut pos = 0usize;
    for run in runs {
        let run_end = pos + run.len;
        if run_end > start && pos < end {
            let overlap_start = pos.max(start);
            let overlap_end = run_end.min(end);
            if overlap_end > overlap_start {
                let mut run = run.clone();
                run.len = overlap_end - overlap_start;
                result.push(run);
            }
        }
        pos = run_end;
        if pos >= end {
            break;
        }
    }
    result
}

/// Background colour of the run covering `byte_index`, if any.
fn run_background_at(runs: &[TextRun], byte_index: usize) -> Option<Hsla> {
    let mut pos = 0usize;
    for run in runs {
        let end = pos + run.len;
        if byte_index >= pos && byte_index < end {
            return run.background_color;
        }
        pos = end;
    }
    None
}

/// Tab advance at `x` for the character at `char_pos`, using the glyph style
/// resolved from the same measured spans as the paint runs and the shared
/// styled tab-stop calculation.
fn row_tab_advance_px(
    x: f32,
    char_pos: usize,
    spans: &[StyleSpan],
    metrics: &TextMetrics,
    tab_width: usize,
) -> f32 {
    metrics.styled_tab_advance_px(x, glyph_style_at(spans, char_pos), tab_width)
}

/// Shape one visible row, expanding tabs to the document tab width with the
/// space advance of each tab's glyph style.
#[allow(clippy::too_many_arguments)]
fn shape_row_segments(
    text: &str,
    runs: &[TextRun],
    spans: &[StyleSpan],
    window: &mut Window,
    font: Font,
    color: Hsla,
    font_size: Pixels,
    metrics: &TextMetrics,
    tab_width: usize,
) -> ShapedRow {
    let mut segments = Vec::new();
    let mut x = 0.0f32;
    let mut segment_start = 0usize;
    let mut char_pos = 0usize;
    for (byte, ch) in text.char_indices() {
        if ch != '\t' {
            char_pos += 1;
            continue;
        }
        if segment_start < byte {
            let segment_text = &text[segment_start..byte];
            let segment_runs = slice_text_runs(runs, segment_start, byte);
            let shaped = shape_line(
                segment_text,
                &segment_runs,
                window,
                font.clone(),
                color,
                font_size,
            );
            let measured = shaped.width().as_f32();
            let width = if measured.is_finite() {
                measured.max(0.0)
            } else {
                0.0
            };
            segments.push(RowSegment {
                start_byte: segment_start,
                end_byte: byte,
                x,
                width,
                shaped: Some(shaped),
                tab_background: None,
            });
            x += width;
        }
        let advance = row_tab_advance_px(x, char_pos, spans, metrics, tab_width);
        segments.push(RowSegment {
            start_byte: byte,
            end_byte: byte + 1,
            x,
            width: advance,
            shaped: None,
            tab_background: run_background_at(runs, byte),
        });
        x += advance;
        segment_start = byte + 1;
        char_pos += 1;
    }
    if segment_start < text.len() {
        let segment_text = &text[segment_start..];
        let segment_runs = slice_text_runs(runs, segment_start, text.len());
        let shaped = shape_line(segment_text, &segment_runs, window, font, color, font_size);
        let measured = shaped.width().as_f32();
        let width = if measured.is_finite() {
            measured.max(0.0)
        } else {
            0.0
        };
        segments.push(RowSegment {
            start_byte: segment_start,
            end_byte: text.len(),
            x,
            width,
            shaped: Some(shaped),
            tab_background: None,
        });
        x += width;
    }
    ShapedRow { segments, width: x }
}

/// Editor font family/fallbacks for the given configured family name.
/// Shared by rendering and hit-testing so shaping matches.
fn editor_font(family: &str) -> Font {
    Font {
        family: crate::fonts::resolve_family(family),
        features: gpui::FontFeatures::default(),
        weight: gpui::FontWeight::default(),
        style: gpui::FontStyle::default(),
        fallbacks: Some(fallback_fonts()),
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
        if self.image_viewer.is_open() {
            return;
        }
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
        if self.image_viewer.is_open() {
            return;
        }
        self.marked_range = None;
        self.after_text_input_change(window, cx);
        if self.call_tip.is_some() {
            self.recompute_parameter_hint(cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.image_viewer.is_open() {
            return;
        }
        // GPUI may pass `None` on commit; prefer the active IME marked range
        // over the selection so composing text is replaced rather than kept.
        let explicit_range = range_utf16.is_some() || self.marked_range.is_some();
        let (start, end) = if let Some(r) = &range_utf16 {
            (
                self.state.utf16_to_char(r.start),
                self.state.utf16_to_char(r.end),
            )
        } else if let Some(marked) = self.marked_range.clone() {
            (marked.start, marked.end)
        } else {
            self.state.selection()
        };
        // Auto-close brackets / skip over a closer for single-character input.
        let single = {
            let mut it = new_text.chars();
            match (it.next(), it.next()) {
                (Some(c), None) => Some(c),
                _ => None,
            }
        };
        if let Some(ch) = single
            && start == end
            && !self.state.has_extra_carets()
            && self.auto_close
            && self.auto_close_pair_enabled(ch)
        {
            if self.state.skip_closer(ch) {
                self.record(MacroStep::Motion(Motion::Right, false));
                self.marked_range = None;
                self.after_text_input_change(window, cx);
                if !self.on_parameter_hint_input(ch, cx) {
                    self.call_tip = None;
                }
                return;
            }
            let close = match ch {
                '(' => Some(')'),
                '[' => Some(']'),
                '{' => Some('}'),
                _ => None,
            };
            if let Some(close) = close
                && self.state.insert_auto_close(ch)
            {
                self.record(MacroStep::Insert(ch.to_string()));
                self.record(MacroStep::Insert(close.to_string()));
                self.record(MacroStep::Motion(Motion::Left, false));
                self.marked_range = None;
                self.after_text_input_change(window, cx);
                self.on_parameter_hint_input(ch, cx);
                return;
            }
        }
        self.record(MacroStep::Insert(new_text.to_string()));
        if explicit_range {
            self.state.replace_chars_virtual_aware(start, end, new_text);
        } else {
            // Dedent a whitespace-only line before typing a closing brace.
            if let Some(ch) = single
                && matches!(ch, '}' | ']' | ')')
                && !self.state.has_extra_carets()
            {
                self.state.dedent_for_closing();
            }
            self.state.insert_str_multi(new_text);
        }
        self.marked_range = None;
        if let Some(ch) = new_text.chars().last() {
            self.after_text_input_change(window, cx);
            let hint_shown = self.on_parameter_hint_input(ch, cx);
            if !hint_shown && single.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                self.refresh_completion(cx);
            } else if hint_shown {
                self.completion = None;
                cx.notify();
            }
        } else {
            self.after_content_change(window, cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.image_viewer.is_open() {
            return;
        }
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
        let new_head = self.state.replace_chars_virtual_aware(start, end, new_text);
        let inserted_chars = new_text.chars().count();
        let marked_start = new_head.saturating_sub(inserted_chars);
        if inserted_chars > 0 {
            self.marked_range = Some(marked_start..new_head);
        } else {
            self.marked_range = None;
        }
        if let Some(sel) = new_selected_range_utf16 {
            let s = marked_start + utf16_offset_to_char(new_text, sel.start);
            let e = marked_start + utf16_offset_to_char(new_text, sel.end);
            self.state.set_selection(s, e);
        }
        self.after_text_input_change(window, cx);
        if let Some(ch) = new_text.chars().last() {
            self.on_parameter_hint_input(ch, cx);
        } else if self.call_tip.take().is_some() {
            cx.notify();
        }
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
        let (row, _, start_x) = self.caret_row_geometry(line, col, 0);
        let width = if end > start {
            let (end_line, end_col) = self.state.line_col_for_char(end);
            let (end_row, _, end_x) = self.caret_row_geometry(end_line, end_col, 0);
            if end_row == row {
                (end_x - start_x).max(0.0)
            } else {
                // Extend to the end of the visual row containing the range start.
                let line_len = self
                    .state
                    .line(line)
                    .map(|text| text.chars().count())
                    .unwrap_or(0);
                let row_end_col = self
                    .wrap_cache
                    .as_ref()
                    .and_then(|cache| cache.rows.get(row).copied())
                    .map(|(_, _, row_end)| {
                        if row_end == usize::MAX {
                            line_len
                        } else {
                            row_end.min(line_len)
                        }
                    })
                    .unwrap_or(line_len);
                let (_, _, row_end_x) = self.caret_row_geometry(line, row_end_col, 0);
                (row_end_x - start_x).max(0.0)
            }
        } else {
            0.0
        };
        let x = last_bounds.left() + self.gutter_width() - self.scroll_x + px(start_x);
        let y = last_bounds.top() + self.line_height() * row as f32 - self.scroll_y;
        Some(Bounds::new(
            point(x, y),
            size(px(width), self.line_height()),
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.image_viewer_blur_subscription.is_none() {
            let focus_handle = self.focus_handle.clone();
            self.image_viewer_blur_subscription =
                Some(cx.on_blur(&focus_handle, window, |this, _window, cx| {
                    if this.image_viewer.close() {
                        cx.notify();
                    }
                }));
        }
        let completion_anchor = if self.completion.is_some() {
            self.completion_anchor()
        } else {
            point(px(0.0), px(0.0))
        };
        let completion_popup = if let Some(c) = &self.completion {
            let anchor = completion_anchor;
            let items = c.items.clone();
            let selected = c.selected;
            Some(render_completion_popup(
                items,
                selected,
                anchor,
                self.viewport_width.as_f32(),
                self.viewport_height.as_f32(),
                cx,
            ))
        } else {
            None
        };
        let viewport_w = self.viewport_width.as_f32();
        let viewport_h = self.viewport_height.as_f32();
        let call_tip_popup = if let Some(tip) = self
            .call_tip
            .as_ref()
            .filter(|tip| tip.language == self.state.language() && tip.udl_rev == self.udl_rev)
        {
            if let Some(overload) = tip
                .overloads
                .get(tip.overload_index)
                .or_else(|| tip.overloads.first())
            {
                let text = npp_core::format_call_tip(
                    &tip.function_name,
                    overload,
                    &tip.env,
                    tip.param_index,
                );
                let overload_label = if tip.overloads.len() > 1 {
                    let mut label = self.loc.get("calltip.overload").to_string();
                    label = label.replacen("{}", &(tip.overload_index + 1).to_string(), 1);
                    label = label.replacen("{}", &tip.overloads.len().to_string(), 1);
                    Some(label)
                } else {
                    None
                };
                Some(render_call_tip_popup(
                    text,
                    overload_label,
                    self.completion_anchor(),
                    viewport_w,
                    viewport_h,
                    editor_font(&self.font_family),
                    px((self.font_size * self.zoom).max(11.0)),
                    cx,
                ))
            } else {
                None
            }
        } else {
            None
        };
        let view_for_area = cx.entity();
        div()
            .key_context("Editor")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(theme::editor_bg()))
            .on_action(cx.listener(Self::on_backspace))
            .on_action(cx.listener(Self::on_delete))
            .on_action(cx.listener(Self::on_enter))
            .on_action(cx.listener(Self::on_tab))
            .on_action(cx.listener(Self::on_unindent))
            .on_action(cx.listener(Self::on_duplicate_line))
            .on_action(cx.listener(Self::on_delete_line))
            .on_action(cx.listener(Self::on_move_line_up))
            .on_action(cx.listener(Self::on_move_line_down))
            .on_action(cx.listener(Self::on_match_bracket))
            .on_action(cx.listener(Self::on_dismiss_completion))
            .on_action(cx.listener(Self::on_function_call_tip))
            .on_action(cx.listener(Self::on_function_call_tip_prev))
            .on_action(cx.listener(Self::on_function_call_tip_next))
            .on_action(cx.listener(Self::on_toggle_fold))
            .on_action(cx.listener(Self::on_fold_all))
            .on_action(cx.listener(Self::on_unfold_all))
            .on_action(cx.listener(Self::on_add_caret_below))
            .on_action(cx.listener(Self::on_add_caret_above))
            .on_action(cx.listener(Self::on_toggle_bookmark))
            .on_action(cx.listener(Self::on_next_bookmark))
            .on_action(cx.listener(Self::on_prev_bookmark))
            .on_action(cx.listener(Self::on_clear_bookmarks))
            .on_action(cx.listener(Self::on_next_change))
            .on_action(cx.listener(Self::on_prev_change))
            .on_action(cx.listener(Self::on_clear_change_history))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_zoom_reset))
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
            .on_action(cx.listener(Self::on_toggle_preview))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_right_click))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up_out))
            .child(if self.show_markdown_preview {
                div()
                    .flex()
                    .flex_row()
                    .size_full()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(EditorElement { view: cx.entity() }),
                    )
                    .child(div().w(px(1.0)).bg(rgb(theme::chrome_border())))
                    .child({
                        let preview = self.render_preview(window.text_system().as_ref(), cx);
                        preview
                            .id("markdown-preview-pane")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .track_scroll(self.markdown_scroll.handle())
                            .bg(rgb(theme::editor_bg()))
                    })
            } else {
                div().size_full().child(EditorElement { view: cx.entity() })
            })
            .children(completion_popup)
            .children(call_tip_popup)
            .children(self.render_context_menu(cx))
            .children(self.render_image_viewer_overlay(window, cx))
            .on_children_prepainted(move |bounds, _window, cx| {
                if let Some(area) = bounds.first().copied() {
                    view_for_area.update(cx, |view, _| {
                        view.image_viewer_area = Some(area);
                    });
                }
            })
    }
}

// ---- markdown preview ----------------------------------------------------

impl EditorView {
    /// Build per-source-line syntax foreground runs for PDF printing.
    ///
    /// Spans are aligned with `text.split('\n')` (after stripping a trailing
    /// `\r`) and use the same lexer/style overrides as the on-screen editor.
    pub fn print_syntax_lines(
        &self,
        text: &str,
        print_option: u8,
    ) -> Vec<Vec<npp_core::pdf::PrintSpan>> {
        let language = self.state.language();
        let lexer = self
            .udl
            .as_ref()
            .map(Lexer::for_udl)
            .or_else(|| Lexer::for_language(language));
        let base_style = self
            .udl
            .as_ref()
            .map(LexerStyle::from_udl)
            .or_else(|| StyleTable::embedded().lexer(language.lexer()).cloned());
        let overridden = base_style.as_ref().and_then(|base| {
            self.style_overrides.get(language.lexer()).map(|overrides| {
                let mut style = base.clone();
                style.apply_overrides(overrides);
                style
            })
        });
        let lexer_style = overridden.as_ref().or(base_style.as_ref());
        let Some(lexer) = lexer else {
            return Vec::new();
        };
        let styles = SyntaxStyles::new(lexer_style, Some(&self.style_overrides));
        build_print_syntax_lines(text, &lexer, &styles, print_option)
    }

    fn render_preview(
        &mut self,
        text_system: &gpui::WindowTextSystem,
        cx: &mut Context<Self>,
    ) -> Div {
        let text = self.state.text();
        let path = self.state.path().map(Path::to_path_buf);
        let version = self.state.version();
        self.image_viewer.sync_document(path.as_deref(), version);
        self.markdown_scroll.sync_document(path.as_deref(), version);
        let base_dir = path.as_deref().and_then(Path::parent);
        let view = cx.entity();
        let image_view = view.clone();
        let on_image_click: crate::markdown_preview::PreviewImageClickHandler =
            std::sync::Arc::new(move |image, _window, cx| {
                image_view.update(cx, |view, cx| {
                    view.image_viewer.toggle_image(image);
                    cx.notify();
                });
            });
        let on_anchor_click: crate::markdown_preview::PreviewAnchorClickHandler =
            std::sync::Arc::new(move |block_index, _window, cx| {
                view.update(cx, |view, cx| {
                    view.markdown_scroll.scroll_to_block(block_index);
                    cx.notify();
                });
            });
        crate::markdown_preview::render_markdown_with_text_system(
            &text,
            &self.font_family,
            base_dir,
            Some(&self.style_overrides),
            &self.loc,
            Some(on_image_click),
            Some(on_anchor_click),
            text_system,
        )
    }

    fn render_image_viewer_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let zoomed = self.image_viewer.zoomed()?.clone();
        let bounds = self.image_viewer_bounds(window);
        let viewport = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        self.image_viewer.clamp_to_viewport(viewport);
        let content = crate::markdown_preview::render_zoomed_image(
            &zoomed,
            &self.loc,
            viewport,
            self.image_viewer.zoom(),
            self.image_viewer.pan(),
            self.image_viewer.natural_size(),
        );
        Some(
            div()
                .key_context("MarkdownImageViewer")
                .id("markdown-image-viewer-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(Self::on_image_viewer_mouse_down),
                )
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_mouse_move(cx.listener(Self::on_image_viewer_mouse_move))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(Self::on_image_viewer_mouse_up),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(Self::on_image_viewer_mouse_up),
                )
                .on_scroll(cx.listener(Self::on_image_viewer_scroll))
                .on_click(cx.listener(Self::on_image_viewer_click))
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x000000CC))
                .child(content)
                .into_any_element(),
        )
    }

    fn image_viewer_bounds(&self, window: &Window) -> Bounds<Pixels> {
        self.image_viewer_area
            .unwrap_or_else(|| Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()))
    }

    fn image_viewer_viewport(&self, window: &Window) -> (f32, f32) {
        let bounds = self.image_viewer_bounds(window);
        (bounds.size.width.as_f32(), bounds.size.height.as_f32())
    }

    fn on_image_viewer_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if !self.image_viewer.is_open() {
            return;
        }
        let bounds = self.image_viewer_bounds(window);
        let x = (event.position.x - bounds.left()).as_f32();
        let y = (event.position.y - bounds.top()).as_f32();
        self.image_viewer.begin_pan(x, y);
    }

    fn on_image_viewer_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.image_viewer.is_open() || !event.dragging() {
            return;
        }
        let bounds = self.image_viewer_bounds(window);
        let x = (event.position.x - bounds.left()).as_f32();
        let y = (event.position.y - bounds.top()).as_f32();
        let viewport = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        if self.image_viewer.drag_pan(x, y, viewport) {
            cx.notify();
        }
    }

    fn on_image_viewer_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        if self.image_viewer.is_open() {
            self.image_viewer.end_pan();
        }
    }

    fn on_image_viewer_scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.image_viewer.is_open() {
            return;
        }
        let steps = match event.delta {
            ScrollDelta::Lines(p) => p.y,
            ScrollDelta::Pixels(p) => p.y.as_f32() / 50.0,
        };
        let bounds = self.image_viewer_bounds(window);
        let cursor = (
            (event.position.x - bounds.left()).as_f32(),
            (event.position.y - bounds.top()).as_f32(),
        );
        let viewport = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        if self
            .image_viewer
            .apply_scroll_zoom(steps, Some(cursor), viewport)
        {
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn on_image_viewer_click(
        &mut self,
        _event: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.image_viewer.consume_click_after_pan() {
            return;
        }
        if self.image_viewer.close() {
            cx.notify();
        }
    }
}

// ---- folding -------------------------------------------------------------

/// Compute fold regions from per-line indentation (O(n)).
///
/// A region starts at a non-blank line `i` with indent `base` and ends at the
/// last non-blank line whose indent is `> base` before a line with indent
/// `<= base` (or the end of the document).
fn compute_fold_regions(indents: &[Option<usize>]) -> Vec<(usize, usize)> {
    let mut regions = Vec::new();
    // Stack of (start_line, indent) for regions still open.
    let mut stack: Vec<(usize, usize)> = Vec::new();
    // Most recent non-blank line before the current one (avoids O(n^2) rescans).
    let mut last_non_blank: Option<usize> = None;

    for (i, ind) in indents.iter().enumerate() {
        let Some(ind) = *ind else { continue };
        while let Some(&(start, base)) = stack.last() {
            if ind <= base {
                stack.pop();
                if let Some(end) = last_non_blank
                    && end > start
                {
                    regions.push((start, end));
                }
            } else {
                break;
            }
        }
        stack.push((i, ind));
        last_non_blank = Some(i);
    }
    // Close regions still open at the end of the document.
    if let Some(end) = last_non_blank {
        for (start, _) in stack.into_iter().rev() {
            if end > start {
                regions.push((start, end));
            }
        }
    }
    regions.sort_unstable();
    regions
}

// ---- autocomplete popup --------------------------------------------------

/// Build the autocomplete popup, positioned at `anchor` (view-relative).
fn render_completion_popup(
    items: Vec<String>,
    selected: usize,
    anchor: Point<Pixels>,
    viewport_w: f32,
    viewport_h: f32,
    cx: &mut Context<EditorView>,
) -> gpui::AnyElement {
    const ROW_H: f32 = 18.0;
    const POPUP_W: f32 = 220.0;
    let popup_h = ROW_H * items.len() as f32;
    let x = anchor
        .x
        .as_f32()
        .min((viewport_w - POPUP_W).max(0.0))
        .max(0.0);
    let y = anchor
        .y
        .as_f32()
        .min((viewport_h - popup_h).max(0.0))
        .max(0.0);
    let rows: Vec<gpui::AnyElement> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let is_sel = i == selected;
            let row = div()
                .id(("completion-item", i))
                .w_full()
                .h(px(ROW_H))
                .px(px(8.0))
                .flex()
                .items_center()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::hover_bg())))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.accept_completion_index(i, window, cx);
                }))
                .child(item.clone());
            let row = if is_sel {
                row.bg(rgba(theme::selection()))
            } else {
                row
            };
            row.into_any_element()
        })
        .collect();
    div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(POPUP_W))
        .bg(rgb(theme::panel_bg()))
        .border_1()
        .border_color(rgb(theme::chrome_border()))
        .rounded(px(3.0))
        .overflow_hidden()
        .flex()
        .flex_col()
        .children(rows)
        .into_any_element()
}

// ---- function parameter hint popup --------------------------------------

fn call_tip_styled_text(
    text: &npp_core::CallTipText,
    font: Font,
    normal_color: Hsla,
    highlight_color: Hsla,
) -> StyledText {
    let make_run = |len: usize, color: Hsla, weight: gpui::FontWeight| TextRun {
        len,
        font: Font {
            weight,
            ..font.clone()
        },
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let signature = &text.signature;
    let mut runs = Vec::new();
    if let Some(range) = &text.highlight
        && range.start <= range.end
        && range.end <= signature.len()
        && signature.is_char_boundary(range.start)
        && signature.is_char_boundary(range.end)
    {
        if range.start > 0 {
            runs.push(make_run(
                range.start,
                normal_color,
                gpui::FontWeight::NORMAL,
            ));
        }
        if range.end > range.start {
            runs.push(make_run(
                range.end - range.start,
                highlight_color,
                gpui::FontWeight::BOLD,
            ));
        }
        if range.end < signature.len() {
            runs.push(make_run(
                signature.len() - range.end,
                normal_color,
                gpui::FontWeight::NORMAL,
            ));
        }
    } else if !signature.is_empty() {
        runs.push(make_run(
            signature.len(),
            normal_color,
            gpui::FontWeight::NORMAL,
        ));
    }
    StyledText::new(signature.clone()).with_runs(runs)
}

fn call_tip_text_units(text: &str) -> f32 {
    text.chars()
        .map(|ch| if ch.is_ascii() { 1.0 } else { 1.8 })
        .sum()
}

/// Clickable overload arrow for the parameter hint.
fn render_call_tip_arrow(
    glyph: &'static str,
    id: &'static str,
    arrow: CallTipArrow,
    cx: &mut Context<EditorView>,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .px(px(2.0))
        .rounded(px(2.0))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme::hover_bg())))
        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
            this.click_parameter_hint_arrow(arrow, cx);
        }))
        .child(glyph)
}

/// Build the highlighted parameter-hint popup near `anchor`.
#[allow(clippy::too_many_arguments)]
fn render_call_tip_popup(
    text: npp_core::CallTipText,
    overload_label: Option<String>,
    anchor: Point<Pixels>,
    viewport_w: f32,
    viewport_h: f32,
    font: Font,
    font_size: Pixels,
    cx: &mut Context<EditorView>,
) -> gpui::AnyElement {
    let font_px = font_size.as_f32();
    let line_height = (font_px * 1.5).max(16.0);
    let label_font = (font_px * 0.85).max(10.0);
    let description_font = (font_px * 0.9).max(10.0);
    let char_width = font_px * 0.6;
    let has_label = overload_label.is_some();
    let signature_units = call_tip_text_units(&text.signature);
    let description_units = text
        .description
        .lines()
        .map(call_tip_text_units)
        .fold(0.0_f32, f32::max);
    let label_units = overload_label
        .as_deref()
        .map(|label| call_tip_text_units(label) + 4.0)
        .unwrap_or(0.0);
    let longest = signature_units
        .max(description_units)
        .max(label_units)
        .max(12.0);
    let max_w = (viewport_w - 12.0).max(120.0);
    let width = (longest * char_width + 24.0).clamp(120.0, max_w);
    let content_w = (width - 20.0).max(1.0);
    let description_lines: f32 = if text.description.is_empty() {
        0.0
    } else {
        text.description
            .lines()
            .map(|line| {
                let units = call_tip_text_units(line).max(1.0);
                (units * char_width / content_w).ceil().max(1.0)
            })
            .sum()
    };
    let label_height = if has_label {
        label_font * 1.3 + 2.0
    } else {
        0.0
    };
    let description_height = if text.description.is_empty() {
        0.0
    } else {
        description_lines * description_font * 1.35 + 2.0
    };
    let height = 12.0 + line_height + label_height + description_height;
    let x = anchor.x.as_f32().clamp(0.0, (viewport_w - width).max(0.0));
    let below = anchor.y.as_f32();
    let y = if below + height <= viewport_h {
        below
    } else {
        (below - height - line_height).max(0.0)
    }
    .clamp(0.0, (viewport_h - height).max(0.0));

    let normal_color: Hsla = rgb(theme::text_muted()).into();
    let highlight_color: Hsla = rgb(theme::accent()).into();
    let signature = call_tip_styled_text(&text, font, normal_color, highlight_color);
    let mut content = div().flex().flex_col().gap(px(2.0));
    if let Some(label) = overload_label {
        content = content.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .text_size(px(label_font))
                .text_color(rgb(theme::text_muted()))
                .whitespace_nowrap()
                .child(render_call_tip_arrow(
                    "▲",
                    "call-tip-overload-prev",
                    CallTipArrow::Prev,
                    cx,
                ))
                .child(label)
                .child(render_call_tip_arrow(
                    "▼",
                    "call-tip-overload-next",
                    CallTipArrow::Next,
                    cx,
                )),
        );
    }
    content = content.child(
        div()
            .text_size(px(font_px))
            .whitespace_nowrap()
            .child(signature),
    );
    if !text.description.is_empty() {
        content = content.child(
            div()
                .text_size(px(description_font))
                .text_color(rgb(theme::text_muted()))
                .whitespace_normal()
                .child(text.description),
        );
    }
    div()
        .id("call-tip-popup")
        .occlude()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(width))
        .px(px(10.0))
        .py(px(6.0))
        .bg(rgb(theme::panel_bg()))
        .border_1()
        .border_color(rgb(theme::accent()))
        .rounded(px(3.0))
        .overflow_hidden()
        .text_color(rgb(theme::text()))
        .child(content)
        .into_any_element()
}

// ---- custom element ------------------------------------------------------

struct EditorElement {
    view: Entity<EditorView>,
}

struct PrepaintState {
    lines: Vec<ShapedRow>,
    numbers: Vec<Option<ShapedLine>>,
    /// Fold markers as `(row_index, shaped "▾"/"▸")`.
    fold_markers: Vec<(usize, ShapedLine)>,
    /// Whitespace / EOL symbols with their absolute positions.
    ws_marks: Vec<(gpui::Point<Pixels>, ShapedLine)>,
    /// Secondary caret quads.
    extra_carets: Vec<PaintQuad>,
    /// Bookmark marker quads (painted in the gutter).
    bookmarks: Vec<PaintQuad>,
    /// Change-history marker quads (painted in the gutter).
    changed: Vec<PaintQuad>,
    /// Persistent search-mark quads.
    marks: Vec<PaintQuad>,
    /// Smart-highlight quads.
    smart_highlights: Vec<PaintQuad>,
    /// Matching-tag highlight quads.
    tag_highlights: Vec<PaintQuad>,
    /// Matching-tag attribute highlight quads.
    tag_attr_highlights: Vec<PaintQuad>,
    /// Misspelled-word underline quads.
    spell_underlines: Vec<PaintQuad>,
    /// Clickable link decoration quads.
    url_marks: Vec<PaintQuad>,
    first_row: usize,
    selections: Vec<PaintQuad>,
    search_highlights: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    active_line: Option<PaintQuad>,
    active_line_frame: Vec<PaintQuad>,
    char_width: Pixels,
    /// Line height used for this frame.
    line_height: Pixels,
    focus_handle: FocusHandle,
    scroll_y: Pixels,
    scroll_x: Pixels,
    scrollbars: Vec<PaintQuad>,
    viewport_height: Pixels,
    viewport_width: Pixels,
    gutter: Pixels,
    bookmark_width: Pixels,
    show_line_numbers: bool,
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
        let text_color: Hsla = rgb(theme::editor_fg()).into();
        let viewport_height = bounds.size.height;
        let viewport_width = bounds.size.width;

        // Geometry and visible row range.
        let (
            total_rows,
            first_row,
            scroll_y,
            rows,
            view_scroll_x,
            word_wrap,
            editor_font,
            font_size,
            line_height,
        ) = self.view.update(cx, |view, _cx| {
            // Use the current frame's bounds when computing the wrap width so
            // resize does not render one frame with a stale width.
            view.viewport_width = viewport_width;
            view.viewport_height = viewport_height;
            view.refresh_font_if_needed();
            let editor_font = editor_font(&view.font_family);
            let font_size = px(view.font_size * view.zoom);
            if view.sync_text_source(window, editor_font.clone(), font_size) {
                view.clamp_scroll();
            }
            let line_height = view.line_height();
            view.ensure_wrap();
            let word_wrap = view.word_wrap;
            let total = view.total_rows().max(1);
            let mut content_h = line_height * total as f32;
            if view.scroll_beyond_last_line {
                content_h += line_height * 3.0;
            }
            let max_scroll_y = (content_h - viewport_height).max(px(0.0));
            let sy = view.scroll_y.clamp(px(0.0), max_scroll_y);
            let first_visible = ((sy / line_height).floor() as usize).min(total - 1);
            let last_visible =
                (((sy + viewport_height) / line_height).ceil() as usize).min(total - 1);
            let first = first_visible.saturating_sub(OVERSCAN_LINES);
            let last = (last_visible + OVERSCAN_LINES).min(total - 1);
            let slice = view
                .wrap_cache
                .as_ref()
                .map(|c| c.rows[first..=last].to_vec())
                .unwrap_or_default();
            let view_scroll_x = view.scroll_x;
            (
                total,
                first,
                sy,
                slice,
                view_scroll_x,
                word_wrap,
                editor_font,
                font_size,
                line_height,
            )
        });
        let content_height = line_height * total_rows as f32;
        let scroll_x = if word_wrap {
            px(0.0)
        } else {
            view_scroll_x.max(px(0.0))
        };

        // Tokenize the lines covered by the visible rows (mutates the syntax cache).
        let first_line = rows.first().map(|r| r.0).unwrap_or(0);
        let last_line = rows.last().map(|r| r.0).unwrap_or(0);
        let tokens_per_line = self
            .view
            .update(cx, |view, _cx| view.lex_lines(first_line, last_line));
        let tag_match = self.view.update(cx, |view, _cx| view.tag_match());

        let view = self.view.read(cx);
        let state = &view.state;
        let gutter_color: Hsla = rgb(theme::gutter_fg()).into();
        let gutter_active_color: Hsla = rgb(theme::gutter_active_fg()).into();
        let (sel_start, sel_end) = state.selection();
        let (sel_virtual_start, sel_virtual_end) = state.selection_virtual();
        let has_selection = state.has_selection();
        let head_virtual = state.head_virtual();
        let rect = state.rect_bounds();
        let brackets = if view.large_file_policy.brace_match_allowed {
            state.matching_bracket()
        } else {
            None
        };
        let (cursor_line, cursor_col) = state.line_col();
        let marked = view.marked_range.clone();
        let udl_style = view.udl.as_ref().map(LexerStyle::from_udl);
        let base_style = udl_style
            .as_ref()
            .or_else(|| StyleTable::embedded().lexer(state.language().lexer()));
        let overridden = base_style.and_then(|base| {
            view.style_overrides.get(state.language().lexer()).map(|o| {
                let mut ls = base.clone();
                ls.apply_overrides(o);
                ls
            })
        });
        let lexer_style = overridden.as_ref().or(base_style);
        let syntax_styles = SyntaxStyles::new(lexer_style, Some(&view.style_overrides));

        let char_width = view.last_char_width;
        let space_width = px(view.text_metrics.space_width());
        let tab_width = state.tab_width();
        let gutter = view.gutter_width();
        let bookmark_width = view.bookmark_margin_width();
        let text_left = bounds.left() + gutter;
        let text_origin_x = text_left - scroll_x;
        // Symbols for whitespace / EOL display (shaped once per frame).
        let ws_symbols = if view.show_whitespace || view.show_eol {
            let ws_color: Hsla = rgb(theme::text_muted()).into();
            Some((
                shape_line("·", &[], window, editor_font.clone(), ws_color, font_size),
                shape_line("→", &[], window, editor_font.clone(), ws_color, font_size),
                shape_line("¶", &[], window, editor_font.clone(), ws_color, font_size),
            ))
        } else {
            None
        };

        let mut lines = Vec::with_capacity(rows.len());
        let mut numbers = Vec::with_capacity(rows.len());
        let mut fold_markers = Vec::new();
        let mut ws_marks: Vec<(gpui::Point<Pixels>, ShapedLine)> = Vec::new();
        let mut selections = Vec::new();
        let mut search_highlights = Vec::new();
        let mut cursor = None;
        let mut active_line = None;
        let mut active_line_frame = Vec::new();
        let mut extra_carets = Vec::new();
        let mut bookmarks = Vec::new();
        let mut changed = Vec::new();
        let mut marks = Vec::new();
        let mut smart_highlights = Vec::new();
        let mut tag_highlights = Vec::new();
        let mut tag_attr_highlights = Vec::new();
        let mut spell_underlines = Vec::new();
        let mut url_marks = Vec::new();
        let extra_caret_pos: Vec<(usize, usize, usize)> = view
            .state
            .extra_carets_with_virtual()
            .into_iter()
            .map(|(i, virtual_space)| {
                let (line, col) = state.line_col_for_char(i);
                (line, col, virtual_space)
            })
            .collect();

        for (k, &(line, row_start, row_end)) in rows.iter().enumerate() {
            let row_index = first_row + k;
            let line_text = state.line(line).unwrap_or_default();
            let (line_start_char, line_end_char) = state.line_char_range(line).unwrap_or((0, 0));
            let line_char_len = line_text.chars().count();
            let start = row_start.min(line_char_len);
            let end = if row_end == usize::MAX {
                line_char_len
            } else {
                row_end.min(line_char_len)
            };
            // Fast path: a whole unwrapped line needs no re-collection.
            let row_text: String = if start == 0 && end >= line_char_len {
                line_text
            } else {
                line_text
                    .chars()
                    .skip(start)
                    .take(end.saturating_sub(start))
                    .collect()
            };
            let row_len = row_text.chars().count();
            let row_abs_start = line_start_char + start;
            let row_abs_end = line_start_char + end;
            let at_line_end = end >= line_char_len;
            let has_newline = line_end_char < state.char_len();

            // Tokens for this row, shifted to row-relative indices.
            let tokens = tokens_per_line
                .get(line - first_line)
                .map(|v| v.as_slice())
                .unwrap_or(&[]);
            let row_tokens: Vec<Token> = tokens
                .iter()
                .filter_map(|t| {
                    let ts = t.start.max(start);
                    let te = t.end.min(end);
                    if te > ts {
                        Some(Token {
                            start: ts - start,
                            end: te - start,
                            kind: t.kind,
                            embedded: t.embedded,
                        })
                    } else {
                        None
                    }
                })
                .collect();
            let (runs, spans) = build_line_runs_and_spans(
                &row_text,
                &row_tokens,
                &syntax_styles,
                marked.as_ref(),
                row_abs_start,
                &editor_font,
                text_color,
            );
            let shaped = shape_row_segments(
                &row_text,
                &runs,
                &spans,
                window,
                editor_font.clone(),
                text_color,
                font_size,
                &view.text_metrics,
                tab_width,
            );

            let number_shaped = if start == 0 {
                let number_text = (line + 1).to_string();
                let number_color = if line == cursor_line {
                    gutter_active_color
                } else {
                    gutter_color
                };
                Some(shape_line(
                    &number_text,
                    &[],
                    window,
                    editor_font.clone(),
                    number_color,
                    font_size,
                ))
            } else {
                None
            };

            if start > 0 && view.show_wrap_marker {
                fold_markers.push((
                    row_index,
                    shape_line(
                        "↪",
                        &[],
                        window,
                        editor_font.clone(),
                        gutter_color,
                        font_size,
                    ),
                ));
            }

            if start == 0 && view.is_fold_start(line) {
                let collapsed = view.collapsed.contains(&line);
                if let Some(marker) = fold_marker_glyph(view.folder_style, collapsed) {
                    fold_markers.push((
                        row_index,
                        shape_line(
                            marker,
                            &[],
                            window,
                            editor_font.clone(),
                            gutter_color,
                            font_size,
                        ),
                    ));
                }
            }

            let row_top = bounds.top() + line_height * row_index as f32 - scroll_y;

            if let Some((dot, arrow, pilcrow)) = &ws_symbols {
                if view.show_whitespace {
                    for (byte, ch) in row_text.char_indices() {
                        let sym = match ch {
                            ' ' => dot,
                            '\t' => arrow,
                            _ => continue,
                        };
                        let x = text_origin_x + shaped.x_for_index(byte);
                        ws_marks.push((point(x, row_top), sym.clone()));
                    }
                }
                if view.show_eol && at_line_end && has_newline {
                    let x = text_origin_x + shaped.x_for_index(row_text.len());
                    ws_marks.push((point(x, row_top), pilcrow.clone()));
                }
            }

            if view.spell_check {
                let dict = npp_core::spell::default_dictionary();
                for (b1, b2) in dict.misspelled(&row_text) {
                    let x1 = shaped.x_for_index(b1);
                    let x2 = shaped.x_for_index(b2);
                    let left = (text_origin_x + x1).max(text_left);
                    let right = text_origin_x + x2;
                    if right > left {
                        spell_underlines.push(fill(
                            Bounds::new(
                                point(left, row_top + line_height - px(3.0)),
                                size(right - left, px(2.0)),
                            ),
                            rgb(theme::spell_error()),
                        ));
                    }
                }
            }

            if view.clickable_link_enabled {
                for (b1, b2) in find_url_spans(&row_text, &view.uri_schemes) {
                    let x1 = shaped.x_for_index(b1);
                    let x2 = shaped.x_for_index(b2);
                    let left = (text_origin_x + x1).max(text_left);
                    let right = text_origin_x + x2;
                    if right > left {
                        if view.clickable_link_fullbox {
                            url_marks.push(fill(
                                Bounds::new(point(left, row_top), size(right - left, line_height)),
                                rgba(theme::selection()),
                            ));
                        }
                        if !view.clickable_link_no_underline {
                            url_marks.push(fill(
                                Bounds::new(
                                    point(left, row_top + line_height - px(2.0)),
                                    size(right - left, px(1.5)),
                                ),
                                rgb(theme::accent()),
                            ));
                        }
                    }
                }
            }

            if start == 0
                && view.state.is_changed(line)
                && (view.show_change_history_margin || view.show_change_history_indicator)
            {
                changed.push(fill(
                    Bounds::new(
                        point(bounds.left() + gutter - px(3.0), row_top),
                        size(px(3.0), line_height),
                    ),
                    rgb(theme::change_mark()),
                ));
            }

            if start == 0 && view.state.is_bookmarked(line) && view.show_bookmark_margin {
                bookmarks.push(fill(
                    Bounds::new(
                        point(
                            bounds.left() + px(3.0),
                            row_top + (line_height - px(8.0)) / 2.0,
                        ),
                        size(px(8.0), px(8.0)),
                    ),
                    rgb(theme::accent()),
                ));
            }

            if line == cursor_line {
                let rect = Bounds::new(
                    point(text_left, row_top),
                    size((bounds.size.width - gutter).max(px(0.0)), line_height),
                );
                match view.highlight_active_line {
                    HighlightActiveLineMode::Highlight => {
                        active_line = Some(fill(rect, rgba(theme::active_line())));
                    }
                    HighlightActiveLineMode::Frame => {
                        let width = px(view.highlight_active_line_frame_width.clamp(1, 6) as f32);
                        let color = rgba(theme::accent());
                        active_line_frame.push(fill(
                            Bounds::new(rect.origin, size(rect.size.width, width)),
                            color,
                        ));
                        active_line_frame.push(fill(
                            Bounds::new(
                                point(rect.origin.x, rect.origin.y + rect.size.height - width),
                                size(rect.size.width, width),
                            ),
                            color,
                        ));
                        active_line_frame.push(fill(
                            Bounds::new(rect.origin, size(width, rect.size.height)),
                            color,
                        ));
                        active_line_frame.push(fill(
                            Bounds::new(
                                point(rect.origin.x + rect.size.width - width, rect.origin.y),
                                size(width, rect.size.height),
                            ),
                            color,
                        ));
                    }
                    HighlightActiveLineMode::None => {}
                }
            }

            // Search match highlights (all matches; current one in orange).
            if !view.search_matches.is_empty() {
                let first_match = view
                    .search_matches
                    .partition_point(|m| m.1 <= row_abs_start);
                for (mi, &(m_start, m_end)) in
                    view.search_matches.iter().enumerate().skip(first_match)
                {
                    if m_start >= row_abs_end {
                        break;
                    }
                    if m_start >= m_end {
                        continue;
                    }
                    let cs = m_start.max(row_abs_start).min(row_abs_end);
                    let ce = m_end.min(row_abs_end).max(cs);
                    let b1 = byte_index_of_char(&row_text, cs - row_abs_start);
                    let b2 = byte_index_of_char(&row_text, ce - row_abs_start);
                    let x1 = shaped.x_for_index(b1);
                    let mut x2 = shaped.x_for_index(b2);
                    if m_end > row_abs_end && at_line_end && has_newline {
                        x2 = x2.max(x1 + px(4.0));
                    }
                    let left = (text_origin_x + x1).max(text_left);
                    let right = text_origin_x + x2;
                    if right > left {
                        let color = if view.search_current == Some(mi) {
                            rgba(theme::search_current())
                        } else {
                            rgba(theme::search_match())
                        };
                        search_highlights.push(fill(
                            Bounds::new(point(left, row_top), size(right - left, line_height)),
                            color,
                        ));
                    }
                }
            }

            // Persistent search marks (all matches).
            if !view.mark_matches.is_empty() {
                let first_match = view.mark_matches.partition_point(|m| m.1 <= row_abs_start);
                for &(m_start, m_end) in view.mark_matches.iter().skip(first_match) {
                    if m_start >= row_abs_end {
                        break;
                    }
                    if m_start >= m_end {
                        continue;
                    }
                    let cs = m_start.max(row_abs_start).min(row_abs_end);
                    let ce = m_end.min(row_abs_end).max(cs);
                    let b1 = byte_index_of_char(&row_text, cs - row_abs_start);
                    let b2 = byte_index_of_char(&row_text, ce - row_abs_start);
                    let x1 = shaped.x_for_index(b1);
                    let mut x2 = shaped.x_for_index(b2);
                    if m_end > row_abs_end && at_line_end && has_newline {
                        x2 = x2.max(x1 + px(4.0));
                    }
                    let left = (text_origin_x + x1).max(text_left);
                    let right = text_origin_x + x2;
                    if right > left {
                        marks.push(fill(
                            Bounds::new(point(left, row_top), size(right - left, line_height)),
                            rgba(theme::mark()),
                        ));
                    }
                }
            }

            // Smart highlight (occurrences of the selected word).
            if !view.smart_matches.is_empty() {
                let first_match = view.smart_matches.partition_point(|m| m.1 <= row_abs_start);
                for &(m_start, m_end) in view.smart_matches.iter().skip(first_match) {
                    if m_start >= row_abs_end {
                        break;
                    }
                    if m_start >= m_end {
                        continue;
                    }
                    let cs = m_start.max(row_abs_start).min(row_abs_end);
                    let ce = m_end.min(row_abs_end).max(cs);
                    let b1 = byte_index_of_char(&row_text, cs - row_abs_start);
                    let b2 = byte_index_of_char(&row_text, ce - row_abs_start);
                    let x1 = shaped.x_for_index(b1);
                    let x2 = shaped.x_for_index(b2);
                    let left = (text_origin_x + x1).max(text_left);
                    let right = text_origin_x + x2;
                    if right > left {
                        smart_highlights.push(fill(
                            Bounds::new(point(left, row_top), size(right - left, line_height)),
                            rgba(theme::smart_highlight()),
                        ));
                    }
                }
            }

            // Rectangular (column-mode) selection, including virtual columns.
            if let Some((rl1, rc1, rl2, rc2)) = rect
                && line >= rl1
                && line <= rl2
                && rc2 > rc1
            {
                let x_for_col = |col: usize| -> Pixels {
                    if col <= end {
                        let rel = col.saturating_sub(start).min(row_len);
                        let byte = byte_index_of_char(&row_text, rel);
                        shaped.x_for_index(byte)
                    } else if at_line_end {
                        let end_x = shaped.x_for_index(row_text.len());
                        end_x + space_width * (col - end) as f32
                    } else {
                        shaped.x_for_index(row_text.len())
                    }
                };
                let x1 = x_for_col(rc1);
                let x2 = x_for_col(rc2).max(x1 + px(3.0));
                let left = (text_origin_x + x1).max(text_left);
                let right = text_origin_x + x2;
                if right > left {
                    selections.push(fill(
                        Bounds::new(point(left, row_top), size(right - left, line_height)),
                        rgba(theme::selection()),
                    ));
                }
            }

            if rect.is_none() && has_selection {
                if sel_start == sel_end {
                    // Selection entirely in virtual space at a line end.
                    if sel_virtual_end > sel_virtual_start
                        && sel_start == row_abs_end
                        && at_line_end
                    {
                        let base = shaped.x_for_index(row_text.len());
                        let x1 = base + space_width * sel_virtual_start as f32;
                        let x2 = base + space_width * sel_virtual_end as f32;
                        let left = (text_origin_x + x1).max(text_left);
                        let right = text_origin_x + x2;
                        if right > left {
                            selections.push(fill(
                                Bounds::new(point(left, row_top), size(right - left, line_height)),
                                rgba(theme::selection()),
                            ));
                        }
                    }
                } else if sel_end > row_abs_start && sel_start <= row_abs_end {
                    let cs = sel_start.max(row_abs_start).min(row_abs_end);
                    let ce = sel_end.min(row_abs_end);
                    let b1 = byte_index_of_char(&row_text, cs - row_abs_start);
                    let b2 = byte_index_of_char(&row_text, ce - row_abs_start);
                    let x1 = shaped.x_for_index(b1);
                    let mut x2 = shaped.x_for_index(b2);
                    if sel_end == row_abs_end && at_line_end && sel_virtual_end > 0 {
                        x2 += space_width * sel_virtual_end as f32;
                    } else if sel_end > row_abs_end && at_line_end && has_newline {
                        x2 = x2.max(x1 + px(4.0));
                    }
                    let left = (text_origin_x + x1).max(text_left);
                    let right = text_origin_x + x2;
                    if right > left {
                        selections.push(fill(
                            Bounds::new(point(left, row_top), size(right - left, line_height)),
                            rgba(theme::selection()),
                        ));
                    }
                }
            }

            let cursor_in_row =
                (cursor_col > start && cursor_col <= end) || (cursor_col == 0 && start == 0);
            if !has_selection && line == cursor_line && cursor_in_row {
                let rel = cursor_col.saturating_sub(start).min(row_len);
                let byte = byte_index_of_char(&row_text, rel);
                let virtual_offset = if at_line_end && cursor_col == line_char_len {
                    space_width * head_virtual as f32
                } else {
                    px(0.0)
                };
                let x = text_origin_x + shaped.x_for_index(byte) + virtual_offset;
                cursor = Some(fill(
                    Bounds::new(point(x, row_top), size(px(2.0), line_height)),
                    rgb(theme::cursor()),
                ));
            }

            for &(cl, cc, virtual_space) in &extra_caret_pos {
                let in_row = (cc > start && cc <= end) || (cc == 0 && start == 0);
                if cl == line && in_row {
                    let rel = cc.saturating_sub(start).min(row_len);
                    let byte = byte_index_of_char(&row_text, rel);
                    let virtual_offset = if at_line_end && cc == line_char_len {
                        space_width * virtual_space as f32
                    } else {
                        px(0.0)
                    };
                    let x = text_origin_x + shaped.x_for_index(byte) + virtual_offset;
                    extra_carets.push(fill(
                        Bounds::new(point(x, row_top), size(px(2.0), line_height)),
                        rgb(theme::cursor()),
                    ));
                }
            }

            // Bracket-match highlight.
            if let Some((b1, b2)) = brackets {
                for pos in [b1, b2] {
                    if pos >= row_abs_start && pos < row_abs_end {
                        let rel = pos - row_abs_start;
                        let byte = byte_index_of_char(&row_text, rel);
                        let x = text_origin_x + shaped.x_for_index(byte);
                        selections.push(fill(
                            Bounds::new(point(x, row_top), size(px(3.0), line_height)),
                            rgba(0x33CC33AA),
                        ));
                    }
                }
            }

            // XML/HTML matching tag and attribute highlights.
            for &(target_spans, is_attr) in
                &[(&tag_match.tag_spans, false), (&tag_match.attr_spans, true)]
            {
                for &(m_start, m_end) in target_spans {
                    if m_start >= row_abs_end || m_end <= row_abs_start || m_start >= m_end {
                        continue;
                    }
                    let cs = m_start.max(row_abs_start).min(row_abs_end);
                    let ce = m_end.min(row_abs_end).max(cs);
                    let b1 = byte_index_of_char(&row_text, cs - row_abs_start);
                    let b2 = byte_index_of_char(&row_text, ce - row_abs_start);
                    let x1 = shaped.x_for_index(b1);
                    let x2 = shaped.x_for_index(b2);
                    let left = (text_origin_x + x1).max(text_left);
                    let right = text_origin_x + x2;
                    if right > left {
                        let color = if is_attr {
                            rgba(0x2F6FDE40)
                        } else {
                            rgba(0x33CC3380)
                        };
                        let quad = fill(
                            Bounds::new(point(left, row_top), size(right - left, line_height)),
                            color,
                        );
                        if is_attr {
                            tag_attr_highlights.push(quad);
                        } else {
                            tag_highlights.push(quad);
                        }
                    }
                }
            }

            lines.push(shaped);
            numbers.push(number_shaped);
        }

        // Scrollbars (drawn on top of the text).
        let mut scrollbars = Vec::new();
        let track_x = bounds.right() - px(SCROLLBAR_WIDTH);
        scrollbars.push(fill(
            Bounds::new(
                point(track_x, bounds.top()),
                size(px(SCROLLBAR_WIDTH), viewport_height),
            ),
            rgba(0x00000010),
        ));
        if content_height > viewport_height && viewport_height > px(0.0) {
            let vh = viewport_height.as_f32();
            let content_h = content_height.as_f32();
            let thumb_h = (vh * vh / content_h).max(24.0).min(vh);
            let max_scroll = (content_h - vh).max(1.0);
            let thumb_y = (scroll_y.as_f32() / max_scroll) * (vh - thumb_h);
            scrollbars.push(fill(
                Bounds::new(
                    point(track_x + px(2.0), bounds.top() + px(thumb_y)),
                    size(px(SCROLLBAR_WIDTH - 4.0), px(thumb_h)),
                ),
                rgba(0x00000060),
            ));
        }

        PrepaintState {
            lines,
            numbers,
            fold_markers,
            ws_marks,
            first_row,
            selections,
            search_highlights,
            cursor,
            active_line,
            active_line_frame,
            extra_carets,
            bookmarks,
            changed,
            marks,
            smart_highlights,
            tag_highlights,
            tag_attr_highlights,
            spell_underlines,
            url_marks,
            char_width,
            line_height,
            focus_handle: view.focus_handle.clone(),
            scroll_y,
            scroll_x,
            scrollbars,
            viewport_height,
            viewport_width,
            gutter,
            bookmark_width,
            show_line_numbers: view.show_line_numbers,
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

        if let Some(active) = prepaint.active_line.take() {
            window.paint_quad(active);
        }
        for quad in prepaint.active_line_frame.drain(..) {
            window.paint_quad(quad);
        }
        let line_height = prepaint.line_height;
        let text_left = bounds.left() + prepaint.gutter - prepaint.scroll_x;
        let scroll_y = prepaint.scroll_y;
        // Run backgrounds sit above the active-line tint but below search,
        // selection and other highlight overlays painted next.
        for (i, line) in prepaint.lines.iter().enumerate() {
            let row_index = prepaint.first_row + i;
            let top = bounds.top() + line_height * row_index as f32 - scroll_y;
            line.paint_background(point(text_left, top), line_height, window, cx);
        }
        let edge = {
            let view = self.view.read(cx);
            (view.edge_column > 0 && view.show_border_edge)
                .then(|| (view.edge_column, view.text_metrics.space_width()))
        };
        if let Some((edge_column, space_width)) = edge {
            let x = bounds.left() + prepaint.gutter + px(edge_line_x(edge_column, space_width))
                - prepaint.scroll_x;
            if x > bounds.left() + prepaint.gutter {
                window.paint_quad(fill(
                    Bounds::new(
                        point(x, bounds.top()),
                        size(px(1.0), bounds.bottom() - bounds.top()),
                    ),
                    rgba(0x80808060),
                ));
            }
        }
        for quad in prepaint.smart_highlights.drain(..) {
            window.paint_quad(quad);
        }
        for quad in prepaint.tag_highlights.drain(..) {
            window.paint_quad(quad);
        }
        for quad in prepaint.tag_attr_highlights.drain(..) {
            window.paint_quad(quad);
        }
        for quad in prepaint.marks.drain(..) {
            window.paint_quad(quad);
        }
        for quad in prepaint.search_highlights.drain(..) {
            window.paint_quad(quad);
        }
        for quad in prepaint.selections.drain(..) {
            window.paint_quad(quad);
        }

        for (i, line) in prepaint.lines.iter().enumerate() {
            let row_index = prepaint.first_row + i;
            let top = bounds.top() + line_height * row_index as f32 - scroll_y;
            line.paint(point(text_left, top), line_height, window, cx);
        }
        for quad in prepaint.spell_underlines.drain(..) {
            window.paint_quad(quad);
        }
        for quad in prepaint.url_marks.drain(..) {
            window.paint_quad(quad);
        }

        // Gutter is painted after the text so horizontally scrolled text
        // cannot draw over the line numbers.
        if prepaint.show_line_numbers {
            window.paint_quad(fill(
                Bounds::new(bounds.origin, size(prepaint.gutter, bounds.size.height)),
                rgb(theme::gutter_bg()),
            ));
            for (i, number) in prepaint.numbers.iter().enumerate() {
                let Some(number) = number else {
                    continue;
                };
                let row_index = prepaint.first_row + i;
                let top = bounds.top() + line_height * row_index as f32 - scroll_y;
                let _ = number.paint(
                    point(bounds.left(), top),
                    line_height,
                    TextAlign::Right,
                    Some((prepaint.gutter - px(8.0)).max(px(8.0))),
                    window,
                    cx,
                );
            }
            for (row_index, marker) in &prepaint.fold_markers {
                let top = bounds.top() + line_height * *row_index as f32 - scroll_y;
                let _ = marker.paint(
                    point(bounds.left() + prepaint.bookmark_width + px(2.0), top),
                    line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            for quad in prepaint.bookmarks.drain(..) {
                window.paint_quad(quad);
            }
            for quad in prepaint.changed.drain(..) {
                window.paint_quad(quad);
            }
        }

        for (pos, mark) in &prepaint.ws_marks {
            let _ = mark.paint(*pos, line_height, TextAlign::Left, None, window, cx);
        }
        if prepaint.focus_handle.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
            for quad in prepaint.extra_carets.drain(..) {
                window.paint_quad(quad);
            }
        }
        for quad in prepaint.scrollbars.drain(..) {
            window.paint_quad(quad);
        }

        let char_width = prepaint.char_width;
        let scroll_y = prepaint.scroll_y;
        let scroll_x = prepaint.scroll_x;
        let viewport_height = prepaint.viewport_height;
        let viewport_width = prepaint.viewport_width;
        self.view.update(cx, |view, _cx| {
            view.last_bounds = Some(bounds);
            view.last_char_width = char_width;
            view.scroll_y = scroll_y;
            view.scroll_x = scroll_x;
            view.viewport_height = viewport_height;
            view.viewport_width = viewport_width;
        });
    }
}

/// Build per-line foreground/background runs for printing using the given
/// lexer/style.
fn build_print_syntax_lines(
    text: &str,
    lexer: &Lexer,
    styles: &SyntaxStyles<'_>,
    print_option: u8,
) -> Vec<Vec<npp_core::pdf::PrintSpan>> {
    let source_lines: Vec<&str> = text
        .split('\n')
        .map(|raw| raw.strip_suffix('\r').unwrap_or(raw))
        .collect();
    let mut state = LexState::default();
    let mut lines = Vec::new();
    for (index, line) in source_lines.iter().copied().enumerate() {
        let n = line.chars().count();
        let (tokens, next) = lexer.tokenize_line_with_lookahead(line, state, |offset| {
            source_lines
                .get(index + 1 + offset)
                .map(|next| (*next).to_string())
        });
        state = next;
        let mut colors: Vec<Option<u32>> = vec![None; n];
        let mut backgrounds: Vec<Option<u32>> = vec![None; n];
        for token in tokens {
            let start = token.start.min(n);
            let end = token.end.min(n);
            if end <= start {
                continue;
            }
            let resolved = styles.style_and_background(token.kind, token.embedded);
            let (color, background) = if let Some((style, background)) = resolved {
                let paint_background = print_option == 0 && background.is_some();
                let color = style.fg_color.map(|fg| {
                    if paint_background {
                        theme::adapt_syntax_color_on_background(fg)
                    } else {
                        theme::adapt_syntax_color(fg)
                    }
                });
                let background = paint_background
                    .then(|| background.map(theme::adapt_syntax_background_color))
                    .flatten();
                (color, background)
            } else if !styles.has_base() {
                let color =
                    theme::adapt_syntax_color(fallback_token_color(token.kind, theme::editor_fg()));
                (Some(color), None)
            } else {
                continue;
            };
            for slot in &mut colors[start..end] {
                *slot = color;
            }
            for slot in &mut backgrounds[start..end] {
                *slot = background;
            }
        }
        let mut spans: Vec<npp_core::pdf::PrintSpan> = Vec::new();
        for (color, background) in colors.into_iter().zip(backgrounds) {
            if let Some(last) = spans.last_mut()
                && last.color == color
                && last.background == background
            {
                last.chars += 1;
            } else {
                spans.push(npp_core::pdf::PrintSpan {
                    chars: 1,
                    color,
                    background,
                });
            }
        }
        lines.push(spans);
    }
    lines
}

/// One coloured piece of a line (character range).
struct RunSeg {
    start: usize,
    end: usize,
    color: u32,
    /// Explicit syntax background (`WordsStyle` `bgColor` differing from the
    /// lexer `DEFAULT`), still unadapted to the active theme.
    background: Option<u32>,
    bold: bool,
    italic: bool,
    underline: bool,
}

/// Resolve one line's paint runs (character ranges) before turning them into
/// `TextRun`s or measured `StyleSpan`s.
///
/// Both painting and measurement use this shared builder, so runs split on
/// foreground colour, explicit background, bold/italic and the IME underline
/// in exactly the same places for paint attributes. When shaping measured
/// runs, `text_metrics` keeps background-only differences in one glyph run
/// because GPUI ignores `background_color` when grouping font runs.
fn resolve_run_segments(
    text: &str,
    tokens: &[Token],
    styles: &SyntaxStyles<'_>,
    marked: Option<&Range<usize>>,
    line_start_char: usize,
    default_rgb: u32,
) -> Vec<RunSeg> {
    if text.is_empty() {
        return Vec::new();
    }
    let n = text.chars().count();

    // Turn tokens into coloured segments, filling gaps with the default colour.
    let mut segs: Vec<RunSeg> = Vec::new();
    let mut pos = 0usize;
    for token in tokens {
        let s = token.start.min(n);
        let e = token.end.min(n);
        if s > pos {
            segs.push(RunSeg {
                start: pos,
                end: s,
                color: default_rgb,
                background: None,
                bold: false,
                italic: false,
                underline: false,
            });
        }
        if e > s {
            let resolved = styles.style_and_background(token.kind, token.embedded);
            let style = resolved.map(|(style, _)| style);
            let background = resolved.and_then(|(_, background)| background);
            let (fallback_bold, fallback_italic) = if !styles.has_base() {
                let (weight, font_style) = fallback_token_weight(token.kind);
                (weight == FontWeight::BOLD, font_style == FontStyle::Italic)
            } else {
                (false, false)
            };
            let color = style
                .and_then(|st| st.fg_color)
                .map(|fg| {
                    if background.is_some() {
                        theme::adapt_syntax_color_on_background(fg)
                    } else {
                        theme::adapt_syntax_color(fg)
                    }
                })
                .unwrap_or_else(|| {
                    if style.is_none() && !styles.has_base() {
                        theme::adapt_syntax_color(fallback_token_color(token.kind, default_rgb))
                    } else {
                        default_rgb
                    }
                });
            segs.push(RunSeg {
                start: s,
                end: e,
                color,
                background,
                bold: style.map(|st| st.is_bold()).unwrap_or(fallback_bold),
                italic: style.map(|st| st.is_italic()).unwrap_or(fallback_italic),
                underline: false,
            });
        }
        pos = pos.max(e);
    }
    if pos < n {
        segs.push(RunSeg {
            start: pos,
            end: n,
            color: default_rgb,
            background: None,
            bold: false,
            italic: false,
            underline: false,
        });
    }

    // Apply the IME underline by splitting at the marked range.
    let mark = marked.map(|m| {
        (
            m.start.saturating_sub(line_start_char).min(n),
            m.end.saturating_sub(line_start_char).min(n),
        )
    });
    let mut pieces: Vec<RunSeg> = Vec::new();
    for seg in segs {
        match mark {
            Some((ms, me)) if seg.end > ms && seg.start < me => {
                if seg.start < ms {
                    pieces.push(RunSeg { end: ms, ..seg });
                }
                let us = seg.start.max(ms);
                let ue = seg.end.min(me);
                if ue > us {
                    pieces.push(RunSeg {
                        start: us,
                        end: ue,
                        underline: true,
                        ..seg
                    });
                }
                if seg.end > me {
                    pieces.push(RunSeg { start: me, ..seg });
                }
            }
            _ => pieces.push(seg),
        }
    }

    // Merge adjacent pieces that share colour, background and font attributes.
    let mut merged: Vec<RunSeg> = Vec::new();
    for seg in pieces {
        if let Some(last) = merged.last_mut()
            && last.color == seg.color
            && last.background == seg.background
            && last.bold == seg.bold
            && last.italic == seg.italic
            && last.underline == seg.underline
            && last.end == seg.start
        {
            last.end = seg.end;
            continue;
        }
        merged.push(seg);
    }
    merged
}

/// Convert resolved paint runs into `TextRun`s for one line.
fn runs_from_run_segments(
    text: &str,
    merged: &[RunSeg],
    font: &Font,
    default_color: Hsla,
) -> Vec<TextRun> {
    let default_rgb = theme::editor_fg();
    // Convert character ranges to byte lengths and build the runs.
    let mut byte_offsets: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    byte_offsets.push(text.len());
    let mut runs = Vec::with_capacity(merged.len());
    for seg in merged {
        if seg.end <= seg.start {
            continue;
        }
        let len = byte_offsets[seg.end] - byte_offsets[seg.start];
        let run_font = styled_editor_font(
            font,
            GlyphStyle {
                bold: seg.bold,
                italic: seg.italic,
            },
        );
        runs.push(TextRun {
            len,
            font: run_font,
            color: if seg.color == default_rgb {
                default_color
            } else {
                rgb(seg.color).into()
            },
            background_color: seg
                .background
                .map(|bg| rgb(theme::adapt_syntax_background_color(bg)).into()),
            underline: if seg.underline {
                Some(UnderlineStyle {
                    color: Some(default_color),
                    thickness: px(1.0),
                    wavy: false,
                })
            } else {
                None
            },
            strikethrough: None,
        });
    }
    runs
}

/// Build the `TextRun`s for one line: syntax colours from `styles` plus
/// the IME underline for the marked range.
#[cfg(test)]
fn build_line_runs(
    text: &str,
    tokens: &[Token],
    styles: &SyntaxStyles<'_>,
    marked: Option<&Range<usize>>,
    line_start_char: usize,
    font: &Font,
    default_color: Hsla,
) -> Vec<TextRun> {
    if text.is_empty() {
        return Vec::new();
    }
    let default_rgb = theme::editor_fg();
    let merged = resolve_run_segments(text, tokens, styles, marked, line_start_char, default_rgb);
    runs_from_run_segments(text, &merged, font, default_color)
}

/// Build a row's paint `TextRun`s and measured `StyleSpan`s from one
/// `resolve_run_segments` call so paint tabs, painted glyph shaping and
/// measurement use identical run boundaries and glyph styles.
fn build_line_runs_and_spans(
    text: &str,
    tokens: &[Token],
    styles: &SyntaxStyles<'_>,
    marked: Option<&Range<usize>>,
    line_start_char: usize,
    font: &Font,
    default_color: Hsla,
) -> (Vec<TextRun>, Vec<StyleSpan>) {
    if text.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let default_rgb = theme::editor_fg();
    let merged = resolve_run_segments(text, tokens, styles, marked, line_start_char, default_rgb);
    let spans = style_spans_from_run_segments(&merged);
    let runs = runs_from_run_segments(text, &merged, font, default_color);
    (runs, spans)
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

fn find_enclosing_delimiter(
    chars: &[char],
    pos: usize,
    left: char,
    right: char,
) -> Option<(usize, usize)> {
    if chars.is_empty() {
        return None;
    }
    let pos = pos.min(chars.len() - 1);
    let mut depth = 0usize;
    let mut left_pos = None;
    for index in (0..=pos).rev() {
        if chars[index] == right {
            depth += 1;
        } else if chars[index] == left {
            if depth == 0 {
                left_pos = Some(index);
                break;
            }
            depth -= 1;
        }
    }
    let left_pos = left_pos?;
    let mut depth = 1usize;
    for (index, &ch) in chars.iter().enumerate().skip(left_pos + 1) {
        if ch == left {
            depth += 1;
        } else if ch == right {
            depth -= 1;
            if depth == 0 {
                return (index >= pos).then_some((left_pos, index));
            }
        }
    }
    None
}

fn find_url_spans(text: &str, schemes: &[String]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let lower = text.to_ascii_lowercase();
    let mut start = 0usize;
    while start < text.len() {
        let mut found: Option<(usize, &str)> = None;
        for scheme in schemes {
            if scheme.is_empty() {
                continue;
            }
            if let Some(rel) = lower[start..].find(&scheme.to_ascii_lowercase()) {
                let at = start + rel;
                let boundary = at == 0
                    || !text[..at]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_alphanumeric() || c == '_');
                if boundary && found.is_none_or(|(best, _)| at < best) {
                    found = Some((at, scheme.as_str()));
                }
            }
        }
        let Some((at, _)) = found else {
            break;
        };
        let end = text[at..]
            .char_indices()
            .find(|&(_, c)| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>'))
            .map(|(offset, _)| at + offset)
            .unwrap_or(text.len());
        let mut trimmed = end;
        while let Some(last) = text[..trimmed].chars().next_back() {
            let trim = match last {
                '.' | ',' | ';' | ':' | '!' | '?' => true,
                ')' => {
                    let slice = &text[at..trimmed];
                    slice.matches(')').count() > slice.matches('(').count()
                }
                ']' => {
                    let slice = &text[at..trimmed];
                    slice.matches(']').count() > slice.matches('[').count()
                }
                '}' => {
                    let slice = &text[at..trimmed];
                    slice.matches('}').count() > slice.matches('{').count()
                }
                _ => false,
            };
            if !trim {
                break;
            }
            trimmed -= last.len_utf8();
        }
        if trimmed > at + 4 {
            spans.push((at, trimmed));
        }
        start = trimmed.max(at + 1);
    }
    spans
}

/// Remove mark ranges intersecting `start..end`, keeping the portions outside.
/// Caller guarantees `marks` is sorted by start offset.
fn remove_marks_in_range(
    marks: &[(usize, usize)],
    start: usize,
    end: usize,
) -> Vec<(usize, usize)> {
    if start >= end {
        return marks.to_vec();
    }
    let mut kept = Vec::with_capacity(marks.len());
    for &(s, e) in marks {
        if e <= start || s >= end {
            kept.push((s, e));
            continue;
        }
        if s < start {
            kept.push((s, start));
        }
        if e > end {
            kept.push((end, e));
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<Option<usize>> {
        text.split('\n')
            .map(|l| {
                if l.trim().is_empty() {
                    None
                } else {
                    Some(l.chars().take_while(|c| *c == ' ' || *c == '\t').count())
                }
            })
            .collect()
    }

    /// Reference (O(n²)) implementation used to validate the fast fold scan.
    fn fold_regions_reference(lines: &[String]) -> Vec<(usize, usize)> {
        let n = lines.len();
        let indents: Vec<Option<usize>> = lines
            .iter()
            .map(|text| {
                if text.trim().is_empty() {
                    None
                } else {
                    Some(text.chars().take_while(|c| *c == ' ' || *c == '\t').count())
                }
            })
            .collect();
        let mut regions = Vec::new();
        for i in 0..n {
            let Some(base) = indents[i] else { continue };
            let mut j = i + 1;
            while j < n && indents[j].is_none() {
                j += 1;
            }
            let Some(next) = indents.get(j).copied().flatten() else {
                continue;
            };
            if next <= base {
                continue;
            }
            let mut end = j;
            for (k, ind) in indents.iter().enumerate().skip(j) {
                match ind {
                    Some(v) if *v > base => end = k,
                    Some(_) => break,
                    None => {}
                }
            }
            regions.push((i, end));
        }
        regions.sort_unstable();
        regions
    }

    #[test]
    fn fold_matches_reference_implementation() {
        let samples = [
            "fn main() {\n    let x = 1;\n    if x {\n        y();\n    }\n}\nafter();",
            "a:\n    b\n\n    c\nd:",
            "a\n  b\n    c\n  d\ne",
            "\n\n  x\n    y\n",
            "no indent at all",
            "a\n  b\n    c\n\nd",
            "a\n  b\n    c\n\n\n\n",
            "a\n  b\n\n\n    c\n  d\n    e\n\n",
        ];
        for sample in samples {
            let raw: Vec<String> = sample.split('\n').map(str::to_string).collect();
            let indents: Vec<Option<usize>> = raw
                .iter()
                .map(|l| {
                    if l.trim().is_empty() {
                        None
                    } else {
                        Some(l.chars().take_while(|c| *c == ' ' || *c == '\t').count())
                    }
                })
                .collect();
            let fast = compute_fold_regions(&indents);
            let reference = fold_regions_reference(&raw);
            assert_eq!(fast, reference, "mismatch for {sample:?}");
        }
    }

    #[test]
    fn fold_regions_from_indentation() {
        let doc =
            lines("fn main() {\n    let x = 1;\n    if x {\n        y();\n    }\n}\nafter();");
        let regions = compute_fold_regions(&doc);
        // Line 0 (fn main) covers through the last more-indented line (4).
        assert!(regions.contains(&(0, 4)));
        // Line 2 (if x) covers through line 3.
        assert!(regions.contains(&(2, 3)));
        // Line 6 has no deeper following line.
        assert!(!regions.iter().any(|(s, _)| *s == 6));
    }

    #[test]
    fn fold_regions_ignore_blank_lines() {
        let doc = lines("a:\n    b\n\n    c\nd:");
        let regions = compute_fold_regions(&doc);
        assert!(regions.contains(&(0, 3)));
    }

    #[test]
    fn fold_regions_close_unclosed_stack_at_trailing_blanks() {
        // Increasing indentation left open at EOF plus many trailing blank lines.
        let mut lines_vec: Vec<Option<usize>> = (0..8).map(|d| Some(d + 1)).collect();
        lines_vec.extend(std::iter::repeat_n(None, 200));
        let regions = compute_fold_regions(&lines_vec);
        // Every start except the last line closes at line 7 (the last non-blank).
        assert_eq!(regions.len(), 7);
        for (start, end) in regions {
            assert_eq!(end, 7);
            assert!(start < end);
        }
    }

    #[test]
    fn fold_regions_blank_heavy_document_matches_reference() {
        // Deep indent increase, long blank gaps, then a dedent to column 0.
        let mut lines_vec: Vec<Option<usize>> = Vec::new();
        lines_vec.push(Some(0));
        for depth in 1..=6 {
            lines_vec.push(Some(depth));
            lines_vec.extend(std::iter::repeat_n(None, 50));
        }
        lines_vec.push(Some(0));
        lines_vec.extend(std::iter::repeat_n(None, 100));
        let regions = compute_fold_regions(&lines_vec);
        // All open regions (indents 0..=5) close at the last deeper non-blank
        // line (index 256) before the column-0 line at index 307.
        let starts = [0usize, 1, 52, 103, 154, 205];
        let expected: Vec<(usize, usize)> = starts.iter().map(|s| (*s, 256)).collect();
        assert_eq!(regions, expected);
    }

    #[test]
    fn virtual_columns_round_extra_width() {
        assert_eq!(virtual_columns_from_extra_width(0.0, 10.0), 0);
        assert_eq!(virtual_columns_from_extra_width(4.0, 10.0), 0);
        assert_eq!(virtual_columns_from_extra_width(6.0, 10.0), 1);
        assert_eq!(virtual_columns_from_extra_width(15.0, 10.0), 2);
        assert_eq!(virtual_columns_from_extra_width(26.0, 10.0), 3);
        assert_eq!(virtual_columns_from_extra_width(10.0, 0.0), 0);
    }

    #[test]
    fn call_tip_name_matching_follows_environment_case() {
        let env = ApiEnvironment::default();
        let tip = CallTip {
            function_name: "foo".to_string(),
            overloads: Vec::new(),
            overload_index: 0,
            param_index: 0,
            env: env.clone(),
            language: Language::plain(),
            udl_rev: 0,
        };
        assert!(tip.matches_function("FOO"));
        let sensitive = CallTip {
            function_name: "foo".to_string(),
            overloads: Vec::new(),
            overload_index: 0,
            param_index: 0,
            env: ApiEnvironment {
                ignore_case: false,
                ..env
            },
            language: Language::plain(),
            udl_rev: 0,
        };
        assert!(sensitive.matches_function("foo"));
        assert!(!sensitive.matches_function("FOO"));
    }

    fn call_tip_with_overloads(overloads: Vec<FunctionOverload>, param_index: usize) -> CallTip {
        CallTip {
            function_name: "foo".to_string(),
            overloads,
            overload_index: 0,
            param_index,
            env: ApiEnvironment::default(),
            language: Language::plain(),
            udl_rev: 0,
        }
    }

    fn overload_with_params(params: &[&str]) -> FunctionOverload {
        FunctionOverload {
            ret_val: "int".to_string(),
            params: params.iter().map(|param| param.to_string()).collect(),
            description: String::new(),
        }
    }

    #[test]
    fn call_tip_arrow_click_wraps_and_fits_overloads() {
        assert_eq!(CallTipArrow::Prev.index_delta(), -1);
        assert_eq!(CallTipArrow::Next.index_delta(), 1);

        let overloads = vec![
            overload_with_params(&["a"]),
            overload_with_params(&["a", "b"]),
        ];
        let mut tip = call_tip_with_overloads(overloads.clone(), 0);
        assert_eq!(tip.shifted_overload_index(-1), Some(1));
        assert_eq!(tip.shifted_overload_index(1), Some(1));
        tip.overload_index = 1;
        assert_eq!(tip.shifted_overload_index(1), Some(0));
        assert_eq!(tip.shifted_overload_index(-1), Some(0));

        // Parameter index 2 only fits the second overload, so both arrows land there.
        let wide = call_tip_with_overloads(overloads, 2);
        assert_eq!(wide.shifted_overload_index(1), Some(1));
        assert_eq!(wide.shifted_overload_index(-1), Some(1));

        let empty = call_tip_with_overloads(Vec::new(), 0);
        assert_eq!(empty.shifted_overload_index(1), None);

        let single = call_tip_with_overloads(vec![overload_with_params(&["a"])], 0);
        assert_eq!(single.shifted_overload_index(1), Some(0));
    }

    #[test]
    fn call_tip_styled_text_runs_cover_signature() {
        let font = editor_font("monospace");
        let normal: Hsla = rgb(0x808080).into();
        let highlight: Hsla = rgb(0x2F6FDE).into();
        let signature = "int foo(int a, const char *日本語)";
        let start = signature.find("const").unwrap();
        let end = signature.find(")").unwrap();
        for highlight_range in [None, Some(start..end), Some(0..signature.len())] {
            let text = npp_core::CallTipText {
                signature: signature.to_string(),
                highlight: highlight_range,
                description: String::new(),
            };
            // `StyledText::with_runs` panics unless the runs cover the exact
            // byte length of the signature.
            let _ = call_tip_styled_text(&text, font.clone(), normal, highlight);
        }
    }

    fn lex_html_tokens(language: &str, text: &str) -> Vec<Token> {
        let lexer = Lexer::for_language(Language::from_name(language)).expect("lexer");
        let (tokens, _) = lexer.tokenize_line(text, LexState::default());
        tokens
    }

    fn html_line_runs(text: &str, marked: Option<&Range<usize>>) -> Vec<TextRun> {
        let html = StyleTable::embedded().lexer("html").expect("html style");
        let styles = SyntaxStyles::new(Some(html), None);
        let tokens = lex_html_tokens("html", text);
        let font = editor_font("monospace");
        let default_color: Hsla = rgb(theme::editor_fg()).into();
        build_line_runs(text, &tokens, &styles, marked, 0, &font, default_color)
    }

    #[test]
    fn entity_tokens_receive_explicit_background() {
        let _guard = theme::theme_test_lock();
        theme::apply(npp_core::config::ThemeMode::Light, false);
        let text = "<p>&amp; plain</p>";
        let runs = html_line_runs(text, None);
        let expected_bg: Hsla = rgb(0xFEFDE0).into();

        let entity_start = text.find("&amp;").expect("entity");
        let entity_end = entity_start + "&amp;".len();
        let mut offset = 0usize;
        let mut colored = Vec::new();
        for run in &runs {
            let end = offset + run.len;
            if let Some(background) = run.background_color {
                colored.push((offset, end, background));
            }
            offset = end;
        }
        assert_eq!(offset, text.len());
        assert_eq!(colored, vec![(entity_start, entity_end, expected_bg)]);

        let plain = html_line_runs("plain text", None);
        assert!(
            plain.iter().all(|run| run.background_color.is_none()),
            "{plain:?}"
        );
        theme::apply(npp_core::config::ThemeMode::Light, false);
    }

    #[test]
    fn entity_background_survives_ime_mark_split() {
        let _guard = theme::theme_test_lock();
        theme::apply(npp_core::config::ThemeMode::Light, false);
        let text = "&amp; x";
        let runs = html_line_runs(text, Some(&(1..4)));
        let expected_bg: Hsla = rgb(0xFEFDE0).into();
        let mut offset = 0usize;
        let mut ranges = Vec::new();
        for run in &runs {
            let end = offset + run.len;
            ranges.push((offset, end, run.background_color, run.underline.is_some()));
            offset = end;
        }
        assert_eq!(offset, text.len());
        assert_eq!(
            ranges,
            vec![
                (0, 1, Some(expected_bg), false),
                (1, 4, Some(expected_bg), true),
                (4, 5, Some(expected_bg), false),
                (5, 7, None, false),
            ]
        );
        theme::apply(npp_core::config::ThemeMode::Light, false);
    }

    #[test]
    fn entity_background_adapts_for_dark_theme() {
        let _guard = theme::theme_test_lock();
        theme::apply(npp_core::config::ThemeMode::Light, false);
        let text = "&amp;";
        let light_runs = html_line_runs(text, None);
        let light_bg = light_runs
            .iter()
            .find_map(|run| run.background_color)
            .expect("entity background");
        let expected_light: Hsla = rgb(0xFEFDE0).into();
        assert_eq!(light_bg, expected_light);

        theme::apply(npp_core::config::ThemeMode::Dark, false);
        let dark_runs = html_line_runs(text, None);
        let dark_bg = dark_runs
            .iter()
            .find_map(|run| run.background_color)
            .expect("entity background");
        let adapted = theme::adapt_syntax_background_color(0xFEFDE0);
        assert_ne!(adapted, 0xFEFDE0);
        assert_eq!(dark_bg, rgb(adapted).into());

        let channel_sum =
            |color: u32| ((color >> 16) & 0xFF) + ((color >> 8) & 0xFF) + (color & 0xFF);
        assert!(channel_sum(adapted) < channel_sum(0xFEFDE0));
        assert!(channel_sum(adapted) > channel_sum(theme::editor_bg()));
        theme::apply(npp_core::config::ThemeMode::Light, false);
    }

    #[test]
    fn print_syntax_lines_include_token_colors_and_cover_each_line() {
        let _guard = theme::theme_test_lock();
        theme::apply(npp_core::config::ThemeMode::Light, false);
        let lexer = Lexer::for_language(Language::from_name("rust")).expect("rust lexer");
        let style = StyleTable::embedded().lexer("rust");
        let text = "fn main() {\n    let x = 1;\n}\n";
        let styles = SyntaxStyles::new(style, None);
        let lines = build_print_syntax_lines(text, &lexer, &styles, 0);
        assert_eq!(lines.len(), 4);
        let counts: Vec<usize> = lines
            .iter()
            .map(|spans| spans.iter().map(|s| s.chars).sum())
            .collect();
        assert_eq!(counts, vec![11, 14, 1, 0]);
        assert!(lines[0].iter().any(|span| span.color.is_some()));
        assert!(lines[1].iter().any(|span| span.color.is_some()));
        assert!(lines[3].is_empty());
    }

    #[test]
    fn print_syntax_lines_use_embedded_language_styles() {
        let _guard = theme::theme_test_lock();
        theme::apply(npp_core::config::ThemeMode::Light, false);
        let lexer = Lexer::for_language(Language::from_name("html")).expect("html lexer");
        let html = StyleTable::embedded().lexer("html");
        let styles = SyntaxStyles::new(html, None);
        let css_class = StyleTable::embedded()
            .lexer("css")
            .and_then(|style| style.style_by_name("CLASS"))
            .and_then(|style| style.fg_color)
            .expect("css CLASS color");
        let expected_css = theme::adapt_syntax_color(css_class);
        let lines =
            build_print_syntax_lines("<style>.top { color: red; }</style>", &lexer, &styles, 0);
        assert!(
            lines[0].iter().any(|span| span.color == Some(expected_css)),
            "{:?}",
            lines[0]
        );

        let js_keyword = StyleTable::embedded()
            .lexer("javascript")
            .and_then(|style| style.style_by_name("KEYWORD"))
            .and_then(|style| style.fg_color)
            .expect("javascript KEYWORD color");
        let expected_js = theme::adapt_syntax_color(js_keyword);
        let lines = build_print_syntax_lines("<script>const x = 1;</script>", &lexer, &styles, 0);
        assert!(
            lines[0].iter().any(|span| span.color == Some(expected_js)),
            "{:?}",
            lines[0]
        );

        let php_keyword = StyleTable::embedded()
            .lexer("php")
            .and_then(|style| style.style_by_name("KEYWORDS"))
            .and_then(|style| style.fg_color)
            .expect("php KEYWORDS color");
        let expected_php = theme::adapt_syntax_color(php_keyword);
        let lines = build_print_syntax_lines("<p><?php echo $x; ?></p>", &lexer, &styles, 0);
        assert!(
            lines[0].iter().any(|span| span.color == Some(expected_php)),
            "{:?}",
            lines[0]
        );
        let php_question = StyleTable::embedded()
            .lexer("php")
            .and_then(|style| style.style_by_name("QUESTION MARK"))
            .and_then(|style| style.fg_color)
            .expect("php QUESTION MARK color");
        let expected_question = theme::adapt_syntax_color(php_question);
        assert!(
            lines[0]
                .iter()
                .any(|span| span.color == Some(expected_question)),
            "{:?}",
            lines[0]
        );
    }

    #[test]
    fn print_syntax_lines_include_explicit_token_backgrounds() {
        let _guard = theme::theme_test_lock();
        theme::apply(npp_core::config::ThemeMode::Light, false);
        let lexer = Lexer::for_language(Language::from_name("html")).expect("html lexer");
        let html = StyleTable::embedded().lexer("html");
        let styles = SyntaxStyles::new(html, None);
        let lines = build_print_syntax_lines("<p>&amp;</p>", &lexer, &styles, 0);
        let entity = html
            .and_then(|table| table.style_for_kind(npp_core::TokenKind::Entity))
            .expect("html ENTITY style");
        let expected_fg =
            theme::adapt_syntax_color_on_background(entity.fg_color.expect("ENTITY fg"));
        let span = lines[0]
            .iter()
            .find(|span| span.background == Some(0xFEFDE0))
            .expect("ENTITY background span");
        assert_eq!(span.chars, 5);
        assert_eq!(span.color, Some(expected_fg));
        assert!(
            lines[0]
                .iter()
                .filter(|span| span.background.is_some())
                .all(|span| span.background == Some(0xFEFDE0)),
            "{:?}",
            lines[0]
        );
    }

    #[test]
    fn print_option_three_keeps_plain_foreground_for_background_tokens() {
        let _guard = theme::theme_test_lock();
        theme::apply(npp_core::config::ThemeMode::Dark, false);
        let lexer = Lexer::for_language(Language::from_name("html")).expect("html lexer");
        let html = StyleTable::embedded().lexer("html");
        let styles = SyntaxStyles::new(html, None);
        let entity = html
            .and_then(|table| table.style_for_kind(npp_core::TokenKind::Entity))
            .expect("html ENTITY style");
        let raw_fg = entity.fg_color.expect("ENTITY fg");
        let expected_plain = theme::adapt_syntax_color(raw_fg);
        let expected_on_bg = theme::adapt_syntax_color_on_background(raw_fg);
        let expected_bg = theme::adapt_syntax_background_color(0xFEFDE0);

        let lines = build_print_syntax_lines("<p>&amp;</p>", &lexer, &styles, 3);
        let span3 = lines[0]
            .iter()
            .find(|span| span.chars == 5)
            .expect("ENTITY span for printOption 3");
        assert_eq!(span3.background, None);
        assert_eq!(span3.color, Some(expected_plain));
        assert_ne!(expected_plain, expected_on_bg);

        let lines = build_print_syntax_lines("<p>&amp;</p>", &lexer, &styles, 0);
        let span0 = lines[0]
            .iter()
            .find(|span| span.chars == 5)
            .expect("ENTITY span for printOption 0");
        assert_eq!(span0.background, Some(expected_bg));
        assert_eq!(span0.color, Some(expected_on_bg));
        theme::apply(npp_core::config::ThemeMode::Light, false);
    }

    #[test]
    fn print_syntax_lines_use_latex_optional_argument_lookahead() {
        let _guard = theme::theme_test_lock();
        theme::apply(npp_core::config::ThemeMode::Light, false);
        let lexer = Lexer::for_language(Language::from_name("latex")).expect("latex lexer");
        let style = StyleTable::embedded().lexer("latex");
        let styles = SyntaxStyles::new(style, None);
        let optional_color = style
            .and_then(|style| style.style_by_name("COMMAND OPTIONAL ARGUMENT"))
            .and_then(|style| style.fg_color)
            .map(theme::adapt_syntax_color)
            .expect("latex optional argument color");
        let lines = build_print_syntax_lines("\\cmd\n[opt]", &lexer, &styles, 0);
        assert!(
            lines[1]
                .iter()
                .any(|span| span.color == Some(optional_color)),
            "{:?}",
            lines[1]
        );
        let lines = build_print_syntax_lines("\\cmd[\nbad#]", &lexer, &styles, 0);
        assert!(
            lines
                .iter()
                .flatten()
                .all(|span| span.color != Some(optional_color)),
            "{lines:?}"
        );
        theme::apply(npp_core::config::ThemeMode::Light, false);
    }

    #[test]
    fn lex_cache_rewinds_lookahead_dependents() {
        assert_eq!(lex_cache_keep_line(5, 3, &[]), 3);
        assert_eq!(lex_cache_keep_line(2, 5, &[]), 2);
        assert_eq!(lex_cache_keep_line(5, 4, &[(2, 4), (0, 1)]), 2);
        assert_eq!(lex_cache_keep_line(5, 4, &[(2, 3), (0, 1)]), 4);
        assert_eq!(lex_cache_keep_line(5, 4, &[(1, 4), (2, 4)]), 1);
    }

    #[test]
    fn lex_cache_rewinds_yaml_lookahead_dependents() {
        use npp_core::TokenKind;
        let mut state =
            EditorState::from_document(npp_core::Document::from_text("[a,\n b,\n c]: value"));
        state.set_language_by_name("yaml");
        let language = state.language();
        let mut lex = LexCache::default();
        let mut initial_line0 = Vec::new();
        for line in 0..3 {
            let tokens = lex_tokens_for_line(&state, &mut lex, language, 0, None, true, line);
            if line == 0 {
                initial_line0 = tokens;
            }
        }
        // The block-level flow sequence start consults the closing line to
        // decide whether it is a mapping key; the YAML lookahead span must be
        // recorded alongside LaTeX lookahead.
        assert_eq!(lex.lookahead_deps, vec![(0, 2)]);
        assert!(
            initial_line0
                .iter()
                .any(|token| token.kind == TokenKind::Identifier),
            "{initial_line0:?}"
        );

        // Removing the key separator changes line 0's key/value decision via
        // lookahead into line 2, so the effective range must rewind to line 0.
        let (line_start, line_end) = state.line_char_range(2).expect("line 2");
        state.replace_chars(line_start + 3, line_end, "");
        assert_eq!((state.change_line(), state.change_end_line()), (2, 2));
        let effective =
            lex_cache_effective_change_range(&state, &mut lex, language, 0, None, true, 2..=2);
        assert_eq!(effective, 0..=2);
        let new_line0 = lex_tokens_for_line(&state, &mut lex, language, 0, None, true, 0);
        assert!(
            new_line0
                .iter()
                .any(|token| token.kind == TokenKind::String),
            "{new_line0:?}"
        );
    }

    #[test]
    fn lex_cache_extends_change_range_for_downstream_lexer_state() {
        use npp_core::TokenKind;
        let mut state =
            EditorState::from_document(npp_core::Document::from_text("/*\ninside\n*/\noutside"));
        state.set_language_by_name("cpp");
        let language = state.language();
        let mut lex = LexCache::default();
        let mut initial_line3 = Vec::new();
        for line in 0..4 {
            let tokens = lex_tokens_for_line(&state, &mut lex, language, 0, None, true, line);
            if line == 3 {
                initial_line3 = tokens;
            }
        }
        assert!(
            initial_line3
                .iter()
                .all(|token| token.kind != TokenKind::Comment),
            "{initial_line3:?}"
        );

        // Removing the closing `*/` leaves the block comment open, changing
        // line 3's tokens even though only line 2's text changed.
        let (line_start, line_end) = state.line_char_range(2).expect("line 2");
        state.replace_chars(line_start, line_end, "");
        assert_eq!((state.change_line(), state.change_end_line()), (2, 2));
        let effective =
            lex_cache_effective_change_range(&state, &mut lex, language, 0, None, true, 2..=2);
        assert_eq!(effective, 2..=3);
        let new_line3 = lex_tokens_for_line(&state, &mut lex, language, 0, None, true, 3);
        assert!(
            new_line3
                .iter()
                .any(|token| token.kind == TokenKind::Comment),
            "{new_line3:?}"
        );
    }

    fn assert_lex_cache_matches_fresh_tokens(
        state: &EditorState,
        lex: &mut LexCache,
        language: npp_core::Language,
    ) {
        let mut fresh = LexCache::default();
        for line in 0..state.line_count() {
            let cached = lex_tokens_for_line(state, lex, language, 0, None, true, line);
            let expected = lex_tokens_for_line(state, &mut fresh, language, 0, None, true, line);
            assert_eq!(cached, expected, "line {line}");
        }
    }

    #[test]
    fn lex_cache_line_insertion_does_not_reuse_shifted_states() {
        use npp_core::TokenKind;
        let mut state =
            EditorState::from_document(npp_core::Document::from_text("a\nb\n/*\nx\n*/\ny"));
        state.set_language_by_name("cpp");
        let language = state.language();
        let mut lex = LexCache::default();
        for line in 0..state.line_count() {
            lex_tokens_for_line(&state, &mut lex, language, 0, None, true, line);
        }
        assert_eq!(lex.line_count, 6);
        assert_eq!(lex.states.len(), 6);

        let (_, line0_end) = state.line_char_range(0).expect("line 0");
        state.replace_chars(line0_end, line0_end, "\n");
        assert_eq!((state.change_line(), state.change_end_line()), (0, 1));
        assert_eq!(state.line_count(), 7);

        let effective =
            lex_cache_effective_change_range(&state, &mut lex, language, 0, None, true, 0..=1);
        assert_eq!(effective, 0..=6);
        assert_eq!(lex.changed_lines, Some(0..=6));
        assert_eq!(lex.line_count, 7);
        assert_lex_cache_matches_fresh_tokens(&state, &mut lex, language);

        // The closing `*/` on shifted line 5 is still inside the block comment,
        // while line 6 is outside it.
        let line5 = lex_tokens_for_line(&state, &mut lex, language, 0, None, true, 5);
        assert!(
            line5.iter().all(|token| token.kind == TokenKind::Comment),
            "{line5:?}"
        );
        let line6 = lex_tokens_for_line(&state, &mut lex, language, 0, None, true, 6);
        assert!(
            line6.iter().all(|token| token.kind != TokenKind::Comment),
            "{line6:?}"
        );
    }

    #[test]
    fn lex_cache_line_deletion_does_not_reuse_shifted_states() {
        use npp_core::TokenKind;
        let mut state =
            EditorState::from_document(npp_core::Document::from_text("a\nb\n/*\nx\n*/\ny"));
        state.set_language_by_name("cpp");
        let language = state.language();
        let mut lex = LexCache::default();
        for line in 0..state.line_count() {
            lex_tokens_for_line(&state, &mut lex, language, 0, None, true, line);
        }
        assert_eq!(lex.line_count, 6);

        // Delete line 0 (`a\n`), removing a line from the default-state prefix
        // so a stale state comparison would match on the following line.
        let (line0_start, _) = state.line_char_range(0).expect("line 0");
        let (line1_start, _) = state.line_char_range(1).expect("line 1");
        state.replace_chars(line0_start, line1_start, "");
        assert_eq!((state.change_line(), state.change_end_line()), (0, 0));
        assert_eq!(state.line_count(), 5);

        let effective =
            lex_cache_effective_change_range(&state, &mut lex, language, 0, None, true, 0..=0);
        assert_eq!(effective, 0..=4);
        assert_eq!(lex.changed_lines, Some(0..=4));
        assert_eq!(lex.line_count, 5);
        assert_lex_cache_matches_fresh_tokens(&state, &mut lex, language);

        // Line 2 (`x`) must still be coloured as block-comment content.
        let line2 = lex_tokens_for_line(&state, &mut lex, language, 0, None, true, 2);
        assert!(
            line2.iter().all(|token| token.kind == TokenKind::Comment),
            "{line2:?}"
        );
    }

    #[test]
    fn lex_cache_same_line_count_still_reuses_matching_states() {
        let mut state = EditorState::from_document(npp_core::Document::from_text("ab\ncd\nef"));
        state.set_language_by_name("cpp");
        let language = state.language();
        let mut lex = LexCache::default();
        for line in 0..state.line_count() {
            lex_tokens_for_line(&state, &mut lex, language, 0, None, true, line);
        }
        assert_eq!(lex.line_count, 3);

        let (line0_start, line0_end) = state.line_char_range(0).expect("line 0");
        state.replace_chars(line0_start, line0_end, "xy");
        assert_eq!((state.change_line(), state.change_end_line()), (0, 0));
        assert_eq!(state.line_count(), 3);

        let effective =
            lex_cache_effective_change_range(&state, &mut lex, language, 0, None, true, 0..=0);
        assert_eq!(effective, 0..=0);
        assert_eq!(lex.changed_lines, Some(0..=0));
        assert_lex_cache_matches_fresh_tokens(&state, &mut lex, language);
    }

    struct BoldWidthSource {
        normal: f32,
        bold: f32,
    }

    impl GraphemeWidthSource for BoldWidthSource {
        fn grapheme_width(&mut self, _grapheme: &str) -> f32 {
            self.normal
        }

        fn styled_grapheme_width(&mut self, _grapheme: &str, style: GlyphStyle) -> f32 {
            if style.bold { self.bold } else { self.normal }
        }
    }

    #[test]
    fn edit_propagating_lex_state_updates_width_and_wrap_caches() {
        let _guard = theme::theme_test_lock();
        theme::apply(npp_core::config::ThemeMode::Light, false);
        use npp_core::{StyleOverride, TokenKind, UserStyles};
        let mut state =
            EditorState::from_document(npp_core::Document::from_text("/*\ninside\n*/\noutside"));
        state.set_language_by_name("cpp");
        let language = state.language();
        let tab_width = state.tab_width();
        let line_count = state.line_count();
        let cpp_table = StyleTable::embedded()
            .lexer("cpp")
            .expect("cpp styles")
            .clone();
        let comment_style = cpp_table
            .style_for_kind(TokenKind::Comment)
            .expect("comment style")
            .name
            .clone();
        let mut overrides_map = std::collections::HashMap::new();
        overrides_map.insert(
            comment_style,
            StyleOverride {
                font_style: Some(1),
                ..Default::default()
            },
        );
        let mut user_styles = UserStyles::new();
        user_styles.insert("cpp".to_string(), overrides_map);
        let mut lexer_style = cpp_table;
        lexer_style.apply_overrides(&user_styles["cpp"]);
        let styles = SyntaxStyles::new(Some(&lexer_style), None);
        let mut lex = LexCache::default();
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = BoldWidthSource {
            normal: 8.0,
            bold: 12.0,
        };
        let measure = |state: &EditorState,
                       line: usize,
                       lex: &mut LexCache,
                       metrics: &mut TextMetrics,
                       source: &mut BoldWidthSource|
         -> (f32, Vec<(usize, usize)>) {
            let text = state.line(line).unwrap_or_default();
            let tokens = lex_tokens_for_line(state, lex, language, 0, None, true, line);
            let line_start = state.line_char_range(line).map(|(s, _)| s).unwrap_or(0);
            let spans = style_spans_from_tokens(&text, &tokens, &styles, None, line_start);
            let width = metrics.measure_line_styled(&text, tab_width, &spans, source);
            let rows = metrics.wrap_line_styled(&text, 60.0, tab_width, &spans, source);
            (width, rows)
        };

        let mut width_cache = LineWidthCache::new(
            LineWidthKey::new(state.version(), "TestFont", 14.0, tab_width, 0),
            line_count,
            |line| measure(&state, line, &mut lex, &mut metrics, &mut source).0,
        );
        approx(width_cache.widths[3], 56.0);
        let mut rows = Vec::new();
        let mut line_start = Vec::with_capacity(line_count + 1);
        for line in 0..line_count {
            line_start.push(rows.len());
            let (_, line_rows) = measure(&state, line, &mut lex, &mut metrics, &mut source);
            for (start, end) in line_rows {
                rows.push((line, start, end));
            }
        }
        line_start.push(rows.len());
        let mut wrap_cache = WrapCache {
            key: WrapKey::new(
                state.version(),
                60.0,
                "TestFont",
                14.0,
                tab_width,
                true,
                0,
                0,
            ),
            rows,
            line_start,
        };
        assert_eq!(wrap_cache.line_rows(3).len(), 1);

        let (line_start_char, line_end_char) = state.line_char_range(2).expect("line 2");
        state.replace_chars(line_start_char, line_end_char, "");
        assert_eq!((state.change_line(), state.change_end_line()), (2, 2));
        let effective =
            lex_cache_effective_change_range(&state, &mut lex, language, 0, None, true, 2..=2);
        assert_eq!(effective, 2..=3);

        let width_key = LineWidthKey::new(state.version(), "TestFont", 14.0, tab_width, 0);
        assert!(can_incrementally_update_line_widths(
            &width_cache,
            &width_key,
            line_count
        ));
        width_cache.update_range(*effective.start()..*effective.end() + 1, |line| {
            measure(&state, line, &mut lex, &mut metrics, &mut source).0
        });
        width_cache.key = width_key;
        approx(width_cache.widths[3], 84.0);

        let wrap_key = WrapKey::new(
            state.version(),
            60.0,
            "TestFont",
            14.0,
            tab_width,
            true,
            0,
            0,
        );
        assert!(can_incrementally_update_wrap_cache(
            &wrap_cache,
            &wrap_key,
            line_count,
            &effective
        ));
        let mut requested = Vec::new();
        assert!(wrap_cache.update_lines(wrap_key, effective, |line| {
            requested.push(line);
            measure(&state, line, &mut lex, &mut metrics, &mut source).1
        }));
        assert_eq!(requested, vec![2, 3]);
        assert!(wrap_cache.line_rows(3).len() > 1);
        theme::apply(npp_core::config::ThemeMode::Light, false);
    }

    #[test]
    fn folder_styles_produce_distinct_markers() {
        use npp_core::config::FolderStyle;
        assert_eq!(fold_marker_glyph(FolderStyle::None, false), None);
        assert_eq!(fold_marker_glyph(FolderStyle::None, true), None);
        assert_eq!(fold_marker_glyph(FolderStyle::Simple, false), Some("-"));
        assert_eq!(fold_marker_glyph(FolderStyle::Simple, true), Some("+"));
        assert_ne!(
            fold_marker_glyph(FolderStyle::Box, false),
            fold_marker_glyph(FolderStyle::Arrow, false)
        );
        assert_ne!(
            fold_marker_glyph(FolderStyle::Circle, false),
            fold_marker_glyph(FolderStyle::Box, false)
        );
    }

    #[test]
    fn remove_marks_in_range_clips_and_preserves_order() {
        let marks = [(0, 4), (5, 10), (12, 18)];
        assert_eq!(remove_marks_in_range(&marks, 0, 20), Vec::new());
        assert_eq!(remove_marks_in_range(&marks, 3, 14), vec![(0, 3), (14, 18)]);
        assert_eq!(remove_marks_in_range(&marks, 4, 12), vec![(0, 4), (12, 18)]);
        assert_eq!(remove_marks_in_range(&marks, 6, 6), marks.to_vec());
    }

    #[test]
    fn effective_tab_width_prefers_language_indent_and_invalidates_keys() {
        use npp_core::config::{Config, LanguageIndent};

        let mut config = Config {
            tab_width: 8,
            ..Config::default()
        };
        config.language_indents.insert(
            "cpp".to_string(),
            LanguageIndent {
                tab_width: 2,
                use_spaces: false,
                inherit_global: false,
            },
        );
        let mut state = EditorState::from_document(npp_core::Document::from_text("a\tb\ncd\tef"));
        state.set_language_by_name("cpp");
        let (tab_width, _) = config.indentation_for(state.language().name());
        state.set_tab_width(tab_width);
        assert_eq!(state.tab_width(), 2);

        let cpp_key = WrapKey::new(
            state.version(),
            80.0,
            "TestFont",
            14.0,
            state.tab_width(),
            true,
            0,
            0,
        );
        // A document with the same version/font/layout but a global tab width
        // must not reuse the language-specific layout.
        let global_key = WrapKey::new(
            state.version(),
            80.0,
            "TestFont",
            14.0,
            config.tab_width,
            true,
            0,
            0,
        );
        assert_ne!(cpp_key, global_key);
        assert!(!cpp_key.same_layout(&global_key));

        // Languages without an override/model default inherit the global width.
        state.set_language_by_name("rust");
        let (tab_width, _) = config.indentation_for(state.language().name());
        state.set_tab_width(tab_width);
        assert_eq!(state.tab_width(), 8);
        let rust_key = WrapKey::new(
            state.version(),
            80.0,
            "TestFont",
            14.0,
            state.tab_width(),
            true,
            0,
            0,
        );
        assert_ne!(rust_key, cpp_key);
        assert!(!rust_key.same_layout(&cpp_key));

        // The same wrap/caret measurements follow the document tab width.
        let mut metrics = TextMetrics::new(10.0, 10.0);
        let mut source = FixedWidthSource(10.0);
        let cpp_x = metrics.caret_geometry("a\tb", 2, 2, &mut source).0;
        let global_x = metrics.caret_geometry("a\tb", 2, 8, &mut source).0;
        approx(cpp_x, 20.0);
        approx(global_x, 80.0);
        assert_ne!(cpp_x, global_x);
    }

    struct FixedWidthSource(f32);

    impl GraphemeWidthSource for FixedWidthSource {
        fn grapheme_width(&mut self, _grapheme: &str) -> f32 {
            self.0
        }
    }

    fn approx(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.001,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn style_spans_follow_token_emphasis_and_merge_adjacent_runs() {
        let _guard = theme::theme_test_lock();
        theme::apply(npp_core::config::ThemeMode::Light, false);
        use npp_core::{Embedded, TokenKind};
        let xml = r#"<NotepadPlus><UserLang name="Mini" ext="mn">
            <Styles>
                <WordsStyle name="DEFAULT" fgColor="000000" fontStyle="0" />
                <WordsStyle name="KEYWORDS1" fgColor="0000FF" fontStyle="3" />
                <WordsStyle name="LINE COMMENTS" fgColor="008000" fontStyle="2" />
            </Styles>
        </UserLang></NotepadPlus>"#;
        let defs = npp_core::udl::UdlDef::parse(xml);
        let lexer = LexerStyle::from_udl(&defs[0]);
        let styles = SyntaxStyles::new(Some(&lexer), None);
        assert_eq!(
            styles.emphasis(TokenKind::Keyword, Embedded::None),
            (true, true)
        );
        assert_eq!(
            styles.emphasis(TokenKind::Default, Embedded::None),
            (false, false)
        );
        assert_eq!(
            styles.emphasis(TokenKind::CommentLine, Embedded::None),
            (false, true)
        );

        let text = "ab cd";
        let tokens = vec![
            Token {
                start: 0,
                end: 2,
                kind: TokenKind::Keyword,
                embedded: Embedded::None,
            },
            Token {
                start: 3,
                end: 5,
                kind: TokenKind::CommentLine,
                embedded: Embedded::None,
            },
        ];
        let spans = style_spans_from_tokens(text, &tokens, &styles, None, 0);
        assert_eq!(
            spans,
            vec![
                StyleSpan {
                    start: 0,
                    end: 2,
                    style: GlyphStyle {
                        bold: true,
                        italic: true,
                    },
                    run: RunKey {
                        color: 0x0000FF,
                        background: None,
                        underline: false,
                    },
                },
                StyleSpan {
                    start: 2,
                    end: 3,
                    style: GlyphStyle::NORMAL,
                    run: RunKey {
                        color: theme::editor_fg(),
                        background: None,
                        underline: false,
                    },
                },
                StyleSpan {
                    start: 3,
                    end: 5,
                    style: GlyphStyle {
                        bold: false,
                        italic: true,
                    },
                    run: RunKey {
                        color: 0x008000,
                        background: None,
                        underline: false,
                    },
                },
            ]
        );

        // Adjacent tokens with the same emphasis merge into one span.
        let tokens = vec![
            Token {
                start: 0,
                end: 3,
                kind: TokenKind::Keyword,
                embedded: Embedded::None,
            },
            Token {
                start: 3,
                end: 6,
                kind: TokenKind::Keyword,
                embedded: Embedded::None,
            },
        ];
        assert_eq!(
            style_spans_from_tokens("abcdef", &tokens, &styles, None, 0),
            vec![StyleSpan {
                start: 0,
                end: 6,
                style: GlyphStyle {
                    bold: true,
                    italic: true,
                },
                run: RunKey {
                    color: 0x0000FF,
                    background: None,
                    underline: false,
                },
            }]
        );
        theme::apply(npp_core::config::ThemeMode::Light, false);
    }

    fn run_end_bytes(runs: &[TextRun]) -> Vec<usize> {
        let mut end = 0usize;
        runs.iter()
            .map(|run| {
                end += run.len;
                end
            })
            .collect()
    }

    #[test]
    fn paint_run_boundaries_match_measured_spans_for_colour_background_and_underline() {
        let _guard = theme::theme_test_lock();
        theme::apply(npp_core::config::ThemeMode::Light, false);
        use npp_core::{Embedded, TokenKind};
        let font = editor_font("monospace");
        let default_color: Hsla = rgb(theme::editor_fg()).into();

        // Same bold emphasis, different foreground colours: both paint runs
        // and measured spans split at the colour boundary.
        let xml = r#"<NotepadPlus><UserLang name="Mini" ext="mn">
            <Styles>
                <WordsStyle name="DEFAULT" fgColor="000000" fontStyle="0" />
                <WordsStyle name="KEYWORDS1" fgColor="0000FF" fontStyle="1" />
                <WordsStyle name="LINE COMMENTS" fgColor="FF0000" fontStyle="1" />
            </Styles>
        </UserLang></NotepadPlus>"#;
        let defs = npp_core::udl::UdlDef::parse(xml);
        let lexer = LexerStyle::from_udl(&defs[0]);
        let styles = SyntaxStyles::new(Some(&lexer), None);
        let text = "abcd";
        let tokens = vec![
            Token {
                start: 0,
                end: 2,
                kind: TokenKind::Keyword,
                embedded: Embedded::None,
            },
            Token {
                start: 2,
                end: 4,
                kind: TokenKind::CommentLine,
                embedded: Embedded::None,
            },
        ];
        let spans = style_spans_from_tokens(text, &tokens, &styles, None, 0);
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].style, spans[1].style);
        assert!(spans[0].style.bold);
        assert_ne!(spans[0].run.color, spans[1].run.color);
        let span_ends: Vec<usize> = spans
            .iter()
            .map(|span| byte_index_of_char(text, span.end))
            .collect();
        let runs = build_line_runs(text, &tokens, &styles, None, 0, &font, default_color);
        assert_eq!(run_end_bytes(&runs), span_ends);
        assert_ne!(runs[0].color, runs[1].color);

        // Same foreground and emphasis, different explicit background.
        let xml = r#"<NotepadPlus><UserLang name="Mini" ext="mn">
            <Styles>
                <WordsStyle name="DEFAULT" fgColor="000000" bgColor="111111" fontStyle="0" />
                <WordsStyle name="KEYWORDS1" fgColor="0000FF" fontStyle="1" />
                <WordsStyle name="LINE COMMENTS" fgColor="0000FF" bgColor="EEEEEE" fontStyle="1" />
            </Styles>
        </UserLang></NotepadPlus>"#;
        let defs = npp_core::udl::UdlDef::parse(xml);
        let lexer = LexerStyle::from_udl(&defs[0]);
        let styles = SyntaxStyles::new(Some(&lexer), None);
        let spans = style_spans_from_tokens(text, &tokens, &styles, None, 0);
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].run.color, spans[1].run.color);
        assert_eq!(spans[0].run.background, None);
        assert_eq!(spans[1].run.background, Some(0xEEEEEE));
        let span_ends: Vec<usize> = spans
            .iter()
            .map(|span| byte_index_of_char(text, span.end))
            .collect();
        let runs = build_line_runs(text, &tokens, &styles, None, 0, &font, default_color);
        assert_eq!(run_end_bytes(&runs), span_ends);
        assert_eq!(runs[0].background_color, None);
        assert!(runs[1].background_color.is_some());

        // The IME marked range turns into underlined runs and splits spans.
        let tokens = vec![Token {
            start: 0,
            end: 4,
            kind: TokenKind::Keyword,
            embedded: Embedded::None,
        }];
        let marked = 1..3;
        let spans = style_spans_from_tokens(text, &tokens, &styles, Some(&marked), 0);
        assert_eq!(spans.len(), 3);
        assert_eq!(
            spans
                .iter()
                .map(|span| (span.start, span.end, span.run.underline))
                .collect::<Vec<_>>(),
            vec![(0, 1, false), (1, 3, true), (3, 4, false)]
        );
        // A line-start offset shifts the marked range into line-relative coords.
        let shifted = style_spans_from_tokens(text, &tokens, &styles, Some(&(101..103)), 100);
        assert_eq!(shifted, spans);
        let span_ends: Vec<usize> = spans
            .iter()
            .map(|span| byte_index_of_char(text, span.end))
            .collect();
        let runs = build_line_runs(
            text,
            &tokens,
            &styles,
            Some(&marked),
            0,
            &font,
            default_color,
        );
        assert_eq!(run_end_bytes(&runs), span_ends);
        assert_eq!(runs.len(), 3);
        assert!(runs[1].underline.is_some());
        assert!(runs[0].underline.is_none());
        theme::apply(npp_core::config::ThemeMode::Light, false);
    }

    #[test]
    fn styled_tab_paint_and_measurement_share_style_and_advance() {
        let _guard = theme::theme_test_lock();
        theme::apply(npp_core::config::ThemeMode::Light, false);
        use npp_core::{Embedded, TokenKind};

        let xml = r#"<NotepadPlus><UserLang name="Mini" ext="mn">
            <Styles>
                <WordsStyle name="DEFAULT" fgColor="000000" fontStyle="0" />
                <WordsStyle name="KEYWORDS1" fgColor="0000FF" fontStyle="1" />
            </Styles>
        </UserLang></NotepadPlus>"#;
        let defs = npp_core::udl::UdlDef::parse(xml);
        let lexer = LexerStyle::from_udl(&defs[0]);
        let styles = SyntaxStyles::new(Some(&lexer), None);

        // Paint and measurement are built from the same resolved runs.
        let text = "ab\tcd";
        let tokens = vec![Token {
            start: 0,
            end: 3,
            kind: TokenKind::Keyword,
            embedded: Embedded::None,
        }];
        let font = editor_font("monospace");
        let default_color: Hsla = rgb(theme::editor_fg()).into();
        let (runs, spans) =
            build_line_runs_and_spans(text, &tokens, &styles, None, 0, &font, default_color);
        let span_ends: Vec<usize> = spans
            .iter()
            .map(|span| byte_index_of_char(text, span.end))
            .collect();
        assert_eq!(run_end_bytes(&runs), span_ends);
        let tab_byte = 2usize;
        let tab_run = runs
            .iter()
            .scan(0usize, |pos, run| {
                let start = *pos;
                *pos += run.len;
                Some((start, *pos, run))
            })
            .find(|(start, end, _)| (*start..*end).contains(&tab_byte))
            .map(|(_, _, run)| run)
            .expect("run covering the tab");
        let bold = GlyphStyle {
            bold: true,
            italic: false,
        };
        assert_eq!(glyph_style_at(&spans, 2), bold);
        assert_eq!(tab_run.font.weight, styled_editor_font(&font, bold).weight);

        struct EmphasisSource {
            normal: f32,
            bold: f32,
        }
        impl GraphemeWidthSource for EmphasisSource {
            fn grapheme_width(&mut self, _grapheme: &str) -> f32 {
                self.normal
            }
            fn styled_grapheme_width(&mut self, _grapheme: &str, style: GlyphStyle) -> f32 {
                if style.bold { self.bold } else { self.normal }
            }
        }
        let mut source = EmphasisSource {
            normal: 8.0,
            bold: 12.0,
        };
        let mut metrics = TextMetrics::new(8.0, 8.0);
        metrics.preload_styled_spaces(&mut source);

        // Bold "ab" (24px), bold tab space 12px => 4-column stop 48px, so the
        // tab advances 24px; normal "cd" is 16px. Total 64px.
        approx(
            metrics.measure_line_styled(text, 4, &spans, &mut source),
            64.0,
        );
        let paint_advance = row_tab_advance_px(24.0, 2, &spans, &metrics, 4);
        approx(paint_advance, 24.0);
        approx(24.0 + paint_advance + 16.0, 64.0);
        let (x, advance) = metrics.caret_geometry_styled(text, 3, 4, &spans, &mut source);
        approx(x, 48.0);
        approx(advance, 8.0);

        // A bold token ending before the tab leaves the tab at normal style in
        // both the paint runs and the measured spans.
        let tokens = vec![Token {
            start: 0,
            end: 2,
            kind: TokenKind::Keyword,
            embedded: Embedded::None,
        }];
        let (runs, spans) =
            build_line_runs_and_spans(text, &tokens, &styles, None, 0, &font, default_color);
        let tab_run = runs
            .iter()
            .scan(0usize, |pos, run| {
                let start = *pos;
                *pos += run.len;
                Some((start, *pos, run))
            })
            .find(|(start, end, _)| (*start..*end).contains(&tab_byte))
            .map(|(_, _, run)| run)
            .expect("run covering the tab");
        assert_eq!(glyph_style_at(&spans, 2), GlyphStyle::NORMAL);
        assert_eq!(tab_run.font.weight, font.weight);
        approx(
            metrics.measure_line_styled(text, 4, &spans, &mut source),
            48.0,
        );
        approx(row_tab_advance_px(24.0, 2, &spans, &metrics, 4), 8.0);
        theme::apply(npp_core::config::ThemeMode::Light, false);
    }

    #[test]
    fn style_revision_tracks_theme_and_ime_mark_for_cache_invalidation() {
        use npp_core::Language;
        let lang = Language::plain();
        assert!(!style_revision_changed(
            Some(lang),
            0,
            Some(false),
            None,
            lang,
            0,
            false,
            None,
        ));
        // Language, UDL revision, theme palette and IME marked range all
        // invalidate cached measured paint runs.
        assert!(style_revision_changed(
            Some(lang),
            0,
            Some(false),
            None,
            Language::from_name("rust"),
            0,
            false,
            None,
        ));
        assert!(style_revision_changed(
            Some(lang),
            0,
            Some(false),
            None,
            lang,
            1,
            false,
            None,
        ));
        assert!(style_revision_changed(
            Some(lang),
            0,
            Some(false),
            None,
            lang,
            0,
            true,
            None,
        ));
        assert!(style_revision_changed(
            Some(lang),
            0,
            Some(false),
            None,
            lang,
            0,
            false,
            Some(&(1..3)),
        ));
        assert!(style_revision_changed(
            Some(lang),
            0,
            Some(false),
            Some(&(1..3)),
            lang,
            0,
            false,
            Some(&(1..4)),
        ));
        assert!(!style_revision_changed(
            Some(lang),
            0,
            Some(false),
            Some(&(1..3)),
            lang,
            0,
            false,
            Some(&(1..3)),
        ));
    }

    #[test]
    fn wrap_cache_maps_columns_and_handles_continuation_rows() {
        let cache = WrapCache {
            key: WrapKey::new(1, 80.0, "TestFont", 14.0, 4, true, 0, 0),
            rows: vec![(0, 0, 4), (0, 4, 8), (1, 0, usize::MAX)],
            line_start: vec![0, 2, 3],
        };
        // A caret at a wrapped row boundary belongs to the row ending there.
        assert_eq!(cache.row_for_col(0, 0), Some(0));
        assert_eq!(cache.row_for_col(0, 4), Some(0));
        assert_eq!(cache.row_for_col(0, 5), Some(1));
        assert_eq!(cache.row_for_col(0, 8), Some(1));
        // Unwrapped sentinel row covers the whole line.
        assert_eq!(cache.row_for_col(1, 0), Some(2));
        assert_eq!(cache.row_for_col(1, 99), Some(2));
        // Hidden lines have no rows and resolve to None.
        let folded = WrapCache {
            key: WrapKey::new(1, 80.0, "TestFont", 14.0, 4, true, 0, 0),
            rows: vec![(1, 0, 3)],
            line_start: vec![0, 0, 1],
        };
        assert_eq!(folded.line_rows(0), 0..0);
        assert_eq!(folded.row_for_col(0, 1), None);
        assert_eq!(folded.line_rows(1), 0..1);
    }

    fn cache_with_line_rows(key: WrapKey, line_rows: &[&[(usize, usize)]]) -> WrapCache {
        let mut rows = Vec::new();
        let mut line_start = Vec::with_capacity(line_rows.len() + 1);
        for (line, ranges) in line_rows.iter().enumerate() {
            line_start.push(rows.len());
            for &(start, end) in *ranges {
                rows.push((line, start, end));
            }
        }
        line_start.push(rows.len());
        WrapCache {
            key,
            rows,
            line_start,
        }
    }

    #[test]
    fn incremental_wrap_update_requires_single_same_layout_edit() {
        let key = WrapKey::new(5, 80.0, "TestFont", 14.0, 4, true, 0, 0);
        let cache = cache_with_line_rows(key, &[&[(0, 4), (4, 8)], &[(0, 2)], &[(0, usize::MAX)]]);
        let next = WrapKey::new(6, 80.0, "TestFont", 14.0, 4, true, 0, 0);
        assert_eq!(
            incremental_wrap_change_range(&cache, &next, 3, 1, 1),
            Some(1..=1)
        );
        assert_eq!(
            incremental_wrap_change_range(&cache, &next, 3, 0, 2),
            Some(0..=2)
        );
        // Malformed or out-of-bounds change ranges fall back.
        assert_eq!(incremental_wrap_change_range(&cache, &next, 3, 2, 1), None);
        assert_eq!(incremental_wrap_change_range(&cache, &next, 3, 1, 3), None);
        assert_eq!(incremental_wrap_change_range(&cache, &next, 0, 0, 0), None);
        // Version jumps (macro playback, batched undo/redo) fall back.
        assert_eq!(
            incremental_wrap_change_range(
                &cache,
                &WrapKey::new(7, 80.0, "TestFont", 14.0, 4, true, 0, 0),
                3,
                1,
                1,
            ),
            None
        );
        // Layout changes fall back: width, font, size/zoom, tab, wrap, fold.
        for layout_key in [
            WrapKey::new(6, 90.0, "TestFont", 14.0, 4, true, 0, 0),
            WrapKey::new(6, 80.0, "OtherFont", 14.0, 4, true, 0, 0),
            WrapKey::new(6, 80.0, "TestFont", 16.0, 4, true, 0, 0),
            WrapKey::new(6, 80.0, "TestFont", 14.0, 8, true, 0, 0),
            WrapKey::new(6, 80.0, "TestFont", 14.0, 4, false, 0, 0),
            WrapKey::new(6, 80.0, "TestFont", 14.0, 4, true, 1, 0),
            WrapKey::new(6, 80.0, "TestFont", 14.0, 4, true, 0, 1),
        ] {
            assert_eq!(
                incremental_wrap_change_range(&cache, &layout_key, 3, 1, 1),
                None,
                "{layout_key:?}"
            );
        }
        // Line-count changes fall back.
        assert_eq!(incremental_wrap_change_range(&cache, &next, 4, 1, 1), None);
        assert_eq!(incremental_wrap_change_range(&cache, &next, 2, 1, 1), None);
    }

    #[test]
    fn wrap_cache_update_lines_reuses_unchanged_rows_and_shifts_mapping() {
        let key = WrapKey::new(1, 80.0, "TestFont", 14.0, 4, true, 0, 0);
        let mut cache = cache_with_line_rows(
            key,
            &[
                &[(0, 4), (4, 8)],
                &[(0, 5)],
                &[(0, 2), (2, 4), (4, 6)],
                &[(0, usize::MAX)],
            ],
        );
        let mut requested = Vec::new();
        let next_key = WrapKey::new(2, 80.0, "TestFont", 14.0, 4, true, 0, 0);
        assert!(cache.update_lines(next_key.clone(), 1..=2, |line| {
            requested.push(line);
            if line == 1 {
                vec![(0, 3), (3, 6)]
            } else {
                vec![(0, 7)]
            }
        }));
        assert_eq!(requested, vec![1, 2]);
        assert_eq!(cache.key, next_key);
        assert_eq!(
            cache.rows,
            vec![
                (0, 0, 4),
                (0, 4, 8),
                (1, 0, 3),
                (1, 3, 6),
                (2, 0, 7),
                (3, 0, usize::MAX),
            ]
        );
        assert_eq!(cache.line_start, vec![0, 2, 4, 5, 6]);
        assert_eq!(cache.line_count(), 4);
        assert_eq!(cache.line_rows(0), 0..2);
        assert_eq!(cache.line_rows(1), 2..4);
        assert_eq!(cache.line_rows(2), 4..5);
        assert_eq!(cache.line_rows(3), 5..6);
        assert_eq!(cache.row_for_col(1, 4), Some(3));
        assert_eq!(cache.row_for_col(2, 6), Some(4));

        // Out-of-range updates leave the cache untouched.
        let before = (
            cache.rows.clone(),
            cache.line_start.clone(),
            cache.key.clone(),
        );
        assert!(!cache.update_lines(
            WrapKey::new(3, 80.0, "TestFont", 14.0, 4, true, 0, 0),
            3..=4,
            |_| panic!("out of range"),
        ));
        assert_eq!(
            (
                cache.rows.clone(),
                cache.line_start.clone(),
                cache.key.clone()
            ),
            before
        );
    }

    #[test]
    fn wrap_cache_reuses_rows_across_single_edit_and_undo_redo() {
        let mut state = EditorState::from_document(npp_core::Document::from_text(
            "alpha\nbravo\ncharlie\ndelta",
        ));
        let make_key = |version: u64| WrapKey::new(version, 80.0, "TestFont", 14.0, 4, true, 0, 0);
        let line_rows = [[(0, usize::MAX)]; 4];
        let line_rows: Vec<&[(usize, usize)]> = line_rows.iter().map(|r| r.as_slice()).collect();
        let mut cache = cache_with_line_rows(make_key(state.version()), &line_rows);

        // Single edit on line 2 keeps the line count and only re-wraps line 2.
        state.set_cursor(13, false);
        state.insert_str("XY");
        assert_eq!(state.version(), 1);
        assert_eq!((state.change_line(), state.change_end_line()), (2, 2));
        let key = make_key(state.version());
        assert_eq!(
            incremental_wrap_change_range(
                &cache,
                &key,
                state.line_count(),
                state.change_line(),
                state.change_end_line(),
            ),
            Some(2..=2)
        );
        let changed = wrap_change_line_range(
            state.change_line(),
            state.change_end_line(),
            state.line_count(),
        )
        .expect("valid changed range");
        let mut requested = Vec::new();
        assert!(cache.update_lines(key, changed, |line| {
            requested.push(line);
            vec![(0, 4), (4, 6)]
        }));
        assert_eq!(requested, vec![2]);
        assert_eq!(cache.line_rows(0), 0..1);
        assert_eq!(cache.line_rows(1), 1..2);
        assert_eq!(cache.line_rows(2), 2..4);
        assert_eq!(cache.line_rows(3), 4..5);

        // Single undo/redo stay exactly one version step with reliable ranges.
        assert!(state.undo());
        assert_eq!(state.version(), 2);
        assert_eq!((state.change_line(), state.change_end_line()), (2, 2));
        let undo_key = make_key(state.version());
        assert_eq!(
            incremental_wrap_change_range(
                &cache,
                &undo_key,
                state.line_count(),
                state.change_line(),
                state.change_end_line(),
            ),
            Some(2..=2)
        );
        assert!(cache.update_lines(undo_key, 2..=2, |_| vec![(0, usize::MAX)]));
        assert!(state.redo());
        assert_eq!(state.version(), 3);
        assert_eq!((state.change_line(), state.change_end_line()), (2, 2));
        let redo_key = make_key(state.version());
        assert_eq!(
            incremental_wrap_change_range(
                &cache,
                &redo_key,
                state.line_count(),
                state.change_line(),
                state.change_end_line(),
            ),
            Some(2..=2)
        );

        // Two edits without an intermediate cache refresh are a version jump.
        state.insert_str("Z");
        state.insert_str("W");
        assert_eq!(state.version(), 5);
        assert_eq!(
            incremental_wrap_change_range(
                &cache,
                &make_key(state.version()),
                state.line_count(),
                state.change_line(),
                state.change_end_line(),
            ),
            None
        );
    }
}
