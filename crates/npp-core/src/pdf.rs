//! Minimal PDF writer used for "Print" (Notepad++'s `File > Print`).
//!
//! GPUI has no printing backend, so printing renders the document to a
//! multi-page PDF that is written to disk and handed to the system
//! viewer. This is a small PDF 1.4 writer.
//!
//! When a TrueType font is available (system fonts are searched with
//! `fontdb` and parsed with the built-in SFNT parser), the editor font and configured
//! header/footer fonts are embedded as `/Type0` + `/CIDFontType2` with
//! `/FontFile2` (a TrueType subset that keeps glyph IDs and includes composite
//! component glyphs), `/Identity-H`, `/CIDToGIDMap /Identity`, `/W` advance widths
//! and a `/ToUnicode` CMap; text is written as 2-byte glyph IDs.
//!
//! CFF1 outline fonts (OTTO or any SFNT containing a `CFF ` table) are embedded
//! as `/Type0` + `/CIDFontType0` with `/FontFile3`. CID-keyed CFF tables use
//! `/Subtype /CIDFontType0C`, map content codes and `/W` through the CFF
//! charset CID, and carry a matching `/CIDSystemInfo` (PDF 1.4). Name-keyed CFF
//! fonts embed the normalized OTTO program with `/Subtype /OpenType` and
//! CID = glyph ID, which requires PDF 1.6 (the header version is raised only
//! when such a font is used). CFF1 programs are subset by keeping every glyph
//! ID/CID slot (so `/W`, `/ToUnicode`, cmap and hmtx stay valid) and replacing
//! unused Type 2 charstrings with `endchar`; charset, FDSelect, strings,
//! Private DICTs and subroutines are preserved. Name-keyed fonts are subset
//! only when every used charstring and every subroutine reachable from it can
//! be statically verified to avoid deprecated `seac` endchar composition and
//! other unsafe constructs (subroutine calls, hint masks and flex/arithmetic
//! operators are supported when statically resolvable); otherwise (and when
//! subsetting does not shrink the program, or `fsType` sets No subsetting) the
//! full program is embedded.
//!
//! TrueType Collection (`ttcf`) files select the face reported by `fontdb`, or
//! the face whose PostScript name matches the configured font, extract that
//! face's tables into a standalone SFNT, and embed it like any other TrueType
//! or CFF1 face. TrueType variable fonts are embedded as their default instance
//! with variation tables removed, unless the OS/2 `fsType` sets the No
//! subsetting bit (`0x0100`), in which case the full original font (including
//! variation tables) is embedded unchanged and without a subset tag. CFF2 and
//! variable CFF outlines remain unembeddable (also with No subsetting) and
//! fall back safely.
//!
//! Fonts that cannot be embedded (missing, CFF2/variable CFF, malformed CFF,
//! embedding-restricted fonts, or broken TTC data) fall back safely:
//! body text uses the standard CJK `/Type0` font (`/HeiseiMin-W3`) with
//! UTF-16BE hex strings, and header/footer text maps the configured
//! font name/style to PDF standard Type1 fonts (Helvetica/Times/Courier
//! families with Bold and Italic variants) whenever it is ASCII/Latin-1.
//! Characters missing from an embedded font fall back to the CJK Type0 font
//! per run, so mixed-script documents remain readable. Layout for missing
//! glyphs and for the Type0 fallback body uses deterministic width classes
//! (Times-Roman AFM proportional ASCII/Latin-1, 1 em full-width CJK/Hangul/Kana,
//! 0.5 em half-width kana, zero-width combining/format marks) and Type0
//! standard vertical metrics (ascent 0.88, descent 0.12, line gap 0.2) or
//! readable SFNT metrics from the configured non-embeddable body font.
//!
//! `print_option` follows Scintilla's print colour modes (`EditView.cxx`):
//! 0 = current screen colours, 1 = InvertLight (invert light component),
//! 2 = black on white, 3 = colour/foreground on white. Page backgrounds follow
//! the mode, body text uses the screen foreground (or black/white), and the
//! line-number gutter uses the theme gutter colour on a white strip (matching
//! Scintilla). Explicit syntax token backgrounds are painted only in mode 0
//! (screen colours); the white-page modes keep a plain white background for
//! tokens. Header/footer text always prints black on the white page.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::OnceLock;

/// One styled run for the body text of a source line.
///
/// `chars` counts Unicode scalar values (the same units used by the editor
/// lexer). `color` overrides the default body foreground for `printOption`
/// 0 (screen colours) and 3 (colour on white); `None` keeps the body colour.
/// `background` paints an explicit token background rectangle behind the run
/// in `printOption` 0 only; `None` leaves the page background visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrintSpan {
    pub chars: usize,
    pub color: Option<u32>,
    pub background: Option<u32>,
}

/// Header/footer expansion context and screen palette used by `printOption`.
#[derive(Debug, Clone, Copy)]
pub struct PrintContext<'a> {
    pub file_path: Option<&'a Path>,
    pub short_date: &'a str,
    pub long_date: &'a str,
    pub time: &'a str,
    /// Current screen foreground/background and line-number colours
    /// (`0xRRGGBB`) used when `print_option` selects screen-based modes.
    pub screen_fg: u32,
    pub screen_bg: u32,
    pub line_number_fg: u32,
    /// Optional per-source-line syntax highlight runs (aligned with
    /// `text.split('\n')`). Only modes 0 and 3 apply these foreground colours;
    /// explicit token backgrounds are painted in mode 0 only.
    pub syntax_lines: Option<&'a [Vec<PrintSpan>]>,
    /// Editor font family used for the body text. `Some` enables TrueType
    /// font embedding when a usable system font is found; `None` keeps the
    /// standard CJK Type0 fallback.
    pub font_family: Option<&'a str>,
}

impl Default for PrintContext<'_> {
    fn default() -> Self {
        Self {
            file_path: None,
            short_date: "",
            long_date: "",
            time: "",
            screen_fg: 0x000000,
            screen_bg: 0xFFFFFF,
            line_number_fg: 0x606060,
            syntax_lines: None,
            font_family: None,
        }
    }
}

/// Print settings: paper size, margins, font size, headers/footers and
/// Scintilla print options (`PrintSettings` in upstream `Parameters.h`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PrintSettings {
    pub paper: PaperSize,
    pub margin_top: i32,
    pub margin_bottom: i32,
    pub margin_left: i32,
    pub margin_right: i32,
    pub font_size: i32,
    /// Print line numbers in the left gutter.
    pub line_numbers: bool,
    /// Treat form-feed characters (`\x0C`) as page breaks.
    pub form_feed_page_break: bool,
    /// Scintilla print colour mode (0..=3); stored for config parity.
    pub print_option: u8,
    pub header_left: String,
    pub header_middle: String,
    pub header_right: String,
    pub footer_left: String,
    pub footer_middle: String,
    pub footer_right: String,
    pub header_font_name: String,
    pub header_font_style: i32,
    pub header_font_size: i32,
    pub footer_font_name: String,
    pub footer_font_style: i32,
    pub footer_font_size: i32,
}

impl PrintSettings {
    /// Clamp values loaded from config files to safe ranges.
    pub fn sanitized(self) -> Self {
        Self {
            paper: self.paper,
            margin_top: self.margin_top.clamp(10, 150),
            margin_bottom: self.margin_bottom.clamp(10, 150),
            margin_left: self.margin_left.clamp(10, 150),
            margin_right: self.margin_right.clamp(10, 150),
            font_size: self.font_size.clamp(6, 24),
            line_numbers: self.line_numbers,
            form_feed_page_break: self.form_feed_page_break,
            print_option: self.print_option.min(3),
            header_left: self.header_left,
            header_middle: self.header_middle,
            header_right: self.header_right,
            footer_left: self.footer_left,
            footer_middle: self.footer_middle,
            footer_right: self.footer_right,
            header_font_name: self.header_font_name,
            header_font_style: self.header_font_style.clamp(0, 7),
            header_font_size: self.header_font_size.clamp(0, 72),
            footer_font_name: self.footer_font_name,
            footer_font_style: self.footer_font_style.clamp(0, 7),
            footer_font_size: self.footer_font_size.clamp(0, 72),
        }
    }

    fn has_header(&self) -> bool {
        !self.header_left.is_empty()
            || !self.header_middle.is_empty()
            || !self.header_right.is_empty()
    }

    fn has_footer(&self) -> bool {
        !self.footer_left.is_empty()
            || !self.footer_middle.is_empty()
            || !self.footer_right.is_empty()
    }
}

impl Default for PrintSettings {
    fn default() -> Self {
        Self {
            paper: PaperSize::A4,
            margin_top: 50,
            margin_bottom: 50,
            margin_left: 50,
            margin_right: 50,
            font_size: 10,
            line_numbers: true,
            form_feed_page_break: false,
            print_option: 3,
            header_left: String::new(),
            header_middle: String::new(),
            header_right: String::new(),
            footer_left: String::new(),
            footer_middle: String::new(),
            footer_right: String::new(),
            header_font_name: String::new(),
            header_font_style: 0,
            header_font_size: 0,
            footer_font_name: String::new(),
            footer_font_style: 0,
            footer_font_size: 0,
        }
    }
}

/// Paper sizes supported for PDF output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaperSize {
    A4,
    Letter,
    Legal,
}

impl PaperSize {
    pub fn dimensions(&self) -> (i32, i32) {
        match self {
            PaperSize::A4 => (595, 842),
            PaperSize::Letter => (612, 792),
            PaperSize::Legal => (612, 1008),
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            PaperSize::A4 => "A4",
            PaperSize::Letter => "Letter",
            PaperSize::Legal => "Legal",
        }
    }
    pub fn all() -> [PaperSize; 3] {
        [PaperSize::A4, PaperSize::Letter, PaperSize::Legal]
    }
}

/// First-page preview rendered by [`preview_first_page`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintPreview {
    pub page_one: String,
    pub total_pages: usize,
    pub total_lines: usize,
}

/// Inclusive 1-based page selection for printing (`PD_PAGENUMS` in upstream).
/// `None` on either side means open-ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PrintPageRange {
    pub from: Option<usize>,
    pub to: Option<usize>,
}

impl PrintPageRange {
    pub fn new(from: Option<usize>, to: Option<usize>) -> Self {
        Self {
            from: from.filter(|value| *value > 0),
            to: to.filter(|value| *value > 0),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.from.is_none() && self.to.is_none()
    }

    /// Zero-based half-open page index range for `total` pages.
    fn select(&self, total: usize) -> std::ops::Range<usize> {
        if total == 0 || self.is_empty() {
            return 0..total;
        }
        let from = self.from.unwrap_or(1).clamp(1, total);
        let to = self.to.unwrap_or(total).clamp(1, total);
        if from <= to {
            (from - 1)..to
        } else {
            (to - 1)..from
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FontFamily {
    Helvetica,
    Times,
    Courier,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct StandardFont {
    family: FontFamily,
    bold: bool,
    italic: bool,
}

impl StandardFont {
    fn from_settings(name: &str, style: i32) -> Self {
        let lower = name.trim().to_ascii_lowercase();
        let family = if lower.contains("courier")
            || lower.contains("mono")
            || lower.contains("consolas")
            || lower.contains("menlo")
            || lower.contains("ibmpc")
        {
            FontFamily::Courier
        } else if lower.contains("times")
            || (lower.contains("serif") && !lower.contains("sans"))
            || lower.contains("georgia")
            || lower.contains("cambria")
            || lower.contains("garamond")
        {
            FontFamily::Times
        } else {
            FontFamily::Helvetica
        };
        Self {
            family,
            bold: style & 1 != 0,
            italic: style & 2 != 0,
        }
    }

    fn base_name(self) -> &'static str {
        match (self.family, self.bold, self.italic) {
            (FontFamily::Helvetica, false, false) => "Helvetica",
            (FontFamily::Helvetica, true, false) => "Helvetica-Bold",
            (FontFamily::Helvetica, false, true) => "Helvetica-Oblique",
            (FontFamily::Helvetica, true, true) => "Helvetica-BoldOblique",
            (FontFamily::Times, false, false) => "Times-Roman",
            (FontFamily::Times, true, false) => "Times-Bold",
            (FontFamily::Times, false, true) => "Times-Italic",
            (FontFamily::Times, true, true) => "Times-BoldItalic",
            (FontFamily::Courier, false, false) => "Courier",
            (FontFamily::Courier, true, false) => "Courier-Bold",
            (FontFamily::Courier, false, true) => "Courier-Oblique",
            (FontFamily::Courier, true, true) => "Courier-BoldOblique",
        }
    }

    fn dictionary(self) -> String {
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /{} /Encoding /WinAnsiEncoding >>",
            self.base_name()
        )
    }

    fn width_1000(self, ch: char) -> u16 {
        if self.family == FontFamily::Courier {
            return 600;
        }
        let table: &[u16; 95] = match (self.family, self.bold, self.italic) {
            (FontFamily::Helvetica, false, _) => &HELVETICA_WIDTHS,
            (FontFamily::Helvetica, true, _) => &HELVETICA_BOLD_WIDTHS,
            (FontFamily::Times, false, false) => &TIMES_ROMAN_WIDTHS,
            (FontFamily::Times, true, false) => &TIMES_BOLD_WIDTHS,
            (FontFamily::Times, true, true) => &TIMES_BOLD_WIDTHS,
            (FontFamily::Times, false, true) => &TIMES_ITALIC_WIDTHS,
            (FontFamily::Courier, ..) => unreachable!(),
        };
        let code = ch as u32;
        if (0x20..=0x7E).contains(&code) {
            return table[(code - 0x20) as usize];
        }
        // Latin-1 accented letters share the base letter's advance width.
        let base = match ch {
            'À'..='Å' => Some('A'),
            'Ç' => Some('C'),
            'È'..='Ë' => Some('E'),
            'Ì'..='Ï' => Some('I'),
            'Ñ' => Some('N'),
            'Ò'..='Ö' | 'Ø' => Some('O'),
            'Ù'..='Ü' => Some('U'),
            'Ý' => Some('Y'),
            'à'..='å' => Some('a'),
            'ç' => Some('c'),
            'è'..='ë' => Some('e'),
            'ì'..='ï' => Some('i'),
            'ñ' => Some('n'),
            'ò'..='ö' | 'ø' => Some('o'),
            'ù'..='ü' => Some('u'),
            'ý' | 'ÿ' => Some('y'),
            _ => None,
        };
        if let Some(base) = base {
            return table[(base as u32 - 0x20) as usize];
        }
        match self.family {
            FontFamily::Helvetica => 556,
            FontFamily::Times => 500,
            FontFamily::Courier => 600,
        }
    }
}

// Standard-14 AFM advance widths in 1/1000 em for U+0020..=U+007E.
const HELVETICA_WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

const HELVETICA_BOLD_WIDTHS: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667,
    611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556,
    278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584,
];

const TIMES_ROMAN_WIDTHS: [u16; 95] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722, 667, 667, 722, 611,
    556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667, 556, 611, 722, 722, 944, 722,
    722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500,
    278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541,
];

const TIMES_BOLD_WIDTHS: [u16; 95] = [
    250, 333, 555, 500, 500, 1000, 833, 278, 333, 333, 500, 570, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500, 930, 722, 667, 722, 722, 667,
    611, 778, 778, 389, 500, 778, 667, 944, 722, 778, 611, 778, 722, 556, 667, 722, 722, 1000, 722,
    722, 667, 333, 278, 333, 581, 500, 333, 500, 556, 444, 556, 444, 333, 500, 556, 278, 333, 556,
    278, 833, 556, 500, 556, 556, 444, 389, 333, 556, 500, 722, 500, 500, 444, 394, 220, 394, 520,
];

const TIMES_ITALIC_WIDTHS: [u16; 95] = [
    250, 333, 420, 500, 500, 833, 778, 214, 333, 333, 500, 675, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 333, 333, 675, 675, 675, 500, 920, 611, 611, 667, 722, 611,
    611, 722, 722, 333, 444, 667, 556, 833, 667, 722, 611, 722, 611, 500, 556, 722, 611, 833, 611,
    556, 556, 389, 278, 389, 422, 500, 333, 500, 500, 444, 500, 444, 278, 500, 500, 278, 278, 444,
    278, 722, 500, 500, 500, 500, 389, 389, 278, 500, 444, 667, 444, 444, 389, 400, 275, 400, 541,
];

fn is_standard_encodable(ch: char) -> bool {
    let code = ch as u32;
    code <= 0x7F || (0xA0..=0xFF).contains(&code)
}

/// Combining marks, format controls, and variation selectors that occupy no
/// advance width in the CJK Type0 fallback font.
fn is_zero_width_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x00AD
            | 0x0300..=0x036F
            | 0x0483..=0x0489
            | 0x0591..=0x05BD
            | 0x05BF
            | 0x05C1..=0x05C2
            | 0x05C4..=0x05C5
            | 0x05C7
            | 0x0610..=0x061A
            | 0x064B..=0x065F
            | 0x0670
            | 0x06D6..=0x06DC
            | 0x06DF..=0x06E4
            | 0x06E7..=0x06E8
            | 0x06EA..=0x06ED
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0xFEFF
            | 0xE0100..=0xE01EF
    )
}

/// Full-width CJK / Hangul / Kana / ideograph ranges (1 em in the Type0
/// fallback font).
fn is_fullwidth_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1B000..=0x1B2FF
            | 0x1F200..=0x1F2FF
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    )
}

/// Half-width katakana and symbol ranges (0.5 em in the Type0 fallback font).
fn is_halfwidth_cjk_char(ch: char) -> bool {
    matches!(ch as u32, 0xFF61..=0xFFDC | 0xFFE8..=0xFFEE)
}

/// Deterministic advance width (in 1/1000 em) for the standard CJK Type0
/// fallback (`/HeiseiMin-W3`, Adobe-Japan1) when no embedded glyph exists.
///
/// ASCII and Latin-1 use the standard Times-Roman AFM widths used as a
/// proportional serif approximation, full-width CJK/Hangul/Kana use 1 em,
/// half-width kana use 0.5 em, and zero-width marks use 0. The result is
/// always within `0..=1000`.
fn cjk_fallback_width_1000(ch: char) -> u16 {
    let code = ch as u32;
    if code == 0 || ch.is_control() || is_zero_width_char(ch) {
        return 0;
    }
    if (0x20..=0x7E).contains(&code) {
        return TIMES_ROMAN_WIDTHS[(code - 0x20) as usize];
    }
    if (0xA0..=0xFF).contains(&code) {
        return StandardFont {
            family: FontFamily::Times,
            bold: false,
            italic: false,
        }
        .width_1000(ch)
        .min(1000);
    }
    if is_halfwidth_cjk_char(ch) {
        return 500;
    }
    if is_fullwidth_cjk_char(ch) {
        return 1000;
    }
    if (0x0100..=0x024F).contains(&code) {
        // Latin Extended-A/B: between narrow and full-width glyphs.
        return 600;
    }
    1000
}

/// Encode text for a standard PDF font's WinAnsiEncoding. Returns `None` for
/// characters outside ASCII/Latin-1 so the caller can fall back to the CJK
/// Type0 font.
fn encode_standard_text(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len());
    for ch in text.chars() {
        if is_standard_encodable(ch) {
            bytes.push(ch as u8);
        } else {
            return None;
        }
    }
    Some(bytes)
}

fn rgb_fill(color: u32) -> String {
    format!(
        "{:.4} {:.4} {:.4} rg",
        ((color >> 16) & 0xFF) as f32 / 255.0,
        ((color >> 8) & 0xFF) as f32 / 255.0,
        (color & 0xFF) as f32 / 255.0
    )
}

/// Scintilla's `InvertedLight` (`EditView.cxx`): invert the light component
/// and scale RGB so dark screen colours become printable light colours.
fn inverted_light(color: u32) -> u32 {
    let r = (color >> 16) & 0xFF;
    let g = (color >> 8) & 0xFF;
    let b = color & 0xFF;
    let l = (r + g + b) / 3;
    if l == 0 {
        return 0xFFFFFF;
    }
    let il = 0xFF - l;
    let scale = |channel: u32| ((channel * il) / l).min(0xFF);
    (scale(r) << 16) | (scale(g) << 8) | scale(b)
}

fn print_colours(settings: &PrintSettings, context: &PrintContext<'_>) -> (u32, u32, u32) {
    // Returns (body foreground, page background, line-number foreground).
    match settings.print_option {
        0 => (context.screen_fg, context.screen_bg, context.line_number_fg),
        1 => (
            inverted_light(context.screen_fg),
            inverted_light(context.screen_bg),
            inverted_light(context.line_number_fg),
        ),
        2 => (0x000000, 0xFFFFFF, 0x000000),
        _ => (context.screen_fg, 0xFFFFFF, context.line_number_fg),
    }
}

/// System font database shared by all prints. Loading scans fontconfig on
/// Linux and the platform font directories elsewhere; it is done once.
fn system_font_database() -> &'static fontdb::Database {
    static DB: OnceLock<fontdb::Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db
    })
}

/// Usage recorded while rendering content streams for an embedded font.
#[derive(Default)]
struct EmbeddedFontUsage {
    /// PDF glyph code (glyph ID or CFF CID) -> advance width in 1/1000 em.
    widths: BTreeMap<u16, u16>,
    /// PDF glyph code -> first Unicode scalar used for this glyph.
    unicode: BTreeMap<u16, char>,
}

/// Upper bound for an embedded font's line gap (1 em, in 1000-unit em
/// fractions). Unusual or malicious font tables can report huge gaps; capping
/// keeps page layout and line counts sane.
const MAX_LINE_GAP_PER_MILLE: i32 = 1000;

/// Standard Adobe-Japan1 `/HeiseiMin-W3` vertical metrics as em fractions:
/// ascent 0.88, descent 0.12, plus 0.2 line gap (a 1.2 em line advance) so
/// full-width glyph boxes do not touch between lines.
const TYPE0_FALLBACK_ASCENT: f32 = 0.88;
const TYPE0_FALLBACK_DESCENT: f32 = 0.12;
const TYPE0_FALLBACK_LINE_GAP: f32 = 0.2;

/// Scale an SFNT face's hhea/OS-2 vertical metrics to 1/1000 em, clamping the
/// line gap to `0..=MAX_LINE_GAP_PER_MILLE`. Returns `None` only when the em
/// size is invalid.
fn scaled_font_vertical_metrics(face: &SfntFace<'_>) -> Option<(i32, i32, i32)> {
    let units_per_em = face.units_per_em() as f32;
    if !units_per_em.is_finite() || units_per_em <= 0.0 {
        return None;
    }
    let scale = |value: i32| (value as f32 * 1000.0 / units_per_em).round() as i32;
    let ascent = scale(face.ascender() as i32);
    let descent = scale(face.descender() as i32);
    let line_gap = scale(face.line_gap() as i32).clamp(0, MAX_LINE_GAP_PER_MILLE);
    Some((ascent, descent, line_gap))
}

/// Convert an SFNT face's vertical metrics into em fractions usable by the
/// Type0 fallback body. Negative ascender/descent are treated as zero, a
/// line gap is clamped to `0..=1 em`, and faces with no vertical extent are
/// rejected so the caller keeps the Type0 standard metrics.
fn fallback_vertical_metrics(face: &SfntFace<'_>) -> Option<(f32, f32, f32)> {
    let (ascent, descent, line_gap) = scaled_font_vertical_metrics(face)?;
    let ascent = ascent.max(0) as f32 / 1000.0;
    let descent = (-descent).max(0) as f32 / 1000.0;
    if ascent + descent <= 0.0 {
        return None;
    }
    let line_gap = (line_gap as f32 / 1000.0).clamp(0.0, MAX_LINE_GAP_PER_MILLE as f32 / 1000.0);
    Some((ascent, descent, line_gap))
}

/// CFF `ROS` (character collection) data from a CID-keyed Top DICT.
struct CffCidSystemInfo {
    registry: String,
    ordering: String,
    supplement: u32,
}

/// Parsed CFF1 metadata needed for PDF embedding.
struct CffInfo {
    is_cid: bool,
    cid_by_gid: Option<Vec<u16>>,
    cid_system_info: Option<CffCidSystemInfo>,
}

/// PDF embedding details for a CFF1 outline font.
struct EmbeddedCff {
    cid_keyed: bool,
    /// CID for each glyph ID (CID-keyed CFF only; empty for name-keyed).
    cid_by_gid: Vec<u16>,
    /// Bare CFF table for `/FontFile3 /Subtype /CIDFontType0C`.
    cid_program: Option<Vec<u8>>,
    cid_system_info: Option<CffCidSystemInfo>,
}

struct CffIndexSpans {
    start: usize,
    end: usize,
    items: Vec<(usize, usize)>,
}

fn cff_index_spans(data: &[u8], pos: &mut usize) -> Option<CffIndexSpans> {
    let index_start = *pos;
    let count = be_u16(data, index_start)? as usize;
    *pos = index_start.checked_add(2)?;
    if count == 0 {
        return Some(CffIndexSpans {
            start: index_start,
            end: *pos,
            items: Vec::new(),
        });
    }
    let offset_size = *data.get(*pos)? as usize;
    *pos = pos.checked_add(1)?;
    if !(1..=4).contains(&offset_size) {
        return None;
    }
    let offsets_len = count.checked_add(1)?.checked_mul(offset_size)?;
    let offsets_start = *pos;
    let offsets_end = offsets_start.checked_add(offsets_len)?;
    if offsets_end > data.len() {
        return None;
    }
    let read_offset = |index: usize| -> Option<usize> {
        let at = offsets_start.checked_add(index.checked_mul(offset_size)?)?;
        let mut value = 0u32;
        for byte in data.get(at..at.checked_add(offset_size)?)? {
            value = value.checked_mul(256)?.checked_add(u32::from(*byte))?;
        }
        usize::try_from(value).ok()
    };
    if read_offset(0)? != 1 {
        return None;
    }
    let last = read_offset(count)?;
    if last == 0 {
        return None;
    }
    let data_start = offsets_end;
    let data_end = data_start.checked_add(last.checked_sub(1)?)?;
    if data_end > data.len() {
        return None;
    }
    let mut items = Vec::with_capacity(count);
    let mut previous = 1;
    for index in 1..=count {
        let current = read_offset(index)?;
        if current < previous {
            return None;
        }
        let item_start = data_start.checked_add(previous.checked_sub(1)?)?;
        let item_end = data_start.checked_add(current.checked_sub(1)?)?;
        items.push((item_start, item_end));
        previous = current;
    }
    *pos = data_end;
    Some(CffIndexSpans {
        start: index_start,
        end: data_end,
        items,
    })
}

fn cff_index_at<'a>(data: &'a [u8], pos: &mut usize) -> Option<Vec<&'a [u8]>> {
    let spans = cff_index_spans(data, pos)?;
    spans
        .items
        .iter()
        .map(|&(start, end)| data.get(start..end))
        .collect()
}

/// Write a CFF INDEX with the smallest offset size that fits the data.
fn cff_write_index(items: &[Vec<u8>]) -> Option<Vec<u8>> {
    let count = u16::try_from(items.len()).ok()?;
    let mut out = Vec::new();
    out.extend_from_slice(&count.to_be_bytes());
    if items.is_empty() {
        return Some(out);
    }
    let data_len = items
        .iter()
        .try_fold(0usize, |total, item| total.checked_add(item.len()))?;
    let last = data_len.checked_add(1)?;
    let offset_size = if last <= 0xFF {
        1
    } else if last <= 0xFFFF {
        2
    } else if last <= 0xFF_FFFF {
        3
    } else if last <= 0xFFFF_FFFF {
        4
    } else {
        return None;
    };
    out.push(offset_size as u8);
    let write_offset = |out: &mut Vec<u8>, value: usize| {
        let bytes = (value as u32).to_be_bytes();
        out.extend_from_slice(&bytes[4 - offset_size..]);
    };
    let mut offset = 1usize;
    write_offset(&mut out, offset);
    for item in items {
        offset = offset.checked_add(item.len())?;
        write_offset(&mut out, offset);
    }
    for item in items {
        out.extend_from_slice(item);
    }
    Some(out)
}

/// Maximum CFF DICT size and entry count accepted by [`cff_parse_dict_entries`].
/// Real Top/Private/Font DICTs are far smaller; these caps prevent malicious
/// fonts from amplifying memory with long operator or operand runs.
const CFF_MAX_DICT_LEN: usize = 4096;
const CFF_MAX_DICT_ENTRIES: usize = 1024;

struct CffDictEntryRaw {
    op: u16,
    operands: Vec<f64>,
    start: usize,
    end: usize,
}

fn cff_parse_dict_entries_raw(data: &[u8]) -> Option<Vec<CffDictEntryRaw>> {
    if data.len() > CFF_MAX_DICT_LEN {
        return None;
    }
    let mut entries = Vec::new();
    let mut operands: Vec<f64> = Vec::new();
    let mut index = 0usize;
    let mut entry_start = 0usize;
    while index < data.len() {
        let b0 = *data.get(index)?;
        index += 1;
        match b0 {
            0..=21 => {
                let op = if b0 == 12 {
                    let b1 = *data.get(index)?;
                    index += 1;
                    1200 + u16::from(b1)
                } else {
                    u16::from(b0)
                };
                if entries.len() >= CFF_MAX_DICT_ENTRIES {
                    return None;
                }
                entries.push(CffDictEntryRaw {
                    op,
                    operands: std::mem::take(&mut operands),
                    start: entry_start,
                    end: index,
                });
                entry_start = index;
            }
            28 => {
                let bytes = data.get(index..index.checked_add(2)?)?;
                index += 2;
                operands.push(f64::from(i16::from_be_bytes([bytes[0], bytes[1]])));
            }
            29 => {
                let bytes = data.get(index..index.checked_add(4)?)?;
                index += 4;
                let value = i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                operands.push(f64::from(value));
            }
            30 => {
                let mut done = false;
                while !done {
                    let byte = *data.get(index)?;
                    index += 1;
                    let high = byte >> 4;
                    let low = byte & 0x0F;
                    if high == 0x0F || low == 0x0F {
                        done = true;
                    }
                }
                operands.push(f64::NAN);
            }
            b1 @ 32..=246 => operands.push(f64::from(b1) - 139.0),
            b1 @ 247..=250 => {
                let b2 = *data.get(index)?;
                index += 1;
                operands.push(f64::from((u16::from(b1) - 247) * 256 + u16::from(b2) + 108));
            }
            b1 @ 251..=254 => {
                let b2 = *data.get(index)?;
                index += 1;
                operands.push(-f64::from(
                    (u16::from(b1) - 251) * 256 + u16::from(b2) + 108,
                ));
            }
            _ => return None,
        }
        if operands.len() > 48 {
            return None;
        }
    }
    if !operands.is_empty() {
        return None;
    }
    Some(entries)
}

fn cff_parse_dict_entries(data: &[u8]) -> Option<Vec<(u16, Vec<f64>)>> {
    Some(
        cff_parse_dict_entries_raw(data)?
            .into_iter()
            .map(|entry| (entry.op, entry.operands))
            .collect(),
    )
}

fn cff_dict_integer(value: f64) -> Option<i64> {
    if !value.is_finite() || value.fract() != 0.0 {
        return None;
    }
    if value < i64::MIN as f64 || value > i64::MAX as f64 {
        return None;
    }
    Some(value as i64)
}

fn cff_dict_offset(operands: &[f64]) -> Option<usize> {
    let [value] = operands else {
        return None;
    };
    usize::try_from(cff_dict_integer(*value)?).ok()
}

/// Validate a CFF Private DICT operand pair (`size`, `offset`) and ensure the
/// referenced bytes are in range and parse as a bounded DICT.
fn validate_cff_private_dict(data: &[u8], operands: &[f64]) -> Option<()> {
    let [size, offset] = operands else {
        return None;
    };
    let size = usize::try_from(cff_dict_integer(*size)?).ok()?;
    let offset = usize::try_from(cff_dict_integer(*offset)?).ok()?;
    let end = offset.checked_add(size)?;
    let slice = data.get(offset..end)?;
    let _ = cff_parse_dict_entries(slice)?;
    Some(())
}

fn parse_cff_charset(data: &[u8], offset: usize, num_glyphs: usize) -> Option<Vec<u16>> {
    if num_glyphs == 0 {
        return None;
    }
    let format = *data.get(offset)?;
    let mut pos = offset.checked_add(1)?;
    let mut entries = Vec::with_capacity(num_glyphs);
    entries.push(0u16);
    match format {
        0 => {
            let needed = (num_glyphs - 1).checked_mul(2)?;
            let bytes = data.get(pos..pos.checked_add(needed)?)?;
            let (chunks, _) = bytes.as_chunks::<2>();
            for chunk in chunks {
                entries.push(u16::from_be_bytes(*chunk));
            }
        }
        1 => {
            while entries.len() < num_glyphs {
                let bytes = data.get(pos..pos.checked_add(3)?)?;
                pos += 3;
                let first = u16::from_be_bytes([bytes[0], bytes[1]]);
                let left = usize::from(bytes[2]);
                for delta in 0..=left {
                    let cid = usize::from(first).checked_add(delta)?;
                    let cid = u16::try_from(cid).ok()?;
                    if entries.len() >= num_glyphs {
                        return None;
                    }
                    entries.push(cid);
                }
            }
        }
        2 => {
            while entries.len() < num_glyphs {
                let bytes = data.get(pos..pos.checked_add(4)?)?;
                pos += 4;
                let first = u16::from_be_bytes([bytes[0], bytes[1]]);
                let left = usize::from(u16::from_be_bytes([bytes[2], bytes[3]]));
                for delta in 0..=left {
                    let cid = usize::from(first).checked_add(delta)?;
                    let cid = u16::try_from(cid).ok()?;
                    if entries.len() >= num_glyphs {
                        return None;
                    }
                    entries.push(cid);
                }
            }
        }
        _ => return None,
    }
    Some(entries)
}

fn validate_cff_fd_select(
    data: &[u8],
    offset: usize,
    num_glyphs: usize,
    fd_count: usize,
) -> Option<()> {
    let format = *data.get(offset)?;
    match format {
        0 => {
            let start = offset.checked_add(1)?;
            let slice = data.get(start..start.checked_add(num_glyphs)?)?;
            if slice.iter().any(|&fd| usize::from(fd) >= fd_count) {
                return None;
            }
        }
        3 => {
            let mut pos = offset.checked_add(1)?;
            let range_count = be_u16(data, pos)? as usize;
            pos += 2;
            if range_count == 0 {
                return None;
            }
            let mut previous = None;
            for index in 0..range_count {
                let first = be_u16(data, pos)? as usize;
                pos += 2;
                let fd = *data.get(pos)? as usize;
                pos += 1;
                if index == 0 && first != 0 {
                    return None;
                }
                if let Some(prev) = previous
                    && first <= prev
                {
                    return None;
                }
                if first >= num_glyphs || fd >= fd_count {
                    return None;
                }
                previous = Some(first);
            }
            let sentinel = be_u16(data, pos)? as usize;
            if sentinel != num_glyphs {
                return None;
            }
        }
        _ => return None,
    }
    Some(())
}

/// CFF1 predefined standard strings (SIDs 0..=390, Appendix A of the CFF spec).
const CFF_STANDARD_STRINGS: [&str; 391] = [
    ".notdef",
    "space",
    "exclam",
    "quotedbl",
    "numbersign",
    "dollar",
    "percent",
    "ampersand",
    "quoteright",
    "parenleft",
    "parenright",
    "asterisk",
    "plus",
    "comma",
    "hyphen",
    "period",
    "slash",
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "colon",
    "semicolon",
    "less",
    "equal",
    "greater",
    "question",
    "at",
    "A",
    "B",
    "C",
    "D",
    "E",
    "F",
    "G",
    "H",
    "I",
    "J",
    "K",
    "L",
    "M",
    "N",
    "O",
    "P",
    "Q",
    "R",
    "S",
    "T",
    "U",
    "V",
    "W",
    "X",
    "Y",
    "Z",
    "bracketleft",
    "backslash",
    "bracketright",
    "asciicircum",
    "underscore",
    "quoteleft",
    "a",
    "b",
    "c",
    "d",
    "e",
    "f",
    "g",
    "h",
    "i",
    "j",
    "k",
    "l",
    "m",
    "n",
    "o",
    "p",
    "q",
    "r",
    "s",
    "t",
    "u",
    "v",
    "w",
    "x",
    "y",
    "z",
    "braceleft",
    "bar",
    "braceright",
    "asciitilde",
    "exclamdown",
    "cent",
    "sterling",
    "fraction",
    "yen",
    "florin",
    "section",
    "currency",
    "quotesingle",
    "quotedblleft",
    "guillemotleft",
    "guilsinglleft",
    "guilsinglright",
    "fi",
    "fl",
    "endash",
    "dagger",
    "daggerdbl",
    "periodcentered",
    "paragraph",
    "bullet",
    "quotesinglbase",
    "quotedblbase",
    "quotedblright",
    "guillemotright",
    "ellipsis",
    "perthousand",
    "questiondown",
    "grave",
    "acute",
    "circumflex",
    "tilde",
    "macron",
    "breve",
    "dotaccent",
    "dieresis",
    "ring",
    "cedilla",
    "hungarumlaut",
    "ogonek",
    "caron",
    "emdash",
    "AE",
    "ordfeminine",
    "Lslash",
    "Oslash",
    "OE",
    "ordmasculine",
    "ae",
    "dotlessi",
    "lslash",
    "oslash",
    "oe",
    "germandbls",
    "onesuperior",
    "logicalnot",
    "mu",
    "trademark",
    "Eth",
    "onehalf",
    "plusminus",
    "Thorn",
    "onequarter",
    "divide",
    "brokenbar",
    "degree",
    "thorn",
    "threequarters",
    "twosuperior",
    "registered",
    "minus",
    "eth",
    "multiply",
    "threesuperior",
    "copyright",
    "Aacute",
    "Acircumflex",
    "Adieresis",
    "Agrave",
    "Aring",
    "Atilde",
    "Ccedilla",
    "Eacute",
    "Ecircumflex",
    "Edieresis",
    "Egrave",
    "Iacute",
    "Icircumflex",
    "Idieresis",
    "Igrave",
    "Ntilde",
    "Oacute",
    "Ocircumflex",
    "Odieresis",
    "Ograve",
    "Otilde",
    "Scaron",
    "Uacute",
    "Ucircumflex",
    "Udieresis",
    "Ugrave",
    "Yacute",
    "Ydieresis",
    "Zcaron",
    "aacute",
    "acircumflex",
    "adieresis",
    "agrave",
    "aring",
    "atilde",
    "ccedilla",
    "eacute",
    "ecircumflex",
    "edieresis",
    "egrave",
    "iacute",
    "icircumflex",
    "idieresis",
    "igrave",
    "ntilde",
    "oacute",
    "ocircumflex",
    "odieresis",
    "ograve",
    "otilde",
    "scaron",
    "uacute",
    "ucircumflex",
    "udieresis",
    "ugrave",
    "yacute",
    "ydieresis",
    "zcaron",
    "exclamsmall",
    "Hungarumlautsmall",
    "dollaroldstyle",
    "dollarsuperior",
    "ampersandsmall",
    "Acutesmall",
    "parenleftsuperior",
    "parenrightsuperior",
    "twodotenleader",
    "onedotenleader",
    "zerooldstyle",
    "oneoldstyle",
    "twooldstyle",
    "threeoldstyle",
    "fouroldstyle",
    "fiveoldstyle",
    "sixoldstyle",
    "sevenoldstyle",
    "eightoldstyle",
    "nineoldstyle",
    "commasuperior",
    "threequartersemdash",
    "periodsuperior",
    "questionsmall",
    "asuperior",
    "bsuperior",
    "centsuperior",
    "dsuperior",
    "esuperior",
    "isuperior",
    "lsuperior",
    "msuperior",
    "nsuperior",
    "osuperior",
    "rsuperior",
    "ssuperior",
    "tsuperior",
    "ff",
    "ffi",
    "ffl",
    "parenleftinferior",
    "parenrightinferior",
    "Circumflexsmall",
    "hyphensuperior",
    "Gravesmall",
    "Asmall",
    "Bsmall",
    "Csmall",
    "Dsmall",
    "Esmall",
    "Fsmall",
    "Gsmall",
    "Hsmall",
    "Ismall",
    "Jsmall",
    "Ksmall",
    "Lsmall",
    "Msmall",
    "Nsmall",
    "Osmall",
    "Psmall",
    "Qsmall",
    "Rsmall",
    "Ssmall",
    "Tsmall",
    "Usmall",
    "Vsmall",
    "Wsmall",
    "Xsmall",
    "Ysmall",
    "Zsmall",
    "colonmonetary",
    "onefitted",
    "rupiah",
    "Tildesmall",
    "exclamdownsmall",
    "centoldstyle",
    "Lslashsmall",
    "Scaronsmall",
    "Zcaronsmall",
    "Dieresissmall",
    "Brevesmall",
    "Caronsmall",
    "Dotaccentsmall",
    "Macronsmall",
    "figuredash",
    "hypheninferior",
    "Ogoneksmall",
    "Ringsmall",
    "Cedillasmall",
    "questiondownsmall",
    "oneeighth",
    "threeeighths",
    "fiveeighths",
    "seveneighths",
    "onethird",
    "twothirds",
    "zerosuperior",
    "foursuperior",
    "fivesuperior",
    "sixsuperior",
    "sevensuperior",
    "eightsuperior",
    "ninesuperior",
    "zeroinferior",
    "oneinferior",
    "twoinferior",
    "threeinferior",
    "fourinferior",
    "fiveinferior",
    "sixinferior",
    "seveninferior",
    "eightinferior",
    "nineinferior",
    "centinferior",
    "dollarinferior",
    "periodinferior",
    "commainferior",
    "Agravesmall",
    "Aacutesmall",
    "Acircumflexsmall",
    "Atildesmall",
    "Adieresissmall",
    "Aringsmall",
    "AEsmall",
    "Ccedillasmall",
    "Egravesmall",
    "Eacutesmall",
    "Ecircumflexsmall",
    "Edieresissmall",
    "Igravesmall",
    "Iacutesmall",
    "Icircumflexsmall",
    "Idieresissmall",
    "Ethsmall",
    "Ntildesmall",
    "Ogravesmall",
    "Oacutesmall",
    "Ocircumflexsmall",
    "Otildesmall",
    "Odieresissmall",
    "OEsmall",
    "Oslashsmall",
    "Ugravesmall",
    "Uacutesmall",
    "Ucircumflexsmall",
    "Udieresissmall",
    "Yacutesmall",
    "Thornsmall",
    "Ydieresissmall",
    "001.000",
    "001.001",
    "001.002",
    "001.003",
    "Black",
    "Bold",
    "Book",
    "Light",
    "Medium",
    "Regular",
    "Roman",
    "Semibold",
];

fn cff_resolve_sid(sid: u16, strings: &[&[u8]]) -> Option<String> {
    if let Some(&standard) = CFF_STANDARD_STRINGS.get(usize::from(sid)) {
        return Some(standard.to_string());
    }
    let standard_count = u16::try_from(CFF_STANDARD_STRINGS.len()).ok()?;
    let index = usize::from(sid).checked_sub(usize::from(standard_count))?;
    let bytes = strings.get(index)?;
    if bytes.is_empty() {
        return None;
    }
    let mut name = String::with_capacity(bytes.len());
    for &byte in *bytes {
        if !(0x20..=0x7E).contains(&byte) {
            return None;
        }
        name.push(char::from(byte));
    }
    Some(name)
}

/// Parse a CFF1 table just deeply enough to validate its structure and read
/// CID-keyed metadata. CFF2 and malformed tables return `None` so callers
/// fall back safely.
fn parse_cff1(data: &[u8], expected_glyphs: u16) -> Option<CffInfo> {
    let major = *data.first()?;
    let header_size = usize::from(*data.get(2)?);
    let off_size = *data.get(3)?;
    if major != 1 || header_size < 4 || header_size > data.len() || !(1..=4).contains(&off_size) {
        return None;
    }
    let mut pos = header_size;
    let names = cff_index_at(data, &mut pos)?;
    if names.is_empty() {
        return None;
    }
    let top_dicts = cff_index_at(data, &mut pos)?;
    if top_dicts.len() != 1 {
        return None;
    }
    let strings = cff_index_at(data, &mut pos)?;
    let _global_subrs = cff_index_at(data, &mut pos)?;
    let entries = cff_parse_dict_entries(top_dicts[0])?;
    let mut charstrings_offset = None;
    let mut charset_offset = None;
    let mut encoding_offset = None;
    let mut ros = None;
    let mut fd_array_offset = None;
    let mut fd_select_offset = None;
    for (op, operands) in entries {
        match op {
            15 => charset_offset = Some(cff_dict_offset(&operands)?),
            16 => encoding_offset = Some(cff_dict_offset(&operands)?),
            17 => charstrings_offset = Some(cff_dict_offset(&operands)?),
            18 => validate_cff_private_dict(data, &operands)?,
            1230 => {
                let [registry, ordering, supplement] = operands.as_slice() else {
                    return None;
                };
                let registry = u16::try_from(cff_dict_integer(*registry)?).ok()?;
                let ordering = u16::try_from(cff_dict_integer(*ordering)?).ok()?;
                let supplement = u32::try_from(cff_dict_integer(*supplement)?).ok()?;
                ros = Some((registry, ordering, supplement));
            }
            1236 => fd_array_offset = Some(cff_dict_offset(&operands)?),
            1237 => fd_select_offset = Some(cff_dict_offset(&operands)?),
            _ => {}
        }
    }
    let charstrings_offset = charstrings_offset?;
    if charstrings_offset == 0 || charstrings_offset >= data.len() {
        return None;
    }
    let mut charstrings_pos = charstrings_offset;
    let char_strings = cff_index_at(data, &mut charstrings_pos)?;
    if char_strings.len() != usize::from(expected_glyphs) {
        return None;
    }
    let num_glyphs = usize::from(expected_glyphs);
    let charset_offset = charset_offset.unwrap_or(0);
    if let Some(encoding_offset) = encoding_offset
        && encoding_offset > 1
        && encoding_offset >= data.len()
    {
        return None;
    }
    if let Some((registry_sid, ordering_sid, supplement)) = ros {
        if charset_offset <= 2 {
            return None;
        }
        let cids = parse_cff_charset(data, charset_offset, num_glyphs)?;
        if cids.first() != Some(&0) {
            return None;
        }
        let mut seen = HashSet::with_capacity(cids.len());
        for &cid in &cids {
            if !seen.insert(cid) {
                return None;
            }
        }
        let fd_array_offset = fd_array_offset?;
        let fd_select_offset = fd_select_offset?;
        if fd_array_offset == 0
            || fd_array_offset >= data.len()
            || fd_select_offset == 0
            || fd_select_offset >= data.len()
        {
            return None;
        }
        let mut fd_array_pos = fd_array_offset;
        let fd_array = cff_index_at(data, &mut fd_array_pos)?;
        if fd_array.is_empty() {
            return None;
        }
        for font_dict in &fd_array {
            let font_dict_entries = cff_parse_dict_entries(font_dict)?;
            if font_dict_entries.is_empty() {
                return None;
            }
            for (op, operands) in font_dict_entries {
                if op == 18 {
                    validate_cff_private_dict(data, &operands)?;
                }
            }
        }
        validate_cff_fd_select(data, fd_select_offset, num_glyphs, fd_array.len())?;
        let registry = cff_resolve_sid(registry_sid, &strings)?;
        let ordering = cff_resolve_sid(ordering_sid, &strings)?;
        Some(CffInfo {
            is_cid: true,
            cid_by_gid: Some(cids),
            cid_system_info: Some(CffCidSystemInfo {
                registry,
                ordering,
                supplement,
            }),
        })
    } else {
        if charset_offset > 2 {
            let _ = parse_cff_charset(data, charset_offset, num_glyphs)?;
        }
        Some(CffInfo {
            is_cid: false,
            cid_by_gid: None,
            cid_system_info: None,
        })
    }
}

fn cff_push_dict_int(out: &mut Vec<u8>, value: i64) -> Option<()> {
    let value = i32::try_from(value).ok()?;
    out.push(29);
    out.extend_from_slice(&value.to_be_bytes());
    Some(())
}

fn cff_push_dict_op(out: &mut Vec<u8>, op: u16) -> Option<()> {
    if op >= 1200 {
        out.push(12);
        out.push(u8::try_from(op - 1200).ok()?);
    } else {
        out.push(u8::try_from(op).ok()?);
    }
    Some(())
}

fn serialize_cff_charset(cids: &[u16], format: u8) -> Option<Vec<u8>> {
    if cids.is_empty() || cids[0] != 0 {
        return None;
    }
    let mut out = vec![format];
    match format {
        0 => {
            for &cid in &cids[1..] {
                out.extend_from_slice(&cid.to_be_bytes());
            }
        }
        1 => {
            let mut index = 1;
            while index < cids.len() {
                let first = cids[index];
                let mut left = 0usize;
                while index + 1 + left < cids.len()
                    && left < usize::from(u8::MAX)
                    && usize::from(cids[index + 1 + left]) == usize::from(first) + 1 + left
                {
                    left += 1;
                }
                out.extend_from_slice(&first.to_be_bytes());
                out.push(left as u8);
                index += 1 + left;
            }
        }
        2 => {
            let mut index = 1;
            while index < cids.len() {
                let first = cids[index];
                let mut left = 0usize;
                while index + 1 + left < cids.len()
                    && left < usize::from(u16::MAX)
                    && usize::from(cids[index + 1 + left]) == usize::from(first) + 1 + left
                {
                    left += 1;
                }
                out.extend_from_slice(&first.to_be_bytes());
                out.extend_from_slice(&(left as u16).to_be_bytes());
                index += 1 + left;
            }
        }
        _ => return None,
    }
    Some(out)
}

/// Copy a Private DICT together with a referenced local Subrs INDEX (and any
/// gap up to it). The Private DICT's `Subrs` operand is relative to its own
/// start, so moving the whole blob keeps subroutine offsets valid.
fn cff_private_blob(data: &[u8], private_offset: usize, private_size: usize) -> Option<Vec<u8>> {
    let end = private_offset.checked_add(private_size)?;
    let private = data.get(private_offset..end)?;
    let entries = cff_parse_dict_entries(private)?;
    let mut blob_end = end;
    let mut subrs_seen = false;
    for (op, operands) in entries {
        if op != 19 {
            continue;
        }
        if subrs_seen {
            return None;
        }
        subrs_seen = true;
        let [relative] = operands.as_slice() else {
            return None;
        };
        let relative = usize::try_from(cff_dict_integer(*relative)?).ok()?;
        if relative < private_size {
            return None;
        }
        let mut pos = private_offset.checked_add(relative)?;
        let _ = cff_index_at(data, &mut pos)?;
        blob_end = blob_end.max(pos);
    }
    data.get(private_offset..blob_end).map(<[u8]>::to_vec)
}

fn cff_fd_select_bytes(data: &[u8], offset: usize, num_glyphs: usize) -> Option<Vec<u8>> {
    let format = *data.get(offset)?;
    let len = match format {
        0 => 1usize.checked_add(num_glyphs)?,
        3 => {
            let ranges = be_u16(data, offset.checked_add(1)?)? as usize;
            if ranges == 0 {
                return None;
            }
            5usize.checked_add(ranges.checked_mul(3)?)?
        }
        _ => return None,
    };
    data.get(offset..offset.checked_add(len)?)
        .map(<[u8]>::to_vec)
}

/// Maximum Type 2 stem hints accepted by the charstring validator (CFF spec).
const CFF_MAX_CHARSTRING_HINTS: usize = 96;
/// Maximum Type 2 subroutine nesting depth (CFF spec).
const CFF_MAX_SUBR_DEPTH: usize = 10;
/// Upper bound on interpreted instructions per used charstring.
const CFF_MAX_CHARSTRING_STEPS: usize = 100_000;
/// Maximum Type 2 operand stack depth (CFF spec).
const CFF_MAX_OPERANDS: usize = 48;

/// Return the local Subrs INDEX item spans referenced by a Private DICT.
fn cff_local_subr_items(
    data: &[u8],
    private_info: Option<(usize, usize)>,
) -> Option<Vec<(usize, usize)>> {
    let Some((size, offset)) = private_info else {
        return Some(Vec::new());
    };
    let end = offset.checked_add(size)?;
    let private = data.get(offset..end)?;
    let entries = cff_parse_dict_entries(private)?;
    let mut items = None;
    for (op, operands) in entries {
        if op != 19 {
            continue;
        }
        if items.is_some() {
            return None;
        }
        let [relative] = operands.as_slice() else {
            return None;
        };
        let relative = usize::try_from(cff_dict_integer(*relative)?).ok()?;
        if relative < size {
            return None;
        }
        let mut pos = offset.checked_add(relative)?;
        let index = cff_index_spans(data, &mut pos)?;
        items = Some(index.items);
    }
    Some(items.unwrap_or_default())
}

fn cff_subr_bias(count: usize) -> i32 {
    if count < 1240 {
        107
    } else if count < 33_900 {
        1131
    } else {
        32_768
    }
}

struct CffCharstringState {
    stack: Vec<Option<i32>>,
    hints: usize,
    width_consumed: bool,
    steps: usize,
    ended: bool,
}

impl CffCharstringState {
    fn push(&mut self, value: Option<i32>) -> Option<()> {
        if self.stack.len() >= CFF_MAX_OPERANDS {
            return None;
        }
        self.stack.push(value);
        Some(())
    }

    fn pop(&mut self) -> Option<Option<i32>> {
        self.stack.pop()
    }
}

/// Static Type 2 charstring interpreter used to prove that replacing unused
/// charstrings with `endchar` cannot affect used glyphs. Subroutines are
/// followed with their real bias and hint state; `endchar` is accepted only
/// with zero or one operand (no deprecated `seac` composition), flex operators
/// require their exact operand count, and any unresolved/recursive call,
/// unknown escaped operator, overlong hint mask or malformed instruction
/// rejects the whole subset.
struct CffCharstringChecker<'a> {
    data: &'a [u8],
    local_subrs: &'a [(usize, usize)],
    global_subrs: &'a [(usize, usize)],
}

impl CffCharstringChecker<'_> {
    fn check(&self, bytes: &[u8]) -> bool {
        let mut state = CffCharstringState {
            stack: Vec::new(),
            hints: 0,
            width_consumed: false,
            steps: 0,
            ended: false,
        };
        self.run(bytes, false, 0, &mut state).is_some() && state.ended
    }

    fn run(
        &self,
        bytes: &[u8],
        is_subr: bool,
        depth: usize,
        state: &mut CffCharstringState,
    ) -> Option<()> {
        let mut pos = 0usize;
        while pos < bytes.len() {
            state.steps = state.steps.checked_add(1)?;
            if state.steps > CFF_MAX_CHARSTRING_STEPS {
                return None;
            }
            let b = *bytes.get(pos)?;
            pos += 1;
            match b {
                32..=246 => state.push(Some(i32::from(b) - 139))?,
                247..=250 => {
                    let b1 = i32::from(*bytes.get(pos)?);
                    pos += 1;
                    state.push(Some((i32::from(b) - 247) * 256 + b1 + 108))?;
                }
                251..=254 => {
                    let b1 = i32::from(*bytes.get(pos)?);
                    pos += 1;
                    state.push(Some(-(i32::from(b) - 251) * 256 - b1 - 108))?;
                }
                28 => {
                    let raw = bytes.get(pos..pos.checked_add(2)?)?;
                    pos += 2;
                    state.push(Some(i32::from(i16::from_be_bytes([raw[0], raw[1]]))))?;
                }
                255 => {
                    let _ = bytes.get(pos..pos.checked_add(4)?)?;
                    pos += 4;
                    state.push(None)?;
                }
                1 | 3 | 18 | 23 => {
                    let count = state.stack.len();
                    if count % 2 == 1 && state.width_consumed {
                        return None;
                    }
                    state.width_consumed = true;
                    state.hints = state.hints.checked_add(count / 2)?;
                    if state.hints > CFF_MAX_CHARSTRING_HINTS {
                        return None;
                    }
                    state.stack.clear();
                }
                4..=8 | 21 | 22 | 24..=27 | 30 | 31 => {
                    state.width_consumed = true;
                    state.stack.clear();
                }
                10 | 29 => {
                    let operand = state.pop()??;
                    let subrs = if b == 10 {
                        self.local_subrs
                    } else {
                        self.global_subrs
                    };
                    let target = i64::from(operand) + i64::from(cff_subr_bias(subrs.len()));
                    let target = usize::try_from(target).ok()?;
                    let (start, end) = *subrs.get(target)?;
                    if depth >= CFF_MAX_SUBR_DEPTH {
                        return None;
                    }
                    let sub_bytes = self.data.get(start..end)?;
                    self.run(sub_bytes, true, depth + 1, state)?;
                    if state.ended {
                        return (pos == bytes.len()).then_some(());
                    }
                }
                11 => {
                    if is_subr {
                        return Some(());
                    }
                    return None;
                }
                12 => {
                    let escaped = *bytes.get(pos)?;
                    pos += 1;
                    self.escaped_op(escaped, state)?;
                }
                14 => {
                    if state.stack.len() > 1 || pos != bytes.len() {
                        return None;
                    }
                    state.stack.clear();
                    state.ended = true;
                    return Some(());
                }
                19 | 20 => {
                    if !state.stack.is_empty() {
                        let count = state.stack.len();
                        if count % 2 == 1 && state.width_consumed {
                            return None;
                        }
                        state.width_consumed = true;
                        state.hints = state.hints.checked_add(count / 2)?;
                        if state.hints > CFF_MAX_CHARSTRING_HINTS {
                            return None;
                        }
                        state.stack.clear();
                    }
                    if state.hints == 0 {
                        return None;
                    }
                    let mask_len = state.hints.div_ceil(8);
                    pos = pos.checked_add(mask_len)?;
                    if pos > bytes.len() {
                        return None;
                    }
                }
                _ => return None,
            }
            if state.stack.len() > CFF_MAX_OPERANDS {
                return None;
            }
        }
        if is_subr { Some(()) } else { None }
    }

    fn escaped_op(&self, op: u8, state: &mut CffCharstringState) -> Option<()> {
        match op {
            3 | 4 | 10 | 11 | 12 | 15 | 24 => {
                state.pop()?;
                state.pop()?;
                state.push(None)?;
            }
            5 | 9 | 14 | 26 => {
                state.pop()?;
                state.push(None)?;
            }
            18 => {
                state.pop()?;
            }
            20 => {
                state.pop()?;
                state.pop()?;
            }
            21 => {
                state.pop()?;
                state.push(None)?;
            }
            22 => {
                for _ in 0..4 {
                    state.pop()?;
                }
                state.push(None)?;
            }
            23 => state.push(None)?,
            27 => {
                let top = *state.stack.last()?;
                state.push(top)?;
            }
            28 => {
                if state.stack.len() < 2 {
                    return None;
                }
                let len = state.stack.len();
                state.stack.swap(len - 1, len - 2);
            }
            29 => {
                state.pop()?;
                state.push(None)?;
            }
            30 => {
                let _roll = state.pop()??;
                let count = state.pop()??;
                let count = usize::try_from(count).ok()?;
                if count > state.stack.len() {
                    return None;
                }
                let start = state.stack.len() - count;
                for slot in &mut state.stack[start..] {
                    *slot = None;
                }
            }
            34..=37 => {
                let required = match op {
                    34 => 7,  // hflex: dx1 dx2 dy2 dx3 dx4 dx5 dx6
                    35 => 13, // flex: dx1 dy1 ... dx6 dy6 fd
                    36 => 9,  // hflex1: dx1 dy1 dx2 dy2 dx3 dx4 dx5 dy5 dx6
                    _ => 11,  // flex1: dx1 dy1 ... dx5 dy5 d6
                };
                if state.stack.len() != required {
                    return None;
                }
                state.width_consumed = true;
                state.stack.clear();
            }
            _ => return None,
        }
        Some(())
    }
}

/// Check that a used name-keyed Type 2 charstring, including every subroutine
/// reachable from it, is safe to keep verbatim after unused charstrings are
/// replaced with `endchar`. Subroutines are preserved unchanged by the subset,
/// so literal calls, hint masks and flex/arithmetic operators are supported;
/// deprecated `seac` endchar composition, unresolved calls, recursion and any
/// unrecognized instruction return `false` so callers fall back to the whole
/// font.
fn cff_charstring_is_subset_safe(
    data: &[u8],
    charstring: &[u8],
    local_subrs: &[(usize, usize)],
    global_subrs: &[(usize, usize)],
) -> bool {
    CffCharstringChecker {
        data,
        local_subrs,
        global_subrs,
    }
    .check(charstring)
}

struct CffSubsetOffsets {
    charset: Option<usize>,
    charstrings: usize,
    private: Option<(usize, usize)>,
    fd_array: Option<usize>,
    fd_select: Option<usize>,
}

struct CffFdDict {
    raw: Vec<u8>,
    entries: Vec<CffDictEntryRaw>,
    private: Option<(usize, usize)>,
}

fn rebuild_cff_top_dict(
    raw: &[u8],
    entries: &[CffDictEntryRaw],
    offsets: &CffSubsetOffsets,
) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for entry in entries {
        match entry.op {
            15 => {
                if let Some(charset) = offsets.charset {
                    cff_push_dict_int(&mut out, charset as i64)?;
                    cff_push_dict_op(&mut out, 15)?;
                } else {
                    out.extend_from_slice(raw.get(entry.start..entry.end)?);
                }
            }
            16 => {
                // CFF Encoding is unused by OpenType/CID PDF embedding.
            }
            17 => {
                cff_push_dict_int(&mut out, offsets.charstrings as i64)?;
                cff_push_dict_op(&mut out, 17)?;
            }
            18 => {
                let (size, offset) = offsets.private?;
                cff_push_dict_int(&mut out, size as i64)?;
                cff_push_dict_int(&mut out, offset as i64)?;
                cff_push_dict_op(&mut out, 18)?;
            }
            1236 => {
                cff_push_dict_int(&mut out, offsets.fd_array? as i64)?;
                cff_push_dict_op(&mut out, 1236)?;
            }
            1237 => {
                cff_push_dict_int(&mut out, offsets.fd_select? as i64)?;
                cff_push_dict_op(&mut out, 1237)?;
            }
            _ => out.extend_from_slice(raw.get(entry.start..entry.end)?),
        }
    }
    Some(out)
}

fn rebuild_cff_fd_dict(
    raw: &[u8],
    entries: &[CffDictEntryRaw],
    private: Option<(usize, usize)>,
) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for entry in entries {
        if entry.op == 18 {
            let (size, offset) = private?;
            cff_push_dict_int(&mut out, size as i64)?;
            cff_push_dict_int(&mut out, offset as i64)?;
            cff_push_dict_op(&mut out, 18)?;
        } else {
            out.extend_from_slice(raw.get(entry.start..entry.end)?);
        }
    }
    Some(out)
}

/// Keep every CFF glyph slot (so GID/CID mapping, `/W`, `/ToUnicode`, cmap and
/// hmtx stay valid) and replace unused Type 2 charstrings with `endchar`.
/// Returns `None` for unsupported structures, name-keyed charstrings (or
/// reachable subroutines) that cannot be verified `seac`-free, or when the
/// result would not be smaller than the original program.
fn subset_cff_program(
    program: &[u8],
    expected_glyphs: u16,
    used_gids: &BTreeSet<u16>,
) -> Option<Vec<u8>> {
    let num_glyphs = usize::from(expected_glyphs);
    if num_glyphs == 0 || program.is_empty() {
        return None;
    }
    let original_info = parse_cff1(program, expected_glyphs)?;
    let is_cid = original_info.is_cid;
    let header_size = usize::from(*program.get(2)?);
    let off_size = *program.get(3)?;
    if *program.first()? != 1
        || header_size < 4
        || header_size > program.len()
        || !(1..=4).contains(&off_size)
    {
        return None;
    }
    let header = program.get(..header_size)?.to_vec();
    let mut pos = header_size;
    let name_index = cff_index_spans(program, &mut pos)?;
    if name_index.items.is_empty() {
        return None;
    }
    let top_index = cff_index_spans(program, &mut pos)?;
    let [top_range] = top_index.items.as_slice() else {
        return None;
    };
    let top_range = *top_range;
    let strings_index = cff_index_spans(program, &mut pos)?;
    let global_subrs_index = cff_index_spans(program, &mut pos)?;
    let top_raw = program.get(top_range.0..top_range.1)?;
    let top_entries = cff_parse_dict_entries_raw(top_raw)?;

    let mut charstrings_offset = None;
    let mut charset_offset = None;
    let mut private_info = None;
    let mut fd_array_offset = None;
    let mut fd_select_offset = None;
    let mut ros_seen = false;
    for entry in &top_entries {
        match entry.op {
            15 => {
                if charset_offset
                    .replace(cff_dict_offset(&entry.operands)?)
                    .is_some()
                {
                    return None;
                }
            }
            16 => {}
            17 => {
                if charstrings_offset
                    .replace(cff_dict_offset(&entry.operands)?)
                    .is_some()
                {
                    return None;
                }
            }
            18 => {
                let [size, offset] = entry.operands.as_slice() else {
                    return None;
                };
                let size = usize::try_from(cff_dict_integer(*size)?).ok()?;
                let offset = usize::try_from(cff_dict_integer(*offset)?).ok()?;
                if private_info.replace((size, offset)).is_some() {
                    return None;
                }
            }
            1230 => {
                if ros_seen {
                    return None;
                }
                ros_seen = true;
            }
            1236 => {
                if fd_array_offset
                    .replace(cff_dict_offset(&entry.operands)?)
                    .is_some()
                {
                    return None;
                }
            }
            1237 => {
                if fd_select_offset
                    .replace(cff_dict_offset(&entry.operands)?)
                    .is_some()
                {
                    return None;
                }
            }
            _ => {}
        }
    }
    if ros_seen != is_cid {
        return None;
    }
    let charstrings_offset = charstrings_offset?;
    if charstrings_offset == 0 || charstrings_offset >= program.len() {
        return None;
    }
    let mut charstrings_pos = charstrings_offset;
    let charstrings_index = cff_index_spans(program, &mut charstrings_pos)?;
    if charstrings_index.items.len() != num_glyphs {
        return None;
    }

    let materialize_charset = matches!(charset_offset, Some(offset) if offset > 2 || is_cid);
    if is_cid && !materialize_charset {
        return None;
    }
    let new_charset = if materialize_charset {
        let offset = charset_offset?;
        if offset >= program.len() {
            return None;
        }
        let cids = parse_cff_charset(program, offset, num_glyphs)?;
        let format = *program.get(offset)?;
        if is_cid && Some(&cids) != original_info.cid_by_gid.as_ref() {
            return None;
        }
        Some(serialize_cff_charset(&cids, format)?)
    } else {
        None
    };

    let mut kept_gids = BTreeSet::new();
    kept_gids.insert(0u16);
    for &gid in used_gids {
        if usize::from(gid) < num_glyphs {
            kept_gids.insert(gid);
        }
    }
    if !is_cid {
        let local_subrs = cff_local_subr_items(program, private_info)?;
        for &gid in &kept_gids {
            let (start, end) = *charstrings_index.items.get(usize::from(gid))?;
            if !cff_charstring_is_subset_safe(
                program,
                program.get(start..end)?,
                &local_subrs,
                &global_subrs_index.items,
            ) {
                return None;
            }
        }
    }
    let mut new_charstrings_items = Vec::with_capacity(num_glyphs);
    for gid in 0..num_glyphs {
        if kept_gids.contains(&(gid as u16)) {
            let (start, end) = *charstrings_index.items.get(gid)?;
            new_charstrings_items.push(program.get(start..end)?.to_vec());
        } else {
            new_charstrings_items.push(vec![14]);
        }
    }
    let new_charstrings = cff_write_index(&new_charstrings_items)?;

    let mut private_blobs: Vec<((usize, usize), Vec<u8>)> = Vec::new();
    let mut fd_dicts: Vec<CffFdDict> = Vec::new();
    let mut fd_select_data = None;
    if is_cid {
        let fd_array_offset = fd_array_offset?;
        let fd_select_offset = fd_select_offset?;
        if fd_array_offset == 0
            || fd_array_offset >= program.len()
            || fd_select_offset == 0
            || fd_select_offset >= program.len()
        {
            return None;
        }
        let mut fd_pos = fd_array_offset;
        let fd_index = cff_index_spans(program, &mut fd_pos)?;
        if fd_index.items.is_empty() {
            return None;
        }
        for &(start, end) in &fd_index.items {
            let raw = program.get(start..end)?;
            let entries = cff_parse_dict_entries_raw(raw)?;
            let mut private = None;
            for entry in &entries {
                if entry.op != 18 {
                    continue;
                }
                let [size, offset] = entry.operands.as_slice() else {
                    return None;
                };
                let size = usize::try_from(cff_dict_integer(*size)?).ok()?;
                let offset = usize::try_from(cff_dict_integer(*offset)?).ok()?;
                if private.replace((size, offset)).is_some() {
                    return None;
                }
            }
            if let Some((size, offset)) = private {
                let key = (offset, size);
                if !private_blobs.iter().any(|(existing, _)| *existing == key) {
                    let blob = cff_private_blob(program, offset, size)?;
                    private_blobs.push((key, blob));
                }
            }
            fd_dicts.push(CffFdDict {
                raw: raw.to_vec(),
                entries,
                private,
            });
        }
        fd_select_data = Some(cff_fd_select_bytes(program, fd_select_offset, num_glyphs)?);
    } else if let Some((size, offset)) = private_info {
        let blob = cff_private_blob(program, offset, size)?;
        private_blobs.push(((offset, size), blob));
    }

    let placeholder_offsets = CffSubsetOffsets {
        charset: new_charset.as_ref().map(|_| 0),
        charstrings: 0,
        private: private_info.map(|(size, _)| (size, 0)),
        fd_array: is_cid.then_some(0),
        fd_select: is_cid.then_some(0),
    };
    let top_placeholder = rebuild_cff_top_dict(top_raw, &top_entries, &placeholder_offsets)?;
    let top_index_placeholder = cff_write_index(&[top_placeholder])?;
    let fd_array_placeholder = if is_cid {
        let mut dicts = Vec::with_capacity(fd_dicts.len());
        for fd in &fd_dicts {
            let placeholder_private = fd.private.map(|(size, _)| (size, 0));
            dicts.push(rebuild_cff_fd_dict(
                &fd.raw,
                &fd.entries,
                placeholder_private,
            )?);
        }
        Some(cff_write_index(&dicts)?)
    } else {
        None
    };

    let name_bytes = program.get(name_index.start..name_index.end)?;
    let strings_bytes = program.get(strings_index.start..strings_index.end)?;
    let global_subrs_bytes = program.get(global_subrs_index.start..global_subrs_index.end)?;
    let mut cursor = header.len();
    cursor = cursor.checked_add(name_bytes.len())?;
    cursor = cursor.checked_add(top_index_placeholder.len())?;
    cursor = cursor.checked_add(strings_bytes.len())?;
    cursor = cursor.checked_add(global_subrs_bytes.len())?;
    let charset_pos = if let Some(charset) = &new_charset {
        let pos = cursor;
        cursor = cursor.checked_add(charset.len())?;
        Some(pos)
    } else {
        None
    };
    let charstrings_pos = cursor;
    cursor = cursor.checked_add(new_charstrings.len())?;
    let mut private_new = HashMap::new();
    for (key, blob) in &private_blobs {
        let pos = cursor;
        cursor = cursor.checked_add(blob.len())?;
        private_new.insert(*key, pos);
    }
    let fd_array_pos = if is_cid {
        let pos = cursor;
        cursor = cursor.checked_add(fd_array_placeholder.as_ref()?.len())?;
        Some(pos)
    } else {
        None
    };
    let fd_select_pos = if let Some(select) = &fd_select_data {
        let pos = cursor;
        cursor = cursor.checked_add(select.len())?;
        Some(pos)
    } else {
        None
    };

    let top_private = match private_info {
        Some((size, offset)) => {
            let new_offset = *private_new.get(&(offset, size))?;
            Some((size, new_offset))
        }
        None => None,
    };
    let actual_offsets = CffSubsetOffsets {
        charset: charset_pos,
        charstrings: charstrings_pos,
        private: top_private,
        fd_array: fd_array_pos,
        fd_select: fd_select_pos,
    };
    let top_actual = rebuild_cff_top_dict(top_raw, &top_entries, &actual_offsets)?;
    let top_index_actual = cff_write_index(&[top_actual])?;
    if top_index_actual.len() != top_index_placeholder.len() {
        return None;
    }
    let fd_array_actual = if is_cid {
        let mut dicts = Vec::with_capacity(fd_dicts.len());
        for fd in &fd_dicts {
            let actual_private = match fd.private {
                Some((size, offset)) => {
                    let new_offset = *private_new.get(&(offset, size))?;
                    Some((size, new_offset))
                }
                None => None,
            };
            dicts.push(rebuild_cff_fd_dict(&fd.raw, &fd.entries, actual_private)?);
        }
        let actual = cff_write_index(&dicts)?;
        if Some(actual.len()) != fd_array_placeholder.as_ref().map(Vec::len) {
            return None;
        }
        Some(actual)
    } else {
        None
    };

    let mut out = Vec::with_capacity(cursor);
    out.extend_from_slice(&header);
    out.extend_from_slice(name_bytes);
    out.extend_from_slice(&top_index_actual);
    out.extend_from_slice(strings_bytes);
    out.extend_from_slice(global_subrs_bytes);
    if let Some(charset) = &new_charset {
        if Some(out.len()) != charset_pos {
            return None;
        }
        out.extend_from_slice(charset);
    }
    if out.len() != charstrings_pos {
        return None;
    }
    out.extend_from_slice(&new_charstrings);
    for (key, blob) in &private_blobs {
        if Some(out.len()) != private_new.get(key).copied() {
            return None;
        }
        out.extend_from_slice(blob);
    }
    if let Some(fd_array) = &fd_array_actual {
        if Some(out.len()) != fd_array_pos {
            return None;
        }
        out.extend_from_slice(fd_array);
    }
    if let Some(fd_select) = &fd_select_data {
        if Some(out.len()) != fd_select_pos {
            return None;
        }
        out.extend_from_slice(fd_select);
    }
    if out.len() != cursor {
        return None;
    }
    let subset_info = parse_cff1(&out, expected_glyphs)?;
    if subset_info.is_cid != is_cid || subset_info.cid_by_gid != original_info.cid_by_gid {
        return None;
    }
    (out.len() < program.len()).then_some(out)
}

/// Replace one SFNT table and rebuild the standalone SFNT with fresh offsets
/// and checksums.
fn replace_sfnt_table(data: &[u8], tag: &[u8; 4], replacement: &[u8]) -> Option<Vec<u8>> {
    let (version, tables) = parse_sfnt_tables(data)?;
    let mut replaced = false;
    let mut owned: Vec<([u8; 4], Vec<u8>)> = Vec::with_capacity(tables.len());
    for table in &tables {
        if &table.tag == tag {
            if replaced {
                return None;
            }
            replaced = true;
            owned.push((table.tag, replacement.to_vec()));
        } else {
            owned.push((table.tag, table.data.to_vec()));
        }
    }
    if !replaced {
        return None;
    }
    build_standalone_sfnt(version, owned)
}

/// A validated, embedded TrueType or CFF font program.
struct EmbeddedFont {
    base_name: String,
    data: Vec<u8>,
    units_per_em: f32,
    ascent: i32,
    descent: i32,
    /// Recommended extra line spacing in 1000-unit em fractions, clamped to
    /// `0..=MAX_LINE_GAP_PER_MILLE`.
    line_gap: i32,
    cap_height: i32,
    italic_angle: f32,
    bbox: [i32; 4],
    flags: u32,
    /// Cached mapping of char -> (PDF glyph code, advance width in 1/1000 em).
    /// The PDF glyph code is the glyph ID for TrueType and name-keyed CFF
    /// OpenType fonts, and the CFF charset CID for CID-keyed CFF fonts.
    glyphs: HashMap<char, Option<(u16, u16)>>,
    usage: EmbeddedFontUsage,
    /// Present when the embedded program is CFF1-based.
    cff: Option<EmbeddedCff>,
    /// OS/2 `fsType` bit 8 (`0x0100`, No subsetting). When set, the original
    /// font program is embedded whole and no subset tag is applied.
    no_subsetting: bool,
}

impl EmbeddedFont {
    /// Parse and validate font data. TTC collections select the face matching
    /// `postscript_name` when present, otherwise the first embeddable face.
    /// TrueType variable fonts are embedded as their default instance with
    /// variation tables removed unless `fsType` sets No subsetting (`0x0100`),
    /// in which case the full original program including variation tables is
    /// kept. CFF1 fonts are embedded with unused charstrings blanked when that
    /// is safe and shrink the program (name-keyed as `/FontFile3
    /// /Subtype /OpenType`, CID-keyed as `/CIDFontType0C`), otherwise whole;
    /// CFF2 and variable CFF fonts return `None`, as do fonts whose license
    /// flags forbid outline embedding.
    fn from_bytes(data: Vec<u8>, postscript_name: &str) -> Option<Self> {
        if data.starts_with(b"ttcf") {
            let count = ttc_face_count(&data)?;
            let wanted = postscript_name.trim();
            if !wanted.is_empty() {
                for index in 0..count {
                    let Some(face_data) = extract_ttc_face(&data, index) else {
                        continue;
                    };
                    if sfnt_postscript_name(&face_data)
                        .is_some_and(|name| name.eq_ignore_ascii_case(wanted))
                    {
                        return Self::from_sfnt_bytes(face_data, postscript_name);
                    }
                }
            }
            for index in 0..count {
                let Some(face_data) = extract_ttc_face(&data, index) else {
                    continue;
                };
                if let Some(font) = Self::from_sfnt_bytes(face_data, postscript_name) {
                    return Some(font);
                }
            }
            return None;
        }
        Self::from_sfnt_bytes(data, postscript_name)
    }

    fn from_sfnt_bytes(mut data: Vec<u8>, postscript_name: &str) -> Option<Self> {
        let no_subsetting = SfntFace::parse(&data)?.no_subsetting();
        let (cff, has_variation) = {
            let cff_table = {
                let face = SfntFace::parse(&data)?;
                if face.has_table(b"CFF2") {
                    return None;
                }
                if let Some(table) = face.table_data(b"cff ") {
                    if face.has_table(b"fvar") || face.has_table(b"gvar") {
                        return None;
                    }
                    Some(table.to_vec())
                } else {
                    if !face.has_table(b"glyf") {
                        return None;
                    }
                    None
                }
            };
            if let Some(cff_table) = cff_table {
                let face = SfntFace::parse(&data)?;
                let cff_info = parse_cff1(&cff_table, face.number_of_glyphs())?;
                drop(face);
                let version = u32::from_be_bytes(*b"OTTO");
                if be_u32(&data, 0)? != version {
                    let (_, tables) = parse_sfnt_tables(&data)?;
                    let owned = tables
                        .iter()
                        .map(|table| (table.tag, table.data.to_vec()))
                        .collect();
                    data = build_standalone_sfnt(version, owned)?;
                }
                let embedded_cff = EmbeddedCff {
                    cid_keyed: cff_info.is_cid,
                    cid_by_gid: cff_info.cid_by_gid.unwrap_or_default(),
                    cid_program: cff_info.is_cid.then_some(cff_table),
                    cid_system_info: cff_info.cid_system_info,
                };
                (Some(embedded_cff), false)
            } else {
                let face = SfntFace::parse(&data)?;
                (None, face.has_table(b"fvar") || face.has_table(b"gvar"))
            }
        };
        if has_variation && !no_subsetting {
            data = strip_variation_tables(&data)?;
        }
        let face = SfntFace::parse(&data)?;
        if cff.is_none() {
            if !face.has_table(b"glyf")
                || face.has_table(b"cff ")
                || face.has_table(b"CFF2")
                || (!no_subsetting && face.has_table(b"fvar"))
            {
                return None;
            }
        } else if !face.has_table(b"cff ")
            || face.has_table(b"CFF2")
            || face.has_table(b"fvar")
            || face.has_table(b"gvar")
        {
            return None;
        }
        if !face.embedding_allowed {
            return None;
        }
        let units_per_em = face.units_per_em() as f32;
        if units_per_em <= 0.0 {
            return None;
        }
        let scale = |value: i32| -> i32 { (value as f32 * 1000.0 / units_per_em).round() as i32 };
        let bbox = face.global_bounding_box();
        let cap_height = face.capital_height().unwrap_or_else(|| face.ascender());
        let mut flags = 4; // Symbolic: glyph codes are mapped through Identity-H.
        if face.is_monospaced() {
            flags |= 1; // FixedPitch.
        }
        if face.is_italic() {
            flags |= 64; // Italic.
        }
        let (ascent, descent, line_gap) = scaled_font_vertical_metrics(&face)?;
        let cap_height = scale(cap_height as i32);
        let italic_angle = face.italic_angle();
        let bbox = [
            scale(bbox[0] as i32),
            scale(bbox[1] as i32),
            scale(bbox[2] as i32),
            scale(bbox[3] as i32),
        ];
        Some(Self {
            base_name: sanitize_font_name(postscript_name),
            data,
            units_per_em,
            ascent,
            descent,
            line_gap,
            cap_height,
            italic_angle,
            bbox,
            flags,
            glyphs: HashMap::new(),
            usage: EmbeddedFontUsage::default(),
            cff,
            no_subsetting,
        })
    }
}

fn sanitize_font_name(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else if !ch.is_whitespace() {
            out.push('-');
        }
    }
    if out.is_empty() {
        "EmbeddedFont".to_string()
    } else if out.starts_with(|c: char| c.is_ascii_digit()) {
        format!("NPP{out}")
    } else {
        out
    }
}

fn be_i16(data: &[u8], offset: usize) -> Option<i16> {
    Some(be_u16(data, offset)? as i16)
}

fn be_u16(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn be_u32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

struct SfntTable<'a> {
    tag: [u8; 4],
    data: &'a [u8],
}

fn parse_sfnt_tables_at(data: &[u8], base: usize) -> Option<(u32, Vec<SfntTable<'_>>)> {
    if base.checked_add(12)? > data.len() {
        return None;
    }
    let version = be_u32(data, base)?;
    if version != 0x0001_0000
        && version != u32::from_be_bytes(*b"true")
        && version != u32::from_be_bytes(*b"OTTO")
    {
        return None;
    }
    let count = be_u16(data, base + 4)? as usize;
    let mut tables = Vec::with_capacity(count);
    for index in 0..count {
        let record = base.checked_add(12)?.checked_add(index.checked_mul(16)?)?;
        if record + 16 > data.len() {
            return None;
        }
        let tag: [u8; 4] = data[record..record + 4].try_into().ok()?;
        let offset = be_u32(data, record + 8)? as usize;
        let length = be_u32(data, record + 12)? as usize;
        let table_data = data.get(offset..offset.checked_add(length)?)?;
        tables.push(SfntTable {
            tag,
            data: table_data,
        });
    }
    Some((version, tables))
}

fn parse_sfnt_tables(data: &[u8]) -> Option<(u32, Vec<SfntTable<'_>>)> {
    parse_sfnt_tables_at(data, 0)
}

/// Number of faces in a TrueType Collection (`ttcf`) header.
fn ttc_face_count(data: &[u8]) -> Option<usize> {
    if !data.starts_with(b"ttcf") {
        return None;
    }
    let major = be_u16(data, 4)?;
    let _minor = be_u16(data, 6)?;
    if !matches!(major, 1 | 2) {
        return None;
    }
    let count = be_u32(data, 8)? as usize;
    if count == 0 {
        return None;
    }
    let offset_table_len = count.checked_mul(4)?;
    if data.len() < 12usize.checked_add(offset_table_len)? {
        return None;
    }
    Some(count)
}

fn ttc_face_offset(data: &[u8], face_index: usize) -> Option<usize> {
    let count = ttc_face_count(data)?;
    if face_index >= count {
        return None;
    }
    let offset = be_u32(data, 12 + face_index * 4)? as usize;
    if offset < 12 || offset >= data.len() {
        return None;
    }
    Some(offset)
}

/// Rebuild a standalone SFNT from extracted tables, normalizing `head` so its
/// checksum adjustment and table checksum match the new file.
fn build_standalone_sfnt(version: u32, mut tables: Vec<([u8; 4], Vec<u8>)>) -> Option<Vec<u8>> {
    for (tag, data) in &mut tables {
        if tag == b"head" {
            if data.len() < 54 {
                return None;
            }
            data[8..12].fill(0);
        }
    }
    tables.sort_by_key(|(tag, _)| *tag);
    build_sfnt(version, tables)
}

/// Extract one face of a TrueType Collection as a standalone SFNT program.
/// Table offsets inside a TTC are measured from the start of the collection,
/// so the face tables must be copied into a fresh file.
fn extract_ttc_face(data: &[u8], face_index: usize) -> Option<Vec<u8>> {
    let offset = ttc_face_offset(data, face_index)?;
    let (version, tables) = parse_sfnt_tables_at(data, offset)?;
    let owned = tables
        .iter()
        .map(|table| (table.tag, table.data.to_vec()))
        .collect();
    build_standalone_sfnt(version, owned)
}

/// Return standalone SFNT data for the selected face of a font file.
fn extract_font_face(data: &[u8], face_index: usize) -> Option<Vec<u8>> {
    if data.starts_with(b"ttcf") {
        extract_ttc_face(data, face_index)
    } else if face_index == 0 {
        Some(data.to_vec())
    } else {
        None
    }
}

/// Read the PostScript name (name ID 6) from an SFNT `name` table.
fn sfnt_postscript_name(data: &[u8]) -> Option<String> {
    let (_version, tables) = parse_sfnt_tables(data)?;
    let name = sfnt_table(&tables, b"name")?;
    if name.len() < 6 {
        return None;
    }
    let count = be_u16(name, 2)? as usize;
    let string_offset = be_u16(name, 4)? as usize;
    let mut best: Option<(u8, String)> = None;
    for index in 0..count {
        let record = 6 + index * 12;
        if record + 12 > name.len() {
            break;
        }
        let platform = be_u16(name, record)?;
        let encoding = be_u16(name, record + 2)?;
        let language = be_u16(name, record + 4)?;
        if be_u16(name, record + 6)? != 6 {
            continue;
        }
        let length = be_u16(name, record + 8)? as usize;
        let offset = be_u16(name, record + 10)? as usize;
        let Some(start) = string_offset.checked_add(offset) else {
            continue;
        };
        let Some(end) = start.checked_add(length) else {
            continue;
        };
        let Some(bytes) = name.get(start..end) else {
            continue;
        };
        let decoded = match platform {
            0 | 3 => {
                let (chunks, _) = bytes.as_chunks::<2>();
                let units: Vec<u16> = chunks
                    .iter()
                    .map(|chunk| u16::from_be_bytes(*chunk))
                    .collect();
                String::from_utf16_lossy(&units)
            }
            1 => bytes.iter().map(|&byte| byte as char).collect(),
            _ => continue,
        };
        let decoded = decoded.trim_matches('\0').to_string();
        if decoded.is_empty() {
            continue;
        }
        let score = match (platform, encoding, language) {
            (3, 1, 0x0409) => 0,
            (3, 1, _) => 1,
            (3, 10, _) => 2,
            (1, 0, _) => 3,
            (0, _, _) => 4,
            _ => 5,
        };
        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score < *best_score)
        {
            best = Some((score, decoded));
        }
    }
    best.map(|(_, name)| name)
}

/// Variation tables that are not meaningful in a static `/FontFile2` program.
/// Removing them keeps the default-instance outlines and metrics of a
/// TrueType variable font intact.
const VARIATION_TABLES: [&[u8; 4]; 8] = [
    b"fvar", b"gvar", b"avar", b"cvar", b"HVAR", b"VVAR", b"MVAR", b"STAT",
];

fn strip_variation_tables(data: &[u8]) -> Option<Vec<u8>> {
    let (version, tables) = parse_sfnt_tables(data)?;
    let mut kept = Vec::with_capacity(tables.len());
    for table in &tables {
        if VARIATION_TABLES.contains(&&table.tag) || &table.tag == b"DSIG" {
            continue;
        }
        kept.push((table.tag, table.data.to_vec()));
    }
    build_standalone_sfnt(version, kept)
}

struct Os2Info {
    permissions_allowed: bool,
    outline_embedding_allowed: bool,
    /// `fsType` bit 8 (`0x0100`): the font must not be subsetted.
    no_subsetting: bool,
    italic: bool,
    use_typo_metrics: bool,
    typo_ascender: i16,
    typo_descender: i16,
    typo_line_gap: i16,
    win_ascent: i16,
    win_descent: i16,
    cap_height: Option<i16>,
}

fn parse_os2_table(data: &[u8]) -> Option<Os2Info> {
    let version = be_u16(data, 0)?;
    let table_len = match version {
        0 => 78,
        1 => 86,
        2..=4 => 96,
        5 => 100,
        _ => return None,
    };
    if data.len() < table_len {
        return None;
    }
    let fs_type = be_u16(data, 8)?;
    let permissions_allowed = if version <= 2 {
        let n = fs_type & 0xF;
        n == 0 || n & 8 != 0 || n & 4 != 0
    } else {
        matches!(fs_type & 0xF, 0 | 4 | 8)
    };
    let outline_embedding_allowed = version <= 1 || fs_type & 0x0200 == 0;
    let no_subsetting = fs_type & 0x0100 != 0;
    let fs_selection = be_u16(data, 62)?;
    Some(Os2Info {
        permissions_allowed,
        outline_embedding_allowed,
        no_subsetting,
        italic: fs_selection & 0x0001 != 0,
        use_typo_metrics: version >= 4 && fs_selection & (1 << 7) != 0,
        typo_ascender: be_i16(data, 68)?,
        typo_descender: be_i16(data, 70)?,
        typo_line_gap: be_i16(data, 72)?,
        win_ascent: be_i16(data, 74)?,
        win_descent: -be_i16(data, 76)?,
        cap_height: (version >= 2).then(|| be_i16(data, 88)).flatten(),
    })
}

struct PostInfo {
    italic_angle: f32,
    monospaced: bool,
}

fn parse_post_table(data: &[u8]) -> Option<PostInfo> {
    if data.len() < 32 {
        return None;
    }
    let version = be_u32(data, 0)?;
    if !matches!(
        version,
        0x0001_0000 | 0x0002_0000 | 0x0002_5000 | 0x0003_0000 | 0x0004_0000
    ) {
        return None;
    }
    let italic_angle = be_u32(data, 4)? as i32 as f32 / 65536.0;
    let monospaced = be_u32(data, 12)? != 0;
    Some(PostInfo {
        italic_angle,
        monospaced,
    })
}

fn sfnt_table<'a>(tables: &[SfntTable<'a>], tag: &[u8; 4]) -> Option<&'a [u8]> {
    tables
        .iter()
        .find(|table| &table.tag == tag)
        .map(|table| table.data)
}

struct SfntFace<'a> {
    tables: Vec<SfntTable<'a>>,
    units_per_em: u16,
    bbox: [i16; 4],
    ascent: i16,
    descent: i16,
    line_gap: i16,
    cap_height: Option<i16>,
    italic_angle: f32,
    monospaced: bool,
    italic: bool,
    num_glyphs: u16,
    number_of_h_metrics: u16,
    hmtx: Option<&'a [u8]>,
    cmap: Option<&'a [u8]>,
    #[cfg_attr(not(test), allow(dead_code))]
    loca: Option<&'a [u8]>,
    #[cfg_attr(not(test), allow(dead_code))]
    glyf: Option<&'a [u8]>,
    #[cfg_attr(not(test), allow(dead_code))]
    loca_long: bool,
    embedding_allowed: bool,
    no_subsetting: bool,
}

impl<'a> SfntFace<'a> {
    fn parse(data: &'a [u8]) -> Option<Self> {
        if data.starts_with(b"ttcf") {
            return None;
        }
        let (_version, tables) = parse_sfnt_tables(data)?;
        let head = sfnt_table(&tables, b"head")?;
        if head.len() < 54 {
            return None;
        }
        let units_per_em = be_u16(head, 18)?;
        if !(16..=16384).contains(&units_per_em) {
            return None;
        }
        let loca_long = match be_u16(head, 50)? {
            0 => false,
            1 => true,
            _ => return None,
        };
        let bbox = [
            be_i16(head, 36)?,
            be_i16(head, 38)?,
            be_i16(head, 40)?,
            be_i16(head, 42)?,
        ];
        let hhea = sfnt_table(&tables, b"hhea")?;
        if hhea.len() < 36 {
            return None;
        }
        let hhea_ascender = be_i16(hhea, 4)?;
        let hhea_descender = be_i16(hhea, 6)?;
        let hhea_line_gap = be_i16(hhea, 8)?;
        let number_of_h_metrics = be_u16(hhea, 34)?;
        let maxp = sfnt_table(&tables, b"maxp")?;
        if maxp.len() < 6 {
            return None;
        }
        let maxp_version = be_u32(maxp, 0)?;
        if maxp_version != 0x0000_5000 && maxp_version != 0x0001_0000 {
            return None;
        }
        let num_glyphs = be_u16(maxp, 4)?;
        if num_glyphs == 0 {
            return None;
        }
        let os2_table = sfnt_table(&tables, b"OS/2");
        let os2 = os2_table.and_then(parse_os2_table);
        let os2_malformed = os2_table.is_some() && os2.is_none();
        let os2_fs_type = os2_table.and_then(|table| {
            if table.len() < 10 {
                return None;
            }
            be_u16(table, 8)
        });
        let post = sfnt_table(&tables, b"post").and_then(parse_post_table);
        let italic_angle = post.as_ref().map(|p| p.italic_angle).unwrap_or(0.0);
        let monospaced = post.as_ref().is_some_and(|p| p.monospaced);
        let (ascender, descender, line_gap) = match &os2 {
            Some(os2) if os2.use_typo_metrics => {
                (os2.typo_ascender, os2.typo_descender, os2.typo_line_gap)
            }
            Some(os2) => {
                let mut ascender = hhea_ascender;
                let mut line_gap = hhea_line_gap;
                if ascender == 0 {
                    ascender = os2.typo_ascender;
                    if ascender == 0 {
                        ascender = os2.win_ascent;
                    } else {
                        line_gap = os2.typo_line_gap;
                    }
                }
                let mut descender = hhea_descender;
                if descender == 0 {
                    descender = os2.typo_descender;
                    if descender == 0 {
                        descender = os2.win_descent;
                    }
                }
                (ascender, descender, line_gap)
            }
            None => (hhea_ascender, hhea_descender, hhea_line_gap),
        };
        let italic = os2.as_ref().is_some_and(|os2| os2.italic) || italic_angle != 0.0;
        // A present but unparseable OS/2 table must fail closed rather than
        // granting embedding permission or dropping the No subsetting bit.
        let embedding_allowed = if os2_malformed {
            false
        } else {
            os2.as_ref()
                .is_none_or(|os2| os2.permissions_allowed && os2.outline_embedding_allowed)
        };
        let no_subsetting = os2
            .as_ref()
            .map(|os2| os2.no_subsetting)
            .or_else(|| os2_malformed.then(|| os2_fs_type.is_some_and(|fs| fs & 0x0100 != 0)))
            .unwrap_or(false);
        let hmtx = sfnt_table(&tables, b"hmtx");
        let cmap = sfnt_table(&tables, b"cmap");
        let loca = sfnt_table(&tables, b"loca");
        let glyf = sfnt_table(&tables, b"glyf");
        Some(Self {
            tables,
            units_per_em,
            bbox,
            ascent: ascender,
            descent: descender,
            line_gap,
            cap_height: os2.as_ref().and_then(|os2| os2.cap_height),
            italic_angle,
            monospaced,
            italic,
            num_glyphs,
            number_of_h_metrics,
            hmtx,
            cmap,
            loca,
            glyf,
            loca_long,
            embedding_allowed,
            no_subsetting,
        })
    }

    fn has_table(&self, tag: &[u8; 4]) -> bool {
        self.tables.iter().any(|table| &table.tag == tag)
    }

    fn no_subsetting(&self) -> bool {
        self.no_subsetting
    }

    fn table_data(&self, tag: &[u8; 4]) -> Option<&'a [u8]> {
        self.tables
            .iter()
            .find(|table| &table.tag == tag)
            .map(|table| table.data)
    }

    fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    fn global_bounding_box(&self) -> [i16; 4] {
        self.bbox
    }

    fn ascender(&self) -> i16 {
        self.ascent
    }

    fn descender(&self) -> i16 {
        self.descent
    }

    fn line_gap(&self) -> i16 {
        self.line_gap
    }

    fn capital_height(&self) -> Option<i16> {
        self.cap_height
    }

    fn is_monospaced(&self) -> bool {
        self.monospaced
    }

    fn is_italic(&self) -> bool {
        self.italic
    }

    fn italic_angle(&self) -> f32 {
        self.italic_angle
    }

    fn number_of_glyphs(&self) -> u16 {
        self.num_glyphs
    }

    fn glyph_index(&self, ch: char) -> Option<u16> {
        cmap_glyph_index(self.cmap?, u32::from(ch))
    }

    fn glyph_hor_advance(&self, gid: u16) -> Option<u16> {
        if gid >= self.num_glyphs || self.number_of_h_metrics == 0 {
            return None;
        }
        let hmtx = self.hmtx?;
        let metrics = gid.min(self.number_of_h_metrics - 1);
        let advance = be_u16(hmtx, metrics as usize * 4)?;
        Some(advance)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn glyph_bounding_box(&self, gid: u16) -> Option<[i16; 4]> {
        if gid >= self.num_glyphs {
            return None;
        }
        let loca = self.loca?;
        let glyf = self.glyf?;
        let (start, end) = if self.loca_long {
            let offset = gid as usize * 4;
            (
                be_u32(loca, offset)? as usize,
                be_u32(loca, offset + 4)? as usize,
            )
        } else {
            let offset = gid as usize * 2;
            (
                be_u16(loca, offset)? as usize * 2,
                be_u16(loca, offset + 2)? as usize * 2,
            )
        };
        if end <= start || end > glyf.len() {
            return None;
        }
        let glyph = &glyf[start..end];
        if glyph.len() < 10 {
            return None;
        }
        Some([
            be_i16(glyph, 2)?,
            be_i16(glyph, 4)?,
            be_i16(glyph, 6)?,
            be_i16(glyph, 8)?,
        ])
    }
}

fn cmap_glyph_index(cmap: &[u8], code_point: u32) -> Option<u16> {
    if cmap.len() < 4 {
        return None;
    }
    let count = be_u16(cmap, 2)? as usize;
    for index in 0..count {
        let record = 4 + index * 8;
        let platform = be_u16(cmap, record)?;
        let encoding = be_u16(cmap, record + 2)?;
        let offset = be_u32(cmap, record + 4)? as usize;
        let subtable = cmap.get(offset..)?;
        let format = be_u16(subtable, 0)?;
        let unicode = platform == 0
            || (platform == 3 && encoding == 1)
            || (platform == 3 && encoding == 10 && matches!(format, 12 | 13));
        if !unicode {
            continue;
        }
        if let Some(gid) = cmap_subtable_glyph_index(format, subtable, code_point) {
            return Some(gid);
        }
    }
    None
}

fn cmap_subtable_glyph_index(format: u16, data: &[u8], code_point: u32) -> Option<u16> {
    match format {
        0 => {
            let len = be_u16(data, 2)? as usize;
            if len < 262 || data.len() < len {
                return None;
            }
            let code = u8::try_from(code_point).ok()?;
            let gid = u16::from(data[6 + usize::from(code)]);
            (gid != 0).then_some(gid)
        }
        4 => {
            let len = be_u16(data, 2)? as usize;
            if len < 14 || data.len() < len {
                return None;
            }
            let data = &data[..len];
            let code_point = u16::try_from(code_point).ok()?;
            let seg_count = be_u16(data, 6)? as usize / 2;
            if seg_count == 0 {
                return None;
            }
            let end_codes = 14;
            let start_codes = end_codes + seg_count * 2 + 2;
            let id_deltas = start_codes + seg_count * 2;
            let id_range_offsets = id_deltas + seg_count * 2;
            if id_range_offsets + seg_count * 2 > data.len() {
                return None;
            }
            let mut start = 0usize;
            let mut end = seg_count;
            while end > start {
                let index = (start + end) / 2;
                let end_value = be_u16(data, end_codes + index * 2)?;
                if end_value >= code_point {
                    let start_value = be_u16(data, start_codes + index * 2)?;
                    if start_value > code_point {
                        end = index;
                    } else {
                        let id_range_offset = be_u16(data, id_range_offsets + index * 2)? as usize;
                        let id_delta = be_u16(data, id_deltas + index * 2)? as i16;
                        if id_range_offset == 0 {
                            let gid = code_point.wrapping_add(id_delta as u16);
                            return (gid != 0).then_some(gid);
                        }
                        if id_range_offset == 0xFFFF {
                            return None;
                        }
                        let delta = (u32::from(code_point) - u32::from(start_value)) * 2;
                        let pos = id_range_offsets
                            + index * 2
                            + id_range_offset
                            + usize::try_from(delta).ok()?;
                        let glyph = be_u16(data, pos)?;
                        if glyph == 0 {
                            return None;
                        }
                        let gid = (glyph as i16).wrapping_add(id_delta);
                        return u16::try_from(gid).ok().filter(|&gid| gid != 0);
                    }
                } else {
                    start = index + 1;
                }
            }
            None
        }
        6 => {
            let len = be_u16(data, 2)? as usize;
            if len < 10 || data.len() < len {
                return None;
            }
            let data = &data[..len];
            let first = u32::from(be_u16(data, 6)?);
            let count = u32::from(be_u16(data, 8)?);
            if code_point < first || code_point >= first.checked_add(count)? {
                return None;
            }
            let gid = be_u16(data, 10 + (code_point - first) as usize * 2)?;
            (gid != 0).then_some(gid)
        }
        12 | 13 => {
            let len = be_u32(data, 4)? as usize;
            if len < 16 || data.len() < len {
                return None;
            }
            let data = &data[..len];
            let group_count = be_u32(data, 12)? as usize;
            if 16usize.checked_add(group_count.checked_mul(12)?)? > data.len() {
                return None;
            }
            let mut low = 0usize;
            let mut high = group_count;
            while low < high {
                let mid = (low + high) / 2;
                let base = 16 + mid * 12;
                let start_char = be_u32(data, base)?;
                let end_char = be_u32(data, base + 4)?;
                if code_point < start_char {
                    high = mid;
                } else if code_point > end_char {
                    low = mid + 1;
                } else {
                    let start_gid = be_u32(data, base + 8)?;
                    let gid = if format == 13 {
                        start_gid
                    } else {
                        start_gid.checked_add(code_point.checked_sub(start_char)?)?
                    };
                    return u16::try_from(gid).ok().filter(|&gid| gid != 0);
                }
            }
            None
        }
        _ => None,
    }
}

fn sfnt_checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    let full = data.len() / 4;
    for index in 0..full {
        let chunk = &data[index * 4..index * 4 + 4];
        sum = sum.wrapping_add(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    let remainder = &data[full * 4..];
    if !remainder.is_empty() {
        let mut buf = [0u8; 4];
        buf[..remainder.len()].copy_from_slice(remainder);
        sum = sum.wrapping_add(u32::from_be_bytes(buf));
    }
    sum
}

fn build_sfnt(version: u32, tables: Vec<([u8; 4], Vec<u8>)>) -> Option<Vec<u8>> {
    let count = tables.len();
    if count == 0 || count > u16::MAX as usize {
        return None;
    }
    let entry_selector = (usize::BITS - 1 - count.leading_zeros()) as u16;
    let search_range = (1u32.checked_shl(entry_selector as u32)?)
        .checked_mul(16)?
        .try_into()
        .ok()?;
    let range_shift = (count as u16).checked_mul(16)?.checked_sub(search_range)?;
    let mut out = Vec::new();
    out.extend_from_slice(&version.to_be_bytes());
    out.extend_from_slice(&(count as u16).to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());
    let directory_start = out.len();
    out.resize(directory_start + count * 16, 0);
    let mut head_offset = None;
    for (index, (tag, data)) in tables.iter().enumerate() {
        while out.len() % 4 != 0 {
            out.push(0);
        }
        let offset = out.len() as u32;
        if tag == b"head" {
            head_offset = Some(offset as usize);
        }
        out.extend_from_slice(data);
        let checksum = sfnt_checksum(data);
        let record = directory_start + index * 16;
        out[record..record + 4].copy_from_slice(tag);
        out[record + 4..record + 8].copy_from_slice(&checksum.to_be_bytes());
        out[record + 8..record + 12].copy_from_slice(&offset.to_be_bytes());
        out[record + 12..record + 16].copy_from_slice(&(data.len() as u32).to_be_bytes());
    }
    while out.len() % 4 != 0 {
        out.push(0);
    }
    let head_offset = head_offset?;
    let total = sfnt_checksum(&out);
    let adjustment = 0xB1B0_AFBAu32.wrapping_sub(total);
    out.get_mut(head_offset + 8..head_offset + 12)?
        .copy_from_slice(&adjustment.to_be_bytes());
    Some(out)
}

fn collect_used_glyphs(
    num_glyphs: usize,
    glyph_offsets: &[usize],
    glyf: &[u8],
    requested: &BTreeSet<u16>,
) -> Option<BTreeSet<u16>> {
    if glyph_offsets.len() != num_glyphs + 1 {
        return None;
    }
    for pair in glyph_offsets.windows(2) {
        if pair[1] < pair[0] || pair[1] > glyf.len() {
            return None;
        }
    }
    let mut used: BTreeSet<u16> = requested
        .iter()
        .copied()
        .filter(|&gid| (gid as usize) < num_glyphs)
        .collect();
    used.insert(0);
    let mut queue: Vec<u16> = used.iter().copied().collect();
    while let Some(gid) = queue.pop() {
        let start = glyph_offsets[gid as usize];
        let end = glyph_offsets[gid as usize + 1];
        if end <= start {
            continue;
        }
        let glyph = &glyf[start..end];
        if glyph.len() < 10 {
            return None;
        }
        let contours = i16::from_be_bytes([glyph[0], glyph[1]]);
        if contours >= 0 {
            continue;
        }
        let mut pos = 10usize;
        loop {
            let flags = be_u16(glyph, pos)?;
            let component = be_u16(glyph, pos + 2)?;
            pos += 4;
            if (component as usize) < num_glyphs && used.insert(component) {
                queue.push(component);
            }
            pos += if flags & 0x0001 != 0 { 4 } else { 2 };
            if flags & 0x0008 != 0 {
                pos += 2;
            } else if flags & 0x0040 != 0 {
                pos += 4;
            } else if flags & 0x0080 != 0 {
                pos += 8;
            }
            if pos > glyph.len() {
                return None;
            }
            if flags & 0x0020 == 0 {
                break;
            }
        }
    }
    Some(used)
}

/// Build a TrueType subset that keeps the original glyph IDs but replaces
/// unused glyph outlines with empty glyphs. This keeps `/CIDToGIDMap
/// /Identity`, `/W`, and glyph-ID content streams valid while shrinking
/// `/FontFile2`.
fn subset_truetype_font(data: &[u8], requested: &BTreeSet<u16>) -> Option<Vec<u8>> {
    let (version, tables) = parse_sfnt_tables(data)?;
    let find = |tag: &[u8; 4]| {
        tables
            .iter()
            .find(|table| &table.tag == tag)
            .map(|table| table.data)
    };
    for required in [b"head", b"hhea", b"maxp", b"hmtx", b"loca", b"glyf"] {
        find(required)?;
    }
    let head = find(b"head")?;
    let maxp = find(b"maxp")?;
    let loca = find(b"loca")?;
    let glyf = find(b"glyf")?;
    let num_glyphs = be_u16(maxp, 4)? as usize;
    if num_glyphs == 0 {
        return None;
    }
    let long_loca = match be_u16(head, 50)? {
        0 => false,
        1 => true,
        _ => return None,
    };
    let entry_size = if long_loca { 4 } else { 2 };
    if loca.len() < (num_glyphs + 1) * entry_size {
        return None;
    }
    let mut original_offsets = Vec::with_capacity(num_glyphs + 1);
    for index in 0..=num_glyphs {
        let offset = if long_loca {
            be_u32(loca, index * 4)? as usize
        } else {
            be_u16(loca, index * 2)? as usize * 2
        };
        original_offsets.push(offset);
    }
    let used = collect_used_glyphs(num_glyphs, &original_offsets, glyf, requested)?;
    let mut new_glyf = Vec::new();
    let mut new_offsets = Vec::with_capacity(num_glyphs + 1);
    for gid in 0..num_glyphs {
        new_offsets.push(new_glyf.len() as u32);
        if used.contains(&(gid as u16)) {
            let start = original_offsets[gid];
            let end = original_offsets[gid + 1];
            new_glyf.extend_from_slice(&glyf[start..end]);
            while new_glyf.len() % 4 != 0 {
                new_glyf.push(0);
            }
        }
    }
    new_offsets.push(new_glyf.len() as u32);
    let short_loca = new_glyf.len() <= 0x1FFFE;
    let mut new_loca = Vec::new();
    if short_loca {
        new_loca.reserve(new_offsets.len() * 2);
        for offset in &new_offsets {
            new_loca.extend_from_slice(&((offset / 2) as u16).to_be_bytes());
        }
    } else {
        new_loca.reserve(new_offsets.len() * 4);
        for offset in &new_offsets {
            new_loca.extend_from_slice(&offset.to_be_bytes());
        }
    }
    let mut new_head = head.to_vec();
    if new_head.len() < 54 {
        return None;
    }
    new_head[8..12].copy_from_slice(&0u32.to_be_bytes());
    let loca_format = if short_loca { 0u16 } else { 1u16 };
    new_head[50..52].copy_from_slice(&loca_format.to_be_bytes());
    let mut out_tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"glyf", new_glyf),
        (*b"loca", new_loca),
        (*b"head", new_head),
    ];
    let keep_tables: [&[u8; 4]; 11] = [
        b"OS/2", b"cmap", b"cvt ", b"fpgm", b"gasp", b"hhea", b"hmtx", b"maxp", b"name", b"post",
        b"prep",
    ];
    for tag in keep_tables {
        if let Some(table) = tables.iter().find(|table| &table.tag == tag) {
            let data = if tag == b"post" {
                minimal_post_table(table.data)
            } else {
                table.data.to_vec()
            };
            out_tables.push((*tag, data));
        }
    }
    out_tables.sort_by_key(|table| table.0);
    let subset = build_sfnt(version, out_tables)?;
    if subset.len() >= data.len() {
        return None;
    }
    let face = SfntFace::parse(&subset)?;
    if face.number_of_glyphs() as usize != num_glyphs {
        return None;
    }
    Some(subset)
}

/// Replace a `post` table with format 3 (no glyph names) while keeping the
/// italic angle, underline metrics, and fixed-pitch flag.
fn minimal_post_table(data: &[u8]) -> Vec<u8> {
    let mut post = vec![0u8; 32];
    let copy_len = data.len().min(32);
    post[..copy_len].copy_from_slice(&data[..copy_len]);
    post[..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
    post
}

fn subset_font_tag(name: &str, gids: &BTreeSet<u16>) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in name
        .bytes()
        .chain(gids.iter().flat_map(|gid| gid.to_be_bytes()))
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let mut tag = String::with_capacity(6);
    let mut value = hash;
    for _ in 0..6 {
        tag.push((b'A' + (value % 26) as u8) as char);
        value /= 26;
    }
    tag
}

/// Embedded fonts selected for one print job and their resource slots.
#[derive(Default)]
struct PrintFonts {
    embedded: Vec<EmbeddedFont>,
    body: Option<usize>,
    header: Option<usize>,
    footer: Option<usize>,
    /// Vertical metrics (ascent, descent, line gap as em fractions) parsed
    /// from the configured body font when it could not be embedded. The
    /// fallback body still renders with the Type0 font, but keeps the
    /// configured font's line spacing when it is readable.
    body_fallback_metrics: Option<(f32, f32, f32)>,
}

impl PrintFonts {
    fn prepare(
        settings: &PrintSettings,
        context: &PrintContext<'_>,
        header_present: bool,
        footer_present: bool,
    ) -> Self {
        let mut fonts = Self::default();
        let db = system_font_database();
        let mut by_id: HashMap<fontdb::ID, usize> = HashMap::new();
        let mut resolve =
            |name: Option<&str>, style: i32, slot: &mut Option<usize>, is_body: bool| {
                let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) else {
                    return;
                };
                for id in resolve_font_candidates(db, name, style) {
                    if let Some(&index) = by_id.get(&id) {
                        *slot = Some(index);
                        return;
                    }
                    let Some(info) = db.face(id) else {
                        continue;
                    };
                    let needs_bold = style & 1 != 0;
                    let needs_italic = style & 2 != 0;
                    if (needs_bold && info.weight.0 < 600)
                        || (needs_italic && info.style == fontdb::Style::Normal)
                    {
                        continue;
                    }
                    let postscript = info.post_script_name.clone();
                    let Some((data, face_index)) =
                        db.with_face_data(id, |data, face_index| (data.to_vec(), face_index))
                    else {
                        continue;
                    };
                    let Some(face_data) = extract_font_face(&data, face_index as usize) else {
                        continue;
                    };
                    let fallback_metrics =
                        if is_body && slot.is_none() && fonts.body_fallback_metrics.is_none() {
                            SfntFace::parse(&face_data)
                                .and_then(|face| fallback_vertical_metrics(&face))
                        } else {
                            None
                        };
                    let Some(font) = EmbeddedFont::from_bytes(face_data, &postscript) else {
                        if let Some(metrics) = fallback_metrics {
                            fonts.body_fallback_metrics = Some(metrics);
                        }
                        continue;
                    };
                    let index = fonts.embedded.len();
                    fonts.embedded.push(font);
                    by_id.insert(id, index);
                    if is_body {
                        fonts.body_fallback_metrics = None;
                    }
                    *slot = Some(index);
                    return;
                }
            };
        resolve(context.font_family, 0, &mut fonts.body, true);
        if header_present {
            resolve(
                Some(&settings.header_font_name),
                settings.header_font_style,
                &mut fonts.header,
                false,
            );
        }
        if footer_present {
            resolve(
                Some(&settings.footer_font_name),
                settings.footer_font_style,
                &mut fonts.footer,
                false,
            );
        }
        fonts
    }

    fn resource_name(&self, index: usize) -> String {
        format!("F{}", 4 + index)
    }

    /// Resolve `ch` to its PDF glyph code and advance width in 1/1000 em
    /// without recording PDF font usage, so layout measurement does not leak
    /// glyphs from unselected pages into `/FontFile2` subsets.
    fn glyph_metrics(&mut self, index: usize, ch: char) -> Option<(u16, u16)> {
        let font = &mut self.embedded[index];
        if let Some(cached) = font.glyphs.get(&ch) {
            return *cached;
        }
        let units_per_em = font.units_per_em;
        let parsed = match SfntFace::parse(&font.data) {
            Some(face) => face.glyph_index(ch).and_then(|glyph_id| {
                if glyph_id == 0 {
                    return None;
                }
                let code = match &font.cff {
                    Some(cff) if cff.cid_keyed => *cff.cid_by_gid.get(usize::from(glyph_id))?,
                    _ => glyph_id,
                };
                let advance = face.glyph_hor_advance(glyph_id).unwrap_or(0);
                let width = ((advance as f32 * 1000.0) / units_per_em)
                    .round()
                    .clamp(0.0, 65535.0) as u16;
                Some((code, width))
            }),
            None => None,
        };
        font.glyphs.insert(ch, parsed);
        parsed
    }

    /// Map `ch` to its PDF glyph code (glyph ID or CFF CID), recording its
    /// width and Unicode mapping for `/W` and `/ToUnicode`. Returns `None`
    /// when the font has no glyph.
    fn glyph(&mut self, index: usize, ch: char) -> Option<u16> {
        let (glyph_code, width) = self.glyph_metrics(index, ch)?;
        let font = &mut self.embedded[index];
        font.usage.widths.entry(glyph_code).or_insert(width);
        font.usage.unicode.entry(glyph_code).or_insert(ch);
        Some(glyph_code)
    }

    /// Measure one character with the embedded font when it covers `ch`, then
    /// the standard Type1 font, then the CJK Type0 fallback metrics.
    fn measure_char(
        &mut self,
        embedded: Option<usize>,
        standard: Option<StandardFont>,
        ch: char,
        size: f32,
    ) -> f32 {
        let size = if size.is_finite() { size.max(0.0) } else { 0.0 };
        if let Some(slot) = embedded
            && let Some((_, width)) = self.glyph_metrics(slot, ch)
        {
            return width as f32 / 1000.0 * size;
        }
        if let Some(font) = standard
            && is_standard_encodable(ch)
        {
            return font.width_1000(ch) as f32 / 1000.0 * size;
        }
        cjk_fallback_width_1000(ch) as f32 / 1000.0 * size
    }

    fn measure_text(
        &mut self,
        text: &str,
        size: f32,
        standard: Option<StandardFont>,
        embedded: Option<usize>,
    ) -> f32 {
        let mut width = 0.0;
        for ch in text.chars() {
            width += self.measure_char(embedded, standard, ch, size);
        }
        width
    }

    /// Vertical font metrics (ascent, descent, line gap) as fractions of the
    /// em square for the body font. Prefers the embedded body font, then
    /// readable metrics from the configured (but non-embeddable) font, then
    /// the standard CJK Type0 fallback metrics.
    fn body_vertical_metrics(&self) -> (f32, f32, f32) {
        if let Some(slot) = self.body {
            let font = &self.embedded[slot];
            let ascent = font.ascent.max(0) as f32;
            let descent = (-font.descent).max(0) as f32;
            if ascent + descent > 0.0 {
                let line_gap = font.line_gap.clamp(0, MAX_LINE_GAP_PER_MILLE) as f32;
                return (ascent / 1000.0, descent / 1000.0, line_gap / 1000.0);
            }
        }
        if let Some((ascent, descent, line_gap)) = self.body_fallback_metrics
            && ascent.is_finite()
            && descent.is_finite()
            && line_gap.is_finite()
            && ascent >= 0.0
            && descent >= 0.0
            && line_gap >= 0.0
            && ascent + descent > 0.0
        {
            let max_gap = MAX_LINE_GAP_PER_MILLE as f32 / 1000.0;
            return (ascent, descent, line_gap.min(max_gap));
        }
        (
            TYPE0_FALLBACK_ASCENT,
            TYPE0_FALLBACK_DESCENT,
            TYPE0_FALLBACK_LINE_GAP,
        )
    }

    fn measure_body_char(&mut self, ch: char, size: f32) -> f32 {
        let slot = self.body;
        self.measure_char(slot, None, ch, size)
    }

    fn measure_body_text(&mut self, text: &str, size: f32) -> f32 {
        let slot = self.body;
        self.measure_text(text, size, None, slot)
    }
}

fn style_weight(style: i32) -> (fontdb::Weight, fontdb::Style) {
    let weight = if style & 1 != 0 {
        fontdb::Weight::BOLD
    } else {
        fontdb::Weight::NORMAL
    };
    let font_style = if style & 2 != 0 {
        fontdb::Style::Italic
    } else {
        fontdb::Style::Normal
    };
    (weight, font_style)
}

fn font_query<'a>(
    families: &'a [fontdb::Family<'a>],
    weight: fontdb::Weight,
    style: fontdb::Style,
) -> fontdb::Query<'a> {
    fontdb::Query {
        families,
        weight,
        stretch: fontdb::Stretch::Normal,
        style,
    }
}

fn generic_family_fallbacks(generic: fontdb::Family<'_>) -> &'static [&'static str] {
    match generic {
        fontdb::Family::Monospace => &[
            "DejaVu Sans Mono",
            "Ubuntu Mono",
            "Liberation Mono",
            "Noto Sans Mono",
            "Consolas",
            "Courier New",
        ],
        fontdb::Family::Serif => &[
            "DejaVu Serif",
            "Ubuntu Serif",
            "Liberation Serif",
            "Noto Serif",
            "Times New Roman",
        ],
        fontdb::Family::SansSerif => &[
            "DejaVu Sans",
            "Ubuntu",
            "Noto Sans",
            "Liberation Sans",
            "Segoe UI",
            "Arial",
        ],
        fontdb::Family::Cursive => &["Comic Sans MS", "Apple Chancery", "URW Chancery L", "Z003"],
        fontdb::Family::Fantasy => &["Impact", "Papyrus", "Herculanum"],
        fontdb::Family::Name(_) => &[],
    }
}

fn sort_face_candidates(
    faces: &mut [&fontdb::FaceInfo],
    weight: fontdb::Weight,
    style: fontdb::Style,
) {
    let style_rank = |candidate: fontdb::Style| -> u8 {
        match style {
            fontdb::Style::Italic => match candidate {
                fontdb::Style::Italic => 0,
                fontdb::Style::Oblique => 1,
                fontdb::Style::Normal => 2,
            },
            fontdb::Style::Oblique => match candidate {
                fontdb::Style::Oblique => 0,
                fontdb::Style::Italic => 1,
                fontdb::Style::Normal => 2,
            },
            fontdb::Style::Normal => match candidate {
                fontdb::Style::Normal => 0,
                fontdb::Style::Oblique => 1,
                fontdb::Style::Italic => 2,
            },
        }
    };
    faces.sort_by_key(|info| {
        (
            style_rank(info.style),
            u8::from(info.stretch != fontdb::Stretch::Normal),
            info.weight.0.abs_diff(weight.0),
        )
    });
}

/// Resolve a CSS-like font family name with weight/italic style into ordered
/// candidate faces. Generic names are tried through `fontdb` aliases and
/// cross-platform fallback families; configured family names match exactly
/// first, then case-insensitively. Callers can skip candidates whose font
/// format cannot be embedded and try the next one.
fn resolve_font_candidates(db: &fontdb::Database, name: &str, style: i32) -> Vec<fontdb::ID> {
    let name = name.trim();
    if name.is_empty() {
        return Vec::new();
    }
    let (weight, font_style) = style_weight(style);
    let lower = name.to_ascii_lowercase();
    let generic = match lower.as_str() {
        "monospace" | "mono" | "fixed" | "fixed-width" => Some(fontdb::Family::Monospace),
        "serif" => Some(fontdb::Family::Serif),
        "sans-serif" | "sans serif" | "sans" => Some(fontdb::Family::SansSerif),
        "cursive" => Some(fontdb::Family::Cursive),
        "fantasy" => Some(fontdb::Family::Fantasy),
        _ => None,
    };
    let mut ids = Vec::new();
    let push_unique = |ids: &mut Vec<fontdb::ID>, id: fontdb::ID| {
        if !ids.contains(&id) {
            ids.push(id);
        }
    };
    if let Some(generic_family) = generic {
        let generic_families = [generic_family];
        let query = font_query(&generic_families, weight, font_style);
        if let Some(id) = db.query(&query) {
            push_unique(&mut ids, id);
        }
        for family in generic_family_fallbacks(generic_family) {
            let families = [fontdb::Family::Name(family)];
            let query = font_query(&families, weight, font_style);
            if let Some(id) = db.query(&query) {
                push_unique(&mut ids, id);
            }
        }
        if generic_family == fontdb::Family::Monospace {
            // `fontdb`'s fontconfig aliases can be missing on minimal systems;
            // the face metadata still identifies monospaced fonts reliably.
            let mut faces: Vec<&fontdb::FaceInfo> =
                db.faces().filter(|info| info.monospaced).collect();
            sort_face_candidates(&mut faces, weight, font_style);
            for info in faces {
                push_unique(&mut ids, info.id);
            }
        }
        return ids;
    }
    let families = [fontdb::Family::Name(name)];
    let query = font_query(&families, weight, font_style);
    if let Some(id) = db.query(&query) {
        push_unique(&mut ids, id);
    }
    let mut exact: Vec<&fontdb::FaceInfo> = db
        .faces()
        .filter(|info| {
            info.families
                .iter()
                .any(|(family, _)| family.eq_ignore_ascii_case(name))
        })
        .collect();
    sort_face_candidates(&mut exact, weight, font_style);
    for info in exact {
        push_unique(&mut ids, info.id);
    }
    ids
}

/// Advances text rendering with syntax/gutter colours and per-run font
/// fallback between an embedded TrueType font and the CJK Type0 font.
struct TextRender<'a> {
    buf: &'a mut Vec<u8>,
    fonts: &'a mut PrintFonts,
    size: i32,
    fg: u32,
    font: String,
}

impl TextRender<'_> {
    fn flush_run(&mut self, color: u32, resource: &str, hex: &mut String) {
        if hex.is_empty() {
            return;
        }
        if self.fg != color {
            self.buf
                .extend_from_slice(format!("{}\n", rgb_fill(color)).as_bytes());
            self.fg = color;
        }
        if self.font != resource {
            self.buf
                .extend_from_slice(format!("/{} {} Tf\n", resource, self.size.max(1)).as_bytes());
            self.font.clear();
            self.font.push_str(resource);
        }
        self.buf.push(b'<');
        self.buf.extend_from_slice(hex.as_bytes());
        self.buf.extend_from_slice(b"> Tj\n");
        hex.clear();
    }

    fn set_text_matrix(&mut self, x: f32, y: f32) {
        self.buf
            .extend_from_slice(format!("1 0 0 1 {:.2} {:.2} Tm\n", x, y).as_bytes());
    }

    fn emit(
        &mut self,
        text: &str,
        colors: &[Option<u32>],
        default_color: u32,
        syntax_enabled: bool,
        embedded_slot: Option<usize>,
    ) {
        if text.is_empty() {
            return;
        }
        let embedded_resource = embedded_slot.map(|index| self.fonts.resource_name(index));
        let mut run_color = default_color;
        let mut run_resource = String::new();
        let mut run_hex = String::new();
        for (index, ch) in text.chars().enumerate() {
            let color = if syntax_enabled {
                colors
                    .get(index)
                    .copied()
                    .flatten()
                    .unwrap_or(default_color)
            } else {
                default_color
            };
            let glyph_id = embedded_slot.and_then(|slot| self.fonts.glyph(slot, ch));
            let resource: &str = if glyph_id.is_some() {
                embedded_resource.as_deref().unwrap_or("F1")
            } else {
                "F1"
            };
            if run_hex.is_empty() {
                run_color = color;
                run_resource.clear();
                run_resource.push_str(resource);
            } else if color != run_color || run_resource != resource {
                let old_color = run_color;
                let old_resource = std::mem::take(&mut run_resource);
                self.flush_run(old_color, &old_resource, &mut run_hex);
                run_color = color;
                run_resource.clear();
                run_resource.push_str(resource);
            }
            match glyph_id {
                Some(glyph_id) => {
                    let _ = write!(&mut run_hex, "{:04X}", glyph_id);
                }
                None => {
                    for unit in encode_utf16_be(ch) {
                        let _ = write!(&mut run_hex, "{:04X}", unit);
                    }
                }
            }
        }
        self.flush_run(run_color, &run_resource, &mut run_hex);
    }

    fn emit_positioned(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        embedded: Option<usize>,
        standard: Option<StandardFont>,
        standard_resource: &str,
    ) {
        if text.is_empty() {
            return;
        }
        if embedded.is_none()
            && standard.is_some()
            && let Some(bytes) = encode_standard_text(text)
        {
            self.buf.extend_from_slice(
                format!(
                    "BT\n0 0 0 rg\n/{} {} Tf\n{:.2} {:.2} Td\n<",
                    standard_resource,
                    self.size.max(1),
                    x,
                    y
                )
                .as_bytes(),
            );
            for byte in bytes {
                self.buf
                    .extend_from_slice(format!("{:02X}", byte).as_bytes());
            }
            self.buf.extend_from_slice(b"> Tj\nET\n");
            return;
        }
        let Some(slot) = embedded else {
            self.buf.extend_from_slice(
                format!(
                    "BT\n0 0 0 rg\n/F1 {} Tf\n{:.2} {:.2} Td\n",
                    self.size.max(1),
                    x,
                    y
                )
                .as_bytes(),
            );
            push_hex_tj(self.buf, text);
            self.buf.extend_from_slice(b"ET\n");
            return;
        };
        let embedded_resource = self.fonts.resource_name(slot);
        self.buf
            .extend_from_slice(format!("BT\n0 0 0 rg\n{:.2} {:.2} Td\n", x, y).as_bytes());
        let mut current_resource = String::new();
        let mut hex = String::new();
        for ch in text.chars() {
            let glyph_id = self.fonts.glyph(slot, ch);
            let use_standard =
                glyph_id.is_none() && standard.is_some() && is_standard_encodable(ch);
            let resource = if glyph_id.is_some() {
                embedded_resource.as_str()
            } else if use_standard {
                standard_resource
            } else {
                "F1"
            };
            if current_resource != resource {
                if !hex.is_empty() {
                    self.buf.push(b'<');
                    self.buf.extend_from_slice(hex.as_bytes());
                    self.buf.extend_from_slice(b"> Tj\n");
                    hex.clear();
                }
                self.buf.extend_from_slice(
                    format!("/{} {} Tf\n", resource, self.size.max(1)).as_bytes(),
                );
                current_resource.clear();
                current_resource.push_str(resource);
            }
            match glyph_id {
                Some(glyph_id) => {
                    let _ = write!(&mut hex, "{:04X}", glyph_id);
                }
                None if use_standard => {
                    let _ = write!(&mut hex, "{:02X}", ch as u32);
                }
                None => {
                    for unit in encode_utf16_be(ch) {
                        let _ = write!(&mut hex, "{:04X}", unit);
                    }
                }
            }
        }
        if !hex.is_empty() {
            self.buf.push(b'<');
            self.buf.extend_from_slice(hex.as_bytes());
            self.buf.extend_from_slice(b"> Tj\n");
        }
        self.buf.extend_from_slice(b"ET\n");
    }
}

fn measure_text_width(
    text: &str,
    size: i32,
    standard: Option<StandardFont>,
    embedded: Option<usize>,
    fonts: &mut PrintFonts,
) -> f32 {
    fonts.measure_text(text, size as f32, standard, embedded)
}

/// PDF document builder with dynamically assigned object numbers.
struct PdfDocument {
    objects: Vec<Vec<u8>>,
    version: &'static str,
}

impl PdfDocument {
    fn new() -> Self {
        Self {
            objects: Vec::new(),
            version: "1.4",
        }
    }

    fn require_pdf_version(&mut self, version: &'static str) {
        let rank = |value: &str| {
            value
                .strip_prefix("1.")
                .and_then(|minor| minor.parse::<u32>().ok())
                .unwrap_or(0)
        };
        if rank(version) > rank(self.version) {
            self.version = version;
        }
    }

    fn alloc(&mut self) -> usize {
        self.objects.push(Vec::new());
        self.objects.len()
    }

    fn set(&mut self, num: usize, body: Vec<u8>) {
        self.objects[num - 1] = body;
    }

    fn finish(self, title: &str) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        out.extend_from_slice(format!("%PDF-{}\n", self.version).as_bytes());
        out.extend_from_slice(b"%\xE2\xE3\xCF\xD3\n");
        let mut offsets = Vec::with_capacity(self.objects.len());
        for (index, body) in self.objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = out.len();
        let total = self.objects.len();
        out.extend_from_slice(format!("xref\n0 {}\n", total + 1).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for offset in offsets {
            out.extend_from_slice(format!("{:010} 00000 n \n", offset).as_bytes());
        }
        let title = escape(title);
        let trailer = format!(
            "trailer\n<< /Size {} /Root 1 0 R /Info << /Title ({title}) /Producer (notepadpp-rs) >> >>\nstartxref\n{xref_offset}\n%%EOF\n",
            total + 1
        );
        out.extend_from_slice(trailer.as_bytes());
        out
    }
}

fn stream_body(extra_dict: &str, data: &[u8]) -> Vec<u8> {
    let dict = if extra_dict.is_empty() {
        format!("<< /Length {} >>", data.len())
    } else {
        format!("<< {} /Length {} >>", extra_dict, data.len())
    };
    let mut out = format!("{dict}\nstream\n").into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

fn format_cid_widths(widths: &BTreeMap<u16, u16>) -> String {
    let entries: Vec<(u16, u16)> = widths.iter().map(|(&gid, &width)| (gid, width)).collect();
    let mut out = String::new();
    let mut index = 0;
    while index < entries.len() {
        let start = entries[index].0;
        let mut values = Vec::new();
        let mut next = start;
        while index < entries.len() && entries[index].0 == next {
            values.push(entries[index].1.to_string());
            index += 1;
            match next.checked_add(1) {
                Some(value) => next = value,
                None => break,
            }
        }
        let _ = write!(out, "{} [{}] ", start, values.join(" "));
    }
    out.trim_end().to_string()
}

fn build_to_unicode_cmap(unicode: &BTreeMap<u16, char>) -> String {
    let mut out = String::new();
    out.push_str("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n");
    out.push_str("/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n");
    out.push_str("/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n");
    out.push_str("1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
    let entries: Vec<(u16, char)> = unicode.iter().map(|(&gid, &ch)| (gid, ch)).collect();
    for chunk in entries.chunks(100) {
        let _ = writeln!(out, "{} beginbfchar", chunk.len());
        for &(gid, ch) in chunk {
            let mut units = [0u16; 2];
            let encoded = ch.encode_utf16(&mut units);
            let _ = write!(out, "<{:04X}> <", gid);
            for unit in encoded {
                let _ = write!(out, "{:04X}", unit);
            }
            out.push_str(">\n");
        }
        out.push_str("endbfchar\n");
    }
    out.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    out
}

fn emit_embedded_font(doc: &mut PdfDocument, font: &EmbeddedFont) -> usize {
    let type0 = doc.alloc();
    let cidfont = doc.alloc();
    let descriptor = doc.alloc();
    let file = doc.alloc();
    let to_unicode = doc.alloc();
    let used_gids: BTreeSet<u16> = font.usage.widths.keys().copied().collect();
    let cff_subset = if font.cff.is_some() && !font.no_subsetting {
        (|| -> Option<Vec<u8>> {
            let face = SfntFace::parse(&font.data)?;
            let num_glyphs = usize::from(face.number_of_glyphs());
            let cff = font.cff.as_ref()?;
            let mut gids = BTreeSet::new();
            gids.insert(0u16);
            if cff.cid_keyed {
                for &code in &used_gids {
                    let gid = cff.cid_by_gid.iter().position(|&cid| cid == code)?;
                    gids.insert(u16::try_from(gid).ok()?);
                }
                let program = cff.cid_program.as_deref()?;
                subset_cff_program(program, u16::try_from(num_glyphs).ok()?, &gids)
            } else {
                gids.extend(used_gids.iter().copied());
                let cff_table = face.table_data(b"cff ")?;
                let subset_cff =
                    subset_cff_program(cff_table, u16::try_from(num_glyphs).ok()?, &gids)?;
                let new_data = replace_sfnt_table(&font.data, b"cff ", &subset_cff)?;
                if new_data.len() < font.data.len() && SfntFace::parse(&new_data).is_some() {
                    Some(new_data)
                } else {
                    None
                }
            }
        })()
    } else {
        None
    };
    let subset = if font.cff.is_none() && !font.no_subsetting {
        subset_truetype_font(&font.data, &used_gids)
    } else {
        None
    };
    let name = if cff_subset.is_some() || subset.is_some() {
        format!(
            "{}+{}",
            subset_font_tag(&font.base_name, &used_gids),
            font.base_name
        )
    } else {
        font.base_name.clone()
    };
    let program: &[u8] = match &font.cff {
        Some(cff) if cff.cid_keyed => cff_subset
            .as_deref()
            .or(cff.cid_program.as_deref())
            .unwrap_or(&font.data),
        Some(_) => cff_subset.as_deref().unwrap_or(&font.data),
        None => subset.as_deref().unwrap_or(&font.data),
    };
    let widths = format_cid_widths(&font.usage.widths);
    let (cid_subtype, cid_system_info, cid_to_gid) = match &font.cff {
        Some(cff) if cff.cid_keyed => {
            let system = cff
                .cid_system_info
                .as_ref()
                .map(|info| {
                    format!(
                        "/Registry ({}) /Ordering ({}) /Supplement {}",
                        escape(&info.registry),
                        escape(&info.ordering),
                        info.supplement
                    )
                })
                .unwrap_or_else(|| {
                    "/Registry (Adobe) /Ordering (Identity) /Supplement 0".to_string()
                });
            ("CIDFontType0", system, false)
        }
        Some(_) => {
            // Whole OpenType CFF embedding (FontFile3/OpenType) requires PDF 1.6.
            doc.require_pdf_version("1.6");
            (
                "CIDFontType0",
                "/Registry (Adobe) /Ordering (Identity) /Supplement 0".to_string(),
                false,
            )
        }
        None => (
            "CIDFontType2",
            "/Registry (Adobe) /Ordering (Identity) /Supplement 0".to_string(),
            true,
        ),
    };
    let cid_to_gid_entry = if cid_to_gid {
        " /CIDToGIDMap /Identity"
    } else {
        ""
    };
    doc.set(
        cidfont,
        format!(
            "<< /Type /Font /Subtype /{cid_subtype} /BaseFont /{name} \
             /CIDSystemInfo << {cid_system_info} >> \
             /FontDescriptor {descriptor} 0 R{cid_to_gid_entry} /DW 1000 \
             /W [{widths}] >>"
        )
        .into_bytes(),
    );
    let (font_file_key, font_file_dict) = match &font.cff {
        Some(cff) if cff.cid_keyed => (
            "FontFile3",
            format!("/Subtype /CIDFontType0C /Length1 {}", program.len()),
        ),
        Some(_) => ("FontFile3", "/Subtype /OpenType".to_string()),
        None => ("FontFile2", format!("/Length1 {}", program.len())),
    };
    doc.set(
        descriptor,
        format!(
            "<< /Type /FontDescriptor /FontName /{name} /Flags {} \
             /FontBBox [{} {} {} {}] /ItalicAngle {:.2} /Ascent {} /Descent {} \
             /CapHeight {} /StemV 80 /{font_file_key} {file} 0 R >>",
            font.flags,
            font.bbox[0],
            font.bbox[1],
            font.bbox[2],
            font.bbox[3],
            font.italic_angle,
            font.ascent,
            font.descent,
            font.cap_height
        )
        .into_bytes(),
    );
    doc.set(file, stream_body(&font_file_dict, program));
    doc.set(
        to_unicode,
        stream_body("", build_to_unicode_cmap(&font.usage.unicode).as_bytes()),
    );
    doc.set(
        type0,
        format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H \
             /DescendantFonts [{cidfont} 0 R] /ToUnicode {to_unicode} 0 R >>"
        )
        .into_bytes(),
    );
    type0
}

struct PageGeometry {
    pw: i32,
    ph: i32,
    content_top: f32,
    content_bottom: f32,
    leading: f32,
    body_ascent: f32,
    body_descent: f32,
    content_width: f32,
    lines_per_page: usize,
    gutter_width: usize,
    /// Horizontal distance from the left margin to the body text start.
    gutter_advance: f32,
    /// Advance width of one space in the gutter at body font size.
    gutter_space_advance: f32,
    header_present: bool,
    footer_present: bool,
    header_fs: i32,
    footer_fs: i32,
    header_y: f32,
    footer_y: f32,
}

impl PageGeometry {
    fn new_with_fonts(
        settings: &PrintSettings,
        source_line_count: usize,
        mut fonts: Option<&mut PrintFonts>,
    ) -> Self {
        let (pw, ph) = settings.paper.dimensions();
        let fs = settings.font_size.max(1);
        let header_present = settings.has_header();
        let footer_present = settings.has_footer();
        let header_fs = if settings.header_font_size > 0 {
            settings.header_font_size
        } else {
            9
        };
        let footer_fs = if settings.footer_font_size > 0 {
            settings.footer_font_size
        } else {
            9
        };
        let body_fs = fs as f32;
        let (ascent_em, descent_em, line_gap_em) = match fonts.as_deref_mut() {
            Some(fonts) => fonts.body_vertical_metrics(),
            None => (
                TYPE0_FALLBACK_ASCENT,
                TYPE0_FALLBACK_DESCENT,
                TYPE0_FALLBACK_LINE_GAP,
            ),
        };
        let sanitize = |value: f32| {
            if value.is_finite() {
                value.max(0.0)
            } else {
                0.0
            }
        };
        let body_ascent = body_fs * sanitize(ascent_em);
        let body_descent = body_fs * sanitize(descent_em);
        let line_gap = body_fs * sanitize(line_gap_em);
        let leading = (((body_ascent + body_descent + line_gap) * 10.0).round() / 10.0).max(1.0);
        let header_top_margin = (ph - settings.margin_top) as f32;
        let footer_bottom_margin = settings.margin_bottom as f32;
        let header_baseline = (ph as f32) - 4.0 - header_fs as f32 * 0.8;
        let header_bottom = header_baseline - header_fs as f32 * 0.2;
        let content_top = if header_present {
            header_top_margin.min(header_bottom - body_ascent - 4.0)
        } else {
            header_top_margin
        };
        let footer_baseline = 4.0 + footer_fs as f32 * 0.2;
        let footer_top = footer_baseline + footer_fs as f32 * 0.8;
        let content_bottom = if footer_present {
            footer_bottom_margin.max(footer_top + body_descent + 4.0)
        } else {
            footer_bottom_margin
        };
        let available = (content_top - content_bottom).max(leading);
        let lines_per_page = ((available / leading).floor() as usize).max(1);
        let content_width = ((pw - settings.margin_left - settings.margin_right).max(1)) as f32;
        let gutter_width = if settings.line_numbers {
            source_line_count.max(1).to_string().len() + 1
        } else {
            0
        };
        let (gutter_advance, gutter_space_advance) = if gutter_width == 0 {
            (0.0, 0.0)
        } else if let Some(fonts) = fonts {
            let digits = gutter_width - 1;
            let space = fonts.measure_body_char(' ', body_fs);
            let max_digit = ('0'..='9')
                .map(|digit| fonts.measure_body_char(digit, body_fs))
                .fold(0.0_f32, f32::max);
            (digits as f32 * max_digit + space, space)
        } else {
            let digits = gutter_width - 1;
            let unit = body_fs / 1000.0;
            let space = cjk_fallback_width_1000(' ') as f32 * unit;
            let max_digit = ('0'..='9')
                .map(|digit| cjk_fallback_width_1000(digit) as f32 * unit)
                .fold(0.0_f32, f32::max);
            (digits as f32 * max_digit + space, space)
        };
        let header_y = header_baseline;
        let footer_y = footer_baseline;
        Self {
            pw,
            ph,
            content_top,
            content_bottom,
            leading,
            body_ascent,
            body_descent,
            content_width,
            lines_per_page,
            gutter_width,
            gutter_advance,
            gutter_space_advance,
            header_present,
            footer_present,
            header_fs,
            footer_fs,
            header_y,
            footer_y,
        }
    }
}

/// Render `text` to a multi-page PDF using Courier, with optional settings.
/// When `settings` is `None`, defaults (A4, 50pt margins, 10pt font) are used.
pub fn text_to_pdf(text: &str, title: &str, settings: Option<&PrintSettings>) -> Vec<u8> {
    text_to_pdf_with_context(text, title, &PrintContext::default(), settings)
}

/// Like [`text_to_pdf`] with a context for path/date header tokens.
pub fn text_to_pdf_with_context(
    text: &str,
    title: &str,
    context: &PrintContext<'_>,
    settings: Option<&PrintSettings>,
) -> Vec<u8> {
    text_to_pdf_with_context_range(text, title, context, settings, None)
}

/// Like [`text_to_pdf_with_context`] with an optional 1-based page range.
pub fn text_to_pdf_with_context_range(
    text: &str,
    title: &str,
    context: &PrintContext<'_>,
    settings: Option<&PrintSettings>,
    range: Option<PrintPageRange>,
) -> Vec<u8> {
    let s = settings.cloned().unwrap_or_default().sanitized();
    let source_lines = text.split('\n').count().max(1);
    let mut fonts = PrintFonts::prepare(&s, context, s.has_header(), s.has_footer());
    let g = PageGeometry::new_with_fonts(&s, source_lines, Some(&mut fonts));
    let all_pages = layout_pages(text, &s, &g, &mut fonts, context.syntax_lines);
    let total_pages = all_pages.len().max(1);
    let selected = range
        .map(|range| range.select(total_pages))
        .unwrap_or(0..total_pages);
    let selected: Vec<usize> = selected.collect();
    let selected = if selected.is_empty() {
        vec![0]
    } else {
        selected
    };
    let n_pages = selected.len();

    let mut content_streams: Vec<Vec<u8>> = Vec::with_capacity(n_pages);
    for (i, &page_index) in selected.iter().enumerate() {
        // Original page numbers are preserved for $(CURRENT_PRINTING_PAGE),
        // like upstream Printer.cpp.
        let page_lines = &all_pages[page_index];
        let content = content_stream(
            page_lines,
            page_index + 1,
            title,
            context,
            &s,
            &g,
            &mut fonts,
        );
        debug_assert_eq!(content_streams.len(), i);
        content_streams.push(content);
    }

    let mut doc = PdfDocument::new();
    let catalog_num = doc.alloc();
    let pages_num = doc.alloc();
    let base_font_num = doc.alloc();
    // Base CJK Type0 font with UTF-16BE encoding. Text encoded with this
    // resource is written as UTF-16BE hex strings and mapped to Adobe-Japan1
    // CIDs by the standard predefined CMap (fallback path).
    doc.set(
        base_font_num,
        b"<< /Type /Font /Subtype /Type0 /Encoding /UniJIS-UTF16-H \
           /BaseFont /HeiseiMin-W3 \
           /DescendantFonts [<< /Type /Font /Subtype /CIDFontType0 \
             /BaseFont /HeiseiMin-W3 \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 5 >> \
             /DW 1000 >>] \
        >>"
        .to_vec(),
    );
    let mut embedded_nums: Vec<Option<usize>> = Vec::with_capacity(fonts.embedded.len());
    for font in &fonts.embedded {
        if font.usage.unicode.is_empty() {
            embedded_nums.push(None);
        } else {
            embedded_nums.push(Some(emit_embedded_font(&mut doc, font)));
        }
    }
    let header_font = StandardFont::from_settings(&s.header_font_name, s.header_font_style);
    let footer_font = StandardFont::from_settings(&s.footer_font_name, s.footer_font_style);
    let mut font_entries = vec![
        format!("/F1 {} 0 R", base_font_num),
        format!("/F2 {}", header_font.dictionary()),
        format!("/F3 {}", footer_font.dictionary()),
    ];
    for (index, num) in embedded_nums.iter().enumerate() {
        if let Some(num) = num {
            font_entries.push(format!("/F{} {} 0 R", 4 + index, num));
        }
    }
    let resources = format!("<< /Font << {} >> >>", font_entries.join(" "));
    let mut page_nums = Vec::with_capacity(content_streams.len());
    for content in &content_streams {
        let content_num = doc.alloc();
        doc.set(content_num, stream_body("", content));
        let page_num = doc.alloc();
        doc.set(
            page_num,
            format!(
                "<< /Type /Page /Parent {pages_num} 0 R /MediaBox [0 0 {pw} {ph}] \
                 /Resources {resources} /Contents {content_num} 0 R >>",
                pw = g.pw,
                ph = g.ph
            )
            .into_bytes(),
        );
        page_nums.push(page_num);
    }
    let kids: Vec<String> = page_nums.iter().map(|num| format!("{num} 0 R")).collect();
    doc.set(
        catalog_num,
        format!("<< /Type /Catalog /Pages {pages_num} 0 R >>").into_bytes(),
    );
    doc.set(
        pages_num,
        format!(
            "<< /Type /Pages /Kids [{}] /Count {n_pages} >>",
            kids.join(" ")
        )
        .into_bytes(),
    );
    doc.finish(title)
}

/// Preview the first page using the same layout and header/footer expansion.
pub fn preview_first_page(
    text: &str,
    title: &str,
    context: &PrintContext<'_>,
    settings: &PrintSettings,
) -> PrintPreview {
    let s = settings.clone().sanitized();
    let source_lines = text.split('\n').count().max(1);
    let mut fonts = PrintFonts::prepare(&s, context, s.has_header(), s.has_footer());
    let g = PageGeometry::new_with_fonts(&s, source_lines, Some(&mut fonts));
    let pages = layout_pages(text, &s, &g, &mut fonts, context.syntax_lines);
    let total_pages = pages.len().max(1);
    let total_lines = pages.iter().map(Vec::len).sum();
    let first: Vec<String> = pages
        .first()
        .map(|lines| {
            lines
                .iter()
                .map(|line| {
                    if g.gutter_width == 0 {
                        line.text.clone()
                    } else if let Some(gutter) = line.gutter.as_deref() {
                        format!("{gutter} {}", line.text)
                    } else {
                        format!("{}{}", " ".repeat(g.gutter_width), line.text)
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let mut out = String::new();
    if g.header_present {
        let line = header_footer_line(&s, true, 1, title, context);
        if !line.is_empty() {
            out.push_str(&line);
            out.push_str("\n\n");
        }
    }
    out.push_str(&first.join("\n"));
    if g.footer_present {
        let line = header_footer_line(&s, false, 1, title, context);
        if !line.is_empty() {
            out.push_str("\n\n");
            out.push_str(&line);
        }
    }
    PrintPreview {
        page_one: out,
        total_pages,
        total_lines,
    }
}

fn header_footer_line(
    settings: &PrintSettings,
    header: bool,
    page: usize,
    title: &str,
    context: &PrintContext<'_>,
) -> String {
    let (left, middle, right) = if header {
        (
            &settings.header_left,
            &settings.header_middle,
            &settings.header_right,
        )
    } else {
        (
            &settings.footer_left,
            &settings.footer_middle,
            &settings.footer_right,
        )
    };
    [left, middle, right]
        .into_iter()
        .map(|template| expand_tokens(template, page, title, context))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("   ")
}

fn expand_tokens(template: &str, page: usize, title: &str, context: &PrintContext<'_>) -> String {
    if template.is_empty() {
        return String::new();
    }
    let full_path = context
        .file_path
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    let file_name = context
        .file_path
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| title.to_string());
    let directory = context
        .file_path
        .and_then(|path| path.parent())
        .map(|dir| dir.display().to_string())
        .unwrap_or_default();
    let stem_source = context
        .file_path
        .and_then(|path| path.file_stem())
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            title
                .rsplit_once('.')
                .map(|(stem, _)| stem.to_string())
                .unwrap_or_else(|| title.to_string())
        });
    let ext_part = context
        .file_path
        .and_then(|path| path.extension())
        .map(|ext| ext.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            title
                .rsplit_once('.')
                .map(|(_, ext)| ext.to_string())
                .unwrap_or_default()
        });
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("$(") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find(')') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = &after[..end];
        let replacement: Option<String> = match name {
            "CURRENT_PRINTING_PAGE" => Some(page.to_string()),
            "FULL_CURRENT_PATH" => Some(full_path.clone()),
            "FILE_NAME" => Some(file_name.clone()),
            "CURRENT_DIRECTORY" => Some(directory.clone()),
            "NAME_PART" => Some(stem_source.clone()),
            "EXT_PART" => Some(ext_part.clone()),
            "SHORT_DATE" => Some(context.short_date.to_string()),
            "LONG_DATE" => Some(context.long_date.to_string()),
            "TIME" => Some(context.time.to_string()),
            _ => None,
        };
        match replacement {
            Some(value) => out.push_str(&value),
            None => {
                out.push_str("$(");
                out.push_str(name);
                out.push(')');
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StyledLine {
    /// Body text without the line-number gutter prefix.
    text: String,
    /// Foreground override per character in `text` (aligned with `text`).
    colors: Vec<Option<u32>>,
    /// Explicit token background per character in `text`.
    backgrounds: Vec<Option<u32>>,
    /// Right-aligned line number for the first chunk of a source line.
    gutter: Option<String>,
}

impl StyledLine {
    fn plain(text: String) -> Self {
        let count = text.chars().count();
        Self {
            text,
            colors: vec![None; count],
            backgrounds: vec![None; count],
            gutter: None,
        }
    }
}

fn styles_for_source_line(
    line: &str,
    spans: Option<&Vec<PrintSpan>>,
) -> (Vec<Option<u32>>, Vec<Option<u32>>) {
    let n = line.chars().count();
    let Some(spans) = spans else {
        return (vec![None; n], vec![None; n]);
    };
    let mut colors = Vec::with_capacity(n);
    let mut backgrounds = Vec::with_capacity(n);
    for span in spans {
        for _ in 0..span.chars {
            colors.push(span.color);
            backgrounds.push(span.background);
        }
    }
    colors.resize(n, None);
    backgrounds.resize(n, None);
    (colors, backgrounds)
}

type StyledChar = (char, Option<u32>, Option<u32>);

fn split_styled_on(chars: Vec<StyledChar>, split: char) -> Vec<Vec<StyledChar>> {
    let mut parts = vec![Vec::new()];
    for item in chars {
        if item.0 == split {
            parts.push(Vec::new());
        } else {
            parts.last_mut().expect("parts is non-empty").push(item);
        }
    }
    parts
}

fn layout_pages(
    text: &str,
    settings: &PrintSettings,
    g: &PageGeometry,
    fonts: &mut PrintFonts,
    syntax_lines: Option<&[Vec<PrintSpan>]>,
) -> Vec<Vec<StyledLine>> {
    let mut pages: Vec<Vec<StyledLine>> = Vec::new();
    let mut current: Vec<StyledLine> = Vec::new();
    let mut line_no = 0usize;
    let mut pending_break = false;
    let emit =
        |line: StyledLine, pages: &mut Vec<Vec<StyledLine>>, current: &mut Vec<StyledLine>| {
            if current.len() >= g.lines_per_page {
                pages.push(std::mem::take(current));
            }
            current.push(line);
        };
    let flush = |pages: &mut Vec<Vec<StyledLine>>, current: &mut Vec<StyledLine>| {
        if !current.is_empty() {
            pages.push(std::mem::take(current));
        }
    };
    for (source_index, raw) in text.split('\n').enumerate() {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        line_no += 1;
        let (source_colors, source_backgrounds) =
            styles_for_source_line(raw, syntax_lines.and_then(|lines| lines.get(source_index)));
        let mut styled: Vec<StyledChar> = Vec::with_capacity(raw.chars().count());
        for (index, ch) in raw.chars().enumerate() {
            let color = source_colors.get(index).copied().flatten();
            let background = source_backgrounds.get(index).copied().flatten();
            if ch == '\t' {
                for _ in 0..4 {
                    styled.push((' ', color, background));
                }
            } else {
                styled.push((ch, color, background));
            }
        }
        let normalized: Vec<Vec<StyledChar>> = if settings.form_feed_page_break {
            split_styled_on(styled, '\x0C')
        } else {
            vec![
                styled
                    .into_iter()
                    .map(|(ch, color, background)| {
                        (if ch == '\x0C' { ' ' } else { ch }, color, background)
                    })
                    .collect(),
            ]
        };
        let last_part = normalized.len().saturating_sub(1);
        for (part_index, part) in normalized.iter().enumerate() {
            if part_index > 0 {
                pending_break = true;
            }
            if pending_break {
                flush(&mut pages, &mut current);
                pending_break = false;
            }
            if part.is_empty() && part_index > 0 && part_index == last_part {
                pending_break = true;
                continue;
            }
            let chunks = wrap_styled_chunks(part, settings.font_size as f32, g, fonts);
            for (chunk_index, chunk) in chunks.into_iter().enumerate() {
                let first_of_source_line = part_index == 0 && chunk_index == 0;
                let chunk_text: String = chunk.iter().map(|(ch, _, _)| *ch).collect();
                let chunk_colors: Vec<Option<u32>> =
                    chunk.iter().map(|(_, color, _)| *color).collect();
                let chunk_backgrounds: Vec<Option<u32>> =
                    chunk.iter().map(|(_, _, background)| *background).collect();
                let gutter = if g.gutter_width > 0 && first_of_source_line {
                    let digits = g.gutter_width.saturating_sub(1);
                    Some(format!("{line_no:>digits$}"))
                } else {
                    None
                };
                let line = StyledLine {
                    text: chunk_text,
                    colors: chunk_colors,
                    backgrounds: chunk_backgrounds,
                    gutter,
                };
                emit(line, &mut pages, &mut current);
            }
        }
    }
    flush(&mut pages, &mut current);
    if pages.is_empty() {
        pages.push(vec![StyledLine::plain(String::new())]);
    }
    pages
}

fn wrap_styled_chunks(
    chars: &[StyledChar],
    font_size: f32,
    g: &PageGeometry,
    fonts: &mut PrintFonts,
) -> Vec<Vec<StyledChar>> {
    if chars.is_empty() {
        return vec![Vec::new()];
    }
    // The gutter width is fixed for every line and continuation chunk, so
    // body text always starts at the same x and wraps at the same width.
    let available = (g.content_width - g.gutter_advance).max(0.0);
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let mut width = 0.0;
        let mut fit = start;
        while fit < chars.len() {
            let char_width = fonts.measure_body_char(chars[fit].0, font_size);
            if fit > start && width + char_width > available + 0.001 {
                break;
            }
            width += char_width;
            fit += 1;
        }
        // Prefer the end of a space run (Scintilla's word-wrap boundary), so
        // a word moves intact to the next line. Runs of spaces stay together;
        // a word wider than the line falls through to the forced split.
        let end = if fit < chars.len() {
            (start + 1..=fit)
                .rev()
                .find(|&boundary| chars[boundary - 1].0 == ' ' && chars[boundary].0 != ' ')
                .unwrap_or(fit)
        } else {
            fit
        };
        chunks.push(chars[start..end].to_vec());
        start = end;
    }
    chunks
}

/// Number of text lines per page for the default layout (A4, 50pt margins, 10pt).
pub fn lines_per_page() -> usize {
    ((842 - 2 * 50) / (10_f32 * 1.2).round() as i32) as usize
}

/// Characters that fit on one line for the default layout.
pub fn chars_per_line() -> usize {
    ((595 - 2 * 50) / (10 * 6 / 10)) as usize
}

/// Expand tabs and hard-wrap `text` into print lines with `cpl` characters per line.
pub fn wrap_lines(text: &str, cpl: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw).replace('\t', "    ");
        if raw.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut cur = String::new();
        for ch in raw.chars() {
            cur.push(ch);
            if cur.chars().count() >= cpl {
                lines.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn content_stream(
    lines: &[StyledLine],
    page_num: usize,
    title: &str,
    context: &PrintContext<'_>,
    settings: &PrintSettings,
    g: &PageGeometry,
    fonts: &mut PrintFonts,
) -> Vec<u8> {
    debug_assert!(g.content_top >= g.content_bottom);
    let mut buf: Vec<u8> = Vec::new();
    let (body_fg, page_bg, gutter_fg) = print_colours(settings, context);
    // Paper background is always white (header/footer print black on white).
    buf.extend_from_slice(
        format!("1.0000 1.0000 1.0000 rg 0 0 {} {} re f\n", g.pw, g.ph).as_bytes(),
    );
    let bg_left = settings.margin_left as f32 - 2.0;
    let bg_right = (g.pw - settings.margin_right) as f32 + 2.0;
    let bg_bottom = (g.content_bottom - 2.0).max(0.0);
    let mut bg_top = (g.content_top + g.body_ascent + 2.0).min(g.ph as f32);
    if g.header_present {
        bg_top = bg_top.min((g.header_y - g.header_fs as f32 * 0.2).max(0.0));
    }
    if page_bg != 0xFFFFFF && bg_right > bg_left && bg_top > bg_bottom {
        // Only the document area gets the screen background; paper margins and
        // the header/footer bands stay white like Scintilla's print output.
        buf.extend_from_slice(
            format!(
                "{} {:.2} {:.2} {:.2} {:.2} re f\n",
                rgb_fill(page_bg),
                bg_left,
                bg_bottom,
                bg_right - bg_left,
                bg_top - bg_bottom
            )
            .as_bytes(),
        );
        // Scintilla prints the line-number margin on a white background for
        // all Notepad++ print options (0..=3).
        if g.gutter_width > 0 {
            let gutter_right = (bg_left + 2.0 + g.gutter_advance).min(bg_right);
            if gutter_right > bg_left {
                buf.extend_from_slice(
                    format!(
                        "1.0000 1.0000 1.0000 rg {:.2} {:.2} {:.2} {:.2} re f\n",
                        bg_left,
                        bg_bottom,
                        gutter_right - bg_left,
                        bg_top - bg_bottom
                    )
                    .as_bytes(),
                );
            }
        }
    }
    let body_slot = fonts.body;
    let syntax_enabled = matches!(settings.print_option, 0 | 3) && context.syntax_lines.is_some();
    if settings.print_option == 0 && syntax_enabled {
        // Explicit syntax backgrounds sit behind the body text. Draw one
        // rectangle per contiguous run using the same measured glyph advances
        // as wrapping, tab expansion and the line-number gutter; the baseline
        // of line `i` is set with an explicit `Tm` text matrix.
        let font_size = settings.font_size as f32;
        let body_x = settings.margin_left as f32 + g.gutter_advance;
        for (i, line) in lines.iter().enumerate() {
            let baseline = g.content_top - i as f32 * g.leading;
            let top = baseline + g.body_ascent;
            let bottom = baseline - g.body_descent;
            let mut positions = Vec::with_capacity(line.text.chars().count() + 1);
            positions.push(0.0);
            let mut advance = 0.0;
            for ch in line.text.chars() {
                advance += fonts.measure_body_char(ch, font_size);
                positions.push(advance);
            }
            let limit = line
                .backgrounds
                .len()
                .min(positions.len().saturating_sub(1));
            let mut start = 0usize;
            while start < limit {
                let Some(background) = line.backgrounds[start] else {
                    start += 1;
                    continue;
                };
                let mut end = start + 1;
                while end < limit && line.backgrounds[end] == Some(background) {
                    end += 1;
                }
                let x = body_x + positions[start];
                let width = positions[end] - positions[start];
                buf.extend_from_slice(
                    format!(
                        "{} {:.2} {:.2} {:.2} {:.2} re f\n",
                        rgb_fill(background),
                        x,
                        bottom,
                        width,
                        top - bottom
                    )
                    .as_bytes(),
                );
                start = end;
            }
        }
    }
    // Body text. The font is selected on the first emitted run so an unused
    // embedded font is neither emitted nor referenced. Gutter numbers and
    // body text are positioned independently so proportional fonts keep a
    // fixed body origin and right-aligned line numbers.
    buf.extend_from_slice(format!("BT\n{}\n", rgb_fill(body_fg)).as_bytes());
    {
        let margin_left = settings.margin_left as f32;
        let body_x = margin_left + g.gutter_advance;
        let gutter_right = margin_left + g.gutter_advance - g.gutter_space_advance;
        let font_size = settings.font_size as f32;
        let mut render = TextRender {
            buf: &mut buf,
            fonts,
            size: settings.font_size,
            fg: body_fg,
            font: String::new(),
        };
        for (i, line) in lines.iter().enumerate() {
            let baseline = g.content_top - i as f32 * g.leading;
            if let Some(gutter) = line.gutter.as_deref() {
                let number_width = render.fonts.measure_body_text(gutter, font_size);
                let x = (gutter_right - number_width).max(margin_left);
                render.set_text_matrix(x, baseline);
                render.emit(gutter, &[], gutter_fg, false, body_slot);
            }
            if !line.text.is_empty() {
                render.set_text_matrix(body_x, baseline);
                render.emit(&line.text, &line.colors, body_fg, syntax_enabled, body_slot);
            }
        }
        render.buf.extend_from_slice(b"ET\n");
    }

    let left = settings.margin_left as f32 + 5.0;
    let right = (g.pw - settings.margin_right) as f32;
    let center = (left + right) / 2.0;
    let header_font =
        StandardFont::from_settings(&settings.header_font_name, settings.header_font_style);
    let footer_font =
        StandardFont::from_settings(&settings.footer_font_name, settings.footer_font_style);
    let header_slot = fonts.header;
    let footer_slot = fonts.footer;
    {
        let mut render = TextRender {
            buf: &mut buf,
            fonts,
            size: g.header_fs,
            fg: 0,
            font: String::new(),
        };
        if g.header_present {
            let parts = [
                (&settings.header_left, TextAnchor::Left),
                (&settings.header_middle, TextAnchor::Center),
                (&settings.header_right, TextAnchor::Right),
            ];
            for (template, anchor) in parts {
                let text = expand_tokens(template, page_num, title, context);
                if text.is_empty() {
                    continue;
                }
                let standard = Some(header_font);
                let width = measure_text_width(
                    &text,
                    g.header_fs,
                    standard,
                    header_slot,
                    &mut *render.fonts,
                );
                let x = match anchor {
                    TextAnchor::Left => left,
                    TextAnchor::Center => center - width / 2.0,
                    TextAnchor::Right => right - width,
                };
                render.emit_positioned(x, g.header_y, &text, header_slot, standard, "F2");
            }
        }
        if g.footer_present {
            render.size = g.footer_fs;
            let parts = [
                (&settings.footer_left, TextAnchor::Left),
                (&settings.footer_middle, TextAnchor::Center),
                (&settings.footer_right, TextAnchor::Right),
            ];
            for (template, anchor) in parts {
                let text = expand_tokens(template, page_num, title, context);
                if text.is_empty() {
                    continue;
                }
                let standard = Some(footer_font);
                let width = measure_text_width(
                    &text,
                    g.footer_fs,
                    standard,
                    footer_slot,
                    &mut *render.fonts,
                );
                let x = match anchor {
                    TextAnchor::Left => left,
                    TextAnchor::Center => center - width / 2.0,
                    TextAnchor::Right => right - width,
                };
                render.emit_positioned(x, g.footer_y, &text, footer_slot, standard, "F3");
            }
        }
    }
    buf
}

enum TextAnchor {
    Left,
    Center,
    Right,
}

fn push_hex_tj(buf: &mut Vec<u8>, text: &str) {
    buf.push(b'<');
    for ch in text.chars() {
        for code_unit in encode_utf16_be(ch) {
            buf.extend_from_slice(format!("{:04X}", code_unit).as_bytes());
        }
    }
    buf.extend_from_slice(b"> Tj\n");
}

/// Encode `ch` as UTF-16BE code units (1 or 2).
fn encode_utf16_be(ch: char) -> Vec<u16> {
    let mut units = Vec::new();
    let code = ch as u32;
    if code <= 0xFFFF {
        units.push(code as u16);
    } else {
        // Supplementary character: encode as surrogate pair.
        let s = code.wrapping_sub(0x10000);
        units.push(0xD800 | (s >> 10) as u16);
        units.push(0xDC00 | (s & 0x3FF) as u16);
    }
    units
}

/// Escape a string for a PDF literal string (Latin-1 only).
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            c if (c as u32) < 0x20 => out.push(' '),
            c if (c as u32) <= 0xFF => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_text(text: &str) -> String {
        let mut out = String::new();
        for ch in text.chars() {
            for unit in encode_utf16_be(ch) {
                out.push_str(&format!("{:04X}", unit));
            }
        }
        format!("<{out}> Tj")
    }

    fn std_hex_text(text: &str) -> String {
        let bytes = encode_standard_text(text).expect("ascii/latin1 text");
        let mut out = String::new();
        for byte in bytes {
            out.push_str(&format!("{:02X}", byte));
        }
        format!("<{out}> Tj")
    }

    #[test]
    fn produces_a_pdf_with_a_page_per_chunk() {
        let text = "line one\nline two\n";
        let settings = PrintSettings {
            line_numbers: false,
            ..PrintSettings::default()
        };
        let pdf = text_to_pdf(text, "sample.txt", Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.starts_with("%PDF-1.4"));
        assert!(s.contains("/Type /Catalog"));
        assert!(s.contains("/BaseFont /HeiseiMin-W3"));
        assert!(
            s.contains(&hex_text("line one")),
            "expected hex string for 'line one' in PDF output:\n{s}"
        );
        assert!(s.contains("%%EOF"));
        assert!(s.contains("/Count 1"));
    }

    #[test]
    fn line_numbers_and_headers_are_rendered() {
        let text = "alpha\nbeta";
        let settings = PrintSettings {
            line_numbers: true,
            header_left: "$(FULL_CURRENT_PATH)".to_string(),
            footer_middle: "-$(CURRENT_PRINTING_PAGE)-".to_string(),
            ..PrintSettings::default()
        };
        let context = PrintContext {
            file_path: Some(Path::new("/work/doc.txt")),
            short_date: "2026-12-27",
            long_date: "December 27, 2026",
            time: "21:00",
            ..PrintContext::default()
        };
        let pdf = text_to_pdf_with_context(text, "doc.txt", &context, Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains(&hex_text("1")), "{s}");
        assert!(s.contains(&hex_text("alpha")), "{s}");
        assert!(s.contains(&hex_text("2")), "{s}");
        assert!(s.contains(&hex_text("beta")), "{s}");
        assert!(s.contains(&std_hex_text("/work/doc.txt")), "{s}");
        assert!(s.contains(&std_hex_text("-1-")), "{s}");
    }

    #[test]
    fn form_feed_starts_a_new_page() {
        let text = "page one\x0Cpage two";
        let settings = PrintSettings {
            form_feed_page_break: true,
            line_numbers: false,
            ..PrintSettings::default()
        };
        let pdf = text_to_pdf(text, "ff", Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/Count 2"), "{s}");
        assert!(s.contains(&hex_text("page one")));
        assert!(s.contains(&hex_text("page two")));
    }

    #[test]
    fn header_tokens_expand_and_unknown_are_kept() {
        let context = PrintContext {
            file_path: Some(Path::new("/tmp/sample.txt")),
            short_date: "27/12/2026",
            long_date: "December 27, 2026",
            time: "21:00",
            ..PrintContext::default()
        };
        assert_eq!(
            expand_tokens("$(FILE_NAME)", 1, "sample.txt", &context),
            "sample.txt"
        );
        assert_eq!(
            expand_tokens("$(NAME_PART)", 1, "sample.txt", &context),
            "sample"
        );
        assert_eq!(
            expand_tokens("$(EXT_PART)", 1, "sample.txt", &context),
            "txt"
        );
        assert_eq!(
            expand_tokens("$(CURRENT_DIRECTORY)", 1, "sample.txt", &context),
            "/tmp"
        );
        assert_eq!(
            expand_tokens(
                "p$(CURRENT_PRINTING_PAGE) $(SHORT_DATE)",
                2,
                "sample.txt",
                &context
            ),
            "p2 27/12/2026"
        );
        assert_eq!(
            expand_tokens("$(UNKNOWN)", 1, "sample.txt", &context),
            "$(UNKNOWN)"
        );
    }

    #[test]
    fn preview_includes_header_footer_and_page_count() {
        let text = "first\nsecond";
        let settings = PrintSettings {
            header_left: "H".to_string(),
            footer_right: "page $(CURRENT_PRINTING_PAGE)".to_string(),
            line_numbers: false,
            ..PrintSettings::default()
        };
        let preview = preview_first_page(text, "doc.txt", &PrintContext::default(), &settings);
        assert_eq!(preview.total_pages, 1);
        assert_eq!(preview.total_lines, 2);
        assert!(preview.page_one.starts_with("H\n\n"));
        assert!(preview.page_one.contains("first\nsecond"));
        assert!(preview.page_one.ends_with("page 1"));
    }

    #[test]
    fn long_documents_get_multiple_pages() {
        let text = (0..200)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let pdf = text_to_pdf(&text, "big", None);
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/Count 4"), "expected 4 pages: {s}");
    }

    #[test]
    fn header_and_footer_fit_extreme_margins_and_font_sizes() {
        let settings = PrintSettings {
            margin_top: 10,
            margin_bottom: 10,
            font_size: 24,
            header_font_size: 72,
            footer_font_size: 72,
            header_left: "H".to_string(),
            footer_left: "F".to_string(),
            ..PrintSettings::default()
        };
        let g = PageGeometry::new_with_fonts(&settings, 1, None);
        let ph = g.ph as f32;
        assert!(g.header_y + 72.0 * 0.8 <= ph);
        assert!(g.footer_y - 72.0 * 0.2 >= 0.0);
        assert!(g.content_top + 24.0 * 0.8 <= g.header_y - 72.0 * 0.2);
        assert!(g.content_bottom - 24.0 * 0.2 >= g.footer_y + 72.0 * 0.8);
    }

    #[test]
    fn form_feed_with_line_numbers_keeps_gutter_width() {
        let mut text = String::new();
        for i in 1..=10 {
            if i > 1 {
                text.push('\n');
            }
            text.push_str(&format!("l{i}"));
        }
        text.push_str("\x0Ctail");
        let settings = PrintSettings {
            form_feed_page_break: true,
            line_numbers: true,
            ..PrintSettings::default()
        };
        let source_lines = text.split('\n').count().max(1);
        let g = PageGeometry::new_with_fonts(&settings, source_lines, None);
        assert_eq!(g.gutter_width, 3);
        let mut fonts = PrintFonts::default();
        let pages = layout_pages(&text, &settings, &g, &mut fonts, None);
        assert_eq!(pages.len(), 2, "{pages:?}");
        assert_eq!(pages[0][9].gutter.as_deref(), Some("10"));
        assert_eq!(pages[0][9].text, "l10");
        assert_eq!(pages[1][0].gutter, None);
        assert_eq!(pages[1][0].text, "tail");
        let available = (g.content_width - g.gutter_advance).max(0.0);
        for page in &pages {
            for line in page {
                let width = fonts.measure_body_text(&line.text, settings.font_size as f32);
                assert!(
                    width <= available + 0.001,
                    "line too wide ({width} > {available}): {:?}",
                    line.text
                );
            }
        }
    }

    #[test]
    fn page_number_token_expands_per_page() {
        let text = (0..80)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let settings = PrintSettings {
            line_numbers: false,
            footer_right: "p$(CURRENT_PRINTING_PAGE)".to_string(),
            ..PrintSettings::default()
        };
        let pdf = text_to_pdf(&text, "multi", Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/Count 2"), "{s}");
        assert!(s.contains(&std_hex_text("p1")));
        assert!(s.contains(&std_hex_text("p2")));
    }

    #[test]
    fn form_feed_without_page_break_is_replaced_by_space() {
        let settings = PrintSettings {
            form_feed_page_break: false,
            line_numbers: false,
            ..PrintSettings::default()
        };
        let pdf = text_to_pdf("a\x0Cb", "ff", Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/Count 1"));
        assert!(s.contains(&hex_text("a b")));
    }

    #[test]
    fn page_range_selects_pages_and_keeps_original_page_numbers() {
        let text = (0..200)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let settings = PrintSettings {
            line_numbers: false,
            footer_right: "p$(CURRENT_PRINTING_PAGE)".to_string(),
            ..PrintSettings::default()
        };
        let range = PrintPageRange::new(Some(2), Some(3));
        let pdf = text_to_pdf_with_context_range(
            &text,
            "range",
            &PrintContext::default(),
            Some(&settings),
            Some(range),
        );
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/Count 2"), "{s}");
        assert!(s.contains(&std_hex_text("p2")));
        assert!(s.contains(&std_hex_text("p3")));
        assert!(!s.contains(&std_hex_text("p1")));
        assert!(!s.contains(&std_hex_text("p4")));
        // Swapped bounds are normalized; open-ended ranges work.
        assert_eq!(PrintPageRange::new(Some(3), Some(2)).select(4), 1..3);
        assert_eq!(PrintPageRange::new(Some(2), None).select(4), 1..4);
        assert_eq!(PrintPageRange::new(None, Some(2)).select(4), 0..2);
        assert_eq!(
            PrintPageRange::new(Some(0), Some(0)),
            PrintPageRange::default()
        );
        let all = text_to_pdf_with_context_range(
            &text,
            "all",
            &PrintContext::default(),
            Some(&settings),
            None,
        );
        assert!(String::from_utf8_lossy(&all).contains("/Count 4"));
    }

    #[test]
    fn header_footer_fonts_map_to_standard_pdf_fonts_with_cjk_fallback() {
        let settings = PrintSettings {
            line_numbers: false,
            header_left: "H".to_string(),
            header_middle: "日本".to_string(),
            footer_right: "F".to_string(),
            header_font_name: "NoSuchTimes Serif".to_string(),
            header_font_style: 3, // bold + italic
            footer_font_name: "NoSuchCourier Mono".to_string(),
            footer_font_style: 1, // bold
            ..PrintSettings::default()
        };
        let pdf = text_to_pdf("body", "t", Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(!s.contains("/FontFile2"), "{s}");
        assert!(s.contains("/BaseFont /Times-BoldItalic"), "{s}");
        assert!(s.contains("/BaseFont /Courier-Bold"), "{s}");
        // ASCII header/footer use their standard resource fonts.
        assert!(s.contains("/F2 9 Tf"), "{s}");
        assert!(s.contains("/F3 9 Tf"), "{s}");
        assert!(s.contains(&std_hex_text("H")), "{s}");
        assert!(s.contains(&std_hex_text("F")), "{s}");
        assert!(s.contains("BT\n0 0 0 rg\n/F2 9 Tf"), "{s}");
        // Non-Latin header falls back to the Type0 CJK font with UTF-16BE hex.
        assert!(s.contains("/F1 9 Tf"), "{s}");
        assert!(s.contains(&hex_text("日本")), "{s}");

        // Empty name defaults to Helvetica; bold/italic bits are honoured.
        let defaults = PrintSettings {
            line_numbers: false,
            header_left: "A".to_string(),
            header_font_style: 2,
            ..PrintSettings::default()
        };
        let pdf = text_to_pdf("body", "t", Some(&defaults));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/BaseFont /Helvetica-Oblique"), "{s}");
    }

    #[test]
    fn print_option_applies_screen_colors_and_invert_light() {
        let context = PrintContext {
            screen_fg: 0xEEEEEE,
            screen_bg: 0x101010,
            line_number_fg: 0x808080,
            ..PrintContext::default()
        };
        let text = "line";

        let normal = PrintSettings {
            line_numbers: false,
            print_option: 0,
            ..PrintSettings::default()
        };
        let s = String::from_utf8_lossy(&text_to_pdf_with_context(
            text,
            "t",
            &context,
            Some(&normal),
        ))
        .into_owned();
        assert!(s.contains(&rgb_fill(context.screen_bg)), "{s}");
        assert!(s.contains(&rgb_fill(context.screen_fg)), "{s}");

        let inverted = PrintSettings {
            line_numbers: false,
            print_option: 1,
            ..PrintSettings::default()
        };
        let s = String::from_utf8_lossy(&text_to_pdf_with_context(
            text,
            "t",
            &context,
            Some(&inverted),
        ))
        .into_owned();
        assert!(
            s.contains(&rgb_fill(inverted_light(context.screen_bg))),
            "{s}"
        );
        assert!(
            s.contains(&rgb_fill(inverted_light(context.screen_fg))),
            "{s}"
        );
        assert!(!s.contains(&rgb_fill(context.screen_bg)), "{s}");

        let black = PrintSettings {
            line_numbers: false,
            print_option: 2,
            ..PrintSettings::default()
        };
        let s =
            String::from_utf8_lossy(&text_to_pdf_with_context(text, "t", &context, Some(&black)))
                .into_owned();
        assert!(s.contains("0.0000 0.0000 0.0000 rg"), "{s}");
        assert!(!s.contains(&rgb_fill(context.screen_bg)), "{s}");

        let color = PrintSettings {
            line_numbers: true,
            print_option: 3,
            ..PrintSettings::default()
        };
        let s =
            String::from_utf8_lossy(&text_to_pdf_with_context(text, "t", &context, Some(&color)))
                .into_owned();
        assert!(s.contains(&rgb_fill(context.screen_fg)), "{s}");
        assert!(s.contains(&rgb_fill(context.line_number_fg)), "{s}");
        assert!(!s.contains(&rgb_fill(context.screen_bg)), "{s}");
        // Header/footer always print black on white.
        let header = PrintSettings {
            line_numbers: false,
            print_option: 0,
            header_left: "H".to_string(),
            ..PrintSettings::default()
        };
        let s = String::from_utf8_lossy(&text_to_pdf_with_context(
            text,
            "t",
            &context,
            Some(&header),
        ))
        .into_owned();
        assert_eq!(inverted_light(0), 0xFFFFFF);
        assert_eq!(inverted_light(0x101010), {
            let c = 0x10u32;
            let l = c;
            let il = 0xFF - l;
            let v = ((c * il) / l).min(0xFF);
            (v << 16) | (v << 8) | v
        });
        assert!(s.contains(&rgb_fill(context.screen_bg)), "{s}");
    }

    #[test]
    fn standard_font_metrics_match_afm_advance_widths() {
        let helv = StandardFont::from_settings("Arial", 0);
        assert_eq!(helv.width_1000('a'), 556);
        assert_eq!(helv.width_1000('W'), 944);
        assert_eq!(helv.width_1000('é'), 556);
        assert_eq!(helv.width_1000('0'), 556);
        let abc_width: f32 = ['a', 'b', 'c']
            .into_iter()
            .map(|ch| helv.width_1000(ch) as f32 / 1000.0 * 10.0)
            .sum();
        assert!((abc_width - 16.12).abs() < 0.001);
        let bold = StandardFont::from_settings("Arial", 1);
        assert_eq!(bold.width_1000('b'), 611);
        let times = StandardFont::from_settings("Times New Roman", 0);
        assert_eq!(times.width_1000('W'), 944);
        assert_eq!(times.width_1000('i'), 278);
        let courier = StandardFont::from_settings("IBMPC", 0);
        assert_eq!(courier.family, FontFamily::Courier);
        assert_eq!(courier.width_1000('W'), 600);
        assert_eq!(courier.width_1000('i'), 600);
        let sans_serif = StandardFont::from_settings("Microsoft Sans Serif", 0);
        assert_eq!(sans_serif.family, FontFamily::Helvetica);
    }

    #[test]
    fn print_colour_modes_match_scintilla_definitions() {
        let context = PrintContext {
            screen_fg: 0x112233,
            screen_bg: 0x445566,
            line_number_fg: 0x778899,
            ..PrintContext::default()
        };
        let settings = PrintSettings::default();
        assert_eq!(
            print_colours(&settings, &context),
            (0x112233, 0xFFFFFF, 0x778899)
        );
        let inverted = PrintSettings {
            print_option: 1,
            ..PrintSettings::default()
        };
        assert_eq!(
            print_colours(&inverted, &context),
            (
                inverted_light(0x112233),
                inverted_light(0x445566),
                inverted_light(0x778899)
            )
        );
    }

    #[test]
    fn syntax_foreground_colors_are_printed_in_modes_0_and_3() {
        let spans = vec![vec![
            PrintSpan {
                chars: 2,
                color: Some(0x0000FF),
                background: None,
            },
            PrintSpan {
                chars: 1,
                color: None,
                background: None,
            },
            PrintSpan {
                chars: 4,
                color: Some(0x008000),
                background: None,
            },
            PrintSpan {
                chars: 2,
                color: None,
                background: None,
            },
        ]];
        let context = PrintContext {
            screen_fg: 0x111111,
            screen_bg: 0xF0F0F0,
            line_number_fg: 0x606060,
            syntax_lines: Some(&spans),
            ..PrintContext::default()
        };
        for option in [0u8, 3] {
            let settings = PrintSettings {
                line_numbers: false,
                print_option: option,
                ..PrintSettings::default()
            };
            let pdf = text_to_pdf_with_context("fn main()", "t", &context, Some(&settings));
            let s = String::from_utf8_lossy(&pdf);
            assert!(s.contains(&rgb_fill(0x0000FF)), "option {option}: {s}");
            assert!(s.contains(&rgb_fill(0x008000)), "option {option}: {s}");
            assert!(s.contains(&hex_text("fn")), "option {option}: {s}");
            assert!(s.contains(&hex_text("main")), "option {option}: {s}");
            assert!(s.contains(&hex_text("()")), "option {option}: {s}");
        }
        let black = PrintSettings {
            line_numbers: false,
            print_option: 2,
            ..PrintSettings::default()
        };
        let pdf = text_to_pdf_with_context("fn main()", "t", &context, Some(&black));
        let s = String::from_utf8_lossy(&pdf);
        assert!(!s.contains(&rgb_fill(0x0000FF)), "{s}");
        assert!(!s.contains(&rgb_fill(0x008000)), "{s}");
        assert!(s.contains(&hex_text("fn main()")), "{s}");
    }

    #[test]
    fn syntax_backgrounds_are_painted_only_in_screen_colour_mode() {
        let background = 0xFEFDE0;
        let spans = vec![vec![
            PrintSpan {
                chars: 2,
                color: Some(0x0000FF),
                background: Some(background),
            },
            PrintSpan {
                chars: 1,
                color: None,
                background: None,
            },
        ]];
        let context = PrintContext {
            syntax_lines: Some(&spans),
            ..PrintContext::default()
        };
        for option in [0u8, 1, 2, 3] {
            let settings = PrintSettings {
                line_numbers: false,
                print_option: option,
                ..PrintSettings::default()
            };
            let pdf = text_to_pdf_with_context("ab c", "t", &context, Some(&settings));
            let s = String::from_utf8_lossy(&pdf);
            if option == 0 {
                assert!(s.contains(&rgb_fill(background)), "option 0: {s}");
                assert!(s.contains(" re f\n"), "option 0: {s}");
            } else {
                assert!(!s.contains(&rgb_fill(background)), "option {option}: {s}");
            }
        }
    }

    #[test]
    fn syntax_background_rectangles_align_with_gutter_and_tabs() {
        let background = 0xCFE2F7;
        let spans = vec![vec![PrintSpan {
            chars: 2,
            color: Some(0x000000),
            background: Some(background),
        }]];
        let context = PrintContext {
            syntax_lines: Some(&spans),
            ..PrintContext::default()
        };
        let settings = PrintSettings {
            line_numbers: true,
            print_option: 0,
            ..PrintSettings::default()
        };
        let g = PageGeometry::new_with_fonts(&settings, 1, None);
        assert_eq!(g.gutter_width, 2);
        // Gutter uses the Type0 fallback font's digit and space advances:
        // one digit (0.5 em) plus one space (0.25 em) at 10pt = 7.5pt.
        assert_eq!(g.gutter_advance, 7.5);
        assert_eq!(g.gutter_space_advance, 2.5);
        let x = settings.margin_left as f32 + g.gutter_advance;
        let bottom = g.content_top - g.body_descent;
        assert!((g.body_ascent - 8.8).abs() < 0.001);
        assert!((g.body_descent - 1.2).abs() < 0.001);
        // Four expanded tab spaces (4 * 250) plus 'X' (722) in 1/1000 em.
        let width = (4.0 * 250.0 + 722.0) / 1000.0 * settings.font_size as f32;
        let expected = format!(
            "{} {:.2} {:.2} {:.2} {:.2} re f\n",
            rgb_fill(background),
            x,
            bottom,
            width,
            g.body_ascent + g.body_descent
        );
        let pdf = text_to_pdf_with_context("\tX", "t", &context, Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains(&expected), "expected {expected:?} in {s}");
    }

    #[test]
    fn syntax_span_colors_follow_tab_expansion() {
        let spans = vec![vec![PrintSpan {
            chars: 2,
            color: Some(0xFF0000),
            background: None,
        }]];
        let context = PrintContext {
            syntax_lines: Some(&spans),
            ..PrintContext::default()
        };
        let settings = PrintSettings {
            line_numbers: false,
            print_option: 3,
            ..PrintSettings::default()
        };
        let pdf = text_to_pdf_with_context("\tX", "t", &context, Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains(&rgb_fill(0xFF0000)), "{s}");
        assert!(s.contains(&hex_text("    X")), "{s}");
    }

    fn synthetic_layout_fonts(
        glyph_widths: &[(char, u16)],
        ascent: i32,
        descent: i32,
    ) -> PrintFonts {
        let mut glyphs = HashMap::new();
        for (index, &(ch, width)) in glyph_widths.iter().enumerate() {
            let gid = index as u16 + 1;
            glyphs.insert(ch, Some((gid, width)));
        }
        let font = EmbeddedFont {
            base_name: "SyntheticProportional".to_string(),
            data: Vec::new(),
            units_per_em: 1000.0,
            ascent,
            descent,
            line_gap: 0,
            cap_height: 700,
            italic_angle: 0.0,
            bbox: [0, descent, 1000, ascent],
            flags: 4,
            glyphs,
            usage: EmbeddedFontUsage::default(),
            cff: None,
            no_subsetting: false,
        };
        PrintFonts {
            embedded: vec![font],
            body: Some(0),
            header: None,
            footer: None,
            body_fallback_metrics: None,
        }
    }

    #[test]
    fn proportional_font_wrapping_uses_measured_glyph_widths() {
        let settings = PrintSettings {
            line_numbers: false,
            margin_left: 150,
            margin_right: 150,
            ..PrintSettings::default()
        };
        let mut fonts = synthetic_layout_fonts(&[('W', 900), ('i', 250)], 700, -300);
        let g = PageGeometry::new_with_fonts(&settings, 1, Some(&mut fonts));
        assert_eq!(g.content_width, 295.0);
        let text = "W".repeat(33);
        let pages = layout_pages(&text, &settings, &g, &mut fonts, None);
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].len(), 2);
        assert_eq!(pages[0][0].text.chars().count(), 32);
        assert_eq!(pages[0][1].text, "W");

        // Narrow glyphs fit many more characters on one line than wide ones.
        let narrow = "i".repeat(33);
        let pages = layout_pages(&narrow, &settings, &g, &mut fonts, None);
        assert_eq!(pages[0].len(), 1);
        assert_eq!(pages[0][0].text.chars().count(), 33);
    }

    #[test]
    fn proportional_font_line_leading_and_page_count_follow_font_metrics() {
        let settings = PrintSettings {
            line_numbers: false,
            ..PrintSettings::default()
        };
        let mut fonts = synthetic_layout_fonts(&[('x', 500)], 700, -300);
        let g = PageGeometry::new_with_fonts(&settings, 130, Some(&mut fonts));
        assert_eq!(g.leading, 10.0);
        assert_eq!(g.body_ascent, 7.0);
        assert_eq!(g.body_descent, 3.0);
        assert_eq!(g.lines_per_page, 74);
        let text = vec!["x"; 130].join("\n");
        let pages = layout_pages(&text, &settings, &g, &mut fonts, None);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].len(), 74);
        assert_eq!(pages[1].len(), 56);

        let fallback_g = PageGeometry::new_with_fonts(&settings, 130, None);
        assert_eq!(fallback_g.leading, 12.0);
        assert!((fallback_g.body_ascent - 8.8).abs() < 0.001);
        assert!((fallback_g.body_descent - 1.2).abs() < 0.001);
        assert_eq!(fallback_g.lines_per_page, 61);
        let mut fallback_fonts = PrintFonts::default();
        let fallback_pages = layout_pages(&text, &settings, &fallback_g, &mut fallback_fonts, None);
        assert_eq!(fallback_pages.len(), 3);
    }

    #[test]
    fn proportional_syntax_background_rectangles_use_measured_advances() {
        let background = 0xCFE2F7;
        let spans = vec![vec![PrintSpan {
            chars: 2,
            color: Some(0x000000),
            background: Some(background),
        }]];
        let context = PrintContext {
            syntax_lines: Some(&spans),
            ..PrintContext::default()
        };
        let settings = PrintSettings {
            line_numbers: true,
            print_option: 0,
            ..PrintSettings::default()
        };
        let mut fonts = synthetic_layout_fonts(
            &[
                ('0', 500),
                ('1', 500),
                ('2', 500),
                ('3', 500),
                ('4', 500),
                ('5', 500),
                ('6', 500),
                ('7', 500),
                ('8', 500),
                ('9', 500),
                (' ', 250),
                ('i', 250),
                ('W', 900),
            ],
            700,
            -300,
        );
        let g = PageGeometry::new_with_fonts(&settings, 1, Some(&mut fonts));
        assert_eq!(g.gutter_width, 2);
        assert_eq!(g.gutter_advance, 7.5);
        let pages = layout_pages("iW", &settings, &g, &mut fonts, Some(&spans));
        assert_eq!(pages[0][0].gutter.as_deref(), Some("1"));
        assert_eq!(pages[0][0].text, "iW");
        assert_eq!(
            pages[0][0].backgrounds,
            vec![Some(background), Some(background)]
        );
        let content = content_stream(&pages[0], 1, "t", &context, &settings, &g, &mut fonts);
        let s = String::from_utf8_lossy(&content);
        let expected = format!("{} 57.50 789.00 11.50 10.00 re f\n", rgb_fill(background));
        assert!(s.contains(&expected), "expected {expected:?} in {s}");
    }

    #[test]
    fn proportional_font_line_numbers_align_body_and_wrap() {
        let background = 0xCFE2F7;
        let mut spans: Vec<Vec<PrintSpan>> = (0..9)
            .map(|_| {
                vec![PrintSpan {
                    chars: 2,
                    color: None,
                    background: None,
                }]
            })
            .collect();
        spans.push(vec![PrintSpan {
            chars: 42,
            color: None,
            background: Some(background),
        }]);
        let context = PrintContext {
            syntax_lines: Some(&spans),
            ..PrintContext::default()
        };
        let settings = PrintSettings {
            line_numbers: true,
            print_option: 0,
            margin_left: 100,
            margin_right: 100,
            font_size: 10,
            ..PrintSettings::default()
        };
        let mut fonts = synthetic_layout_fonts(
            &[
                ('0', 900),
                ('1', 500),
                ('2', 500),
                ('3', 500),
                ('4', 500),
                ('5', 500),
                ('6', 500),
                ('7', 500),
                ('8', 500),
                ('9', 500),
                (' ', 250),
                ('i', 250),
                ('W', 900),
            ],
            700,
            -300,
        );
        let g = PageGeometry::new_with_fonts(&settings, 10, Some(&mut fonts));
        assert_eq!(g.gutter_width, 3);
        assert_eq!(g.gutter_advance, 20.5);
        let mut text: Vec<String> = (1..=9).map(|n| format!("i{n}")).collect();
        text.push("W".repeat(42));
        let text = text.join("\n");
        let pages = layout_pages(&text, &settings, &g, &mut fonts, Some(&spans));
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].len(), 11);
        assert_eq!(pages[0][0].gutter.as_deref(), Some(" 1"));
        assert_eq!(pages[0][0].text, "i1");
        assert_eq!(pages[0][9].gutter.as_deref(), Some("10"));
        assert_eq!(pages[0][9].text.chars().count(), 41);
        assert_eq!(pages[0][10].gutter, None);
        assert_eq!(pages[0][10].text, "W");

        let content = content_stream(&pages[0], 1, "t", &context, &settings, &g, &mut fonts);
        let s = String::from_utf8_lossy(&content);
        // Body text starts at margin_left + gutter_advance on every line.
        assert!(s.contains("1 0 0 1 120.50 792.00 Tm\n"), "{s}");
        // Line numbers are right-aligned to the same gutter edge even though
        // the single space and the digits have different widths.
        assert!(s.contains("1 0 0 1 110.50 792.00 Tm\n"), "{s}");
        assert!(s.contains("1 0 0 1 104.00 702.00 Tm\n"), "{s}");
        // Syntax background on the wrapped line starts at the body origin for
        // both the first chunk and the continuation chunk.
        let first_rect = format!("{} 120.50 699.00 369.00 10.00 re f\n", rgb_fill(background));
        let second_rect = format!("{} 120.50 689.00 9.00 10.00 re f\n", rgb_fill(background));
        assert!(s.contains(&first_rect), "expected {first_rect:?} in {s}");
        assert!(s.contains(&second_rect), "expected {second_rect:?} in {s}");
    }

    #[test]
    fn word_wrap_prefers_space_boundaries_and_keeps_style_ranges() {
        let background = 0xCFE2F7;
        let foreground = 0x112233;
        let text = "aaaa bbbb cccc dddd eeee ffff";
        assert_eq!(text.chars().count(), 29);
        let spans = vec![vec![
            PrintSpan {
                chars: 20,
                color: Some(foreground),
                background: Some(background),
            },
            PrintSpan {
                chars: 7,
                color: None,
                background: Some(background),
            },
            PrintSpan {
                chars: 2,
                color: None,
                background: None,
            },
        ]];
        let context = PrintContext {
            syntax_lines: Some(&spans),
            ..PrintContext::default()
        };
        let settings = PrintSettings {
            line_numbers: false,
            margin_left: 150,
            margin_right: 150,
            print_option: 0,
            ..PrintSettings::default()
        };
        let mut fonts = synthetic_layout_fonts(
            &[
                ('a', 1400),
                ('b', 1400),
                ('c', 1400),
                ('d', 1400),
                ('e', 1400),
                ('f', 1400),
                (' ', 250),
            ],
            700,
            -300,
        );
        let g = PageGeometry::new_with_fonts(&settings, 1, Some(&mut fonts));
        let pages = layout_pages(text, &settings, &g, &mut fonts, Some(&spans));
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].len(), 2);
        assert_eq!(pages[0][0].text, "aaaa bbbb cccc dddd eeee ");
        assert_eq!(pages[0][1].text, "ffff");
        assert_eq!(pages[0][0].colors[..20], vec![Some(foreground); 20]);
        assert!(pages[0][0].colors[20..].iter().all(|color| color.is_none()));
        assert!(
            pages[0][0]
                .backgrounds
                .iter()
                .all(|value| value == &Some(background))
        );
        assert_eq!(
            pages[0][1].backgrounds,
            vec![Some(background), Some(background), None, None]
        );
        assert!(pages[0][1].colors.iter().all(|color| color.is_none()));

        let content = content_stream(&pages[0], 1, "t", &context, &settings, &g, &mut fonts);
        let s = String::from_utf8_lossy(&content);
        let first_rect = format!("{} 150.00 789.00 292.50 10.00 re f\n", rgb_fill(background));
        let second_rect = format!("{} 150.00 779.00 28.00 10.00 re f\n", rgb_fill(background));
        assert!(s.contains(&first_rect), "expected {first_rect:?} in {s}");
        assert!(s.contains(&second_rect), "expected {second_rect:?} in {s}");
    }

    #[test]
    fn word_wrap_forced_splits_words_wider_than_line() {
        let settings = PrintSettings {
            line_numbers: false,
            margin_left: 150,
            margin_right: 150,
            ..PrintSettings::default()
        };
        let mut fonts = synthetic_layout_fonts(&[('W', 1500), (' ', 250)], 700, -300);
        let g = PageGeometry::new_with_fonts(&settings, 1, Some(&mut fonts));
        let text = "W".repeat(45);
        let pages = layout_pages(&text, &settings, &g, &mut fonts, None);
        assert_eq!(pages.len(), 1);
        let lengths: Vec<usize> = pages[0]
            .iter()
            .map(|line| line.text.chars().count())
            .collect();
        assert_eq!(lengths, vec![19, 19, 7]);
        assert_eq!(
            pages[0]
                .iter()
                .map(|line| line.text.as_str())
                .collect::<String>(),
            text
        );
    }

    #[test]
    fn word_wrap_preserves_leading_whitespace_tabs_and_space_runs() {
        let settings = PrintSettings {
            line_numbers: false,
            margin_left: 150,
            margin_right: 150,
            ..PrintSettings::default()
        };
        let mut fonts = synthetic_layout_fonts(&[('a', 1500), ('b', 1500), (' ', 250)], 700, -300);
        let g = PageGeometry::new_with_fonts(&settings, 2, Some(&mut fonts));

        // Leading spaces, the word, and the spacing between words must stay
        // together; the second word moves intact to the next line.
        let text = format!("    {} bbbb", "a".repeat(16));
        let tabbed = format!("\t{} bbbb", "a".repeat(16));
        let expected_first = format!("    {} ", "a".repeat(16));
        for input in [&text, &tabbed] {
            let pages = layout_pages(input, &settings, &g, &mut fonts, None);
            assert_eq!(pages.len(), 1);
            assert_eq!(pages[0].len(), 2);
            assert_eq!(pages[0][0].text, expected_first);
            assert_eq!(pages[0][1].text, "bbbb");
        }

        // A space run stays together at the end of the line it fits on.
        let spaced = format!("{}    bbbb", "a".repeat(16));
        let pages = layout_pages(&spaced, &settings, &g, &mut fonts, None);
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].len(), 2);
        assert_eq!(pages[0][0].text, format!("{}    ", "a".repeat(16)));
        assert_eq!(pages[0][1].text, "bbbb");
    }

    #[test]
    fn word_wrap_handles_cjk_without_spaces_by_character() {
        let settings = PrintSettings {
            line_numbers: false,
            margin_left: 150,
            margin_right: 150,
            ..PrintSettings::default()
        };
        let mut fonts = PrintFonts::default();
        let g = PageGeometry::new_with_fonts(&settings, 1, Some(&mut fonts));
        let text = format!("{} 字字字字", "漢".repeat(30));
        let pages = layout_pages(&text, &settings, &g, &mut fonts, None);
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].len(), 2);
        assert_eq!(pages[0][0].text, "漢".repeat(29));
        assert_eq!(pages[0][1].text, "漢 字字字字");
    }

    #[test]
    fn sfnt_line_gap_metrics_are_parsed_and_capped() {
        let face = EmbeddedFont::from_bytes(test_sfnt_with_hhea_gap(100), "Gap")
            .expect("font with positive line gap");
        assert_eq!(face.ascent, 800);
        assert_eq!(face.descent, -200);
        assert_eq!(face.line_gap, 100);

        let negative = EmbeddedFont::from_bytes(test_sfnt_with_hhea_gap(-300), "NegativeGap")
            .expect("font with negative line gap");
        assert_eq!(negative.line_gap, 0);

        let huge = EmbeddedFont::from_bytes(test_sfnt_with_hhea_gap(i16::MAX), "HugeGap")
            .expect("font with huge line gap");
        assert_eq!(huge.line_gap, MAX_LINE_GAP_PER_MILLE);

        let typo_face = EmbeddedFont::from_bytes(
            test_sfnt_with_os2_typo_metrics(100, 4, true, 700, -200, 150),
            "TypoGap",
        )
        .expect("font using typo metrics");
        assert_eq!(typo_face.ascent, 700);
        assert_eq!(typo_face.descent, -200);
        assert_eq!(typo_face.line_gap, 150);

        let hhea_face = EmbeddedFont::from_bytes(
            test_sfnt_with_os2_typo_metrics(100, 4, false, 700, -200, 150),
            "HheaGap",
        )
        .expect("font without USE_TYPO_METRICS");
        assert_eq!(hhea_face.ascent, 800);
        assert_eq!(hhea_face.descent, -200);
        assert_eq!(hhea_face.line_gap, 100);
    }

    #[test]
    fn line_gap_changes_leading_pages_baselines_and_backgrounds() {
        let background = 0xCFE2F7;
        let settings = PrintSettings {
            line_numbers: false,
            header_left: "H".to_string(),
            footer_left: "F".to_string(),
            print_option: 0,
            ..PrintSettings::default()
        };
        let mut zero_fonts = synthetic_layout_fonts(&[('x', 500)], 700, -300);
        let zero = PageGeometry::new_with_fonts(&settings, 140, Some(&mut zero_fonts));
        assert_eq!(zero.leading, 10.0);
        assert_eq!(zero.lines_per_page, 74);

        let mut gap_fonts = synthetic_layout_fonts(&[('x', 500)], 700, -300);
        gap_fonts.embedded[0].line_gap = 100;
        let gap = PageGeometry::new_with_fonts(&settings, 140, Some(&mut gap_fonts));
        assert_eq!(gap.leading, 11.0);
        assert_eq!(gap.body_ascent, 7.0);
        assert_eq!(gap.body_descent, 3.0);
        assert_eq!(gap.lines_per_page, 67);
        // Header/footer anchors and the document area stay put; only line
        // advance and page capacity change.
        assert_eq!(gap.header_y, zero.header_y);
        assert_eq!(gap.footer_y, zero.footer_y);
        assert_eq!(gap.content_top, zero.content_top);
        assert_eq!(gap.content_bottom, zero.content_bottom);

        let spans: Vec<Vec<PrintSpan>> = (0..140)
            .map(|_| {
                vec![PrintSpan {
                    chars: 1,
                    color: None,
                    background: Some(background),
                }]
            })
            .collect();
        let context = PrintContext {
            syntax_lines: Some(&spans),
            ..PrintContext::default()
        };
        let text = vec!["x"; 140].join("\n");
        let pages = layout_pages(&text, &settings, &gap, &mut gap_fonts, Some(&spans));
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[0].len(), 67);
        assert_eq!(pages[1].len(), 67);
        assert_eq!(pages[2].len(), 6);

        let content = content_stream(&pages[0], 1, "t", &context, &settings, &gap, &mut gap_fonts);
        let s = String::from_utf8_lossy(&content);
        assert!(s.contains("1 0 0 1 50.00 792.00 Tm\n"), "{s}");
        assert!(s.contains("1 0 0 1 50.00 781.00 Tm\n"), "{s}");
        let first_rect = format!("{} 50.00 789.00 5.00 10.00 re f\n", rgb_fill(background));
        let second_rect = format!("{} 50.00 778.00 5.00 10.00 re f\n", rgb_fill(background));
        assert!(s.contains(&first_rect), "expected {first_rect:?} in {s}");
        assert!(s.contains(&second_rect), "expected {second_rect:?} in {s}");
    }

    #[test]
    fn fallback_font_layout_uses_type0_and_standard_width_metrics() {
        let settings = PrintSettings {
            line_numbers: false,
            margin_left: 150,
            margin_right: 150,
            ..PrintSettings::default()
        };
        let mut fonts = PrintFonts::default();
        let g = PageGeometry::new_with_fonts(&settings, 1, Some(&mut fonts));
        assert_eq!(g.leading, 12.0);
        assert!((g.body_ascent - 8.8).abs() < 0.001);
        assert!((g.body_descent - 1.2).abs() < 0.001);
        // 295pt line: 'W' is 9.44pt (Times AFM), so 31 fit (292.64pt).
        let ascii = "W".repeat(50);
        let pages = layout_pages(&ascii, &settings, &g, &mut fonts, None);
        assert_eq!(pages[0].len(), 2);
        assert_eq!(pages[0][0].text.chars().count(), 31);
        assert_eq!(pages[0][1].text.chars().count(), 19);
        // CJK full-width characters are 10pt each, so 29 fit.
        let cjk = "漢".repeat(30);
        let pages = layout_pages(&cjk, &settings, &g, &mut fonts, None);
        assert_eq!(pages[0].len(), 2);
        assert_eq!(pages[0][0].text.chars().count(), 29);

        // Mixed ASCII/Latin-1/CJK: 40*i (2.78pt) + 20*é (4.44pt) + 9*漢
        // (10pt) = 290pt fits; the 10th CJK character wraps.
        let mixed = format!("{}{}{}", "i".repeat(40), "é".repeat(20), "漢".repeat(10));
        let pages = layout_pages(&mixed, &settings, &g, &mut fonts, None);
        assert_eq!(pages[0].len(), 2);
        assert_eq!(
            pages[0][0].text,
            format!("{}{}{}", "i".repeat(40), "é".repeat(20), "漢".repeat(9))
        );
        assert_eq!(pages[0][1].text, "漢");
        let content = content_stream(
            &pages[0],
            1,
            "t",
            &PrintContext::default(),
            &settings,
            &g,
            &mut fonts,
        );
        let s = String::from_utf8_lossy(&content);
        assert!(s.contains(&hex_text(&pages[0][0].text)), "{s}");
        // First line starts at the top; the wrapped line is one leading below.
        assert!(s.contains("1 0 0 1 150.00 792.00 Tm\n"), "{s}");
        assert!(s.contains("1 0 0 1 150.00 780.00 Tm\n"), "{s}");

        // Missing glyphs inside an embedded font use the same fallback
        // metrics: 'W' is embedded (900), 'i' falls back to Times (278), and
        // '漢' to 1 em.
        let mut mixed_fonts = synthetic_layout_fonts(&[('W', 900)], 700, -300);
        let g_mixed = PageGeometry::new_with_fonts(&settings, 1, Some(&mut mixed_fonts));
        let text = format!("{}漢", "W".repeat(32));
        let pages = layout_pages(&text, &settings, &g_mixed, &mut mixed_fonts, None);
        assert_eq!(pages[0].len(), 2);
        assert_eq!(pages[0][0].text.chars().count(), 32);
        assert_eq!(pages[0][1].text, "漢");
        assert!((mixed_fonts.measure_body_char('W', 10.0) - 9.0).abs() < 0.001);
        assert!((mixed_fonts.measure_body_char('i', 10.0) - 2.78).abs() < 0.001);
        assert!((mixed_fonts.measure_body_char('漢', 10.0) - 10.0).abs() < 0.001);
    }

    #[test]
    fn fallback_width_metrics_cover_unicode_classes_safely() {
        assert_eq!(cjk_fallback_width_1000(' '), 250);
        assert_eq!(cjk_fallback_width_1000('i'), 278);
        assert_eq!(cjk_fallback_width_1000('W'), 944);
        assert_eq!(cjk_fallback_width_1000('é'), cjk_fallback_width_1000('e'));
        // Other Latin-1 symbols use the Times-Roman default width.
        assert_eq!(cjk_fallback_width_1000('×'), 500);
        // Latin Extended-A/B sits between narrow and full-width glyphs.
        assert_eq!(cjk_fallback_width_1000('Ā'), 600);
        assert_eq!(cjk_fallback_width_1000('ȅ'), 600);
        assert_eq!(cjk_fallback_width_1000('漢'), 1000);
        assert_eq!(cjk_fallback_width_1000('あ'), 1000);
        assert_eq!(cjk_fallback_width_1000('Ａ'), 1000);
        assert_eq!(cjk_fallback_width_1000('ｱ'), 500);
        assert_eq!(cjk_fallback_width_1000('\u{0301}'), 0);
        assert_eq!(cjk_fallback_width_1000('\u{200D}'), 0);
        assert_eq!(cjk_fallback_width_1000('\u{FE0F}'), 0);
        assert_eq!(cjk_fallback_width_1000('\u{0001}'), 0);
        for ch in [
            '\0', '\u{0001}', ' ', 'i', 'W', 'é', '×', 'Ā', 'ȅ', '漢', 'ｱ', '\u{0301}', '\u{FE0F}',
            '😀',
        ] {
            let width = cjk_fallback_width_1000(ch);
            assert!(width <= 1000, "{ch:?}: {width}");
        }
        let mut fonts = PrintFonts::default();
        for ch in ['W', 'i', 'é', '×', 'Ā', '漢', 'ｱ', '\u{0301}', '\u{FE0F}'] {
            let expected = cjk_fallback_width_1000(ch) as f32 / 1000.0 * 10.0;
            assert!((fonts.measure_body_char(ch, 10.0) - expected).abs() < 0.001);
            assert_eq!(fonts.measure_body_char(ch, -5.0), 0.0);
            assert_eq!(fonts.measure_body_char(ch, f32::NAN), 0.0);
            assert_eq!(fonts.measure_body_char(ch, f32::INFINITY), 0.0);
        }
    }

    #[test]
    fn fallback_type0_line_metrics_and_page_count() {
        let settings = PrintSettings {
            line_numbers: false,
            font_size: 11,
            ..PrintSettings::default()
        };
        let mut fonts = PrintFonts::default();
        let g = PageGeometry::new_with_fonts(&settings, 113, Some(&mut fonts));
        assert!((g.body_ascent - 9.68).abs() < 0.001);
        assert!((g.body_descent - 1.32).abs() < 0.001);
        // Type0 metrics: 11pt * (0.88 + 0.12 + 0.2) = 13.2pt leading.
        assert!((g.leading - 13.2).abs() < 0.001);
        assert_eq!(g.lines_per_page, 56);
        let text = vec!["x"; 113].join("\n");
        let pages = layout_pages(&text, &settings, &g, &mut fonts, None);
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[0].len(), 56);
        assert_eq!(pages[1].len(), 56);
        assert_eq!(pages[2].len(), 1);
        let pdf = text_to_pdf(&text, "fallback-pages", Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/Count 3"), "{s}");
        assert!(s.contains("/MediaBox [0 0 595 842]"), "{s}");
        assert!(s.contains(&hex_text("x")), "{s}");
        assert_valid_xref(&pdf);
    }

    #[test]
    fn fallback_body_metrics_prefer_readable_configured_font_metrics() {
        // A CFF-flavored font cannot be embedded as /FontFile2, but its SFNT
        // vertical metrics remain readable for layout.
        let base = test_sfnt_with_hhea_gap(100);
        let (version, tables) = parse_sfnt_tables(&base).expect("sfnt tables");
        let mut tables: Vec<([u8; 4], Vec<u8>)> = tables
            .iter()
            .map(|table| (table.tag, table.data.to_vec()))
            .collect();
        tables.push((*b"cff ", vec![0u8; 4]));
        tables.sort_by_key(|(tag, _)| *tag);
        let cff_font = build_sfnt(version, tables).expect("cff sfnt");
        assert!(EmbeddedFont::from_bytes(cff_font.clone(), "CffFont").is_none());
        let face = SfntFace::parse(&cff_font).expect("face");
        assert_eq!(scaled_font_vertical_metrics(&face), Some((800, -200, 100)));
        assert_eq!(fallback_vertical_metrics(&face), Some((0.8, 0.2, 0.1)));

        // Vertical metrics follow the same SFNT parsing rules as embedding:
        // negative line gaps clamp to 0, huge gaps clamp to 1 em, OS/2
        // USE_TYPO_METRICS values win, and faces with no vertical extent are
        // rejected so the Type0 standard metrics stay in effect.
        let negative_data = test_sfnt_with_hhea_gap(-300);
        let negative_gap = SfntFace::parse(&negative_data).expect("negative gap face");
        assert_eq!(
            fallback_vertical_metrics(&negative_gap),
            Some((0.8, 0.2, 0.0))
        );
        let huge_data = test_sfnt_with_hhea_gap(i16::MAX);
        let huge_gap = SfntFace::parse(&huge_data).expect("huge gap face");
        assert_eq!(fallback_vertical_metrics(&huge_gap), Some((0.8, 0.2, 1.0)));
        let typo_data = test_sfnt_with_os2_typo_metrics(100, 4, true, 700, -200, 150);
        let typo_face = SfntFace::parse(&typo_data).expect("typo metrics face");
        assert_eq!(
            fallback_vertical_metrics(&typo_face),
            Some((0.7, 0.2, 0.15))
        );
        let empty_data = test_sfnt_with_hhea_metrics(0, 0, 100);
        let empty = SfntFace::parse(&empty_data).expect("empty face");
        assert_eq!(fallback_vertical_metrics(&empty), None);
        let inverted_data = test_sfnt_with_hhea_metrics(-100, 100, 100);
        let inverted = SfntFace::parse(&inverted_data).expect("inverted face");
        assert_eq!(fallback_vertical_metrics(&inverted), None);

        let mut fonts = PrintFonts {
            body_fallback_metrics: Some((0.8, 0.2, 0.1)),
            ..PrintFonts::default()
        };
        assert_eq!(fonts.body_vertical_metrics(), (0.8, 0.2, 0.1));
        let settings = PrintSettings {
            line_numbers: false,
            ..PrintSettings::default()
        };
        let g = PageGeometry::new_with_fonts(&settings, 2, Some(&mut fonts));
        assert_eq!(g.body_ascent, 8.0);
        assert_eq!(g.body_descent, 2.0);
        assert_eq!(g.leading, 11.0);
        let pages = layout_pages("a\nb", &settings, &g, &mut fonts, None);
        assert_eq!(pages.len(), 1);
        let content = content_stream(
            &pages[0],
            1,
            "fallback-metrics",
            &PrintContext::default(),
            &settings,
            &g,
            &mut fonts,
        );
        let content = String::from_utf8_lossy(&content);
        assert!(content.contains("1 0 0 1 50.00 792.00 Tm\n"), "{content}");
        assert!(content.contains("1 0 0 1 50.00 781.00 Tm\n"), "{content}");

        // Invalid fallback metrics are ignored in favor of Type0 standard
        // metrics; an oversized line gap is clamped to 1 em.
        let mut invalid = PrintFonts {
            body_fallback_metrics: Some((f32::NAN, 0.2, 0.1)),
            ..PrintFonts::default()
        };
        assert_eq!(
            invalid.body_vertical_metrics(),
            (
                TYPE0_FALLBACK_ASCENT,
                TYPE0_FALLBACK_DESCENT,
                TYPE0_FALLBACK_LINE_GAP
            )
        );
        invalid.body_fallback_metrics = Some((0.8, 0.2, 5.0));
        let (ascent, descent, gap) = invalid.body_vertical_metrics();
        assert_eq!(ascent, 0.8);
        assert_eq!(descent, 0.2);
        assert_eq!(gap, 1.0);
    }

    fn find_embedding_font(required: &[char], forbidden: &[char]) -> Option<(String, Vec<u8>)> {
        let db = system_font_database();
        for info in db.faces() {
            let Some((family, _)) = info.families.first() else {
                continue;
            };
            let Some(id) = resolve_font_candidates(db, family, 0).into_iter().next() else {
                continue;
            };
            let Some(resolved) = db.face(id) else {
                continue;
            };
            let Some((data, face_index)) =
                db.with_face_data(id, |data, index| (data.to_vec(), index))
            else {
                continue;
            };
            if face_index != 0 {
                continue;
            }
            let Some(font) = EmbeddedFont::from_bytes(data, &resolved.post_script_name) else {
                continue;
            };
            let Some(face) = SfntFace::parse(&font.data) else {
                continue;
            };
            let covers = |ch: char| face.glyph_index(ch).is_some_and(|glyph| glyph != 0);
            if required.iter().all(|&ch| covers(ch)) && forbidden.iter().all(|&ch| !covers(ch)) {
                return Some((family.clone(), font.data.clone()));
            }
        }
        None
    }

    fn assert_valid_xref(pdf: &[u8]) {
        let marker = b"startxref\n";
        let pos = pdf
            .windows(marker.len())
            .rposition(|window| window == marker)
            .expect("startxref");
        let rest = &pdf[pos + marker.len()..];
        let end = rest
            .iter()
            .position(|&byte| byte == b'\n')
            .expect("offset line");
        let offset = std::str::from_utf8(&rest[..end])
            .unwrap()
            .trim()
            .parse::<usize>()
            .expect("xref offset");
        assert!(pdf[offset..].starts_with(b"xref"));
        let text = std::str::from_utf8(&pdf[offset..]).expect("xref text");
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some("xref"));
        let header = lines.next().expect("xref subsection");
        let mut fields = header.split_whitespace();
        assert_eq!(fields.next(), Some("0"));
        let count: usize = fields.next().expect("xref count").parse().expect("count");
        assert!(count > 1);
        let entries: Vec<&str> = lines.take(count).collect();
        assert_eq!(entries.len(), count);
        assert!(entries[0].starts_with("0000000000 65535 f"));
        for (index, entry) in entries.iter().enumerate().skip(1) {
            let mut fields = entry.split_whitespace();
            let object_offset: usize = fields.next().unwrap().parse().unwrap();
            assert_eq!(fields.next(), Some("00000"));
            assert_eq!(fields.next(), Some("n"));
            let prefix = format!("{index} 0 obj");
            assert!(
                pdf[object_offset..].starts_with(prefix.as_bytes()),
                "object {index} offset points to the wrong object"
            );
        }
    }

    fn os2_table(data: &[u8]) -> Option<(usize, u16)> {
        if data.len() < 12 {
            return None;
        }
        let tables = u16::from_be_bytes([data[4], data[5]]) as usize;
        for index in 0..tables {
            let record = 12 + index * 16;
            if record + 16 > data.len() {
                return None;
            }
            if &data[record..record + 4] == b"OS/2" {
                let offset =
                    u32::from_be_bytes(data[record + 8..record + 12].try_into().ok()?) as usize;
                if offset + 10 > data.len() {
                    return None;
                }
                let version = u16::from_be_bytes([data[offset], data[offset + 1]]);
                return Some((offset, version));
            }
        }
        None
    }

    fn find_embedding_font_with_os2(
        required: &[char],
        min_version: u16,
    ) -> Option<(String, Vec<u8>, usize, u16)> {
        let db = system_font_database();
        for info in db.faces() {
            let Some((family, _)) = info.families.first() else {
                continue;
            };
            for id in resolve_font_candidates(db, family, 0) {
                let Some(resolved) = db.face(id) else {
                    continue;
                };
                let Some(Some(data)) = db.with_face_data(id, |data, index| {
                    if index != 0 || data.starts_with(b"ttcf") {
                        return None;
                    }
                    Some(data.to_vec())
                }) else {
                    continue;
                };
                let Some(font) = EmbeddedFont::from_bytes(data, &resolved.post_script_name) else {
                    continue;
                };
                let Some((os2, version)) = os2_table(&font.data) else {
                    continue;
                };
                if version < min_version {
                    continue;
                }
                let Some(face) = SfntFace::parse(&font.data) else {
                    continue;
                };
                let covers = |ch: char| face.glyph_index(ch).is_some_and(|glyph| glyph != 0);
                if required.iter().all(|&ch| covers(ch)) {
                    return Some((family.clone(), font.data.clone(), os2, version));
                }
            }
        }
        None
    }

    fn test_simple_glyph(x_min: i16, y_min: i16, x_max: i16, y_max: i16) -> Vec<u8> {
        let mut glyph = Vec::new();
        glyph.extend_from_slice(&1i16.to_be_bytes());
        glyph.extend_from_slice(&x_min.to_be_bytes());
        glyph.extend_from_slice(&y_min.to_be_bytes());
        glyph.extend_from_slice(&x_max.to_be_bytes());
        glyph.extend_from_slice(&y_max.to_be_bytes());
        glyph.extend_from_slice(&3u16.to_be_bytes());
        glyph.extend_from_slice(&0u16.to_be_bytes());
        glyph.extend_from_slice(&[0x01; 4]);
        for delta in [x_min, x_max - x_min, 0, x_min - x_max] {
            glyph.extend_from_slice(&delta.to_be_bytes());
        }
        for delta in [y_min, 0, y_max - y_min, 0] {
            glyph.extend_from_slice(&delta.to_be_bytes());
        }
        glyph
    }

    fn test_large_simple_glyph(point_count: usize) -> Vec<u8> {
        let mut glyph = Vec::new();
        glyph.extend_from_slice(&1i16.to_be_bytes());
        for value in [10i16, 10, 110, 110] {
            glyph.extend_from_slice(&value.to_be_bytes());
        }
        glyph.extend_from_slice(&((point_count - 1) as u16).to_be_bytes());
        glyph.extend_from_slice(&0u16.to_be_bytes());
        glyph.resize(glyph.len() + point_count, 0x01);
        for index in 0..point_count {
            let delta = if index == 0 { 10i16 } else { 0 };
            glyph.extend_from_slice(&delta.to_be_bytes());
        }
        for index in 0..point_count {
            let delta = if index == 0 { 10i16 } else { 0 };
            glyph.extend_from_slice(&delta.to_be_bytes());
        }
        glyph
    }

    fn test_composite_glyph(components: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
        let mut glyph = Vec::new();
        glyph.extend_from_slice(&(-1i16).to_be_bytes());
        for value in [0i16, 0, 200, 200] {
            glyph.extend_from_slice(&value.to_be_bytes());
        }
        for (index, (flags, gid, extra)) in components.iter().enumerate() {
            let mut flags = *flags;
            if index + 1 < components.len() {
                flags |= 0x0020;
            }
            glyph.extend_from_slice(&flags.to_be_bytes());
            glyph.extend_from_slice(&gid.to_be_bytes());
            glyph.extend_from_slice(extra);
        }
        glyph
    }

    fn sfnt_table_data_offset(data: &[u8], tag: &[u8; 4]) -> Option<usize> {
        let count = be_u16(data, 4)? as usize;
        for index in 0..count {
            let record = 12 + index * 16;
            if data.get(record..record + 4)? == tag.as_slice() {
                return Some(be_u32(data, record + 8)? as usize);
            }
        }
        None
    }

    fn test_sfnt_with_hhea_gap(gap: i16) -> Vec<u8> {
        test_sfnt_with_hhea_metrics(800, -200, gap)
    }

    fn test_sfnt_with_hhea_metrics(ascent: i16, descent: i16, gap: i16) -> Vec<u8> {
        let mut font = build_test_sfnt(&[test_simple_glyph(0, 0, 100, 100)], false);
        let offset = sfnt_table_data_offset(&font, b"hhea").expect("hhea table");
        font[offset + 4..offset + 6].copy_from_slice(&ascent.to_be_bytes());
        font[offset + 6..offset + 8].copy_from_slice(&descent.to_be_bytes());
        font[offset + 8..offset + 10].copy_from_slice(&gap.to_be_bytes());
        font
    }

    fn test_sfnt_with_os2_typo_metrics(
        hhea_gap: i16,
        version: u16,
        use_typo_metrics: bool,
        typo_ascender: i16,
        typo_descender: i16,
        typo_line_gap: i16,
    ) -> Vec<u8> {
        let base = build_test_sfnt(&[test_simple_glyph(0, 0, 100, 100)], false);
        let (sfnt_version, tables) = parse_sfnt_tables(&base).expect("base tables");
        let mut tables: Vec<([u8; 4], Vec<u8>)> = tables
            .iter()
            .map(|table| (table.tag, table.data.to_vec()))
            .collect();
        for (tag, data) in &mut tables {
            if tag == b"hhea" {
                data[8..10].copy_from_slice(&hhea_gap.to_be_bytes());
            }
        }
        let len = match version {
            0 => 78,
            1 => 86,
            2..=4 => 96,
            5 => 100,
            _ => unreachable!("test OS/2 version"),
        };
        let mut os2 = vec![0u8; len];
        os2[0..2].copy_from_slice(&version.to_be_bytes());
        let selection = if use_typo_metrics { 1u16 << 7 } else { 0 };
        os2[62..64].copy_from_slice(&selection.to_be_bytes());
        os2[68..70].copy_from_slice(&typo_ascender.to_be_bytes());
        os2[70..72].copy_from_slice(&typo_descender.to_be_bytes());
        os2[72..74].copy_from_slice(&typo_line_gap.to_be_bytes());
        os2[74..76].copy_from_slice(&800i16.to_be_bytes());
        os2[76..78].copy_from_slice(&200i16.to_be_bytes());
        if len >= 96 {
            os2[88..90].copy_from_slice(&700i16.to_be_bytes());
        }
        tables.push((*b"OS/2", os2));
        tables.sort_by_key(|(tag, _)| *tag);
        build_sfnt(sfnt_version, tables).expect("sfnt with OS/2")
    }

    fn build_test_sfnt(glyphs: &[Vec<u8>], with_post: bool) -> Vec<u8> {
        let num_glyphs = glyphs.len();
        let mut glyf = Vec::new();
        let mut offsets = Vec::new();
        for glyph in glyphs {
            offsets.push(glyf.len() as u32);
            glyf.extend_from_slice(glyph);
            while glyf.len() % 4 != 0 {
                glyf.push(0);
            }
        }
        offsets.push(glyf.len() as u32);
        let long_loca = glyf.len() > 0x1FFFE;
        let mut loca = Vec::new();
        if long_loca {
            for offset in &offsets {
                loca.extend_from_slice(&offset.to_be_bytes());
            }
        } else {
            for offset in &offsets {
                loca.extend_from_slice(&((offset / 2) as u16).to_be_bytes());
            }
        }
        let mut head = vec![0u8; 54];
        head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        head[40..42].copy_from_slice(&200i16.to_be_bytes());
        head[42..44].copy_from_slice(&200i16.to_be_bytes());
        let loca_format: u16 = if long_loca { 1 } else { 0 };
        head[50..52].copy_from_slice(&loca_format.to_be_bytes());
        let mut hhea = vec![0u8; 36];
        hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
        hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
        hhea[34..36].copy_from_slice(&(num_glyphs as u16).to_be_bytes());
        let mut maxp = vec![0u8; 32];
        maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        maxp[4..6].copy_from_slice(&(num_glyphs as u16).to_be_bytes());
        let mut hmtx = Vec::new();
        for gid in 0..num_glyphs {
            hmtx.extend_from_slice(&(500u16 + gid as u16).to_be_bytes());
            hmtx.extend_from_slice(&0i16.to_be_bytes());
        }
        let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
            (*b"glyf", glyf),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"loca", loca),
            (*b"maxp", maxp),
        ];
        if with_post {
            let mut post = vec![0u8; 64];
            post[0..4].copy_from_slice(&0x0002_0000u32.to_be_bytes());
            tables.push((*b"post", post));
        }
        build_sfnt(0x0001_0000, tables).expect("test sfnt")
    }

    fn test_cmap_table(mappings: &[(char, u16)]) -> Vec<u8> {
        let mut groups: Vec<(u32, u32, u16)> = mappings
            .iter()
            .map(|&(ch, gid)| (ch as u32, ch as u32, gid))
            .collect();
        groups.sort_unstable();
        let length = 16 + groups.len() * 12;
        let mut cmap = Vec::new();
        cmap.extend_from_slice(&0u16.to_be_bytes());
        cmap.extend_from_slice(&1u16.to_be_bytes());
        cmap.extend_from_slice(&3u16.to_be_bytes());
        cmap.extend_from_slice(&10u16.to_be_bytes());
        cmap.extend_from_slice(&12u32.to_be_bytes());
        cmap.extend_from_slice(&12u16.to_be_bytes());
        cmap.extend_from_slice(&0u16.to_be_bytes());
        cmap.extend_from_slice(&(length as u32).to_be_bytes());
        cmap.extend_from_slice(&0u32.to_be_bytes());
        cmap.extend_from_slice(&(groups.len() as u32).to_be_bytes());
        for (start, end, gid) in groups {
            cmap.extend_from_slice(&start.to_be_bytes());
            cmap.extend_from_slice(&end.to_be_bytes());
            cmap.extend_from_slice(&u32::from(gid).to_be_bytes());
        }
        cmap
    }

    fn test_name_table(postscript: &str) -> Vec<u8> {
        let units: Vec<u16> = postscript.encode_utf16().collect();
        let mut name = Vec::new();
        name.extend_from_slice(&0u16.to_be_bytes());
        name.extend_from_slice(&1u16.to_be_bytes());
        name.extend_from_slice(&18u16.to_be_bytes());
        name.extend_from_slice(&3u16.to_be_bytes());
        name.extend_from_slice(&1u16.to_be_bytes());
        name.extend_from_slice(&0x0409u16.to_be_bytes());
        name.extend_from_slice(&6u16.to_be_bytes());
        name.extend_from_slice(&((units.len() * 2) as u16).to_be_bytes());
        name.extend_from_slice(&0u16.to_be_bytes());
        for unit in units {
            name.extend_from_slice(&unit.to_be_bytes());
        }
        name
    }

    fn test_sfnt_with_extra_tables(glyphs: &[Vec<u8>], extra: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
        let base = build_test_sfnt(glyphs, true);
        let (version, tables) = parse_sfnt_tables(&base).expect("base tables");
        let mut owned: Vec<([u8; 4], Vec<u8>)> = tables
            .iter()
            .map(|table| (table.tag, table.data.to_vec()))
            .collect();
        owned.extend(extra);
        build_standalone_sfnt(version, owned).expect("sfnt with extra tables")
    }

    fn test_cff_dict_int(value: i32) -> Vec<u8> {
        let mut out = vec![29u8];
        out.extend_from_slice(&value.to_be_bytes());
        out
    }

    fn test_cff_index(items: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(items.len() as u16).to_be_bytes());
        if items.is_empty() {
            return out;
        }
        let data_len: usize = items.iter().map(Vec::len).sum();
        let last_offset = 1usize.checked_add(data_len).expect("index size");
        let offset_size = if last_offset <= 0xFF {
            1usize
        } else if last_offset <= 0xFFFF {
            2
        } else if last_offset <= 0xFF_FFFF {
            3
        } else {
            4
        };
        out.push(offset_size as u8);
        let write_offset = |out: &mut Vec<u8>, value: usize| {
            let bytes = (value as u32).to_be_bytes();
            out.extend_from_slice(&bytes[4 - offset_size..]);
        };
        let mut offset = 1usize;
        write_offset(&mut out, offset);
        for item in items {
            offset += item.len();
            write_offset(&mut out, offset);
        }
        for item in items {
            out.extend_from_slice(item);
        }
        out
    }

    fn test_cff_charstring(width: u16) -> Vec<u8> {
        let mut out = vec![28u8];
        out.extend_from_slice(&(width as i16).to_be_bytes());
        out.push(14);
        out
    }

    #[derive(Clone, Default)]
    struct TestCffOptions {
        charset_format: u8,
        fd_select_format: u8,
        fd_values: Vec<u8>,
        strings: Option<Vec<Vec<u8>>>,
        supplement: i32,
        charset_offset_override: Option<usize>,
        charstrings_offset_override: Option<usize>,
        fd_array_offset_override: Option<usize>,
        fd_select_offset_override: Option<usize>,
        ros_sids: Option<(u16, u16)>,
        private_override: Option<(i32, i32)>,
        private_bytes: Option<Vec<u8>>,
        fd_private_override: Option<(i32, i32)>,
        fd_dicts_override: Option<Vec<Vec<u8>>>,
        charstrings_override: Option<Vec<Vec<u8>>>,
        local_subrs: Option<Vec<Vec<u8>>>,
        global_subrs: Option<Vec<Vec<u8>>>,
    }

    fn test_cff_charset(cids: &[u16], format: u8) -> Vec<u8> {
        let mut out = vec![format];
        match format {
            0 => {
                for &cid in &cids[1..] {
                    out.extend_from_slice(&cid.to_be_bytes());
                }
            }
            1 => {
                let mut index = 1;
                while index < cids.len() {
                    let first = cids[index];
                    let mut left = 0usize;
                    while index + 1 + left < cids.len()
                        && usize::from(cids[index + 1 + left]) == usize::from(first) + 1 + left
                    {
                        left += 1;
                    }
                    assert!(left <= usize::from(u8::MAX));
                    out.extend_from_slice(&first.to_be_bytes());
                    out.push(left as u8);
                    index += 1 + left;
                }
            }
            2 => {
                let mut index = 1;
                while index < cids.len() {
                    let first = cids[index];
                    let mut left = 0usize;
                    while index + 1 + left < cids.len()
                        && usize::from(cids[index + 1 + left]) == usize::from(first) + 1 + left
                    {
                        left += 1;
                    }
                    assert!(left <= usize::from(u16::MAX));
                    out.extend_from_slice(&first.to_be_bytes());
                    out.extend_from_slice(&(left as u16).to_be_bytes());
                    index += 1 + left;
                }
            }
            _ => {}
        }
        out
    }

    fn test_cff_fd_select(glyph_count: usize, format: u8, fd_values: &[u8]) -> Vec<u8> {
        assert_eq!(fd_values.len(), glyph_count);
        match format {
            0 => {
                let mut out = vec![0u8];
                out.extend_from_slice(fd_values);
                out
            }
            3 => {
                let mut ranges: Vec<(u16, u8)> = Vec::new();
                for (glyph, &fd) in fd_values.iter().enumerate() {
                    if ranges.last().is_none_or(|&(_, previous)| previous != fd) {
                        ranges.push((glyph as u16, fd));
                    }
                }
                let mut out = vec![3u8];
                out.extend_from_slice(&(ranges.len() as u16).to_be_bytes());
                for (first, fd) in ranges {
                    out.extend_from_slice(&first.to_be_bytes());
                    out.push(fd);
                }
                out.extend_from_slice(&(glyph_count as u16).to_be_bytes());
                out
            }
            _ => vec![format],
        }
    }

    fn test_cff_top_dict(
        charset_offset: usize,
        charstrings_offset: usize,
        private: Option<(i32, i32)>,
        cid: Option<(u16, u16, i32, usize, usize)>,
    ) -> Vec<u8> {
        let mut dict = Vec::new();
        dict.extend_from_slice(&test_cff_dict_int(charset_offset as i32));
        dict.push(15);
        if let Some((size, offset)) = private {
            dict.extend_from_slice(&test_cff_dict_int(size));
            dict.extend_from_slice(&test_cff_dict_int(offset));
            dict.push(18);
        }
        dict.extend_from_slice(&test_cff_dict_int(charstrings_offset as i32));
        dict.push(17);
        if let Some((registry, ordering, supplement, fd_array_offset, fd_select_offset)) = cid {
            dict.extend_from_slice(&test_cff_dict_int(i32::from(registry)));
            dict.extend_from_slice(&test_cff_dict_int(i32::from(ordering)));
            dict.extend_from_slice(&test_cff_dict_int(supplement));
            dict.extend_from_slice(&[12, 30]);
            dict.extend_from_slice(&test_cff_dict_int(fd_array_offset as i32));
            dict.extend_from_slice(&[12, 36]);
            dict.extend_from_slice(&test_cff_dict_int(fd_select_offset as i32));
            dict.extend_from_slice(&[12, 37]);
        }
        dict
    }

    fn test_cff1_table_with(
        glyph_count: usize,
        cid_keyed: bool,
        cids: &[u16],
        options: TestCffOptions,
    ) -> Vec<u8> {
        assert!(glyph_count >= 1);
        let header = vec![1u8, 0, 4, 1];
        let name_index = test_cff_index(&[b"TestCff".to_vec()]);
        let strings: Vec<Vec<u8>> = options.strings.clone().unwrap_or_else(|| {
            if cid_keyed {
                vec![b"Adobe".to_vec(), b"Identity".to_vec()]
            } else {
                Vec::new()
            }
        });
        let string_index = test_cff_index(&strings);
        let global_subrs = match &options.global_subrs {
            Some(items) => test_cff_index(items),
            None => vec![0u8, 0],
        };
        let charstrings: Vec<Vec<u8>> =
            if let Some(override_charstrings) = options.charstrings_override.clone() {
                assert_eq!(override_charstrings.len(), glyph_count);
                override_charstrings
            } else {
                (0..glyph_count)
                    .map(|gid| test_cff_charstring(500 + gid as u16))
                    .collect()
            };
        let charstrings_index = test_cff_index(&charstrings);
        let charset_cids: Vec<u16> = if cid_keyed {
            assert_eq!(cids.len(), glyph_count);
            cids.to_vec()
        } else {
            (0..glyph_count as u16).collect()
        };
        let charset = test_cff_charset(&charset_cids, options.charset_format);
        let local_subrs = options
            .local_subrs
            .as_ref()
            .map(|items| test_cff_index(items))
            .unwrap_or_default();
        let private = if let Some(bytes) = options.private_bytes.clone() {
            assert!(options.local_subrs.is_none());
            bytes
        } else {
            let mut private = Vec::new();
            private.extend_from_slice(&test_cff_dict_int(500));
            private.push(20);
            private.extend_from_slice(&test_cff_dict_int(0));
            private.push(21);
            if options.local_subrs.is_some() {
                // Place the Local Subrs INDEX immediately after the Private DICT.
                let final_len = private.len() + 6;
                private.extend_from_slice(&test_cff_dict_int(final_len as i32));
                private.push(19);
            }
            private
        };
        let (ros_registry, ros_ordering) = options.ros_sids.unwrap_or((391, 392));
        let top_placeholder = if cid_keyed {
            test_cff_top_dict(
                0,
                0,
                None,
                Some((ros_registry, ros_ordering, options.supplement, 0, 0)),
            )
        } else {
            test_cff_top_dict(0, 0, Some((private.len() as i32, 0)), None)
        };
        let top_index_placeholder = test_cff_index(std::slice::from_ref(&top_placeholder));
        let prefix_len = header.len()
            + name_index.len()
            + top_index_placeholder.len()
            + string_index.len()
            + global_subrs.len();
        let charset_offset = prefix_len;
        let charstrings_offset = charset_offset + charset.len();
        let private_offset = charstrings_offset + charstrings_index.len();
        let fd_values = if options.fd_values.is_empty() {
            vec![0u8; glyph_count]
        } else {
            assert_eq!(options.fd_values.len(), glyph_count);
            options.fd_values.clone()
        };
        let fd_count = fd_values.iter().copied().max().unwrap_or(0) as usize + 1;
        let mut fd_array = Vec::new();
        let mut fd_select = Vec::new();
        let mut fd_array_offset = 0usize;
        let mut fd_select_offset = 0usize;
        if cid_keyed {
            let (fd_private_size, fd_private_offset) = options
                .fd_private_override
                .unwrap_or((private.len() as i32, private_offset as i32));
            let font_dicts: Vec<Vec<u8>> = if let Some(override_dicts) = &options.fd_dicts_override
            {
                assert_eq!(override_dicts.len(), fd_count);
                override_dicts.clone()
            } else {
                let mut font_dicts = Vec::with_capacity(fd_count);
                for _ in 0..fd_count {
                    let mut font_dict = Vec::new();
                    font_dict.extend_from_slice(&test_cff_dict_int(fd_private_size));
                    font_dict.extend_from_slice(&test_cff_dict_int(fd_private_offset));
                    font_dict.push(18);
                    font_dicts.push(font_dict);
                }
                font_dicts
            };
            fd_array = test_cff_index(&font_dicts);
            fd_array_offset = private_offset + private.len() + local_subrs.len();
            fd_select_offset = fd_array_offset + fd_array.len();
            fd_select = test_cff_fd_select(glyph_count, options.fd_select_format, &fd_values);
        }
        let top_charset_offset = options.charset_offset_override.unwrap_or(charset_offset);
        let top_charstrings_offset = options
            .charstrings_offset_override
            .unwrap_or(charstrings_offset);
        let top_fd_array_offset = options.fd_array_offset_override.unwrap_or(fd_array_offset);
        let top_fd_select_offset = options
            .fd_select_offset_override
            .unwrap_or(fd_select_offset);
        for offset in [
            top_charset_offset,
            top_charstrings_offset,
            top_fd_array_offset,
            top_fd_select_offset,
        ] {
            assert!(offset <= i32::MAX as usize);
        }
        let top = if cid_keyed {
            test_cff_top_dict(
                top_charset_offset,
                top_charstrings_offset,
                None,
                Some((
                    ros_registry,
                    ros_ordering,
                    options.supplement,
                    top_fd_array_offset,
                    top_fd_select_offset,
                )),
            )
        } else {
            let top_private = options
                .private_override
                .unwrap_or((private.len() as i32, private_offset as i32));
            test_cff_top_dict(
                top_charset_offset,
                top_charstrings_offset,
                Some(top_private),
                None,
            )
        };
        assert_eq!(top.len(), top_placeholder.len());
        let top_index = test_cff_index(&[top]);
        assert_eq!(top_index.len(), top_index_placeholder.len());
        let mut out = Vec::new();
        out.extend_from_slice(&header);
        out.extend_from_slice(&name_index);
        out.extend_from_slice(&top_index);
        out.extend_from_slice(&string_index);
        out.extend_from_slice(&global_subrs);
        out.extend_from_slice(&charset);
        out.extend_from_slice(&charstrings_index);
        out.extend_from_slice(&private);
        out.extend_from_slice(&local_subrs);
        out.extend_from_slice(&fd_array);
        out.extend_from_slice(&fd_select);
        out
    }

    fn test_cff1_table(glyph_count: usize, cid_keyed: bool, cids: &[u16]) -> Vec<u8> {
        test_cff1_table_with(glyph_count, cid_keyed, cids, TestCffOptions::default())
    }

    fn test_sfnt_with_cff(
        postscript: &str,
        cff: Vec<u8>,
        mappings: &[(char, u16)],
        glyph_count: usize,
        sfnt_version: u32,
    ) -> Vec<u8> {
        let glyphs: Vec<Vec<u8>> = (0..glyph_count)
            .map(|_| test_simple_glyph(0, 0, 100, 100))
            .collect();
        let base = build_test_sfnt(&glyphs, true);
        let (_, tables) = parse_sfnt_tables(&base).expect("base tables");
        let mut owned: Vec<([u8; 4], Vec<u8>)> = tables
            .iter()
            .filter(|table| table.tag != *b"glyf" && table.tag != *b"loca")
            .map(|table| (table.tag, table.data.to_vec()))
            .collect();
        owned.push((*b"cff ", cff));
        owned.push((*b"cmap", test_cmap_table(mappings)));
        owned.push((*b"name", test_name_table(postscript)));
        build_standalone_sfnt(sfnt_version, owned).expect("cff sfnt")
    }

    fn test_sfnt_with_fs_type(fs_type: u16) -> Vec<u8> {
        let base = test_sfnt_with_os2_typo_metrics(0, 4, false, 800, -200, 0);
        let (version, tables) = parse_sfnt_tables(&base).expect("base tables");
        let mut owned: Vec<([u8; 4], Vec<u8>)> = tables
            .iter()
            .map(|table| (table.tag, table.data.to_vec()))
            .collect();
        for (tag, data) in &mut owned {
            if tag == b"OS/2" {
                data[8..10].copy_from_slice(&fs_type.to_be_bytes());
            }
        }
        build_standalone_sfnt(version, owned).expect("sfnt with fsType")
    }

    fn test_add_os2_fs_type(data: &[u8], fs_type: u16) -> Vec<u8> {
        let (version, tables) = parse_sfnt_tables(data).expect("sfnt tables");
        let mut owned: Vec<([u8; 4], Vec<u8>)> = tables
            .iter()
            .filter(|table| &table.tag != b"OS/2")
            .map(|table| (table.tag, table.data.to_vec()))
            .collect();
        let os2_source = test_sfnt_with_os2_typo_metrics(0, 4, false, 800, -200, 0);
        let (_, os2_tables) = parse_sfnt_tables(&os2_source).expect("OS/2 source tables");
        let mut os2 = os2_tables
            .iter()
            .find(|table| &table.tag == b"OS/2")
            .expect("OS/2 table")
            .data
            .to_vec();
        os2[8..10].copy_from_slice(&fs_type.to_be_bytes());
        owned.push((*b"OS/2", os2));
        build_standalone_sfnt(version, owned).expect("sfnt with fsType")
    }

    fn test_sfnt_with_os2_table(os2: &[u8]) -> Vec<u8> {
        let source = test_sfnt_with_os2_typo_metrics(0, 0, false, 800, -200, 0);
        let (version, tables) = parse_sfnt_tables(&source).expect("OS/2 source tables");
        let mut owned: Vec<([u8; 4], Vec<u8>)> = tables
            .iter()
            .map(|table| (table.tag, table.data.to_vec()))
            .collect();
        for (tag, data) in &mut owned {
            if tag == b"OS/2" {
                *data = os2.to_vec();
            }
        }
        build_standalone_sfnt(version, owned).expect("sfnt with custom OS/2")
    }

    fn test_os2_table_bytes(data: &[u8]) -> Vec<u8> {
        let (_, tables) = parse_sfnt_tables(data).expect("sfnt tables");
        tables
            .iter()
            .find(|table| &table.tag == b"OS/2")
            .expect("OS/2 table")
            .data
            .to_vec()
    }

    fn test_used_font_columns(font: &mut EmbeddedFont, gid: u16, ch: char) {
        font.usage.widths.insert(gid, 500);
        font.usage.unicode.insert(gid, ch);
    }

    /// Build a TrueType Collection v1.0 containing the given standalone SFNT
    /// faces, rewriting table offsets to absolute collection offsets.
    fn build_test_ttc(faces: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"ttcf");
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&(faces.len() as u32).to_be_bytes());
        let offsets_start = out.len();
        out.resize(offsets_start + faces.len() * 4, 0);
        for (face_index, face) in faces.iter().enumerate() {
            while out.len() % 4 != 0 {
                out.push(0);
            }
            let face_offset = out.len() as u32;
            out[offsets_start + face_index * 4..offsets_start + face_index * 4 + 4]
                .copy_from_slice(&face_offset.to_be_bytes());
            out.extend_from_slice(&face[..12]);
            let count = be_u16(face, 4).expect("table count") as usize;
            let records_start = out.len();
            out.resize(records_start + count * 16, 0);
            for index in 0..count {
                let record = 12 + index * 16;
                let tag = &face[record..record + 4];
                let checksum = &face[record + 4..record + 8];
                let table_offset = be_u32(face, record + 8).expect("table offset") as usize;
                let length = be_u32(face, record + 12).expect("table length") as usize;
                while out.len() % 4 != 0 {
                    out.push(0);
                }
                let absolute_offset = out.len() as u32;
                out.extend_from_slice(&face[table_offset..table_offset + length]);
                let dest = records_start + index * 16;
                out[dest..dest + 4].copy_from_slice(tag);
                out[dest + 4..dest + 8].copy_from_slice(checksum);
                out[dest + 8..dest + 12].copy_from_slice(&absolute_offset.to_be_bytes());
                out[dest + 12..dest + 16].copy_from_slice(&(length as u32).to_be_bytes());
            }
        }
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out
    }

    fn assert_valid_sfnt_structure(data: &[u8]) {
        assert_eq!(data.len() % 4, 0);
        assert_eq!(sfnt_checksum(data), 0xB1B0_AFBA);
        let count = be_u16(data, 4).expect("table count") as usize;
        let mut tags = Vec::with_capacity(count);
        for index in 0..count {
            let record = 12 + index * 16;
            let tag: [u8; 4] = data[record..record + 4].try_into().expect("tag");
            let stored = be_u32(data, record + 4).expect("checksum");
            let offset = be_u32(data, record + 8).expect("offset") as usize;
            let length = be_u32(data, record + 12).expect("length") as usize;
            assert_eq!(offset % 4, 0, "table {tag:?} alignment");
            let mut table = data[offset..offset + length].to_vec();
            if &tag == b"head" {
                table[8..12].fill(0);
            }
            assert_eq!(
                sfnt_checksum(&table),
                stored,
                "table {} checksum",
                String::from_utf8_lossy(&tag)
            );
            tags.push(tag);
        }
        assert!(tags.windows(2).all(|pair| pair[0] < pair[1]), "tags sorted");
    }

    fn test_embedded_font(data: Vec<u8>, used_gids: impl IntoIterator<Item = u16>) -> EmbeddedFont {
        let mut widths = BTreeMap::new();
        for gid in used_gids {
            widths.insert(gid, 500u16);
        }
        EmbeddedFont {
            base_name: "SynthFont".to_string(),
            data,
            units_per_em: 1000.0,
            ascent: 800,
            descent: -200,
            line_gap: 0,
            cap_height: 700,
            italic_angle: 0.0,
            bbox: [0, 0, 200, 200],
            flags: 4,
            glyphs: HashMap::new(),
            usage: EmbeddedFontUsage {
                widths,
                unicode: BTreeMap::new(),
            },
            cff: None,
            no_subsetting: false,
        }
    }

    #[test]
    fn rejects_restricted_bitmap_only_and_malformed_os2_flags() {
        let Some((family, data, os2, _version)) = find_embedding_font_with_os2(&['A'], 2) else {
            return;
        };
        assert!(EmbeddedFont::from_bytes(data.clone(), &family).is_some());

        let mut restricted = data.clone();
        restricted[os2 + 8..os2 + 10].copy_from_slice(&0x0002u16.to_be_bytes());
        assert!(EmbeddedFont::from_bytes(restricted, &family).is_none());

        let mut bitmap_only = data.clone();
        bitmap_only[os2 + 8..os2 + 10].copy_from_slice(&0x0200u16.to_be_bytes());
        assert!(EmbeddedFont::from_bytes(bitmap_only, &family).is_none());

        let mut malformed = data;
        malformed[os2..os2 + 2].copy_from_slice(&3u16.to_be_bytes());
        malformed[os2 + 8..os2 + 10].copy_from_slice(&0x0001u16.to_be_bytes());
        assert!(EmbeddedFont::from_bytes(malformed, &family).is_none());

        // No subsetting alone still allows embedding; restricted + no
        // subsetting remains rejected.
        let no_subset = test_sfnt_with_fs_type(0x0100);
        assert!(SfntFace::parse(&no_subset).expect("face").no_subsetting());
        assert!(EmbeddedFont::from_bytes(no_subset, "NoSubset").is_some());
        assert!(EmbeddedFont::from_bytes(test_sfnt_with_fs_type(0x0102), "Restricted").is_none());
    }

    #[test]
    fn composite_glyph_components_are_included() {
        let mut glyf = Vec::new();
        // Glyph 0: simple dummy.
        glyf.extend_from_slice(&1i16.to_be_bytes());
        glyf.extend_from_slice(&[0u8; 8]);
        let end0 = glyf.len();
        // Glyph 1: composite referencing 2 (word args) and 3 (2x2 transform).
        glyf.extend_from_slice(&(-1i16).to_be_bytes());
        glyf.extend_from_slice(&[0u8; 8]);
        glyf.extend_from_slice(&0x0021u16.to_be_bytes());
        glyf.extend_from_slice(&2u16.to_be_bytes());
        glyf.extend_from_slice(&[0u8; 4]);
        glyf.extend_from_slice(&0x0080u16.to_be_bytes());
        glyf.extend_from_slice(&3u16.to_be_bytes());
        glyf.extend_from_slice(&[0u8; 2]);
        glyf.extend_from_slice(&[0u8; 8]);
        let end1 = glyf.len();
        // Glyph 2: composite recursively referencing 4 with a scale.
        glyf.extend_from_slice(&(-1i16).to_be_bytes());
        glyf.extend_from_slice(&[0u8; 8]);
        glyf.extend_from_slice(&0x0009u16.to_be_bytes());
        glyf.extend_from_slice(&4u16.to_be_bytes());
        glyf.extend_from_slice(&[0u8; 4]);
        glyf.extend_from_slice(&[0u8; 2]);
        let end2 = glyf.len();
        // Glyph 3 and 4: simple dummies.
        glyf.extend_from_slice(&0i16.to_be_bytes());
        glyf.extend_from_slice(&[0u8; 8]);
        let end3 = glyf.len();
        glyf.extend_from_slice(&0i16.to_be_bytes());
        glyf.extend_from_slice(&[0u8; 8]);
        let end4 = glyf.len();
        let offsets = vec![0, end0, end1, end2, end3, end4];
        let requested = BTreeSet::from([1u16]);
        let used = collect_used_glyphs(5, &offsets, &glyf, &requested).expect("collect");
        assert_eq!(used.into_iter().collect::<Vec<_>>(), vec![0, 1, 2, 3, 4]);

        let glyphs = vec![
            test_simple_glyph(0, 0, 100, 100),
            test_composite_glyph(&[
                (0x0001, 2, vec![0, 0, 0, 0]),
                (0x0080, 3, vec![0, 0, 0x40, 0x00, 0, 0, 0, 0, 0x40, 0x00]),
            ]),
            test_composite_glyph(&[(0x0009, 4, vec![0, 0, 0, 0, 0x40, 0x00])]),
            test_simple_glyph(20, 20, 120, 120),
            test_simple_glyph(40, 40, 140, 140),
            test_simple_glyph(60, 60, 160, 160),
        ];
        let font = build_test_sfnt(&glyphs, true);
        let subset = subset_truetype_font(&font, &requested).expect("subset");
        assert!(subset.len() < font.len());
        assert_valid_sfnt_structure(&subset);
        let original_face = SfntFace::parse(&font).expect("original face");
        let subset_face = SfntFace::parse(&subset).expect("subset face");
        assert_eq!(subset_face.number_of_glyphs(), 6);
        for gid in 0..5u16 {
            assert_eq!(
                subset_face.glyph_bounding_box(gid),
                original_face.glyph_bounding_box(gid),
                "glyph {gid} outline changed"
            );
            assert_eq!(
                subset_face.glyph_hor_advance(gid),
                original_face.glyph_hor_advance(gid),
                "glyph {gid} advance changed"
            );
        }
        assert!(subset_face.glyph_bounding_box(5).is_none());
        let (_, tables) = parse_sfnt_tables(&subset).expect("subset tables");
        let post = tables
            .iter()
            .find(|table| &table.tag == b"post")
            .expect("post table");
        assert_eq!(post.data.len(), 32);
        assert_eq!(be_u32(post.data, 0), Some(0x0003_0000));
    }

    #[test]
    fn subset_truetype_font_keeps_used_glyphs_and_shrinks() {
        let Some((family, data)) = find_embedding_font(&['A', 'B'], &[]) else {
            return;
        };
        let face = SfntFace::parse(&data).unwrap();
        let mut gids = BTreeSet::new();
        for ch in ['A', 'B'] {
            let gid = face.glyph_index(ch).expect("required glyph");
            gids.insert(gid);
        }
        let Some(subset) = subset_truetype_font(&data, &gids) else {
            return;
        };
        assert!(
            subset.len() < data.len(),
            "{family}: {} >= {}",
            subset.len(),
            data.len()
        );
        assert_valid_sfnt_structure(&subset);
        let sub = SfntFace::parse(&subset).expect("valid subset");
        assert_eq!(sub.number_of_glyphs(), face.number_of_glyphs());
        for ch in ['A', 'B'] {
            let gid = face.glyph_index(ch).unwrap();
            assert_eq!(sub.glyph_index(ch), Some(gid), "{family}");
            assert_eq!(
                sub.glyph_hor_advance(gid),
                face.glyph_hor_advance(gid),
                "{family}"
            );
            assert_eq!(
                sub.glyph_bounding_box(gid),
                face.glyph_bounding_box(gid),
                "{family}"
            );
        }
        let tag = subset_font_tag(&family, &gids);
        assert_eq!(tag.len(), 6);
        assert!(tag.bytes().all(|byte| byte.is_ascii_uppercase()));
        let mut checked_unused = 0;
        for ch in ['C', 'D', 'E', 'Z', '0', 'Ж', 'Ω', '漢'] {
            if let Some(gid) = face.glyph_index(ch)
                && !gids.contains(&gid)
                && face.glyph_bounding_box(gid).is_some()
            {
                assert!(
                    sub.glyph_bounding_box(gid).is_none(),
                    "unused glyph for {ch} should be emptied in {family}"
                );
                checked_unused += 1;
            }
        }
        assert!(
            checked_unused > 0,
            "{family}: no unused non-empty glyph sampled"
        );
    }

    #[test]
    fn subset_truetype_font_uses_long_loca_for_large_glyf() {
        let glyphs = vec![
            test_simple_glyph(0, 0, 100, 100),
            test_large_simple_glyph(30_000),
            test_simple_glyph(50, 50, 150, 150),
        ];
        let font = build_test_sfnt(&glyphs, true);
        assert!(font.len() > 0x1FFFE);
        let requested = BTreeSet::from([0u16, 1]);
        let subset = subset_truetype_font(&font, &requested).expect("subset");
        assert!(subset.len() < font.len());
        assert!(subset.len() > 0x1FFFE);
        assert_valid_sfnt_structure(&subset);
        let (_, tables) = parse_sfnt_tables(&subset).expect("subset tables");
        let head = tables
            .iter()
            .find(|table| &table.tag == b"head")
            .expect("head table");
        let loca = tables
            .iter()
            .find(|table| &table.tag == b"loca")
            .expect("loca table");
        assert_eq!(be_u16(head.data, 50), Some(1));
        assert_eq!(loca.data.len(), 4 * 4);
        let original_face = SfntFace::parse(&font).expect("original face");
        let subset_face = SfntFace::parse(&subset).expect("subset face");
        assert_eq!(subset_face.number_of_glyphs(), 3);
        for gid in [0u16, 1] {
            assert_eq!(
                subset_face.glyph_bounding_box(gid),
                original_face.glyph_bounding_box(gid),
                "glyph {gid} outline changed"
            );
        }
        assert!(subset_face.glyph_bounding_box(2).is_none());
    }

    #[test]
    fn subset_truetype_font_returns_none_when_not_smaller() {
        let glyphs = vec![
            test_simple_glyph(0, 0, 100, 100),
            test_simple_glyph(20, 20, 120, 120),
        ];
        let font = build_test_sfnt(&glyphs, false);
        let requested = BTreeSet::from([0u16, 1]);
        assert!(subset_truetype_font(&font, &requested).is_none());
    }

    #[test]
    fn emit_embedded_font_tags_subset_and_falls_back_to_full_font() {
        let glyphs = vec![
            test_simple_glyph(0, 0, 100, 100),
            test_simple_glyph(20, 20, 120, 120),
            test_simple_glyph(40, 40, 140, 140),
        ];
        let font_data = build_test_sfnt(&glyphs, false);
        let used = BTreeSet::from([1u16]);
        let subset_font = test_embedded_font(font_data.clone(), [1u16]);
        let subset_expected = subset_truetype_font(&font_data, &used).expect("subset");
        let mut doc = PdfDocument::new();
        emit_embedded_font(&mut doc, &subset_font);
        let pdf = doc.finish("subset");
        let s = String::from_utf8_lossy(&pdf);
        let tag = subset_font_tag("SynthFont", &used);
        assert!(s.contains(&format!("/BaseFont /{tag}+SynthFont")));
        assert!(s.contains(&format!("/FontName /{tag}+SynthFont")));
        assert!(s.contains(&format!("/Length1 {}", subset_expected.len())));
        assert!(!s.contains(&format!("/Length1 {}", font_data.len())));

        let full_font = test_embedded_font(font_data.clone(), [0u16, 1, 2]);
        let mut doc = PdfDocument::new();
        emit_embedded_font(&mut doc, &full_font);
        let pdf = doc.finish("full");
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/BaseFont /SynthFont "));
        assert!(s.contains("/FontName /SynthFont "));
        assert!(
            !s.lines()
                .any(|line| line.contains("/BaseFont /") && line.contains('+'))
        );
        assert!(s.contains(&format!("/Length1 {}", font_data.len())));
    }

    #[test]
    fn os2_no_subsetting_embeds_full_font_without_subset_tag() {
        let glyphs = vec![
            test_simple_glyph(0, 0, 100, 100),
            test_simple_glyph(20, 20, 120, 120),
            test_simple_glyph(40, 40, 140, 140),
            test_simple_glyph(60, 60, 160, 160),
        ];
        let extra = || {
            vec![
                (*b"cmap", test_cmap_table(&[('A', 1), ('B', 2), ('C', 3)])),
                (*b"name", test_name_table("NoSubsetFont")),
            ]
        };
        let normal_data =
            test_add_os2_fs_type(&test_sfnt_with_extra_tables(&glyphs, extra()), 0x0000);
        let no_subset_data =
            test_add_os2_fs_type(&test_sfnt_with_extra_tables(&glyphs, extra()), 0x0100);
        assert!(
            !SfntFace::parse(&normal_data)
                .expect("normal face")
                .no_subsetting()
        );
        assert!(
            SfntFace::parse(&no_subset_data)
                .expect("no-subset face")
                .no_subsetting()
        );

        let used = BTreeSet::from([1u16]);
        let expected_subset = subset_truetype_font(&normal_data, &used).expect("subset");
        assert!(expected_subset.len() < normal_data.len());

        let mut normal =
            EmbeddedFont::from_bytes(normal_data.clone(), "NoSubsetFont").expect("normal font");
        assert!(!normal.no_subsetting);
        assert_eq!(normal.data, normal_data);
        test_used_font_columns(&mut normal, 1, 'A');
        let mut doc = PdfDocument::new();
        emit_embedded_font(&mut doc, &normal);
        let normal_pdf = doc.finish("normal");
        let normal_text = String::from_utf8_lossy(&normal_pdf);
        let tag = subset_font_tag("NoSubsetFont", &used);
        assert!(
            normal_text.contains(&format!("/BaseFont /{tag}+NoSubsetFont")),
            "{normal_text}"
        );
        assert!(
            normal_text.contains(&format!("/Length1 {}", expected_subset.len())),
            "{normal_text}"
        );

        let mut no_subset = EmbeddedFont::from_bytes(no_subset_data.clone(), "NoSubsetFont")
            .expect("no-subset font");
        assert!(no_subsetting_keeps_full_font(&no_subset, &no_subset_data));
        test_used_font_columns(&mut no_subset, 1, 'A');
        let mut doc = PdfDocument::new();
        emit_embedded_font(&mut doc, &no_subset);
        let pdf = doc.finish("no-subset");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/BaseFont /NoSubsetFont "), "{text}");
        assert!(text.contains("/FontName /NoSubsetFont "), "{text}");
        assert!(
            !text
                .lines()
                .any(|line| line.contains("/BaseFont /") && line.contains('+')),
            "{text}"
        );
        assert!(
            text.contains(&format!("/Length1 {}", no_subset_data.len())),
            "{text}"
        );
        assert!(
            !text.contains(&format!("/Length1 {}", expected_subset.len())),
            "{text}"
        );
        assert!(
            pdf.windows(no_subset_data.len())
                .any(|window| window == no_subset_data.as_slice())
        );
    }

    fn no_subsetting_keeps_full_font(font: &EmbeddedFont, original: &[u8]) -> bool {
        font.no_subsetting && font.data == original
    }

    #[test]
    fn name_keyed_cff_embeds_as_opentype_fontfile3() {
        let cff = test_cff1_table(5, false, &[]);
        let otto = test_sfnt_with_cff(
            "CffName",
            cff.clone(),
            &[('A', 1), ('B', 2)],
            5,
            u32::from_be_bytes(*b"OTTO"),
        );
        let font = EmbeddedFont::from_bytes(otto.clone(), "CffName").expect("name-keyed CFF");
        assert!(font.cff.as_ref().is_some_and(|cff| !cff.cid_keyed));
        let mut fonts = PrintFonts {
            embedded: vec![font],
            body: Some(0),
            ..PrintFonts::default()
        };
        assert_eq!(fonts.glyph_metrics(0, 'A'), Some((1, 501)));
        assert_eq!(fonts.glyph_metrics(0, 'B'), Some((2, 502)));
        assert_eq!(fonts.glyph_metrics(0, '漢'), None);
        fonts.embedded[0].usage.widths.insert(1, 501);
        fonts.embedded[0].usage.unicode.insert(1, 'A');
        let mut doc = PdfDocument::new();
        emit_embedded_font(&mut doc, &fonts.embedded[0]);
        let pdf = doc.finish("cff-open");
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.starts_with("%PDF-1.6\n"), "{s}");
        assert!(s.contains("/Subtype /CIDFontType0 /"), "{s}");
        assert!(!s.contains("/Subtype /CIDFontType2"), "{s}");
        assert!(!s.contains("/CIDToGIDMap"), "{s}");
        assert!(s.contains("/Subtype /OpenType /Length "), "{s}");
        assert!(!s.contains("/FontFile2"), "{s}");
        assert!(s.contains("/W [1 [501]]"), "{s}");
        assert!(s.contains("<0001> <0041>"), "{s}");
        let expected_cff =
            subset_cff_program(&cff, 5, &BTreeSet::from([0u16, 1u16])).expect("subset cff");
        assert!(expected_cff.len() < cff.len());
        let expected_otto = replace_sfnt_table(&otto, b"cff ", &expected_cff).expect("subset OTTO");
        assert!(
            expected_otto.len() < otto.len(),
            "cff {} -> {}, otto {} -> {}",
            cff.len(),
            expected_cff.len(),
            otto.len(),
            expected_otto.len()
        );
        let subset_tag = subset_font_tag("CffName", &BTreeSet::from([1u16]));
        assert!(
            s.contains(&format!("/BaseFont /{subset_tag}+CffName ")),
            "{s}"
        );
        assert!(
            s.contains(&format!(
                "/Subtype /OpenType /Length {}",
                expected_otto.len()
            )),
            "{s}"
        );
        assert!(
            pdf.windows(expected_otto.len())
                .any(|window| window == expected_otto.as_slice())
        );
        assert!(
            !pdf.windows(otto.len())
                .any(|window| window == otto.as_slice()),
            "name-keyed subset must not embed the whole font"
        );
    }

    #[test]
    fn cid_keyed_cff_embeds_bare_table_with_cid_codes_and_widths() {
        let cff = test_cff1_table(3, true, &[0, 5, 9]);
        let otto = test_sfnt_with_cff(
            "CffCid",
            cff.clone(),
            &[('A', 1), ('B', 2)],
            3,
            u32::from_be_bytes(*b"OTTO"),
        );
        let font = EmbeddedFont::from_bytes(otto, "CffCid").expect("CID-keyed CFF");
        assert!(font.cff.as_ref().is_some_and(|cff| cff.cid_keyed));
        let mut fonts = PrintFonts {
            embedded: vec![font],
            body: Some(0),
            ..PrintFonts::default()
        };
        assert_eq!(fonts.glyph_metrics(0, 'A'), Some((5, 501)));
        assert_eq!(fonts.glyph_metrics(0, 'B'), Some((9, 502)));
        assert_eq!(fonts.glyph_metrics(0, '漢'), None);
        let settings = PrintSettings {
            line_numbers: false,
            ..PrintSettings::default()
        };
        let g = PageGeometry::new_with_fonts(&settings, 1, Some(&mut fonts));
        let pages = layout_pages("AB漢", &settings, &g, &mut fonts, None);
        let content = content_stream(
            &pages[0],
            1,
            "t",
            &PrintContext::default(),
            &settings,
            &g,
            &mut fonts,
        );
        let content = String::from_utf8_lossy(&content);
        assert!(content.contains("<00050009> Tj"), "{content}");
        assert!(content.contains("/F1 10 Tf"), "{content}");
        assert!(content.contains(&hex_text("漢")), "{content}");
        let mut doc = PdfDocument::new();
        emit_embedded_font(&mut doc, &fonts.embedded[0]);
        let pdf = doc.finish("cid-cff");
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.starts_with("%PDF-1.4\n"), "{s}");
        assert!(s.contains("/Subtype /CIDFontType0 /"), "{s}");
        assert!(!s.contains("/Subtype /CIDFontType2"), "{s}");
        assert!(!s.contains("/CIDToGIDMap"), "{s}");
        assert!(s.contains("/Subtype /CIDFontType0C"), "{s}");
        assert!(s.contains(&format!("/Length1 {}", cff.len())), "{s}");
        assert!(
            s.contains("/Registry (Adobe) /Ordering (Identity) /Supplement 0"),
            "{s}"
        );
        assert!(s.contains("/W [5 [501] 9 [502]]"), "{s}");
        assert!(s.contains("<0005> <0041>"), "{s}");
        assert!(s.contains("<0009> <0042>"), "{s}");
        assert!(
            !s.lines()
                .any(|line| line.contains("/BaseFont /") && line.contains('+')),
            "{s}"
        );
        assert!(
            pdf.windows(cff.len())
                .any(|window| window == cff.as_slice())
        );
    }

    fn test_cff_charstrings(cff: &[u8]) -> Vec<Vec<u8>> {
        let mut pos = usize::from(cff[2]);
        let _ = cff_index_at(cff, &mut pos).expect("name index");
        let top = cff_index_at(cff, &mut pos).expect("top dict index");
        let entries = cff_parse_dict_entries(top[0]).expect("top dict");
        let offset = entries
            .iter()
            .find(|(op, _)| *op == 17)
            .and_then(|(_, operands)| cff_dict_offset(operands))
            .expect("CharStrings offset");
        let mut pos = offset;
        cff_index_at(cff, &mut pos)
            .expect("charstrings")
            .into_iter()
            .map(<[u8]>::to_vec)
            .collect()
    }

    #[test]
    fn cff_subset_blanks_unused_charstrings_and_preserves_glyph_slots() {
        let cff = test_cff1_table(3, false, &[]);
        let subset =
            subset_cff_program(&cff, 3, &BTreeSet::from([0u16, 1u16])).expect("name-keyed subset");
        assert!(subset.len() < cff.len());
        let info = parse_cff1(&subset, 3).expect("subset parses");
        assert!(!info.is_cid);
        let chars = test_cff_charstrings(&subset);
        assert_eq!(chars.len(), 3);
        assert_eq!(chars[0], test_cff_charstring(500));
        assert_eq!(chars[1], test_cff_charstring(501));
        assert_eq!(chars[2], vec![14]);
        assert!(subset_cff_program(&cff, 3, &BTreeSet::from([0u16, 1, 2])).is_none());

        for format in [1u8, 2] {
            let cid_cff = test_cff1_table_with(
                4,
                true,
                &[0, 5, 6, 7],
                TestCffOptions {
                    charset_format: format,
                    ..Default::default()
                },
            );
            let subset = subset_cff_program(&cid_cff, 4, &BTreeSet::from([0u16, 1u16]))
                .expect("CID subset with compact charset");
            assert!(subset.len() < cid_cff.len());
            let info = parse_cff1(&subset, 4).expect("CID subset parses");
            assert_eq!(info.cid_by_gid, Some(vec![0, 5, 6, 7]));
        }
    }

    #[test]
    fn cid_keyed_cff_subset_keeps_cids_fdselect_and_private_blobs() {
        let cff = test_cff1_table_with(
            4,
            true,
            &[0, 5, 9, 12],
            TestCffOptions {
                fd_select_format: 3,
                fd_values: vec![0, 0, 1, 1],
                ..Default::default()
            },
        );
        let expected =
            subset_cff_program(&cff, 4, &BTreeSet::from([0u16, 2u16])).expect("CID subset");
        assert!(expected.len() < cff.len());
        let info = parse_cff1(&expected, 4).expect("CID subset parses");
        assert!(info.is_cid);
        assert_eq!(info.cid_by_gid, Some(vec![0, 5, 9, 12]));
        let chars = test_cff_charstrings(&expected);
        assert_eq!(chars[0], test_cff_charstring(500));
        assert_eq!(chars[1], vec![14]);
        assert_eq!(chars[2], test_cff_charstring(502));
        assert_eq!(chars[3], vec![14]);

        let otto = test_sfnt_with_cff(
            "CffCidSub",
            cff.clone(),
            &[('A', 1)],
            4,
            u32::from_be_bytes(*b"OTTO"),
        );
        let mut font = EmbeddedFont::from_bytes(otto, "CffCidSub").expect("CID font");
        test_used_font_columns(&mut font, 9, 'A');
        let mut doc = PdfDocument::new();
        emit_embedded_font(&mut doc, &font);
        let pdf = String::from_utf8_lossy(&doc.finish("cid-sub")).into_owned();
        assert!(
            pdf.contains(&format!(
                "/Subtype /CIDFontType0C /Length1 {}",
                expected.len()
            )),
            "{pdf}"
        );
        let subset_tag = subset_font_tag("CffCidSub", &BTreeSet::from([9u16]));
        assert!(
            pdf.contains(&format!("/BaseFont /{subset_tag}+CffCidSub ")),
            "{pdf}"
        );
        assert!(
            !pdf.as_bytes()
                .windows(cff.len())
                .any(|window| window == cff.as_slice()),
            "CID subset must not embed the whole program"
        );
    }

    #[test]
    fn cff_subset_supports_name_keyed_subr_hintmask_and_escaped_charstrings() {
        let subr_draw = vec![139u8, 139, 5, 11];
        let subr_mask = vec![19u8, 0x80, 11];
        let global_subr = vec![11u8];
        let mut used = Vec::new();
        used.extend_from_slice(&[139, 139, 1]); // hstem (1 hint)
        used.extend_from_slice(&[19, 0x80]); // hintmask (1 mask byte)
        used.extend_from_slice(&[32, 10]); // callsubr 0 (bias 107)
        used.extend_from_slice(&[33, 10]); // callsubr 1
        for (op, operands) in [(34u8, 7usize), (35, 13), (36, 9), (37, 11)] {
            used.resize(used.len() + operands, 139);
            used.extend_from_slice(&[12, op]); // hflex/flex/hflex1/flex1
        }
        used.extend_from_slice(&[32, 29]); // callgsubr 0
        used.push(14);
        let cff = test_cff1_table_with(
            3,
            false,
            &[],
            TestCffOptions {
                charstrings_override: Some(vec![
                    test_cff_charstring(500),
                    used.clone(),
                    test_cff_charstring(502),
                ]),
                local_subrs: Some(vec![subr_draw.clone(), subr_mask.clone()]),
                global_subrs: Some(vec![global_subr.clone()]),
                ..Default::default()
            },
        );
        let subset = subset_cff_program(&cff, 3, &BTreeSet::from([0u16, 1u16]))
            .expect("name-keyed subr/hintmask/flex charstring must subset");
        assert!(subset.len() < cff.len());
        let info = parse_cff1(&subset, 3).expect("subset parses");
        assert!(!info.is_cid);
        let chars = test_cff_charstrings(&subset);
        assert_eq!(chars.len(), 3);
        assert_eq!(chars[0], test_cff_charstring(500));
        assert_eq!(chars[1], used);
        assert_eq!(chars[2], vec![14]);
        for subr in [&subr_draw, &subr_mask, &global_subr] {
            assert!(
                subset.windows(subr.len()).any(|window| window == subr),
                "subroutine bytes must be preserved verbatim"
            );
        }
    }

    #[test]
    fn cff_subset_keeps_subrs_shared_with_unused_charstrings() {
        let subr = vec![139u8, 139, 5, 11];
        let used = vec![32u8, 10, 14];
        let cff = test_cff1_table_with(
            3,
            false,
            &[],
            TestCffOptions {
                charstrings_override: Some(vec![
                    test_cff_charstring(500),
                    vec![32, 10, 14],
                    used.clone(),
                ]),
                local_subrs: Some(vec![subr.clone()]),
                ..Default::default()
            },
        );
        let subset = subset_cff_program(&cff, 3, &BTreeSet::from([0u16, 2u16]))
            .expect("shared subr from unused charstring stays intact");
        assert!(subset.len() < cff.len());
        let chars = test_cff_charstrings(&subset);
        assert_eq!(chars[0], test_cff_charstring(500));
        assert_eq!(chars[1], vec![14]);
        assert_eq!(chars[2], used);
        assert!(subset.windows(subr.len()).any(|window| window == subr));
    }

    #[test]
    fn cff_subset_rejects_unsafe_name_keyed_charstrings_but_keeps_cid() {
        type CharstringCase = (Vec<u8>, Option<Vec<Vec<u8>>>);
        let mut unsafe_cases: Vec<CharstringCase> = vec![
            // Direct seac: four or five endchar operands.
            (vec![139, 139, 139, 139, 14], None),
            (vec![139, 139, 139, 139, 139, 14], None),
            // seac hidden in a reachable local subroutine.
            (vec![32, 10, 14], Some(vec![vec![139, 139, 139, 139, 14]])),
            // Call with no local subrs (target out of range).
            (vec![139, 10, 14], None),
            // Computed (unknown) subroutine index.
            (vec![139, 139, 12, 10, 10, 14], Some(vec![vec![11]])),
            // Recursive subroutine call.
            (vec![32, 10, 14], Some(vec![vec![32, 10, 11]])),
            // Unknown escaped operator.
            (vec![139, 12, 99, 14], None),
            // hintmask without hints or mask bytes.
            (vec![139, 19, 0, 14], None),
            (vec![139, 139, 1, 19], None),
            // endchar with trailing bytes or truncated operand.
            (vec![139, 14, 139], None),
            (vec![139, 28, 0], None),
        ];
        for (op, operands) in [(34u8, 7usize), (35, 13), (36, 9), (37, 11)] {
            // Too few operands for the flex variant.
            let mut short = vec![139u8; operands - 1];
            short.extend_from_slice(&[12, op, 14]);
            unsafe_cases.push((short, None));
            // Extra operands left below the flex arguments.
            let mut excess = vec![139u8; operands + 4];
            excess.extend_from_slice(&[12, op, 14]);
            unsafe_cases.push((excess, None));
            // Missing explicit endchar after a complete flex operator.
            let mut implicit_endchar = vec![139u8; operands];
            implicit_endchar.extend_from_slice(&[12, op]);
            unsafe_cases.push((implicit_endchar, None));
        }
        for (charstring, local_subrs) in unsafe_cases {
            let cff = test_cff1_table_with(
                3,
                false,
                &[],
                TestCffOptions {
                    charstrings_override: Some(vec![
                        test_cff_charstring(500),
                        charstring,
                        test_cff_charstring(502),
                    ]),
                    local_subrs,
                    ..Default::default()
                },
            );
            assert!(
                subset_cff_program(&cff, 3, &BTreeSet::from([0u16, 1u16])).is_none(),
                "unsafe name-keyed charstring must fall back to the whole font"
            );
        }
        let cid_cff = test_cff1_table_with(
            3,
            true,
            &[0, 5, 9],
            TestCffOptions {
                charstrings_override: Some(vec![
                    test_cff_charstring(500),
                    vec![139, 139, 139, 139, 14],
                    test_cff_charstring(502),
                ]),
                ..Default::default()
            },
        );
        assert!(
            subset_cff_program(&cid_cff, 3, &BTreeSet::from([0u16, 1u16])).is_some(),
            "CID-keyed subset must not scan charstrings for seac"
        );
    }

    #[test]
    fn ttf_container_with_cff_table_normalizes_to_otto() {
        let cff = test_cff1_table(3, false, &[]);
        let ttf_cff = test_sfnt_with_cff("TtfCff", cff, &[('A', 1), ('B', 2)], 3, 0x0001_0000);
        let font = EmbeddedFont::from_bytes(ttf_cff, "TtfCff").expect("CFF in TTF container");
        assert!(font.data.starts_with(b"OTTO"), "SFNT version normalized");
        let face = SfntFace::parse(&font.data).expect("normalized face");
        assert_eq!(face.glyph_index('A'), Some(1));
        assert!(font.cff.is_some());
    }

    #[test]
    fn malformed_and_cff2_and_variable_cff_fall_back() {
        let cff = test_cff1_table(3, false, &[]);
        let otto = test_sfnt_with_cff(
            "CffOk",
            cff.clone(),
            &[('A', 1)],
            3,
            u32::from_be_bytes(*b"OTTO"),
        );
        assert!(EmbeddedFont::from_bytes(otto.clone(), "CffOk").is_some());

        let truncated = test_sfnt_with_cff(
            "CffTrunc",
            cff[..4].to_vec(),
            &[('A', 1)],
            3,
            u32::from_be_bytes(*b"OTTO"),
        );
        assert!(EmbeddedFont::from_bytes(truncated, "CffTrunc").is_none());

        let mismatch = test_sfnt_with_cff(
            "CffMismatch",
            cff.clone(),
            &[('A', 1)],
            2,
            u32::from_be_bytes(*b"OTTO"),
        );
        assert!(EmbeddedFont::from_bytes(mismatch, "CffMismatch").is_none());

        let cid = test_cff1_table(3, true, &[0, 5, 9]);
        let mut bad_cid = cid;
        bad_cid.truncate(bad_cid.len() / 2);
        let cid_otto = test_sfnt_with_cff(
            "CffBadCid",
            bad_cid,
            &[('A', 1)],
            3,
            u32::from_be_bytes(*b"OTTO"),
        );
        assert!(EmbeddedFont::from_bytes(cid_otto, "CffBadCid").is_none());

        let (version, tables) = parse_sfnt_tables(&otto).expect("tables");
        let mut cff2_tables: Vec<([u8; 4], Vec<u8>)> = tables
            .iter()
            .map(|table| (table.tag, table.data.to_vec()))
            .collect();
        cff2_tables.push((*b"CFF2", vec![0u8; 4]));
        let cff2 = build_standalone_sfnt(version, cff2_tables).expect("CFF2 sfnt");
        assert!(EmbeddedFont::from_bytes(cff2, "Cff2").is_none());

        let (version, tables) = parse_sfnt_tables(&otto).expect("tables");
        let mut variable_tables: Vec<([u8; 4], Vec<u8>)> = tables
            .iter()
            .map(|table| (table.tag, table.data.to_vec()))
            .collect();
        variable_tables.push((*b"fvar", vec![0u8; 16]));
        let variable = build_standalone_sfnt(version, variable_tables).expect("variable CFF sfnt");
        assert!(EmbeddedFont::from_bytes(variable, "VarCff").is_none());

        let (version, tables) = parse_sfnt_tables(&otto).expect("tables");
        let mut gvar_tables: Vec<([u8; 4], Vec<u8>)> = tables
            .iter()
            .map(|table| (table.tag, table.data.to_vec()))
            .collect();
        gvar_tables.push((*b"gvar", vec![0u8; 8]));
        let gvar_only = build_standalone_sfnt(version, gvar_tables).expect("gvar CFF sfnt");
        assert!(EmbeddedFont::from_bytes(gvar_only, "GvarCff").is_none());
    }

    #[test]
    fn cff_charset_formats_and_fd_select_format3_parse() {
        let format1 = test_cff1_table_with(
            4,
            true,
            &[0, 5, 6, 7],
            TestCffOptions {
                charset_format: 1,
                ..Default::default()
            },
        );
        let info = parse_cff1(&format1, 4).expect("CID charset format 1");
        assert_eq!(info.cid_by_gid, Some(vec![0, 5, 6, 7]));

        let format2 = test_cff1_table_with(
            4,
            true,
            &[0, 9, 10, 11],
            TestCffOptions {
                charset_format: 2,
                ..Default::default()
            },
        );
        let info = parse_cff1(&format2, 4).expect("CID charset format 2");
        assert_eq!(info.cid_by_gid, Some(vec![0, 9, 10, 11]));

        for format in [1u8, 2] {
            let name_keyed = test_cff1_table_with(
                4,
                false,
                &[],
                TestCffOptions {
                    charset_format: format,
                    ..Default::default()
                },
            );
            let info = parse_cff1(&name_keyed, 4).expect("name-keyed charset format");
            assert!(!info.is_cid);
        }

        let fd3 = test_cff1_table_with(
            4,
            true,
            &[0, 5, 9, 12],
            TestCffOptions {
                fd_select_format: 3,
                fd_values: vec![0, 0, 1, 1],
                ..Default::default()
            },
        );
        let info = parse_cff1(&fd3, 4).expect("FDSelect format 3");
        assert_eq!(info.cid_by_gid, Some(vec![0, 5, 9, 12]));
        assert!(info.cid_system_info.is_some());
    }

    #[test]
    fn cff_ros_custom_names_and_supplement_embed() {
        let cff = test_cff1_table_with(
            3,
            true,
            &[0, 5, 9],
            TestCffOptions {
                strings: Some(vec![b"CustomReg".to_vec(), b"CustomOrd".to_vec()]),
                supplement: 7,
                ..Default::default()
            },
        );
        let info = parse_cff1(&cff, 3).expect("custom ROS");
        let ros = info.cid_system_info.expect("ROS info");
        assert_eq!(ros.registry, "CustomReg");
        assert_eq!(ros.ordering, "CustomOrd");
        assert_eq!(ros.supplement, 7);

        let otto = test_sfnt_with_cff("CffRos", cff, &[('A', 1)], 3, u32::from_be_bytes(*b"OTTO"));
        let mut font = EmbeddedFont::from_bytes(otto, "CffRos").expect("custom ROS font");
        test_used_font_columns(&mut font, 5, 'A');
        let mut doc = PdfDocument::new();
        emit_embedded_font(&mut doc, &font);
        let pdf = String::from_utf8_lossy(&doc.finish("cff-ros")).into_owned();
        assert!(
            pdf.contains("/Registry (CustomReg) /Ordering (CustomOrd) /Supplement 7"),
            "{pdf}"
        );
    }

    #[test]
    fn cff_negative_supplement_rejects_embedding_and_falls_back() {
        let cff = test_cff1_table_with(
            3,
            true,
            &[0, 5, 9],
            TestCffOptions {
                supplement: -1,
                ..Default::default()
            },
        );
        assert!(parse_cff1(&cff, 3).is_none());
        let otto = test_sfnt_with_cff(
            "CffNegSupplement",
            cff,
            &[('A', 1)],
            3,
            u32::from_be_bytes(*b"OTTO"),
        );
        assert!(EmbeddedFont::from_bytes(otto, "CffNegSupplement").is_none());
    }

    #[test]
    fn cff_rejects_invalid_offsets_and_variants() {
        let invalid_options = [
            TestCffOptions {
                charset_offset_override: Some(1_000_000),
                ..Default::default()
            },
            TestCffOptions {
                charstrings_offset_override: Some(1_000_000),
                ..Default::default()
            },
            TestCffOptions {
                fd_array_offset_override: Some(1_000_000),
                ..Default::default()
            },
            TestCffOptions {
                fd_select_offset_override: Some(1_000_000),
                ..Default::default()
            },
            TestCffOptions {
                charset_format: 9,
                ..Default::default()
            },
            TestCffOptions {
                fd_select_format: 1,
                ..Default::default()
            },
        ];
        for options in invalid_options {
            let cff = test_cff1_table_with(3, true, &[0, 5, 9], options);
            assert!(parse_cff1(&cff, 3).is_none());
        }

        let name_charset = test_cff1_table_with(
            3,
            false,
            &[],
            TestCffOptions {
                charset_offset_override: Some(1_000_000),
                ..Default::default()
            },
        );
        assert!(parse_cff1(&name_charset, 3).is_none());

        let valid = test_cff1_table(3, true, &[0, 5, 9]);
        assert!(parse_cff1(&valid, 3).is_some());
        for len in 0..valid.len() {
            assert!(
                parse_cff1(&valid[..len], 3).is_none(),
                "truncated CFF at {len} must be rejected"
            );
        }
    }

    #[test]
    fn cff_dict_entries_enforce_length_and_entry_limits() {
        let boundary = [32u8, 32, 32, 0].repeat(CFF_MAX_DICT_ENTRIES);
        assert_eq!(boundary.len(), CFF_MAX_DICT_LEN);
        let entries = cff_parse_dict_entries(&boundary).expect("boundary DICT");
        assert_eq!(entries.len(), CFF_MAX_DICT_ENTRIES);

        let mut too_long = boundary;
        too_long.push(0);
        assert!(cff_parse_dict_entries(&too_long).is_none());

        let entry_boundary = vec![0u8; CFF_MAX_DICT_ENTRIES];
        assert_eq!(
            cff_parse_dict_entries(&entry_boundary)
                .expect("entry boundary DICT")
                .len(),
            CFF_MAX_DICT_ENTRIES
        );
        let too_many_entries = vec![0u8; CFF_MAX_DICT_ENTRIES + 1];
        assert!(cff_parse_dict_entries(&too_many_entries).is_none());

        let malicious = vec![0u8; 1 << 20];
        assert!(cff_parse_dict_entries(&malicious).is_none());
    }

    #[test]
    fn cff_resolve_sid_resolves_standard_and_custom_strings() {
        assert_eq!(cff_resolve_sid(0, &[]).as_deref(), Some(".notdef"));
        assert_eq!(cff_resolve_sid(388, &[]).as_deref(), Some("Regular"));
        assert_eq!(cff_resolve_sid(390, &[]).as_deref(), Some("Semibold"));
        assert_eq!(
            cff_resolve_sid(391, &[b"Custom".as_slice()]).as_deref(),
            Some("Custom")
        );
        assert!(cff_resolve_sid(391, &[]).is_none());
        assert!(cff_resolve_sid(392, &[b"OnlyOne".as_slice()]).is_none());

        let standard_ros = test_cff1_table_with(
            3,
            true,
            &[0, 5, 9],
            TestCffOptions {
                strings: Some(Vec::new()),
                ros_sids: Some((388, 389)),
                ..Default::default()
            },
        );
        let info = parse_cff1(&standard_ros, 3).expect("standard SID ROS");
        let ros = info.cid_system_info.expect("ROS info");
        assert_eq!(ros.registry, "Regular");
        assert_eq!(ros.ordering, "Roman");
    }

    #[test]
    fn cff_rejects_invalid_private_and_fd_array_dicts() {
        for (size, offset) in [
            (1_000_000, 0),
            (1, 1_000_000),
            (-1, 0),
            (0, -1),
            (i32::MAX, i32::MAX),
        ] {
            let name_keyed = test_cff1_table_with(
                3,
                false,
                &[],
                TestCffOptions {
                    private_override: Some((size, offset)),
                    ..Default::default()
                },
            );
            assert!(
                parse_cff1(&name_keyed, 3).is_none(),
                "name-keyed private ({size}, {offset}) must be rejected"
            );

            let cid_keyed = test_cff1_table_with(
                3,
                true,
                &[0, 5, 9],
                TestCffOptions {
                    fd_private_override: Some((size, offset)),
                    ..Default::default()
                },
            );
            assert!(
                parse_cff1(&cid_keyed, 3).is_none(),
                "FD private ({size}, {offset}) must be rejected"
            );
        }

        let valid_fd = || {
            let mut dict = test_cff_dict_int(0);
            dict.extend_from_slice(&test_cff_dict_int(0));
            dict.push(18);
            dict
        };
        let valid_override = test_cff1_table_with(
            3,
            true,
            &[0, 5, 9],
            TestCffOptions {
                fd_values: vec![0, 1, 0],
                fd_dicts_override: Some(vec![valid_fd(), valid_fd()]),
                ..Default::default()
            },
        );
        assert!(parse_cff1(&valid_override, 3).is_some());

        let mut invalid_fd = test_cff_dict_int(1_000_000);
        invalid_fd.extend_from_slice(&test_cff_dict_int(0));
        invalid_fd.push(18);
        let invalid_override = test_cff1_table_with(
            3,
            true,
            &[0, 5, 9],
            TestCffOptions {
                fd_values: vec![0, 1, 0],
                fd_dicts_override: Some(vec![valid_fd(), invalid_fd]),
                ..Default::default()
            },
        );
        assert!(parse_cff1(&invalid_override, 3).is_none());

        for malformed in [vec![18u8], vec![32u8], vec![18u8, 32u8]] {
            let cff = test_cff1_table_with(
                3,
                true,
                &[0, 5, 9],
                TestCffOptions {
                    fd_dicts_override: Some(vec![malformed]),
                    ..Default::default()
                },
            );
            assert!(parse_cff1(&cff, 3).is_none());
        }

        for invalid_private in [
            vec![0xFFu8],
            vec![28u8],
            vec![29u8, 0],
            vec![32u8],
            vec![18u8, 32u8],
        ] {
            let name_keyed = test_cff1_table_with(
                3,
                false,
                &[],
                TestCffOptions {
                    private_bytes: Some(invalid_private.clone()),
                    ..Default::default()
                },
            );
            assert!(
                parse_cff1(&name_keyed, 3).is_none(),
                "in-range malformed name-keyed Private {invalid_private:?} must be rejected"
            );

            let cid_keyed = test_cff1_table_with(
                3,
                true,
                &[0, 5, 9],
                TestCffOptions {
                    private_bytes: Some(invalid_private.clone()),
                    ..Default::default()
                },
            );
            assert!(
                parse_cff1(&cid_keyed, 3).is_none(),
                "in-range malformed FD Private {invalid_private:?} must be rejected"
            );
        }
    }

    #[test]
    fn malformed_os2_table_fails_closed_for_embedding() {
        let base = test_sfnt_with_os2_typo_metrics(0, 0, false, 800, -200, 0);
        assert!(EmbeddedFont::from_bytes(base.clone(), "Os2Ok").is_some());
        let os2 = test_os2_table_bytes(&base);

        let mut unknown_version = os2.clone();
        unknown_version[0..2].copy_from_slice(&6u16.to_be_bytes());
        let unknown_font = test_sfnt_with_os2_table(&unknown_version);
        let unknown_face = SfntFace::parse(&unknown_font).expect("unknown version face");
        assert!(!unknown_face.embedding_allowed);
        assert!(EmbeddedFont::from_bytes(unknown_font, "Os2Unknown").is_none());

        let mut unknown_no_subset = unknown_version.clone();
        unknown_no_subset[8..10].copy_from_slice(&0x0100u16.to_be_bytes());
        let no_subset_font = test_sfnt_with_os2_table(&unknown_no_subset);
        let no_subset_face = SfntFace::parse(&no_subset_font).expect("no-subset face");
        assert!(!no_subset_face.embedding_allowed);
        assert!(no_subset_face.no_subsetting());
        assert!(EmbeddedFont::from_bytes(no_subset_font, "Os2UnknownNoSubset").is_none());

        let mut unknown_restricted = unknown_version;
        unknown_restricted[8..10].copy_from_slice(&0x0002u16.to_be_bytes());
        let restricted_font = test_sfnt_with_os2_table(&unknown_restricted);
        assert!(EmbeddedFont::from_bytes(restricted_font, "Os2UnknownRestricted").is_none());

        let mut short_no_subset = os2[..10].to_vec();
        short_no_subset[8..10].copy_from_slice(&0x0100u16.to_be_bytes());
        let short_font = test_sfnt_with_os2_table(&short_no_subset);
        let short_face = SfntFace::parse(&short_font).expect("short OS/2 face");
        assert!(!short_face.embedding_allowed);
        assert!(short_face.no_subsetting());
        assert!(EmbeddedFont::from_bytes(short_font, "Os2ShortNoSubset").is_none());

        let mut short_restricted = os2[..10].to_vec();
        short_restricted[8..10].copy_from_slice(&0x0002u16.to_be_bytes());
        let short_restricted_font = test_sfnt_with_os2_table(&short_restricted);
        assert!(EmbeddedFont::from_bytes(short_restricted_font, "Os2ShortRestricted").is_none());

        let truncated = test_sfnt_with_os2_table(&os2[..4]);
        let truncated_face = SfntFace::parse(&truncated).expect("truncated OS/2 face");
        assert!(!truncated_face.embedding_allowed);
        assert!(!truncated_face.no_subsetting());
        assert!(EmbeddedFont::from_bytes(truncated, "Os2Truncated").is_none());
    }

    #[test]
    fn cff_with_no_subsetting_embeds_full_program() {
        let name_cff = test_cff1_table(3, false, &[]);
        let name_otto = test_add_os2_fs_type(
            &test_sfnt_with_cff(
                "CffNoSubset",
                name_cff,
                &[('A', 1), ('B', 2)],
                3,
                u32::from_be_bytes(*b"OTTO"),
            ),
            0x0100,
        );
        let mut name_font =
            EmbeddedFont::from_bytes(name_otto.clone(), "CffNoSubset").expect("name-keyed CFF");
        assert!(name_font.cff.is_some());
        assert!(name_font.no_subsetting);
        assert_eq!(name_font.data, name_otto);
        test_used_font_columns(&mut name_font, 1, 'A');
        let mut doc = PdfDocument::new();
        emit_embedded_font(&mut doc, &name_font);
        let pdf = doc.finish("cff-no-subset");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.starts_with("%PDF-1.6\n"), "{text}");
        assert!(
            text.contains(&format!("/Subtype /OpenType /Length {}", name_otto.len())),
            "{text}"
        );
        assert!(
            !text
                .lines()
                .any(|line| line.contains("/BaseFont /") && line.contains('+')),
            "{text}"
        );
        assert!(
            pdf.windows(name_otto.len())
                .any(|window| window == name_otto.as_slice())
        );

        let cid_cff = test_cff1_table(3, true, &[0, 5, 9]);
        let cid_otto = test_add_os2_fs_type(
            &test_sfnt_with_cff(
                "CffCidNoSubset",
                cid_cff.clone(),
                &[('A', 1), ('B', 2)],
                3,
                u32::from_be_bytes(*b"OTTO"),
            ),
            0x0100,
        );
        let mut cid_font =
            EmbeddedFont::from_bytes(cid_otto, "CffCidNoSubset").expect("CID-keyed CFF");
        assert!(cid_font.cff.is_some());
        assert!(cid_font.no_subsetting);
        test_used_font_columns(&mut cid_font, 5, 'A');
        let mut doc = PdfDocument::new();
        emit_embedded_font(&mut doc, &cid_font);
        let pdf = doc.finish("cid-cff-no-subset");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Subtype /CIDFontType0C"), "{text}");
        assert!(
            text.contains(&format!("/Length1 {}", cid_cff.len())),
            "{text}"
        );
        assert!(
            !text
                .lines()
                .any(|line| line.contains("/BaseFont /") && line.contains('+')),
            "{text}"
        );
        assert!(
            pdf.windows(cid_cff.len())
                .any(|window| window == cid_cff.as_slice())
        );

        // Variable CFF and CFF2 cannot be embedded safely even with No
        // subsetting; they keep falling back.
        let cff = test_cff1_table(3, false, &[]);
        let otto = test_sfnt_with_cff(
            "VarCffNoSubset",
            cff,
            &[('A', 1)],
            3,
            u32::from_be_bytes(*b"OTTO"),
        );
        let (version, tables) = parse_sfnt_tables(&otto).expect("tables");
        let mut variable_tables: Vec<([u8; 4], Vec<u8>)> = tables
            .iter()
            .map(|table| (table.tag, table.data.to_vec()))
            .collect();
        variable_tables.push((*b"fvar", vec![0u8; 16]));
        let variable = build_standalone_sfnt(version, variable_tables).expect("variable CFF");
        let variable = test_add_os2_fs_type(&variable, 0x0100);
        assert!(EmbeddedFont::from_bytes(variable, "VarCffNoSubset").is_none());

        let cff2_otto = test_add_os2_fs_type(&otto, 0x0100);
        let (version, tables) = parse_sfnt_tables(&cff2_otto).expect("tables");
        let mut cff2_tables: Vec<([u8; 4], Vec<u8>)> = tables
            .iter()
            .map(|table| (table.tag, table.data.to_vec()))
            .collect();
        cff2_tables.push((*b"CFF2", vec![0u8; 4]));
        let cff2 = build_standalone_sfnt(version, cff2_tables).expect("CFF2");
        assert!(EmbeddedFont::from_bytes(cff2, "Cff2NoSubset").is_none());
    }

    #[test]
    fn ttc_extracts_cff_face_and_embeds_it() {
        let cff = test_cff1_table(3, false, &[]);
        let face = test_sfnt_with_cff(
            "TtcCffValid",
            cff,
            &[('A', 1), ('B', 2)],
            3,
            u32::from_be_bytes(*b"OTTO"),
        );
        let ttc = build_test_ttc(&[face]);
        let font = EmbeddedFont::from_bytes(ttc, "TtcCffValid").expect("CFF TTC face");
        assert!(font.cff.is_some());
        assert!(!font.data.starts_with(b"ttcf"));
        assert_eq!(font.base_name, "TtcCffValid");
    }

    #[test]
    fn body_font_embeds_truetype_with_fontfile2_widths_and_tounicode() {
        let Some((family, data)) = find_embedding_font(&['H', 'i', ' ', 'A'], &[]) else {
            return;
        };
        let context = PrintContext {
            font_family: Some(&family),
            ..PrintContext::default()
        };
        let settings = PrintSettings {
            line_numbers: false,
            ..PrintSettings::default()
        };
        let text = "Hi A";
        let pdf = text_to_pdf_with_context(text, "t", &context, Some(&settings));
        assert_valid_xref(&pdf);
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/FontFile2"), "{family}");
        assert!(s.contains("/Subtype /CIDFontType2"), "{family}");
        assert!(s.contains("/CIDToGIDMap /Identity"), "{family}");
        assert!(s.contains("/W ["), "{family}");
        assert!(s.contains("/ToUnicode"), "{family}");
        assert!(s.contains("beginbfchar"), "{family}");
        assert!(s.contains("/F4 10 Tf"), "{family}");
        assert!(!s.contains(&hex_text(text)), "{family}");
        let face = SfntFace::parse(&data).unwrap();
        let mut expected = String::new();
        for ch in text.chars() {
            let glyph = face.glyph_index(ch).unwrap();
            let _ = write!(expected, "{:04X}", glyph);
        }
        assert!(s.contains(&format!("<{expected}> Tj")), "{family}");
        let h_glyph = face.glyph_index('H').unwrap();
        assert!(
            s.contains(&format!("<{h_glyph:04X}> <0048>")),
            "ToUnicode H mapping missing"
        );
        let used: BTreeSet<u16> = text.chars().filter_map(|ch| face.glyph_index(ch)).collect();
        match subset_truetype_font(&data, &used) {
            Some(subset) => {
                assert!(
                    s.lines()
                        .any(|line| line.contains("/BaseFont /") && line.contains('+')),
                    "subset BaseFont tag missing: {family}"
                );
                assert!(s.contains(&format!("/Length1 {}", subset.len())));
                assert!(subset.len() < data.len());
            }
            None => {
                assert!(
                    !s.lines()
                        .any(|line| line.contains("/BaseFont /") && line.contains('+')),
                    "unexpected subset tag for non-shrinking font: {family}"
                );
                assert!(s.contains(&format!("/Length1 {}", data.len())));
            }
        }
    }

    #[test]
    fn page_range_embeds_only_selected_page_glyphs() {
        let Some((family, _)) = find_embedding_font(&['A', 'B'], &[]) else {
            return;
        };
        let context = PrintContext {
            font_family: Some(&family),
            ..PrintContext::default()
        };
        let settings = PrintSettings {
            line_numbers: false,
            ..PrintSettings::default()
        };
        let mut text = String::new();
        for index in 0..71 {
            if index > 0 {
                text.push('\n');
            }
            text.push(if index < 61 { 'A' } else { 'B' });
        }
        let pdf = text_to_pdf_with_context_range(
            &text,
            "range-fonts",
            &context,
            Some(&settings),
            Some(PrintPageRange::new(Some(2), Some(2))),
        );
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/FontFile2"), "{family}");
        assert!(s.contains("/Count 1"), "{s}");
        let start = s.find("beginbfchar").expect("ToUnicode bfchar");
        let end = s[start..]
            .find("endbfchar")
            .map(|index| start + index)
            .unwrap_or(s.len());
        let cmap = &s[start..end];
        assert!(cmap.contains("<0042>"), "selected glyph B missing: {cmap}");
        assert!(
            !cmap.contains("<0041>"),
            "unselected glyph A leaked: {cmap}"
        );
    }

    #[test]
    fn unused_body_font_is_not_embedded() {
        let Some((family, _)) = find_embedding_font(&['A'], &[]) else {
            return;
        };
        let context = PrintContext {
            font_family: Some(&family),
            ..PrintContext::default()
        };
        let settings = PrintSettings {
            line_numbers: false,
            ..PrintSettings::default()
        };
        let pdf = text_to_pdf_with_context("", "empty", &context, Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(!s.contains("/FontFile2"), "{family}: {s}");
        assert!(!s.contains("/F4 "), "{family}: {s}");
    }

    #[test]
    fn embedded_body_font_falls_back_for_missing_glyphs() {
        let Some((family, _)) = find_embedding_font(&['A'], &['漢']) else {
            return;
        };
        let context = PrintContext {
            font_family: Some(&family),
            ..PrintContext::default()
        };
        let settings = PrintSettings {
            line_numbers: false,
            ..PrintSettings::default()
        };
        let pdf = text_to_pdf_with_context("A漢", "t", &context, Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/FontFile2"), "{family}");
        assert!(s.contains("/F4 10 Tf"), "{family}");
        assert!(s.contains("/F1 10 Tf"), "{family}");
        assert!(s.contains(&hex_text("漢")), "{family}");
    }

    #[test]
    fn missing_body_font_falls_back_to_type0() {
        let context = PrintContext {
            font_family: Some("Definitely Missing Font 12345"),
            ..PrintContext::default()
        };
        let settings = PrintSettings {
            line_numbers: false,
            ..PrintSettings::default()
        };
        let pdf = text_to_pdf_with_context("Hi", "t", &context, Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(!s.contains("/FontFile2"), "{s}");
        assert!(s.contains("/BaseFont /HeiseiMin-W3"), "{s}");
        assert!(s.contains("/F1 10 Tf"), "{s}");
        assert!(s.contains(&hex_text("Hi")), "{s}");
    }

    #[test]
    fn header_and_footer_embed_configured_truetype_font() {
        let Some((family, _)) = find_embedding_font(&['H', 'A'], &[]) else {
            return;
        };
        let settings = PrintSettings {
            line_numbers: false,
            header_left: "H".to_string(),
            footer_right: "A".to_string(),
            header_font_name: family.clone(),
            footer_font_name: family.clone(),
            ..PrintSettings::default()
        };
        let pdf = text_to_pdf("body", "t", Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/FontFile2"), "{family}");
        assert!(s.contains("/F4 9 Tf"), "{family}");
        assert!(!s.contains("/F2 9 Tf"), "{family}");
        assert!(!s.contains("/F3 9 Tf"), "{family}");
        assert!(s.contains("<0048>"), "header H ToUnicode mapping");
        assert!(s.contains("<0041>"), "footer A ToUnicode mapping");
    }

    #[test]
    fn embedded_font_preserves_syntax_colors() {
        let Some((family, _)) = find_embedding_font(&['f', 'n', ' ', 'm', 'a', 'i', '(', ')'], &[])
        else {
            return;
        };
        let spans = vec![vec![
            PrintSpan {
                chars: 2,
                color: Some(0x0000FF),
                background: None,
            },
            PrintSpan {
                chars: 1,
                color: None,
                background: None,
            },
            PrintSpan {
                chars: 4,
                color: Some(0x008000),
                background: None,
            },
            PrintSpan {
                chars: 2,
                color: None,
                background: None,
            },
        ]];
        let context = PrintContext {
            screen_fg: 0x111111,
            screen_bg: 0xF0F0F0,
            syntax_lines: Some(&spans),
            font_family: Some(&family),
            ..PrintContext::default()
        };
        let settings = PrintSettings {
            line_numbers: false,
            print_option: 3,
            ..PrintSettings::default()
        };
        let pdf = text_to_pdf_with_context("fn main()", "t", &context, Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/FontFile2"), "{family}");
        assert!(s.contains("/F4 10 Tf"), "{family}");
        assert!(s.contains(&rgb_fill(0x0000FF)), "{family}");
        assert!(s.contains(&rgb_fill(0x008000)), "{family}");
        assert!(s.contains("beginbfchar"), "{family}");
    }

    #[test]
    fn generic_monospace_candidates_include_monospaced_faces() {
        let db = system_font_database();
        if !db.faces().any(|info| info.monospaced) {
            return;
        }
        let ids = resolve_font_candidates(db, "monospace", 0);
        assert!(
            ids.iter()
                .filter_map(|&id| db.face(id))
                .any(|info| info.monospaced),
            "expected a monospaced candidate, got {ids:?}"
        );
    }

    #[test]
    fn generic_monospace_editor_font_embeds_when_available() {
        let db = system_font_database();
        let embeddable = resolve_font_candidates(db, "monospace", 0)
            .into_iter()
            .any(|id| {
                let Some(info) = db.face(id) else {
                    return false;
                };
                let Some((data, _face_index)) =
                    db.with_face_data(id, |data, index| (data.to_vec(), index))
                else {
                    return false;
                };
                EmbeddedFont::from_bytes(data, &info.post_script_name).is_some()
            });
        if !embeddable {
            return;
        }
        let context = PrintContext {
            font_family: Some("monospace"),
            ..PrintContext::default()
        };
        let settings = PrintSettings {
            line_numbers: false,
            ..PrintSettings::default()
        };
        let pdf = text_to_pdf_with_context("fn main()", "t", &context, Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/FontFile2"), "{s}");
        assert!(s.contains("/CIDFontType2"), "{s}");
        // Body text must use the embedded font rather than CJK fallback.
        assert!(!s.contains(&hex_text("fn main()")), "{s}");
    }

    #[test]
    fn rejects_ttc_and_invalid_font_data() {
        assert!(EmbeddedFont::from_bytes(b"ttcf\x00\x01\x00\x00".to_vec(), "x").is_none());
        assert!(EmbeddedFont::from_bytes(vec![0; 16], "x").is_none());
    }

    #[test]
    fn ttc_extracts_selects_subsets_and_embeds_truetype_face() {
        let face_a_glyphs = vec![
            test_simple_glyph(0, 0, 100, 100),
            test_simple_glyph(10, 10, 110, 110),
            test_simple_glyph(20, 20, 120, 120),
        ];
        let face_b_glyphs = vec![
            test_simple_glyph(0, 0, 100, 100),
            test_simple_glyph(10, 10, 110, 110),
            test_simple_glyph(20, 20, 120, 120),
            test_simple_glyph(30, 30, 130, 130),
        ];
        let face_a = test_sfnt_with_extra_tables(
            &face_a_glyphs,
            vec![
                (*b"cmap", test_cmap_table(&[('A', 1), ('B', 2)])),
                (*b"name", test_name_table("TtcFaceA")),
            ],
        );
        let face_b = test_sfnt_with_extra_tables(
            &face_b_glyphs,
            vec![
                (*b"cmap", test_cmap_table(&[('A', 1), ('B', 2), ('C', 3)])),
                (*b"name", test_name_table("TtcFaceB")),
            ],
        );
        let ttc = build_test_ttc(&[face_a, face_b]);
        assert!(ttc.starts_with(b"ttcf"));

        let extracted_a = extract_ttc_face(&ttc, 0).expect("face A");
        let extracted_b = extract_ttc_face(&ttc, 1).expect("face B");
        assert!(!extracted_a.starts_with(b"ttcf"));
        assert_valid_sfnt_structure(&extracted_a);
        assert_valid_sfnt_structure(&extracted_b);
        assert_eq!(SfntFace::parse(&extracted_a).unwrap().number_of_glyphs(), 3);
        assert_eq!(SfntFace::parse(&extracted_b).unwrap().number_of_glyphs(), 4);

        // Without a matching name the first embeddable face is selected.
        let first = EmbeddedFont::from_bytes(ttc.clone(), "").expect("first face");
        assert!(!first.data.starts_with(b"ttcf"));
        assert_eq!(SfntFace::parse(&first.data).unwrap().number_of_glyphs(), 3);

        // A matching PostScript name selects that face from the collection.
        let mut second = EmbeddedFont::from_bytes(ttc, "TtcFaceB").expect("named TTC face");
        assert_eq!(second.base_name, "TtcFaceB");
        let second_face = SfntFace::parse(&second.data).expect("standalone second face");
        assert_eq!(second_face.number_of_glyphs(), 4);
        assert_eq!(second_face.glyph_index('A'), Some(1));
        assert_eq!(second_face.glyph_index('C'), Some(3));
        assert_eq!(second_face.glyph_hor_advance(3), Some(503));

        let requested = BTreeSet::from([1u16]);
        let subset = subset_truetype_font(&second.data, &requested).expect("TTC face subset");
        assert!(subset.len() < second.data.len());
        assert_valid_sfnt_structure(&subset);
        let subset_face = SfntFace::parse(&subset).expect("subset face");
        assert_eq!(subset_face.number_of_glyphs(), 4);
        assert_eq!(subset_face.glyph_index('A'), Some(1));
        assert_eq!(
            subset_face.glyph_bounding_box(1),
            second_face.glyph_bounding_box(1)
        );
        assert!(subset_face.glyph_bounding_box(3).is_none());

        second.usage.widths.insert(1, 501);
        second.usage.unicode.insert(1, 'A');
        let mut doc = PdfDocument::new();
        emit_embedded_font(&mut doc, &second);
        let pdf = doc.finish("ttc-embed");
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/Subtype /CIDFontType2"), "{s}");
        assert!(s.contains("/CIDToGIDMap /Identity"), "{s}");
        assert!(s.contains("/FontFile2"), "{s}");
        assert!(s.contains("/W [1 [501]]"), "{s}");
        assert!(s.contains("<0001> <0041>"), "{s}");
        assert!(s.contains("+TtcFaceB"), "{s}");
        assert!(s.contains(&format!("/Length1 {}", subset.len())), "{s}");
    }

    #[test]
    fn ttc_cff_faces_fall_back_and_skip_to_embeddable_truetype_face() {
        let glyphs = vec![
            test_simple_glyph(0, 0, 100, 100),
            test_simple_glyph(20, 20, 120, 120),
        ];
        let cff_face = test_sfnt_with_extra_tables(
            &glyphs,
            vec![
                (*b"cff ", vec![0u8; 4]),
                (*b"name", test_name_table("TtcCff")),
            ],
        );
        let (_version, tables) = parse_sfnt_tables(&cff_face).expect("cff tables");
        let otto_tables: Vec<([u8; 4], Vec<u8>)> = tables
            .iter()
            .map(|table| (table.tag, table.data.to_vec()))
            .collect();
        let cff_otto =
            build_standalone_sfnt(u32::from_be_bytes(*b"OTTO"), otto_tables).expect("OTTO sfnt");
        assert!(SfntFace::parse(&cff_otto).is_some());
        assert!(EmbeddedFont::from_bytes(cff_otto, "OttoCff").is_none());

        let cff_only = build_test_ttc(std::slice::from_ref(&cff_face));
        assert!(extract_ttc_face(&cff_only, 0).is_some());
        assert!(EmbeddedFont::from_bytes(cff_only.clone(), "").is_none());
        assert!(EmbeddedFont::from_bytes(cff_only, "TtcCff").is_none());

        let ttf_face = test_sfnt_with_extra_tables(
            &glyphs,
            vec![
                (*b"cmap", test_cmap_table(&[('A', 1), ('B', 2)])),
                (*b"name", test_name_table("TtcTrue")),
            ],
        );
        let mixed = build_test_ttc(&[cff_face, ttf_face]);
        // A name that matches the CFF face must not silently pick another face.
        assert!(EmbeddedFont::from_bytes(mixed.clone(), "TtcCff").is_none());
        let font = EmbeddedFont::from_bytes(mixed, "").expect("first embeddable TrueType face");
        assert_eq!(SfntFace::parse(&font.data).unwrap().number_of_glyphs(), 2);
        assert_eq!(font.base_name, "EmbeddedFont");
    }

    #[test]
    fn variable_truetype_embeds_default_instance_without_variation_tables() {
        let glyphs = vec![
            test_simple_glyph(0, 0, 100, 100),
            test_simple_glyph(10, 10, 110, 110),
            test_simple_glyph(20, 20, 120, 120),
        ];
        let mut fvar = vec![0u8; 16];
        fvar[0..2].copy_from_slice(&1u16.to_be_bytes());
        fvar[4..6].copy_from_slice(&16u16.to_be_bytes());
        let variable_font = test_sfnt_with_extra_tables(
            &glyphs,
            vec![
                (*b"cmap", test_cmap_table(&[('A', 1), ('B', 2)])),
                (*b"name", test_name_table("VarFace")),
                (*b"fvar", fvar),
                (*b"gvar", vec![0u8; 8]),
            ],
        );
        assert!(SfntFace::parse(&variable_font).unwrap().has_table(b"fvar"));
        let font =
            EmbeddedFont::from_bytes(variable_font.clone(), "VarFace").expect("default instance");
        assert!(!font.data.starts_with(b"ttcf"));
        assert_valid_sfnt_structure(&font.data);
        let face = SfntFace::parse(&font.data).expect("static face");
        assert!(!face.has_table(b"fvar"));
        assert!(!face.has_table(b"gvar"));
        assert!(face.has_table(b"glyf"));
        assert_eq!(face.glyph_index('A'), Some(1));
        let subset = subset_truetype_font(&font.data, &BTreeSet::from([1u16])).expect("subset");
        assert_valid_sfnt_structure(&subset);

        let ttc = build_test_ttc(&[variable_font]);
        let from_ttc = EmbeddedFont::from_bytes(ttc, "VarFace").expect("variable TTC face");
        assert!(!SfntFace::parse(&from_ttc.data).unwrap().has_table(b"fvar"));

        let cff2_variable = test_sfnt_with_extra_tables(
            &glyphs,
            vec![(*b"CFF2", vec![0u8; 4]), (*b"fvar", vec![0u8; 16])],
        );
        assert!(EmbeddedFont::from_bytes(cff2_variable, "Cff2Var").is_none());
    }

    #[test]
    fn variable_truetype_with_no_subsetting_keeps_variation_tables() {
        let glyphs = vec![
            test_simple_glyph(0, 0, 100, 100),
            test_simple_glyph(10, 10, 110, 110),
            test_simple_glyph(20, 20, 120, 120),
        ];
        let mut fvar = vec![0u8; 16];
        fvar[0..2].copy_from_slice(&1u16.to_be_bytes());
        fvar[4..6].copy_from_slice(&16u16.to_be_bytes());
        let variable_font = test_add_os2_fs_type(
            &test_sfnt_with_extra_tables(
                &glyphs,
                vec![
                    (*b"cmap", test_cmap_table(&[('A', 1), ('B', 2)])),
                    (*b"name", test_name_table("VarNoSubset")),
                    (*b"fvar", fvar),
                    (*b"gvar", vec![0u8; 8]),
                ],
            ),
            0x0100,
        );
        let mut font = EmbeddedFont::from_bytes(variable_font.clone(), "VarNoSubset")
            .expect("variable font with no subsetting");
        assert!(font.no_subsetting);
        assert_eq!(font.data, variable_font);
        let face = SfntFace::parse(&font.data).expect("full variable font");
        assert!(face.has_table(b"fvar"));
        assert!(face.has_table(b"gvar"));
        assert_eq!(face.glyph_index('A'), Some(1));
        assert!(subset_truetype_font(&font.data, &BTreeSet::from([1u16])).is_some());

        test_used_font_columns(&mut font, 1, 'A');
        let mut doc = PdfDocument::new();
        emit_embedded_font(&mut doc, &font);
        let pdf = doc.finish("var-no-subset");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/BaseFont /VarNoSubset "), "{text}");
        assert!(
            !text
                .lines()
                .any(|line| line.contains("/BaseFont /") && line.contains('+')),
            "{text}"
        );
        assert!(
            text.contains(&format!("/Length1 {}", variable_font.len())),
            "{text}"
        );
        assert!(
            pdf.windows(variable_font.len())
                .any(|window| window == variable_font.as_slice())
        );
    }

    #[test]
    fn ttc_no_subsetting_face_embeds_full_extracted_face() {
        let glyphs = vec![
            test_simple_glyph(0, 0, 100, 100),
            test_simple_glyph(20, 20, 120, 120),
            test_simple_glyph(40, 40, 140, 140),
        ];
        let face = test_add_os2_fs_type(
            &test_sfnt_with_extra_tables(
                &glyphs,
                vec![
                    (*b"cmap", test_cmap_table(&[('A', 1), ('B', 2), ('C', 3)])),
                    (*b"name", test_name_table("NoSubsetTtc")),
                ],
            ),
            0x0100,
        );
        let ttc = build_test_ttc(&[face]);
        let extracted = extract_ttc_face(&ttc, 0).expect("extracted face");
        let mut font = EmbeddedFont::from_bytes(ttc, "NoSubsetTtc").expect("no-subset TTC face");
        assert!(font.no_subsetting);
        assert_eq!(font.data, extracted);
        let used = BTreeSet::from([1u16]);
        let expected_subset =
            subset_truetype_font(&extracted, &used).expect("TTC face would subset");
        assert!(expected_subset.len() < extracted.len());
        test_used_font_columns(&mut font, 1, 'A');
        let mut doc = PdfDocument::new();
        emit_embedded_font(&mut doc, &font);
        let pdf = doc.finish("ttc-no-subset");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/BaseFont /NoSubsetTtc "), "{text}");
        assert!(
            !text
                .lines()
                .any(|line| line.contains("/BaseFont /") && line.contains('+')),
            "{text}"
        );
        assert!(
            text.contains(&format!("/Length1 {}", extracted.len())),
            "{text}"
        );
        assert!(
            !text.contains(&format!("/Length1 {}", expected_subset.len())),
            "{text}"
        );
        assert!(
            pdf.windows(extracted.len())
                .any(|window| window == extracted.as_slice())
        );
    }

    #[test]
    fn ttc_respects_fs_type_and_rejects_malformed_collections() {
        let glyphs = vec![
            test_simple_glyph(0, 0, 100, 100),
            test_simple_glyph(20, 20, 120, 120),
        ];
        let restricted = test_sfnt_with_fs_type(0x0002);
        let allowed =
            test_sfnt_with_extra_tables(&glyphs, vec![(*b"name", test_name_table("AllowedTtc"))]);
        let ttc = build_test_ttc(&[restricted, allowed]);
        assert!(EmbeddedFont::from_bytes(ttc.clone(), "").is_some());
        let extracted = extract_ttc_face(&ttc, 0).expect("restricted face extract");
        assert!(EmbeddedFont::from_bytes(extracted, "Restricted").is_none());
        assert!(extract_ttc_face(&ttc, 2).is_none());
        assert!(EmbeddedFont::from_bytes(test_sfnt_with_fs_type(0x0200), "Bitmap").is_none());

        // Malformed headers, offsets and truncated table data fall back safely.
        let mut zero_faces = b"ttcf\x00\x01\x00\x00".to_vec();
        zero_faces.extend_from_slice(&0u32.to_be_bytes());
        assert!(ttc_face_count(&zero_faces).is_none());
        assert!(EmbeddedFont::from_bytes(zero_faces, "x").is_none());

        let mut bad_version = b"ttcf\x00\x03\x00\x00".to_vec();
        bad_version.extend_from_slice(&1u32.to_be_bytes());
        bad_version.extend_from_slice(&12u32.to_be_bytes());
        assert!(ttc_face_count(&bad_version).is_none());

        let mut missing_offsets = b"ttcf\x00\x01\x00\x00".to_vec();
        missing_offsets.extend_from_slice(&1u32.to_be_bytes());
        assert!(ttc_face_count(&missing_offsets).is_none());
        assert!(EmbeddedFont::from_bytes(missing_offsets.clone(), "x").is_none());

        let mut bad_offset = missing_offsets;
        bad_offset.extend_from_slice(&0xFFFFu32.to_be_bytes());
        assert!(extract_ttc_face(&bad_offset, 0).is_none());
        assert!(EmbeddedFont::from_bytes(bad_offset, "x").is_none());

        let mut truncated = ttc.clone();
        truncated.truncate(truncated.len() - 8);
        assert!(extract_ttc_face(&truncated, 1).is_none());
        assert!(EmbeddedFont::from_bytes(truncated, "AllowedTtc").is_none());
    }

    #[test]
    fn escapes_parentheses_and_non_latin1() {
        assert_eq!(escape("a(b)c\\"), "a\\(b\\)c\\\\");
        assert_eq!(escape("日本"), "??");
    }
}
