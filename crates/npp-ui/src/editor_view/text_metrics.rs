//! Measured width helpers for the editor view.
//!
//! The editor shapes each visible row with GPUI, so the paint and hit-test
//! paths already use real glyph advances. Horizontal scroll limits, caret
//! auto-scroll and overlay anchors previously approximated every character as
//! one average-width cell. This module turns per-grapheme shaped advances into
//! line widths, caret positions and tab stops, and caches them per document
//! version / font configuration.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Largest accepted tab width for display and measurement.
///
/// Configuration clamps tab widths to 1..=16 and file variables to 1..=256;
/// metrics clamp again so a programmatically supplied extreme value cannot
/// overflow pixel arithmetic or produce an unbounded tab stop.
pub(crate) const MAX_TAB_WIDTH: usize = 256;

/// Guard against zero and extreme tab widths.
pub(crate) fn normalized_tab_width(tab_width: usize) -> usize {
    tab_width.clamp(1, MAX_TAB_WIDTH)
}

/// Advance of a tab at pixel offset `x`, measured in visible space columns.
///
/// The tab jumps to the next multiple of `space_width * tab_width`, matching
/// Scintilla's `NextTabstopPos` (`EditView.cxx`): a tab at an exact stop
/// advances one full tab width. The calculation uses `f64` and treats a ratio
/// within [`TAB_STOP_EPSILON`] of an integer as that stop, so accumulated
/// `f32` advances (for example eight spaces whose sum lands a fraction of a
/// pixel below the tab stop) do not turn a full tab into a near-zero move.
/// Non-finite offsets and widths are sanitized.
pub(crate) fn tab_advance_px(x: f32, space_width: f32, tab_width: usize) -> f32 {
    let space = sanitize_width(space_width);
    let tab = space as f64 * normalized_tab_width(tab_width) as f64;
    if !tab.is_finite() || tab <= 0.0 {
        return 0.0;
    }
    let x = sanitize_width(x) as f64;
    let ratio = x / tab;
    let nearest = ratio.round();
    let stop_index = if (ratio - nearest).abs() <= TAB_STOP_EPSILON {
        nearest
    } else {
        ratio.floor()
    };
    let advance = (stop_index + 1.0) * tab - x;
    if advance.is_finite() && advance > 0.0 {
        let converted = advance as f32;
        if converted.is_finite() && converted > 0.0 {
            return converted;
        }
        return 0.0;
    }
    let fallback = tab as f32;
    if fallback.is_finite() && fallback > 0.0 {
        fallback
    } else {
        0.0
    }
}

/// Ratio tolerance for recognizing an accumulated `f32` offset as sitting on a
/// tab stop rather than immediately before it.
const TAB_STOP_EPSILON: f64 = 1e-4;

/// Number of digits reserved by a fixed-width line-number margin.
pub(crate) const FIXED_LINE_NUMBER_DIGITS: usize = 5;

/// Horizontal padding added around measured line-number digits.
pub(crate) const LINE_NUMBER_PADDING: f32 = 12.0;

/// Minimum width of the line-number area.
pub(crate) const MIN_LINE_NUMBER_WIDTH: f32 = 24.0;

/// Font emphasis that changes shaped glyph advances.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct GlyphStyle {
    pub(crate) bold: bool,
    pub(crate) italic: bool,
}

impl GlyphStyle {
    pub(crate) const NORMAL: Self = Self {
        bold: false,
        italic: false,
    };

    fn cache_index(self) -> usize {
        usize::from(self.bold) | (usize::from(self.italic) << 1)
    }
}

/// Paint-run attributes split into shaped runs and paint-only attributes.
///
/// The paint path splits runs on colour, explicit background and underline as
/// well as bold/italic. GPUI ignores `background_color` when grouping glyphs
/// into shaping (font) runs, so only `color` and `underline` split measured
/// shaping: kerning and ligatures continue across a background-only boundary.
/// `color` is the final foreground RGB passed to the shaper
/// (`theme::editor_fg()` for default runs), `background` is the explicit
/// syntax background before theme adaptation retained for painting, and
/// `underline` marks IME-underlined runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct RunKey {
    pub(crate) color: u32,
    pub(crate) background: Option<u32>,
    pub(crate) underline: bool,
}

impl RunKey {
    /// Whether two runs are shaped together by GPUI. Background colour is a
    /// paint attribute only and does not split font runs.
    fn same_shaping_run(self, other: Self) -> bool {
        self.color == other.color && self.underline == other.underline
    }
}

/// A character range carrying a uniform [`GlyphStyle`] and [`RunKey`].
/// Offsets are character (not byte) indices relative to the measured text;
/// ranges are sorted and non-overlapping. Gaps use the default glyph style and
/// run key (a plain default-coloured run).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StyleSpan {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) style: GlyphStyle,
    pub(crate) run: RunKey,
}

/// Clip `spans` to the character range `start..end` and rebase offsets to
/// `start`, so a wrapped row can reuse its line's style spans.
pub(crate) fn slice_style_spans(spans: &[StyleSpan], start: usize, end: usize) -> Vec<StyleSpan> {
    if start >= end {
        return Vec::new();
    }
    spans
        .iter()
        .filter_map(|span| {
            let s = span.start.max(start);
            let e = span.end.min(end);
            if e <= s {
                return None;
            }
            Some(StyleSpan {
                start: s - start,
                end: e - start,
                style: span.style,
                run: span.run,
            })
        })
        .collect()
}

/// Glyph style of the character at `char_pos` (character index relative to the
/// measured text). Gaps between spans use the default normal style.
pub(crate) fn glyph_style_at(spans: &[StyleSpan], char_pos: usize) -> GlyphStyle {
    spans
        .iter()
        .find(|span| span.start <= char_pos && char_pos < span.end)
        .map(|span| span.style)
        .unwrap_or(GlyphStyle::NORMAL)
}

/// Source of a shaped grapheme's advance width in pixels.
pub(crate) trait GraphemeWidthSource {
    /// Advance width of one non-tab grapheme cluster with normal style.
    fn grapheme_width(&mut self, grapheme: &str) -> f32;

    /// Advance width of one non-tab grapheme cluster in `style`.
    fn styled_grapheme_width(&mut self, grapheme: &str, style: GlyphStyle) -> f32 {
        let _ = style;
        self.grapheme_width(grapheme)
    }

    /// Shaped advances (one per grapheme cluster) for a tab-free fragment of
    /// uniformly styled text. Returning `Some` captures kerning and ligatures;
    /// `None` falls back to per-grapheme cache lookups.
    fn shaped_run_advances(&mut self, text: &str, style: GlyphStyle) -> Option<Vec<f32>> {
        let _ = (text, style);
        None
    }
}

/// Fallback advance used before the GPUI text system has been attached (and
/// in headless unit tests). Uses East Asian width columns scaled by the
/// reference character width.
pub(crate) fn fallback_grapheme_width(
    grapheme: &str,
    space_width: f32,
    reference_width: f32,
) -> f32 {
    if grapheme.is_empty() || grapheme == "\t" {
        return 0.0;
    }
    let columns = UnicodeWidthStr::width(grapheme);
    if columns == 0 {
        return 0.0;
    }
    let base = if reference_width.is_finite() && reference_width > 0.0 {
        reference_width
    } else if space_width.is_finite() && space_width > 0.0 {
        space_width
    } else {
        1.0
    };
    base * columns as f32
}

/// Maximum number of shaped run fragments kept in [`TextMetrics`].
const MAX_RUN_CACHE_ENTRIES: usize = 4096;

/// Maximum number of shaped line-number labels kept per font configuration.
const MAX_SHAPED_LABEL_CACHE_ENTRIES: usize = 2048;

/// One grapheme's advance, or a tab carrying the glyph style that determines
/// its styled space width and whose advance depends on the current x.
#[derive(Clone, Copy, Debug)]
enum GraphemeAdvance {
    Width(f32),
    Tab(GlyphStyle),
}

/// Measured per-grapheme advances, tab stops and caches for one font
/// configuration. Cached advances are split by bold/italic style, and shaped
/// run fragments capture kerning/ligatures within each style run.
pub(crate) struct TextMetrics {
    space_width: f32,
    reference_width: f32,
    /// Measured space advance per [normal, bold, italic, bold italic] style.
    space_widths: [f32; 4],
    ascii: [[Option<f32>; 4]; 128],
    clusters: [HashMap<String, f32>; 4],
    run_cache: [HashMap<String, Rc<[f32]>>; 4],
    run_cache_entries: usize,
    /// Shaped whole-label widths for line-number candidates. Cleared whenever
    /// the font configuration changes.
    shaped_labels: RefCell<HashMap<String, f32>>,
    /// Cached widest line-number label width keyed by `(line_count,
    /// dynamic_width)`, cleared by [`Self::configure`].
    line_number_label_width: RefCell<Option<((usize, bool), f32)>>,
}

impl TextMetrics {
    pub(crate) fn new(space_width: f32, reference_width: f32) -> Self {
        let mut metrics = Self {
            space_width: 0.0,
            reference_width: 0.0,
            space_widths: [0.0; 4],
            ascii: [[None; 4]; 128],
            clusters: std::array::from_fn(|_| HashMap::new()),
            run_cache: std::array::from_fn(|_| HashMap::new()),
            run_cache_entries: 0,
            shaped_labels: RefCell::new(HashMap::new()),
            line_number_label_width: RefCell::new(None),
        };
        metrics.configure(space_width, reference_width);
        metrics
    }

    /// Replace the font measurements and drop every cached advance.
    pub(crate) fn configure(&mut self, space_width: f32, reference_width: f32) {
        let space = sanitize_width(space_width);
        let reference = sanitize_width(reference_width);
        let fallback = if reference > 0.0 { reference } else { 1.0 };
        self.space_width = if space > 0.0 { space } else { fallback };
        self.reference_width = if reference > 0.0 {
            reference
        } else {
            self.space_width
        };
        self.space_widths = [self.space_width; 4];
        self.ascii = [[None; 4]; 128];
        for cache in &mut self.clusters {
            cache.clear();
        }
        for cache in &mut self.run_cache {
            cache.clear();
        }
        self.run_cache_entries = 0;
        self.shaped_labels.get_mut().clear();
        *self.line_number_label_width.get_mut() = None;
    }

    pub(crate) fn space_width(&self) -> f32 {
        self.space_width
    }

    /// Space advance for `style`, falling back to the normal space advance
    /// when the source reports no positive width for the styled space.
    pub(crate) fn styled_space_width(
        &mut self,
        style: GlyphStyle,
        source: &mut impl GraphemeWidthSource,
    ) -> f32 {
        let index = style.cache_index();
        let width = if style == GlyphStyle::NORMAL {
            self.space_width
        } else {
            let measured = self.styled_grapheme_width_cached(" ", style, source);
            if measured > 0.0 {
                measured
            } else {
                self.space_width
            }
        };
        self.space_widths[index] = width;
        width
    }

    /// Measure the space advance for every bold/italic combination so the
    /// paint path can read styled tab widths without mutating metrics.
    pub(crate) fn preload_styled_spaces(&mut self, source: &mut impl GraphemeWidthSource) {
        for style in [
            GlyphStyle {
                bold: true,
                italic: false,
            },
            GlyphStyle {
                bold: false,
                italic: true,
            },
            GlyphStyle {
                bold: true,
                italic: true,
            },
        ] {
            self.styled_space_width(style, source);
        }
    }

    /// Previously measured space advance for `style` (normal until a styled
    /// space has been measured or preloaded).
    pub(crate) fn space_width_for_style(&self, style: GlyphStyle) -> f32 {
        self.space_widths[style.cache_index()]
    }

    /// Tab advance at `x` using the space advance of the tab's glyph style.
    /// Paint and measurement both call this so tab stops stay identical.
    pub(crate) fn styled_tab_advance_px(&self, x: f32, style: GlyphStyle, tab_width: usize) -> f32 {
        tab_advance_px(x, self.space_width_for_style(style), tab_width)
    }

    /// Measure ASCII digits once so line-number labels can be sized without a
    /// mutable width source on every frame.
    pub(crate) fn preload_digits(&mut self, source: &mut impl GraphemeWidthSource) {
        for digit in b'0'..=b'9' {
            let text = [digit];
            let label = std::str::from_utf8(&text).expect("ASCII digit is valid UTF-8");
            self.grapheme_width(label, source);
        }
    }

    /// Measured width of a label made of ASCII digits (used for line-number
    /// gutter sizing). Falls back to the reference width for uncached glyphs.
    pub(crate) fn digit_label_width(&self, label: &str) -> f32 {
        let mut width = 0.0;
        for ch in label.chars() {
            let advance = if ch.is_ascii() {
                self.ascii[ch as usize][0].unwrap_or(self.reference_width)
            } else {
                self.reference_width
            };
            width += sanitize_width(advance);
        }
        sanitize_width(width)
    }

    /// Measured width of a digit label from whole-label shaping when the
    /// source provides it, reflecting inter-digit kerning/ligatures. Shaped
    /// widths are cached per label and dropped by [`Self::configure`]; when
    /// the source returns `None` (headless fallback) the additive per-digit
    /// measurement is used so the result never shrinks below the safe sum.
    pub(crate) fn digit_label_width_shaped(
        &self,
        label: &str,
        measure_shaped: impl FnOnce(&str) -> Option<f32>,
    ) -> f32 {
        if label.is_empty() {
            return 0.0;
        }
        if let Some(&width) = self.shaped_labels.borrow().get(label) {
            return width;
        }
        if let Some(width) = measure_shaped(label) {
            let width = sanitize_width(width);
            let mut cache = self.shaped_labels.borrow_mut();
            if cache.len() >= MAX_SHAPED_LABEL_CACHE_ENTRIES {
                cache.clear();
            }
            cache.insert(label.to_owned(), width);
            return width;
        }
        self.digit_label_width(label)
    }

    /// Total gutter width using cached whole-label measurement. The widest
    /// line-number label width is reused while the line count and
    /// dynamic/fixed setting stay unchanged; font/zoom changes reset it via
    /// [`Self::configure`].
    pub(crate) fn line_number_gutter_width(
        &self,
        layout: &GutterLayout,
        mut measure_label: impl FnMut(&str) -> f32,
    ) -> f32 {
        if !layout.show_line_numbers {
            return 0.0;
        }
        let key = (layout.line_count.max(1), layout.dynamic_width);
        let cached = self
            .line_number_label_width
            .borrow()
            .as_ref()
            .and_then(|(cached_key, width)| (*cached_key == key).then_some(*width));
        let label_width = match cached {
            Some(width) => width,
            None => {
                let width = widest_gutter_label_width(layout, &mut measure_label);
                *self.line_number_label_width.borrow_mut() = Some((key, width));
                width
            }
        };
        gutter_width_from_label_width(layout, label_width)
    }

    fn grapheme_width(&mut self, grapheme: &str, source: &mut impl GraphemeWidthSource) -> f32 {
        self.styled_grapheme_width_cached(grapheme, GlyphStyle::NORMAL, source)
    }

