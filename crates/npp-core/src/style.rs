//! Syntax highlighting styles parsed from Notepad++'s `stylers.model.xml`.
//!
//! The file has two sections:
//! - `<LexerStyles>` with one `<LexerType name="…">` per lexer, each holding
//!   `<WordsStyle>` entries (Scintilla style id, colours, font, keyword class).
//! - `<GlobalStyles>` with `<WidgetStyle>` entries (editor-wide defaults).
//!
//! The whole table is parsed once, lazily, from the embedded XML. Colours are
//! stored as `0xRRGGBB` and the `fontStyle` bits match Notepad++'s
//! `FontStyle` (`1` = bold, `2` = italic, `4` = underline).

use std::collections::HashMap;
use std::sync::OnceLock;

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::lexer::TokenKind;

pub const FONTSTYLE_BOLD: u8 = 1;
pub const FONTSTYLE_ITALIC: u8 = 2;
pub const FONTSTYLE_UNDERLINE: u8 = 4;

/// One `<WordsStyle>` / `<WidgetStyle>` entry.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleDef {
    /// Display name, e.g. `"COMMENT LINE"`.
    pub name: String,
    /// Scintilla style id.
    pub style_id: u32,
    /// Foreground colour (`0xRRGGBB`), if set.
    pub fg_color: Option<u32>,
    /// Background colour (`0xRRGGBB`), if set.
    pub bg_color: Option<u32>,
    /// Font name, if set.
    pub font_name: Option<String>,
    /// `fontStyle` bits (`FONTSTYLE_*`).
    pub font_style: u8,
    /// Font size in points, if set.
    pub font_size: Option<f32>,
    /// Keyword class this style colours (`instre1`, `type1`, …), if any.
    pub keyword_class: Option<String>,
}

impl StyleDef {
    pub(crate) fn empty(name: impl Into<String>, style_id: u32) -> Self {
        Self {
            name: name.into(),
            style_id,
            fg_color: None,
            bg_color: None,
            font_name: None,
            font_style: 0,
            font_size: None,
            keyword_class: None,
        }
    }

    pub fn is_bold(&self) -> bool {
        self.font_style & FONTSTYLE_BOLD != 0
    }

    pub fn is_italic(&self) -> bool {
        self.font_style & FONTSTYLE_ITALIC != 0
    }

    pub fn is_underline(&self) -> bool {
        self.font_style & FONTSTYLE_UNDERLINE != 0
    }
}

/// One `<LexerType>`: all styles for a lexer.
#[derive(Debug, Clone)]
pub struct LexerStyle {
    /// Lexer name (e.g. `"cpp"`), matching `langs.model.xml`'s `_lexerID`.
    pub name: String,
    /// Human description (e.g. `"C++"`).
    pub desc: String,
    pub styles: Vec<StyleDef>,
    by_id: HashMap<u32, usize>,
    by_name: HashMap<String, usize>,
}

impl LexerStyle {
    pub fn style_by_id(&self, style_id: u32) -> Option<&StyleDef> {
        self.by_id.get(&style_id).map(|&i| &self.styles[i])
    }

    pub fn style_by_name(&self, name: &str) -> Option<&StyleDef> {
        self.by_name.get(name).map(|&i| &self.styles[i])
    }

    /// The `DEFAULT` style (Scintilla style 0 for most lexers).
    pub fn default_style(&self) -> Option<&StyleDef> {
        self.style_by_name("DEFAULT")
            .or_else(|| self.style_by_id(0))
    }

    /// First style matching any of `names` (used to map token kinds onto the
    /// slightly different style names lexers use).
    pub fn first_of(&self, names: &[&str]) -> Option<&StyleDef> {
        names.iter().find_map(|name| self.style_by_name(name))
    }

