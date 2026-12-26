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
        !ext.is_empty() && self.extensions.contains(&ext)
    }

    /// Words for a keyword class, if present.
    pub fn keyword_class(&self, class: &str) -> Option<&str> {
        self.keywords
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(class))
            .map(|(_, words)| words.as_str())
    }

    /// Serialize this definition to Notepad++ `userDefineLang.xml` format so it
    /// can be written back and re-parsed (round-trip).
    pub fn to_xml(&self) -> String {
        let mut out = String::from("<NotepadPlus>\n");
        out.push_str(&self.to_userlang_xml());
        out.push_str("</NotepadPlus>\n");
        out
    }

    /// Serialize just the `<UserLang>` element (no `<NotepadPlus>` wrapper).
    fn to_userlang_xml(&self) -> String {
        let ext = self.extensions.join(" ");
        let mut out = String::new();
        out.push_str(&format!(
            "  <UserLang name=\"{}\" ext=\"{}\" udlVersion=\"2.1\">\n",
            xml_escape(&self.name),
            xml_escape(&ext)
        ));
        // Comments: `00<line> 01<end> 02<blockstart> 03<blockend>`.
        let mut comments = String::new();
        if let Some(line) = &self.comment_line {
            comments.push_str(&format!("00{line}"));
        }
        if let Some(start) = &self.comment_start {
            comments.push_str(&format!(" 02{start}"));
        }
        if let Some(end) = &self.comment_end {
            comments.push_str(&format!(" 03{end}"));
        }
        out.push_str(&format!(
            "    <Settings>\n      <Global caseIgnored=\"{}\" />\n",
            if self.case_ignored { "yes" } else { "no" }
        ));
        out.push_str(&format!(
            "      <Keywords name=\"Comments\">{}</Keywords>\n    </Settings>\n",
            xml_escape(&comments)
        ));
        out.push_str("    <KeywordLists>\n");
        for (class, words) in &self.keywords {
            out.push_str(&format!(
                "      <Keywords name=\"{}\">{}</Keywords>\n",
                xml_escape(class),
                xml_escape(words)
            ));
        }
        out.push_str("    </KeywordLists>\n");
        if self.styles.is_empty() {
            out.push_str("    <Styles />\n");
        } else {
            out.push_str("    <Styles>\n");
            for style in &self.styles {
                out.push_str("      <WordsStyle name=\"");
                out.push_str(&xml_escape(&style.name));
                out.push('"');
                if let Some(fg) = style.fg_color {
                    out.push_str(&format!(" fgColor=\"{:06X}\"", fg & 0xFFFFFF));
                }
                if let Some(bg) = style.bg_color {
                    out.push_str(&format!(" bgColor=\"{:06X}\"", bg & 0xFFFFFF));
                }
                if let Some(font) = &style.font_name {
                    out.push_str(&format!(" fontName=\"{}\"", xml_escape(font)));
                }
                out.push_str(&format!(" fontStyle=\"{}\"", style.font_style));
                if let Some(size) = style.font_size {
                    out.push_str(&format!(" fontSize=\"{size}\""));
                }
                out.push_str(" />\n");
            }
            out.push_str("    </Styles>\n");
        }
        out.push_str("  </UserLang>\n");
        out
    }
}

/// Serialize several definitions into one valid `userDefineLang.xml` document.
pub fn defs_to_xml(defs: &[UdlDef]) -> String {
    let mut out = String::from("<NotepadPlus>\n");
    for def in defs {
        out.push_str(&def.to_userlang_xml());
    }
    out.push_str("</NotepadPlus>\n");
    out
}

/// Escape XML special characters for attribute/text content.
fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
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
        Self::load_from_dir(&Config::config_dir())
    }

    fn load_from_dir(dir: &std::path::Path) -> Self {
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

    /// Directory holding individual UDL files (`<config>/udl`).
    pub fn udl_dir() -> PathBuf {
        Config::config_dir().join("udl")
    }

    /// Write `def` to `<config>/udl/<name>.xml` (sanitized file name).
    pub fn save_udl(def: &UdlDef) -> std::io::Result<PathBuf> {
        let dir = Self::udl_dir();
        std::fs::create_dir_all(&dir)?;
        let file = format!("{}.xml", sanitize_file_name(&def.name));
        let path = dir.join(file);
        crate::atomic::atomic_write_private_str(&path, &def.to_xml())?;
        Ok(path)
    }

    /// Delete every definition named `name` from the config's UDL sources
    /// (`udl/*.xml` and `userDefineLang.xml`), returning how many files were
    /// changed. Sources are discovered by scanning, so this also works for
    /// files whose name does not match the sanitized UDL name.
    pub fn delete_udl(name: &str) -> std::io::Result<usize> {
        Self::delete_udl_in_dir(&Config::config_dir(), name)
    }

    fn delete_udl_in_dir(dir: &std::path::Path, name: &str) -> std::io::Result<usize> {
        let mut files = vec![dir.join("userDefineLang.xml")];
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
            files.extend(paths);
        }

        let mut changed = 0;
        for path in files {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let defs = UdlDef::parse(&text);
            let total = defs.len();
            let remaining: Vec<UdlDef> = defs.into_iter().filter(|d| d.name != name).collect();
            if remaining.len() == total {
                continue;
            }
            if remaining.is_empty() {
                // Only drop the file when it held nothing else; the shared
                // `userDefineLang.xml` keeps an empty root document.
                if path.file_name().and_then(|n| n.to_str()) == Some("userDefineLang.xml") {
                    crate::atomic::atomic_write_private_str(
                        &path,
                        "<NotepadPlus>\n</NotepadPlus>\n",
                    )?;
                } else {
                    std::fs::remove_file(&path)?;
                }
            } else {
                crate::atomic::atomic_write_private_str(&path, &defs_to_xml(&remaining))?;
            }
            changed += 1;
        }
        Ok(changed)
    }
}