    fn styled_grapheme_width_cached(
        &mut self,
        grapheme: &str,
        style: GlyphStyle,
        source: &mut impl GraphemeWidthSource,
    ) -> f32 {
        let index = style.cache_index();
        let bytes = grapheme.as_bytes();
        if bytes.len() == 1 {
            let byte = bytes[0] as usize;
            if let Some(width) = self.ascii[byte][index] {
                return width;
            }
            let width = sanitize_width(source.styled_grapheme_width(grapheme, style));
            self.ascii[byte][index] = Some(width);
            return width;
        }
        if let Some(&width) = self.clusters[index].get(grapheme) {
            return width;
        }
        let width = sanitize_width(source.styled_grapheme_width(grapheme, style));
        self.clusters[index].insert(grapheme.to_owned(), width);
        width
    }

    /// Shaped advances for one maximal paint run. The cache key is the run's
    /// text and font style: paint-run boundaries already split the text into
    /// segments, and glyph shaping depends only on the font style, so runs
    /// with different colours but the same segment text can reuse the result.
    fn shaped_run_advances_cached(
        &mut self,
        segment: &str,
        style: GlyphStyle,
        grapheme_count: usize,
        source: &mut impl GraphemeWidthSource,
    ) -> Option<Rc<[f32]>> {
        let index = style.cache_index();
        if let Some(hit) = self.run_cache[index].get(segment) {
            return Some(hit.clone());
        }
        let advances = source.shaped_run_advances(segment, style)?;
        if advances.len() != grapheme_count {
            return None;
        }
        if self.run_cache_entries >= MAX_RUN_CACHE_ENTRIES {
            for cache in &mut self.run_cache {
                cache.clear();
            }
            self.run_cache_entries = 0;
        }
        let advances: Vec<f32> = advances.into_iter().map(sanitize_width).collect();
        let advances: Rc<[f32]> = Rc::from(advances);
        self.run_cache[index].insert(segment.to_owned(), advances.clone());
        self.run_cache_entries += 1;
        Some(advances)
    }

    /// Resolve the per-grapheme advances of `text`, honoring the styled runs
    /// described by `spans`. Consecutive non-tab graphemes with the same glyph
    /// style and shaping run key (foreground colour and underline, ignoring the
    /// paint-only background colour) are shaped as one run when the source
    /// supports it, matching GPUI's font-run boundaries so kerning and ligatures
    /// are preserved; tabs remain relative advances resolved by the caller.
    fn styled_advances(
        &mut self,
        text: &str,
        spans: &[StyleSpan],
        source: &mut impl GraphemeWidthSource,
    ) -> Vec<GraphemeAdvance> {
        if text.is_empty() {
            return Vec::new();
        }
        let mut graphemes: Vec<(usize, &str, GlyphStyle, RunKey, bool)> = Vec::new();
        let mut span_cursor = 0usize;
        let mut char_pos = 0usize;
        for (byte_start, grapheme) in text.grapheme_indices(true) {
            while span_cursor < spans.len() && spans[span_cursor].end <= char_pos {
                span_cursor += 1;
            }
            let (style, run) = spans
                .get(span_cursor)
                .filter(|span| span.start <= char_pos && char_pos < span.end)
                .map(|span| (span.style, span.run))
                .unwrap_or((GlyphStyle::NORMAL, RunKey::default()));
            graphemes.push((byte_start, grapheme, style, run, grapheme == "\t"));
            char_pos += grapheme.chars().count();
        }
        let mut result = Vec::with_capacity(graphemes.len());
        let mut i = 0;
        while i < graphemes.len() {
            if graphemes[i].4 {
                let style = graphemes[i].2;
                // Populate the styled space width cache for this tab style.
                self.styled_space_width(style, source);
                result.push(GraphemeAdvance::Tab(style));
                i += 1;
                continue;
            }
            let style = graphemes[i].2;
            let run = graphemes[i].3;
            let run_start = graphemes[i].0;
            let mut j = i + 1;
            while j < graphemes.len()
                && !graphemes[j].4
                && graphemes[j].2 == style
                && graphemes[j].3.same_shaping_run(run)
            {
                j += 1;
            }
            let count = j - i;
            let run_end = graphemes[j - 1].0 + graphemes[j - 1].1.len();
            let segment = &text[run_start..run_end];
            if count > 1
                && let Some(advances) =
                    self.shaped_run_advances_cached(segment, style, count, source)
            {
                for advance in advances.iter().copied() {
                    result.push(GraphemeAdvance::Width(advance));
                }
                i = j;
                continue;
            }
            for item in &graphemes[i..j] {
                let width = self.styled_grapheme_width_cached(item.1, item.2, source);
                result.push(GraphemeAdvance::Width(width));
            }
            i = j;
        }
        result
    }

    fn advance_of(&self, x: f32, advance: GraphemeAdvance, tab_width: usize) -> f32 {
        match advance {
            GraphemeAdvance::Width(width) => width,
            GraphemeAdvance::Tab(style) => self.styled_tab_advance_px(x, style, tab_width),
        }
    }

    /// Measured width of one unwrapped line in pixels.
    #[cfg(test)]
    pub(crate) fn measure_line(
        &mut self,
        text: &str,
        tab_width: usize,
        source: &mut impl GraphemeWidthSource,
    ) -> f32 {
        self.measure_line_styled(text, tab_width, &[], source)
    }

    /// Measured width of one unwrapped line with bold/italic style spans.
    pub(crate) fn measure_line_styled(
        &mut self,
        text: &str,
        tab_width: usize,
        spans: &[StyleSpan],
        source: &mut impl GraphemeWidthSource,
    ) -> f32 {
        let advances = self.styled_advances(text, spans, source);
        let mut x = 0.0;
        for advance in advances {
            x += self.advance_of(x, advance, tab_width);
        }
        x
    }

    /// Split `text` into `(start_char, end_char)` ranges for visual rows that
    /// fit within `available_width` pixels.
    ///
    /// Breaks prefer the end of a whitespace run (Scintilla's word-wrap
    /// boundary), but a row is never left containing only leading whitespace:
    /// indentation stays with the following word. Words or clusters wider than
    /// the available width are forced to split at grapheme boundaries, with at
    /// least one grapheme on every row. Tabs advance relative to the start of
    /// each visual row, matching how GPUI shapes each row independently. Empty
    /// text yields one empty row.
    #[cfg(test)]
    pub(crate) fn wrap_line(
        &mut self,
        text: &str,
        available_width: f32,
        tab_width: usize,
        source: &mut impl GraphemeWidthSource,
    ) -> Vec<(usize, usize)> {
        self.wrap_line_styled(text, available_width, tab_width, &[], source)
    }

    /// Width of the character range `start_grapheme..end_grapheme` when shaped
    /// as its own row, matching the paint path's per-row shaping. `bytes` and
    /// `chars` are grapheme boundary tables with length `graphemes + 1`.
    #[allow(clippy::too_many_arguments)]
    fn measure_row_range_styled(
        &mut self,
        text: &str,
        spans: &[StyleSpan],
        bytes: &[usize],
        chars: &[usize],
        start_grapheme: usize,
        end_grapheme: usize,
        tab_width: usize,
        source: &mut impl GraphemeWidthSource,
    ) -> f32 {
        if start_grapheme >= end_grapheme {
            return 0.0;
        }
        let slice = &text[bytes[start_grapheme]..bytes[end_grapheme]];
        let row_spans = slice_style_spans(spans, chars[start_grapheme], chars[end_grapheme]);
        let advances = self.styled_advances(slice, &row_spans, source);
        let mut x = 0.0;
        for advance in advances {
            x += self.advance_of(x, advance, tab_width);
        }
        x
    }

    /// Whether `start_grapheme..end_grapheme` fits in `limit` pixels when
    /// shaped as its own row. A single-grapheme row is always accepted so
    /// wrapping terminates even when the grapheme is wider than the row.
    #[allow(clippy::too_many_arguments)]
    fn row_range_fits(
        &mut self,
        text: &str,
        spans: &[StyleSpan],
        bytes: &[usize],
        chars: &[usize],
        start_grapheme: usize,
        end_grapheme: usize,
        limit: f32,
        tab_width: usize,
        source: &mut impl GraphemeWidthSource,
    ) -> bool {
        end_grapheme <= start_grapheme + 1
            || self.measure_row_range_styled(
                text,
                spans,
                bytes,
                chars,
                start_grapheme,
                end_grapheme,
                tab_width,
                source,
            ) <= limit
    }

    /// Refine a candidate row end using independently row-shaped widths.
    ///
    /// Line-wide advances are only a hint because shaping a row can differ at
    /// ligature/kerning boundaries. Search outward from the hint with
    /// exponential steps and finish with a binary search, so an inaccurate
    /// hint costs O(log(range)) row shapes instead of a linear rescan.
    #[allow(clippy::too_many_arguments)]
    fn refine_row_end(
        &mut self,
        text: &str,
        spans: &[StyleSpan],
        bytes: &[usize],
        chars: &[usize],
        grapheme_count: usize,
        start_grapheme: usize,
        candidate: usize,
        limit: f32,
        tab_width: usize,
        source: &mut impl GraphemeWidthSource,
    ) -> usize {
        let min_end = start_grapheme + 1;
        let candidate = candidate.clamp(min_end, grapheme_count);
        if self.row_range_fits(
            text,
            spans,
            bytes,
            chars,
            start_grapheme,
            candidate,
            limit,
            tab_width,
            source,
        ) {
            let mut low = candidate;
            if low < grapheme_count {
                let mut high = None;
                let mut step = 1usize;
                loop {
                    let probe = low.saturating_add(step).min(grapheme_count);
                    if !self.row_range_fits(
                        text,
                        spans,
                        bytes,
                        chars,
                        start_grapheme,
                        probe,
                        limit,
                        tab_width,
                        source,
                    ) {
                        high = Some(probe);
                        break;
                    }
                    low = probe;
                    if low == grapheme_count {
                        break;
                    }
                    step = step.saturating_mul(2);
                }
                if let Some(mut high) = high {
                    while high - low > 1 {
                        let mid = low + (high - low) / 2;
                        if self.row_range_fits(
                            text,
                            spans,
                            bytes,
                            chars,
                            start_grapheme,
                            mid,
                            limit,
                            tab_width,
                            source,
                        ) {
                            low = mid;
                        } else {
                            high = mid;
                        }
                    }
                }
            }
            return low;
        }

        // `min_end` is always accepted, so a failing candidate is above it.
        let mut high = candidate;
        let mut step = 1usize;
        let mut low = loop {
            let probe = candidate.saturating_sub(step).max(min_end);
            if self.row_range_fits(
                text,
                spans,
                bytes,
                chars,
                start_grapheme,
                probe,
                limit,
                tab_width,
                source,
            ) {
                break probe;
            }
            high = probe;
            step = step.saturating_mul(2);
        };
        while high - low > 1 {
            let mid = low + (high - low) / 2;
            if self.row_range_fits(
                text,
                spans,
                bytes,
                chars,
                start_grapheme,
                mid,
                limit,
                tab_width,
                source,
            ) {
                low = mid;
            } else {
                high = mid;
            }
        }
        low
    }

    /// Split `text` into visual-row character ranges using bold/italic style
    /// spans for measured advances.
    ///
    /// Row boundaries are verified (and extended when possible) with each
    /// candidate row range shaped independently, just like the paint path
    /// shapes a visual row. This keeps ligatures/kerning split across a row
    /// boundary from inheriting a zero-width advance from the previous row.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn wrap_line_styled(
        &mut self,
        text: &str,
        available_width: f32,
        tab_width: usize,
        spans: &[StyleSpan],
        source: &mut impl GraphemeWidthSource,
    ) -> Vec<(usize, usize)> {
        if text.is_empty() {
            return vec![(0, 0)];
        }
        const EPSILON: f32 = 0.001;
        let available = sanitize_width(available_width);
        let mut bytes = Vec::new();
        let mut chars = Vec::new();
        let mut whitespace = Vec::new();
        let mut char_pos = 0usize;
        for (byte_start, grapheme) in text.grapheme_indices(true) {
            bytes.push(byte_start);
            chars.push(char_pos);
            whitespace.push(grapheme.chars().all(char::is_whitespace));
            char_pos += grapheme.chars().count();
        }
        bytes.push(text.len());
        chars.push(char_pos);
        let grapheme_count = whitespace.len();
        // Whole-line advances are only used to propose a first boundary; the
        // final boundary is always confirmed with the row-shaped range below.
        let line_advances = self.styled_advances(text, spans, source);
        let mut rows = Vec::new();
        let mut start = 0usize;
        while start < grapheme_count {
            let mut x = 0.0f32;
            let mut hint = start;
            while hint < grapheme_count {
                let advance = line_advances
                    .get(hint)
                    .copied()
                    .map(|advance| self.advance_of(x, advance, tab_width))
                    .unwrap_or(0.0);
                if hint > start && x + advance > available + EPSILON {
                    break;
                }
                x += advance;
                hint += 1;
            }
            let candidate = hint.max(start + 1).min(grapheme_count);
            let fit = self.refine_row_end(
                text,
                spans,
                &bytes,
                &chars,
                grapheme_count,
                start,
                candidate,
                available + EPSILON,
                tab_width,
                source,
            );
            let end = if fit < grapheme_count {
                (start + 1..=fit)
                    .rev()
                    .find(|&boundary| {
                        whitespace[boundary - 1]
                            && !whitespace[boundary]
                            && whitespace[start..boundary].iter().any(|&is_ws| !is_ws)
                    })
                    .unwrap_or(fit)
            } else {
                fit
            };
            rows.push((chars[start], chars[end]));
            start = end;
        }
        rows
    }

    /// Character column in `text` whose caret position is nearest to
    /// `target_x` pixels from the start of the line.
    #[cfg(test)]
    pub(crate) fn char_col_at_x(
        &mut self,
        text: &str,
        target_x: f32,
        tab_width: usize,
        source: &mut impl GraphemeWidthSource,
    ) -> usize {
        self.char_col_at_x_styled(text, target_x, tab_width, &[], source)
    }

    /// Character column nearest to `target_x` using styled advances.
    pub(crate) fn char_col_at_x_styled(
        &mut self,
        text: &str,
        target_x: f32,
        tab_width: usize,
        spans: &[StyleSpan],
        source: &mut impl GraphemeWidthSource,
    ) -> usize {
        let target = sanitize_width(target_x);
        let advances = self.styled_advances(text, spans, source);
        let mut x = 0.0f32;
        let mut chars_seen = 0usize;
        for (grapheme, advance) in text.graphemes(true).zip(advances) {
            let advance = self.advance_of(x, advance, tab_width);
            let next = x + advance;
            if target < (x + next) * 0.5 {
                return chars_seen;
            }
            x = next;
            chars_seen += grapheme.chars().count();
        }
        chars_seen
    }

    /// Caret x offset and the advance of the caret's grapheme for `char_col`
    /// (0-based character column). `char_col` at the line end returns the line
    /// width and one space advance.
    #[cfg(test)]
    pub(crate) fn caret_geometry(
        &mut self,
        text: &str,
        char_col: usize,
        tab_width: usize,
        source: &mut impl GraphemeWidthSource,
    ) -> (f32, f32) {
        self.caret_geometry_styled(text, char_col, tab_width, &[], source)
    }

    /// Caret x offset and grapheme advance using styled advances.
    pub(crate) fn caret_geometry_styled(
        &mut self,
        text: &str,
        char_col: usize,
        tab_width: usize,
        spans: &[StyleSpan],
        source: &mut impl GraphemeWidthSource,
    ) -> (f32, f32) {
        let advances = self.styled_advances(text, spans, source);
        let mut x = 0.0;
        let mut chars_seen = 0usize;
        for (grapheme, advance) in text.graphemes(true).zip(advances) {
            let char_len = grapheme.chars().count();
            let advance = self.advance_of(x, advance, tab_width);
            if char_col <= chars_seen || char_col < chars_seen + char_len {
                return (x, advance);
            }
            x += advance;
            chars_seen += char_len;
        }
        (x, self.space_width)
    }
}