    /// Resolve a token kind to its style, preferring the `<WordsStyle>` whose
    /// `keywordClass` matches the token's keyword class (`instre1`, `type1`,
    /// …) and falling back to the conventional style names.
    ///
    /// For HTML/CSS tables `keywordClass` labels non-keyword styles (e.g.
    /// HTML `TAG` is `instre1`, CSS `PSEUDOCLASS` is `instre2`), so callers
    /// must pass the dedicated kinds those tokenizers emit (`Tag`, `Pseudo`,
    /// `PseudoElement`, …) rather than `Keyword`.
    pub fn style_for_kind(&self, kind: TokenKind) -> Option<&StyleDef> {
        if let Some(class) = kind.keyword_class()
            && let Some(style) = self
                .styles
                .iter()
                .find(|style| style.keyword_class.as_deref() == Some(class))
        {
            return Some(style);
        }
        self.first_of(kind.style_names())
    }

    /// Apply user overrides (from the Style Configurator) to this lexer.
    pub fn apply_overrides(
        &mut self,
        overrides: &std::collections::HashMap<String, StyleOverride>,
    ) {
        if overrides.is_empty() {
            return;
        }
        for style in &mut self.styles {
            if let Some(o) = overrides.get(&style.name) {
                if let Some(fg) = o.fg_color {
                    style.fg_color = Some(fg);
                }
                if let Some(bg) = o.bg_color {
                    style.bg_color = Some(bg);
                }
                if let Some(fs) = o.font_style {
                    style.font_style = fs;
                }
            }
        }
    }

    /// Build a lexer style from a User Defined Language's `<WordsStyle>` list.
    pub fn from_udl(udl: &crate::udl::UdlDef) -> LexerStyle {
        let mut styles = udl.styles.clone();
        for (i, style) in styles.iter_mut().enumerate() {
            style.style_id = i as u32;
            style.keyword_class = udl_keyword_class(&style.name).map(str::to_string);
        }
        let mut lexer = LexerStyle {
            name: udl.name.clone(),
            desc: udl.name.clone(),
            styles,
            by_id: HashMap::new(),
            by_name: HashMap::new(),
        };
        for (i, style) in lexer.styles.iter().enumerate() {
            lexer.by_id.entry(style.style_id).or_insert(i);
            lexer.by_name.entry(style.name.clone()).or_insert(i);
            for alias in udl_style_aliases(&style.name) {
                lexer.by_name.entry(alias.to_string()).or_insert(i);
            }
        }
        lexer
    }
}

/// The full style table parsed from `stylers.model.xml`.
pub struct StyleTable {
    lexers: Vec<LexerStyle>,
    by_name: HashMap<String, usize>,
    globals: Vec<StyleDef>,
    global_by_name: HashMap<String, usize>,
}

impl StyleTable {
    /// Parse a `stylers.model.xml` document. Malformed input yields an empty
    /// table.
    pub fn parse(xml: &str) -> Self {
        let mut lexers: Vec<LexerStyle> = Vec::new();
        let mut globals: Vec<StyleDef> = Vec::new();
        let mut reader = Reader::from_str(xml);
        reader.config_mut().trim_text(true);

        let mut current: Option<LexerStyle> = None;
        let mut in_globals = false;

        loop {
            match reader.read_event() {
                Ok(Event::Start(e)) => match e.local_name().as_ref() {
                    b"GlobalStyles" => in_globals = true,
                    b"LexerStyles" => in_globals = false,
                    b"LexerType" => {
                        current = Some(LexerStyle {
                            name: xml_attr(&e, b"name"),
                            desc: xml_attr(&e, b"desc"),
                            styles: Vec::new(),
                            by_id: HashMap::new(),
                            by_name: HashMap::new(),
                        });
                    }
                    _ => {}
                },
                Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                    b"WordsStyle" => {
                        if let Some(lexer) = current.as_mut() {
                            lexer.styles.push(parse_style(&e));
                        }
                    }
                    b"WidgetStyle" => globals.push(parse_style(&e)),
                    _ => {}
                },
                Ok(Event::End(e)) => match e.local_name().as_ref() {
                    b"GlobalStyles" => in_globals = false,
                    b"LexerType" => {
                        if let Some(mut lexer) = current.take() {
                            for (i, style) in lexer.styles.iter().enumerate() {
                                lexer.by_id.entry(style.style_id).or_insert(i);
                                lexer.by_name.entry(style.name.clone()).or_insert(i);
                            }
                            lexers.push(lexer);
                        }
                    }
                    _ => {}
                },
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
        let _ = in_globals;

        let by_name = lexers
            .iter()
            .enumerate()
            .map(|(i, lexer)| (lexer.name.clone(), i))
            .collect();
        let global_by_name = globals
            .iter()
            .enumerate()
            .map(|(i, style)| (style.name.clone(), i))
            .collect();

        Self {
            lexers,
            by_name,
            globals,
            global_by_name,
        }
    }

    /// The process-wide table parsed from the embedded `stylers.model.xml`.
    pub fn embedded() -> &'static StyleTable {
        static TABLE: OnceLock<StyleTable> = OnceLock::new();
        TABLE.get_or_init(|| StyleTable::parse(include_str!("../assets/stylers.model.xml")))
    }