/// Replace characters that are unsafe in a file name.
fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "userlang".to_string()
    } else {
        trimmed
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
        // The code is two ASCII characters; skip entries whose second byte is
        // not a character boundary (e.g. a stray multibyte token).
        if !entry.is_char_boundary(2) {
            continue;
        }
        let (code, marker) = entry.split_at(2);
        let marker = marker.trim();
        match code {
            "00" if !marker.is_empty() => {
                def.comment_line = Some(marker.to_string());
            }
            "02" if !marker.is_empty() => {
                def.comment_start = Some(marker.to_string());
            }
            "03" if !marker.is_empty() => {
                def.comment_end = Some(marker.to_string());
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
    fn multibyte_comment_entry_does_not_panic() {
        // A malformed `Comments` entry whose second byte is not a character
        // boundary used to panic in `split_at(2)`.
        let xml = r#"<NotepadPlus>
    <UserLang name="T" ext="t">
        <KeywordLists>
            <Keywords name="Comments">日本 0érest</Keywords>
        </KeywordLists>
    </UserLang>
</NotepadPlus>"#;
        let defs = UdlDef::parse(xml);
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].comment_line, None);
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

    #[test]
    fn xml_roundtrip_preserves_fields() {
        let defs = UdlDef::parse(SAMPLE);
        let udl = &defs[0];
        let xml = udl.to_xml();
        let reparsed = UdlDef::parse(&xml);
        assert_eq!(reparsed.len(), 1);
        let r = &reparsed[0];
        assert_eq!(r.name, "Mini");
        assert_eq!(r.extensions, vec!["mini", "mn"]);
        assert_eq!(r.comment_line.as_deref(), Some("//"));
        assert_eq!(r.comment_start.as_deref(), Some("/*"));
        assert_eq!(r.comment_end.as_deref(), Some("*/"));
        assert_eq!(r.keyword_class("Keywords1"), Some("alpha beta gamma"));
        assert_eq!(r.keyword_class("Keywords2"), Some("delta"));
        assert_eq!(r.styles, udl.styles);
        assert_eq!(r.styles.len(), 3);
    }

    #[test]
    fn defs_to_xml_keeps_multiple_definitions_valid() {
        let defs = UdlDef::parse(SAMPLE);
        let mut second = defs[0].clone();
        second.name = "Other".to_string();
        let xml = defs_to_xml(&[defs[0].clone(), second]);
        let reparsed = UdlDef::parse(&xml);
        let names: Vec<_> = reparsed.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["Mini", "Other"]);
    }

    #[test]
    fn delete_udl_scans_udl_dir_and_main_file() {
        let dir = std::env::temp_dir().join(format!("npp-udl-del-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let udl_dir = dir.join("udl");
        std::fs::create_dir_all(&udl_dir).unwrap();

        let mut a = UdlDef::parse(SAMPLE)[0].clone();
        a.name = "Spaced Name".to_string();
        // File name deliberately does not equal the sanitized UDL name.
        std::fs::write(udl_dir.join("custom-file.xml"), a.to_xml()).unwrap();

        let mut b = UdlDef::parse(SAMPLE)[0].clone();
        b.name = "MainA".to_string();
        let mut c = UdlDef::parse(SAMPLE)[0].clone();
        c.name = "MainB".to_string();
        std::fs::write(dir.join("userDefineLang.xml"), defs_to_xml(&[b, c])).unwrap();

        assert_eq!(UdlTable::delete_udl_in_dir(&dir, "Spaced Name").unwrap(), 1);
        assert!(!udl_dir.join("custom-file.xml").exists());

        assert_eq!(UdlTable::delete_udl_in_dir(&dir, "MainA").unwrap(), 1);
        let remaining = UdlTable::load_from_dir(&dir);
        let names: Vec<_> = remaining.all().iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["MainB"]);

        assert_eq!(UdlTable::delete_udl_in_dir(&dir, "Missing").unwrap(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_replaces_unsafe_characters() {
        assert_eq!(sanitize_file_name("My Lang!"), "My_Lang");
        assert_eq!(sanitize_file_name("a/b\\c"), "a_b_c");
        assert_eq!(sanitize_file_name("***"), "userlang");
    }
}