fn sanitize_width(width: f32) -> f32 {
    if width.is_finite() {
        width.max(0.0)
    } else {
        0.0
    }
}

/// Inputs for sizing the editor's line-number gutter.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GutterLayout {
    pub(crate) show_line_numbers: bool,
    pub(crate) dynamic_width: bool,
    pub(crate) line_count: usize,
    pub(crate) bookmark_visible: bool,
    pub(crate) bookmark_width: f32,
    pub(crate) fold_marker_width: f32,
    pub(crate) number_padding: f32,
    pub(crate) min_number_width: f32,
}

/// Line-number label whose measured width sizes the number area.
///
/// Dynamic width follows the largest displayed line number. Fixed width
/// reserves [`FIXED_LINE_NUMBER_DIGITS`] digits (using the widest digit
/// sequence for that capacity) and still grows if the document exceeds it.
pub(crate) fn line_number_measure_label(line_count: usize, dynamic_width: bool) -> String {
    let max_number = line_count.max(1);
    if dynamic_width {
        max_number.to_string()
    } else {
        let digits = max_number.to_string().len().max(FIXED_LINE_NUMBER_DIGITS);
        "9".repeat(digits)
    }
}

/// Widest digit for `digit_widths`; ties prefer the higher digit so candidate
/// labels stay deterministic.
fn widest_digit_for_widths(digit_widths: &[f32; 10], min_digit: u8) -> u8 {
    let mut best = min_digit;
    let mut best_width = sanitize_width(digit_widths[min_digit as usize]);
    for digit in min_digit..=9u8 {
        let width = sanitize_width(digit_widths[digit as usize]);
        if width >= best_width {
            best = digit;
            best_width = width;
        }
    }
    best
}

fn repeat_digit(digit: u8, count: usize) -> String {
    let ch = char::from(b'0' + digit);
    std::iter::repeat_n(ch, count).collect()
}

fn push_label_candidate(candidates: &mut Vec<String>, label: String) {
    if !label.is_empty() && !candidates.contains(&label) {
        candidates.push(label);
    }
}

/// Inter-digit kerning deltas estimated from shaped two-digit labels.
/// `pair_deltas[a][b] = width("ab") - width("a") - width("b")`.
fn measure_pair_kerning_deltas(
    digit_widths: &[f32; 10],
    measure_label: &mut impl FnMut(&str) -> f32,
) -> [[f32; 10]; 10] {
    let mut pair_deltas = [[0.0f32; 10]; 10];
    for a in 0..10u8 {
        for b in 0..10u8 {
            let bytes = [b'0' + a, b'0' + b];
            let label = std::str::from_utf8(&bytes).expect("ASCII digits are valid UTF-8");
            let pair_width = sanitize_width(measure_label(label));
            let delta = pair_width as f64
                - digit_widths[a as usize] as f64
                - digit_widths[b as usize] as f64;
            pair_deltas[a as usize][b as usize] = if delta.abs() < 1e-4 {
                0.0
            } else {
                delta as f32
            };
        }
    }
    pair_deltas
}

/// Best label under the pairwise kerning model for numbers in
/// `10^(len-1)..=upper` (leading digit nonzero). Used to choose the candidate
/// labels to shape across all digit combinations without enumerating line
/// numbers.
fn best_pair_model_label(
    upper: &str,
    digit_widths: &[f32; 10],
    pair_deltas: &[[f32; 10]; 10],
) -> String {
    let bytes = upper.as_bytes();
    let len = bytes.len();
    if len == 0 {
        return String::new();
    }
    struct State {
        score: f32,
        label: String,
    }
    // Index: tight * 11 + previous digit (10 = none yet).
    let mut states: Vec<Option<State>> = (0..22).map(|_| None).collect();
    states[11 + 10] = Some(State {
        score: 0.0,
        label: String::new(),
    });
    for (pos, &byte) in bytes.iter().enumerate() {
        let max_byte = byte - b'0';
        let min_digit = if pos == 0 { 1 } else { 0 };
        let mut next: Vec<Option<State>> = (0..22).map(|_| None).collect();
        for tight in 0..=1usize {
            for prev in 0..=10usize {
                let Some(state) = states[tight * 11 + prev].as_ref() else {
                    continue;
                };
                let max_digit = if tight == 1 { max_byte } else { 9 };
                for digit in min_digit..=max_digit {
                    let mut score = state.score + sanitize_width(digit_widths[digit as usize]);
                    if prev < 10 {
                        score += pair_deltas[prev][digit as usize];
                    }
                    if !score.is_finite() {
                        score = 0.0;
                    }
                    let new_tight = usize::from(tight == 1 && digit == max_byte);
                    let index = new_tight * 11 + digit as usize;
                    let better = next[index]
                        .as_ref()
                        .is_none_or(|existing| score > existing.score + 1e-4);
                    if better {
                        let mut label = String::with_capacity(state.label.len() + 1);
                        label.push_str(&state.label);
                        label.push(char::from(b'0' + digit));
                        next[index] = Some(State { score, label });
                    }
                }
            }
        }
        states = next;
    }
    let mut best: Option<State> = None;
    for state in states.into_iter().flatten() {
        if best
            .as_ref()
            .is_none_or(|current| state.score > current.score + 1e-4)
        {
            best = Some(state);
        }
    }
    best.map(|state| state.label)
        .unwrap_or_else(|| upper.to_owned())
}

fn widest_dynamic_label_width(
    max_number: usize,
    digit_widths: &[f32; 10],
    pair_deltas: &[[f32; 10]; 10],
    measure_label: &mut impl FnMut(&str) -> f32,
) -> f32 {
    let max_text = line_number_measure_label(max_number, true);
    let len = max_text.len();
    let max_digit = widest_digit_for_widths(digit_widths, 0);
    let leading_digit = widest_digit_for_widths(digit_widths, 1);
    let mut candidates = Vec::new();
    push_label_candidate(&mut candidates, max_text.clone());
    for shorter_len in 1..len {
        let upper = repeat_digit(9, shorter_len);
        push_label_candidate(
            &mut candidates,
            best_pair_model_label(&upper, digit_widths, pair_deltas),
        );
        let mut additive = String::with_capacity(shorter_len);
        additive.push(char::from(b'0' + leading_digit));
        for _ in 1..shorter_len {
            additive.push(char::from(b'0' + max_digit));
        }
        push_label_candidate(&mut candidates, additive);
        for digit in 1..=9u8 {
            push_label_candidate(&mut candidates, repeat_digit(digit, shorter_len));
        }
    }
    push_label_candidate(
        &mut candidates,
        best_pair_model_label(&max_text, digit_widths, pair_deltas),
    );
    let bytes = max_text.as_bytes();
    let mut prefix = String::new();
    for (index, &byte) in bytes.iter().enumerate() {
        let current = byte - b'0';
        let min_digit = if index == 0 { 1 } else { 0 };
        let remaining = len - index - 1;
        for digit in min_digit..current {
            let mut label = String::with_capacity(len);
            label.push_str(&prefix);
            label.push(char::from(b'0' + digit));
            for _ in 0..remaining {
                label.push(char::from(b'0' + max_digit));
            }
            push_label_candidate(&mut candidates, label);
            if remaining > 0 {
                let mut same_tail = String::with_capacity(len);
                same_tail.push_str(&prefix);
                for _ in 0..=remaining {
                    same_tail.push(char::from(b'0' + digit));
                }
                push_label_candidate(&mut candidates, same_tail);
            }
        }
        prefix.push(byte as char);
    }
    for digit in 1..=9u8 {
        let label = repeat_digit(digit, len);
        if label.as_str() <= max_text.as_str() {
            push_label_candidate(&mut candidates, label);
        }
    }
    candidates
        .iter()
        .map(|label| sanitize_width(measure_label(label)))
        .fold(0.0f32, f32::max)
}

fn widest_fixed_label_width(
    digits: usize,
    digit_widths: &[f32; 10],
    pair_deltas: &[[f32; 10]; 10],
    measure_label: &mut impl FnMut(&str) -> f32,
) -> f32 {
    let digits = digits.max(1);
    let upper = repeat_digit(9, digits);
    let max_digit = widest_digit_for_widths(digit_widths, 0);
    let leading_digit = widest_digit_for_widths(digit_widths, 1);
    let mut candidates = Vec::new();
    push_label_candidate(&mut candidates, upper.clone());
    push_label_candidate(
        &mut candidates,
        best_pair_model_label(&upper, digit_widths, pair_deltas),
    );
    let mut additive = String::with_capacity(digits);
    additive.push(char::from(b'0' + leading_digit));
    for _ in 1..digits {
        additive.push(char::from(b'0' + max_digit));
    }
    push_label_candidate(&mut candidates, additive);
    for digit in 1..=9u8 {
        push_label_candidate(&mut candidates, repeat_digit(digit, digits));
        if digits > 1 {
            let mut trailing_zero = String::with_capacity(digits);
            trailing_zero.push(char::from(b'0' + digit));
            for _ in 1..digits {
                trailing_zero.push('0');
            }
            push_label_candidate(&mut candidates, trailing_zero);
            let mut trailing_max = String::with_capacity(digits);
            trailing_max.push(char::from(b'0' + digit));
            for _ in 1..digits {
                trailing_max.push(char::from(b'0' + max_digit));
            }
            push_label_candidate(&mut candidates, trailing_max);
        }
    }
    candidates
        .iter()
        .map(|label| sanitize_width(measure_label(label)))
        .fold(0.0f32, f32::max)
}

/// Widest measured line-number label width for the configured dynamic/fixed
/// range. Digits and representative labels are shaped/cached by the caller's
/// `measure_label`; pair kerning selects candidates across all digit pairs,
/// and every candidate is measured as a whole label.
fn widest_gutter_label_width(
    layout: &GutterLayout,
    measure_label: &mut impl FnMut(&str) -> f32,
) -> f32 {
    let max_number = layout.line_count.max(1);
    let digit_widths: [f32; 10] = std::array::from_fn(|digit| {
        let bytes = [b'0' + digit as u8];
        let text = std::str::from_utf8(&bytes).expect("ASCII digit is valid UTF-8");
        sanitize_width(measure_label(text))
    });
    let pair_deltas = measure_pair_kerning_deltas(&digit_widths, measure_label);
    if layout.dynamic_width {
        widest_dynamic_label_width(max_number, &digit_widths, &pair_deltas, measure_label)
    } else {
        let digits = max_number.to_string().len().max(FIXED_LINE_NUMBER_DIGITS);
        widest_fixed_label_width(digits, &digit_widths, &pair_deltas, measure_label)
    }
}

fn gutter_width_from_label_width(layout: &GutterLayout, label_width: f32) -> f32 {
    let number_area = (sanitize_width(label_width) + sanitize_width(layout.number_padding))
        .max(sanitize_width(layout.min_number_width));
    let bookmark = if layout.bookmark_visible {
        sanitize_width(layout.bookmark_width)
    } else {
        0.0
    };
    let fold = sanitize_width(layout.fold_marker_width);
    sanitize_width(bookmark + fold + number_area)
}

/// Total gutter width from the measured number label, number padding, minimum
/// number area, fold-marker strip and optional bookmark strip.
///
/// The number label width is the widest valid label for the configured
/// capacity/dynamic range, not merely the string of the maximum line number,
/// so proportional digits, kerning and ligatures cannot make the gutter too
/// narrow. Non-finite or negative dimensions are treated as zero. The editor
/// uses the cached [`TextMetrics::line_number_gutter_width`] path; this
/// stateless variant is kept for tests and direct callers.
#[cfg(test)]
pub(crate) fn line_number_gutter_width(
    layout: &GutterLayout,
    mut measure_label: impl FnMut(&str) -> f32,
) -> f32 {
    if !layout.show_line_numbers {
        return 0.0;
    }
    let label_width = widest_gutter_label_width(layout, &mut measure_label);
    gutter_width_from_label_width(layout, label_width)
}

/// Horizontal x offset of the edge guide relative to the text origin.
///
/// Scintilla draws the single edge line at `column * spaceWidth`
/// (`EditView.cxx` `DrawEdgeLine`), where `spaceWidth` is the measured advance
/// of a space in the default style. The same space-width column measure is
/// used for proportional fonts; tab width affects tab advances, not the guide.
pub(crate) fn edge_line_x(column: usize, space_width: f32) -> f32 {
    if column == 0 {
        return 0.0;
    }
    sanitize_width(sanitize_width(space_width) * column as f32)
}

/// Horizontal offset added by virtual columns beyond a line end.
pub(crate) fn virtual_caret_x(x: f32, space_width: f32, virtual_columns: usize) -> f32 {
    x + sanitize_width(space_width) * virtual_columns as f32
}

/// Total text width used for the horizontal scrollbar:
/// `max(line widths, caret extents + one advance)`.
pub(crate) fn horizontal_scroll_extent(
    max_line_width: f32,
    caret_extents: &[f32],
    space_width: f32,
) -> f32 {
    let max_line_width = sanitize_width(max_line_width);
    let caret_extent = caret_extents.iter().copied().fold(0.0f32, f32::max);
    let caret_extent = if caret_extents.is_empty() {
        0.0
    } else {
        sanitize_width(caret_extent) + sanitize_width(space_width)
    };
    max_line_width.max(caret_extent)
}

/// Maximum horizontal scroll offset for the given content and viewport width.
pub(crate) fn max_scroll_x(text_width: f32, visible_width: f32) -> f32 {
    (sanitize_width(text_width) - sanitize_width(visible_width)).max(0.0)
}

/// Scroll adjustment that keeps the caret (and its grapheme) visible.
pub(crate) fn follow_caret_scroll_x(
    caret_x: f32,
    caret_width: f32,
    scroll_x: f32,
    visible_width: f32,
) -> f32 {
    let caret_x = sanitize_width(caret_x);
    let caret_width = sanitize_width(caret_width);
    let visible_width = sanitize_width(visible_width);
    let mut scroll = sanitize_width(scroll_x);
    if caret_x < scroll {
        scroll = caret_x;
    } else if visible_width > 0.0 && caret_x + caret_width > scroll + visible_width {
        scroll = caret_x + caret_width - visible_width;
    }
    sanitize_width(scroll)
}

/// Identity of the measured line-width cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LineWidthKey {
    pub(crate) version: u64,
    pub(crate) font_family: String,
    pub(crate) font_size_bits: u32,
    pub(crate) tab_width: usize,
    /// Revision of the language/UDL/style overrides that select bold/italic
    /// runs.
    pub(crate) style_rev: u64,
}

impl LineWidthKey {
    pub(crate) fn new(
        version: u64,
        font_family: impl Into<String>,
        font_size: f32,
        tab_width: usize,
        style_rev: u64,
    ) -> Self {
        Self {
            version,
            font_family: font_family.into(),
            font_size_bits: font_size.to_bits(),
            tab_width,
            style_rev,
        }
    }
}