    pub fn all(&self) -> &[LexerStyle] {
        &self.lexers
    }

    pub fn lexer(&self, name: &str) -> Option<&LexerStyle> {
        self.by_name.get(name).map(|&i| &self.lexers[i])
    }

    /// Global widget styles (`<GlobalStyles>`).
    pub fn globals(&self) -> &[StyleDef] {
        &self.globals
    }

    pub fn global(&self, name: &str) -> Option<&StyleDef> {
        self.global_by_name.get(name).map(|&i| &self.globals[i])
    }
}

/// Map UDL keyword style names (`KEYWORDS1`…`KEYWORDS8`) onto the
/// `TokenKind::keyword_class` labels used by the UDL lexer.
fn udl_keyword_class(name: &str) -> Option<&'static str> {
    match name {
        "KEYWORDS1" => Some("instre1"),
        "KEYWORDS2" => Some("instre2"),
        "KEYWORDS3" => Some("type1"),
        "KEYWORDS4" => Some("type2"),
        "KEYWORDS5" => Some("type3"),
        "KEYWORDS6" => Some("type4"),
        "KEYWORDS7" => Some("type5"),
        "KEYWORDS8" => Some("type6"),
        _ => None,
    }
}

/// Aliases so the shared `TokenKind::style_names` lookup finds UDL style names
/// (`KEYWORDS1`, `LINE COMMENTS`, `DELIMITERS1`, …).
fn udl_style_aliases(name: &str) -> &'static [&'static str] {
    match name {
        "COMMENTS" => &["COMMENT", "COMMENT BLOCK", "BLOCK COMMENT"],
        "LINE COMMENTS" => &["COMMENT LINE", "LINE COMMENT", "COMMENT"],
        "NUMBERS" => &["NUMBER"],
        "OPERATORS" => &["OPERATOR"],
        "KEYWORDS1" | "KEYWORDS2" | "KEYWORDS3" | "KEYWORDS4" | "KEYWORDS5" | "KEYWORDS6"
        | "KEYWORDS7" | "KEYWORDS8" => &["KEYWORDS", "KEYWORD"],
        "DELIMITERS1" | "DELIMITERS2" | "DELIMITERS3" | "DELIMITERS4" | "DELIMITERS5"
        | "DELIMITERS6" | "DELIMITERS7" | "DELIMITERS8" => &["STRING", "CHARACTER"],
        _ => &[],
    }
}

fn parse_style(e: &quick_xml::events::BytesStart<'_>) -> StyleDef {
    let mut style = StyleDef::empty("", 0);
    for attr in e.attributes().flatten() {
        let value = attr_string(&attr);
        match attr.key.as_ref() {
            b"name" => style.name = value,
            b"styleID" => style.style_id = value.parse().unwrap_or(0),
            b"fgColor" => style.fg_color = parse_color(&value),
            b"bgColor" => style.bg_color = parse_color(&value),
            b"fontName" => style.font_name = non_empty(value),
            b"fontStyle" => style.font_style = value.parse().unwrap_or(0),
            b"fontSize" => style.font_size = value.parse::<f32>().ok(),
            b"keywordClass" => style.keyword_class = non_empty(value),
            _ => {}
        }
    }
    style
}

