//! Language definitions parsed from Notepad++'s `langs.model.xml`.
//!
//! `langs.model.xml` provides, per language, the model name, the file
//! extensions, the comment syntax and the keyword lists. The human-readable
//! display names come from Notepad++'s `_langNameInfoArray`
//! (`ScintillaEditView.cpp`), embedded here as [`LANG_NAMES`].
//!
//! The whole table is parsed once, lazily, from the embedded XML.

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use quick_xml::Reader;
use quick_xml::events::Event;

#[path = "language_names.rs"]
mod language_names;

pub use language_names::LANG_NAMES;

/// One language from `langs.model.xml`, enriched with its display name and
/// lexer id from `_langNameInfoArray`.
#[derive(Debug, Clone)]
pub struct LanguageDef {
    /// Model name, e.g. `"cpp"` (links the two tables).
    pub name: String,
    /// Short display name, e.g. `"C++"`.
    pub short_name: String,
    /// Long display name, e.g. `"C++ source file"`.
    pub long_name: String,
    /// Lexer id used for syntax highlighting, e.g. `"cpp"`.
    pub lexer: String,
    /// File extensions (lowercase), e.g. `["cpp", "cxx", "cc"]`.
    pub extensions: Vec<String>,
    pub comment_line: Option<String>,
    pub comment_start: Option<String>,
    pub comment_end: Option<String>,
    /// Keyword lists keyed by their `name` attribute (`instre1`, `type1`, …).
    pub keywords: Vec<(String, String)>,
}

impl LanguageDef {
    fn fallback(name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            short_name: name.clone(),
            long_name: name.clone(),
            name,
            lexer: String::new(),
            extensions: Vec::new(),
            comment_line: None,
            comment_start: None,
            comment_end: None,
            keywords: Vec::new(),
        }
    }
}

/// The full language table (parsed from `langs.model.xml`).
pub struct LanguageTable {
    defs: Vec<LanguageDef>,
    by_ext: HashMap<String, usize>,
    by_name: HashMap<String, usize>,
    plain_index: usize,
}

