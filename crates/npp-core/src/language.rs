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

use quick_xml::events::Event;
use quick_xml::{Reader, Writer};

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
    /// Per-language tab width from `tabSettings` (None = inherit global).
    pub tab_width: Option<usize>,
    /// Whether `tabSettings` has the `replaceBySpace` bit (`0x80`).
    pub use_spaces: bool,
    /// Per-language `backspaceUnindent` attribute.
    pub backspace_unindent: bool,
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
            tab_width: None,
            use_spaces: false,
            backspace_unindent: false,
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
                    // Go's upstream `_lexerID` is `cpp`, but Notepad++ picks
                    // its style table by language name (`makeStyle`), and Go
                    // has its own table (`PREDECLARED IDENTIFIERS` etc.).
                    "go" => "go".to_string(),
                    // PHP files use HTML markup styles outside `<?php … ?>`
                    // and the `php` style table for embedded PHP tokens.
                    "php" => "html".to_string(),
                    // Upstream's fixed-form Fortran `_lexerID` is `f77`, while
                    // the bundled style table is named `fortran77`.
                    "fortran77" => "fortran77".to_string(),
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
        TABLE.get_or_init(|| LanguageTable::parse(EMBEDDED_LANGS_XML))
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
            b"tabSettings" => {
                if let Some((width, spaces)) = parse_tab_settings(&value) {
                    def.tab_width = Some(width);
                    def.use_spaces = spaces;
                }
            }
            b"backspaceUnindent" => {
                def.backspace_unindent = matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "yes" | "true" | "1"
                );
            }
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

/// Embedded upstream `langs.model.xml`.
const EMBEDDED_LANGS_XML: &str = include_str!("../assets/langs.model.xml");

/// Embedded upstream `langs.model.xml` text (base for writing user `langs.xml`).
pub fn embedded_langs_xml() -> &'static str {
    EMBEDDED_LANGS_XML
}

/// Upstream `tabSettings` bit: replace tabs with spaces.
const TAB_SETTINGS_REPLACE_BY_SPACE: i32 = 0x80;
/// Upstream `tabSettings` mask for the tab width.
const TAB_SETTINGS_TAB_SIZE_MASK: i32 = 0x7F;

/// Decode upstream `<Language tabSettings="132">` into `(tab_width, use_spaces)`.
///
/// A missing, zero or negative size returns `None` (inherit global settings),
/// matching `Lang::setTabInfo` in `Parameters.h`.
pub fn parse_tab_settings(value: &str) -> Option<(usize, bool)> {
    let raw: i32 = value.trim().parse().ok()?;
    if raw < 0 {
        return None;
    }
    let size = raw & TAB_SETTINGS_TAB_SIZE_MASK;
    if size <= 0 {
        return None;
    }
    Some((
        (size as usize).clamp(1, 16),
        raw & TAB_SETTINGS_REPLACE_BY_SPACE != 0,
    ))
}

/// Encode `(tab_width, use_spaces)` in upstream `tabSettings` format.
pub fn encode_tab_settings(tab_width: usize, use_spaces: bool) -> i32 {
    let size = tab_width.clamp(1, 16) as i32;
    if use_spaces {
        TAB_SETTINGS_REPLACE_BY_SPACE | size
    } else {
        size
    }
}

/// Extract per-language indentation overrides from a Notepad++ `langs.xml`.
///
/// Returns overrides that differ from the embedded `langs.model.xml` defaults,
/// plus explicit inherit-global markers (`tabSettings="0"`/negative or a
/// missing attribute on a language with a model default, e.g. python/yaml).
pub fn parse_langs_xml_tab_settings(xml: &str) -> HashMap<String, crate::config::LanguageIndent> {
    let model = LanguageTable::embedded();
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut indents = HashMap::new();
    while let Ok(event) = reader.read_event() {
        let e = match event {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"Language" => e,
            Event::Eof => break,
            _ => continue,
        };
        let name = attr(&e, b"name");
        if name.is_empty() {
            continue;
        }
        let raw = e
            .attributes()
            .flatten()
            .find(|a| a.key.as_ref() == b"tabSettings")
            .map(|a| attr_string(&a));
        let model_default = model
            .by_name(&name)
            .and_then(|def| def.tab_width.map(|width| (width, def.use_spaces)));
        let override_value = raw
            .as_deref()
            .and_then(parse_tab_settings)
            .map(|(width, spaces)| crate::config::LanguageIndent {
                tab_width: width,
                use_spaces: spaces,
                inherit_global: false,
            });
        match override_value {
            Some(indent) => {
                let is_model_default = model_default
                    .is_some_and(|(w, sp)| w == indent.tab_width && sp == indent.use_spaces);
                if !is_model_default {
                    indents.insert(name, indent);
                }
            }
            None => {
                if model_default.is_some() {
                    indents.insert(
                        name,
                        crate::config::LanguageIndent {
                            tab_width: 0,
                            use_spaces: false,
                            inherit_global: true,
                        },
                    );
                }
            }
        }
    }
    indents
}

