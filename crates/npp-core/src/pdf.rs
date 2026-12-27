//! Minimal PDF writer used for "Print" (Notepad++'s `File > Print`).
//!
//! GPUI has no printing backend, so printing renders the document to a
//! multi-page PDF that is written to disk and handed to the system
//! viewer. This is a small, dependency-free PDF 1.4 writer.
//!
//! The font uses `/Type0` with `/Identity-H` encoding and a common CJK
//! font name (`/HeiseiMin-W3`). Latin-1 characters are written as 1-byte
//! literals; CJK characters are written as UTF-16BE hex strings. Most PDF
//! viewers have a CJK fallback font, so no font subset is embedded.
//!
//! # Limitations
//!
//! - No embedded font subset — the viewer must have a CJK font available.
//! - Header/footer font names and styles are stored for `config.xml` parity but
//!   the PDF writer uses the single embedded fallback font for all text.

use std::path::Path;

/// Header/footer expansion context (path and localized date/time strings).
#[derive(Debug, Clone, Copy, Default)]
pub struct PrintContext<'a> {
    pub file_path: Option<&'a Path>,
    pub short_date: &'a str,
    pub long_date: &'a str,
    pub time: &'a str,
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

struct PageGeometry {
    pw: i32,
    ph: i32,
    content_top: f32,
    content_bottom: f32,
    leading: f32,
    lines_per_page: usize,
    chars_per_line: usize,
    gutter_width: usize,
    header_present: bool,
    footer_present: bool,
    header_fs: i32,
    footer_fs: i32,
    header_y: f32,
    footer_y: f32,
}

impl PageGeometry {
    fn new(settings: &PrintSettings, source_line_count: usize) -> Self {
        let (pw, ph) = settings.paper.dimensions();
        let fs = settings.font_size.max(1);
        let leading = ((fs as f32 * 1.2).round() as i32).max(1) as f32;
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
        let header_top_margin = (ph - settings.margin_top) as f32;
        let footer_bottom_margin = settings.margin_bottom as f32;
        let header_baseline = (ph as f32) - 4.0 - header_fs as f32 * 0.8;
        let header_bottom = header_baseline - header_fs as f32 * 0.2;
        let content_top = if header_present {
            header_top_margin.min(header_bottom - body_fs * 0.8 - 4.0)
        } else {
            header_top_margin
        };
        let footer_baseline = 4.0 + footer_fs as f32 * 0.2;
        let footer_top = footer_baseline + footer_fs as f32 * 0.8;
        let content_bottom = if footer_present {
            footer_bottom_margin.max(footer_top + body_fs * 0.2 + 4.0)
        } else {
            footer_bottom_margin
        };
        let available = (content_top - content_bottom).max(leading);
        let lines_per_page = ((available / leading).floor() as usize).max(1);
        let char_w = (fs as f32 * 0.6).max(1.0);
        let total_cols = (((pw - settings.margin_left - settings.margin_right).max(1) as f32)
            / char_w)
            .floor()
            .max(1.0) as usize;
        let gutter_width = if settings.line_numbers {
            source_line_count.max(1).to_string().len() + 1
        } else {
            0
        };
        let chars_per_line = total_cols.saturating_sub(gutter_width).max(1);
        let header_y = header_baseline;
        let footer_y = footer_baseline;
        Self {
            pw,
            ph,
            content_top,
            content_bottom,
            leading,
            lines_per_page,
            chars_per_line,
            gutter_width,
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
    let g = PageGeometry::new(&s, source_lines);
    let all_pages = layout_pages(text, &s, &g);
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

    // Object numbers: 1 catalog, 2 pages, 3 font, then per page:
    // content = 4 + 2*i, page = 5 + 2*i.
    let total_objs = 3 + 2 * n_pages;
    let mut out: Vec<u8> = Vec::new();
    let mut offsets: Vec<usize> = vec![0; total_objs + 1];
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    // 1: Catalog
    write_obj(
        &mut out,
        &mut offsets,
        1,
        b"<< /Type /Catalog /Pages 2 0 R >>",
    );
    // 2: Pages
    let kids: Vec<String> = (0..n_pages).map(|i| format!("{} 0 R", 5 + 2 * i)).collect();
    let pages_body = format!(
        "<< /Type /Pages /Kids [{}] /Count {n_pages} >>",
        kids.join(" ")
    );
    write_obj(&mut out, &mut offsets, 2, pages_body.as_bytes());
    // 3: Font — Type0 CIDFont with Identity-H encoding for CJK support.
    // The font name is a standard CJK fallback that most PDF viewers recognise.
    write_obj(
        &mut out,
        &mut offsets,
        3,
        b"<< /Type /Font /Subtype /Type0 /Encoding /Identity-H \
           /BaseFont /HeiseiMin-W3 \
           /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 \
             /BaseFont /HeiseiMin-W3 \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 5 >> \
             /DW 1000 >>] \
        >>",
    );
    // 4..: page content + page objects (original page numbers preserved
    // for $(CURRENT_PRINTING_PAGE), like upstream Printer.cpp).
    for (i, &page_index) in selected.iter().enumerate() {
        let page_lines = &all_pages[page_index];
        let content = content_stream(page_lines, page_index + 1, title, context, &s, &g);
        let content_num = 4 + 2 * i;
        let page_num = 5 + 2 * i;
        let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        stream.extend_from_slice(&content);
        stream.extend_from_slice(b"\nendstream");
        write_obj(&mut out, &mut offsets, content_num, &stream);
        let page_body = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw} {ph}] \
             /Resources << /Font << /F1 3 0 R >> >> /Contents {content_num} 0 R >>",
            pw = g.pw,
            ph = g.ph
        );
        write_obj(&mut out, &mut offsets, page_num, page_body.as_bytes());
    }

    // Cross-reference table.
    let xref_offset = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", total_objs + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in &offsets[1..] {
        out.extend_from_slice(format!("{:010} 00000 n \n", offset).as_bytes());
    }
    let title = escape(title);
    let trailer = format!(
        "trailer\n<< /Size {} /Root 1 0 R /Info << /Title ({title}) /Producer (notepadpp-rs) >> >>\nstartxref\n{xref_offset}\n%%EOF\n",
        total_objs + 1
    );
    out.extend_from_slice(trailer.as_bytes());
    out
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
    let g = PageGeometry::new(&s, source_lines);
    let pages = layout_pages(text, &s, &g);
    let total_pages = pages.len().max(1);
    let total_lines = pages.iter().map(Vec::len).sum();
    let first = pages.first().cloned().unwrap_or_default();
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

