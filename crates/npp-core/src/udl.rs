//! User Defined Languages (UDL), Notepad++'s `userDefineLang.xml` format.
//!
//! A UDL describes a custom language by extension: keyword lists, comment and
//! delimiter markers, and per-token styles. Upstream reference:
//! `PowerEditor/src/WinControls/UserDefineDialog/*` and
//! `PowerEditor/src/ScintillaComponent/UserDefineLanguage*`.
//!
//! We parse the v2.x XML and expose enough to build a lexer and a style table:
//! keyword classes (`Keywords1`…`Keywords8`), the comment markers (`00`/`01`
//! line, `02`/`03` block) and the `<WordsStyle>` colours.

use std::path::PathBuf;

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::config::Config;
use crate::style::StyleDef;

/// One `<UserLang>` definition.
#[derive(Debug, Clone, PartialEq)]
pub struct UdlDef {
    pub name: String,
    /// Lower-cased file extensions (without the dot).
    pub extensions: Vec<String>,
    /// `(class, words)` pairs, e.g. `("Keywords1", "int float")`.
    pub keywords: Vec<(String, String)>,
    /// Line comment opener (`00`), if any.
    pub comment_line: Option<String>,
    /// Block comment opener (`02`) / closer (`03`), if any.
    pub comment_start: Option<String>,
    pub comment_end: Option<String>,
    /// Per-token styles (name + colours).
    pub styles: Vec<StyleDef>,
    /// `caseIgnored="yes"` in `<Global>`.
    pub case_ignored: bool,
}

impl UdlDef {
    /// Parse every `<UserLang>` in a UDL XML document.
    pub fn parse(xml: &str) -> Vec<UdlDef> {
        let mut reader = Reader::from_str(xml);
        reader.config_mut().trim_text(true);
        let mut defs: Vec<UdlDef> = Vec::new();
        let mut current: Option<UdlDef> = None;
        let mut keyword_name: Option<String> = None;

        loop {
            match reader.read_event() {
                Ok(Event::Start(e)) => match e.local_name().as_ref() {
                    b"UserLang" => {
                        let name = xml_attr(&e, b"name");
                        let ext = xml_attr(&e, b"ext");
                        let extensions = ext
                            .split_whitespace()
                            .map(|s| s.trim_start_matches('.').to_ascii_lowercase())
                            .filter(|s| !s.is_empty())
                            .collect();
                        current = Some(UdlDef {
                            name,
                            extensions,
                            keywords: Vec::new(),
                            comment_line: None,
                            comment_start: None,
                            comment_end: None,
                            styles: Vec::new(),
                            case_ignored: false,
                        });
                    }
                    b"Global" => {
                        if let Some(def) = current.as_mut() {
                            def.case_ignored =
                                xml_attr(&e, b"caseIgnored").eq_ignore_ascii_case("yes");
                        }
                    }
                    b"Keywords" => keyword_name = Some(xml_attr(&e, b"name")),
                    _ => {}
                },
                Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                    b"WordsStyle" => {
                        if let Some(def) = current.as_mut() {
                            def.styles.push(parse_style(&e));
                        }
                    }
                    b"Global" => {
                        if let Some(def) = current.as_mut() {
                            def.case_ignored =
                                xml_attr(&e, b"caseIgnored").eq_ignore_ascii_case("yes");
                        }
                    }
                    _ => {}
                },
                Ok(Event::Text(e)) => {
                    if let Some(name) = &keyword_name {
                        let raw = e.decode().unwrap_or_default();
                        let text = quick_xml::escape::unescape(&raw)
                            .map(|c| c.into_owned())
                            .unwrap_or_else(|_| raw.into_owned());
                        if let Some(def) = current.as_mut() {
                            apply_keyword_text(def, name, &text);
                        }
                    }
                }
                Ok(Event::End(e)) => match e.local_name().as_ref() {
                    b"Keywords" => keyword_name = None,
                    b"UserLang" => {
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
        defs
    }

    /// Whether `ext` (with or without a leading dot) is handled by this UDL.
    pub fn matches_extension(&self, ext: &str) -> bool {
        let ext = ext.trim_start_matches('.').to_ascii_lowercase();
        !ext.is_empty() && self.extensions.iter().any(|e| *e == ext)
    }

    /// Words for a keyword class, if present.
    pub fn keyword_class(&self, class: &str) -> Option<&str> {
        self.keywords
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(class))
            .map(|(_, words)| words.as_str())
    }
}

/// All loaded UDL definitions.
#[derive(Debug, Clone, Default)]
pub struct UdlTable {
    langs: Vec<UdlDef>,
}

impl UdlTable {
    pub fn from_defs(langs: Vec<UdlDef>) -> Self {
        Self { langs }
    }

    /// Load from `~/.config/notepadpp-rs/userDefineLang.xml` and every
    /// `~/.config/notepadpp-rs/udl/*.xml`.
    pub fn load() -> Self {
        let dir = Config::config_dir();
        let mut langs = Vec::new();
        let main = dir.join("userDefineLang.xml");
        if let Ok(text) = std::fs::read_to_string(&main) {
            langs.extend(UdlDef::parse(&text));
        }
        let udl_dir = dir.join("udl");
        if let Ok(entries) = std::fs::read_dir(&udl_dir) {
            let mut paths: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.extension()
                        .map(|x| x.eq_ignore_ascii_case("xml"))
                        .unwrap_or(false)
                })
                .collect();
            paths.sort();
            for path in paths {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    langs.extend(UdlDef::parse(&text));
                }
            }
        }
        Self { langs }
    }

    pub fn is_empty(&self) -> bool {
        self.langs.is_empty()
    }

    pub fn all(&self) -> &[UdlDef] {
        &self.langs
    }

    /// First UDL handling the given extension.
    pub fn by_extension(&self, ext: &str) -> Option<&UdlDef> {
        self.langs.iter().find(|udl| udl.matches_extension(ext))
    }
}

