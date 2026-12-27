//! Document: path, text, encoding, EOL and language.
//!
//! The text is always stored as LF-normalized UTF-8 in memory. Encoding and
//! EOL are applied when reading from and writing to bytes.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::encoding::{self, Encoding};
use crate::eol::{self, Eol};
use crate::filevars::{self, FileVariables};
use crate::language::{self, Language};

/// Snapshot of the bytes a document was last read from or saved as.
///
/// Used to write the original bytes back unchanged when the document content,
/// encoding and line endings have not been modified (important for code pages
/// that decode lossily to U+FFFD).
#[derive(Debug, Clone)]
pub struct OriginalFile {
    bytes: Vec<u8>,
    text: String,
    encoding: Encoding,
    eol: Eol,
    line_endings: Vec<Eol>,
}

#[derive(Debug, Clone)]
pub struct Document {
    path: Option<PathBuf>,
    text: String,
    encoding: Encoding,
    eol: Eol,
    /// Original line ending for each line break in `text` (empty = use `eol`).
    line_endings: Vec<Eol>,
    language: Language,
    /// Markers found inside the file (Emacs/Vim variables, encoding tags).
    file_variables: FileVariables,
    original: Option<OriginalFile>,
    /// Whether the last load lost bytes while decoding (invalid sequences).
    lossy_decode: bool,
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
            file_variables: FileVariables::default(),
            original: None,
            lossy_decode: false,
        }
    }

    /// Build a document from raw file bytes (encoding and EOL are detected).
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self::from_bytes_with_vars(bytes, filevars::parse(bytes))
    }

    /// Build a document from raw bytes plus already-parsed file variables,
    /// which may override the detected encoding.
    fn from_bytes_with_vars(bytes: &[u8], file_variables: FileVariables) -> Self {
        let encoding = file_variables
            .encoding
            .as_deref()
            .and_then(filevars::encoding_from_tag)
            .unwrap_or_else(|| encoding::detect_encoding(bytes));
        Self::from_bytes_decoded(bytes, file_variables, encoding)
    }

    /// Build a document from raw bytes using `fallback` when no encoding tag
    /// is present (used when "Detect encoding" is disabled).
    pub fn from_bytes_with_encoding(bytes: &[u8], fallback: Encoding) -> Self {
        let file_variables = filevars::parse(bytes);
        let encoding = file_variables
            .encoding
            .as_deref()
            .and_then(filevars::encoding_from_tag)
            .unwrap_or(fallback);
        Self::from_bytes_decoded(bytes, file_variables, encoding)
    }

    fn from_bytes_decoded(bytes: &[u8], file_variables: FileVariables, encoding: Encoding) -> Self {
        let decoded = encoding::decode(bytes, encoding);
        let lossy_decode = encoding::encode(&decoded, encoding) != bytes;
        let (text, line_endings) = eol::split_line_endings(&decoded);
        let eol = line_endings
            .first()
            .copied()
            .unwrap_or_else(Eol::default_for_platform);
        let original = OriginalFile {
            bytes: bytes.to_vec(),
            text: text.clone(),
            encoding,
            eol,
            line_endings: line_endings.clone(),
        };
        Self {
            path: None,
            text,
            encoding,
            eol,
            line_endings,
            language: Language::plain(),
            file_variables,
            original: Some(original),
            lossy_decode,
        }
    }

    /// Build a document from in-memory text (CRLF/CR are normalized to LF).
    pub fn from_text(text: impl Into<String>) -> Self {
        let text = eol::normalize_newlines(&text.into());
        Self {
            path: None,
            text,
            ..Self::new()
        }
    }

    /// Read a file from disk.
    ///
    /// File content flags are honored: Emacs/Vim variables, encoding tags and
    /// shebang lines (see [`crate::filevars`]).
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let bytes = fs::read(path)?;
        let opts = filevars::ParseOptions {
            encoding_tags: true,
            ..filevars::ParseOptions::default()
        };
        let mut doc = Self::from_bytes_with_vars(&bytes, filevars::parse_with(&bytes, &opts));
        doc.path = Some(path.to_path_buf());
        doc.language = language::detect_language(Some(path));
        doc.apply_file_variable_language();
        Ok(doc)
    }

    /// Apply a `mode:` / Vim `ft=` language hint, or a shebang line when the
    /// file extension did not pick a language.
    fn apply_file_variable_language(&mut self) {
        if let Some(mode) = self.file_variables.mode.as_deref()
            && let Some(lang) = filevars::resolve_mode(mode)
        {
            self.language = lang;
            return;
        }
        if self.language == Language::plain()
            && let Some(lang) = filevars::shebang_language(&self.text)
        {
            self.language = lang;
        }
    }

    /// File content flags found when the document was read.
    pub fn file_variables(&self) -> &FileVariables {
        &self.file_variables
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

    /// Whether saving would fall back from the selected code page to UTF-8.
    /// Use this to inform the user instead of silently changing encoding.
    pub fn would_fallback_to_utf8(&self) -> bool {
        if !self.encoding.is_code_page() {
            return false;
        }
        let text = eol::apply_line_endings(&self.text, &self.line_endings, self.eol);
        !encoding::can_encode(&text, self.encoding)
    }

    /// Whether reading the original bytes lost information (invalid byte
    /// sequences were replaced). Rewriting such a file in place would discard
    /// the undecodable bytes, so bulk editors can refuse the change.
    pub fn was_decoded_lossily(&self) -> bool {
        self.lossy_decode
    }

    /// Write the document to `path` and remember it as the document's path.
    pub fn save_to(&mut self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        // If nothing that affects bytes changed since loading, write the
        // original bytes back verbatim so lossy decodes do not corrupt files.
        let unchanged_original = self.original.as_ref().and_then(|orig| {
            (orig.encoding == self.encoding
                && orig.text == self.text
                && orig.eol == self.eol
                && orig.line_endings == self.line_endings)
                .then(|| orig.bytes.clone())
        });
        let (bytes, fell_back) = match unchanged_original {
            Some(bytes) => (bytes, false),
            None => {
                let fell_back = self.would_fallback_to_utf8();
                (self.to_bytes(), fell_back)
            }
        };
        crate::atomic::atomic_write(path, &bytes)?;
        self.path = Some(path.to_path_buf());
        // Keep the document's encoding in sync with what was actually written;
        // otherwise a later save could switch the file back to the code page.
        if fell_back {
            self.encoding = Encoding::Utf8;
        }
        self.original = Some(OriginalFile {
            bytes,
            text: self.text.clone(),
            encoding: self.encoding,
            eol: self.eol,
            line_endings: self.line_endings.clone(),
        });
        self.lossy_decode = false;
        Ok(())
    }

    /// Original bytes snapshot, if the document was loaded from bytes or saved.
    pub fn original(&self) -> Option<&OriginalFile> {
        self.original.as_ref()
    }

    /// Replace the original bytes snapshot (used by editor state synchronization).
    pub fn set_original(&mut self, original: Option<OriginalFile>) {
        self.original = original;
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

    /// Replace the document text, resetting all per-line EOLs to [`Self::eol`].
    ///
    /// **Note**: this discards any mixed-EOL information stored in
    /// [`line_endings`](Self::line_endings).  If you are editing via
    /// `EditorState` (the normal path) the per-line endings are preserved
    /// automatically.  Use this method only when you want to replace the
    /// entire content at once (e.g., from an external source).
    pub fn set_text(&mut self, text: String) {
        let text = eol::normalize_newlines(&text);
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
        doc.set_language(Language::from_name("cpp"));
        doc.save_to(&path).unwrap();
        assert_eq!(doc.path(), Some(path.as_path()));
        // Saving must not overwrite an explicitly selected language.
        assert_eq!(doc.language().short_name(), "C++");
        let loaded = Document::load(&path).unwrap();
        assert_eq!(loaded.text(), "fn main() {}\n");
        assert_eq!(loaded.language().short_name(), "Rust");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Write `bytes` to a fresh temp file and return its path (caller removes
    /// the parent directory).
    fn temp_file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        // One directory per file so parallel tests never remove each other's
        // files when they clean up.
        let dir = std::env::temp_dir().join(format!("npp-core-fv-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn load_applies_encoding_tag() {
        // `caf\xE9` is "café" in Windows-1252 (0xE9 is not valid UTF-8).
        let path = temp_file("tag.txt", b"# coding: windows-1252\ncaf\xE9\n");
        let doc = Document::load(&path).unwrap();
        assert_eq!(doc.encoding(), Encoding::CodePage(1252));
        assert_eq!(doc.text(), "# coding: windows-1252\ncafé\n");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn unedited_lossy_code_page_save_preserves_original_bytes() {
        let dir = std::env::temp_dir().join(format!("npp-doc-lossy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cp857.txt");
        let original = b"# coding: cp857\n\xD5\n".to_vec();
        std::fs::write(&path, &original).unwrap();
        let mut doc = Document::load(&path).unwrap();
        assert_eq!(doc.encoding(), Encoding::CodePage(857));
        doc.save_to(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_lossy_decode_of_invalid_utf8() {
        let dir = std::env::temp_dir().join(format!("npp-doc-lossydecode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bad.txt");
        std::fs::write(&path, b"# coding: utf-8\nok\xff\n").unwrap();
        let doc = Document::load(&path).unwrap();
        assert!(doc.was_decoded_lossily());
        let good = Document::from_text("ok\n");
        assert!(!good.was_decoded_lossily());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn utf8_fallback_updates_document_encoding() {
        let dir = std::env::temp_dir().join(format!("npp-doc-encfb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("fallback.txt");
        let mut doc = Document::from_text("日本");
        doc.set_encoding(Encoding::Ansi);
        assert!(doc.would_fallback_to_utf8());
        doc.save_to(&path).unwrap();
        assert_eq!(doc.encoding(), Encoding::Utf8);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "日本");
        doc.set_text("café".to_string());
        doc.save().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "café");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn from_text_and_set_text_normalize_newlines() {
        let mut doc = Document::from_text("a\r\nb\rc\n");
        assert_eq!(doc.text(), "a\nb\nc\n");
        doc.set_text("x\r\ny".to_string());
        assert_eq!(doc.text(), "x\ny");
        assert_eq!(doc.line_endings().len(), 1);
    }

    #[test]
    fn load_applies_mode_hint() {
        // An extensionless file with an Emacs mode variable.
        let path = temp_file("script", b"/* -*- mode: cpp -*- */\nint main() {}\n");
        let doc = Document::load(&path).unwrap();
        assert_eq!(doc.language().name(), "cpp");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn load_uses_shebang_when_extension_is_unknown() {
        let path = temp_file("script2", b"#!/usr/bin/env python3\nprint(1)\n");
        let doc = Document::load(&path).unwrap();
        assert_eq!(doc.language().name(), "python");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