/// Identity of the measured visual-row wrap cache.
///
/// Wrapped rows depend on the document version, viewport text width, font
/// family and effective size (including zoom), tab setting, word-wrap mode,
/// fold state and the syntax-style revision (bold/italic runs). When wrapping
/// is off the width is ignored because every visible line is one visual row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WrapKey {
    pub(crate) version: u64,
    pub(crate) width_bits: u32,
    pub(crate) font_family: String,
    pub(crate) font_size_bits: u32,
    pub(crate) tab_width: usize,
    pub(crate) word_wrap: bool,
    pub(crate) fold_rev: u64,
    pub(crate) style_rev: u64,
}

impl WrapKey {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        version: u64,
        available_width: f32,
        font_family: impl Into<String>,
        font_size: f32,
        tab_width: usize,
        word_wrap: bool,
        fold_rev: u64,
        style_rev: u64,
    ) -> Self {
        let width = if word_wrap {
            sanitize_width(available_width)
        } else {
            0.0
        };
        let font_size = if font_size.is_finite() {
            font_size.max(0.0)
        } else {
            0.0
        };
        Self {
            version,
            width_bits: width.to_bits(),
            font_family: font_family.into(),
            font_size_bits: font_size.to_bits(),
            tab_width,
            word_wrap,
            fold_rev,
            style_rev,
        }
    }

    /// Whether both keys describe the same layout inputs, ignoring the
    /// document version. Used to decide if visual rows can be updated
    /// incrementally for a single edit.
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.width_bits == other.width_bits
            && self.font_family == other.font_family
            && self.font_size_bits == other.font_size_bits
            && self.tab_width == other.tab_width
            && self.word_wrap == other.word_wrap
            && self.fold_rev == other.fold_rev
            && self.style_rev == other.style_rev
    }
}

/// Whether `cached` still describes the layout required by `current`.
pub(crate) fn wrap_cache_is_current(cached: Option<&WrapKey>, current: &WrapKey) -> bool {
    cached == Some(current)
}

/// Measured widths of every document line for one document version.
pub(crate) struct LineWidthCache {
    pub(crate) key: LineWidthKey,
    pub(crate) line_count: usize,
    pub(crate) widths: Vec<f32>,
    pub(crate) max_width: f32,
}

/// Whether `cache` can be updated incrementally for `key` / `line_count`.
///
/// Incremental updates are only valid when the cache is exactly one version
/// behind (a single edit); version jumps from macro playback or multiple
/// edits require a full re-measure so changed lines are never missed.
pub(crate) fn can_incrementally_update_line_widths(
    cache: &LineWidthCache,
    key: &LineWidthKey,
    line_count: usize,
) -> bool {
    cache.line_count == line_count
        && cache.widths.len() == line_count
        && cache.key.font_family == key.font_family
        && cache.key.font_size_bits == key.font_size_bits
        && cache.key.tab_width == key.tab_width
        && cache.key.style_rev == key.style_rev
        && cache.key.version.wrapping_add(1) == key.version
}

impl LineWidthCache {
    pub(crate) fn new(
        key: LineWidthKey,
        line_count: usize,
        mut measure: impl FnMut(usize) -> f32,
    ) -> Self {
        let widths: Vec<f32> = (0..line_count)
            .map(|line| sanitize_width(measure(line)))
            .collect();
        let max_width = widths.iter().copied().fold(0.0f32, f32::max);
        Self {
            key,
            line_count,
            widths,
            max_width,
        }
    }

    /// Re-measure `start..end` (exclusive) and refresh the cached maximum.
    pub(crate) fn update_range(
        &mut self,
        range: Range<usize>,
        mut measure: impl FnMut(usize) -> f32,
    ) {
        let start = range.start.min(self.widths.len());
        let end = range.end.min(self.widths.len());
        if start >= end {
            return;
        }
        let old_max = self.max_width;
        let mut max_may_be_stale = false;
        let mut new_max = 0.0f32;
        for (line, slot) in self.widths[start..end].iter_mut().enumerate() {
            let old = *slot;
            let new = sanitize_width(measure(start + line));
            if old >= old_max {
                max_may_be_stale = true;
            }
            new_max = new_max.max(new);
            *slot = new;
        }
        if max_may_be_stale {
            self.recompute_max();
        } else {
            self.max_width = old_max.max(new_max);
        }
    }

    pub(crate) fn recompute_max(&mut self) {
        self.max_width = self.widths.iter().copied().fold(0.0f32, f32::max);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct MapSource {
        widths: HashMap<&'static str, f32>,
        calls: HashMap<String, usize>,
    }

    impl MapSource {
        fn new(entries: &[(&'static str, f32)]) -> Self {
            Self {
                widths: entries.iter().copied().collect(),
                calls: HashMap::new(),
            }
        }

        fn calls(&self, grapheme: &str) -> usize {
            self.calls.get(grapheme).copied().unwrap_or(0)
        }
    }

    impl GraphemeWidthSource for MapSource {
        fn grapheme_width(&mut self, grapheme: &str) -> f32 {
            *self.calls.entry(grapheme.to_owned()).or_default() += 1;
            self.widths.get(grapheme).copied().unwrap_or(0.0)
        }
    }

    fn approx(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.001,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn measures_non_monospace_glyph_advances() {
        let mut metrics = TextMetrics::new(6.0, 8.0);
        let mut source = MapSource::new(&[("i", 4.0), ("W", 12.0), ("a", 7.0)]);
        approx(metrics.measure_line("iWa", 4, &mut source), 23.0);
        // Same character count with average-width approximation would be 18.
        assert_ne!(metrics.measure_line("WWW", 4, &mut source), 18.0);
        approx(metrics.measure_line("WWW", 4, &mut source), 36.0);
    }

    #[test]
    fn measures_tabs_to_next_tab_stop() {
        let mut metrics = TextMetrics::new(10.0, 10.0);
        let mut source = MapSource::new(&[("a", 7.0), ("b", 8.0), ("x", 10.0)]);
        // 'a' is 7 px, the tab advances to the next 4-space stop (40 px).
        approx(metrics.measure_line("a\tb", 4, &mut source), 48.0);
        // A tab at an exact stop moves to the following stop.
        approx(metrics.measure_line("xxxx\t", 4, &mut source), 80.0);
        approx(metrics.measure_line("xxxx\tx", 4, &mut source), 90.0);
        approx(metrics.measure_line("\t\t", 4, &mut source), 80.0);
        // Tabs still advance relative to measured CJK widths.
        let mut cjk = MapSource::new(&[("あ", 16.0)]);
        approx(metrics.measure_line("あ\t", 4, &mut cjk), 40.0);
    }

    #[test]
    fn tab_stops_follow_tab_width_2_4_and_8() {
        let mut metrics = TextMetrics::new(10.0, 10.0);
        let mut source = MapSource::new(&[
            ("a", 10.0),
            ("b", 10.0),
            ("c", 10.0),
            ("d", 10.0),
            ("e", 10.0),
            ("f", 10.0),
            ("g", 10.0),
            ("h", 10.0),
        ]);
        // Tab width 2 columns (20 px between stops).
        approx(metrics.measure_line("\t", 2, &mut source), 20.0);
        approx(metrics.measure_line("a\t", 2, &mut source), 20.0);
        approx(metrics.measure_line("ab\t", 2, &mut source), 40.0);
        approx(metrics.measure_line("abc\t", 2, &mut source), 40.0);
        approx(metrics.measure_line("\t\t", 2, &mut source), 40.0);
        // Tab width 4 columns.
        approx(metrics.measure_line("\t", 4, &mut source), 40.0);
        approx(metrics.measure_line("a\t", 4, &mut source), 40.0);
        approx(metrics.measure_line("abcd\t", 4, &mut source), 80.0);
        // Tab width 8 columns.
        approx(metrics.measure_line("\t", 8, &mut source), 80.0);
        approx(metrics.measure_line("abcd\t", 8, &mut source), 80.0);
        approx(metrics.measure_line("abcdefg\t", 8, &mut source), 80.0);
        approx(metrics.measure_line("abcdefgh\t", 8, &mut source), 160.0);
    }

    #[test]
    fn tabs_affect_caret_and_click_positions_by_tab_width() {
        let mut source = MapSource::new(&[("a", 10.0), ("b", 10.0)]);
        let mut metrics = TextMetrics::new(10.0, 10.0);
        // Width 4: a=10, tab advances to 40 (30 px), b=10.
        let (x, advance) = metrics.caret_geometry("a\tb", 0, 4, &mut source);
        approx(x, 0.0);
        approx(advance, 10.0);
        let (x, advance) = metrics.caret_geometry("a\tb", 1, 4, &mut source);
        approx(x, 10.0);
        approx(advance, 30.0);
        let (x, advance) = metrics.caret_geometry("a\tb", 2, 4, &mut source);
        approx(x, 40.0);
        approx(advance, 10.0);
        let (x, advance) = metrics.caret_geometry("a\tb", 3, 4, &mut source);
        approx(x, 50.0);
        approx(advance, 10.0);
        // Click targets: tab midpoint is 25, so 20 stays before and 30 after.
        assert_eq!(metrics.char_col_at_x("a\tb", 20.0, 4, &mut source), 1);
        assert_eq!(metrics.char_col_at_x("a\tb", 30.0, 4, &mut source), 2);
        // Width 8: tab spans 10..80, so target 40 is still before the tab.
        let (x, advance) = metrics.caret_geometry("a\tb", 2, 8, &mut source);
        approx(x, 80.0);
        approx(advance, 10.0);
        assert_eq!(metrics.char_col_at_x("a\tb", 40.0, 8, &mut source), 1);
        assert_eq!(metrics.char_col_at_x("a\tb", 50.0, 8, &mut source), 2);
        // Width 2: after "a" (10) the tab stops at 20.
        let (x, advance) = metrics.caret_geometry("a\tb", 1, 2, &mut source);
        approx(x, 10.0);
        approx(advance, 10.0);
        assert_eq!(metrics.char_col_at_x("a\tb", 12.0, 2, &mut source), 1);
        assert_eq!(metrics.char_col_at_x("a\tb", 18.0, 2, &mut source), 2);
    }

    #[test]
    fn wrap_boundaries_change_with_tab_width() {
        let mut metrics = TextMetrics::new(10.0, 10.0);
        let mut source = MapSource::new(&[
            ("a", 10.0),
            ("b", 10.0),
            ("c", 10.0),
            ("d", 10.0),
            (" ", 10.0),
        ]);
        // "a" + tab + "cd": total 40 on width 2, 60 on width 4, 100 on width 8.
        assert_eq!(
            metrics.wrap_line("a\tcd", 50.0, 2, &mut source),
            vec![(0, 4)]
        );
        assert_eq!(
            metrics.wrap_line("a\tcd", 50.0, 4, &mut source),
            vec![(0, 2), (2, 4)]
        );
        assert_eq!(
            metrics.wrap_line("a\tcd", 50.0, 8, &mut source),
            vec![(0, 1), (1, 2), (2, 4)]
        );
        // Exact boundary at the next tab stop fits on the row.
        assert_eq!(metrics.wrap_line("a\t", 40.0, 4, &mut source), vec![(0, 2)]);
        assert_eq!(
            metrics.wrap_line("a\t", 39.0, 4, &mut source),
            vec![(0, 1), (1, 2)]
        );
    }

    #[test]
    fn tab_width_zero_and_extreme_values_are_defended() {
        assert_eq!(normalized_tab_width(0), 1);
        assert_eq!(normalized_tab_width(usize::MAX), MAX_TAB_WIDTH);
        let mut metrics = TextMetrics::new(10.0, 10.0);
        let mut source = MapSource::new(&[("a", 10.0), ("b", 10.0)]);
        // Zero falls back to one column instead of dividing by zero.
        approx(metrics.measure_line("\t", 0, &mut source), 10.0);
        approx(metrics.measure_line("a\tb", 0, &mut source), 30.0);
        // Extreme widths clamp to the maximum and stay finite.
        let extreme = metrics.measure_line("\t", usize::MAX, &mut source);
        assert!(extreme.is_finite());
        approx(extreme, 10.0 * MAX_TAB_WIDTH as f32);
        approx(
            metrics.measure_line("a\tb", usize::MAX, &mut source),
            10.0 * MAX_TAB_WIDTH as f32 + 10.0,
        );
        assert!(tab_advance_px(f32::NAN, 10.0, 4).is_finite());
        approx(tab_advance_px(f32::NAN, 10.0, 4), 40.0);
        approx(tab_advance_px(0.0, f32::NAN, 4), 0.0);
        // Wrapping with zero/extreme tab widths remains finite and terminating.
        let wrapped_zero = metrics.wrap_line("a\tb", 10.0, 0, &mut source);
        assert_eq!(wrapped_zero, vec![(0, 1), (1, 2), (2, 3)]);
        let wrapped_extreme = metrics.wrap_line("a\tb", 10.0, usize::MAX, &mut source);
        assert_eq!(wrapped_extreme, vec![(0, 1), (1, 2), (2, 3)]);
    }

    #[test]
    fn tab_advance_stays_finite_when_f32_conversion_overflows() {
        // space_width * tab_width fits in f64 but converting to f32 overflows.
        assert_eq!(tab_advance_px(0.0, f32::MAX, 256), 0.0);
        assert_eq!(tab_advance_px(f32::MAX, f32::MAX, 4), 0.0);
        // Finite results near the f32 limit remain finite.
        let advance = tab_advance_px(0.0, f32::MAX, 1);
        assert!(advance.is_finite());
        assert!(advance > 0.0);
    }

    #[test]
    fn tab_advance_ignores_accumulated_f32_rounding_near_stops() {
        let space = 3.0722299_f32;
        let tab = space * 8.0;
        // Eight accumulated space advances land a fraction of a pixel below
        // the exact stop in f32.
        let mut x = 0.0f32;
        for _ in 0..8 {
            x += space;
        }
        assert!(x < tab);
        // The tab must still jump a full tab width to the following stop,
        // not take the tiny remaining gap to this stop.
        approx(tab_advance_px(x, space, 8), tab);
        approx(tab_advance_px(tab, space, 8), tab);
        // A clearly sub-stop position keeps its exact remaining advance.
        approx(tab_advance_px(tab * 0.5, space, 8), tab * 0.5);
    }

    #[test]
    fn measures_wide_and_combining_clusters() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source =
            MapSource::new(&[("あ", 16.0), ("😀", 18.0), ("e\u{0301}", 9.0), ("x", 7.0)]);
        approx(metrics.measure_line("あ😀", 4, &mut source), 34.0);
        approx(metrics.measure_line("e\u{0301}x", 4, &mut source), 16.0);
        // Two code points in one grapheme cluster still shape as one advance.
        let (x, advance) = metrics.caret_geometry("e\u{0301}x", 2, 4, &mut source);
        approx(x, 9.0);
        approx(advance, 7.0);
        let (x, advance) = metrics.caret_geometry("あx", 1, 4, &mut source);
        approx(x, 16.0);
        approx(advance, 7.0);
        // At the line end use one space advance.
        let (x, advance) = metrics.caret_geometry("あ", 1, 4, &mut source);
        approx(x, 16.0);
        approx(advance, 8.0);
    }

    #[test]
    fn caches_measured_advances_per_grapheme() {
        let mut metrics = TextMetrics::new(6.0, 8.0);
        let mut source = MapSource::new(&[("a", 5.0), ("b", 6.0), ("あ", 12.0)]);
        let first = metrics.measure_line("a\tb a\tb", 4, &mut source);
        let second = metrics.measure_line("a\tb a\tb", 4, &mut source);
        approx(first, second);
        assert_eq!(source.calls("a"), 1);
        assert_eq!(source.calls("b"), 1);
        assert_eq!(source.calls("\t"), 0);

        metrics.measure_line("ああ", 4, &mut source);
        metrics.measure_line("ああ", 4, &mut source);
        assert_eq!(source.calls("あ"), 1);

        // Configuring a new font drops the cached advances.
        metrics.configure(7.0, 9.0);
        metrics.measure_line("a", 4, &mut source);
        assert_eq!(source.calls("a"), 2);
    }

    #[test]
    fn computes_horizontal_extent_with_carets_and_virtual_space() {
        approx(horizontal_scroll_extent(100.0, &[], 8.0), 100.0);
        approx(horizontal_scroll_extent(100.0, &[20.0], 8.0), 100.0);
        approx(horizontal_scroll_extent(98.0, &[98.0], 8.0), 106.0);
        // The widest of primary and secondary carets matters.
        approx(horizontal_scroll_extent(100.0, &[20.0, 120.0], 8.0), 128.0);

        let virtual_x = virtual_caret_x(30.0, 6.0, 3);
        approx(virtual_x, 48.0);
        approx(horizontal_scroll_extent(40.0, &[virtual_x], 6.0), 54.0);

        approx(max_scroll_x(128.0, 200.0), 0.0);
        approx(max_scroll_x(128.0, 100.0), 28.0);
        approx(max_scroll_x(0.0, 100.0), 0.0);
        approx(max_scroll_x(f32::NAN, 100.0), 0.0);
    }

    #[test]
    fn follows_caret_with_measured_advance() {
        // Visible without scrolling.
        approx(follow_caret_scroll_x(20.0, 8.0, 0.0, 100.0), 0.0);
        // Scroll right just enough to show the wide grapheme.
        approx(follow_caret_scroll_x(95.0, 8.0, 0.0, 100.0), 3.0);
        approx(follow_caret_scroll_x(95.0, 16.0, 0.0, 100.0), 11.0);
        // Scroll left when the caret moves before the viewport.
        approx(follow_caret_scroll_x(40.0, 8.0, 50.0, 100.0), 40.0);
        // Already visible inside the scrolled viewport.
        approx(follow_caret_scroll_x(120.0, 8.0, 50.0, 100.0), 50.0);
        approx(follow_caret_scroll_x(145.0, 8.0, 50.0, 100.0), 53.0);
        // No right adjustment when the viewport has zero width.
        approx(follow_caret_scroll_x(145.0, 8.0, 50.0, 0.0), 50.0);
    }

    #[test]
    fn line_width_cache_tracks_max_and_updates_ranges() {
        let mut measured = Vec::new();
        let widths = [10.0, 50.0, 20.0];
        let mut cache =
            LineWidthCache::new(LineWidthKey::new(1, "monospace", 14.0, 4, 0), 3, |line| {
                measured.push(line);
                widths[line]
            });
        assert_eq!(measured, vec![0, 1, 2]);
        approx(cache.max_width, 50.0);

        measured.clear();
        cache.update_range(1..2, |line| {
            measured.push(line);
            15.0
        });
        assert_eq!(measured, vec![1]);
        approx(cache.widths[1], 15.0);
        approx(cache.max_width, 20.0);

        // Empty and out-of-bounds ranges are no-ops.
        cache.update_range(2..2, |_| panic!("should not measure"));
        cache.update_range(10..20, |_| panic!("should not measure"));
        approx(cache.max_width, 20.0);

        // NaN values never poison the cached maximum.
        cache.update_range(0..1, |_| f32::NAN);
        approx(cache.widths[0], 0.0);
        approx(cache.max_width, 20.0);
    }

    #[test]
    fn fallback_widths_use_unicode_columns() {
        approx(fallback_grapheme_width("a", 8.0, 8.0), 8.0);
        approx(fallback_grapheme_width("あ", 8.0, 8.0), 16.0);
        approx(fallback_grapheme_width("😀", 8.0, 8.0), 16.0);
        approx(fallback_grapheme_width("e\u{0301}", 8.0, 8.0), 8.0);
        approx(fallback_grapheme_width("\t", 8.0, 8.0), 0.0);
    }
    #[test]
    fn incremental_line_width_reuse_requires_single_version_step() {
        let key = LineWidthKey::new(10, "TestFont", 14.0, 4, 0);
        let cache = LineWidthCache::new(key.clone(), 2, |line| (line + 1) as f32 * 10.0);
        assert!(can_incrementally_update_line_widths(
            &cache,
            &LineWidthKey::new(11, "TestFont", 14.0, 4, 0),
            2
        ));
        // A version jump (macro playback / multiple edits) must re-measure all.
        assert!(!can_incrementally_update_line_widths(
            &cache,
            &LineWidthKey::new(12, "TestFont", 14.0, 4, 0),
            2
        ));
        assert!(!can_incrementally_update_line_widths(
            &cache,
            &LineWidthKey::new(11, "OtherFont", 14.0, 4, 0),
            2
        ));
        assert!(!can_incrementally_update_line_widths(
            &cache,
            &LineWidthKey::new(11, "TestFont", 16.0, 4, 0),
            2
        ));
        // Tab width changes must invalidate cached line widths.
        assert!(!can_incrementally_update_line_widths(
            &cache,
            &LineWidthKey::new(11, "TestFont", 14.0, 8, 0),
            2
        ));
        assert!(!can_incrementally_update_line_widths(
            &cache,
            &LineWidthKey::new(11, "TestFont", 14.0, 4, 0),
            3
        ));
    }

    #[test]
    fn update_range_keeps_max_correct_when_max_line_changes() {
        let key = LineWidthKey::new(1, "TestFont", 14.0, 4, 0);
        let widths = [10.0f32, 50.0, 20.0];
        let mut cache = LineWidthCache::new(key, 3, |line| widths[line]);
        let mut replacements = [10.0f32, 5.0, 20.0];
        cache.update_range(1..2, |line| replacements[line]);
        approx(cache.max_width, 20.0);
        // Shrinking a non-maximum line keeps the old maximum.
        replacements[2] = 15.0;
        cache.update_range(2..3, |line| replacements[line]);
        approx(cache.max_width, 15.0);
        // Growing a line above the old maximum updates it without a shrink.
        replacements[0] = 40.0;
        cache.update_range(0..1, |line| replacements[line]);
        approx(cache.max_width, 40.0);
        assert_eq!(cache.widths, vec![40.0, 5.0, 15.0]);
    }

    #[test]
    fn wrap_prefers_measured_width_over_character_count() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = MapSource::new(&[("i", 4.0), ("W", 12.0), ("a", 7.0), (" ", 8.0)]);
        let mut wrapped = |text, width| metrics.wrap_line(text, width, 4, &mut source);
        // i+i+W = 4+4+12 = 20 fits exactly; a char-count split by average width
        // would cut in a different place.
        assert_eq!(wrapped("iiWW", 20.0), vec![(0, 3), (3, 4)]);
        assert_eq!(wrapped("iiWW", 19.0), vec![(0, 2), (2, 3), (3, 4)]);
        assert_eq!(wrapped("WWW", 24.0), vec![(0, 2), (2, 3)]);
        assert_eq!(wrapped("WWW", 23.0), vec![(0, 1), (1, 2), (2, 3)]);
    }

    #[test]
    fn wrap_handles_tabs_and_exact_width_boundaries() {
        let mut metrics = TextMetrics::new(10.0, 10.0);
        let mut source = MapSource::new(&[
            ("a", 10.0),
            ("b", 10.0),
            ("c", 10.0),
            ("d", 10.0),
            (" ", 10.0),
        ]);
        let mut wrapped = |text, width| metrics.wrap_line(text, width, 4, &mut source);
        // "ab" (20) + tab to the next 40px stop + "c" (10) = 50.
        assert_eq!(wrapped("ab\tcd", 60.0), vec![(0, 5)]);
        // At 50px the tab boundary moves the whole "cd" word to the next row.
        assert_eq!(wrapped("ab\tcd", 50.0), vec![(0, 3), (3, 5)]);
        // A tab at the start of a row resets to the next tab stop.
        assert_eq!(wrapped("\tcd", 40.0), vec![(0, 1), (1, 3)]);
        assert_eq!(wrapped("\tcd", 30.0), vec![(0, 1), (1, 3)]);
        // Leading tab stays with the following word when it fits partially.
        assert_eq!(wrapped("\tcd", 50.0), vec![(0, 2), (2, 3)]);
    }

    #[test]
    fn wrap_handles_cjk_emoji_and_combining_clusters() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = MapSource::new(&[
            ("あ", 16.0),
            ("😀", 18.0),
            ("e\u{301}", 9.0),
            ("x", 7.0),
            (" ", 8.0),
        ]);
        // 32px fits two CJK glyphs exactly and wraps at grapheme boundaries.
        assert_eq!(
            metrics.wrap_line("あああ", 32.0, 4, &mut source),
            vec![(0, 2), (2, 3)]
        );
        assert_eq!(
            metrics.wrap_line("あああ", 33.0, 4, &mut source),
            vec![(0, 2), (2, 3)]
        );
        // A combining sequence stays in one cluster and is never split.
        assert_eq!(
            metrics.wrap_line("e\u{301}x", 10.0, 4, &mut source),
            vec![(0, 2), (2, 3)]
        );
        // Emoji cluster (18px) plus CJK (16px) does not fit in 35px.
        assert_eq!(
            metrics.wrap_line("e\u{301}あ😀", 35.0, 4, &mut source),
            vec![(0, 3), (3, 4)]
        );
        // Mixed widths fit exactly at 25px (9 + 16).
        assert_eq!(
            metrics.wrap_line("e\u{301}あ😀x", 25.0, 4, &mut source),
            vec![(0, 3), (3, 5)]
        );
    }

    #[test]
    fn wrap_prefers_whitespace_boundaries_and_forced_splits() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = MapSource::new(&[
            ("a", 8.0),
            ("b", 8.0),
            ("c", 8.0),
            ("d", 8.0),
            ("e", 8.0),
            ("f", 8.0),
            (" ", 8.0),
        ]);
        let mut wrapped = |text, width| metrics.wrap_line(text, width, 4, &mut source);
        // Break after the space so the whole word moves together.
        assert_eq!(wrapped("ab cd", 24.0), vec![(0, 3), (3, 5)]);
        // A word wider than the row is split at grapheme boundaries.
        assert_eq!(wrapped("abcdef", 24.0), vec![(0, 3), (3, 6)]);
        // A whitespace run stays together at the end of the row.
        assert_eq!(wrapped("ab  cd", 32.0), vec![(0, 4), (4, 6)]);
        // Leading whitespace stays with the word instead of forming an empty row.
        assert_eq!(wrapped("  abcdef", 24.0), vec![(0, 3), (3, 6), (6, 8)]);
        assert_eq!(wrapped("", 24.0), vec![(0, 0)]);
    }