/// Rewrite `<Language tabSettings="...">` attributes in a `langs.xml` while
/// preserving all other elements, attributes and text (keywords, comments,
/// extensions, backspaceUnindent, …).
pub fn rewrite_langs_xml_tab_settings(
    xml: &str,
    indents: &HashMap<String, crate::config::LanguageIndent>,
) -> Result<String, String> {
    let mut reader = Reader::from_str(xml);
    let mut writer = Writer::new(Vec::new());
    let mut depth = 0i32;
    loop {
        match reader.read_event() {
            Ok(Event::Eof) => {
                if depth != 0 {
                    return Err("unclosed XML element".to_string());
                }
                break;
            }
            Ok(Event::Start(mut e)) => {
                depth += 1;
                if e.local_name().as_ref() == b"Language" {
                    rewrite_language_tab_settings(&mut e, indents);
                }
                writer
                    .write_event(Event::Start(e))
                    .map_err(|err| err.to_string())?;
            }
            Ok(Event::End(e)) => {
                depth -= 1;
                if depth < 0 {
                    return Err("unexpected XML end tag".to_string());
                }
                writer
                    .write_event(Event::End(e))
                    .map_err(|err| err.to_string())?;
            }
            Ok(Event::Empty(mut e)) => {
                if e.local_name().as_ref() == b"Language" {
                    rewrite_language_tab_settings(&mut e, indents);
                }
                writer
                    .write_event(Event::Empty(e))
                    .map_err(|err| err.to_string())?;
            }
            Ok(event) => {
                writer.write_event(event).map_err(|err| err.to_string())?;
            }
            Err(err) => return Err(err.to_string()),
        }
    }
    String::from_utf8(writer.into_inner()).map_err(|err| err.to_string())
}

