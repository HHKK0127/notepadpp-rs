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
use std::sync::atomic::{AtomicUsize, Ordering};

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::lexer::TokenKind;

pub const FONTSTYLE_BOLD: u8 = 1;
pub const FONTSTYLE_ITALIC: u8 = 2;
pub const FONTSTYLE_UNDERLINE: u8 = 4;

/// Name of the built-in style table (`assets/stylers.model.xml`).
pub const DEFAULT_THEME_NAME: &str = "Default";

const EMBEDDED_STYLERS_XML: &str = include_str!("../assets/stylers.model.xml");

/// Bundled upstream Notepad++ theme XML files, kept verbatim (including each
/// file's license header).
const THEME_XMLS: &[(&str, &str)] = &[
    ("Bespin", include_str!("../assets/themes/Bespin.xml")),
    (
        "Black board",
        include_str!("../assets/themes/Black board.xml"),
    ),
    ("Choco", include_str!("../assets/themes/Choco.xml")),
    (
        "DansLeRuSH-Dark",
        include_str!("../assets/themes/DansLeRuSH-Dark.xml"),
    ),
    (
        "DarkModeDefault",
        include_str!("../assets/themes/DarkModeDefault.xml"),
    ),
    (
        "Deep Black",
        include_str!("../assets/themes/Deep Black.xml"),
    ),
    (
        "Hello Kitty",
        include_str!("../assets/themes/Hello Kitty.xml"),
    ),
    (
        "HotFudgeSundae",
        include_str!("../assets/themes/HotFudgeSundae.xml"),
    ),
    (
        "Mono Industrial",
        include_str!("../assets/themes/Mono Industrial.xml"),
    ),
    ("Monokai", include_str!("../assets/themes/Monokai.xml")),
    ("MossyLawn", include_str!("../assets/themes/MossyLawn.xml")),
    ("Navajo", include_str!("../assets/themes/Navajo.xml")),
    ("Obsidian", include_str!("../assets/themes/Obsidian.xml")),
    (
        "Plastic Code Wrap",
        include_str!("../assets/themes/Plastic Code Wrap.xml"),
    ),
    ("Ruby Blue", include_str!("../assets/themes/Ruby Blue.xml")),
    (
        "Solarized-light",
        include_str!("../assets/themes/Solarized-light.xml"),
    ),
    ("Solarized", include_str!("../assets/themes/Solarized.xml")),
    ("Twilight", include_str!("../assets/themes/Twilight.xml")),
    (
        "Vibrant Ink",
        include_str!("../assets/themes/Vibrant Ink.xml"),
    ),
    ("Zenburn", include_str!("../assets/themes/Zenburn.xml")),
    ("khaki", include_str!("../assets/themes/khaki.xml")),
    (
        "vim Dark Blue",
        include_str!("../assets/themes/vim Dark Blue.xml"),
    ),
];

const THEME_TABLE_COUNT: usize = THEME_XMLS.len() + 1;
static THEME_TABLES: [OnceLock<StyleTable>; THEME_TABLE_COUNT] =
    [const { OnceLock::new() }; THEME_TABLE_COUNT];
static ACTIVE_THEME_INDEX: AtomicUsize = AtomicUsize::new(0);

/// Selectable style theme names in deterministic order: `Default` followed by
/// the bundled upstream themes.
pub fn theme_names() -> Vec<&'static str> {
    std::iter::once(DEFAULT_THEME_NAME)
        .chain(THEME_XMLS.iter().map(|(name, _)| *name))
        .collect()
}

fn theme_index(name: &str) -> Option<usize> {
    if name == DEFAULT_THEME_NAME {
        Some(0)
    } else {
        THEME_XMLS
            .iter()
            .position(|(theme_name, _)| *theme_name == name)
            .map(|index| index + 1)
    }
}

fn theme_name_at(index: usize) -> &'static str {
    if index == 0 {
        DEFAULT_THEME_NAME
    } else {
        THEME_XMLS
            .get(index - 1)
            .map(|(name, _)| *name)
            .unwrap_or(DEFAULT_THEME_NAME)
    }
}