fn layout_pages(text: &str, settings: &PrintSettings, g: &PageGeometry) -> Vec<Vec<String>> {
    let mut pages: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut line_no = 0usize;
    let mut pending_break = false;
    let emit = |line: String, pages: &mut Vec<Vec<String>>, current: &mut Vec<String>| {
        if current.len() >= g.lines_per_page {
            pages.push(std::mem::take(current));
        }
        current.push(line);
    };
    let flush = |pages: &mut Vec<Vec<String>>, current: &mut Vec<String>| {
        if !current.is_empty() {
            pages.push(std::mem::take(current));
        }
    };
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw).replace('\t', "    ");
        line_no += 1;
        let normalized: Vec<String> = if settings.form_feed_page_break {
            raw.split('\x0C').map(str::to_string).collect()
        } else {
            vec![raw.replace('\x0C', " ")]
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
            let chunks = wrap_chunks(part, g.chars_per_line);
            for (chunk_index, chunk) in chunks.into_iter().enumerate() {
                let first_of_source_line = part_index == 0 && chunk_index == 0;
                let line = if g.gutter_width > 0 {
                    if first_of_source_line {
                        let digits = g.gutter_width.saturating_sub(1);
                        format!("{line_no:>digits$} {chunk}")
                    } else {
                        format!("{}{chunk}", " ".repeat(g.gutter_width))
                    }
                } else {
                    chunk
                };
                emit(line, &mut pages, &mut current);
            }
        }
    }
    flush(&mut pages, &mut current);
    if pages.is_empty() {
        pages.push(vec![String::new()]);
    }
    pages
}

