//! Minimal PDF writer used for "Print" (Notepad++'s `File > Print`).
//!
//! GPUI has no printing backend, so printing renders the document to a
//! single-font PDF that is written to disk and handed to the system
//! viewer. This is a small, dependency-free PDF 1.4 writer.
//!
//! The font uses `/Type0` with `/Identity-H` encoding and a common CJK
//! font name (`/HeiseiMin-W3`).  Latin-1 characters are written as 1-byte
//! literals; CJK characters are written as UTF-16BE hex strings.  Most
//! PDF viewers have a CJK fallback font, so no font subset is embedded.
//!
//! # Limitations
//!
//! - No embedded font subset — the viewer must have a CJK font available.
//! - Header, footer and page-range settings are not yet implemented.

/// Print settings: paper size, margins, font size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PrintSettings {
    pub paper: PaperSize,
    pub margin_top: i32,
    pub margin_bottom: i32,
    pub margin_left: i32,
    pub margin_right: i32,
    pub font_size: i32,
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
        }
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

/// Render `text` to a multi-page PDF using Courier, with optional settings.
/// When `settings` is `None`, defaults (A4, 50pt margins, 10pt font) are used.
pub fn text_to_pdf(text: &str, title: &str, settings: Option<&PrintSettings>) -> Vec<u8> {
    let s = settings.copied().unwrap_or_default().sanitized();
    let (pw, ph) = s.paper.dimensions();
    let fs = s.font_size.max(1);
    let leading = ((fs as f32 * 1.2).round() as i32).max(1);
    let ml = s.margin_left;
    let mr = s.margin_right;
    let mt = s.margin_top;
    let mb = s.margin_bottom;
    let cpl = ((pw - ml - mr).max(1) / (fs * 6 / 10).max(1)).max(1) as usize;
    let lines = wrap_lines(text, cpl);
    let avail_h = (ph - mt - mb).max(1);
    let lpp = (avail_h / leading).max(1) as usize;
    let pages: Vec<&[String]> = lines.chunks(lpp).collect();
    let n_pages = pages.len();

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
    // 4..: page content + page objects
    for (i, page_lines) in pages.iter().enumerate() {
        let content = content_stream(page_lines, &s);
        let content_num = 4 + 2 * i;
        let page_num = 5 + 2 * i;
        let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        stream.extend_from_slice(&content);
        stream.extend_from_slice(b"\nendstream");
        write_obj(&mut out, &mut offsets, content_num, &stream);
        let page_body = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw} {ph}] \
             /Resources << /Font << /F1 3 0 R >> >> /Contents {content_num} 0 R >>"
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

/// One page's content stream: text at top-left margin, one `Tj` per line.
/// Text is written as UTF-16BE hex strings for CJK compatibility.
fn content_stream(lines: &[String], settings: &PrintSettings) -> Vec<u8> {
    let (_, ph) = settings.paper.dimensions();
    let top = ph - settings.margin_top;
    let leading = (settings.font_size as f32 * 1.2).round() as i32;
    let mut buf = format!(
        "BT\n/F1 {} Tf\n{} TL\n{} {} Td\n",
        settings.font_size, leading, settings.margin_left, top
    )
    .into_bytes();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            buf.extend_from_slice(b"T*\n");
        }
        // Write as hex string (UTF-16BE) so CJK characters are preserved.
        buf.push(b'<');
        for ch in line.chars() {
            for code_unit in encode_utf16_be(ch) {
                buf.extend_from_slice(format!("{:04X}", code_unit).as_bytes());
            }
        }
        buf.extend_from_slice(b"> Tj\n");
    }
    buf.extend_from_slice(b"ET");
    buf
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

    #[test]
    fn produces_a_pdf_with_a_page_per_chunk() {
        let text = "line one\nline two\n";
        let pdf = text_to_pdf(text, "sample.txt", None);
        assert!(pdf.starts_with(b"%PDF-1.4"));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/Type /Catalog"));
        assert!(s.contains("/BaseFont /HeiseiMin-W3"));
        // Check for UTF-16BE hex text content (the CJK-capable format).
        // "line one" in UTF-16BE: l=006C i=0069 n=006E e=0065 ' '=0020 o=006F n=006E e=0065
        let hex_first_line = "006C0069006E00650020006F006E0065";
        assert!(
            s.contains(&format!("<{hex_first_line}> Tj")),
            "expected hex string for 'line one' in PDF output:\n{s}"
        );
        assert!(s.contains("%%EOF"));
        assert!(s.contains("/Count 1"));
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
    fn escapes_parentheses_and_non_latin1() {
        assert_eq!(escape("a(b)c\\"), "a\\(b\\)c\\\\");
        assert_eq!(escape("日本"), "??");
    }
}
