//! Document: path, text, encoding, EOL and language.
//!
//! The text is always stored as LF-normalized UTF-8 in memory. Encoding and
//! EOL are applied when reading from and writing to bytes.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::encoding::{self, Encoding};
use crate::eol::{self, Eol};
use crate::language::{self, Language};

#[derive(Debug, Clone)]
pub struct Document {
    path: Option<PathBuf>,
    text: String,
    encoding: Encoding,
    eol: Eol,
    /// Original line ending for each line break in `text` (empty = use `eol`).
    line_endings: Vec<Eol>,
    language: Language,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// New empty document with platform-default EOL and UTF-8 encoding.
    pub fn new() -> Self {
        Self {
            path: None,
            text: String::new(),
            encoding: Encoding::Utf8,
            eol: Eol::default_for_platform(),
            line_endings: Vec::new(),
            language: Language::plain(),
        }
    }

    /// Build a document from raw file bytes (encoding and EOL are detected).
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let encoding = encoding::detect_encoding(bytes);
        let decoded = encoding::decode(bytes, encoding);
        let (text, line_endings) = eol::split_line_endings(&decoded);
        let eol = line_endings
            .first()
            .copied()
            .unwrap_or_else(Eol::default_for_platform);
        Self {
            path: None,
            text,
            encoding,
            eol,
            line_endings,
            language: Language::plain(),
        }
    }

    /// Build a document from in-memory text (assumed LF-normalized).
    pub fn from_text(text: impl Into<String>) -> Self {
        Self {
            path: None,
            text: text.into(),
            ..Self::new()
        }
    }

    /// Read a file from disk.
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let bytes = fs::read(path)?;
        let mut doc = Self::from_bytes(&bytes);
        doc.path = Some(path.to_path_buf());
        doc.language = language::detect_language(Some(path));
        Ok(doc)
    }

    /// Bytes that would be written to disk (EOL applied, encoding applied).
    ///
    /// If the document uses a code page (ANSI or an explicit `CodePage`) but
    /// contains characters that cannot be represented in it, it is saved as
    /// UTF-8 instead of silently losing data.
    pub fn to_bytes(&self) -> Vec<u8> {
        let text = eol::apply_line_endings(&self.text, &self.line_endings, self.eol);
        if self.encoding.is_code_page() && !encoding::can_encode(&text, self.encoding) {
            return encoding::encode(&text, Encoding::Utf8);
        }
        encoding::encode(&text, self.encoding)
    }

    /// Write the document to `path` and remember it as the document's path.
    pub fn save_to(&mut self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        fs::write(path, self.to_bytes())?;
        self.path = Some(path.to_path_buf());
        self.language = language::detect_language(Some(path));
        Ok(())
    }

    /// Write the document to its current path.
    pub fn save(&mut self) -> io::Result<()> {
        let path = self
            .path
            .clone()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "document has no path"))?;
        self.save_to(path)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn set_path(&mut self, path: Option<PathBuf>) {
        self.language = language::detect_language(path.as_deref());
        self.path = path;
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: String) {
        self.line_endings = vec![self.eol; text.bytes().filter(|&b| b == b'\n').count()];
        self.text = text;
    }

    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    pub fn set_encoding(&mut self, encoding: Encoding) {
        self.encoding = encoding;
    }

    pub fn eol(&self) -> Eol {
        self.eol
    }

    /// Convert the whole document to `eol` (also replaces per-line endings).
    pub fn set_eol(&mut self, eol: Eol) {
        self.eol = eol;
        self.line_endings = vec![eol; self.text.bytes().filter(|&b| b == b'\n').count()];
    }

    /// Per-line line endings (one per line break in [`Self::text`]).
    pub fn line_endings(&self) -> &[Eol] {
        &self.line_endings
    }

    pub fn set_line_endings(&mut self, endings: Vec<Eol>) {
        self.line_endings = endings;
    }

    /// Line ending of `line` (0-based), or `None` if the line has no terminator.
    pub fn line_ending(&self, line: usize) -> Option<Eol> {
        self.line_endings.get(line).copied()
    }

    pub fn language(&self) -> Language {
        self.language
    }

    pub fn set_language(&mut self, language: Language) {
        self.language = language;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_eol_and_encoding_from_bytes() {
        let bytes = b"\xFF\xFEh\0i\0\r\0\n\0";
        let doc = Document::from_bytes(bytes);
        assert_eq!(doc.encoding(), Encoding::Utf16Le);
        assert_eq!(doc.eol(), Eol::CrLf);
        assert_eq!(doc.text(), "hi\n");
    }

    #[test]
    fn roundtrips_crlf_utf8bom() {
        let mut doc = Document::from_text("line1\nline2\n");
        doc.set_eol(Eol::CrLf);
        doc.set_encoding(Encoding::Utf8Bom);
        let bytes = doc.to_bytes();
        assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
        let loaded = Document::from_bytes(&bytes);
        assert_eq!(loaded.eol(), Eol::CrLf);
        assert_eq!(loaded.encoding(), Encoding::Utf8Bom);
        assert_eq!(loaded.text(), "line1\nline2\n");
    }

    #[test]
    fn ansi_upgrades_to_utf8_when_needed() {
        let mut doc = Document::from_text("日本語");
        doc.set_encoding(Encoding::Ansi);
        let bytes = doc.to_bytes();
        assert_eq!(Document::from_bytes(&bytes).encoding(), Encoding::Utf8);
    }

    #[test]
    fn mixed_eol_roundtrips() {
        let doc = Document::from_bytes(b"a\r\nb\nc\rd");
        assert_eq!(doc.text(), "a\nb\nc\nd");
        assert_eq!(doc.eol(), Eol::CrLf);
        assert_eq!(doc.line_ending(0), Some(Eol::CrLf));
        assert_eq!(doc.line_ending(1), Some(Eol::Lf));
        assert_eq!(doc.line_ending(2), Some(Eol::Cr));
        assert_eq!(doc.line_ending(3), None);
        assert_eq!(doc.to_bytes(), b"a\r\nb\nc\rd");

        let mut converted = doc.clone();
        converted.set_eol(Eol::Lf);
        assert_eq!(converted.to_bytes(), b"a\nb\nc\nd");
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("npp-core-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.rs");
        let mut doc = Document::from_text("fn main() {}\n");
        doc.save_to(&path).unwrap();
        assert_eq!(doc.path(), Some(path.as_path()));
        assert_eq!(doc.language().short_name(), "Rust");
        let loaded = Document::load(&path).unwrap();
        assert_eq!(loaded.text(), "fn main() {}\n");
        assert_eq!(loaded.language().short_name(), "Rust");
        let _ = fs::remove_dir_all(&dir);
    }
}