fn rewrite_language_tab_settings(
    e: &mut quick_xml::events::BytesStart<'_>,
    indents: &HashMap<String, crate::config::LanguageIndent>,
) {
    let name = attr(e, b"name");
    let had_tab_settings = e
        .attributes()
        .flatten()
        .any(|a| a.key.as_ref() == b"tabSettings");
    let attributes: Vec<(String, String)> = e
        .attributes()
        .flatten()
        .filter(|a| a.key.as_ref() != b"tabSettings")
        .map(|a| {
            (
                String::from_utf8_lossy(a.key.as_ref()).into_owned(),
                attr_string(&a),
            )
        })
        .collect();
    e.clear_attributes();
    for (key, value) in &attributes {
        e.push_attribute((key.as_str(), value.as_str()));
    }
    let desired = match indents.get(&name) {
        Some(indent) if indent.inherit_global => Some(0),
        Some(indent) => Some(encode_tab_settings(indent.tab_width, indent.use_spaces)),
        None => LanguageTable::embedded().by_name(&name).and_then(|def| {
            def.tab_width
                .map(|width| encode_tab_settings(width, def.use_spaces))
        }),
    };
    if let Some(encoded) = desired {
        let encoded = encoded.to_string();
        e.push_attribute(("tabSettings", encoded.as_str()));
    } else if had_tab_settings {
        // Explicitly reset to "use global settings".
        e.push_attribute(("tabSettings", "0"));
    }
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
        // Go's `_lexerID` is `cpp` upstream, but its own style table is used.
        assert_eq!(Language::from_name("go").lexer(), "go");
        // PHP files use HTML styles for markup and the embedded PHP table for
        // `<?php … ?>` content.
        assert_eq!(Language::from_name("php").lexer(), "html");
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
    fn python_model_tab_settings_is_four_spaces() {
        let python = Language::from_name("python");
        assert_eq!(python.def().tab_width, Some(4));
        assert!(python.def().use_spaces);
        assert_eq!(Language::from_name("cpp").def().tab_width, None);
        assert_eq!(parse_tab_settings("132"), Some((4, true)));
        assert_eq!(parse_tab_settings("4"), Some((4, false)));
        assert_eq!(parse_tab_settings("0"), None);
        assert_eq!(parse_tab_settings("-1"), None);
        assert_eq!(encode_tab_settings(2, true), 130);
        assert_eq!(encode_tab_settings(8, false), 8);
    }

    #[test]
    fn langs_xml_roundtrip_tab_settings_preserves_other_content() {
        let xml = r##"<?xml version="1.0" encoding="UTF-8" ?>
<NotepadPlus>
  <Languages>
    <Language name="python" ext="py" commentLine="#" tabSettings="132" backspaceUnindent="yes">
      <Keywords name="instre1">def class</Keywords>
    </Language>
    <Language name="cpp" ext="cpp" commentLine="//" />
  </Languages>
</NotepadPlus>
"##;
        let mut indents = parse_langs_xml_tab_settings(xml);
        // python tabSettings=132 equals the embedded model default -> no override.
        assert!(indents.is_empty());
        let custom = xml.replace("tabSettings=\"132\"", "tabSettings=\"130\"");
        let custom_indents = parse_langs_xml_tab_settings(&custom);
        assert_eq!(
            custom_indents.get("python"),
            Some(&crate::config::LanguageIndent {
                tab_width: 2,
                use_spaces: true,
                inherit_global: false,
            })
        );
        indents.insert(
            "cpp".to_string(),
            crate::config::LanguageIndent {
                tab_width: 2,
                use_spaces: false,
                inherit_global: false,
            },
        );
        indents.insert(
            "python".to_string(),
            crate::config::LanguageIndent {
                tab_width: 8,
                use_spaces: true,
                inherit_global: false,
            },
        );
        let rewritten = rewrite_langs_xml_tab_settings(xml, &indents).unwrap();
        assert!(rewritten.contains("tabSettings=\"136\""), "{rewritten}");
        assert!(
            rewritten.contains("backspaceUnindent=\"yes\""),
            "{rewritten}"
        );
        assert!(rewritten.contains("commentLine=\"#\""), "{rewritten}");
        assert!(rewritten.contains("commentLine=\"//\""), "{rewritten}");
        assert!(rewritten.contains("tabSettings=\"2\""), "{rewritten}");
        assert!(rewritten.contains("<Keywords name=\"instre1\">def class</Keywords>"));
        let parsed = parse_langs_xml_tab_settings(&rewritten);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed["python"].tab_width, 8);
        assert!(parsed["python"].use_spaces);
        assert_eq!(parsed["cpp"].tab_width, 2);
        assert!(!parsed["cpp"].use_spaces);

        // Removing an override writes tabSettings="0" (inherit global).
        indents.remove("cpp");
        let rewritten = rewrite_langs_xml_tab_settings(&rewritten, &indents).unwrap();
        assert!(rewritten.contains("tabSettings=\"0\""), "{rewritten}");
        assert!(!parse_langs_xml_tab_settings(&rewritten).contains_key("cpp"));
    }

    #[test]
    fn explicit_zero_tab_settings_inherits_global_for_model_languages() {
        let xml = r##"<NotepadPlus><Languages>
<Language name="python" ext="py" tabSettings="0" />
<Language name="cpp" ext="cpp" />
</Languages></NotepadPlus>"##;
        let indents = parse_langs_xml_tab_settings(xml);
        let python = indents.get("python").expect("python explicit reset");
        assert!(python.inherit_global);
        assert!(!indents.contains_key("cpp"));
        let rewritten = rewrite_langs_xml_tab_settings(xml, &indents).unwrap();
        assert!(rewritten.contains("tabSettings=\"0\""), "{rewritten}");
        let again = parse_langs_xml_tab_settings(&rewritten);
        assert!(again.get("python").is_some_and(|i| i.inherit_global));
    }

    #[test]
    fn embedded_model_roundtrip_is_well_formed_and_preserves_entities() {
        let xml = embedded_langs_xml();
        let rewritten = rewrite_langs_xml_tab_settings(xml, &HashMap::new()).unwrap();
        assert!(
            rewritten.contains("commentStart=\"&lt;!--\""),
            "html entity"
        );
        assert!(rewritten.contains("&quot;"), "quot entity");
        assert!(rewritten.contains("tabSettings=\"132\""), "model default");
        let mut reader = Reader::from_str(&rewritten);
        loop {
            match reader.read_event() {
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(err) => panic!("rewritten XML parse error: {err}"),
            }
        }
        assert!(parse_langs_xml_tab_settings(&rewritten).is_empty());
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