    #[test]
    fn wrap_is_safe_with_narrow_and_wide_content() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = MapSource::new(&[("a", 8.0), ("b", 8.0), ("あ", 16.0), ("😀", 30.0)]);
        // A grapheme wider than the row still occupies its own row.
        assert_eq!(
            metrics.wrap_line("あb", 2.0, 4, &mut source),
            vec![(0, 1), (1, 2)]
        );
        assert_eq!(
            metrics.wrap_line("😀a", 20.0, 4, &mut source),
            vec![(0, 1), (1, 2)]
        );
        // Zero width falls back to one grapheme per row without looping.
        assert_eq!(
            metrics.wrap_line("ab", 0.0, 4, &mut source),
            vec![(0, 1), (1, 2)]
        );
        assert_eq!(
            metrics.wrap_line("ab", f32::NAN, 4, &mut source),
            vec![(0, 1), (1, 2)]
        );
    }

    #[test]
    fn char_col_at_x_uses_measured_grapheme_midpoints() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = MapSource::new(&[("i", 4.0), ("W", 12.0), ("a", 7.0)]);
        // Boundaries at x = 0, 4, 16, 23.
        assert_eq!(metrics.char_col_at_x("iWa", 1.0, 4, &mut source), 0);
        assert_eq!(metrics.char_col_at_x("iWa", 3.0, 4, &mut source), 1);
        assert_eq!(metrics.char_col_at_x("iWa", 15.0, 4, &mut source), 2);
        assert_eq!(metrics.char_col_at_x("iWa", 22.0, 4, &mut source), 3);
        assert_eq!(metrics.char_col_at_x("iWa", 100.0, 4, &mut source), 3);
        assert_eq!(metrics.char_col_at_x("", 5.0, 4, &mut source), 0);
    }

    #[test]
    fn wrap_cache_key_invalidates_on_layout_changes() {
        let base = WrapKey::new(1, 200.0, "TestFont", 14.0, 4, true, 0, 0);
        assert!(wrap_cache_is_current(Some(&base), &base));
        assert!(!wrap_cache_is_current(None, &base));
        // Document version.
        let other = base.clone();
        assert_ne!(
            WrapKey::new(2, 200.0, "TestFont", 14.0, 4, true, 0, 0),
            other
        );
        // Available width.
        assert_ne!(
            WrapKey::new(1, 250.0, "TestFont", 14.0, 4, true, 0, 0),
            base
        );
        // Font family.
        assert_ne!(
            WrapKey::new(1, 200.0, "OtherFont", 14.0, 4, true, 0, 0),
            base
        );
        // Font size / zoom.
        assert_ne!(
            WrapKey::new(1, 200.0, "TestFont", 16.0, 4, true, 0, 0),
            base
        );
        // Tab setting.
        assert_ne!(
            WrapKey::new(1, 200.0, "TestFont", 14.0, 8, true, 0, 0),
            base
        );
        // Wrap mode.
        assert_ne!(
            WrapKey::new(1, 200.0, "TestFont", 14.0, 4, false, 0, 0),
            base
        );
        // Fold revision.
        assert_ne!(
            WrapKey::new(1, 200.0, "TestFont", 14.0, 4, true, 1, 0),
            base
        );
        // When wrapping is off, width changes keep the cached layout valid.
        let unwrapped = WrapKey::new(1, 200.0, "TestFont", 14.0, 4, false, 0, 0);
        let resized = WrapKey::new(1, 300.0, "TestFont", 14.0, 4, false, 0, 0);
        assert!(wrap_cache_is_current(Some(&unwrapped), &resized));
    }

    #[test]
    fn wrap_key_same_layout_ignores_only_document_version() {
        let base = WrapKey::new(1, 200.0, "TestFont", 14.0, 4, true, 0, 0);
        assert!(base.same_layout(&WrapKey::new(2, 200.0, "TestFont", 14.0, 4, true, 0, 0)));
        assert!(!base.same_layout(&WrapKey::new(2, 250.0, "TestFont", 14.0, 4, true, 0, 0)));
        assert!(!base.same_layout(&WrapKey::new(2, 200.0, "OtherFont", 14.0, 4, true, 0, 0)));
        assert!(!base.same_layout(&WrapKey::new(2, 200.0, "TestFont", 16.0, 4, true, 0, 0)));
        assert!(!base.same_layout(&WrapKey::new(2, 200.0, "TestFont", 14.0, 8, true, 0, 0)));
        assert!(!base.same_layout(&WrapKey::new(2, 200.0, "TestFont", 14.0, 4, false, 0, 0)));
        assert!(!base.same_layout(&WrapKey::new(2, 200.0, "TestFont", 14.0, 4, true, 1, 0)));
    }
    #[test]
    fn digit_label_width_uses_measured_digit_advances() {
        let mut metrics = TextMetrics::new(7.0, 8.0);
        let mut source = MapSource::new(&[("0", 6.0), ("1", 5.0), ("2", 9.0), ("9", 10.0)]);
        metrics.preload_digits(&mut source);
        // Proportional digits sum their own advances, not count * reference.
        approx(metrics.digit_label_width("12"), 14.0);
        approx(metrics.digit_label_width("209"), 25.0);
        approx(metrics.digit_label_width("1"), 5.0);
        approx(metrics.digit_label_width("99999"), 50.0);
        // An empty label has no width.
        approx(metrics.digit_label_width(""), 0.0);
    }

    fn gutter_layout(line_count: usize, dynamic_width: bool) -> GutterLayout {
        GutterLayout {
            show_line_numbers: true,
            dynamic_width,
            line_count,
            bookmark_visible: true,
            bookmark_width: 12.0,
            fold_marker_width: 14.0,
            number_padding: LINE_NUMBER_PADDING,
            min_number_width: MIN_LINE_NUMBER_WIDTH,
        }
    }

    #[test]
    fn gutter_width_tracks_digit_count_and_dynamic_setting() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = MapSource::new(&[
            ("0", 8.0),
            ("1", 8.0),
            ("2", 8.0),
            ("3", 8.0),
            ("4", 8.0),
            ("5", 8.0),
            ("6", 8.0),
            ("7", 8.0),
            ("8", 8.0),
            ("9", 8.0),
        ]);
        metrics.preload_digits(&mut source);
        let measure = |label: &str| metrics.digit_label_width(label);

        // Dynamic width grows when the line count gains a digit.
        let nine = line_number_gutter_width(&gutter_layout(9, true), measure);
        let ten = line_number_gutter_width(&gutter_layout(10, true), measure);
        let hundred = line_number_gutter_width(&gutter_layout(100, true), measure);
        // bookmark 12 + fold 14 + max(number_width + 12, 24)
        approx(nine, 12.0 + 14.0 + 24.0);
        approx(ten, 12.0 + 14.0 + 28.0);
        approx(hundred, 12.0 + 14.0 + 36.0);
        assert!(ten > nine);
        assert!(hundred > ten);

        // Fixed width reserves five digits regardless of line count.
        let fixed_nine = line_number_gutter_width(&gutter_layout(9, false), measure);
        let fixed_hundred = line_number_gutter_width(&gutter_layout(100, false), measure);
        approx(fixed_nine, 12.0 + 14.0 + 52.0);
        approx(fixed_nine, fixed_hundred);
        // Documents exceeding the reserved digits still grow.
        let fixed_large = line_number_gutter_width(&gutter_layout(100_000, false), measure);
        approx(fixed_large, 12.0 + 14.0 + 60.0);
    }

    #[test]
    fn gutter_width_uses_widest_label_for_proportional_digits() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = MapSource::new(&[("0", 4.0), ("1", 4.0), ("9", 10.0)]);
        metrics.preload_digits(&mut source);
        let measure = |label: &str| metrics.digit_label_width(label);
        // With line_count=111 the raw maximum label "111" is only 12px, while
        // "99" is 20px; the gutter must size for the widest label in 1..=111.
        approx(metrics.digit_label_width("111"), 12.0);
        approx(metrics.digit_label_width("99"), 20.0);
        let dynamic = line_number_gutter_width(&gutter_layout(111, true), measure);
        // number area = widest label 20 + padding 12 = 32
        approx(dynamic, 12.0 + 14.0 + 32.0);

        // Fixed width reserves five digits using the widest digit width
        // (9 = 10px) in every position: 5 * 10 + padding 12.
        let fixed = line_number_gutter_width(&gutter_layout(111, false), measure);
        approx(fixed, 12.0 + 14.0 + (5.0 * 10.0 + 12.0));
    }

    #[test]
    fn gutter_width_includes_bookmark_margin_and_padding() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = MapSource::new(&[("0", 8.0), ("1", 8.0), ("9", 8.0)]);
        metrics.preload_digits(&mut source);
        let measure = |label: &str| metrics.digit_label_width(label);

        let mut layout = gutter_layout(100, true);
        // Width of "100" + padding 12 is 36, which dominates the 24 minimum.
        approx(
            line_number_gutter_width(&layout, measure),
            12.0 + 14.0 + 36.0,
        );

        // Hiding the bookmark strip removes its width.
        layout.bookmark_visible = false;
        approx(line_number_gutter_width(&layout, measure), 14.0 + 36.0);

        // Extra padding is reflected in the number area.
        layout.bookmark_visible = true;
        layout.number_padding = 20.0;
        approx(
            line_number_gutter_width(&layout, measure),
            12.0 + 14.0 + 44.0,
        );

        // Hiding the line numbers collapses the entire gutter.
        layout.show_line_numbers = false;
        approx(line_number_gutter_width(&layout, measure), 0.0);
    }

    #[test]
    fn gutter_width_defends_against_zero_and_invalid_values() {
        let mut layout = gutter_layout(100, true);
        // NaN/negative measurement falls back to padding/minimum only.
        layout.min_number_width = 0.0;
        layout.bookmark_width = f32::NAN;
        layout.fold_marker_width = -4.0;
        layout.number_padding = f32::INFINITY;
        approx(line_number_gutter_width(&layout, |_| f32::NAN), 0.0);
        approx(line_number_gutter_width(&layout, |_| -10.0), 0.0);

        // A zero-width glyph keeps the minimum number area.
        layout.min_number_width = MIN_LINE_NUMBER_WIDTH;
        layout.number_padding = 0.0;
        approx(
            line_number_gutter_width(&layout, |_| 0.0),
            MIN_LINE_NUMBER_WIDTH,
        );
    }

    #[test]
    fn edge_line_uses_measured_space_width_and_scales_with_font() {
        // Scintilla convention: edge x = column * measured space advance.
        approx(edge_line_x(80, 7.5), 600.0);
        approx(edge_line_x(1, 7.5), 7.5);
        // Column zero (edge disabled) sits at the text origin.
        approx(edge_line_x(0, 7.5), 0.0);

        // A different font (larger space advance) moves the guide.
        let regular = edge_line_x(80, 7.5);
        let larger_font = edge_line_x(80, 10.0);
        let zoomed = edge_line_x(80, 7.5 * 1.5);
        approx(larger_font, 800.0);
        approx(zoomed, 900.0);
        assert!(larger_font > regular);
        assert!(zoomed > regular);

        // Invalid or missing space advances never produce NaN/inf positions.
        approx(edge_line_x(80, f32::NAN), 0.0);
        approx(edge_line_x(80, -5.0), 0.0);
        approx(edge_line_x(80, 0.0), 0.0);
        approx(edge_line_x(usize::MAX, f32::INFINITY), 0.0);
    }

    #[test]
    fn reconfiguring_font_updates_gutter_digits_and_edge_scale() {
        let mut metrics = TextMetrics::new(6.0, 8.0);
        let mut source = MapSource::new(&[("1", 7.0), ("2", 7.0), ("9", 7.0)]);
        metrics.preload_digits(&mut source);
        approx(
            line_number_gutter_width(&gutter_layout(12, true), |label| {
                metrics.digit_label_width(label)
            }),
            12.0 + 14.0 + 26.0,
        );
        approx(edge_line_x(10, metrics.space_width()), 60.0);

        // Zoom/font change: configure drops cached advances and new widths are
        // measured on next preload.
        let mut zoomed = MapSource::new(&[("1", 10.5), ("2", 10.5), ("9", 10.5)]);
        metrics.configure(9.0, 12.0);
        metrics.preload_digits(&mut zoomed);
        approx(
            line_number_gutter_width(&gutter_layout(12, true), |label| {
                metrics.digit_label_width(label)
            }),
            12.0 + 14.0 + 33.0,
        );
        approx(edge_line_x(10, metrics.space_width()), 90.0);

        // Degenerate measurements fall back to the one-pixel minimum so the
        // gutter and edge stay finite.
        metrics.configure(0.0, 0.0);
        approx(metrics.space_width(), 1.0);
        assert!(metrics.digit_label_width("12").is_finite());
        assert!(edge_line_x(80, metrics.space_width()).is_finite());
    }

    fn style_bits(style: GlyphStyle) -> u8 {
        u8::from(style.bold) | (u8::from(style.italic) << 1)
    }

    struct StyledSource {
        normal: HashMap<&'static str, f32>,
        bold: HashMap<&'static str, f32>,
        italic: HashMap<&'static str, f32>,
        shaped: HashMap<(String, u8), Vec<f32>>,
        grapheme_calls: HashMap<(String, u8), usize>,
        shaped_calls: HashMap<(String, u8), usize>,
    }

    impl StyledSource {
        fn new() -> Self {
            Self {
                normal: HashMap::new(),
                bold: HashMap::new(),
                italic: HashMap::new(),
                shaped: HashMap::new(),
                grapheme_calls: HashMap::new(),
                shaped_calls: HashMap::new(),
            }
        }

        fn normal(mut self, entries: &[(&'static str, f32)]) -> Self {
            self.normal.extend(entries.iter().copied());
            self
        }

        fn bold(mut self, entries: &[(&'static str, f32)]) -> Self {
            self.bold.extend(entries.iter().copied());
            self
        }

        fn italic(mut self, entries: &[(&'static str, f32)]) -> Self {
            self.italic.extend(entries.iter().copied());
            self
        }

        fn shaped(mut self, text: &str, style: GlyphStyle, advances: &[f32]) -> Self {
            self.shaped
                .insert((text.to_owned(), style_bits(style)), advances.to_vec());
            self
        }

        fn shaped_calls(&self, text: &str, style: GlyphStyle) -> usize {
            self.shaped_calls
                .get(&(text.to_owned(), style_bits(style)))
                .copied()
                .unwrap_or(0)
        }
    }

    impl GraphemeWidthSource for StyledSource {
        fn grapheme_width(&mut self, grapheme: &str) -> f32 {
            self.styled_grapheme_width(grapheme, GlyphStyle::NORMAL)
        }

        fn styled_grapheme_width(&mut self, grapheme: &str, style: GlyphStyle) -> f32 {
            *self
                .grapheme_calls
                .entry((grapheme.to_owned(), style_bits(style)))
                .or_default() += 1;
            let table = if style.bold {
                &self.bold
            } else if style.italic {
                &self.italic
            } else {
                &self.normal
            };
            table
                .get(grapheme)
                .or_else(|| self.normal.get(grapheme))
                .copied()
                .unwrap_or(0.0)
        }

        fn shaped_run_advances(&mut self, text: &str, style: GlyphStyle) -> Option<Vec<f32>> {
            *self
                .shaped_calls
                .entry((text.to_owned(), style_bits(style)))
                .or_default() += 1;
            self.shaped
                .get(&(text.to_owned(), style_bits(style)))
                .cloned()
        }
    }

    #[test]
    fn styled_measurements_reflect_bold_and_italic_widths() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = StyledSource::new()
            .normal(&[("a", 8.0), ("b", 8.0), (" ", 8.0)])
            .bold(&[("b", 12.0), (" ", 9.0)])
            .italic(&[("a", 7.0), ("b", 9.0)]);
        let bold_b = [StyleSpan {
            start: 1,
            end: 3,
            style: GlyphStyle {
                bold: true,
                italic: false,
            },
            run: RunKey::default(),
        }];
        let italic_a = [StyleSpan {
            start: 0,
            end: 1,
            style: GlyphStyle {
                bold: false,
                italic: true,
            },
            run: RunKey::default(),
        }];

        // "abb": 8 + 12 + 12 = 32 with bold "bb", 24 unstyle.
        approx(
            metrics.measure_line_styled("abb", 4, &bold_b, &mut source),
            32.0,
        );
        approx(metrics.measure_line("abb", 4, &mut source), 24.0);
        approx(
            metrics.measure_line_styled("ab", 4, &italic_a, &mut source),
            15.0,
        );

        // Caret x and midpoint hit-testing use the same styled advances:
        // boundaries at 0, 8, 20, 32.
        let (x, advance) = metrics.caret_geometry_styled("abb", 2, 4, &bold_b, &mut source);
        approx(x, 20.0);
        approx(advance, 12.0);
        assert_eq!(
            metrics.char_col_at_x_styled("abb", 15.0, 4, &bold_b, &mut source),
            2
        );

        // At 28px the bold "bb" (24 + 8 = 32) must wrap after "ab", while the
        // unstyled line (24px) fits on one row.
        assert_eq!(
            metrics.wrap_line_styled("abb", 28.0, 4, &bold_b, &mut source),
            vec![(0, 2), (2, 3)]
        );
        assert_eq!(
            metrics.wrap_line_styled("abb", 28.0, 4, &[], &mut source),
            vec![(0, 3)]
        );
        // Styles keep independent grapheme caches: "b" normal and bold each
        // were measured once despite repeated use.
        assert_eq!(
            source
                .grapheme_calls
                .get(&(
                    "b".to_owned(),
                    style_bits(GlyphStyle {
                        bold: true,
                        italic: false,
                    })
                ))
                .copied(),
            Some(1)
        );
        assert_eq!(
            source.grapheme_calls.get(&("b".to_owned(), 0)).copied(),
            Some(1)
        );
    }

    #[test]
    fn styled_tabs_use_style_space_width_and_document_tab_width() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = StyledSource::new()
            .normal(&[("a", 8.0), ("b", 8.0), ("c", 8.0), ("d", 8.0), (" ", 8.0)])
            .bold(&[("a", 10.0), ("b", 10.0), (" ", 12.0)])
            .italic(&[("a", 6.0), ("b", 6.0), (" ", 10.0)]);
        let bold = GlyphStyle {
            bold: true,
            italic: false,
        };
        let italic = GlyphStyle {
            bold: false,
            italic: true,
        };
        let bold_tab = [StyleSpan {
            start: 1,
            end: 2,
            style: bold,
            run: RunKey::default(),
        }];
        let italic_tab = [StyleSpan {
            start: 1,
            end: 2,
            style: italic,
            run: RunKey::default(),
        }];

        // Normal space 8px: 4-column stops at 32px; a(8) + tab(8..32) + b(8) = 40.
        approx(
            metrics.measure_line_styled("a\tb", 4, &[], &mut source),
            40.0,
        );
        // Bold tab: 12px space => 48px stops; a(8) + tab(8..48) + b(8) = 56.
        approx(
            metrics.measure_line_styled("a\tb", 4, &bold_tab, &mut source),
            56.0,
        );
        // Italic tab: 10px space => 40px stops; a(8) + tab(8..40) + b(8) = 48.
        approx(
            metrics.measure_line_styled("a\tb", 4, &italic_tab, &mut source),
            48.0,
        );
        // The document tab width still applies to the styled space advance:
        // bold 2-column stops are 24px apart, so a(8) jumps to 24.
        approx(
            metrics.measure_line_styled("a\tb", 2, &bold_tab, &mut source),
            32.0,
        );
        // A tab at the line start advances one full styled tab stop.
        let bold_leading = [StyleSpan {
            start: 0,
            end: 1,
            style: bold,
            run: RunKey::default(),
        }];
        let italic_leading = [StyleSpan {
            start: 0,
            end: 1,
            style: italic,
            run: RunKey::default(),
        }];
        approx(
            metrics.measure_line_styled("\t", 4, &bold_leading, &mut source),
            48.0,
        );
        approx(
            metrics.measure_line_styled("\t", 4, &italic_leading, &mut source),
            40.0,
        );
        // A run that includes the tab and the following glyph styles both.
        let bold_run = [StyleSpan {
            start: 1,
            end: 3,
            style: bold,
            run: RunKey::default(),
        }];
        approx(
            metrics.measure_line_styled("a\tb", 4, &bold_run, &mut source),
            58.0,
        );

        // Caret, click hit-testing and wrapping use the same styled tab stop.
        let (x, advance) = metrics.caret_geometry_styled("a\tb", 1, 4, &bold_tab, &mut source);
        approx(x, 8.0);
        approx(advance, 40.0);
        let (x, advance) = metrics.caret_geometry_styled("a\tb", 2, 4, &bold_tab, &mut source);
        approx(x, 48.0);
        approx(advance, 8.0);
        let (x, _) = metrics.caret_geometry_styled("a\tb", 2, 4, &italic_tab, &mut source);
        approx(x, 40.0);
        // Bold tab midpoint is (8 + 48) / 2 = 28; normal tab midpoint is 20.
        assert_eq!(
            metrics.char_col_at_x_styled("a\tb", 27.0, 4, &bold_tab, &mut source),
            1
        );
        assert_eq!(
            metrics.char_col_at_x_styled("a\tb", 29.0, 4, &bold_tab, &mut source),
            2
        );
        assert_eq!(
            metrics.char_col_at_x_styled("a\tb", 21.0, 4, &[], &mut source),
            2
        );
        // Bold "\tcd" has a 48px tab, normal has 32px: at 40px available the
        // bold tab occupies the first row by itself while normal fits "c".
        let bold_tab_only = [StyleSpan {
            start: 0,
            end: 1,
            style: bold,
            run: RunKey::default(),
        }];
        assert_eq!(
            metrics.wrap_line_styled("\tcd", 40.0, 4, &bold_tab_only, &mut source),
            vec![(0, 1), (1, 3)]
        );
        assert_eq!(
            metrics.wrap_line_styled("\tcd", 40.0, 4, &[], &mut source),
            vec![(0, 2), (2, 3)]
        );
    }

    #[test]
    fn tab_style_follows_the_tab_character_across_run_boundaries() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = StyledSource::new()
            .normal(&[("a", 8.0), ("b", 8.0), ("c", 8.0), ("d", 8.0), (" ", 8.0)])
            .bold(&[
                ("a", 10.0),
                ("b", 10.0),
                ("c", 10.0),
                ("d", 10.0),
                (" ", 12.0),
            ]);
        let bold = GlyphStyle {
            bold: true,
            italic: false,
        };
        let span = |start, end| StyleSpan {
            start,
            end,
            style: bold,
            run: RunKey::default(),
        };

        // "ab\tcd": tab is char 2. A bold span ending before the tab leaves
        // the tab normal: bold ab = 20, normal tab to 32, normal cd = 16.
        approx(
            metrics.measure_line_styled("ab\tcd", 4, &[span(0, 2)], &mut source),
            48.0,
        );
        // A bold span ending after the tab gives the tab bold space width:
        // bold ab = 20, bold tab jumps to 48, normal cd = 16.
        approx(
            metrics.measure_line_styled("ab\tcd", 4, &[span(0, 3)], &mut source),
            64.0,
        );
        // A span covering only the tab is enough to style the tab itself:
        // normal ab = 16, bold tab jumps to 48, normal cd = 16.
        approx(
            metrics.measure_line_styled("ab\tcd", 4, &[span(2, 3)], &mut source),
            64.0,
        );
        // Styling only the text after the tab keeps the tab normal:
        // normal ab = 16, normal tab to 32, bold cd = 20.
        approx(
            metrics.measure_line_styled("ab\tcd", 4, &[span(3, 5)], &mut source),
            52.0,
        );
        // Adjacent spans before and after the tab do not style the tab gap.
        approx(
            metrics.measure_line_styled("ab\tcd", 4, &[span(0, 2), span(3, 5)], &mut source),
            52.0,
        );
        assert_eq!(glyph_style_at(&[span(0, 2)], 1), bold);
        assert_eq!(glyph_style_at(&[span(0, 2)], 2), GlyphStyle::NORMAL);
        assert_eq!(glyph_style_at(&[span(2, 3)], 2), bold);

        // The tab's style also shifts caret/click positions at the boundary.
        let (x, advance) =
            metrics.caret_geometry_styled("ab\tcd", 3, 4, &[span(0, 3)], &mut source);
        approx(x, 48.0);
        approx(advance, 8.0);
        assert_eq!(
            metrics.char_col_at_x_styled("ab\tcd", 40.0, 4, &[span(0, 3)], &mut source),
            3
        );
        // Normal tab spans 20..32, so its midpoint is 26 and 27 is past it.
        assert_eq!(
            metrics.char_col_at_x_styled("ab\tcd", 24.0, 4, &[span(0, 2)], &mut source),
            2
        );
        assert_eq!(
            metrics.char_col_at_x_styled("ab\tcd", 27.0, 4, &[span(0, 2)], &mut source),
            3
        );
        // Bold tab spans 20..48, midpoint 34: 33 stays before, 35 moves after.
        assert_eq!(
            metrics.char_col_at_x_styled("ab\tcd", 33.0, 4, &[span(0, 3)], &mut source),
            2
        );
        assert_eq!(
            metrics.char_col_at_x_styled("ab\tcd", 35.0, 4, &[span(0, 3)], &mut source),
            3
        );
    }

    #[test]
    fn styled_space_width_cache_preloads_resets_and_falls_back() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = StyledSource::new()
            .normal(&[(" ", 8.0)])
            .bold(&[(" ", 12.0)]);
        let bold = GlyphStyle {
            bold: true,
            italic: false,
        };
        let italic = GlyphStyle {
            bold: false,
            italic: true,
        };
        let bold_italic = GlyphStyle {
            bold: true,
            italic: true,
        };
        // Before measurement/preload every style starts from the normal space.
        approx(metrics.space_width_for_style(bold), 8.0);
        metrics.preload_styled_spaces(&mut source);
        approx(metrics.space_width_for_style(GlyphStyle::NORMAL), 8.0);
        approx(metrics.space_width_for_style(bold), 12.0);
        // The source has no italic space entry, so it falls back to normal.
        approx(metrics.space_width_for_style(italic), 8.0);
        // Bold+italic uses the bold table in the test source.
        approx(metrics.space_width_for_style(bold_italic), 12.0);
        assert_eq!(
            source
                .grapheme_calls
                .get(&(" ".to_owned(), style_bits(bold))),
            Some(&1)
        );

        // Repeated styled tab measurements reuse the cached space width.
        let bold_tab = [StyleSpan {
            start: 1,
            end: 2,
            style: bold,
            run: RunKey::default(),
        }];
        metrics.measure_line_styled("a\tb", 4, &bold_tab, &mut source);
        metrics.measure_line_styled("a\tb", 4, &bold_tab, &mut source);
        assert_eq!(
            source
                .grapheme_calls
                .get(&(" ".to_owned(), style_bits(bold))),
            Some(&1)
        );
        approx(metrics.styled_tab_advance_px(0.0, bold, 4), 48.0);

        // Reconfiguring the font drops the styled space cache and resets it to
        // the new normal space width until measured again.
        metrics.configure(9.0, 9.0);
        approx(metrics.space_width_for_style(bold), 9.0);
        metrics.preload_styled_spaces(&mut source);
        approx(metrics.space_width_for_style(bold), 12.0);
        assert_eq!(
            source
                .grapheme_calls
                .get(&(" ".to_owned(), style_bits(bold))),
            Some(&2)
        );

        // A zero-width styled space falls back to the normal space width
        // instead of collapsing tab advances.
        let mut zero_bold = StyledSource::new()
            .normal(&[(" ", 8.0)])
            .bold(&[(" ", 0.0)]);
        let mut zero_metrics = TextMetrics::new(8.0, 8.0);
        zero_metrics.preload_styled_spaces(&mut zero_bold);
        approx(zero_metrics.space_width_for_style(bold), 8.0);
        approx(zero_metrics.styled_tab_advance_px(0.0, bold, 4), 32.0);
    }

    #[test]
    fn styled_wrap_and_caret_honor_both_tab_width_and_emphasis() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = StyledSource::new()
            .normal(&[("a", 8.0), ("b", 8.0), ("c", 8.0)])
            .bold(&[("b", 12.0), ("c", 12.0)]);
        let bold_bc = [StyleSpan {
            start: 2,
            end: 4,
            style: GlyphStyle {
                bold: true,
                italic: false,
            },
            run: RunKey::default(),
        }];
        // Text "a\tb c": tab width 4 advances 8 -> 32; bold b/c are 12 each.
        // At width 4 total = 32 + 12 + 12 = 56; at width 2 total = 32 + 12 + 12 = 56 too.
        approx(
            metrics.measure_line_styled("a\tbc", 4, &bold_bc, &mut source),
            56.0,
        );
        approx(
            metrics.measure_line_styled("a\tbc", 8, &bold_bc, &mut source),
            88.0,
        );
        assert_eq!(
            metrics.wrap_line_styled("a\tbc", 50.0, 4, &bold_bc, &mut source),
            vec![(0, 2), (2, 4)]
        );
        let (x, advance) = metrics.caret_geometry_styled("a\tbc", 3, 4, &bold_bc, &mut source);
        approx(x, 44.0);
        approx(advance, 12.0);
    }

    #[test]
    fn shaped_runs_capture_kerning_and_ligatures_and_cache_results() {
        let mut metrics = TextMetrics::new(5.0, 6.0);
        let mut source = StyledSource::new()
            .normal(&[("f", 7.0), ("i", 7.0)])
            .shaped("fi", GlyphStyle::NORMAL, &[10.0, 0.0]);

        // The "fi" ligature advances 10px as one glyph, not 7 + 7.
        approx(metrics.measure_line("fi", 4, &mut source), 10.0);
        approx(metrics.measure_line("fi", 4, &mut source), 10.0);
        assert_eq!(
            source.shaped_calls("fi", GlyphStyle::NORMAL),
            1,
            "shaped run cache should avoid re-shaping unchanged text"
        );

        // A 12px row keeps both glyphs of the 10px ligature.
        assert_eq!(metrics.wrap_line("fi", 12.0, 4, &mut source), vec![(0, 2)]);
        // The last grapheme of the ligature occupies the remaining advance.
        let (x, advance) = metrics.caret_geometry("fi", 1, 4, &mut source);
        approx(x, 10.0);
        approx(advance, 0.0);
        let (x, advance) = metrics.caret_geometry("fi", 2, 4, &mut source);
        approx(x, 10.0);
        approx(advance, 5.0);
        assert_eq!(metrics.char_col_at_x("fi", 11.0, 4, &mut source), 2);

        // Bold is shaped separately and falls back to per-glyph advances when
        // the source has no shaped run for that style.
        let bold = [StyleSpan {
            start: 0,
            end: 2,
            style: GlyphStyle {
                bold: true,
                italic: false,
            },
            run: RunKey::default(),
        }];
        approx(
            metrics.measure_line_styled("fi", 4, &bold, &mut source),
            14.0,
        );
        assert_eq!(
            source.shaped_calls(
                "fi",
                GlyphStyle {
                    bold: true,
                    italic: false
                }
            ),
            1
        );

        // Reconfiguring the font drops the shaped-run cache.
        metrics.configure(5.0, 6.0);
        approx(metrics.measure_line("fi", 4, &mut source), 10.0);
        assert_eq!(source.shaped_calls("fi", GlyphStyle::NORMAL), 2);
    }

    #[test]
    fn wrap_reshapes_each_row_range_for_ligature_boundaries() {
        let mut metrics = TextMetrics::new(6.0, 7.0);
        let mut source = StyledSource::new()
            .normal(&[("f", 7.0), ("i", 7.0)])
            .shaped("fi", GlyphStyle::NORMAL, &[10.0, 0.0])
            .shaped("fif", GlyphStyle::NORMAL, &[10.0, 0.0, 7.0]);
        // "fi" fits as one ligature row; the trailing "f" wraps.
        assert_eq!(
            metrics.wrap_line("fif", 10.0, 4, &mut source),
            vec![(0, 2), (2, 3)]
        );
        // At 8px the first row can only hold "f" (7px), and the next row must
        // shape the leading "i" on its own (7px), not reuse the zero-width
        // second advance of the split "fi" ligature.
        assert_eq!(
            metrics.wrap_line("fif", 8.0, 4, &mut source),
            vec![(0, 1), (1, 2), (2, 3)]
        );
        // The shaped advances of the next row match standalone shaping.
        approx(metrics.measure_line("i", 4, &mut source), 7.0);

        // A row that starts with "x" followed by a split ligature: the whole
        // line's ligature advance says "xf" does not fit, but once "xf" is
        // shaped as its own row (no ligature with "i") it fits at 15px.
        let mut with_x = StyledSource::new()
            .normal(&[("f", 7.0), ("i", 7.0), ("x", 7.0)])
            .shaped("fi", GlyphStyle::NORMAL, &[10.0, 0.0])
            .shaped("xfi", GlyphStyle::NORMAL, &[7.0, 10.0, 0.0])
            .shaped("xf", GlyphStyle::NORMAL, &[7.0, 7.0]);
        assert_eq!(
            metrics.wrap_line("xfi", 15.0, 4, &mut with_x),
            vec![(0, 2), (2, 3)]
        );
        // Wrapping with a ligature entirely within a row still uses it.
        let mut row_source = StyledSource::new()
            .normal(&[("a", 8.0), ("f", 7.0), ("i", 7.0), (" ", 8.0)])
            .shaped("fi", GlyphStyle::NORMAL, &[10.0, 0.0]);
        assert_eq!(
            metrics.wrap_line("a fi", 20.0, 4, &mut row_source),
            vec![(0, 2), (2, 4)]
        );
    }

    #[test]
    fn wrap_refines_inaccurate_line_hints_with_logarithmic_probes() {
        let text = "a".repeat(120);
        let mut metrics = TextMetrics::new(10.0, 10.0);
        // The line-wide shaping reports 1px per "a", so the hint allows 50
        // graphemes, while row-range shaping falls back to 10px per "a" and
        // fits only 5 graphemes per row.
        let mut source = StyledSource::new().normal(&[("a", 10.0)]).shaped(
            &text,
            GlyphStyle::NORMAL,
            &[1.0; 120],
        );
        let rows = metrics.wrap_line_styled(&text, 50.0, 4, &[], &mut source);
        assert_eq!(rows.len(), 24);
        assert_eq!(rows[0], (0, 5));
        assert_eq!(rows[23], (115, 120));
        // Linear shrinking across every row would need well over 1000
        // row-range shaped probes; the exponential/binary refinement stays
        // close to O(rows * log(row span)).
        let probes: usize = source.shaped_calls.values().sum();
        assert!(probes < 600, "unexpected shaped probe count: {probes}");
    }

    #[test]
    fn paint_run_boundaries_split_shaping_for_colour_and_underline_not_background() {
        let mut metrics = TextMetrics::new(5.0, 6.0);
        let mut source = StyledSource::new()
            .normal(&[("A", 10.0), ("V", 10.0)])
            .bold(&[("A", 10.0), ("V", 10.0)])
            .shaped(
                "AV",
                GlyphStyle {
                    bold: true,
                    italic: false,
                },
                &[8.0, 4.0],
            );
        let bold = GlyphStyle {
            bold: true,
            italic: false,
        };
        let base = RunKey {
            color: 0x0000FF,
            background: None,
            underline: false,
        };
        let merged = [
            StyleSpan {
                start: 0,
                end: 1,
                style: bold,
                run: base,
            },
            StyleSpan {
                start: 1,
                end: 2,
                style: bold,
                run: base,
            },
        ];
        approx(
            metrics.measure_line_styled("AV", 4, &merged, &mut source),
            12.0,
        );

        // A colour-only change (same bold font) splits the shaped run, so the
        // per-grapheme advances are summed exactly like the paint path.
        metrics.configure(5.0, 6.0);
        let colour_split = [
            StyleSpan {
                start: 0,
                end: 1,
                style: bold,
                run: base,
            },
            StyleSpan {
                start: 1,
                end: 2,
                style: bold,
                run: RunKey {
                    color: 0xFF0000,
                    ..base
                },
            },
        ];
        approx(
            metrics.measure_line_styled("AV", 4, &colour_split, &mut source),
            20.0,
        );
        assert_eq!(
            metrics.wrap_line_styled("AV", 15.0, 4, &colour_split, &mut source),
            vec![(0, 1), (1, 2)]
        );
        assert_eq!(
            metrics.wrap_line_styled("AV", 15.0, 4, &merged, &mut source),
            vec![(0, 2)]
        );
        let (x, advance) = metrics.caret_geometry_styled("AV", 1, 4, &colour_split, &mut source);
        approx(x, 10.0);
        approx(advance, 10.0);
        assert_eq!(
            metrics.char_col_at_x_styled("AV", 14.0, 4, &colour_split, &mut source),
            1
        );
        assert_eq!(
            metrics.char_col_at_x_styled("AV", 14.0, 4, &merged, &mut source),
            2
        );

        // Background-only changes stay in the same GPUI font run, so shaping
        // kerning/ligatures continue across the background boundary. The
        // background remains on the span as a paint attribute.
        let background_split = [
            StyleSpan {
                start: 0,
                end: 1,
                style: bold,
                run: base,
            },
            StyleSpan {
                start: 1,
                end: 2,
                style: bold,
                run: RunKey {
                    background: Some(0xEEEEEE),
                    ..base
                },
            },
        ];
        assert_eq!(background_split[1].run.background, Some(0xEEEEEE));
        approx(
            metrics.measure_line_styled("AV", 4, &background_split, &mut source),
            12.0,
        );
        assert_eq!(
            metrics.wrap_line_styled("AV", 15.0, 4, &background_split, &mut source),
            vec![(0, 2)]
        );
        let (x, advance) =
            metrics.caret_geometry_styled("AV", 1, 4, &background_split, &mut source);
        approx(x, 8.0);
        approx(advance, 4.0);
        assert_eq!(
            metrics.char_col_at_x_styled("AV", 14.0, 4, &background_split, &mut source),
            2
        );

        // Underline changes still break the shaped run even when colour and
        // emphasis match.
        let underline_split = [
            StyleSpan {
                start: 0,
                end: 1,
                style: bold,
                run: base,
            },
            StyleSpan {
                start: 1,
                end: 2,
                style: bold,
                run: RunKey {
                    underline: true,
                    ..base
                },
            },
        ];
        approx(
            metrics.measure_line_styled("AV", 4, &underline_split, &mut source),
            20.0,
        );
        assert_eq!(
            metrics.wrap_line_styled("AV", 15.0, 4, &underline_split, &mut source),
            vec![(0, 1), (1, 2)]
        );
        let (x, _) = metrics.caret_geometry_styled("AV", 1, 4, &underline_split, &mut source);
        approx(x, 10.0);
        assert_eq!(
            metrics.char_col_at_x_styled("AV", 14.0, 4, &underline_split, &mut source),
            1
        );
    }

    #[test]
    fn slice_style_spans_preserves_run_keys() {
        let bold = GlyphStyle {
            bold: true,
            italic: false,
        };
        let run = RunKey {
            color: 0x123456,
            background: Some(0xF0F0F0),
            underline: true,
        };
        let spans = [StyleSpan {
            start: 1,
            end: 4,
            style: bold,
            run,
        }];
        assert_eq!(
            slice_style_spans(&spans, 2, 4),
            vec![StyleSpan {
                start: 0,
                end: 2,
                style: bold,
                run,
            }]
        );
    }

    #[test]
    fn slice_style_spans_clips_and_rebases_char_offsets() {
        let bold = GlyphStyle {
            bold: true,
            italic: false,
        };
        let italic = GlyphStyle {
            bold: false,
            italic: true,
        };
        let spans = [
            StyleSpan {
                start: 1,
                end: 4,
                style: bold,
                run: RunKey::default(),
            },
            StyleSpan {
                start: 5,
                end: 8,
                style: italic,
                run: RunKey::default(),
            },
        ];
        assert_eq!(
            slice_style_spans(&spans, 2, 6),
            vec![
                StyleSpan {
                    start: 0,
                    end: 2,
                    style: bold,
                    run: RunKey::default(),
                },
                StyleSpan {
                    start: 3,
                    end: 4,
                    style: italic,
                    run: RunKey::default(),
                },
            ]
        );
        assert!(slice_style_spans(&spans, 4, 4).is_empty());
        assert!(slice_style_spans(&spans, 10, 12).is_empty());
    }

    #[test]
    fn cache_keys_invalidate_on_style_revision_changes() {
        let key = LineWidthKey::new(10, "TestFont", 14.0, 4, 0);
        let cache = LineWidthCache::new(key, 2, |line| (line + 1) as f32 * 10.0);
        assert!(!can_incrementally_update_line_widths(
            &cache,
            &LineWidthKey::new(11, "TestFont", 14.0, 4, 1),
            2
        ));
        assert!(can_incrementally_update_line_widths(
            &cache,
            &LineWidthKey::new(11, "TestFont", 14.0, 4, 0),
            2
        ));
        assert_ne!(
            LineWidthKey::new(10, "TestFont", 14.0, 4, 1),
            LineWidthKey::new(10, "TestFont", 14.0, 4, 0)
        );
        let base = WrapKey::new(1, 200.0, "TestFont", 14.0, 4, true, 0, 0);
        assert_ne!(
            WrapKey::new(1, 200.0, "TestFont", 14.0, 4, true, 0, 1),
            base
        );
        assert!(!base.same_layout(&WrapKey::new(2, 200.0, "TestFont", 14.0, 4, true, 0, 1)));
    }
    struct LabelShaperSource {
        digit_widths: [f32; 10],
        pair_delta: f32,
        overrides: HashMap<&'static str, f32>,
        label_calls: HashMap<String, usize>,
    }

    impl LabelShaperSource {
        fn uniform(width: f32) -> Self {
            Self {
                digit_widths: [width; 10],
                pair_delta: 0.0,
                overrides: HashMap::new(),
                label_calls: HashMap::new(),
            }
        }

        fn with_pair_delta(mut self, delta: f32) -> Self {
            self.pair_delta = delta;
            self
        }

        fn override_label(mut self, label: &'static str, width: f32) -> Self {
            self.overrides.insert(label, width);
            self
        }

        fn calls(&self, label: &str) -> usize {
            self.label_calls.get(label).copied().unwrap_or(0)
        }

        fn total_calls(&self) -> usize {
            self.label_calls.values().sum()
        }
    }

    impl GraphemeWidthSource for LabelShaperSource {
        fn grapheme_width(&mut self, grapheme: &str) -> f32 {
            grapheme
                .chars()
                .map(|ch| {
                    ch.to_digit(10)
                        .map(|digit| self.digit_widths[digit as usize])
                        .unwrap_or(0.0)
                })
                .sum()
        }

        fn shaped_run_advances(&mut self, text: &str, style: GlyphStyle) -> Option<Vec<f32>> {
            if style != GlyphStyle::NORMAL {
                return None;
            }
            *self.label_calls.entry(text.to_owned()).or_default() += 1;
            let width = if let Some(&width) = self.overrides.get(text) {
                width
            } else {
                let mut width = 0.0f32;
                let mut previous = false;
                for byte in text.bytes() {
                    if !byte.is_ascii_digit() {
                        return None;
                    }
                    let digit = (byte - b'0') as usize;
                    width += self.digit_widths[digit];
                    if previous {
                        width += self.pair_delta;
                    }
                    previous = true;
                }
                width
            };
            let mut advances = vec![0.0f32; text.len()];
            if let Some(first) = advances.first_mut() {
                *first = width;
            }
            Some(advances)
        }
    }

    fn shaped_label_width(source: &mut impl GraphemeWidthSource, label: &str) -> Option<f32> {
        source
            .shaped_run_advances(label, GlyphStyle::NORMAL)
            .map(|advances| advances.into_iter().fold(0.0f32, |sum, width| sum + width))
    }

    fn shaped_gutter_width(
        metrics: &TextMetrics,
        layout: &GutterLayout,
        source: &mut impl GraphemeWidthSource,
    ) -> f32 {
        metrics.line_number_gutter_width(layout, |label| {
            metrics.digit_label_width_shaped(label, |text| shaped_label_width(source, text))
        })
    }

    #[test]
    fn gutter_width_uses_shaped_dynamic_labels_with_kerning() {
        let metrics = TextMetrics::new(10.0, 10.0);
        let mut source = LabelShaperSource::uniform(10.0).with_pair_delta(-2.0);

        // 1..=99: every two-digit label shapes to 9 + 9 + kerning -2 = 18,
        // versus the additive 20 from per-digit advances.
        let layout = gutter_layout(99, true);
        approx(shaped_gutter_width(&metrics, &layout, &mut source), 56.0);
        assert!(source.calls("99") >= 1);
        // 1..=111: the widest three-digit label shapes to 26 and dominates.
        let layout = gutter_layout(111, true);
        approx(shaped_gutter_width(&metrics, &layout, &mut source), 64.0);
        assert!(source.calls("111") >= 1);
        // Additive DP as a comparison stays at 20 / 30 before padding.
        approx(metrics.digit_label_width("99"), 20.0);
        approx(metrics.digit_label_width("111"), 30.0);
    }

    #[test]
    fn gutter_width_uses_shaped_fixed_labels_with_kerning() {
        let metrics = TextMetrics::new(10.0, 10.0);
        let mut source = LabelShaperSource::uniform(10.0).with_pair_delta(-2.0);

        // Fixed five digits: "99999" shapes to 50 - 4 * 2 = 42.
        let fixed = gutter_layout(9, false);
        approx(shaped_gutter_width(&metrics, &fixed, &mut source), 80.0);
        assert!(source.calls("99999") >= 1);

        // A document growing past five digits re-measures the six-digit label.
        let six_digit = gutter_layout(100_000, false);
        approx(shaped_gutter_width(&metrics, &six_digit, &mut source), 88.0);
        assert!(source.calls("999999") >= 1);
    }

    #[test]
    fn shaped_gutter_does_not_underestimate_kerning_across_labels() {
        let metrics = TextMetrics::new(10.0, 10.0);
        let mut source = LabelShaperSource::uniform(10.0).override_label("99", 8.0);
        let layout = gutter_layout(99, true);
        // "99" is tightly kerned to 8px, but other valid labels such as "98"
        // still shape to 20px. The gutter must not size only from "99".
        approx(shaped_gutter_width(&metrics, &layout, &mut source), 58.0);
        assert!(source.calls("99") >= 1);
        assert!(source.calls("98") >= 1);
        // Representative candidates avoid shaping every line number.
        assert_eq!(source.calls("500"), 0);
        assert!(source.total_calls() < 250);
    }

    #[test]
    fn shaped_gutter_cache_invalidates_on_range_dynamic_and_font_changes() {
        let mut metrics = TextMetrics::new(10.0, 10.0);
        let mut source = LabelShaperSource::uniform(10.0).with_pair_delta(-2.0);
        let layout = gutter_layout(99, true);

        approx(shaped_gutter_width(&metrics, &layout, &mut source), 56.0);
        let first_calls = source.total_calls();
        // Same line count/dynamic setting reuses the cached widest width.
        approx(shaped_gutter_width(&metrics, &layout, &mut source), 56.0);
        assert_eq!(source.total_calls(), first_calls);

        // Line count/digit count changes recompute the widest label.
        let hundred = gutter_layout(100, true);
        approx(shaped_gutter_width(&metrics, &hundred, &mut source), 64.0);
        let second_calls = source.total_calls();
        assert!(second_calls > first_calls);

        // Dynamic/fixed toggle recomputes as well.
        let fixed = gutter_layout(99, false);
        approx(shaped_gutter_width(&metrics, &fixed, &mut source), 80.0);
        let third_calls = source.total_calls();
        assert!(third_calls > second_calls);

        // Font/zoom configuration changes clear shaped label and gutter
        // caches; new metrics are measured against the new shaper.
        source = LabelShaperSource::uniform(20.0).with_pair_delta(-4.0);
        metrics.configure(20.0, 20.0);
        approx(shaped_gutter_width(&metrics, &layout, &mut source), 74.0);
        assert!(source.calls("99") >= 1);
        let font_calls = source.total_calls();
        approx(shaped_gutter_width(&metrics, &layout, &mut source), 74.0);
        assert_eq!(source.total_calls(), font_calls);
    }

    #[test]
    fn gutter_width_falls_back_to_additive_digit_dp_intact() {
        let mut metrics = TextMetrics::new(8.0, 8.0);
        let mut source = MapSource::new(&[("0", 4.0), ("1", 4.0), ("9", 10.0)]);
        metrics.preload_digits(&mut source);
        // The fallback source has no shaped label width (default returns
        // None), so the additive digit DP result must remain intact.
        let layout = gutter_layout(111, true);
        let dynamic = metrics.line_number_gutter_width(&layout, |label| {
            metrics.digit_label_width_shaped(label, |text| shaped_label_width(&mut source, text))
        });
        approx(dynamic, 12.0 + 14.0 + 32.0);

        let fixed_layout = gutter_layout(111, false);
        let fixed = metrics.line_number_gutter_width(&fixed_layout, |label| {
            metrics.digit_label_width_shaped(label, |text| shaped_label_width(&mut source, text))
        });
        approx(fixed, 12.0 + 14.0 + 62.0);

        // Direct free-function fallback still matches the old digit DP.
        let measure = |label: &str| metrics.digit_label_width(label);
        approx(
            line_number_gutter_width(&gutter_layout(111, true), measure),
            58.0,
        );
        approx(
            line_number_gutter_width(&gutter_layout(111, false), measure),
            88.0,
        );
    }
    #[test]
    fn shaped_gutter_reflects_positive_kerning_label_width() {
        let metrics = TextMetrics::new(10.0, 10.0);
        let mut source = LabelShaperSource::uniform(10.0).override_label("98", 24.0);
        let layout = gutter_layout(99, true);
        // Positive kerning between "9" and "8" makes "98" wider than the
        // additive 20px maximum; the gutter must include the shaped width.
        approx(shaped_gutter_width(&metrics, &layout, &mut source), 62.0);
        assert!(source.calls("98") >= 1);
    }
}