fn parse_color(value: &str) -> Option<u32> {
    let value = value.trim();
    let value = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .unwrap_or(value);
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

fn non_empty(value: String) -> Option<String> {
    if value.is_empty() { None } else { Some(value) }
}

/// A user override for one style (`stylers.json`).
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct StyleOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fg_color: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg_color: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_style: Option<u8>,
}

/// User style overrides: lexer name → style name → override.
pub type UserStyles =
    std::collections::HashMap<String, std::collections::HashMap<String, StyleOverride>>;

/// Path of the user style overrides (`<config>/stylers.json`).
pub fn user_styles_path() -> std::path::PathBuf {
    crate::config::Config::config_dir().join("stylers.json")
}

/// Load the user style overrides (empty when missing or unreadable).
pub fn load_user_styles() -> UserStyles {
    let Ok(text) = std::fs::read_to_string(user_styles_path()) else {
        return UserStyles::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// Persist the user style overrides.
pub fn save_user_styles(styles: &UserStyles) -> std::io::Result<()> {
    let path = user_styles_path();
    let text = serde_json::to_string_pretty(styles).unwrap_or_else(|_| "{}".to_string());
    crate::atomic::atomic_write_private_str(&path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_large() {
        let table = StyleTable::embedded();
        assert!(table.all().len() >= 90, "got {}", table.all().len());
        assert!(table.lexer("cpp").is_some());
        assert!(table.lexer("python").is_some());
    }

    #[test]
    fn cpp_styles_have_colors_and_keyword_classes() {
        let cpp = StyleTable::embedded().lexer("cpp").unwrap();
        let comment = cpp.style_by_name("COMMENT LINE").unwrap();
        assert_eq!(comment.fg_color, Some(0x008000));
        assert_eq!(comment.style_id, 2);
        let instre = cpp.style_by_name("INSTRUCTION WORD").unwrap();
        assert_eq!(instre.keyword_class.as_deref(), Some("instre1"));
        assert!(instre.is_bold());
        let default = cpp.default_style().unwrap();
        assert_eq!(default.fg_color, Some(0x000000));
    }

    #[test]
    fn lookup_by_id_and_first_of() {
        let cpp = StyleTable::embedded().lexer("cpp").unwrap();
        assert_eq!(cpp.style_by_id(2).unwrap().name, "COMMENT LINE");
        assert_eq!(cpp.first_of(&["NOPE", "NUMBER"]).unwrap().name, "NUMBER");
        assert!(cpp.first_of(&["NOPE"]).is_none());
    }

    #[test]
    fn style_for_kind_prefers_keyword_class_styles() {
        let table = StyleTable::embedded();
        let rust = table.lexer("rust").unwrap();
        for (kind, name) in [
            (TokenKind::Keyword, "KEYWORDS 1"),
            (TokenKind::Keyword2, "KEYWORDS 2"),
            (TokenKind::Type, "KEYWORDS 3"),
            (TokenKind::Type2, "KEYWORDS 4"),
            (TokenKind::Type3, "KEYWORDS 5"),
            (TokenKind::Type4, "KEYWORDS 6"),
            (TokenKind::Type5, "KEYWORDS 7"),
        ] {
            assert_eq!(
                rust.style_for_kind(kind).map(|s| s.name.as_str()),
                Some(name),
                "{kind:?}"
            );
        }
        let lua = table.lexer("lua").unwrap();
        assert_eq!(
            lua.style_for_kind(TokenKind::Keyword2)
                .map(|s| s.name.as_str()),
            Some("FUNC1")
        );
        assert_eq!(
            lua.style_for_kind(TokenKind::Type).map(|s| s.name.as_str()),
            Some("FUNC2")
        );
        assert_eq!(
            lua.style_for_kind(TokenKind::Type5)
                .map(|s| s.name.as_str()),
            Some("USER KEYWORDS 3")
        );
        // Fallback to the conventional names when no style declares the
        // keyword class.
        let cpp = table.lexer("cpp").unwrap();
        assert_eq!(
            cpp.style_for_kind(TokenKind::Keyword)
                .map(|s| s.name.as_str()),
            Some("INSTRUCTION WORD")
        );
        assert_eq!(
            cpp.style_for_kind(TokenKind::Type).map(|s| s.name.as_str()),
            Some("TYPE WORD")
        );
    }

    #[test]
    fn global_styles_are_parsed() {
        let table = StyleTable::embedded();
        assert!(!table.globals().is_empty());
        // The editor default style is present.
        assert!(table.globals().iter().any(|s| s.name == "Default Style"));
    }

    #[test]
    fn user_overrides_apply() {
        let mut lexer = StyleTable::embedded().lexer("cpp").unwrap().clone();
        let mut inner = std::collections::HashMap::new();
        inner.insert(
            "DEFAULT".to_string(),
            StyleOverride {
                fg_color: Some(0x112233),
                bg_color: None,
                font_style: Some(1),
            },
        );
        lexer.apply_overrides(&inner);
        let default = lexer.default_style().unwrap();
        assert_eq!(default.fg_color, Some(0x112233));
        assert!(default.is_bold());
    }

    #[test]
    fn udl_style_aliases_resolve() {
        let xml = r#"<NotepadPlus><UserLang name="Mini" ext="mn">
            <Styles>
                <WordsStyle name="DEFAULT" fgColor="000000" fontStyle="0" />
                <WordsStyle name="KEYWORDS1" fgColor="0000FF" fontStyle="1" />
                <WordsStyle name="LINE COMMENTS" fgColor="008000" fontStyle="0" />
                <WordsStyle name="NUMBERS" fgColor="FF0000" fontStyle="0" />
            </Styles>
        </UserLang></NotepadPlus>"#;
        let defs = crate::udl::UdlDef::parse(xml);
        let style = LexerStyle::from_udl(&defs[0]);
        assert!(style.first_of(&["KEYWORDS"]).is_some());
        assert!(style.first_of(&["COMMENT LINE"]).is_some());
        assert!(style.first_of(&["NUMBER"]).is_some());
        assert!(style.default_style().is_some());
        // UDL styles have no `keywordClass`, so `style_for_kind` falls back
        // to the alias-normalised style names.
        assert_eq!(
            style
                .style_for_kind(TokenKind::Keyword)
                .map(|s| s.name.as_str()),
            Some("KEYWORDS1")
        );
    }

    #[test]
    fn keyword_class_for_non_keyword_markup_and_css_tables() {
        let table = StyleTable::embedded();
        // HTML/CSS assign `keywordClass` to non-keyword styles, but their
        // tokenizers emit the dedicated token kinds; keep that behaviour
        // pinned so a future `Keyword`-producing change is caught.
        let html = table.lexer("html").unwrap();
        assert_eq!(
            html.style_for_kind(TokenKind::Keyword)
                .map(|s| s.name.as_str()),
            Some("TAG")
        );
        assert_eq!(
            html.style_for_kind(TokenKind::Tag).map(|s| s.name.as_str()),
            Some("TAG")
        );
        let css = table.lexer("css").unwrap();
        assert_eq!(
            css.style_for_kind(TokenKind::Keyword)
                .map(|s| s.name.as_str()),
            Some("IDENTIFIER")
        );
        assert_eq!(
            css.style_for_kind(TokenKind::LegacyPseudoElement)
                .map(|s| s.name.as_str()),
            Some("LEGACY PSEUDOELEMENT")
        );
        assert_eq!(
            css.style_for_kind(TokenKind::Type5)
                .map(|s| s.name.as_str()),
            Some("LEGACY PSEUDOELEMENT")
        );
    }

    #[test]
    fn parse_color_accepts_hex_prefix() {
        assert_eq!(parse_color("112233"), Some(0x112233));
        assert_eq!(parse_color("0x112233"), Some(0x112233));
        assert_eq!(parse_color("0XABCDEF"), Some(0xABCDEF));
        assert_eq!(parse_color(""), None);
        assert_eq!(parse_color("0x"), None);
        assert_eq!(parse_color("zz"), None);
    }

    #[test]
    fn unknown_lexer_is_none() {
        assert!(StyleTable::embedded().lexer("no-such-lexer").is_none());
    }
}