impl LanguageTable {
    /// Parse a `langs.model.xml` document. Malformed input yields a table with
    /// just `normal`.
    pub fn parse(xml: &str) -> Self {
        let mut defs: Vec<LanguageDef> = Vec::new();
        let mut reader = Reader::from_str(xml);
        reader.config_mut().trim_text(false);

        let mut current: Option<LanguageDef> = None;
        let mut kw_name: Option<String> = None;
        let mut kw_text = String::new();

        loop {
            match reader.read_event() {
                Ok(Event::Start(e)) => match e.local_name().as_ref() {
                    b"Language" => current = Some(parse_language_attrs(&e)),
                    b"Keywords" => {
                        kw_name = Some(attr(&e, b"name"));
                        kw_text.clear();
                    }
                    _ => {}
                },
                Ok(Event::Empty(e)) => {
                    if e.local_name().as_ref() == b"Language" {
                        defs.push(parse_language_attrs(&e));
                    }
                }
                Ok(Event::Text(t)) => {
                    if kw_name.is_some() {
                        let raw = t.decode().unwrap_or_default();
                        match quick_xml::escape::unescape(&raw) {
                            Ok(text) => kw_text.push_str(&text),
                            Err(_) => kw_text.push_str(&raw),
                        }
                    }
                }
                Ok(Event::CData(t)) => {
                    if kw_name.is_some() {
                        kw_text.push_str(&String::from_utf8_lossy(&t));
                    }
                }
                Ok(Event::End(e)) => match e.local_name().as_ref() {
                    b"Keywords" => {
                        if let (Some(def), Some(name)) = (current.as_mut(), kw_name.take()) {
                            let text = kw_text.trim().to_string();
                            if !text.is_empty() {
                                def.keywords.push((name, text));
                            }
                        }
                        kw_text.clear();
                    }
                    b"Language" => {
                        if let Some(def) = current.take() {
                            defs.push(def);
                        }
                    }
                    _ => {}
                },
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
        if let Some(def) = current.take() {
            defs.push(def);
        }
        if defs.is_empty() {
            defs.push(LanguageDef::fallback("normal"));
        }

        // Enrich with display names and build the lookup maps.
        let mut by_ext = HashMap::new();
        let mut by_name = HashMap::new();
        let mut plain_index = 0usize;
        for (i, def) in defs.iter_mut().enumerate() {
            if let Some((_, short, long, lexer)) = LANG_NAMES.iter().find(|(n, ..)| *n == def.name)
            {
                def.short_name = (*short).to_string();
                def.long_name = (*long).to_string();
                // `LANG_NAMES` carries upstream's `_lexerID`, which uses `cpp`
                // as a placeholder for the JavaScript / TypeScript languages
                // (they are also used for embedded code). Point the file
                // languages at their dedicated `stylers.model.xml` lexers so
                // their colours (and the `REGEX` style) apply.
                def.lexer = match def.name.as_str() {
                    "javascript.js" => "javascript".to_string(),
                    "typescript" => "typescript".to_string(),
                    _ => (*lexer).to_string(),
                };
            } else {
                def.short_name = def.name.clone();
                def.long_name = def.name.clone();
            }
            if def.name == "normal" {
                plain_index = i;
            }
            by_name.entry(def.name.clone()).or_insert(i);
            for ext in &def.extensions {
                by_ext.entry(ext.clone()).or_insert(i);
            }
        }

        Self {
            defs,
            by_ext,
            by_name,
            plain_index,
        }
    }

    /// The process-wide table parsed from the embedded `langs.model.xml`.
    pub fn embedded() -> &'static LanguageTable {
        static TABLE: OnceLock<LanguageTable> = OnceLock::new();
        TABLE.get_or_init(|| LanguageTable::parse(include_str!("../assets/langs.model.xml")))
    }

    pub fn all(&self) -> &[LanguageDef] {
        &self.defs
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    pub fn plain_index(&self) -> usize {
        self.plain_index
    }

    pub fn by_name(&self, name: &str) -> Option<&LanguageDef> {
        self.by_name.get(name).map(|&i| &self.defs[i])
    }

    pub fn by_ext(&self, ext: &str) -> Option<&LanguageDef> {
        let ext = ext.to_ascii_lowercase();
        self.by_ext.get(&ext).map(|&i| &self.defs[i])
    }
}

fn parse_language_attrs(e: &quick_xml::events::BytesStart<'_>) -> LanguageDef {
    let mut def = LanguageDef::fallback("");
    for attr in e.attributes().flatten() {
        let value = attr_string(&attr);
        match attr.key.as_ref() {
            b"name" => def.name = value,
            b"ext" => {
                def.extensions = value
                    .split_whitespace()
                    .map(|s| s.to_ascii_lowercase())
                    .collect();
            }
            b"commentLine" => def.comment_line = non_empty(value),
            b"commentStart" => def.comment_start = non_empty(value),
            b"commentEnd" => def.comment_end = non_empty(value),
            _ => {}
        }
    }
    def
}

fn attr(e: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> String {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .map(|a| attr_string(&a))
        .unwrap_or_default()
}

/// Decode an attribute value and resolve XML entities.
fn attr_string(attr: &quick_xml::events::attributes::Attribute<'_>) -> String {
    let raw = String::from_utf8_lossy(&attr.value);
    match quick_xml::escape::unescape(&raw) {
        Ok(value) => value.into_owned(),
        Err(_) => raw.into_owned(),
    }
}

fn non_empty(value: String) -> Option<String> {
    if value.is_empty() { None } else { Some(value) }
}

/// A language handle: a cheap `Copy` index into [`LanguageTable::embedded`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Language {
    index: usize,
}

impl Default for Language {
    fn default() -> Self {
        Self::plain()
    }
}

impl Language {
    /// The `normal` (plain text) language.
    pub fn plain() -> Self {
        Self {
            index: LanguageTable::embedded().plain_index(),
        }
    }

    /// Handle for a table index (clamped to the valid range).
    pub fn from_index(index: usize) -> Self {
        let len = LanguageTable::embedded().len();
        Self {
            index: index.min(len.saturating_sub(1)),
        }
    }

    /// Handle for a model name (falls back to plain text).
    pub fn from_name(name: &str) -> Self {
        let table = LanguageTable::embedded();
        match table.by_name(name) {
            Some(def) => Self::from_def(table, def),
            None => Self::plain(),
        }
    }

    fn from_def(table: &'static LanguageTable, def: &LanguageDef) -> Self {
        let index = table
            .all()
            .iter()
            .position(|d| std::ptr::eq(d, def))
            .unwrap_or(table.plain_index());
        Self { index }
    }

    pub fn index(self) -> usize {
        self.index
    }

    pub fn def(self) -> &'static LanguageDef {
        &LanguageTable::embedded().defs[self.index]
    }

    /// Model name, e.g. `"cpp"`.
    pub fn name(self) -> &'static str {
        &self.def().name
    }

