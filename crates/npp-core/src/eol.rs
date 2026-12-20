//! Line ending (EOL) handling.
//!
//! Notepad++ exposes Scintilla's three EOL modes: Unix (LF), Windows (CR LF)
//! and Macintosh (CR). Internally the Rust port stores text with LF only and
//! converts on load/save. Mixed-EOL files are normalized on load (the first
//! detected EOL wins); per-line EOL preservation is a planned port of
//! Scintilla's line-end model.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
}