/// Interpret one `<Keywords name="…">text</Keywords>` entry.
fn apply_keyword_text(def: &mut UdlDef, name: &str, text: &str) {
    match name {
        "Comments" => parse_comments(def, text),
        "Operators" | "Numbers" | "Delimiters" => {}
        _ => {
            // Keywords1..8 (and any custom class) become highlight words.
            def.keywords.push((name.to_string(), text.to_string()));
        }
    }
}

/// Parse the `Comments` list: `00<line> 01<end> 02<block-start> 03<block-end>`.
fn parse_comments(def: &mut UdlDef, text: &str) {
    for entry in text.split_whitespace() {
        if entry.len() < 2 {
            continue;
        }
        let (code, marker) = entry.split_at(2);
        let marker = marker.trim();
        match code {
            "00" => {
                if !marker.is_empty() {
                    def.comment_line = Some(marker.to_string());
                }
            }
            "02" => {
                if !marker.is_empty() {
                    def.comment_start = Some(marker.to_string());
                }
            }
            "03" => {
                if !marker.is_empty() {
                    def.comment_end = Some(marker.to_string());
                }
            }
            _ => {}
        }
    }
}

fn parse_style(e: &quick_xml::events::BytesStart<'_>) -> StyleDef {
    let mut style = StyleDef::empty("", 0);
    for attr in e.attributes().flatten() {
        let value = attr_string(&attr);
        match attr.key.as_ref() {
            b"name" => style.name = value,
            b"fgColor" => style.fg_color = parse_color(&value),
            b"bgColor" => style.bg_color = parse_color(&value),
            b"fontName" => {
                if !value.trim().is_empty() {
                    style.font_name = Some(value);
                }
            }
            b"fontStyle" => style.font_style = value.parse().unwrap_or(0),
            b"fontSize" => style.font_size = value.parse::<f32>().ok(),
            _ => {}
        }
    }
    style
}

fn parse_color(value: &str) -> Option<u32> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    u32::from_str_radix(value, 16).ok()
}

fn xml_attr(e: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> String {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .map(|a| attr_string(&a))
        .unwrap_or_default()
}

fn attr_string(attr: &quick_xml::events::attributes::Attribute<'_>) -> String {
    let raw = String::from_utf8_lossy(&attr.value);
    match quick_xml::escape::unescape(&raw) {
        Ok(value) => value.into_owned(),
        Err(_) => raw.into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8" ?>
<NotepadPlus>
    <UserLang name="Mini" ext="mini mn" udlVersion="2.1">
        <Settings>
            <Global caseIgnored="yes" />
        </Settings>
        <KeywordLists>
            <Keywords name="Comments">00// 01 02/* 03*/</Keywords>
            <Keywords name="Keywords1">alpha beta gamma</Keywords>
            <Keywords name="Keywords2">delta</Keywords>
        </KeywordLists>
        <Styles>
            <WordsStyle name="DEFAULT" fgColor="000000" bgColor="FFFFFF" fontStyle="0" />
            <WordsStyle name="KEYWORDS1" fgColor="0000FF" bgColor="FFFFFF" fontStyle="1" />
            <WordsStyle name="LINE COMMENTS" fgColor="008000" bgColor="FFFFFF" fontStyle="0" />
        </Styles>
    </UserLang>
</NotepadPlus>"#;

    #[test]
    fn parses_user_language() {
        let defs = UdlDef::parse(SAMPLE);
        assert_eq!(defs.len(), 1);
        let udl = &defs[0];
        assert_eq!(udl.name, "Mini");
        assert_eq!(udl.extensions, vec!["mini", "mn"]);
        assert!(udl.case_ignored);
        assert_eq!(udl.comment_line.as_deref(), Some("//"));
        assert_eq!(udl.comment_start.as_deref(), Some("/*"));
        assert_eq!(udl.comment_end.as_deref(), Some("*/"));
        assert_eq!(udl.keyword_class("Keywords1"), Some("alpha beta gamma"));
        assert_eq!(udl.keyword_class("Keywords2"), Some("delta"));
        assert_eq!(udl.styles.len(), 3);
        let kw = udl.styles.iter().find(|s| s.name == "KEYWORDS1").unwrap();
        assert_eq!(kw.fg_color, Some(0x0000FF));
        assert!(kw.is_bold());
    }

    #[test]
    fn matches_extension() {
        let defs = UdlDef::parse(SAMPLE);
        let udl = &defs[0];
        assert!(udl.matches_extension("mini"));
        assert!(udl.matches_extension(".MN"));
        assert!(!udl.matches_extension("txt"));
    }

    #[test]
    fn table_lookup_by_extension() {
        let table = UdlTable::from_defs(UdlDef::parse(SAMPLE));
        assert!(table.by_extension("mn").is_some());
        assert!(table.by_extension("rs").is_none());
    }
}
