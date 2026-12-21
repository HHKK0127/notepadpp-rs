//! Minimal PDF writer used for "Print" (Notepad++'s `File > Print`).
//!
//! GPUI has no printing backend, so printing renders the document to a
//! single-font (Courier) PDF that is written to disk and handed to the system
//! viewer. This is a small, dependency-free PDF 1.4 writer covering one font
//! and plain text only; characters outside Latin-1 are replaced with `?`.

/// Page width / height in points (A4).
const PAGE_W: i32 = 595;
const PAGE_H: i32 = 842;
/// Page margins in points.
const MARGIN: i32 = 50;
/// Monospace font size and line leading in points.
const FONT_SIZE: i32 = 10;
const LEADING: i32 = 12;

/// Render `text` to a multi-page A4 PDF using Courier 10pt.
pub fn text_to_pdf(text: &str, title: &str) -> Vec<u8> {
    let lines_per_page = lines_per_page();
    let lines = wrap_lines(text);
    let pages: Vec<&[String]> = lines.chunks(lines_per_page).collect();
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
    // 3: Font
    write_obj(
        &mut out,
        &mut offsets,
        3,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>",
    );
    // 4..: page content + page objects
    for (i, page_lines) in pages.iter().enumerate() {
        let content = content_stream(page_lines);
        let content_num = 4 + 2 * i;
        let page_num = 5 + 2 * i;
        let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        stream.extend_from_slice(&content);
        stream.extend_from_slice(b"\nendstream");
        write_obj(&mut out, &mut offsets, content_num, &stream);
        let page_body = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] \
             /Resources << /Font << /F1 3 0 R >> >> /Contents {content_num} 0 R >>"
        );
        write_obj(&mut out, &mut offsets, page_num, page_body.as_bytes());
    }

    // Cross-reference table.
    let xref_offset = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", total_objs + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for num in 1..=total_objs {
        out.extend_from_slice(format!("{:010} 00000 n \n", offsets[num]).as_bytes());
    }
    let title = escape(title);
    let trailer = format!(
        "trailer\n<< /Size {} /Root 1 0 R /Info << /Title ({title}) /Producer (notepadpp-rs) >> >>\nstartxref\n{xref_offset}\n%%EOF\n",
        total_objs + 1
    );
    out.extend_from_slice(trailer.as_bytes());
    out
}

/// Number of text lines per page for the default layout.
pub fn lines_per_page() -> usize {
    ((PAGE_H - 2 * MARGIN) / LEADING).max(1) as usize
}

/// Characters that fit on one line for the default layout.
pub fn chars_per_line() -> usize {
    ((PAGE_W - 2 * MARGIN) / (FONT_SIZE * 6 / 10)).max(1) as usize
}

/// Expand tabs and hard-wrap `text` into print lines (shared with preview).
pub fn wrap_lines(text: &str) -> Vec<String> {
    let cpl = chars_per_line();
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

/// One page's content stream: text at the top-left margin, one `Tj` per line.
fn content_stream(lines: &[String]) -> Vec<u8> {
    let top = PAGE_H - MARGIN;
    let mut s = format!("BT\n/F1 {FONT_SIZE} Tf\n{LEADING} TL\n{MARGIN} {top} Td\n");
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            s.push_str("T*\n");
        }
        s.push('(');
        s.push_str(&escape(line));
        s.push_str(") Tj\n");
    }
    s.push_str("ET");
    s.into_bytes()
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
        let pdf = text_to_pdf(text, "sample.txt");
        assert!(pdf.starts_with(b"%PDF-1.4"));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/Type /Catalog"));
        assert!(s.contains("/BaseFont /Courier"));
        assert!(s.contains("(line one) Tj"));
        assert!(s.contains("%%EOF"));
        assert!(s.contains("/Count 1"));
    }

    #[test]
    fn long_documents_get_multiple_pages() {
        let text = (0..200)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let pdf = text_to_pdf(&text, "big");
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/Count 4"), "expected 4 pages: {s}");
    }

    #[test]
    fn escapes_parentheses_and_non_latin1() {
        assert_eq!(escape("a(b)c\\"), "a\\(b\\)c\\\\");
        assert_eq!(escape("日本"), "??");
    }
}