    /// Short display name, e.g. `"C++"`.
    pub fn short_name(self) -> &'static str {
        &self.def().short_name
    }

    /// Long display name, e.g. `"C++ source file"`.
    pub fn long_name(self) -> &'static str {
        &self.def().long_name
    }

    pub fn lexer(self) -> &'static str {
        &self.def().lexer
    }

    pub fn extensions(self) -> &'static [String] {
        &self.def().extensions
    }

    pub fn comment_line(self) -> Option<&'static str> {
        self.def().comment_line.as_deref()
    }

    pub fn comment_start(self) -> Option<&'static str> {
        self.def().comment_start.as_deref()
    }

    pub fn comment_end(self) -> Option<&'static str> {
        self.def().comment_end.as_deref()
    }

    pub fn keywords(self) -> &'static [(String, String)] {
        &self.def().keywords
    }
}

/// Detect a language from the file extension. Unknown or missing extensions
/// map to the plain text language.
pub fn detect_language(path: Option<&Path>) -> Language {
    let Some(ext) = path.and_then(|p| p.extension()).and_then(|e| e.to_str()) else {
        return Language::plain();
    };
    let table = LanguageTable::embedded();
    match table.by_ext(ext) {
        Some(def) => Language::from_def(table, def),
        None => Language::plain(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_rust() {
        let lang = detect_language(Some(Path::new("src/main.rs")));
        assert_eq!(lang.name(), "rust");
        assert_eq!(lang.short_name(), "Rust");
        assert_eq!(lang.long_name(), "Rust file");
        assert_eq!(lang.lexer(), "rust");
    }

    #[test]
    fn javascript_file_uses_dedicated_lexer() {
        // Upstream's `_lexerID` uses `cpp` as a placeholder for JavaScript /
        // TypeScript; we point the file languages at their own lexers.
        assert_eq!(Language::from_name("javascript.js").lexer(), "javascript");
        assert_eq!(Language::from_name("typescript").lexer(), "typescript");
    }

    #[test]
    fn detects_by_extension_case_insensitively() {
        assert_eq!(detect_language(Some(Path::new("a.CPP"))).name(), "cpp");
        assert_eq!(detect_language(Some(Path::new("a.Py"))).name(), "python");
        assert_eq!(detect_language(Some(Path::new("a.json"))).name(), "json");
    }

    #[test]
    fn comment_syntax_is_loaded() {
        let cpp = Language::from_name("cpp");
        assert_eq!(cpp.comment_line(), Some("//"));
        assert_eq!(cpp.comment_start(), Some("/*"));
        assert_eq!(cpp.comment_end(), Some("*/"));
        let python = Language::from_name("python");
        assert_eq!(python.comment_line(), Some("#"));
        assert_eq!(python.comment_start(), None);
    }

    #[test]
    fn keywords_are_loaded() {
        let cpp = Language::from_name("cpp");
        let list = |want: &str| {
            cpp.keywords()
                .iter()
                .find(|(name, _)| name == want)
                .map(|(_, text)| text.as_str())
                .unwrap_or("")
        };
        assert!(list("instre1").contains("alignof"));
        assert!(list("instre1").contains("catch"));
        assert!(list("instre1").contains("namespace"));
        assert!(list("type1").contains("class"));
        assert!(list("type1").contains("template"));
    }

    #[test]
    fn table_is_large_and_has_normal_first() {
        let table = LanguageTable::embedded();
        assert!(
            table.len() >= 90,
            "expected ~96 languages, got {}",
            table.len()
        );
        assert_eq!(table.plain_index(), 0);
        assert_eq!(table.all()[0].name, "normal");
    }

    #[test]
    fn detects_markdown() {
        let lang = detect_language(Some(Path::new("test.md")));
        assert_eq!(lang.name(), "markdown");
        assert_eq!(lang.short_name(), "Markdown");
    }

    #[test]
    fn unknown_extension_is_plain() {
        assert_eq!(
            detect_language(Some(Path::new("file.unknownext"))).name(),
            "normal"
        );
        assert_eq!(detect_language(None).name(), "normal");
    }
}