fn wrap_chunks(line: &str, cpl: usize) -> Vec<String> {
    let cpl = cpl.max(1);
    if line.is_empty() {
        return vec![String::new()];
    }
    let chars: Vec<char> = line.chars().collect();
    chars
        .chunks(cpl)
        .map(|chunk| chunk.iter().collect())
        .collect()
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

fn write_obj(out: &mut Vec<u8>, offsets: &mut [usize], num: usize, body: &[u8]) {
    offsets[num] = out.len();
    out.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
    out.extend_from_slice(body);
    out.extend_from_slice(b"\nendobj\n");
}

fn content_stream(
    lines: &[String],
    page_num: usize,
    title: &str,
    context: &PrintContext<'_>,
    settings: &PrintSettings,
    g: &PageGeometry,
) -> Vec<u8> {
    debug_assert!(g.content_top >= g.content_bottom);
    let mut buf: Vec<u8> = Vec::new();
    // Body text.
    buf.extend_from_slice(
        format!(
            "BT\n/F1 {} Tf\n{:.1} TL\n{} {:.2} Td\n",
            settings.font_size, g.leading, settings.margin_left, g.content_top
        )
        .as_bytes(),
    );
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            buf.extend_from_slice(b"T*\n");
        }
        push_hex_tj(&mut buf, line);
    }
    buf.extend_from_slice(b"ET\n");

    let left = settings.margin_left as f32 + 5.0;
    let right = (g.pw - settings.margin_right) as f32;
    let center = (left + right) / 2.0;
    if g.header_present {
        let parts = [
            (&settings.header_left, TextAnchor::Left, 0.0f32),
            (&settings.header_middle, TextAnchor::Center, 0.0),
            (&settings.header_right, TextAnchor::Right, 0.0),
        ];
        for (template, anchor, _) in parts {
            let text = expand_tokens(template, page_num, title, context);
            if text.is_empty() {
                continue;
            }
            let width = approx_text_width(&text, g.header_fs);
            let x = match anchor {
                TextAnchor::Left => left,
                TextAnchor::Center => center - width / 2.0,
                TextAnchor::Right => right - width,
            };
            push_text_at(&mut buf, x, g.header_y, g.header_fs, &text);
        }
    }
    if g.footer_present {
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
            let width = approx_text_width(&text, g.footer_fs);
            let x = match anchor {
                TextAnchor::Left => left,
                TextAnchor::Center => center - width / 2.0,
                TextAnchor::Right => right - width,
            };
            push_text_at(&mut buf, x, g.footer_y, g.footer_fs, &text);
        }
    }
    buf
}

enum TextAnchor {
    Left,
    Center,
    Right,
}

fn push_text_at(buf: &mut Vec<u8>, x: f32, y: f32, size: i32, text: &str) {
    if text.is_empty() {
        return;
    }
    buf.extend_from_slice(format!("BT\n/F1 {} Tf\n{:.2} {:.2} Td\n", size.max(1), x, y).as_bytes());
    push_hex_tj(buf, text);
    buf.extend_from_slice(b"ET\n");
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

fn approx_text_width(text: &str, size: i32) -> f32 {
    text.chars()
        .map(|ch| {
            if ch.is_ascii() {
                size as f32 * 0.6
            } else {
                size as f32
            }
        })
        .sum()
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
        };
        let pdf = text_to_pdf_with_context(text, "doc.txt", &context, Some(&settings));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains(&hex_text("1 alpha")), "{s}");
        assert!(s.contains(&hex_text("2 beta")), "{s}");
        assert!(s.contains(&hex_text("/work/doc.txt")), "{s}");
        assert!(s.contains(&hex_text("-1-")), "{s}");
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
        let g = PageGeometry::new(&settings, 1);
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
        let g = PageGeometry::new(&settings, source_lines);
        assert_eq!(g.gutter_width, 3);
        let pages = layout_pages(&text, &settings, &g);
        assert_eq!(pages.len(), 2, "{pages:?}");
        assert_eq!(pages[0][9], "10 l10");
        assert!(pages[1][0].starts_with("   "));
        assert_eq!(pages[1][0].trim_start(), "tail");
        for page in &pages {
            for line in page {
                assert!(
                    line.chars().count() <= g.chars_per_line + g.gutter_width,
                    "line too wide: {line:?}"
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
        assert!(s.contains(&hex_text("p1")));
        assert!(s.contains(&hex_text("p2")));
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
        assert!(s.contains(&hex_text("p2")));
        assert!(s.contains(&hex_text("p3")));
        assert!(!s.contains(&hex_text("p1")));
        assert!(!s.contains(&hex_text("p4")));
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
    fn escapes_parentheses_and_non_latin1() {
        assert_eq!(escape("a(b)c\\"), "a\\(b\\)c\\\\");
        assert_eq!(escape("日本"), "??");
    }
}