fn theme_xml(name: &str) -> Option<&'static str> {
    if name == DEFAULT_THEME_NAME {
        Some(EMBEDDED_STYLERS_XML)
    } else {
        THEME_XMLS
            .iter()
            .find(|(theme_name, _)| *theme_name == name)
            .map(|(_, xml)| *xml)
    }
}

/// Parse `name` into a fresh style table without touching global state.
///
/// Unknown or unset names fall back to [`DEFAULT_THEME_NAME`].
pub fn load_theme(name: &str) -> StyleTable {
    StyleTable::parse(theme_xml(name).unwrap_or(EMBEDDED_STYLERS_XML))
}

/// Activate the theme named `name` process-wide and return its canonical name.
/// Unknown names fall back to [`DEFAULT_THEME_NAME`].
pub fn set_active_theme(name: &str) -> &'static str {
    let index = theme_index(name).unwrap_or(0);
    ACTIVE_THEME_INDEX.store(index, Ordering::Release);
    theme_name_at(index)
}

/// Canonical name of the active style theme.
pub fn active_theme_name() -> &'static str {
    theme_name_at(ACTIVE_THEME_INDEX.load(Ordering::Acquire))
}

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
                    b"WordsStyle" => {
                        if let Some(lexer) = current.as_mut() {
                            lexer.styles.push(parse_style(&e));
                        }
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
        TABLE.get_or_init(|| StyleTable::parse(EMBEDDED_STYLERS_XML))
    }

    /// The process-wide table for the active style theme.
    pub fn active() -> &'static StyleTable {
        let index = ACTIVE_THEME_INDEX.load(Ordering::Acquire);
        if index == 0 || index >= THEME_TABLE_COUNT {
            return Self::embedded();
        }
        THEME_TABLES[index].get_or_init(|| StyleTable::parse(THEME_XMLS[index - 1].1))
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

    #[test]
    fn theme_catalog_lists_default_and_upstream_themes_in_stable_order() {
        let names = theme_names();
        assert_eq!(names.len(), 23);
        assert_eq!(names[0], "Default");
        assert_eq!(names, theme_names());
        for expected in [
            "Bespin",
            "Black board",
            "Choco",
            "DansLeRuSH-Dark",
            "DarkModeDefault",
            "Deep Black",
            "Hello Kitty",
            "HotFudgeSundae",
            "Mono Industrial",
            "Monokai",
            "MossyLawn",
            "Navajo",
            "Obsidian",
            "Plastic Code Wrap",
            "Ruby Blue",
            "Solarized-light",
            "Solarized",
            "Twilight",
            "Vibrant Ink",
            "Zenburn",
            "khaki",
            "vim Dark Blue",
        ] {
            assert!(names.contains(&expected), "missing theme: {expected}");
        }
    }

    #[test]
    fn theme_loader_parses_every_bundled_theme_without_global_state() {
        for name in theme_names() {
            let table = load_theme(name);
            assert!(table.all().len() >= 90, "{name}: {}", table.all().len());
            assert!(!table.globals().is_empty(), "{name}");
            let cpp = table.lexer("cpp").unwrap_or_else(|| panic!("{name}"));
            assert!(cpp.default_style().is_some(), "{name}");
        }
        let monokai = load_theme("Monokai");
        let cpp = monokai.lexer("cpp").unwrap();
        assert_eq!(
            cpp.style_by_name("DEFAULT").unwrap().fg_color,
            Some(0xF8F8F2)
        );
        assert_eq!(
            cpp.style_by_name("DEFAULT").unwrap().bg_color,
            Some(0x272822)
        );
        let default = load_theme("Default");
        let embedded = StyleTable::embedded();
        assert_eq!(
            default
                .lexer("cpp")
                .unwrap()
                .default_style()
                .unwrap()
                .fg_color,
            embedded
                .lexer("cpp")
                .unwrap()
                .default_style()
                .unwrap()
                .fg_color
        );
    }

    #[test]
    fn unknown_theme_loader_falls_back_to_default() {
        let fallback = load_theme("No Such Theme");
        let default = load_theme("Default");
        assert_eq!(
            fallback
                .lexer("cpp")
                .unwrap()
                .default_style()
                .unwrap()
                .fg_color,
            default
                .lexer("cpp")
                .unwrap()
                .default_style()
                .unwrap()
                .fg_color
        );
    }

    struct ActiveThemeReset;

    impl Drop for ActiveThemeReset {
        fn drop(&mut self) {
            set_active_theme(DEFAULT_THEME_NAME);
        }
    }

    #[test]
    fn active_theme_switches_and_unknown_names_fall_back() {
        static THEME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _lock = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _reset = ActiveThemeReset;
        assert_eq!(active_theme_name(), DEFAULT_THEME_NAME);
        assert_eq!(set_active_theme("Monokai"), "Monokai");
        assert_eq!(active_theme_name(), "Monokai");
        let cpp = StyleTable::active().lexer("cpp").unwrap();
        assert_eq!(
            cpp.default_style().unwrap().bg_color,
            Some(0x272822),
            "active() must expose the selected theme"
        );
        // User overrides apply on top of the active theme.
        let mut cpp = cpp.clone();
        let mut overrides = HashMap::new();
        overrides.insert(
            "DEFAULT".to_string(),
            StyleOverride {
                fg_color: Some(0x112233),
                bg_color: None,
                font_style: None,
            },
        );
        cpp.apply_overrides(&overrides);
        assert_eq!(cpp.default_style().unwrap().fg_color, Some(0x112233));
        assert_eq!(cpp.default_style().unwrap().bg_color, Some(0x272822));
        assert_eq!(
            cpp.style_by_name("STRING").unwrap().fg_color,
            Some(0xE6DB74)
        );
        assert_eq!(set_active_theme("No Such Theme"), DEFAULT_THEME_NAME);
        assert_eq!(active_theme_name(), DEFAULT_THEME_NAME);
        assert_eq!(
            StyleTable::active()
                .lexer("cpp")
                .unwrap()
                .default_style()
                .unwrap()
                .bg_color,
            Some(0xFFFFFF)
        );
    }

    #[test]
    fn preprocessor_style_fallback_is_language_specific() {
        let table = StyleTable::embedded();
        // Generic Preprocessor must not fall back to COMMENT LINE: JS/TS
        // `#field` and D/Ada/MSSQL `#...` tokens must keep their default look.
        assert!(
            table
                .lexer("javascript")
                .unwrap()
                .style_for_kind(TokenKind::Preprocessor)
                .is_none()
        );
        assert_eq!(
            table
                .lexer("cpp")
                .unwrap()
                .style_for_kind(TokenKind::Preprocessor)
                .map(|style| style.name.as_str()),
            Some("PREPROCESSOR")
        );
        assert_eq!(
            table
                .lexer("haskell")
                .unwrap()
                .style_for_kind(TokenKind::HaskellPreprocessor)
                .map(|style| style.name.as_str()),
            Some("COMMENT LINE")
        );
    }

    #[test]
    fn parser_reads_non_empty_words_style_elements() {
        // Bundled themes such as Monokai include
        // `<WordsStyle ...>keywords</WordsStyle>` entries.
        let xml = r#"<NotepadPlus><LexerStyles>
            <LexerType name="mini" desc="Mini" ext="">
                <WordsStyle name="DEFAULT" styleID="0" fgColor="112233" />
                <WordsStyle name="KEYWORD" styleID="1" fgColor="445566" keywordClass="instre1">foo bar</WordsStyle>
            </LexerType>
        </LexerStyles></NotepadPlus>"#;
        let table = StyleTable::parse(xml);
        let mini = table.lexer("mini").unwrap();
        assert_eq!(mini.styles.len(), 2);
        assert_eq!(
            mini.style_by_name("KEYWORD").unwrap().fg_color,
            Some(0x445566)
        );
    }
}
