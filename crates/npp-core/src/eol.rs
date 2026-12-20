//! Line ending (EOL) handling.
//!
//! Notepad++ exposes Scintilla's three EOL modes: Unix (LF), Windows (CR LF)
//! and Macintosh (CR). Internally the Rust port stores text with LF only and
//! keeps a per-line list of original line endings (the equivalent of
//! Scintilla's per-line `lineEnd` types), so mixed-EOL files round-trip
//! without losing their line endings.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Eol {
    Lf,
    CrLf,
    Cr,
}

impl Eol {
    /// Label shown in the status bar, matching Notepad++ naming.
    pub fn label(self) -> &'static str {
        match self {
            Eol::Lf => "Unix (LF)",
            Eol::CrLf => "Windows (CR LF)",
            Eol::Cr => "Macintosh (CR)",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        match label {
            "Unix (LF)" => Some(Eol::Lf),
            "Windows (CR LF)" => Some(Eol::CrLf),
            "Macintosh (CR)" => Some(Eol::Cr),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Eol::Lf => "\n",
            Eol::CrLf => "\r\n",
            Eol::Cr => "\r",
        }
    }

    /// Default EOL for new documents: CRLF on Windows (like Notepad++),
    /// LF on other platforms.
    pub fn default_for_platform() -> Self {
        if cfg!(windows) { Eol::CrLf } else { Eol::Lf }
    }
}

/// Detect the first line ending in `text`.
pub fn detect_eol(text: &str) -> Option<Eol> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                return Some(if bytes.get(i + 1) == Some(&b'\n') {
                    Eol::CrLf
                } else {
                    Eol::Cr
                });
            }
            b'\n' => return Some(Eol::Lf),
            _ => i += 1,
        }
    }
    None
}

/// Convert CRLF and lone CR to LF.
pub fn normalize_newlines(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

/// Convert LF-only text to `eol`.
pub fn apply_eol(text: &str, eol: Eol) -> String {
    match eol {
        Eol::Lf => text.to_owned(),
        Eol::CrLf => text.replace('\n', "\r\n"),
        Eol::Cr => text.replace('\n', "\r"),
    }
}

/// Normalize all line endings to LF and return them in order.
///
/// The returned vector has one entry per line break in the normalized text
/// (i.e. `normalized.matches('\n').count()`).
pub fn split_line_endings(text: &str) -> (String, Vec<Eol>) {
    if !text.contains('\r') {
        let endings = vec![Eol::Lf; text.bytes().filter(|&b| b == b'\n').count()];
        return (text.to_owned(), endings);
    }
    let mut out = String::with_capacity(text.len());
    let mut endings = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                    endings.push(Eol::CrLf);
                } else {
                    endings.push(Eol::Cr);
                }
                out.push('\n');
            }
            '\n' => {
                endings.push(Eol::Lf);
                out.push('\n');
            }
            other => out.push(other),
        }
    }
    (out, endings)
}

/// Rebuild text from LF-normalized `text` using per-line `endings`.
///
/// Missing entries (for lines added after loading) fall back to `default`.
pub fn apply_line_endings(text: &str, endings: &[Eol], default: Eol) -> String {
    if !text.contains('\n') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() + endings.len());
    let mut idx = 0;
    for c in text.chars() {
        if c == '\n' {
            let eol = endings.get(idx).copied().unwrap_or(default);
            out.push_str(eol.as_str());
            idx += 1;
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_each_eol() {
        assert_eq!(detect_eol("a\nb"), Some(Eol::Lf));
        assert_eq!(detect_eol("a\r\nb"), Some(Eol::CrLf));
        assert_eq!(detect_eol("a\rb"), Some(Eol::Cr));
        assert_eq!(detect_eol("abc"), None);
    }

    #[test]
    fn first_eol_wins() {
        assert_eq!(detect_eol("a\r\nb\nc"), Some(Eol::CrLf));
    }

    #[test]
    fn normalizes_and_applies() {
        assert_eq!(normalize_newlines("a\r\nb\rc\nd"), "a\nb\nc\nd");
        assert_eq!(apply_eol("a\nb", Eol::CrLf), "a\r\nb");
        assert_eq!(apply_eol("a\nb", Eol::Cr), "a\rb");
        assert_eq!(apply_eol("a\nb", Eol::Lf), "a\nb");
    }

    #[test]
    fn splits_and_reapplies_mixed_endings() {
        let (text, endings) = split_line_endings("a\r\nb\nc\rd");
        assert_eq!(text, "a\nb\nc\nd");
        assert_eq!(endings, vec![Eol::CrLf, Eol::Lf, Eol::Cr]);
        assert_eq!(apply_line_endings(&text, &endings, Eol::Lf), "a\r\nb\nc\rd");
        // Lines added later fall back to the default EOL.
        assert_eq!(
            apply_line_endings("a\nb\nc", &[Eol::CrLf], Eol::Lf),
            "a\r\nb\nc"
        );
    }
}
