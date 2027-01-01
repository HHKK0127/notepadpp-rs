//! User Defined Languages (UDL), Notepad++'s `userDefineLang.xml` format.
//!
//! A UDL describes a custom language by extension: keyword lists, comment and
//! delimiter markers, and per-token styles. Upstream reference:
//! `PowerEditor/src/WinControls/UserDefineDialog/*` and
//! `PowerEditor/src/ScintillaComponent/UserDefineLanguage*`.
//!
//! We parse the v2.x XML and expose enough to build a lexer and a style table:
//! keyword classes (`Keywords1`…`Keywords8`), the comment markers (`00`/`01`
//! line, `02`/`03` block), operators, number rules, delimiters, keyword
//! prefix flags and the `<WordsStyle>` colours.

use std::fmt;
use std::path::{Path, PathBuf};

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::config::Config;
use crate::style::StyleDef;

/// Error returned by UDL validation, parsing and file operations.
#[derive(Debug)]
pub enum UdlError {
    Io(std::io::Error),
    InvalidXml(String),
    NoLanguages,
    MissingName,
    MissingExtension(String),
    DuplicateName(String),
    NotFound(String),
}

impl fmt::Display for UdlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::InvalidXml(msg) => write!(f, "invalid UDL XML: {msg}"),
            Self::NoLanguages => write!(f, "no <UserLang> definition found"),
            Self::MissingName => write!(f, "language name is empty"),
            Self::MissingExtension(name) => write!(f, "language \"{name}\" has no extensions"),
            Self::DuplicateName(name) => write!(f, "language \"{name}\" already exists"),
            Self::NotFound(name) => write!(f, "language \"{name}\" was not found"),
        }
    }
}

impl std::error::Error for UdlError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for UdlError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

/// Validation error for one vocabulary field in the UDL manager form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdlFieldError {
    field: &'static str,
    message: String,
}

impl UdlFieldError {
    fn new(field: &'static str, message: impl Into<String>) -> Self {
        Self {
            field,
            message: message.into(),
        }
    }

    /// Form field that failed validation (for example `"Operators1"`).
    pub fn field(&self) -> &'static str {
        self.field
    }

    /// English reason; the UI wraps it with localized framing.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for UdlFieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.field, self.message)
    }
}

impl std::error::Error for UdlFieldError {}

/// One preserved XML attribute (decoded value; re-escaped on write).
#[derive(Debug, Clone, PartialEq, Eq)]
struct UdlXmlAttr {
    name: String,
    value: String,
}

/// One direct content item inside a modeled `<Keywords>` or `<WordsStyle>`.
///
/// Text nodes stay in model form (unresolved entity references and PUA
/// escaping preserved); unknown child elements are kept as their original raw
/// XML slice so nested markup, text and relative order round-trip unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
enum UdlInlineChild {
    /// Direct text content in model form.
    Text(String),
    /// Raw XML slice of an unmodeled child element, comment or PI.
    Raw(String),
}

/// Attributes and unmodeled inline children carried by a named element
/// (keyword class/list or style).
#[derive(Debug, Clone, PartialEq, Eq)]
struct UdlNamedAttrs {
    name: String,
    attrs: Vec<UdlXmlAttr>,
    children: Vec<UdlInlineChild>,
}

/// How a token in `<Keywords name="Comments">` maps to the model.
///
/// Each variant carries the original token string so repeated markers of the
/// same kind survive untouched. Only the first marker of each kind is kept in
/// sync with the `UdlDef::comment_*` fields.
#[derive(Debug, Clone, PartialEq, Eq)]
enum UdlCommentMarker {
    /// `00<comment_line>` (edited via `UdlDef::comment_line`).
    Line(String),
    /// Upstream `01<continue>` line-comment continuation marker.
    LineContinue(String),
    /// Upstream `02<close>` early line-comment closer.
    LineClose(String),
    /// Legacy `02<comment_start>` / upstream `03<comment_start>`.
    BlockStart(String),
    /// Legacy `03<comment_end>` / upstream `04<comment_end>`.
    BlockEnd(String),
    /// Any other marker (blank codes, legacy `01`/`04`, …), kept verbatim.
    Raw(String),
}

/// Child order/layout of `<UserLang>`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum UdlUserLangChild {
    Settings,
    KeywordLists,
    Styles,
    Raw(String),
}

/// One `<Keywords name="Delimiters">` entry (`00[`, `03((EOL `))`, …).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdlDelimiterEntry {
    /// Two-digit marker code (`00` = delimiter 1 open, `01` = escape, `02` = close, …).
    pub code: u8,
    /// Raw value after the code, kept as written (`[`, `((EOL `))`, …).
    pub raw: String,
}

/// One upstream open-entry of a delimiter group (an open code occurrence with
/// the matching escape/close entries selected by its entry number).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UdlDelimiterEntrySpec {
    /// Alternative opening tokens for this entry (`((A B))` holds both).
    pub open: Vec<String>,
    /// Escape tokens selected for this open entry.
    pub escape: Vec<String>,
    /// Close tokens selected for this open entry.
    pub close: Vec<String>,
    /// `((EOL ...))` in the open entry opens the delimiter at line end.
    pub open_at_eol: bool,
    /// `((EOL ...))` in the escape entry escapes the next line's first char.
    pub escape_at_eol: bool,
    /// `((EOL ...))` in the close entry closes the delimiter at line end.
    pub close_at_eol: bool,
}

/// Parsed delimiter rule for one of the eight UDL delimiter groups.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UdlDelimiterSpec {
    /// Opening sequences (flattened across entries for compatibility).
    pub open: Vec<String>,
    /// Escape sequences (flattened across entries for compatibility).
    pub escape: Vec<String>,
    /// Closing sequences (flattened across entries for compatibility).
    pub close: Vec<String>,
    /// A `((EOL))` marker opens the delimiter at end of line.
    pub open_at_eol: bool,
    /// A `((EOL))` marker escapes the first character of the next line.
    pub escape_at_eol: bool,
    /// A `((EOL))` marker closes the delimiter at end of line.
    pub close_at_eol: bool,
    /// Per-open-entry rules aligned by upstream open entry index.
    pub entries: Vec<UdlDelimiterEntrySpec>,
}

/// Child order/layout of `<Settings>`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum UdlSettingsChild {
    Global,
    Raw(String),
}

/// Entry order/layout of `<KeywordLists>`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum UdlKeywordListsChild {
    Comments,
    Class(String),
    /// Modeled named list (`Operators*`, `Numbers, …`, `Delimiters`).
    Named(String),
    Raw(String),
}

/// Child order/layout of `<Styles>`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum UdlStylesChild {
    Style(String),
    Raw(String),
}

/// Unmodeled XML retained while editing and re-writing a UDL definition.
///
/// Unknown attributes on modeled elements, unknown child elements (for
/// example non-modeled `<Keywords>` lists, folding rules, or elements nested
/// directly under modeled `<Keywords>` / `<WordsStyle>`), unmodeled comment
/// markers (`01`, `04` …) and unknown direct children of `<UserLang>` are
/// preserved in document order. Modeled fields (`name`, `ext`, keywords,
/// comments, styles, `caseIgnored`, operators, numbers, delimiters and
/// keyword prefix flags) are written from [`UdlDef`], so edits update those
/// values without discarding the rest of the XML.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UdlXmlExtras {
    userlang_attrs: Vec<UdlXmlAttr>,
    userlang_children: Vec<UdlUserLangChild>,
    settings_attrs: Vec<UdlXmlAttr>,
    settings_children: Vec<UdlSettingsChild>,
    global_attrs: Vec<UdlXmlAttr>,
    global_children: Vec<String>,
    global_has_decimal_separator: bool,
    global_has_force_pure_lc: bool,
    prefix_attrs: Vec<UdlXmlAttr>,
    prefix_original: Option<[bool; 8]>,
    keyword_lists_attrs: Vec<UdlXmlAttr>,
    keyword_lists_children: Vec<UdlKeywordListsChild>,
    keyword_attrs: Vec<UdlNamedAttrs>,
    comments_attrs: Vec<UdlXmlAttr>,
    comments_markers: Vec<UdlCommentMarker>,
    /// Whether the `<Keywords name="Comments">` codes follow upstream
    /// `LexUser` numbering (`00`/`01`/`02` line open/continue/close,
    /// `03`/`04` block open/close) instead of the legacy repository layout
    /// (`00` line, `02`/`03` block open/close).
    comments_upstream_codes: bool,
    comments_children: Vec<UdlInlineChild>,
    styles_attrs: Vec<UdlXmlAttr>,
    styles_children: Vec<UdlStylesChild>,
    style_attrs: Vec<UdlNamedAttrs>,
}

/// One `<UserLang>` definition.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UdlDef {
    pub name: String,
    /// Lower-cased file extensions (without the dot).
    pub extensions: Vec<String>,
    /// `(class, words)` pairs, e.g. `("Keywords1", "int float")`.
    pub keywords: Vec<(String, String)>,
    /// Line comment opener (`00`), if any.
    pub comment_line: Option<String>,
    /// First upstream line-comment continuation marker (`01`), if any.
    /// Additional `01` markers are stored in `comment_line_continue_extras`.
    pub comment_line_continue: Option<String>,
    /// Additional upstream line-comment continuation markers (`01`) after the
    /// first, in document order. Kept in model-encoded form.
    pub comment_line_continue_extras: Vec<String>,
    /// First upstream early line-comment closer (`02`), if any.
    /// Additional `02` markers are stored in `comment_line_close_extras`.
    pub comment_line_close: Option<String>,
    /// Additional upstream early line-comment closers (`02`) after the first,
    /// in document order. Kept in model-encoded form.
    pub comment_line_close_extras: Vec<String>,
    /// Block comment opener (legacy `02` / upstream `03`), if any.
    pub comment_start: Option<String>,
    /// Block comment closer (legacy `03` / upstream `04`), if any.
    pub comment_end: Option<String>,
    /// Per-token styles (name + colours).
    pub styles: Vec<StyleDef>,
    /// `caseIgnored="yes"` in `<Global>`.
    pub case_ignored: bool,
    /// `<Keywords name="Operators">` / `"Operators1"` tokens (longest match first).
    pub operators1: Vec<String>,
    /// `<Keywords name="Operators2">` tokens.
    pub operators2: Vec<String>,
    /// `<Keywords name="Numbers, prefix1">` tokens.
    pub number_prefix1: Vec<String>,
    /// `<Keywords name="Numbers, prefix2">` tokens.
    pub number_prefix2: Vec<String>,
    /// `<Keywords name="Numbers, extras1">` tokens.
    pub number_extras1: Vec<String>,
    /// `<Keywords name="Numbers, extras2">` tokens.
    pub number_extras2: Vec<String>,
    /// `<Keywords name="Numbers, suffix1">` tokens.
    pub number_suffix1: Vec<String>,
    /// `<Keywords name="Numbers, suffix2">` tokens.
    pub number_suffix2: Vec<String>,
    /// `<Keywords name="Numbers, range">` tokens.
    pub number_range: Vec<String>,
    /// `<Keywords name="Delimiters">` entries in document order.
    pub delimiters: Vec<UdlDelimiterEntry>,
    /// `<Global decimalSeparator>` (`0` dot, `1` comma, `2` both).
    pub decimal_separator: u8,
    /// `<Global forcePureLC>` (`0` anywhere, `1` start of line, `2` after
    /// whitespace only).
    pub force_pure_lc: u8,
    /// `<Prefix Keywords1="yes" …>` flags (index 0 = `Keywords1`).
    pub keyword_prefix: [bool; 8],
    /// Unmodeled XML attributes/elements preserved across edits.
    pub preserved_xml: UdlXmlExtras,
}

/// Text fields for the vocabulary section of the UDL manager form.
///
/// Token lists (`Operators*`, `Numbers*`) are whitespace-separated; an empty
/// field clears the list. Keyword classes `Keywords2`..`Keywords8` are also
/// whitespace-separated; an empty field clears that class. Delimiters use
/// `N: open | escape | close` groups separated by `;` (tokens containing `|`,
/// `;` or `"`, and tokens starting with `((`, are double-quoted; `""` escapes
/// a quote; delimiters cannot contain whitespace). All non-whitespace tokens
/// are accepted, including tokens starting with `((` and tokens containing
/// `)` or `))`. `EOL` is accepted in every slot: open opens at end of line
/// and continues on the next line, escape skips the first character of the
/// next line, and close closes at end of line. Per-entry ownership is
/// preserved: by default whitespace-separated tokens in a slot are separate
/// entries (matching legacy forms), while a comma (`A, B`) separates entries
/// and `+` (`A + B`) groups alternative candidates inside one entry. An empty
/// placeholder entry is written `""` (the form never emits leading or trailing
/// commas), and groups containing only empty placeholders are omitted. `EOL`
/// after an entry (or as an alternative in an extended entry) sets that
/// entry's EOL flag. Tokens containing `+` or `,` (as well as `|`, `;` or `"`)
/// are double-quoted. Unchanged groups keep their original XML entries
/// exactly. In XML `((...))` groups, tokens containing `)` or `"` are stored
/// double-quoted with `""` escapes so `))` inside a token cannot terminate
/// the group; quote-looking spans that decode to whitespace or do not require
/// quoting keep the legacy whitespace-split interpretation. Prefix lists
/// `Keywords1`..`Keywords8` separated by whitespace or commas.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UdlVocabularyForm {
    pub keywords2: String,
    pub keywords3: String,
    pub keywords4: String,
    pub keywords5: String,
    pub keywords6: String,
    pub keywords7: String,
    pub keywords8: String,
    pub operators1: String,
    pub operators2: String,
    pub number_prefix1: String,
    pub number_prefix2: String,
    pub number_extras1: String,
    pub number_extras2: String,
    pub number_suffix1: String,
    pub number_suffix2: String,
    pub number_range: String,
    pub delimiters: String,
    pub decimal_separator: String,
    pub keyword_prefix: String,
}

impl UdlVocabularyForm {
    /// Build the form strings from an installed definition.
    pub fn from_def(def: &UdlDef) -> Self {
        Self {
            keywords2: format_udl_keyword_words(def.keyword_class("Keywords2")),
            keywords3: format_udl_keyword_words(def.keyword_class("Keywords3")),
            keywords4: format_udl_keyword_words(def.keyword_class("Keywords4")),
            keywords5: format_udl_keyword_words(def.keyword_class("Keywords5")),
            keywords6: format_udl_keyword_words(def.keyword_class("Keywords6")),
            keywords7: format_udl_keyword_words(def.keyword_class("Keywords7")),
            keywords8: format_udl_keyword_words(def.keyword_class("Keywords8")),
            operators1: format_udl_token_list(&def.operators1()),
            operators2: format_udl_token_list(&def.operators2()),
            number_prefix1: format_udl_token_list(&def.number_prefix1()),
            number_prefix2: format_udl_token_list(&def.number_prefix2()),
            number_extras1: format_udl_token_list(&def.number_extras1()),
            number_extras2: format_udl_token_list(&def.number_extras2()),
            number_suffix1: format_udl_token_list(&def.number_suffix1()),
            number_suffix2: format_udl_token_list(&def.number_suffix2()),
            number_range: format_udl_token_list(&def.number_range()),
            delimiters: format_udl_delimiter_groups(&def.delimiter_entries()),
            decimal_separator: def.decimal_separator.to_string(),
            keyword_prefix: format_udl_keyword_prefix(&def.keyword_prefix),
        }
    }

    /// Parse and validate every vocabulary field, then apply them atomically.
    ///
    /// Nothing is modified when any field is invalid. Cleared token lists,
    /// keyword classes `Keywords2`..`Keywords8` and prefix flags follow the
    /// `Keywords1` convention: empty means remove. Unchanged keyword classes
    /// are left untouched (including their original XML spacing/attributes).
    pub fn apply_to(&self, def: &mut UdlDef) -> Result<(), UdlFieldError> {
        let keywords2 = parse_udl_keyword_words("Keywords2", &self.keywords2)?;
        let keywords3 = parse_udl_keyword_words("Keywords3", &self.keywords3)?;
        let keywords4 = parse_udl_keyword_words("Keywords4", &self.keywords4)?;
        let keywords5 = parse_udl_keyword_words("Keywords5", &self.keywords5)?;
        let keywords6 = parse_udl_keyword_words("Keywords6", &self.keywords6)?;
        let keywords7 = parse_udl_keyword_words("Keywords7", &self.keywords7)?;
        let keywords8 = parse_udl_keyword_words("Keywords8", &self.keywords8)?;
        let operators1 = parse_udl_token_list("Operators1", &self.operators1)?;
        let operators2 = parse_udl_token_list("Operators2", &self.operators2)?;
        let number_prefix1 = parse_udl_token_list("Numbers prefix1", &self.number_prefix1)?;
        let number_prefix2 = parse_udl_token_list("Numbers prefix2", &self.number_prefix2)?;
        let number_extras1 = parse_udl_token_list("Numbers extras1", &self.number_extras1)?;
        let number_extras2 = parse_udl_token_list("Numbers extras2", &self.number_extras2)?;
        let number_suffix1 = parse_udl_token_list("Numbers suffix1", &self.number_suffix1)?;
        let number_suffix2 = parse_udl_token_list("Numbers suffix2", &self.number_suffix2)?;
        let number_range = parse_udl_token_list("Numbers range", &self.number_range)?;
        let delimiters = parse_udl_delimiter_groups(&self.delimiters)?;
        let decimal_separator = parse_udl_decimal_separator(&self.decimal_separator)?;
        let keyword_prefix = parse_udl_keyword_prefix(&self.keyword_prefix)?;

        let old_specs = def.delimiter_specs();
        let new_specs = delimiter_specs_from_entries(&delimiters);
        let changed_groups: [bool; 8] = std::array::from_fn(|group| {
            !delimiter_spec_group_eq(&old_specs[group], &new_specs[group])
        });
        for (class, words) in [
            ("Keywords2", keywords2),
            ("Keywords3", keywords3),
            ("Keywords4", keywords4),
            ("Keywords5", keywords5),
            ("Keywords6", keywords6),
            ("Keywords7", keywords7),
            ("Keywords8", keywords8),
        ] {
            apply_udl_keyword_words(def, class, &words);
        }
        if def.operators1() != operators1 {
            def.operators1 = encode_model_token_list(&operators1);
        }
        if def.operators2() != operators2 {
            def.operators2 = encode_model_token_list(&operators2);
        }
        if def.number_prefix1() != number_prefix1 {
            def.number_prefix1 = encode_model_token_list(&number_prefix1);
        }
        if def.number_prefix2() != number_prefix2 {
            def.number_prefix2 = encode_model_token_list(&number_prefix2);
        }
        if def.number_extras1() != number_extras1 {
            def.number_extras1 = encode_model_token_list(&number_extras1);
        }
        if def.number_extras2() != number_extras2 {
            def.number_extras2 = encode_model_token_list(&number_extras2);
        }
        if def.number_suffix1() != number_suffix1 {
            def.number_suffix1 = encode_model_token_list(&number_suffix1);
        }
        if def.number_suffix2() != number_suffix2 {
            def.number_suffix2 = encode_model_token_list(&number_suffix2);
        }
        if def.number_range() != number_range {
            def.number_range = encode_model_token_list(&number_range);
        }
        let delimiters: Vec<UdlDelimiterEntry> = delimiters
            .into_iter()
            .map(|entry| UdlDelimiterEntry {
                code: entry.code,
                raw: encode_model_public(&entry.raw),
            })
            .collect();
        def.decimal_separator = decimal_separator;
        def.keyword_prefix = keyword_prefix;
        if changed_groups.iter().any(|changed| *changed) {
            // Replace only groups whose semantic rules changed; unchanged groups
            // keep their original XML entries (including per-entry candidate
            // and EOL grouping). Entries outside `00`..`23` stay intact too.
            let mut merged = Vec::new();
            for (group, changed) in changed_groups.iter().enumerate() {
                let source = if *changed {
                    &delimiters
                } else {
                    &def.delimiters
                };
                merged.extend(
                    source
                        .iter()
                        .filter(|entry| entry.code < 24 && (entry.code / 3) as usize == group)
                        .cloned(),
                );
            }
            merged.extend(
                def.delimiters
                    .iter()
                    .filter(|entry| entry.code >= 24)
                    .cloned(),
            );
            def.delimiters = merged;
        }
        Ok(())
    }
}

/// Separator between parts of a multi-part UDL keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UdlKeywordSeparator {
    /// `\v` / double-quoted phrase: spaces, tabs and newlines.
    Whitespace,
    /// `\b` / single-quoted phrase: spaces and tabs, but no newlines.
    Horizontal,
}

/// One parsed entry of a UDL keyword class. Single-part entries hold one
/// `parts` element and no separators.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UdlKeywordPattern {
    pub parts: Vec<String>,
    pub separators: Vec<UdlKeywordSeparator>,
}

impl UdlKeywordPattern {
    pub(crate) fn is_multipart(&self) -> bool {
        self.parts.len() > 1
    }
}

/// Split a keyword class into raw tokens without splitting inside double or
/// single quoted phrases (and keeping backslash escapes intact). Actual VT
/// (`\u{000B}`) and BS (`\u{0008}`) are kept inside the token so they can act
/// as multi-part separators rather than token boundaries.
fn split_udl_keyword_raw_tokens(raw: &str) -> Vec<String> {
    let chars: Vec<char> = raw.chars().collect();
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\'
            && let Some(&next) = chars.get(i + 1)
        {
            token.push(c);
            token.push(next);
            i += 2;
            continue;
        }
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            token.push(c);
            i += 1;
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                token.push(c);
                i += 1;
            }
            '\u{000B}' | '\u{0008}' => {
                token.push(c);
                i += 1;
            }
            c if c.is_whitespace() => {
                if !token.is_empty() {
                    tokens.push(std::mem::take(&mut token));
                }
                i += 1;
            }
            _ => {
                token.push(c);
                i += 1;
            }
        }
    }
    if !token.is_empty() {
        tokens.push(token);
    }
    tokens
}

/// Parse the raw entries of a UDL keyword class using the upstream
/// `ScintillaEditView` quote syntax (`"else if"` -> `else\vif`, `'else if'`
/// -> `else\bif`, `\"`/`\'`/`\\` escapes), and also accept explicit
/// `\v`/`\b` escapes and actual VT/BS characters.
pub(crate) fn parse_udl_keyword_patterns(raw: &str) -> Vec<UdlKeywordPattern> {
    split_udl_keyword_raw_tokens(raw)
        .iter()
        .filter_map(|token| parse_udl_keyword_pattern(token))
        .collect()
}

fn parse_udl_keyword_pattern(token: &str) -> Option<UdlKeywordPattern> {
    let chars: Vec<char> = token.chars().collect();
    let mut parts: Vec<String> = Vec::new();
    let mut separators: Vec<UdlKeywordSeparator> = Vec::new();
    let mut current = String::new();
    let mut pending_sep: Option<UdlKeywordSeparator> = None;
    let mut quote: Option<char> = None;
    let mut i = 0;

    let push_char = |ch: char,
                     parts: &mut Vec<String>,
                     separators: &mut Vec<UdlKeywordSeparator>,
                     current: &mut String,
                     pending_sep: &mut Option<UdlKeywordSeparator>| {
        if current.is_empty()
            && !parts.is_empty()
            && let Some(sep) = pending_sep.take()
        {
            separators.push(sep);
        }
        current.push(ch);
    };
    let record_sep = |sep: UdlKeywordSeparator,
                      parts: &mut Vec<String>,
                      current: &mut String,
                      pending_sep: &mut Option<UdlKeywordSeparator>| {
        if !current.is_empty() {
            parts.push(std::mem::take(current));
            *pending_sep = Some(sep);
        } else if !parts.is_empty() && pending_sep.is_none() {
            *pending_sep = Some(sep);
        }
    };

    while i < chars.len() {
        let c = chars[i];
        if c == '\\'
            && let Some(&next) = chars.get(i + 1)
        {
            match next {
                'v' => {
                    record_sep(
                        UdlKeywordSeparator::Whitespace,
                        &mut parts,
                        &mut current,
                        &mut pending_sep,
                    );
                    i += 2;
                    continue;
                }
                'b' => {
                    record_sep(
                        UdlKeywordSeparator::Horizontal,
                        &mut parts,
                        &mut current,
                        &mut pending_sep,
                    );
                    i += 2;
                    continue;
                }
                '\\' | '"' | '\'' => {
                    push_char(
                        next,
                        &mut parts,
                        &mut separators,
                        &mut current,
                        &mut pending_sep,
                    );
                    i += 2;
                    continue;
                }
                _ => {
                    push_char(
                        '\\',
                        &mut parts,
                        &mut separators,
                        &mut current,
                        &mut pending_sep,
                    );
                    i += 1;
                    continue;
                }
            }
        }
        match c {
            '"' | '\'' => {
                if quote == Some(c) {
                    quote = None;
                } else if quote.is_none() {
                    quote = Some(c);
                } else {
                    push_char(
                        c,
                        &mut parts,
                        &mut separators,
                        &mut current,
                        &mut pending_sep,
                    );
                }
                i += 1;
            }
            c if quote.is_some() && c.is_whitespace() => {
                let sep = if quote == Some('"') {
                    UdlKeywordSeparator::Whitespace
                } else {
                    UdlKeywordSeparator::Horizontal
                };
                record_sep(sep, &mut parts, &mut current, &mut pending_sep);
                i += 1;
            }
            '\u{000B}' => {
                record_sep(
                    UdlKeywordSeparator::Whitespace,
                    &mut parts,
                    &mut current,
                    &mut pending_sep,
                );
                i += 1;
            }
            '\u{0008}' => {
                record_sep(
                    UdlKeywordSeparator::Horizontal,
                    &mut parts,
                    &mut current,
                    &mut pending_sep,
                );
                i += 1;
            }
            _ => {
                push_char(
                    c,
                    &mut parts,
                    &mut separators,
                    &mut current,
                    &mut pending_sep,
                );
                i += 1;
            }
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    if parts.is_empty() {
        return None;
    }
    // A separator is only kept when a following part consumed it; keep the
    // invariant `separators.len() == parts.len() - 1`.
    separators.truncate(parts.len().saturating_sub(1));
    Some(UdlKeywordPattern { parts, separators })
}

/// Normalize actual VT/BS characters inside one raw keyword token to the
/// explicit `\v`/`\b` escapes used by the XML quotes. Existing backslash
/// escapes are kept intact so `\v`/`\b` are not double-escaped.
fn normalize_udl_keyword_separators(token: &str) -> String {
    let mut out = String::with_capacity(token.len());
    let mut chars = token.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                out.push(c);
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            '\u{000B}' => out.push_str("\\v"),
            '\u{0008}' => out.push_str("\\b"),
            _ => out.push(c),
        }
    }
    out
}

/// Format a keyword class as whitespace-separated words for the form. Actual
/// VT/BS characters are shown as their `\v`/`\b` escapes so the form value
/// round-trips through [`parse_udl_keyword_words`].
fn format_udl_keyword_words(words: Option<String>) -> String {
    words
        .map(|text| {
            split_udl_keyword_raw_tokens(&text)
                .into_iter()
                .map(|token| normalize_udl_keyword_separators(&token))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default()
}

/// Parse one keyword class field as whitespace-separated words, rejecting
/// duplicates and control characters. Quoted multi-part keyword phrases stay
/// one form token, and actual VT/BS characters are normalized to `\v`/`\b`.
pub fn parse_udl_keyword_words(
    field: &'static str,
    raw: &str,
) -> Result<Vec<String>, UdlFieldError> {
    let mut tokens: Vec<String> = Vec::new();
    for token in split_udl_keyword_raw_tokens(raw)
        .into_iter()
        .map(|token| normalize_udl_keyword_separators(&token))
    {
        if tokens.iter().any(|existing| existing == &token) {
            return Err(UdlFieldError::new(
                field,
                format!("duplicate token \"{token}\""),
            ));
        }
        if token.chars().any(char::is_control) {
            return Err(UdlFieldError::new(
                field,
                format!("keyword \"{token}\" contains control characters"),
            ));
        }
        tokens.push(token);
    }
    Ok(tokens)
}

/// Replace a keyword class only when its word list actually changed so an
/// unchanged form keeps the original XML text and attributes intact.
fn apply_udl_keyword_words(def: &mut UdlDef, class: &str, words: &[String]) {
    let unchanged = match def.keyword_class(class) {
        Some(existing) => split_udl_keyword_raw_tokens(&existing)
            .iter()
            .map(String::as_str)
            .eq(words.iter().map(String::as_str)),
        None => words.is_empty(),
    };
    if unchanged {
        return;
    }
    def.set_keyword_class(class, &words.join(" "));
}

/// Split whitespace-separated operator or number tokens, rejecting duplicates.
pub fn parse_udl_token_list(field: &'static str, raw: &str) -> Result<Vec<String>, UdlFieldError> {
    let mut tokens: Vec<String> = Vec::new();
    for token in raw.split_whitespace() {
        if tokens.iter().any(|existing| existing == token) {
            return Err(UdlFieldError::new(
                field,
                format!("duplicate token \"{token}\""),
            ));
        }
        tokens.push(token.to_string());
    }
    Ok(tokens)
}

/// Render a token list as the whitespace-separated form value.
pub fn format_udl_token_list(tokens: &[String]) -> String {
    tokens.join(" ")
}

/// Parse `<Global decimalSeparator>` (`0` dot, `1` comma, `2` both).
pub fn parse_udl_decimal_separator(raw: &str) -> Result<u8, UdlFieldError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(0);
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "0" | "." | "dot" => Ok(0),
        "1" | "," | "comma" => Ok(1),
        "2" | ".," | ",." | "both" => Ok(2),
        other => Err(UdlFieldError::new(
            "Decimal separator",
            format!("invalid value \"{other}\" (expected 0=dot, 1=comma or 2=both)"),
        )),
    }
}

/// Parse the Prefix field: `Keywords1`..`Keywords8` separated by whitespace or commas.
pub fn parse_udl_keyword_prefix(raw: &str) -> Result<[bool; 8], UdlFieldError> {
    let mut flags = [false; 8];
    for part in raw.split(|c: char| c.is_whitespace() || c == ',') {
        if part.is_empty() {
            continue;
        }
        let lower = part.to_ascii_lowercase();
        let Some(digits) = lower.strip_prefix("keywords") else {
            return Err(UdlFieldError::new(
                "Prefix",
                format!("invalid keyword class \"{part}\" (expected Keywords1..Keywords8)"),
            ));
        };
        let Ok(index) = digits.parse::<usize>() else {
            return Err(UdlFieldError::new(
                "Prefix",
                format!("invalid keyword class \"{part}\" (expected Keywords1..Keywords8)"),
            ));
        };
        if !(1..=8).contains(&index) {
            return Err(UdlFieldError::new(
                "Prefix",
                format!("keyword class \"{part}\" is out of range (Keywords1..Keywords8)"),
            ));
        }
        if flags[index - 1] {
            return Err(UdlFieldError::new(
                "Prefix",
                format!("duplicate keyword class \"Keywords{index}\""),
            ));
        }
        flags[index - 1] = true;
    }
    Ok(flags)
}

/// Render enabled prefix keyword classes (`Keywords1 Keywords3`).
pub fn format_udl_keyword_prefix(flags: &[bool; 8]) -> String {
    flags
        .iter()
        .enumerate()
        .filter(|(_, enabled)| **enabled)
        .map(|(index, _)| format!("Keywords{}", index + 1))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Split a delimiter form string on `separator` outside double quotes.
fn split_udl_quoted_parts(input: &str, separator: char) -> Result<Vec<String>, UdlFieldError> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_quote = false;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            current.push('"');
            if in_quote {
                if chars.peek() == Some(&'"') {
                    current.push(chars.next().expect("peeked quote"));
                } else {
                    in_quote = false;
                }
            } else {
                in_quote = true;
            }
        } else if c == separator && !in_quote {
            parts.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    if in_quote {
        return Err(UdlFieldError::new(
            "Delimiters",
            "unterminated quoted token",
        ));
    }
    parts.push(current);
    Ok(parts)
}

/// Tokenize one delimiter slot, honoring `"..."` quotes and `""` escapes.
/// An explicit `""` token produces an empty placeholder token.
fn parse_udl_delimiter_slot_tokens(input: &str) -> Result<Vec<String>, UdlFieldError> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut in_quote = false;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quote {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    current.push('"');
                    chars.next();
                } else {
                    in_quote = false;
                }
            } else {
                current.push(c);
            }
        } else if c == '"' {
            in_quote = true;
            in_token = true;
        } else if c.is_whitespace() {
            if in_token {
                tokens.push(std::mem::take(&mut current));
                in_token = false;
            }
        } else {
            current.push(c);
            in_token = true;
        }
    }
    if in_quote {
        return Err(UdlFieldError::new(
            "Delimiters",
            "unterminated quoted token",
        ));
    }
    if in_token {
        tokens.push(current);
    }
    Ok(tokens)
}

/// Split a delimiter slot on an unquoted separator such as `,` or `+`.
/// Separators are recognized only when surrounded by whitespace on at least
/// one side and with content on both sides, so legacy tokens like `+`, `a+b`
/// or `,` continue to parse as ordinary tokens.
fn split_udl_delimiter_separator(
    input: &str,
    separator: char,
) -> Result<Vec<String>, UdlFieldError> {
    let chars: Vec<char> = input.chars().collect();
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_quote = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            current.push(c);
            if in_quote {
                if chars.get(i + 1) == Some(&'"') {
                    current.push('"');
                    i += 2;
                    continue;
                }
                in_quote = false;
            } else {
                in_quote = true;
            }
            i += 1;
            continue;
        }
        if c == separator && !in_quote {
            let prev_space = i == 0 || chars[i - 1].is_whitespace();
            let next_space = i + 1 == chars.len() || chars[i + 1].is_whitespace();
            let has_content_before = !current.trim().is_empty();
            let has_content_after = chars[i + 1..].iter().any(|ch| !ch.is_whitespace());
            if (prev_space || next_space) && has_content_before && has_content_after {
                parts.push(std::mem::take(&mut current));
                i += 1;
                continue;
            }
        }
        current.push(c);
        i += 1;
    }
    if in_quote {
        return Err(UdlFieldError::new(
            "Delimiters",
            "unterminated quoted token",
        ));
    }
    parts.push(current);
    Ok(parts)
}

fn validate_udl_delimiter_token(token: &str) -> Result<(), UdlFieldError> {
    if token.chars().any(char::is_whitespace) {
        return Err(UdlFieldError::new(
            "Delimiters",
            format!("delimiter token \"{token}\" cannot contain whitespace"),
        ));
    }
    Ok(())
}

/// Parse all whitespace- or `+`-separated alternative tokens of one entry.
/// An explicit `""` token denotes an empty (placeholder) entry.
fn parse_extended_delimiter_entry_tokens(
    segment: &str,
) -> Result<(Vec<String>, bool), UdlFieldError> {
    let mut tokens = Vec::new();
    for part in split_udl_delimiter_separator(segment, '+')? {
        for token in parse_udl_delimiter_slot_tokens(&part)? {
            if !token.is_empty() {
                validate_udl_delimiter_token(&token)?;
            }
            tokens.push(token);
        }
    }
    let mut candidates = Vec::new();
    let mut at_eol = false;
    for token in tokens {
        if token == "EOL" {
            at_eol = true;
        } else {
            candidates.push(token);
        }
    }
    if candidates.iter().any(String::is_empty) {
        if candidates.len() > 1 {
            return Err(UdlFieldError::new("Delimiters", "empty delimiter token"));
        }
        return Ok((Vec::new(), at_eol));
    }
    if candidates.is_empty() && !at_eol {
        return Err(UdlFieldError::new("Delimiters", "empty delimiter entry"));
    }
    Ok((candidates, at_eol))
}

/// Parse one slot into per-entry candidate lists and EOL flags.
fn parse_udl_delimiter_slot_entries(
    input: &str,
) -> Result<Vec<(Vec<String>, bool)>, UdlFieldError> {
    if input.trim().is_empty() {
        return Ok(Vec::new());
    }
    let comma_segments = split_udl_delimiter_separator(input, ',')?;
    if comma_segments.len() > 1 {
        let mut entries = Vec::new();
        for segment in comma_segments {
            if segment.trim().is_empty() {
                return Err(UdlFieldError::new("Delimiters", "empty delimiter entry"));
            }
            entries.push(parse_extended_delimiter_entry_tokens(&segment)?);
        }
        return Ok(entries);
    }
    let plus_segments = split_udl_delimiter_separator(input, '+')?;
    if plus_segments.len() > 1 {
        return Ok(vec![parse_extended_delimiter_entry_tokens(input)?]);
    }
    let tokens = parse_udl_delimiter_slot_tokens(input)?;
    let mut entries: Vec<(Vec<String>, bool)> = Vec::new();
    for token in tokens {
        if token.is_empty() {
            entries.push((Vec::new(), false));
            continue;
        }
        validate_udl_delimiter_token(&token)?;
        if token == "EOL" {
            if let Some(last) = entries.last_mut() {
                last.1 = true;
            } else {
                entries.push((Vec::new(), true));
            }
        } else {
            entries.push((vec![token], false));
        }
    }
    Ok(entries)
}

/// Format one token inside an XML `((...))` group. Tokens containing `)` or
/// `"`, or containing whitespace, are double-quoted (`""` escapes a literal
/// quote) so the group terminator `))` cannot be confused with token contents.
fn format_xml_delimiter_group_token(token: &str) -> String {
    if token.contains('"') || token.contains(')') || token.chars().any(char::is_whitespace) {
        format!("\"{}\"", token.replace('"', "\"\""))
    } else {
        token.to_string()
    }
}

fn encode_delimiter_entry_tokens(tokens: &[String], at_eol: bool) -> String {
    if !at_eol && tokens.len() == 1 && !tokens[0].starts_with("((") {
        return tokens[0].clone();
    }
    if tokens.is_empty() && !at_eol {
        return String::new();
    }
    let mut parts = Vec::with_capacity(tokens.len() + usize::from(at_eol));
    if at_eol {
        parts.push("EOL".to_string());
    }
    parts.extend(
        tokens
            .iter()
            .map(|token| format_xml_delimiter_group_token(token)),
    );
    format!("(({}))", parts.join(" "))
}

/// Parse delimiter groups (`1: open | escape | close ; ...`) into XML entries.
pub fn parse_udl_delimiter_groups(raw: &str) -> Result<Vec<UdlDelimiterEntry>, UdlFieldError> {
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut segments = split_udl_quoted_parts(raw, ';')?;
    if segments
        .last()
        .is_some_and(|segment| segment.trim().is_empty())
    {
        segments.pop();
    }
    let mut groups: Vec<(u8, Vec<UdlDelimiterEntry>)> = Vec::new();
    for segment in segments {
        let trimmed = segment.trim();
        if trimmed.is_empty() {
            return Err(UdlFieldError::new("Delimiters", "empty delimiter group"));
        }
        let Some((id_part, body)) = trimmed.split_once(':') else {
            return Err(UdlFieldError::new(
                "Delimiters",
                format!("group \"{trimmed}\" must start with a number 1-8 followed by ':'"),
            ));
        };
        let id_text = id_part.trim();
        let group: u8 = id_text.parse().map_err(|_| {
            UdlFieldError::new(
                "Delimiters",
                format!("invalid group number \"{id_text}\" (expected 1-8)"),
            )
        })?;
        if !(1..=8).contains(&group) {
            return Err(UdlFieldError::new(
                "Delimiters",
                format!("delimiter group {group} is out of range (1-8)"),
            ));
        }
        if groups.iter().any(|(existing, _)| *existing == group) {
            return Err(UdlFieldError::new(
                "Delimiters",
                format!("duplicate delimiter group {group}"),
            ));
        }
        let parts = split_udl_quoted_parts(body, '|')?;
        if parts.len() > 3 {
            return Err(UdlFieldError::new(
                "Delimiters",
                format!("group {group} has more than 3 slots (open | escape | close)"),
            ));
        }
        let mut slots: [Vec<(Vec<String>, bool)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        for (slot, part) in parts.iter().enumerate() {
            slots[slot] = parse_udl_delimiter_slot_entries(part)?;
        }
        let base = (group - 1) * 3;
        let mut entries = Vec::new();
        for (slot, slot_entries) in slots.into_iter().enumerate() {
            for (tokens, at_eol) in slot_entries {
                entries.push(UdlDelimiterEntry {
                    code: base + slot as u8,
                    raw: encode_delimiter_entry_tokens(&tokens, at_eol),
                });
            }
        }
        if entries.is_empty() {
            return Err(UdlFieldError::new(
                "Delimiters",
                format!("delimiter group {group} is empty"),
            ));
        }
        groups.push((group, entries));
    }
    groups.sort_by_key(|(group, _)| *group);
    Ok(groups
        .into_iter()
        .flat_map(|(_, entries)| entries)
        .collect())
}

fn format_udl_delimiter_token(token: &str) -> String {
    if token.is_empty()
        || token.starts_with("((")
        || token
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '|' | ';' | '"' | '+' | ','))
    {
        format!("\"{}\"", token.replace('"', "\"\""))
    } else {
        token.to_string()
    }
}

fn format_udl_delimiter_slot(entries: &[(Vec<String>, bool)]) -> String {
    if entries.is_empty() {
        return String::new();
    }
    let needs_extended = entries.iter().any(|(tokens, _)| tokens.len() > 1)
        || (entries.len() > 1 && entries.iter().any(|(tokens, _)| tokens.is_empty()));
    if needs_extended {
        entries
            .iter()
            .map(|(tokens, at_eol)| {
                if tokens.is_empty() && !*at_eol {
                    return "\"\"".to_string();
                }
                let mut parts: Vec<String> = tokens
                    .iter()
                    .map(|token| format_udl_delimiter_token(token))
                    .collect();
                if *at_eol {
                    parts.push("EOL".to_string());
                }
                parts.join(" + ")
            })
            .collect::<Vec<_>>()
            .join(", ")
    } else if entries.len() == 1 && entries[0].0.is_empty() && !entries[0].1 {
        "\"\"".to_string()
    } else {
        let mut parts = Vec::new();
        for (tokens, at_eol) in entries {
            parts.extend(tokens.iter().map(|token| format_udl_delimiter_token(token)));
            if *at_eol {
                parts.push("EOL".to_string());
            }
        }
        parts.join(" ")
    }
}

/// Render modeled delimiter entries as `N: open | escape | close` groups.
/// Empty placeholder entries are rendered as explicit `""` entries; groups
/// consisting only of empty placeholders are omitted.
pub fn format_udl_delimiter_groups(entries: &[UdlDelimiterEntry]) -> String {
    let mut groups: Vec<String> = Vec::new();
    for group in 0..8 {
        let opens = delimiter_slot_entries(entries, group, 0);
        let escapes = delimiter_slot_entries(entries, group, 1);
        let closes = delimiter_slot_entries(entries, group, 2);
        let has_content = opens
            .iter()
            .chain(&escapes)
            .chain(&closes)
            .any(|(tokens, at_eol)| !tokens.is_empty() || *at_eol);
        if !has_content {
            continue;
        }
        groups.push(format!(
            "{}: {} | {} | {}",
            group + 1,
            format_udl_delimiter_slot(&opens),
            format_udl_delimiter_slot(&escapes),
            format_udl_delimiter_slot(&closes)
        ));
    }
    groups.join(" ; ")
}

impl UdlDef {
    /// Parse every `<UserLang>` in a UDL XML document (lenient).
    pub fn parse(xml: &str) -> Vec<UdlDef> {
        parse_udl_xml(xml, false).unwrap_or_default()
    }

    /// Strictly parse a UDL XML document, rejecting malformed XML, a missing
    /// or non-`NotepadPlus` root, and documents without any `<UserLang>`.
    pub fn parse_strict(xml: &str) -> Result<Vec<UdlDef>, UdlError> {
        let defs = parse_udl_xml(xml, true)?;
        if defs.is_empty() {
            return Err(UdlError::NoLanguages);
        }
        Ok(defs)
    }

    /// Validate the fields required for saving, importing and exporting.
    pub fn validate(&self) -> Result<(), UdlError> {
        if self.name.trim().is_empty() {
            return Err(UdlError::MissingName);
        }
        if self
            .extensions
            .iter()
            .all(|ext| ext.trim().trim_start_matches('.').is_empty())
        {
            return Err(UdlError::MissingExtension(self.name.clone()));
        }
        Ok(())
    }

    /// Replace (or remove, when `words` is empty) a keyword class while
    /// preserving the other classes.
    pub fn set_keyword_class(&mut self, class: &str, words: &str) {
        let trimmed = words.trim();
        if trimmed.is_empty() {
            self.keywords
                .retain(|(name, _)| !name.eq_ignore_ascii_case(class));
            // Drop the preserved element slot and its unknown attributes too,
            // so a removed class does not leave orphaned XML behind.
            self.preserved_xml
                .keyword_lists_children
                .retain(|child| match child {
                    UdlKeywordListsChild::Class(name) => !name.eq_ignore_ascii_case(class),
                    _ => true,
                });
            self.preserved_xml
                .keyword_attrs
                .retain(|entry| !entry.name.eq_ignore_ascii_case(class));
            return;
        }
        let stored = encode_model_public(trimmed);
        if let Some((_, existing)) = self
            .keywords
            .iter_mut()
            .find(|(name, _)| name.eq_ignore_ascii_case(class))
        {
            *existing = stored;
        } else {
            self.keywords.insert(0, (class.to_string(), stored));
        }
    }

    /// Whether `ext` (with or without a leading dot) is handled by this UDL.
    pub fn matches_extension(&self, ext: &str) -> bool {
        let ext = ext.trim_start_matches('.').to_ascii_lowercase();
        !ext.is_empty() && self.extensions.contains(&ext)
    }

    /// Words for a keyword class, if present, with model escapes decoded.
    pub fn keyword_class(&self, class: &str) -> Option<String> {
        self.keywords
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(class))
            .map(|(_, words)| unescape_model_literal(words))
    }

    /// All keyword classes with model escapes decoded.
    pub fn keyword_classes(&self) -> impl Iterator<Item = (String, String)> + '_ {
        self.keywords
            .iter()
            .map(|(class, words)| (unescape_model_literal(class), unescape_model_literal(words)))
    }

    /// Line comment marker as edited by callers (model escapes decoded).
    pub fn comment_line(&self) -> Option<String> {
        self.comment_line.as_deref().map(unescape_model_literal)
    }

    /// Line-comment continuation marker (`01`) with model escapes decoded.
    pub fn comment_line_continue(&self) -> Option<String> {
        self.comment_line_continue
            .as_deref()
            .map(unescape_model_literal)
    }

    /// All line-comment continuation markers (`01`) with model escapes
    /// decoded, in document order. Returns an empty list when the primary
    /// marker is `None` (same omission semantics as serialization).
    pub fn comment_line_continues(&self) -> Vec<String> {
        let Some(first) = &self.comment_line_continue else {
            return Vec::new();
        };
        std::iter::once(first)
            .chain(self.comment_line_continue_extras.iter())
            .map(|marker| unescape_model_literal(marker))
            .collect()
    }

    /// Early line-comment closer (`02`) with model escapes decoded.
    pub fn comment_line_close(&self) -> Option<String> {
        self.comment_line_close
            .as_deref()
            .map(unescape_model_literal)
    }

    /// All early line-comment closers (`02`) with model escapes decoded, in
    /// document order. Returns an empty list when the primary marker is `None`
    /// (same omission semantics as serialization).
    pub fn comment_line_closes(&self) -> Vec<String> {
        let Some(first) = &self.comment_line_close else {
            return Vec::new();
        };
        std::iter::once(first)
            .chain(self.comment_line_close_extras.iter())
            .map(|marker| unescape_model_literal(marker))
            .collect()
    }

    /// Block comment opener as edited by callers (model escapes decoded).
    pub fn comment_start(&self) -> Option<String> {
        self.comment_start.as_deref().map(unescape_model_literal)
    }

    /// Block comment closer as edited by callers (model escapes decoded).
    pub fn comment_end(&self) -> Option<String> {
        self.comment_end.as_deref().map(unescape_model_literal)
    }

    /// Set the line comment marker, re-escaping model marker characters.
    pub fn set_comment_line(&mut self, marker: Option<String>) {
        self.comment_line = marker.map(|value| encode_model_public(&value));
    }

    /// Set the first line-comment continuation marker. `None` clears every
    /// `01` marker; `Some` updates the first marker while keeping any extras.
    pub fn set_comment_line_continue(&mut self, marker: Option<String>) {
        match marker {
            Some(value) => self.comment_line_continue = Some(encode_model_public(&value)),
            None => {
                self.comment_line_continue = None;
                self.comment_line_continue_extras.clear();
            }
        }
    }

    /// Replace every line-comment continuation marker (`01`) in order.
    pub fn set_comment_line_continues(&mut self, markers: Vec<String>) {
        let mut iter = markers.into_iter();
        self.comment_line_continue = iter.next().map(|value| encode_model_public(&value));
        self.comment_line_continue_extras = iter.map(|value| encode_model_public(&value)).collect();
    }

    /// Set the first early line-comment closer marker. `None` clears every
    /// `02` marker; `Some` updates the first marker while keeping any extras.
    pub fn set_comment_line_close(&mut self, marker: Option<String>) {
        match marker {
            Some(value) => self.comment_line_close = Some(encode_model_public(&value)),
            None => {
                self.comment_line_close = None;
                self.comment_line_close_extras.clear();
            }
        }
    }

    /// Replace every early line-comment closer marker (`02`) in order.
    pub fn set_comment_line_closes(&mut self, markers: Vec<String>) {
        let mut iter = markers.into_iter();
        self.comment_line_close = iter.next().map(|value| encode_model_public(&value));
        self.comment_line_close_extras = iter.map(|value| encode_model_public(&value)).collect();
    }

    /// Set the block comment opener, re-escaping model marker characters.
    pub fn set_comment_start(&mut self, marker: Option<String>) {
        self.comment_start = marker.map(|value| encode_model_public(&value));
    }

    /// Set the block comment closer, re-escaping model marker characters.
    pub fn set_comment_end(&mut self, marker: Option<String>) {
        self.comment_end = marker.map(|value| encode_model_public(&value));
    }

    /// `<Keywords name="Operators1">`/`Operators` tokens with escapes decoded.
    pub fn operators1(&self) -> Vec<String> {
        decode_model_token_list(&self.operators1)
    }

    /// `<Keywords name="Operators2">` tokens with escapes decoded.
    pub fn operators2(&self) -> Vec<String> {
        decode_model_token_list(&self.operators2)
    }

    /// `<Keywords name="Numbers, prefix1">` tokens with escapes decoded.
    pub fn number_prefix1(&self) -> Vec<String> {
        decode_model_token_list(&self.number_prefix1)
    }

    /// `<Keywords name="Numbers, prefix2">` tokens with escapes decoded.
    pub fn number_prefix2(&self) -> Vec<String> {
        decode_model_token_list(&self.number_prefix2)
    }

    /// `<Keywords name="Numbers, extras1">` tokens with escapes decoded.
    pub fn number_extras1(&self) -> Vec<String> {
        decode_model_token_list(&self.number_extras1)
    }

    /// `<Keywords name="Numbers, extras2">` tokens with escapes decoded.
    pub fn number_extras2(&self) -> Vec<String> {
        decode_model_token_list(&self.number_extras2)
    }

    /// `<Keywords name="Numbers, suffix1">` tokens with escapes decoded.
    pub fn number_suffix1(&self) -> Vec<String> {
        decode_model_token_list(&self.number_suffix1)
    }

    /// `<Keywords name="Numbers, suffix2">` tokens with escapes decoded.
    pub fn number_suffix2(&self) -> Vec<String> {
        decode_model_token_list(&self.number_suffix2)
    }

    /// `<Keywords name="Numbers, range">` tokens with escapes decoded.
    pub fn number_range(&self) -> Vec<String> {
        decode_model_token_list(&self.number_range)
    }

    /// Delimiter entries with model escapes decoded.
    pub fn delimiter_entries(&self) -> Vec<UdlDelimiterEntry> {
        self.delimiters
            .iter()
            .map(|entry| UdlDelimiterEntry {
                code: entry.code,
                raw: unescape_model_literal(&entry.raw),
            })
            .collect()
    }

    /// Whether `class` (`Keywords1` … `Keywords8`) uses prefix matching.
    pub fn keyword_prefix_enabled(&self, class: &str) -> bool {
        keyword_class_index(class).is_some_and(|index| self.keyword_prefix[index])
    }

    /// Enable or disable prefix matching for a keyword class.
    pub fn set_keyword_prefix(&mut self, class: &str, enabled: bool) -> bool {
        match keyword_class_index(class) {
            Some(index) => {
                self.keyword_prefix[index] = enabled;
                true
            }
            None => false,
        }
    }

    /// Upstream `<WordsStyle nesting="...">` bit mask for a style name.
    ///
    /// The value is read from the preserved style attributes, so editing and
    /// rewriting the XML keeps it intact. Unset or unrecognised values yield
    /// `0` (no nesting, matching the old lexer behaviour).
    pub fn style_nesting_mask(&self, style_name: &str) -> u32 {
        let normalized = style_name.to_ascii_uppercase();
        let matches_name = |candidate: &str| {
            let candidate = candidate.to_ascii_uppercase();
            if candidate == normalized {
                return true;
            }
            match normalized.as_str() {
                "COMMENTS" => matches!(
                    candidate.as_str(),
                    "COMMENT" | "COMMENT BLOCK" | "BLOCK COMMENTS"
                ),
                "LINE COMMENTS" => matches!(candidate.as_str(), "LINE COMMENT" | "COMMENT LINE"),
                name if name.starts_with("DELIMITERS") => {
                    let suffix = &name["DELIMITERS".len()..];
                    candidate == format!("DELIMITER{suffix}")
                        || candidate == format!("DELIMINER{suffix}")
                }
                _ => false,
            }
        };
        let Some(entry) = self
            .preserved_xml
            .style_attrs
            .iter()
            .find(|entry| matches_name(&entry.name))
        else {
            return 0;
        };
        let Some(attr) = entry
            .attrs
            .iter()
            .find(|attr| attr.name.eq_ignore_ascii_case("nesting"))
        else {
            return 0;
        };
        let value = attr.value.trim();
        if let Some(hex) = value
            .strip_prefix("0x")
            .or_else(|| value.strip_prefix("0X"))
        {
            u32::from_str_radix(hex, 16).unwrap_or(0)
        } else {
            value.parse::<u32>().unwrap_or(0)
        }
    }

    /// Parsed rules for the eight delimiter groups (`00`…`23` codes), with
    /// model escapes decoded.
    pub fn delimiter_specs(&self) -> [UdlDelimiterSpec; 8] {
        let mut specs = delimiter_specs_from_entries(&self.delimiters);
        for spec in &mut specs {
            spec.open = decode_model_token_list(&spec.open);
            spec.escape = decode_model_token_list(&spec.escape);
            spec.close = decode_model_token_list(&spec.close);
            for entry in &mut spec.entries {
                entry.open = decode_model_token_list(&entry.open);
                entry.escape = decode_model_token_list(&entry.escape);
                entry.close = decode_model_token_list(&entry.close);
            }
        }
        specs
    }

    /// Serialize this definition to Notepad++ `userDefineLang.xml` format so it
    /// can be written back and re-parsed (round-trip).
    pub fn to_xml(&self) -> String {
        let mut out = String::from("<NotepadPlus>\n");
        out.push_str(&self.render_userlang("  "));
        out.push('\n');
        out.push_str("</NotepadPlus>\n");
        out
    }

    /// Serialize just the `<UserLang>` element (no `<NotepadPlus>` wrapper).
    fn render_userlang(&self, indent: &str) -> String {
        let child_indent = format!("{indent}  ");
        let ext = self.extensions.join(" ");
        let mut out = String::new();
        out.push_str(indent);
        out.push_str(&format!(
            "<UserLang name=\"{}\" ext=\"{}\"",
            xml_escape(&self.name),
            xml_escape(&ext)
        ));
        let mut has_udl_version = false;
        for attr in &self.preserved_xml.userlang_attrs {
            if attr.name == "name" || attr.name == "ext" {
                continue;
            }
            if attr.name == "udlVersion" {
                has_udl_version = true;
            }
            push_attr(&mut out, attr);
        }
        if !has_udl_version {
            out.push_str(" udlVersion=\"2.1\"");
        }
        out.push_str(">\n");

        let mut emit_settings = false;
        let mut emit_keyword_lists = false;
        let mut emit_styles = false;
        for child in &self.preserved_xml.userlang_children {
            match child {
                UdlUserLangChild::Settings => {
                    self.render_settings(&mut out, &child_indent);
                    emit_settings = true;
                }
                UdlUserLangChild::KeywordLists => {
                    self.render_keyword_lists(&mut out, &child_indent);
                    emit_keyword_lists = true;
                }
                UdlUserLangChild::Styles => {
                    self.render_styles(&mut out, &child_indent);
                    emit_styles = true;
                }
                UdlUserLangChild::Raw(raw) => push_raw_child(&mut out, &child_indent, raw),
            }
        }
        if !emit_settings {
            self.render_settings(&mut out, &child_indent);
        }
        if !emit_keyword_lists {
            self.render_keyword_lists(&mut out, &child_indent);
        }
        if !emit_styles {
            self.render_styles(&mut out, &child_indent);
        }
        out.push_str(indent);
        out.push_str("</UserLang>");
        out
    }

    fn render_settings(&self, out: &mut String, indent: &str) {
        let child_indent = format!("{indent}  ");
        out.push_str(indent);
        out.push_str("<Settings");
        for attr in &self.preserved_xml.settings_attrs {
            push_attr(out, attr);
        }
        out.push_str(">\n");
        let mut emitted_global = false;
        let mut emitted_prefix = false;
        if self.preserved_xml.settings_children.is_empty() {
            self.render_global(out, &child_indent);
            emitted_global = true;
        } else {
            for child in &self.preserved_xml.settings_children {
                match child {
                    UdlSettingsChild::Global => {
                        self.render_global(out, &child_indent);
                        emitted_global = true;
                    }
                    UdlSettingsChild::Raw(raw) => {
                        if raw.trim_start().starts_with("<Prefix") {
                            emitted_prefix = true;
                            if self.preserved_xml.prefix_original != Some(self.keyword_prefix) {
                                self.render_prefix(out, &child_indent);
                            } else {
                                push_raw_child(out, &child_indent, raw);
                            }
                        } else {
                            push_raw_child(out, &child_indent, raw);
                        }
                    }
                }
            }
        }
        if !emitted_global {
            self.render_global(out, &child_indent);
        }
        if !emitted_prefix && self.keyword_prefix.iter().any(|enabled| *enabled) {
            self.render_prefix(out, &child_indent);
        }
        out.push_str(indent);
        out.push_str("</Settings>\n");
    }

    fn render_prefix(&self, out: &mut String, indent: &str) {
        out.push_str(indent);
        out.push_str("<Prefix");
        for attr in &self.preserved_xml.prefix_attrs {
            if is_prefix_keyword_attr(&attr.name) {
                continue;
            }
            push_attr(out, attr);
        }
        for (index, enabled) in self.keyword_prefix.iter().enumerate() {
            let name = format!("Keywords{}", index + 1);
            out.push_str(&format!(
                " {name}=\"{}\"",
                if *enabled { "yes" } else { "no" }
            ));
        }
        out.push_str(" />\n");
    }

    fn render_global(&self, out: &mut String, indent: &str) {
        out.push_str(indent);
        out.push_str(&format!(
            "<Global caseIgnored=\"{}\"",
            if self.case_ignored { "yes" } else { "no" }
        ));
        for attr in &self.preserved_xml.global_attrs {
            if attr.name == "caseIgnored"
                || (attr.name == "decimalSeparator"
                    && (self.preserved_xml.global_has_decimal_separator
                        || self.decimal_separator != 0))
                || (attr.name == "forcePureLC"
                    && (self.preserved_xml.global_has_force_pure_lc || self.force_pure_lc != 0))
            {
                continue;
            }
            push_attr(out, attr);
        }
        if self.preserved_xml.global_has_decimal_separator || self.decimal_separator != 0 {
            out.push_str(&format!(" decimalSeparator=\"{}\"", self.decimal_separator));
        }
        if self.preserved_xml.global_has_force_pure_lc || self.force_pure_lc != 0 {
            out.push_str(&format!(" forcePureLC=\"{}\"", self.force_pure_lc));
        }
        if self.preserved_xml.global_children.is_empty() {
            out.push_str(" />\n");
        } else {
            let child_indent = format!("{indent}  ");
            out.push_str(">\n");
            for raw in &self.preserved_xml.global_children {
                push_raw_child(out, &child_indent, raw);
            }
            out.push_str(indent);
            out.push_str("</Global>\n");
        }
    }

    fn render_keyword_lists(&self, out: &mut String, indent: &str) {
        let child_indent = format!("{indent}  ");
        out.push_str(indent);
        out.push_str("<KeywordLists");
        for attr in &self.preserved_xml.keyword_lists_attrs {
            push_attr(out, attr);
        }
        out.push_str(">\n");

        let mut used_keywords = vec![false; self.keywords.len()];
        let mut used_attrs = vec![false; self.preserved_xml.keyword_attrs.len()];
        let layout = &self.preserved_xml.keyword_lists_children;
        if layout.is_empty() {
            self.render_comments_keyword(out, &child_indent);
            for name in MODELED_KEYWORD_LISTS {
                if self
                    .keyword_list_value(name)
                    .is_some_and(|value| !value.is_empty())
                {
                    self.render_named_keyword(out, &child_indent, name, &mut used_attrs);
                }
            }
            for (class, words) in &self.keywords {
                self.render_keyword_class(out, &child_indent, class, words, &mut used_attrs);
            }
        } else {
            for child in layout {
                match child {
                    UdlKeywordListsChild::Comments => {
                        self.render_comments_keyword(out, &child_indent);
                    }
                    UdlKeywordListsChild::Class(name) => {
                        if let Some((index, (class, words))) = self
                            .keywords
                            .iter()
                            .enumerate()
                            .find(|(i, (class, _))| !used_keywords[*i] && class == name)
                        {
                            used_keywords[index] = true;
                            self.render_keyword_class(
                                out,
                                &child_indent,
                                class,
                                words,
                                &mut used_attrs,
                            );
                        } else if let Some((index, (class, words))) =
                            self.keywords.iter().enumerate().find(|(i, (class, _))| {
                                !used_keywords[*i] && class.eq_ignore_ascii_case(name)
                            })
                        {
                            used_keywords[index] = true;
                            self.render_keyword_class(
                                out,
                                &child_indent,
                                class,
                                words,
                                &mut used_attrs,
                            );
                        }
                    }
                    UdlKeywordListsChild::Named(name) => {
                        self.render_named_keyword(out, &child_indent, name, &mut used_attrs);
                    }
                    UdlKeywordListsChild::Raw(raw) => push_raw_child(out, &child_indent, raw),
                }
            }
            // Comments may be absent from a minimal layout; keep the canonical slot.
            if !layout
                .iter()
                .any(|child| matches!(child, UdlKeywordListsChild::Comments))
            {
                self.render_comments_keyword(out, &child_indent);
            }
            // Modeled lists added after parsing are not in the original layout;
            // emit them when non-empty so they survive a reload.
            for name in MODELED_KEYWORD_LISTS {
                let already_in_layout = layout.iter().any(|child| {
                    matches!(
                        child,
                        UdlKeywordListsChild::Named(layout_name)
                            if modeled_keyword_list_name(layout_name) == Some(name)
                    )
                });
                if already_in_layout {
                    continue;
                }
                if self
                    .keyword_list_value(name)
                    .is_some_and(|value| !value.is_empty())
                {
                    self.render_named_keyword(out, &child_indent, name, &mut used_attrs);
                }
            }
            for (index, (class, words)) in self.keywords.iter().enumerate() {
                if !used_keywords[index] {
                    used_keywords[index] = true;
                    self.render_keyword_class(out, &child_indent, class, words, &mut used_attrs);
                }
            }
        }
        out.push_str(indent);
        out.push_str("</KeywordLists>\n");
    }

    fn render_comments_keyword(&self, out: &mut String, indent: &str) {
        out.push_str(indent);
        out.push_str("<Keywords name=\"Comments\"");
        for attr in &self.preserved_xml.comments_attrs {
            if attr.name == "name" {
                continue;
            }
            push_attr(out, attr);
        }
        out.push('>');
        let markers = self.comments_text();
        out.push_str(&render_modeled_inline_content(
            &self.preserved_xml.comments_children,
            &markers,
        ));
        out.push_str("</Keywords>\n");
    }

    fn comments_text(&self) -> String {
        // Emitting modeled 01/02 line markers requires upstream numbering, so
        // switch the block markers to 03/04 as well whenever either marker is
        // present (even in a newly created or legacy-coded definition).
        let has_continue = self.comment_line_continue.is_some();
        let has_close = self.comment_line_close.is_some();
        let upstream = self.preserved_xml.comments_upstream_codes || has_continue || has_close;
        let continue_values: Vec<&str> = if self.comment_line_continue.is_some() {
            self.comment_line_continue
                .iter()
                .chain(self.comment_line_continue_extras.iter())
                .map(String::as_str)
                .collect()
        } else {
            Vec::new()
        };
        let close_values: Vec<&str> = if self.comment_line_close.is_some() {
            self.comment_line_close
                .iter()
                .chain(self.comment_line_close_extras.iter())
                .map(String::as_str)
                .collect()
        } else {
            Vec::new()
        };
        let mut tokens: Vec<String> = Vec::new();
        let mut seen_line = false;
        let mut continue_used = 0usize;
        let mut close_used = 0usize;
        let mut first_nonempty_close: Option<usize> = None;
        let mut seen_block_start = false;
        let mut seen_block_end = false;
        for marker in &self.preserved_xml.comments_markers {
            match marker {
                UdlCommentMarker::Line(raw) => {
                    let Some(line) = &self.comment_line else {
                        continue;
                    };
                    if seen_line {
                        tokens.push(raw.clone());
                    } else {
                        seen_line = true;
                        tokens.push(format!("00{line}"));
                    }
                }
                UdlCommentMarker::LineContinue(_) => {
                    if let Some(value) = continue_values.get(continue_used) {
                        tokens.push(format!("01{value}"));
                        continue_used += 1;
                    }
                }
                UdlCommentMarker::LineClose(_) => {
                    if let Some(value) = close_values.get(close_used) {
                        if !value.trim().is_empty() && first_nonempty_close.is_none() {
                            first_nonempty_close = Some(tokens.len());
                        }
                        tokens.push(format!("02{value}"));
                        close_used += 1;
                    }
                }
                UdlCommentMarker::BlockStart(raw) => {
                    let Some(start) = &self.comment_start else {
                        continue;
                    };
                    if seen_block_start {
                        tokens.push(raw.clone());
                    } else {
                        seen_block_start = true;
                        let code = if upstream { "03" } else { "02" };
                        tokens.push(format!("{code}{start}"));
                    }
                }
                UdlCommentMarker::BlockEnd(raw) => {
                    let Some(end) = &self.comment_end else {
                        continue;
                    };
                    if seen_block_end {
                        tokens.push(raw.clone());
                    } else {
                        seen_block_end = true;
                        let code = if upstream { "04" } else { "03" };
                        tokens.push(format!("{code}{end}"));
                    }
                }
                UdlCommentMarker::Raw(raw) => tokens.push(raw.clone()),
            }
        }
        if !seen_line && let Some(line) = &self.comment_line {
            tokens.push(format!("00{line}"));
        }
        for value in continue_values.iter().skip(continue_used) {
            tokens.push(format!("01{value}"));
        }
        for value in close_values.iter().skip(close_used) {
            if !value.trim().is_empty() && first_nonempty_close.is_none() {
                first_nonempty_close = Some(tokens.len());
            }
            tokens.push(format!("02{value}"));
        }
        let start_code = if upstream { "03" } else { "02" };
        let end_code = if upstream { "04" } else { "03" };
        if !seen_block_start && let Some(start) = &self.comment_start {
            tokens.push(format!("{start_code}{start}"));
        }
        if !seen_block_end && let Some(end) = &self.comment_end {
            tokens.push(format!("{end_code}{end}"));
        }
        // A non-empty 02 line closer alone is ambiguous with a legacy block
        // opener (`02/*`); emit the bare 02 placeholder before the first close
        // marker when the emitted tokens lack any other upstream signal
        // (non-empty 01, bare/EOL 02, or a 03/04 pair) so a re-parse keeps
        // `close` as a line closer.
        if let Some(index) = first_nonempty_close
            && !comments_use_upstream_codes(&tokens.join(" "))
        {
            tokens.insert(index, "02".to_string());
        }
        tokens.join(" ")
    }

    fn render_keyword_class(
        &self,
        out: &mut String,
        indent: &str,
        class: &str,
        words: &str,
        used_attrs: &mut [bool],
    ) {
        out.push_str(indent);
        let index = self.render_keyword_open(out, class, used_attrs);
        let children = index
            .map(|index| self.preserved_xml.keyword_attrs[index].children.as_slice())
            .unwrap_or(&[]);
        out.push_str(&render_modeled_inline_content(children, words));
        out.push_str("</Keywords>\n");
    }

    fn render_keyword_open(
        &self,
        out: &mut String,
        name: &str,
        used_attrs: &mut [bool],
    ) -> Option<usize> {
        out.push_str("<Keywords name=\"");
        out.push_str(&xml_escape(name));
        out.push('"');
        let index = self
            .preserved_xml
            .keyword_attrs
            .iter()
            .enumerate()
            .find(|(i, entry)| !used_attrs[*i] && entry.name == name)
            .map(|(i, _)| i)
            .or_else(|| {
                self.preserved_xml
                    .keyword_attrs
                    .iter()
                    .enumerate()
                    .find(|(i, entry)| !used_attrs[*i] && entry.name.eq_ignore_ascii_case(name))
                    .map(|(i, _)| i)
            });
        if let Some(index) = index {
            used_attrs[index] = true;
            for attr in &self.preserved_xml.keyword_attrs[index].attrs {
                if attr.name == "name" {
                    continue;
                }
                push_attr(out, attr);
            }
        }
        out.push('>');
        index
    }

    fn keyword_list_value(&self, name: &str) -> Option<String> {
        let joined = |tokens: &[String]| tokens.join(" ");
        Some(match name {
            "Operators" | "Operators1" => joined(&self.operators1),
            "Operators2" => joined(&self.operators2),
            "Delimiters" => self
                .delimiters
                .iter()
                .map(|entry| format!("{:02}{}", entry.code, entry.raw))
                .collect::<Vec<_>>()
                .join(" "),
            "Numbers, prefix1" => joined(&self.number_prefix1),
            "Numbers, prefix2" | "Numbers, prefixes" => joined(&self.number_prefix2),
            "Numbers, extras1" => joined(&self.number_extras1),
            "Numbers, extras2" | "Numbers, extras with prefixes" => joined(&self.number_extras2),
            "Numbers, suffix1" => joined(&self.number_suffix1),
            "Numbers, suffix2" | "Numbers, suffixes" => joined(&self.number_suffix2),
            "Numbers, range" | "Numbers, additional" => joined(&self.number_range),
            _ => return None,
        })
    }

    fn render_named_keyword(
        &self,
        out: &mut String,
        indent: &str,
        name: &str,
        used_attrs: &mut [bool],
    ) {
        let Some(value) = self.keyword_list_value(name) else {
            return;
        };
        out.push_str(indent);
        let index = self.render_keyword_open(out, name, used_attrs);
        let children = index
            .map(|index| self.preserved_xml.keyword_attrs[index].children.as_slice())
            .unwrap_or(&[]);
        out.push_str(&render_modeled_inline_content(children, &value));
        out.push_str("</Keywords>\n");
    }

    fn render_styles(&self, out: &mut String, indent: &str) {
        let child_indent = format!("{indent}  ");
        out.push_str(indent);
        out.push_str("<Styles");
        for attr in &self.preserved_xml.styles_attrs {
            push_attr(out, attr);
        }
        let layout = &self.preserved_xml.styles_children;
        let has_raw_children = layout
            .iter()
            .any(|child| matches!(child, UdlStylesChild::Raw(_)));
        if self.styles.is_empty() && !has_raw_children {
            out.push_str(" />\n");
            return;
        }
        out.push_str(">\n");

        let mut used_styles = vec![false; self.styles.len()];
        let mut used_attrs = vec![false; self.preserved_xml.style_attrs.len()];
        if layout.is_empty() {
            for (index, style) in self.styles.iter().enumerate() {
                used_styles[index] = true;
                self.render_words_style(out, &child_indent, style, &mut used_attrs);
            }
        } else {
            for child in layout {
                match child {
                    UdlStylesChild::Style(name) => {
                        if let Some((index, style)) = self
                            .styles
                            .iter()
                            .enumerate()
                            .find(|(i, style)| !used_styles[*i] && style.name == *name)
                        {
                            used_styles[index] = true;
                            self.render_words_style(out, &child_indent, style, &mut used_attrs);
                        }
                    }
                    UdlStylesChild::Raw(raw) => push_raw_child(out, &child_indent, raw),
                }
            }
            for (index, style) in self.styles.iter().enumerate() {
                if !used_styles[index] {
                    used_styles[index] = true;
                    self.render_words_style(out, &child_indent, style, &mut used_attrs);
                }
            }
        }
        out.push_str(indent);
        out.push_str("</Styles>\n");
    }

    fn render_words_style(
        &self,
        out: &mut String,
        indent: &str,
        style: &StyleDef,
        used_attrs: &mut [bool],
    ) {
        out.push_str(indent);
        out.push_str(&format!("<WordsStyle name=\"{}\"", xml_escape(&style.name)));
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
        let index = self
            .preserved_xml
            .style_attrs
            .iter()
            .enumerate()
            .find(|(i, entry)| !used_attrs[*i] && entry.name == style.name)
            .map(|(i, _)| i);
        if let Some(index) = index {
            used_attrs[index] = true;
            for attr in &self.preserved_xml.style_attrs[index].attrs {
                if matches!(
                    attr.name.as_str(),
                    "name" | "fgColor" | "bgColor" | "fontName" | "fontStyle" | "fontSize"
                ) {
                    continue;
                }
                push_attr(out, attr);
            }
        }
        let children = index
            .map(|index| self.preserved_xml.style_attrs[index].children.as_slice())
            .unwrap_or(&[]);
        if children.is_empty() {
            out.push_str(" />\n");
        } else {
            out.push('>');
            out.push_str(&render_inline_children_exact(children));
            out.push_str("</WordsStyle>\n");
        }
    }
}

fn push_attr(out: &mut String, attr: &UdlXmlAttr) {
    out.push(' ');
    out.push_str(&attr.name);
    out.push_str("=\"");
    out.push_str(&xml_escape(&attr.value));
    out.push('"');
}

fn push_raw_child(out: &mut String, indent: &str, raw: &str) {
    out.push_str(indent);
    out.push_str(raw);
    out.push('\n');
}

fn push_inline_text(children: &mut Vec<UdlInlineChild>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(UdlInlineChild::Text(existing)) = children.last_mut() {
        existing.push_str(text);
    } else {
        children.push(UdlInlineChild::Text(text.to_string()));
    }
}

fn render_inline_children_exact(children: &[UdlInlineChild]) -> String {
    let mut out = String::new();
    for child in children {
        match child {
            UdlInlineChild::Text(text) => out.push_str(&xml_escape(text)),
            UdlInlineChild::Raw(raw) => out.push_str(raw),
        }
    }
    out
}

/// Render the content of a modeled element that has unmodeled inline children.
///
/// Without unmodeled child elements the modeled text is emitted as before.
/// When unmodeled children exist and the modeled text is unchanged, the
/// original mixed text/markup layout is emitted verbatim; otherwise the new
/// modeled text replaces the direct text content while every unmodeled child
/// keeps its original relative order.
fn render_modeled_inline_content(children: &[UdlInlineChild], model_text: &str) -> String {
    if !children
        .iter()
        .any(|child| matches!(child, UdlInlineChild::Raw(_)))
    {
        return xml_escape(model_text);
    }
    let mut original_text = String::new();
    for child in children {
        if let UdlInlineChild::Text(text) = child {
            original_text.push_str(text);
        }
    }
    // Compare whitespace-separated tokens so newlines or repeated spaces in
    // the original layout are not mistaken for a model edit. Without this an
    // unchanged `<Keywords>` list containing an unmodeled child would have the
    // newline before it collapsed and the text reinserted out of order.
    if inline_text_matches(&original_text, model_text) {
        return render_inline_children_exact(children);
    }
    let mut out = String::new();
    let mut inserted = false;
    for child in children {
        match child {
            UdlInlineChild::Text(text) if text.trim().is_empty() => {
                out.push_str(&xml_escape(text));
            }
            UdlInlineChild::Text(_) => {
                if !inserted {
                    out.push_str(&xml_escape(model_text));
                    inserted = true;
                }
            }
            UdlInlineChild::Raw(raw) => out.push_str(raw),
        }
    }
    if !inserted {
        out.push_str(&xml_escape(model_text));
    }
    out
}

/// Whether two inline model text values differ only in whitespace layout.
fn inline_text_matches(original: &str, model: &str) -> bool {
    original.split_whitespace().eq(model.split_whitespace())
}

/// Serialize several definitions into one valid `userDefineLang.xml` document.
pub fn defs_to_xml(defs: &[UdlDef]) -> String {
    let mut out = String::from("<NotepadPlus>\n");
    for def in defs {
        out.push_str(&def.render_userlang("  "));
        out.push('\n');
    }
    out.push_str("</NotepadPlus>\n");
    out
}

/// Whether `c` is allowed by XML 1.0 `Char` (`#x9 | #xA | #xD | [#x20-#xD7FF]
/// | [#xE000-#xFFFD] | [#x10000-#x10FFFF]`).
fn is_xml_char(c: char) -> bool {
    matches!(
        c as u32,
        0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
    )
}

/// XML 1.0 `NameStartChar`.
fn is_xml_name_start_char(c: char) -> bool {
    matches!(
        c,
        ':' | 'A'..='Z'
            | '_'
            | 'a'..='z'
            | '\u{C0}'..='\u{D6}'
            | '\u{D8}'..='\u{F6}'
            | '\u{F8}'..='\u{2FF}'
            | '\u{370}'..='\u{37D}'
            | '\u{37F}'..='\u{1FFF}'
            | '\u{200C}'..='\u{200D}'
            | '\u{2070}'..='\u{218F}'
            | '\u{2C00}'..='\u{2FEF}'
            | '\u{3001}'..='\u{D7FF}'
            | '\u{F900}'..='\u{FDCF}'
            | '\u{FDF0}'..='\u{FFFD}'
            | '\u{10000}'..='\u{EFFFF}'
    )
}

/// XML 1.0 `NameChar`.
fn is_xml_name_char(c: char) -> bool {
    is_xml_name_start_char(c)
        || matches!(
            c,
            '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}'
        )
}

fn is_xml_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    is_xml_name_start_char(first) && chars.all(is_xml_name_char)
}

/// Escape XML special characters for attribute/text content.
///
/// Unresolved entity references are stored in the model wrapped in
/// [`ENTITY_REF_OPEN`]/[`ENTITY_REF_CLOSE`], while literal marker characters
/// (including real PUA text or numeric references that decode to them) are
/// prefixed with [`ENTITY_REF_ESCAPE`]. Only a validated entity reference is
/// emitted back as `&name;` so a round-trip does not double-escape unknown
/// entities into `&amp;name;`. Characters forbidden by XML 1.0 are dropped so
/// the output stays well-formed.
fn xml_escape(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        if c == ENTITY_REF_ESCAPE
            && let Some(&next) = chars.get(index + 1)
            && is_entity_marker(next)
        {
            if is_xml_char(next) {
                out.push(next);
            }
            index += 2;
            continue;
        }
        if c == ENTITY_REF_OPEN
            && let Some(rel_close) = chars[index + 1..]
                .iter()
                .position(|&ch| ch == ENTITY_REF_CLOSE)
        {
            let body: String = chars[index + 1..index + 1 + rel_close].iter().collect();
            if !body.is_empty() && is_xml_name(&body) && !body.chars().any(is_entity_marker) {
                out.push('&');
                out.push_str(&body);
                out.push(';');
                index += 1 + rel_close + 1;
                continue;
            }
        }
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ if is_xml_char(c) => out.push(c),
            _ => {}
        }
        index += 1;
    }
    out
}

/// Private-use delimiters marking an unresolved `&name;` reference in model
/// strings (kept as-is on serialization instead of being escaped), plus an
/// escape prefix for literal occurrences of those marker characters.
const ENTITY_REF_OPEN: char = '\u{E000}';
const ENTITY_REF_CLOSE: char = '\u{E001}';
const ENTITY_REF_ESCAPE: char = '\u{E002}';

fn is_entity_marker(c: char) -> bool {
    matches!(c, ENTITY_REF_OPEN | ENTITY_REF_CLOSE | ENTITY_REF_ESCAPE)
}

/// Escape literal marker characters from decoded XML text so they can never
/// be confused with an encoded unresolved entity reference.
fn escape_model_literal(text: &str) -> String {
    if !text.chars().any(is_entity_marker) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_entity_marker(c) {
            out.push(ENTITY_REF_ESCAPE);
        }
        out.push(c);
    }
    out
}

fn escape_model_char(c: char) -> String {
    let mut out = String::with_capacity(2);
    if is_entity_marker(c) {
        out.push(ENTITY_REF_ESCAPE);
    }
    out.push(c);
    out
}

/// Return the index of the closing `;` when `chars[start..]` starts with a
/// valid named entity reference (`&name;`) whose body has no model markers.
fn entity_ref_end(chars: &[char], start: usize) -> Option<usize> {
    if chars.get(start) != Some(&'&') {
        return None;
    }
    let rel_semi = chars[start + 1..].iter().position(|&ch| ch == ';')?;
    let end = start + 1 + rel_semi;
    let body: String = chars[start + 1..end].iter().collect();
    (!body.is_empty() && is_xml_name(&body) && !body.chars().any(is_entity_marker)).then_some(end)
}

/// Inverse of [`encode_model_public`] for exposing model text to callers.
///
/// Model text distinguishes unresolved `&name;` references (marker wrapped)
/// from literal text and literal PUA marker characters (escape prefixed). The
/// public form exposes unresolved references as `&name;` and literal markers
/// as themselves. Literal text that would look like an unresolved reference is
/// written as `&amp;name;` so [`encode_model_public`] can tell the two apart.
fn unescape_model_literal(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        if c == ENTITY_REF_ESCAPE {
            if let Some(&next) = chars.get(index + 1)
                && is_entity_marker(next)
            {
                out.push(next);
                index += 2;
                continue;
            }
            out.push(c);
            index += 1;
            continue;
        }
        if c == ENTITY_REF_OPEN
            && let Some(rel_close) = chars[index + 1..]
                .iter()
                .position(|&ch| ch == ENTITY_REF_CLOSE)
        {
            let body: String = chars[index + 1..index + 1 + rel_close].iter().collect();
            if !body.is_empty() && is_xml_name(&body) && !body.chars().any(is_entity_marker) {
                out.push('&');
                out.push_str(&body);
                out.push(';');
                index += 1 + rel_close + 1;
                continue;
            }
        }
        if c == '&' && entity_ref_end(&chars, index).is_some() {
            out.push_str("&amp;");
            index += 1;
            continue;
        }
        out.push(c);
        index += 1;
    }
    out
}

/// Encode public text back into model form (inverse of
/// [`unescape_model_literal`]): `&name;` is an unresolved reference, `&amp;`
/// is an escaped literal `&`, and literal marker characters are escaped.
fn encode_model_public(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        if is_entity_marker(c) {
            out.push(ENTITY_REF_ESCAPE);
            out.push(c);
            index += 1;
            continue;
        }
        if c == '&' {
            if chars[index..].starts_with(&['&', 'a', 'm', 'p', ';']) {
                out.push('&');
                index += 5;
                continue;
            }
            if let Some(end) = entity_ref_end(&chars, index) {
                let body: String = chars[index + 1..end].iter().collect();
                out.push_str(&encode_entity_ref(&body));
                index = end + 1;
                continue;
            }
            out.push('&');
            index += 1;
            continue;
        }
        out.push(c);
        index += 1;
    }
    out
}

fn encode_model_token_list(tokens: &[String]) -> Vec<String> {
    tokens
        .iter()
        .map(|token| encode_model_public(token))
        .collect()
}

fn decode_model_token_list(tokens: &[String]) -> Vec<String> {
    tokens
        .iter()
        .map(|token| unescape_model_literal(token))
        .collect()
}

/// Encode an unresolved named XML entity reference for lossless round-trips.
fn encode_entity_ref(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 2);
    out.push(ENTITY_REF_OPEN);
    out.push_str(name);
    out.push(ENTITY_REF_CLOSE);
    out
}

/// Decode XML text/attribute content, preserving unresolved entity references
/// in [`encode_entity_ref`] form. Numeric character references and the five
/// predefined XML entities are resolved; invalid or forbidden numeric
/// references are left as literal text (they get `&`-escaped on write).
fn decode_xml_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&escape_model_literal(&rest[..amp]));
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';') else {
            out.push_str(&escape_model_literal(&rest[amp..]));
            return out;
        };
        let body = &after[..semi];
        if let Some(decoded) = decode_xml_entity(body) {
            out.push_str(&escape_model_literal(&decoded));
        } else if body.starts_with('#') {
            out.push_str(&escape_model_literal(&format!("&{body};")));
        } else if is_xml_name(body) {
            out.push_str(&encode_entity_ref(body));
        } else {
            out.push_str(&escape_model_literal(&format!("&{body};")));
        }
        rest = &after[semi + 1..];
    }
    out.push_str(&escape_model_literal(rest));
    out
}

/// Decode an XML character reference body (`#123` / `#xE000`), accepting only
/// a valid XML 1.0 `Char`.
fn decode_char_ref(body: &str) -> Option<char> {
    let num = body.strip_prefix('#')?;
    let value = match num.strip_prefix('x') {
        Some(hex) => {
            if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            u32::from_str_radix(hex, 16).ok()?
        }
        None => {
            if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            num.parse::<u32>().ok()?
        }
    };
    let ch = char::from_u32(value)?;
    is_xml_char(ch).then_some(ch)
}

fn decode_xml_entity(body: &str) -> Option<String> {
    if body.starts_with('#') {
        return decode_char_ref(body).map(|c| c.to_string());
    }
    match body {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "quot" => Some("\"".to_string()),
        "apos" => Some("'".to_string()),
        _ => None,
    }
}

/// Strictly validate XML markup text containing `&...;` references (attribute
/// values and similar raw XML slices).
fn validate_xml_references(raw: &str) -> Result<(), UdlError> {
    for c in raw.chars() {
        if !is_xml_char(c) {
            return Err(UdlError::InvalidXml(format!(
                "character U+{:04X} is not allowed in XML 1.0",
                c as u32
            )));
        }
    }
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';') else {
            return Err(UdlError::InvalidXml(
                "unterminated entity reference".to_string(),
            ));
        };
        let body = &after[..semi];
        if body.starts_with('#') {
            if decode_char_ref(body).is_none() {
                return Err(UdlError::InvalidXml(format!(
                    "invalid character reference '&{body};'"
                )));
            }
        } else if !is_xml_name(body) {
            return Err(UdlError::InvalidXml(format!(
                "invalid entity reference '&{body};'"
            )));
        }
        rest = &after[semi + 1..];
    }
    Ok(())
}

/// Strictly validate decoded text content characters.
fn validate_xml_chars(text: &str) -> Result<(), UdlError> {
    for c in text.chars() {
        if !is_xml_char(c) {
            return Err(UdlError::InvalidXml(format!(
                "character U+{:04X} is not allowed in XML 1.0",
                c as u32
            )));
        }
    }
    Ok(())
}

/// Resolve a general/character reference event during strict parsing.
fn resolve_general_ref_strict(e: &quick_xml::events::BytesRef<'_>) -> Result<String, UdlError> {
    let raw = String::from_utf8_lossy(&e[..]).into_owned();
    if raw.starts_with('#') {
        return match e.resolve_char_ref() {
            Err(err) => Err(UdlError::InvalidXml(format!(
                "invalid character reference '&{raw};': {err}"
            ))),
            Ok(Some(ch)) if is_xml_char(ch) => Ok(escape_model_char(ch)),
            Ok(_) => Err(UdlError::InvalidXml(format!(
                "invalid character reference '&{raw};'"
            ))),
        };
    }
    if !is_xml_name(&raw) {
        return Err(UdlError::InvalidXml(format!(
            "invalid entity reference '&{raw};'"
        )));
    }
    Ok(match raw.as_str() {
        "amp" => "&".to_string(),
        "lt" => "<".to_string(),
        "gt" => ">".to_string(),
        "quot" => "\"".to_string(),
        "apos" => "'".to_string(),
        other => encode_entity_ref(other),
    })
}

/// Resolve a general/character reference event during lenient parsing.
fn resolve_general_ref_lenient(e: &quick_xml::events::BytesRef<'_>) -> String {
    let raw = String::from_utf8_lossy(&e[..]).into_owned();
    if raw.starts_with('#') {
        if let Some(ch) = decode_char_ref(&raw) {
            return escape_model_char(ch);
        }
        return escape_model_literal(&format!("&{raw};"));
    }
    match raw.as_str() {
        "amp" => "&".to_string(),
        "lt" => "<".to_string(),
        "gt" => ">".to_string(),
        "quot" => "\"".to_string(),
        "apos" => "'".to_string(),
        other if is_xml_name(other) => encode_entity_ref(other),
        other => escape_model_literal(&format!("&{other};")),
    }
}

/// One definition written by an import.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedUdl {
    pub name: String,
    pub path: PathBuf,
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

    pub fn load_from_dir(dir: &Path) -> Self {
        let mut langs = Vec::new();
        for path in udl_source_paths(dir) {
            if let Ok(text) = std::fs::read_to_string(&path) {
                langs.extend(UdlDef::parse(&text));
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

    /// Validate and create a new UDL, rejecting duplicate names.
    pub fn create_udl(def: &UdlDef) -> Result<PathBuf, UdlError> {
        Self::create_udl_in_dir(&Config::config_dir(), def)
    }

    fn create_udl_in_dir(dir: &Path, def: &UdlDef) -> Result<PathBuf, UdlError> {
        def.validate()?;
        let existing = Self::load_from_dir(dir);
        if existing.all().iter().any(|d| d.name == def.name) {
            return Err(UdlError::DuplicateName(def.name.clone()));
        }
        std::fs::create_dir_all(dir.join("udl"))?;
        let path = unique_udl_path(dir, &def.name, &[]);
        crate::atomic::atomic_write_private_str(&path, &def.to_xml())?;
        Ok(path)
    }

    /// Update an installed UDL (`old_name`) with `def`, preserving unrelated
    /// definitions and styles. Renaming a UDL loaded from `udl/<x>.xml` moves
    /// it to `udl/<sanitized new name>.xml`; a UDL loaded from
    /// `userDefineLang.xml` stays in that file.
    pub fn update_udl(old_name: &str, def: &UdlDef) -> Result<PathBuf, UdlError> {
        Self::update_udl_in_dir(&Config::config_dir(), old_name, def)
    }

    fn update_udl_in_dir(dir: &Path, old_name: &str, def: &UdlDef) -> Result<PathBuf, UdlError> {
        def.validate()?;
        let mut docs = read_udl_documents(dir);
        let Some(primary_index) = docs.iter().position(|(_, doc)| doc.has_name(old_name)) else {
            return Err(UdlError::NotFound(old_name.to_string()));
        };
        for (_, doc) in &docs {
            if doc
                .defs()
                .iter()
                .any(|d| d.name == def.name && d.name != old_name)
            {
                return Err(UdlError::DuplicateName(def.name.clone()));
            }
        }
        let main_path = dir.join("userDefineLang.xml");
        let primary_is_main = docs[primary_index].0 == main_path;
        if old_name == def.name || primary_is_main {
            let primary_path = docs[primary_index].0.clone();
            docs[primary_index].1.replace_named_dedup(old_name, def);
            write_udl_document(&primary_path, &docs[primary_index].1, primary_is_main)?;
            for (index, (path, doc)) in docs.iter_mut().enumerate() {
                if index == primary_index {
                    continue;
                }
                if doc.remove_named(old_name) > 0 {
                    write_udl_document(path, doc, *path == main_path)?;
                }
            }
            return Ok(primary_path);
        }

        // Rename inside `udl/`: write the renamed definition to a safe
        // canonical path (unique suffix if an unrelated file is in the way),
        // then drop the old definition from its source files.
        let old_paths: Vec<PathBuf> = docs
            .iter()
            .filter(|(_, doc)| doc.has_name(old_name))
            .map(|(path, _)| path.clone())
            .collect();
        let target = unique_udl_path(dir, &def.name, &old_paths);
        let mut target_doc = docs
            .iter()
            .find(|(path, _)| path == &target)
            .map(|(_, doc)| {
                let mut existing = doc.clone();
                existing.remove_named(old_name);
                existing
            })
            .unwrap_or_else(|| docs[primary_index].1.clone_without_defs());
        target_doc.push_def(def.clone());
        std::fs::create_dir_all(dir.join("udl"))?;
        write_udl_document(&target, &target_doc, false)?;
        for (path, doc) in docs.iter_mut() {
            if path == &target {
                continue;
            }
            if doc.remove_named(old_name) > 0 {
                write_udl_document(path, doc, *path == main_path)?;
            }
        }
        Ok(target)
    }

    /// Delete every definition named `name` from the config's UDL sources
    /// (`udl/*.xml` and `userDefineLang.xml`), returning how many files were
    /// changed. Sources are discovered by scanning, so this also works for
    /// files whose name does not match the sanitized UDL name.
    pub fn delete_udl(name: &str) -> std::io::Result<usize> {
        Self::delete_udl_in_dir(&Config::config_dir(), name)
    }

    fn delete_udl_in_dir(dir: &Path, name: &str) -> std::io::Result<usize> {
        let mut changed = 0;
        for path in udl_source_paths(dir) {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(mut doc) = parse_udl_document(&text, false) else {
                continue;
            };
            if doc.remove_named(name) == 0 {
                continue;
            }
            let is_main = path == dir.join("userDefineLang.xml");
            if !is_main && doc.defs().is_empty() {
                std::fs::remove_file(&path)?;
            } else {
                crate::atomic::atomic_write_private_str(&path, &doc.render())?;
            }
            changed += 1;
        }
        Ok(changed)
    }

    /// Import every `<UserLang>` from a UDL XML file into `udl/*.xml`.
    /// Validation is all-or-nothing: malformed XML, missing names/extensions,
    /// duplicate names inside the file, and collisions with installed UDLs
    /// reject the import without writing anything.
    pub fn import_udl_file(source: &Path) -> Result<Vec<ImportedUdl>, UdlError> {
        Self::import_udl_file_in_dir(&Config::config_dir(), source)
    }

    fn import_udl_file_in_dir(dir: &Path, source: &Path) -> Result<Vec<ImportedUdl>, UdlError> {
        let bytes = std::fs::read(source)?;
        let text = String::from_utf8(bytes)
            .map_err(|_| UdlError::InvalidXml("file is not valid UTF-8".to_string()))?;
        let defs = UdlDef::parse_strict(&text)?;
        let mut seen = std::collections::HashSet::new();
        for def in &defs {
            def.validate()?;
            if !seen.insert(def.name.clone()) {
                return Err(UdlError::DuplicateName(def.name.clone()));
            }
        }
        let existing = Self::load_from_dir(dir);
        for def in &defs {
            if existing.all().iter().any(|d| d.name == def.name) {
                return Err(UdlError::DuplicateName(def.name.clone()));
            }
        }
        std::fs::create_dir_all(dir.join("udl"))?;
        let mut imported = Vec::with_capacity(defs.len());
        for def in defs {
            let path = unique_udl_path(dir, &def.name, &[]);
            crate::atomic::atomic_write_private_str(&path, &def.to_xml())?;
            imported.push(ImportedUdl {
                name: def.name,
                path,
            });
        }
        Ok(imported)
    }

    /// Write one UDL definition to the user-chosen `dest` path as a Notepad++
    /// UDL XML document. The path is used as given (the caller picks it from
    /// a save dialog); default file names are sanitized by
    /// [`Self::export_file_name`].
    pub fn export_udl(def: &UdlDef, dest: &Path) -> Result<(), UdlError> {
        def.validate()?;
        if dest.file_name().is_none() {
            return Err(UdlError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "export destination must include a file name",
            )));
        }
        crate::atomic::atomic_write_str(dest, &def.to_xml())?;
        Ok(())
    }

    /// Default export file name for a UDL (`<sanitized name>.xml`).
    pub fn export_file_name(name: &str) -> String {
        format!("{}.xml", sanitize_file_name(name))
    }
}

/// Source files in load order: `userDefineLang.xml` first, then sorted
/// `udl/*.xml`.
fn udl_source_paths(dir: &Path) -> Vec<PathBuf> {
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
    files
}

/// Read existing UDL source files as documents so root-level metadata and
/// foreign siblings survive rewriting.
fn read_udl_documents(dir: &Path) -> Vec<(PathBuf, UdlDocument)> {
    let mut sources = Vec::new();
    for path in udl_source_paths(dir) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(doc) = parse_udl_document(&text, false) else {
            continue;
        };
        sources.push((path, doc));
    }
    sources
}

/// Write one source document; an empty individual file is removed and an
/// empty `userDefineLang.xml` keeps its root (and any preserved foreign XML).
fn write_udl_document(path: &Path, doc: &UdlDocument, is_main: bool) -> std::io::Result<()> {
    if doc.defs().is_empty() && !is_main {
        std::fs::remove_file(path)
    } else {
        crate::atomic::atomic_write_private_str(path, &doc.render())
    }
}

/// Pick `<dir>/udl/<sanitized name>.xml`, appending `-2`, `-3`, … when an
/// unrelated file already occupies the path. Paths in `exclude` are treated
/// as safe to replace (they are being rewritten by the same operation).
fn unique_udl_path(dir: &Path, name: &str, exclude: &[PathBuf]) -> PathBuf {
    let udl_dir = dir.join("udl");
    let base = sanitize_file_name(name);
    let mut index = 1u32;
    loop {
        let file = if index == 1 {
            format!("{base}.xml")
        } else {
            format!("{base}-{index}.xml")
        };
        let candidate = udl_dir.join(file);
        if !candidate.exists() || exclude.iter().any(|p| p == &candidate) {
            return candidate;
        }
        index += 1;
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

/// One parsed UDL XML document, retaining root-level metadata (XML
/// declaration/comments, `<NotepadPlus>` attributes and foreign siblings such
/// as `<LexerType>`) so in-place updates do not discard them.
#[derive(Debug, Clone, Default)]
struct UdlDocument {
    had_bom: bool,
    prefix: String,
    root_attrs: Vec<UdlXmlAttr>,
    items: Vec<UdlDocItem>,
    suffix: String,
    root_started: bool,
}

#[derive(Debug, Clone)]
enum UdlDocItem {
    Def(Box<UdlDef>),
    Raw(String),
}

impl UdlDocument {
    fn new() -> Self {
        Self::default()
    }

    fn defs(&self) -> Vec<&UdlDef> {
        self.items
            .iter()
            .filter_map(|item| match item {
                UdlDocItem::Def(def) => Some(def.as_ref()),
                UdlDocItem::Raw(_) => None,
            })
            .collect()
    }

    fn into_defs(self) -> Vec<UdlDef> {
        self.items
            .into_iter()
            .filter_map(|item| match item {
                UdlDocItem::Def(def) => Some(*def),
                UdlDocItem::Raw(_) => None,
            })
            .collect()
    }

    fn has_name(&self, name: &str) -> bool {
        self.items
            .iter()
            .any(|item| matches!(item, UdlDocItem::Def(def) if def.name == name))
    }

    fn push_def(&mut self, def: UdlDef) {
        self.items.push(UdlDocItem::Def(Box::new(def)));
    }

    /// Root-level metadata/foreign siblings to reuse when a single-definition
    /// file is renamed to a new path.
    fn clone_without_defs(&self) -> Self {
        if self.defs().len() != 1 {
            return Self::new();
        }
        let mut items = Vec::new();
        for item in &self.items {
            if let UdlDocItem::Raw(raw) = item {
                items.push(UdlDocItem::Raw(raw.clone()));
            }
        }
        Self {
            had_bom: self.had_bom,
            prefix: self.prefix.clone(),
            root_attrs: self.root_attrs.clone(),
            items,
            suffix: self.suffix.clone(),
            root_started: self.root_started,
        }
    }

    fn remove_named(&mut self, name: &str) -> usize {
        let before = self
            .items
            .iter()
            .filter(|item| matches!(item, UdlDocItem::Def(def) if def.name == name))
            .count();
        self.items
            .retain(|item| !matches!(item, UdlDocItem::Def(def) if def.name == name));
        before
    }

    /// Replace the first definition named `old_name` with `def` and drop any
    /// duplicate definitions of `old_name` in this document.
    fn replace_named_dedup(&mut self, old_name: &str, def: &UdlDef) -> bool {
        let mut replaced = false;
        let mut new_items = Vec::with_capacity(self.items.len());
        for item in self.items.drain(..) {
            match item {
                UdlDocItem::Def(existing) if existing.name == old_name => {
                    if !replaced {
                        new_items.push(UdlDocItem::Def(Box::new(def.clone())));
                        replaced = true;
                    }
                }
                other => new_items.push(other),
            }
        }
        self.items = new_items;
        replaced
    }

    fn render(&self) -> String {
        let mut out = String::new();
        if self.had_bom {
            out.push('\u{feff}');
        }
        out.push_str(&self.prefix);
        out.push_str("<NotepadPlus");
        for attr in &self.root_attrs {
            push_attr(&mut out, attr);
        }
        out.push_str(">\n");
        for item in &self.items {
            match item {
                UdlDocItem::Def(def) => {
                    out.push_str(&def.render_userlang("    "));
                    out.push('\n');
                }
                UdlDocItem::Raw(raw) => push_raw_child(&mut out, "    ", raw),
            }
        }
        out.push_str("</NotepadPlus>");
        if self.suffix.is_empty() {
            out.push('\n');
        } else {
            out.push_str(&self.suffix);
        }
        out
    }
}

#[derive(Debug)]
enum UdlParseCtx {
    Root,
    UserLang,
    Settings,
    Global,
    KeywordLists,
    Keywords {
        name: String,
        attrs: Vec<UdlXmlAttr>,
        text: String,
        children: Vec<UdlInlineChild>,
        start: usize,
        /// Legacy layout: `<Settings><Keywords name="Comments">`.
        legacy: bool,
    },
    Styles,
    WordsStyle {
        name: String,
        children: Vec<UdlInlineChild>,
    },
    Raw {
        start: usize,
        depth: usize,
    },
}

struct UdlParser<'a> {
    xml: &'a str,
    strict: bool,
    doc: UdlDocument,
    current: Option<UdlDef>,
    stack: Vec<UdlParseCtx>,
    saw_root: bool,
    root_closed: bool,
    root_ended: bool,
    depth: usize,
    canonical_comments_seen: bool,
}

impl<'a> UdlParser<'a> {
    fn parse(mut self) -> Result<UdlDocument, UdlError> {
        let mut reader = Reader::from_str(self.xml);
        reader.config_mut().trim_text(false);
        let mut last_end = 0usize;
        loop {
            let event_start = last_end;
            let event = reader.read_event();
            let event_end = reader.buffer_position() as usize;
            last_end = event_end;
            match event {
                Ok(Event::Start(e)) => {
                    if self.strict {
                        validate_xml_chars(&self.xml[event_start..event_end])?;
                        validate_element_attrs(&e)?;
                        if !self.saw_root {
                            if e.local_name().as_ref() != b"NotepadPlus" {
                                return Err(UdlError::InvalidXml(
                                    "root element must be <NotepadPlus>".to_string(),
                                ));
                            }
                            self.saw_root = true;
                        } else if self.root_closed {
                            return Err(UdlError::InvalidXml(
                                "unexpected element after </NotepadPlus>".to_string(),
                            ));
                        }
                        self.depth += 1;
                    }
                    self.handle_start(&e, event_start);
                }
                Ok(Event::Empty(e)) => {
                    if self.strict {
                        validate_xml_chars(&self.xml[event_start..event_end])?;
                        validate_element_attrs(&e)?;
                        if !self.saw_root {
                            if e.local_name().as_ref() != b"NotepadPlus" {
                                return Err(UdlError::InvalidXml(
                                    "root element must be <NotepadPlus>".to_string(),
                                ));
                            }
                            self.saw_root = true;
                            self.root_closed = true;
                        } else if self.root_closed {
                            return Err(UdlError::InvalidXml(
                                "unexpected element after </NotepadPlus>".to_string(),
                            ));
                        }
                    }
                    self.handle_empty(&e, event_start, event_end);
                }
                Ok(Event::Text(e)) => {
                    if self.strict {
                        validate_xml_chars(&self.xml[event_start..event_end])?;
                    }
                    if self.strict && self.stack.is_empty() {
                        let raw = &self.xml[event_start..event_end];
                        if !raw.trim().is_empty() {
                            let position = if self.root_ended || self.doc.root_started {
                                "after </NotepadPlus>"
                            } else {
                                "before <NotepadPlus>"
                            };
                            return Err(UdlError::InvalidXml(format!(
                                "unexpected non-whitespace text {position}"
                            )));
                        }
                    }
                    if let Some(UdlParseCtx::Keywords { text, children, .. }) =
                        self.stack.last_mut()
                    {
                        let raw = e.decode().unwrap_or_default();
                        if self.strict {
                            validate_xml_chars(&raw)?;
                        }
                        let encoded = escape_model_literal(&raw);
                        text.push_str(&encoded);
                        push_inline_text(children, &encoded);
                    } else if let Some(UdlParseCtx::WordsStyle { children, .. }) =
                        self.stack.last_mut()
                    {
                        let raw = e.decode().unwrap_or_default();
                        if self.strict {
                            validate_xml_chars(&raw)?;
                        }
                        push_inline_text(children, &escape_model_literal(&raw));
                    } else if self.stack.is_empty() && self.root_ended {
                        self.doc.suffix.push_str(&self.xml[event_start..event_end]);
                    } else if matches!(self.stack.last(), Some(UdlParseCtx::Root)) {
                        let raw = &self.xml[event_start..event_end];
                        if !raw.trim().is_empty() {
                            self.attach_raw(raw.to_string());
                        }
                    }
                }
                Ok(Event::GeneralRef(e)) => {
                    let resolved = if self.strict {
                        resolve_general_ref_strict(&e)?
                    } else {
                        resolve_general_ref_lenient(&e)
                    };
                    if let Some(UdlParseCtx::Keywords { text, children, .. }) =
                        self.stack.last_mut()
                    {
                        text.push_str(&resolved);
                        push_inline_text(children, &resolved);
                    } else if let Some(UdlParseCtx::WordsStyle { children, .. }) =
                        self.stack.last_mut()
                    {
                        push_inline_text(children, &resolved);
                    } else if self.stack.is_empty() {
                        if self.strict && !resolved.trim().is_empty() {
                            let position = if self.root_ended || self.doc.root_started {
                                "after </NotepadPlus>"
                            } else {
                                "before <NotepadPlus>"
                            };
                            return Err(UdlError::InvalidXml(format!(
                                "unexpected non-whitespace text {position}"
                            )));
                        }
                        if self.root_ended {
                            self.doc.suffix.push_str(&self.xml[event_start..event_end]);
                        }
                    }
                }
                Ok(Event::CData(e)) => {
                    let decoded = e.decode().unwrap_or_default();
                    if self.strict {
                        validate_xml_chars(&decoded)?;
                    }
                    if self.stack.is_empty() && self.strict && !decoded.trim().is_empty() {
                        let position = if self.root_ended || self.doc.root_started {
                            "after </NotepadPlus>"
                        } else {
                            "before <NotepadPlus>"
                        };
                        return Err(UdlError::InvalidXml(format!(
                            "unexpected non-whitespace text {position}"
                        )));
                    }
                    if let Some(UdlParseCtx::Keywords { text, children, .. }) =
                        self.stack.last_mut()
                    {
                        let encoded = escape_model_literal(&decoded);
                        text.push_str(&encoded);
                        push_inline_text(children, &encoded);
                    } else if self.stack.is_empty() && self.root_ended {
                        self.doc.suffix.push_str(&self.xml[event_start..event_end]);
                    } else if !matches!(self.stack.last(), Some(UdlParseCtx::Raw { .. })) {
                        self.attach_raw(self.xml[event_start..event_end].to_string());
                    }
                }
                Ok(Event::DocType(_)) => {
                    if self.strict {
                        return Err(UdlError::InvalidXml(
                            "DOCTYPE declarations are not allowed".to_string(),
                        ));
                    }
                    if matches!(self.stack.last(), Some(UdlParseCtx::Raw { .. })) {
                        // Included in the enclosing raw element slice.
                    } else if self.stack.is_empty() && self.root_ended {
                        self.doc.suffix.push_str(&self.xml[event_start..event_end]);
                    } else if self.stack.is_empty() {
                        // Part of the document prefix captured at root start.
                    } else {
                        self.attach_raw(self.xml[event_start..event_end].to_string());
                    }
                }
                Ok(Event::Comment(_)) | Ok(Event::Decl(_)) | Ok(Event::PI(_)) => {
                    if self.strict {
                        validate_xml_chars(&self.xml[event_start..event_end])?;
                    }
                    if matches!(self.stack.last(), Some(UdlParseCtx::Raw { .. })) {
                        // Included in the enclosing raw element slice.
                    } else if self.stack.is_empty() && self.root_ended {
                        self.doc.suffix.push_str(&self.xml[event_start..event_end]);
                    } else if self.stack.is_empty() {
                        // Part of the document prefix captured at root start.
                    } else {
                        self.attach_raw(self.xml[event_start..event_end].to_string());
                    }
                }
                Ok(Event::End(_)) => {
                    if self.strict {
                        validate_xml_chars(&self.xml[event_start..event_end])?;
                        if self.depth == 0 {
                            return Err(UdlError::InvalidXml(
                                "unexpected closing element".to_string(),
                            ));
                        }
                        self.depth -= 1;
                        if self.depth == 0 {
                            self.root_closed = true;
                        }
                    }
                    self.handle_end(event_end);
                }
                Ok(Event::Eof) => break,
                Err(e) => {
                    if self.strict {
                        return Err(UdlError::InvalidXml(e.to_string()));
                    }
                    break;
                }
            }
        }
        if self.strict {
            if !self.saw_root {
                return Err(UdlError::InvalidXml(
                    "missing <NotepadPlus> root element".to_string(),
                ));
            }
            if !self.root_closed || self.depth != 0 {
                return Err(UdlError::InvalidXml(
                    "unclosed element in <NotepadPlus>".to_string(),
                ));
            }
        }
        Ok(self.doc)
    }

    fn handle_start(&mut self, e: &quick_xml::events::BytesStart<'_>, start: usize) {
        if let Some(UdlParseCtx::Raw { depth, .. }) = self.stack.last_mut() {
            *depth += 1;
            return;
        }
        let name = e.local_name();
        let local = name.as_ref();
        if local == b"NotepadPlus" && self.stack.is_empty() && !self.doc.root_started {
            self.doc.root_started = true;
            self.doc.prefix = self.xml[..start].to_string();
            self.doc.root_attrs = raw_attrs(e, &[]);
            self.stack.push(UdlParseCtx::Root);
            return;
        }
        match local {
            b"UserLang" if matches!(self.stack.last(), Some(UdlParseCtx::Root) | None) => {
                self.current = Some(udl_from_element(e));
                self.canonical_comments_seen = false;
                self.stack.push(UdlParseCtx::UserLang);
            }
            b"Settings" if matches!(self.stack.last(), Some(UdlParseCtx::UserLang)) => {
                if let Some(def) = self.current.as_mut() {
                    def.preserved_xml.settings_attrs = raw_attrs(e, &[]);
                    def.preserved_xml
                        .userlang_children
                        .push(UdlUserLangChild::Settings);
                }
                self.stack.push(UdlParseCtx::Settings);
            }
            b"Global" if matches!(self.stack.last(), Some(UdlParseCtx::Settings)) => {
                if let Some(def) = self.current.as_mut() {
                    parse_global_into(def, e);
                }
                self.stack.push(UdlParseCtx::Global);
            }
            b"Prefix" if matches!(self.stack.last(), Some(UdlParseCtx::Settings)) => {
                if let Some(def) = self.current.as_mut() {
                    parse_prefix_into(def, e);
                }
                self.stack.push(UdlParseCtx::Raw { start, depth: 0 });
            }
            b"KeywordLists" if matches!(self.stack.last(), Some(UdlParseCtx::UserLang)) => {
                if let Some(def) = self.current.as_mut() {
                    def.preserved_xml.keyword_lists_attrs = raw_attrs(e, &[]);
                    def.preserved_xml
                        .userlang_children
                        .push(UdlUserLangChild::KeywordLists);
                }
                self.stack.push(UdlParseCtx::KeywordLists);
            }
            b"Keywords" if matches!(self.stack.last(), Some(UdlParseCtx::KeywordLists)) => {
                let name = xml_attr(e, b"name");
                let attrs = raw_attrs(e, &["name"]);
                self.stack.push(UdlParseCtx::Keywords {
                    name,
                    attrs,
                    text: String::new(),
                    children: Vec::new(),
                    start,
                    legacy: false,
                });
            }
            b"Keywords" if matches!(self.stack.last(), Some(UdlParseCtx::Settings)) => {
                let name = xml_attr(e, b"name");
                if name == "Comments" {
                    let attrs = raw_attrs(e, &["name"]);
                    self.stack.push(UdlParseCtx::Keywords {
                        name,
                        attrs,
                        text: String::new(),
                        children: Vec::new(),
                        start,
                        legacy: true,
                    });
                } else {
                    self.stack.push(UdlParseCtx::Raw { start, depth: 0 });
                }
            }
            b"Styles" if matches!(self.stack.last(), Some(UdlParseCtx::UserLang)) => {
                if let Some(def) = self.current.as_mut() {
                    def.preserved_xml.styles_attrs = raw_attrs(e, &[]);
                    def.preserved_xml
                        .userlang_children
                        .push(UdlUserLangChild::Styles);
                }
                self.stack.push(UdlParseCtx::Styles);
            }
            b"WordsStyle" if matches!(self.stack.last(), Some(UdlParseCtx::Styles)) => {
                let mut style_name = String::new();
                if let Some(def) = self.current.as_mut() {
                    let (style, attrs) = parse_style_with_attrs(e);
                    style_name = style.name.clone();
                    def.preserved_xml
                        .styles_children
                        .push(UdlStylesChild::Style(style.name.clone()));
                    def.preserved_xml.style_attrs.push(UdlNamedAttrs {
                        name: style.name.clone(),
                        attrs,
                        children: Vec::new(),
                    });
                    def.styles.push(style);
                }
                self.stack.push(UdlParseCtx::WordsStyle {
                    name: style_name,
                    children: Vec::new(),
                });
            }
            _ => {
                self.stack.push(UdlParseCtx::Raw { start, depth: 0 });
            }
        }
    }

    fn handle_empty(&mut self, e: &quick_xml::events::BytesStart<'_>, start: usize, end: usize) {
        if matches!(self.stack.last(), Some(UdlParseCtx::Raw { .. })) {
            return;
        }
        let name = e.local_name();
        let local = name.as_ref();
        if local == b"NotepadPlus" && self.stack.is_empty() && !self.doc.root_started {
            self.doc.root_started = true;
            self.doc.prefix = self.xml[..start].to_string();
            self.doc.root_attrs = raw_attrs(e, &[]);
            self.root_ended = true;
            return;
        }
        match local {
            b"UserLang" if matches!(self.stack.last(), Some(UdlParseCtx::Root) | None) => {
                let def = udl_from_element(e);
                self.doc.items.push(UdlDocItem::Def(Box::new(def)));
            }
            b"Settings" if matches!(self.stack.last(), Some(UdlParseCtx::UserLang)) => {
                if let Some(def) = self.current.as_mut() {
                    def.preserved_xml.settings_attrs = raw_attrs(e, &[]);
                    def.preserved_xml
                        .userlang_children
                        .push(UdlUserLangChild::Settings);
                }
            }
            b"Global" if matches!(self.stack.last(), Some(UdlParseCtx::Settings)) => {
                if let Some(def) = self.current.as_mut() {
                    parse_global_into(def, e);
                }
            }
            b"Prefix" if matches!(self.stack.last(), Some(UdlParseCtx::Settings)) => {
                if let Some(def) = self.current.as_mut() {
                    parse_prefix_into(def, e);
                }
                self.attach_raw(self.xml[start..end].to_string());
            }
            b"KeywordLists" if matches!(self.stack.last(), Some(UdlParseCtx::UserLang)) => {
                if let Some(def) = self.current.as_mut() {
                    def.preserved_xml.keyword_lists_attrs = raw_attrs(e, &[]);
                    def.preserved_xml
                        .userlang_children
                        .push(UdlUserLangChild::KeywordLists);
                }
            }
            b"Keywords" if matches!(self.stack.last(), Some(UdlParseCtx::KeywordLists)) => {
                let name = xml_attr(e, b"name");
                let attrs = raw_attrs(e, &["name"]);
                let raw = self.xml[start..end].to_string();
                self.finish_keywords(name, attrs, String::new(), Vec::new(), raw, false);
            }
            b"Keywords" if matches!(self.stack.last(), Some(UdlParseCtx::Settings)) => {
                let name = xml_attr(e, b"name");
                if name == "Comments" {
                    let attrs = raw_attrs(e, &["name"]);
                    let raw = self.xml[start..end].to_string();
                    self.finish_keywords(name, attrs, String::new(), Vec::new(), raw, true);
                } else {
                    self.attach_raw(self.xml[start..end].to_string());
                }
            }
            b"Styles" if matches!(self.stack.last(), Some(UdlParseCtx::UserLang)) => {
                if let Some(def) = self.current.as_mut() {
                    def.preserved_xml.styles_attrs = raw_attrs(e, &[]);
                    def.preserved_xml
                        .userlang_children
                        .push(UdlUserLangChild::Styles);
                }
            }
            b"WordsStyle" if matches!(self.stack.last(), Some(UdlParseCtx::Styles)) => {
                if let Some(def) = self.current.as_mut() {
                    let (style, attrs) = parse_style_with_attrs(e);
                    def.preserved_xml
                        .styles_children
                        .push(UdlStylesChild::Style(style.name.clone()));
                    def.preserved_xml.style_attrs.push(UdlNamedAttrs {
                        name: style.name.clone(),
                        attrs,
                        children: Vec::new(),
                    });
                    def.styles.push(style);
                }
            }
            _ => {
                self.attach_raw(self.xml[start..end].to_string());
            }
        }
    }

    fn handle_end(&mut self, end: usize) {
        if matches!(self.stack.last(), Some(UdlParseCtx::Raw { .. })) {
            let close_outer = if let Some(UdlParseCtx::Raw { depth, .. }) = self.stack.last_mut() {
                if *depth > 0 {
                    *depth -= 1;
                    false
                } else {
                    true
                }
            } else {
                false
            };
            if close_outer && let Some(UdlParseCtx::Raw { start, .. }) = self.stack.pop() {
                let raw = self.xml[start..end].to_string();
                self.attach_raw(raw);
            }
            return;
        }
        match self.stack.pop() {
            Some(UdlParseCtx::Keywords {
                name,
                attrs,
                text,
                children,
                start,
                legacy,
            }) => {
                let raw = self.xml[start..end].to_string();
                self.finish_keywords(name, attrs, text, children, raw, legacy);
            }
            Some(UdlParseCtx::WordsStyle { name, children }) => {
                if !children.is_empty()
                    && let Some(def) = self.current.as_mut()
                    && let Some(entry) = def
                        .preserved_xml
                        .style_attrs
                        .iter_mut()
                        .rev()
                        .find(|entry| entry.name == name)
                {
                    entry.children = children;
                }
            }
            Some(UdlParseCtx::UserLang) => {
                if let Some(def) = self.current.take() {
                    self.doc.items.push(UdlDocItem::Def(Box::new(def)));
                }
                self.canonical_comments_seen = false;
            }
            Some(UdlParseCtx::Root) => {
                self.root_ended = true;
            }
            Some(_) | None => {}
        }
    }

    fn finish_keywords(
        &mut self,
        name: String,
        attrs: Vec<UdlXmlAttr>,
        text: String,
        children: Vec<UdlInlineChild>,
        raw: String,
        legacy: bool,
    ) {
        if !legacy && name == "Comments" {
            self.canonical_comments_seen = true;
        }
        let canonical_comments_seen = self.canonical_comments_seen;
        let Some(def) = self.current.as_mut() else {
            return;
        };
        let trimmed = text.trim();
        // Plain direct text is already modeled in `keywords` / comment markers,
        // so only keep the inline layout when unmodeled raw children exist.
        let mut children = children;
        if !children
            .iter()
            .any(|child| matches!(child, UdlInlineChild::Raw(_)))
        {
            children.clear();
        }
        match name.as_str() {
            "Comments" => {
                if legacy {
                    // Legacy `<Settings><Keywords name="Comments">`: parse only
                    // when no canonical `<KeywordLists>` copy was seen, and do
                    // not keep the legacy element in `<Settings>`.
                    if !canonical_comments_seen {
                        def.preserved_xml.comments_attrs = attrs;
                        def.preserved_xml.comments_markers = parse_comments_into(def, trimmed);
                        def.preserved_xml.comments_children = children;
                    }
                } else {
                    // Canonical layout wins over any earlier legacy copy.
                    def.comment_line = None;
                    def.comment_line_continue = None;
                    def.comment_line_continue_extras.clear();
                    def.comment_line_close = None;
                    def.comment_line_close_extras.clear();
                    def.comment_start = None;
                    def.comment_end = None;
                    def.preserved_xml.comments_attrs = attrs;
                    def.preserved_xml.comments_markers = parse_comments_into(def, trimmed);
                    def.preserved_xml.comments_children = children;
                    def.preserved_xml
                        .keyword_lists_children
                        .push(UdlKeywordListsChild::Comments);
                }
            }
            "Operators"
            | "Operators1"
            | "Operators2"
            | "Delimiters"
            | "Numbers, prefix1"
            | "Numbers, prefix2"
            | "Numbers, prefixes"
            | "Numbers, extras1"
            | "Numbers, extras2"
            | "Numbers, extras with prefixes"
            | "Numbers, suffix1"
            | "Numbers, suffix2"
            | "Numbers, suffixes"
            | "Numbers, range"
            | "Numbers, additional" => {
                apply_modeled_keyword_list(def, &name, trimmed);
                def.preserved_xml
                    .keyword_lists_children
                    .push(UdlKeywordListsChild::Named(name.clone()));
                def.preserved_xml.keyword_attrs.push(UdlNamedAttrs {
                    name: name.clone(),
                    attrs,
                    children,
                });
            }
            _ => {
                def.preserved_xml
                    .keyword_lists_children
                    .push(UdlKeywordListsChild::Class(name.clone()));
                def.preserved_xml.keyword_attrs.push(UdlNamedAttrs {
                    name: name.clone(),
                    attrs,
                    children,
                });
                def.keywords.push((name, trimmed.to_string()));
            }
        }
        let _ = raw;
    }

    fn attach_raw(&mut self, raw: String) {
        match self.stack.last_mut() {
            Some(UdlParseCtx::Root) => self.doc.items.push(UdlDocItem::Raw(raw)),
            Some(UdlParseCtx::UserLang) => {
                if let Some(def) = self.current.as_mut() {
                    def.preserved_xml
                        .userlang_children
                        .push(UdlUserLangChild::Raw(raw));
                }
            }
            Some(UdlParseCtx::Settings) => {
                if let Some(def) = self.current.as_mut() {
                    def.preserved_xml
                        .settings_children
                        .push(UdlSettingsChild::Raw(raw));
                }
            }
            Some(UdlParseCtx::Global) => {
                if let Some(def) = self.current.as_mut() {
                    def.preserved_xml.global_children.push(raw);
                }
            }
            Some(UdlParseCtx::KeywordLists) => {
                if let Some(def) = self.current.as_mut() {
                    def.preserved_xml
                        .keyword_lists_children
                        .push(UdlKeywordListsChild::Raw(raw));
                }
            }
            Some(UdlParseCtx::Keywords { children, .. }) => {
                children.push(UdlInlineChild::Raw(raw));
            }
            Some(UdlParseCtx::Styles) => {
                if let Some(def) = self.current.as_mut() {
                    def.preserved_xml
                        .styles_children
                        .push(UdlStylesChild::Raw(raw));
                }
            }
            Some(UdlParseCtx::WordsStyle { children, .. }) => {
                children.push(UdlInlineChild::Raw(raw));
            }
            Some(_) | None => {}
        }
    }
}

fn parse_udl_document(xml: &str, strict: bool) -> Result<UdlDocument, UdlError> {
    let (had_bom, xml) = match xml.strip_prefix('\u{feff}') {
        Some(rest) => (true, rest),
        None => (false, xml),
    };
    let parser = UdlParser {
        xml,
        strict,
        doc: UdlDocument {
            had_bom,
            ..UdlDocument::default()
        },
        current: None,
        stack: Vec::new(),
        saw_root: false,
        root_closed: false,
        root_ended: false,
        depth: 0,
        canonical_comments_seen: false,
    };
    parser.parse()
}

fn parse_udl_xml(xml: &str, strict: bool) -> Result<Vec<UdlDef>, UdlError> {
    Ok(parse_udl_document(xml, strict)?.into_defs())
}

fn validate_element_attrs(e: &quick_xml::events::BytesStart<'_>) -> Result<(), UdlError> {
    for attr in e.attributes() {
        let attr = attr.map_err(|err| UdlError::InvalidXml(format!("invalid attribute: {err}")))?;
        let raw = std::str::from_utf8(&attr.value)
            .map_err(|_| UdlError::InvalidXml("attribute value is not valid UTF-8".to_string()))?;
        validate_xml_references(raw)?;
    }
    Ok(())
}

fn raw_attrs(e: &quick_xml::events::BytesStart<'_>, skip: &[&str]) -> Vec<UdlXmlAttr> {
    e.attributes()
        .flatten()
        .filter_map(|attr| {
            let name = String::from_utf8_lossy(attr.key.as_ref()).into_owned();
            if skip.contains(&name.as_str()) {
                return None;
            }
            Some(UdlXmlAttr {
                name,
                value: attr_string(&attr),
            })
        })
        .collect()
}

fn udl_from_element(e: &quick_xml::events::BytesStart<'_>) -> UdlDef {
    let name = xml_attr(e, b"name");
    let ext = xml_attr(e, b"ext");
    let mut attrs = raw_attrs(e, &["name", "ext"]);
    if !attrs.iter().any(|attr| attr.name == "udlVersion") {
        attrs.push(UdlXmlAttr {
            name: "udlVersion".to_string(),
            value: "2.1".to_string(),
        });
    }
    UdlDef {
        name,
        extensions: parse_extensions(&ext),
        preserved_xml: UdlXmlExtras {
            userlang_attrs: attrs,
            ..UdlXmlExtras::default()
        },
        ..UdlDef::default()
    }
}

const MODELED_KEYWORD_LISTS: [&str; 10] = [
    "Numbers, prefix1",
    "Numbers, prefix2",
    "Numbers, extras1",
    "Numbers, extras2",
    "Numbers, suffix1",
    "Numbers, suffix2",
    "Numbers, range",
    "Operators1",
    "Operators2",
    "Delimiters",
];

/// Canonical `MODELED_KEYWORD_LISTS` entry for a modeled list name or alias.
fn modeled_keyword_list_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "Operators" | "Operators1" => "Operators1",
        "Operators2" => "Operators2",
        "Numbers, prefix1" => "Numbers, prefix1",
        "Numbers, prefix2" | "Numbers, prefixes" => "Numbers, prefix2",
        "Numbers, extras1" => "Numbers, extras1",
        "Numbers, extras2" | "Numbers, extras with prefixes" => "Numbers, extras2",
        "Numbers, suffix1" => "Numbers, suffix1",
        "Numbers, suffix2" | "Numbers, suffixes" => "Numbers, suffix2",
        "Numbers, range" | "Numbers, additional" => "Numbers, range",
        "Delimiters" => "Delimiters",
        _ => return None,
    })
}

fn keyword_class_index(class: &str) -> Option<usize> {
    let lower = class.to_ascii_lowercase();
    let digits = lower.strip_prefix("keywords")?;
    let index = digits.parse::<usize>().ok()?;
    (1..=8).contains(&index).then_some(index - 1)
}

fn is_prefix_keyword_attr(name: &str) -> bool {
    keyword_class_index(name).is_some()
        || matches!(
            name.to_ascii_lowercase().as_str(),
            "words1" | "words2" | "words3" | "words4"
        )
}

fn parse_bool_attr(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "yes" | "true" | "1"
    )
}

fn parse_global_into(def: &mut UdlDef, e: &quick_xml::events::BytesStart<'_>) {
    def.case_ignored = xml_attr(e, b"caseIgnored").eq_ignore_ascii_case("yes");
    def.preserved_xml.global_attrs = raw_attrs(e, &["caseIgnored"]);
    def.preserved_xml.global_has_decimal_separator = def
        .preserved_xml
        .global_attrs
        .iter()
        .any(|attr| attr.name == "decimalSeparator");
    if let Some(attr) = def
        .preserved_xml
        .global_attrs
        .iter()
        .find(|attr| attr.name == "decimalSeparator")
        && let Ok(value) = attr.value.trim().parse::<u8>()
    {
        def.decimal_separator = value;
    }
    def.preserved_xml.global_has_force_pure_lc = def
        .preserved_xml
        .global_attrs
        .iter()
        .any(|attr| attr.name == "forcePureLC");
    if let Some(attr) = def
        .preserved_xml
        .global_attrs
        .iter()
        .find(|attr| attr.name == "forcePureLC")
    {
        def.force_pure_lc = match attr.value.trim() {
            "1" => 1,
            "2" => 2,
            _ => 0,
        };
    }
    def.preserved_xml
        .settings_children
        .push(UdlSettingsChild::Global);
}

fn parse_prefix_into(def: &mut UdlDef, e: &quick_xml::events::BytesStart<'_>) {
    let attrs = raw_attrs(e, &[]);
    let mut flags = [false; 8];
    for attr in &attrs {
        if let Some(index) = keyword_class_index(&attr.name) {
            flags[index] = parse_bool_attr(&attr.value);
        } else if let Some(index) = matches_legacy_prefix_attr(&attr.name) {
            flags[index] = parse_bool_attr(&attr.value);
        }
    }
    def.keyword_prefix = flags;
    def.preserved_xml.prefix_original = Some(flags);
    def.preserved_xml.prefix_attrs = attrs;
}

fn matches_legacy_prefix_attr(name: &str) -> Option<usize> {
    match name.to_ascii_lowercase().as_str() {
        "words1" => Some(0),
        "words2" => Some(1),
        "words3" => Some(2),
        "words4" => Some(3),
        _ => None,
    }
}

fn parse_operator_tokens(text: &str) -> Vec<String> {
    let trimmed = text.trim();
    let inner = trimmed
        .strip_prefix("((")
        .and_then(|rest| rest.strip_suffix("))"))
        .unwrap_or(trimmed);
    inner.split_whitespace().map(str::to_string).collect()
}

fn apply_modeled_keyword_list(def: &mut UdlDef, name: &str, text: &str) {
    match name {
        "Operators" | "Operators1" => def.operators1 = parse_operator_tokens(text),
        "Operators2" => def.operators2 = parse_operator_tokens(text),
        "Numbers, prefix1" => def.number_prefix1 = parse_operator_tokens(text),
        "Numbers, prefix2" | "Numbers, prefixes" => {
            def.number_prefix2 = parse_operator_tokens(text)
        }
        "Numbers, extras1" => def.number_extras1 = parse_operator_tokens(text),
        "Numbers, extras2" | "Numbers, extras with prefixes" => {
            def.number_extras2 = parse_operator_tokens(text)
        }
        "Numbers, suffix1" => def.number_suffix1 = parse_operator_tokens(text),
        "Numbers, suffix2" | "Numbers, suffixes" => {
            def.number_suffix2 = parse_operator_tokens(text)
        }
        "Numbers, range" | "Numbers, additional" => def.number_range = parse_operator_tokens(text),
        "Delimiters" => def.delimiters = parse_delimiter_entries(text),
        _ => {}
    }
}

fn parse_delimiter_entries(text: &str) -> Vec<UdlDelimiterEntry> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut entries = Vec::new();
    let mut i = 0;
    while i < n {
        while i < n && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= n {
            break;
        }
        if i + 1 < n && chars[i].is_ascii_digit() && chars[i + 1].is_ascii_digit() {
            let code = (chars[i] as u8 - b'0') * 10 + (chars[i + 1] as u8 - b'0');
            i += 2;
            let raw = if i + 1 < n && chars[i] == '(' && chars[i + 1] == '(' {
                let start = i;
                i = delimiter_group_raw_end(&chars, start).unwrap_or(n);
                chars[start..i].iter().collect()
            } else {
                let start = i;
                while i < n && !chars[i].is_whitespace() {
                    i += 1;
                }
                chars[start..i].iter().collect()
            };
            entries.push(UdlDelimiterEntry { code, raw });
        } else {
            while i < n && !chars[i].is_whitespace() {
                i += 1;
            }
        }
    }
    entries
}

/// Return the index just after a double-quoted token starting at `start`
/// when it is well formed, followed by whitespace, the end of the slice, or a
/// `))` group terminator. `""` inside the token represents a literal quote.
fn delimiter_quoted_token_end(chars: &[char], start: usize, limit: usize) -> Option<usize> {
    if chars.get(start) != Some(&'"') {
        return None;
    }
    let mut index = start + 1;
    while index < limit {
        if chars[index] == '"' {
            if index + 1 < limit && chars[index + 1] == '"' {
                index += 2;
                continue;
            }
            let end = index + 1;
            let followed_ok = end == limit
                || chars[end].is_whitespace()
                || (end + 1 < limit && chars[end] == ')' && chars[end + 1] == ')');
            return followed_ok.then_some(end);
        }
        index += 1;
    }
    None
}

/// Decode a quoted XML delimiter group token at `start` only when it is a
/// valid token emitted by `format_xml_delimiter_group_token`: no whitespace
/// and quoted because it contains `"` or `)`. Other quote-looking spans are
/// legacy literal tokens and fall back to whitespace splitting, so old output
/// such as candidates `"` and `a"` in `((" a"))` stays two tokens and no
/// whitespace token reaches form validation.
fn xml_quoted_delimiter_token(
    chars: &[char],
    start: usize,
    limit: usize,
) -> Option<(String, usize)> {
    let end = delimiter_quoted_token_end(chars, start, limit)?;
    let mut token = String::new();
    let mut cursor = start + 1;
    while cursor < end - 1 {
        if chars[cursor] == '"' && cursor + 1 < end - 1 && chars[cursor + 1] == '"' {
            token.push('"');
            cursor += 2;
        } else {
            token.push(chars[cursor]);
            cursor += 1;
        }
    }
    let needs_quoting = token.contains('"') || token.contains(')');
    let valid = !token.chars().any(char::is_whitespace);
    (needs_quoting && valid).then_some((token, end))
}

/// Find the end (exclusive) of a `((...))` delimiter group starting at
/// `start`, skipping quoted tokens so `))` inside quotes does not terminate
/// the group.
fn delimiter_group_raw_end(chars: &[char], start: usize) -> Option<usize> {
    let n = chars.len();
    let mut index = start + 2;
    let mut at_token_start = true;
    while index + 1 < n {
        if at_token_start
            && chars[index] == '"'
            && let Some((_, end)) = xml_quoted_delimiter_token(chars, index, n)
        {
            index = end;
            at_token_start = false;
            continue;
        }
        if chars[index] == ')' && chars[index + 1] == ')' {
            return Some(index + 2);
        }
        at_token_start = chars[index].is_whitespace();
        index += 1;
    }
    None
}

/// Tokenize the inner text of a `((...))` XML delimiter group, honoring
/// double-quoted tokens with `""` escapes and falling back to legacy
/// whitespace splitting for quote-looking literal tokens.
fn parse_xml_delimiter_group_tokens(inner: &str) -> Vec<String> {
    let chars: Vec<char> = inner.chars().collect();
    let n = chars.len();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < n {
        while index < n && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= n {
            break;
        }
        if chars[index] == '"'
            && let Some((token, end)) = xml_quoted_delimiter_token(&chars, index, n)
        {
            tokens.push(token);
            index = end;
            continue;
        }
        let start = index;
        while index < n && !chars[index].is_whitespace() {
            index += 1;
        }
        tokens.push(chars[start..index].iter().collect());
    }
    tokens
}

fn delimiter_entry_tokens(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed
        .strip_prefix("((")
        .and_then(|rest| rest.strip_suffix("))"))
    {
        parse_xml_delimiter_group_tokens(inner)
    } else if trimmed.is_empty() {
        Vec::new()
    } else {
        vec![trimmed.to_string()]
    }
}

pub(crate) fn is_udl_eol_token(token: &str) -> bool {
    matches!(token, "EOL" | "\n" | "\r" | "\r\n")
}

/// Expand one delimiter slot of a group into upstream entry order. An entry
/// whose value only contains `EOL` attaches to the preceding entry so form
/// formatting (`... EOL`) round-trips the same entry pairing.
fn delimiter_slot_entries(
    entries: &[UdlDelimiterEntry],
    group: usize,
    slot: u8,
) -> Vec<(Vec<String>, bool)> {
    let mut out: Vec<(Vec<String>, bool)> = Vec::new();
    for entry in entries {
        if (entry.code / 3) as usize != group || entry.code % 3 != slot {
            continue;
        }
        let mut tokens = Vec::new();
        let mut at_eol = false;
        for token in delimiter_entry_tokens(&entry.raw) {
            if is_udl_eol_token(&token) {
                at_eol = true;
            } else if !token.is_empty() {
                tokens.push(token);
            }
        }
        if tokens.is_empty() && at_eol {
            if let Some(last) = out.last_mut() {
                last.1 = true;
            } else {
                out.push((Vec::new(), true));
            }
        } else {
            out.push((tokens, at_eol));
        }
    }
    out
}

/// Compare one delimiter group including per-entry pairing, candidate tokens
/// and EOL ownership. Unchanged groups keep their original XML entries, and
/// groups holding only empty placeholder entries equal an absent group.
fn delimiter_spec_group_eq(left: &UdlDelimiterSpec, right: &UdlDelimiterSpec) -> bool {
    let left_entries: Vec<&UdlDelimiterEntrySpec> = left
        .entries
        .iter()
        .filter(|entry| !delimiter_entry_spec_is_empty(entry))
        .collect();
    let right_entries: Vec<&UdlDelimiterEntrySpec> = right
        .entries
        .iter()
        .filter(|entry| !delimiter_entry_spec_is_empty(entry))
        .collect();
    left.open == right.open
        && left.escape == right.escape
        && left.close == right.close
        && left.open_at_eol == right.open_at_eol
        && left.escape_at_eol == right.escape_at_eol
        && left.close_at_eol == right.close_at_eol
        && left_entries == right_entries
}

fn delimiter_entry_spec_is_empty(entry: &UdlDelimiterEntrySpec) -> bool {
    entry.open.is_empty()
        && entry.escape.is_empty()
        && entry.close.is_empty()
        && !entry.open_at_eol
        && !entry.escape_at_eol
        && !entry.close_at_eol
}

fn delimiter_specs_from_entries(entries: &[UdlDelimiterEntry]) -> [UdlDelimiterSpec; 8] {
    let mut specs: [UdlDelimiterSpec; 8] = std::array::from_fn(|_| UdlDelimiterSpec::default());
    for (group, spec) in specs.iter_mut().enumerate() {
        let opens = delimiter_slot_entries(entries, group, 0);
        let escapes = delimiter_slot_entries(entries, group, 1);
        let closes = delimiter_slot_entries(entries, group, 2);
        for (tokens, at_eol) in &opens {
            spec.open.extend(tokens.clone());
            spec.open_at_eol |= *at_eol;
        }
        for (tokens, at_eol) in &escapes {
            spec.escape.extend(tokens.clone());
            spec.escape_at_eol |= *at_eol;
        }
        for (tokens, at_eol) in &closes {
            spec.close.extend(tokens.clone());
            spec.close_at_eol |= *at_eol;
        }
        for (index, (open, open_at_eol)) in opens.iter().enumerate() {
            let escape = escapes.get(index).or_else(|| escapes.first());
            let close = closes.get(index).or_else(|| closes.first());
            spec.entries.push(UdlDelimiterEntrySpec {
                open: open.clone(),
                escape: escape.map(|(tokens, _)| tokens.clone()).unwrap_or_default(),
                close: close.map(|(tokens, _)| tokens.clone()).unwrap_or_default(),
                open_at_eol: *open_at_eol,
                escape_at_eol: escape.is_some_and(|(_, at_eol)| *at_eol),
                close_at_eol: close.is_some_and(|(_, at_eol)| *at_eol),
            });
        }
    }
    specs
}

/// Normalize a whitespace-separated extension list (lower-case, no leading
/// dots, duplicates removed).
pub fn parse_extensions(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in raw.split_whitespace() {
        let ext = part.trim_start_matches('.').to_ascii_lowercase();
        if !ext.is_empty() && !out.contains(&ext) {
            out.push(ext);
        }
    }
    out
}

fn is_udl_eol_comment_marker(marker: &str) -> bool {
    if is_udl_eol_token(marker) {
        return true;
    }
    let Some(inner) = marker
        .strip_prefix("((")
        .and_then(|rest| rest.strip_suffix("))"))
    else {
        return false;
    };
    let mut tokens = inner.split_whitespace().peekable();
    tokens.peek().is_some() && tokens.all(is_udl_eol_token)
}

/// Whether a legacy block-comment pair looks like mirrored delimiters
/// (`/* */`, `<< >>`, `<!-- -->`, …). Used only to disambiguate the
/// overlapping legacy (`02`/`03`) and upstream (`03`/`04`) comment codes.
fn is_udl_mirrored_comment_pair(open: &str, close: &str) -> bool {
    if (open == "<!--" && close == "-->") || (open == "(*" && close == "*)") {
        return true;
    }
    let open_chars: Vec<char> = open.chars().collect();
    let close_chars: Vec<char> = close.chars().collect();
    if open_chars.len() != close_chars.len() || open_chars.is_empty() {
        return false;
    }
    open_chars
        .iter()
        .zip(close_chars.iter().rev())
        .all(|(a, b)| match a {
            '(' => *b == ')',
            ')' => *b == '(',
            '[' => *b == ']',
            ']' => *b == '[',
            '{' => *b == '}',
            '}' => *b == '{',
            '<' => *b == '>',
            '>' => *b == '<',
            other => other == b,
        })
}

/// Decide how to interpret comment codes. Standard upstream files always emit
/// bare `01`/`02` placeholders, `02((EOL))` line closers or non-empty `01`
/// continuation markers; those unambiguously use upstream numbering. A
/// non-empty `03`/`04` pair is treated as upstream; when a non-empty `02`
/// marker is also present, `03`/`04` must themselves form a mirrored pair
/// (otherwise `02`/`03` is treated as a legacy block pair, keeping legacy
/// files with a raw `04` intact).
fn comments_use_upstream_codes(text: &str) -> bool {
    let mut upstream = false;
    let mut open_02: Option<&str> = None;
    let mut open_03: Option<&str> = None;
    let mut open_04: Option<&str> = None;
    for entry in text.split_whitespace() {
        if !entry.is_char_boundary(2) {
            continue;
        }
        let (code, marker) = entry.split_at(2);
        let marker = marker.trim();
        match code {
            "01" if !marker.is_empty() => upstream = true,
            "02" => {
                if marker.is_empty() || is_udl_eol_comment_marker(marker) {
                    upstream = true;
                } else if open_02.is_none() {
                    open_02 = Some(marker);
                }
            }
            "03" if !marker.is_empty() && open_03.is_none() => open_03 = Some(marker),
            "04" if !marker.is_empty() && open_04.is_none() => open_04 = Some(marker),
            _ => {}
        }
    }
    if upstream {
        return true;
    }
    if let (Some(open03), Some(open04)) = (open_03, open_04) {
        if open_02.is_some() {
            return is_udl_mirrored_comment_pair(open03, open04);
        }
        return true;
    }
    false
}

/// Parse the `Comments` list. Legacy code layout is `00` line, `02` block
/// start, `03` block end; unambiguous upstream layout is `00`/`01`/`02` line
/// open/continue/close and `03`/`04` block open/close. Returns the token
/// layout so blank and unmodeled codes are preserved.
fn parse_comments_into(def: &mut UdlDef, text: &str) -> Vec<UdlCommentMarker> {
    let upstream = comments_use_upstream_codes(text);
    def.preserved_xml.comments_upstream_codes = upstream;
    def.comment_line_continue = None;
    def.comment_line_continue_extras.clear();
    def.comment_line_close = None;
    def.comment_line_close_extras.clear();
    let mut markers = Vec::new();
    let mut first_line = true;
    let mut first_line_continue = true;
    let mut first_line_close = true;
    let mut first_block_start = true;
    let mut first_block_end = true;
    for entry in text.split_whitespace() {
        // The code is two ASCII characters; preserve entries whose second byte
        // is not a character boundary (e.g. a stray multibyte token) verbatim.
        if !entry.is_char_boundary(2) {
            markers.push(UdlCommentMarker::Raw(entry.to_string()));
            continue;
        }
        let (code, marker) = entry.split_at(2);
        let marker = marker.trim();
        if upstream {
            match code {
                "00" if !marker.is_empty() => {
                    if first_line {
                        def.comment_line = Some(marker.to_string());
                        first_line = false;
                    }
                    markers.push(UdlCommentMarker::Line(entry.to_string()));
                }
                "01" if !marker.is_empty() => {
                    if first_line_continue {
                        def.comment_line_continue = Some(marker.to_string());
                        first_line_continue = false;
                    } else {
                        def.comment_line_continue_extras.push(marker.to_string());
                    }
                    markers.push(UdlCommentMarker::LineContinue(entry.to_string()));
                }
                "02" if !marker.is_empty() => {
                    if first_line_close {
                        def.comment_line_close = Some(marker.to_string());
                        first_line_close = false;
                    } else {
                        def.comment_line_close_extras.push(marker.to_string());
                    }
                    markers.push(UdlCommentMarker::LineClose(entry.to_string()));
                }
                "03" if !marker.is_empty() => {
                    if first_block_start {
                        def.comment_start = Some(marker.to_string());
                        first_block_start = false;
                    }
                    markers.push(UdlCommentMarker::BlockStart(entry.to_string()));
                }
                "04" if !marker.is_empty() => {
                    if first_block_end {
                        def.comment_end = Some(marker.to_string());
                        first_block_end = false;
                    }
                    markers.push(UdlCommentMarker::BlockEnd(entry.to_string()));
                }
                _ => markers.push(UdlCommentMarker::Raw(entry.to_string())),
            }
            continue;
        }
        match code {
            "00" if !marker.is_empty() => {
                if first_line {
                    def.comment_line = Some(marker.to_string());
                    first_line = false;
                }
                markers.push(UdlCommentMarker::Line(entry.to_string()));
            }
            "02" if !marker.is_empty() => {
                if first_block_start {
                    def.comment_start = Some(marker.to_string());
                    first_block_start = false;
                }
                markers.push(UdlCommentMarker::BlockStart(entry.to_string()));
            }
            "03" if !marker.is_empty() => {
                if first_block_end {
                    def.comment_end = Some(marker.to_string());
                    first_block_end = false;
                }
                markers.push(UdlCommentMarker::BlockEnd(entry.to_string()));
            }
            _ => markers.push(UdlCommentMarker::Raw(entry.to_string())),
        }
    }
    markers
}

fn parse_style_with_attrs(e: &quick_xml::events::BytesStart<'_>) -> (StyleDef, Vec<UdlXmlAttr>) {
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
    let attrs = raw_attrs(
        e,
        &[
            "name",
            "fgColor",
            "bgColor",
            "fontName",
            "fontStyle",
            "fontSize",
        ],
    );
    (style, attrs)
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
    decode_xml_text(&raw)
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
        assert_eq!(
            udl.keyword_class("Keywords1").as_deref(),
            Some("alpha beta gamma")
        );
        assert_eq!(udl.keyword_class("Keywords2").as_deref(), Some("delta"));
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
    fn parses_unmodeled_operators_numbers_delimiters_and_prefix() {
        let defs = UdlDef::parse_strict(EXTENDED).unwrap();
        let def = &defs[0];
        assert_eq!(def.operators1, vec!["<", ">", "+", "-"]);
        assert_eq!(def.number_prefix1, vec!["0x"]);
        assert_eq!(def.decimal_separator, 0);
        assert!(def.keyword_prefix_enabled("Keywords1"));
        assert!(!def.keyword_prefix_enabled("Keywords2"));
        assert_eq!(
            def.delimiters,
            vec![
                UdlDelimiterEntry {
                    code: 0,
                    raw: "[".to_string()
                },
                UdlDelimiterEntry {
                    code: 0,
                    raw: "[".to_string()
                },
                UdlDelimiterEntry {
                    code: 1,
                    raw: "]".to_string()
                },
                UdlDelimiterEntry {
                    code: 2,
                    raw: "]".to_string()
                },
                UdlDelimiterEntry {
                    code: 3,
                    raw: "`".to_string()
                },
            ]
        );
        let specs = def.delimiter_specs();
        assert_eq!(specs[0].open, vec!["[", "["]);
        assert_eq!(specs[0].escape, vec!["]"]);
        assert_eq!(specs[0].close, vec!["]"]);
        assert_eq!(specs[1].open, vec!["`"]);
    }

    #[test]
    fn modeled_vocabulary_edits_roundtrip_and_keep_attrs() {
        let xml = r#"<NotepadPlus><UserLang name="Rich" ext="rch" udlVersion="2.1">
            <Settings>
                <Global caseIgnored="no" decimalSeparator="1" customGlobal="g" />
                <Prefix Keywords1="yes" customPrefix="p" />
            </Settings>
            <KeywordLists>
                <Keywords name="Comments" customComments="c">00// 01 02/* 03*/</Keywords>
                <Keywords name="Numbers, prefix1">0x</Keywords>
                <Keywords name="Numbers, prefix2" customNum="n">$</Keywords>
                <Keywords name="Numbers, extras1">0123456789abcdef</Keywords>
                <Keywords name="Numbers, extras2">_</Keywords>
                <Keywords name="Numbers, suffix1">u</Keywords>
                <Keywords name="Numbers, suffix2">l</Keywords>
                <Keywords name="Numbers, range">..</Keywords>
                <Keywords name="Operators1" customOps="o">&lt;&lt; + -</Keywords>
                <Keywords name="Operators2">**</Keywords>
                <Keywords name="Delimiters">00[ 01\ 02] 03` 04\ 05` 06** 07\ 08((EOL **))</Keywords>
            </KeywordLists>
            <Styles><WordsStyle name="DEFAULT" /></Styles>
        </UserLang></NotepadPlus>"#;
        let mut def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert_eq!(def.operators1, vec!["<<", "+", "-"]);
        assert_eq!(def.operators2, vec!["**"]);
        assert_eq!(def.number_prefix2, vec!["$"]);
        assert_eq!(def.number_extras2, vec!["_"]);
        assert_eq!(def.number_suffix2, vec!["l"]);
        assert_eq!(def.number_range, vec![".."]);
        assert_eq!(def.decimal_separator, 1);
        let specs = def.delimiter_specs();
        assert_eq!(specs[1].open, vec!["`"]);
        assert_eq!(specs[1].escape, vec!["\\"]);
        assert_eq!(specs[1].close, vec!["`"]);
        assert_eq!(specs[2].open, vec!["**"]);
        assert!(specs[2].close_at_eol);

        def.set_keyword_prefix("Keywords1", false);
        def.set_keyword_prefix("Keywords3", true);
        assert!(!def.set_keyword_prefix("Bogus", true));
        def.operators1.push("=>".to_string());
        def.number_prefix1.push("0b".to_string());
        def.delimiters.push(UdlDelimiterEntry {
            code: 9,
            raw: "~".to_string(),
        });
        let xml_out = def.to_xml();
        assert!(xml_out.contains("customPrefix=\"p\""));
        assert!(xml_out.contains("Keywords1=\"no\""));
        assert!(xml_out.contains("Keywords3=\"yes\""));
        assert!(xml_out.contains("customOps=\"o\""));
        assert!(xml_out.contains("customNum=\"n\""));
        assert!(xml_out.contains("customComments=\"c\""));
        assert!(xml_out.contains("customGlobal=\"g\""));
        assert!(xml_out.contains("decimalSeparator=\"1\""));
        assert!(xml_out.contains("name=\"Delimiters\">"));
        assert!(xml_out.contains("09~"));
        let reparsed = UdlDef::parse_strict(&xml_out).unwrap().remove(0);
        assert_eq!(reparsed.operators1, def.operators1);
        assert_eq!(reparsed.operators2, def.operators2);
        assert_eq!(reparsed.number_prefix1, def.number_prefix1);
        assert_eq!(reparsed.number_prefix2, def.number_prefix2);
        assert_eq!(reparsed.number_extras1, def.number_extras1);
        assert_eq!(reparsed.number_extras2, def.number_extras2);
        assert_eq!(reparsed.number_suffix1, def.number_suffix1);
        assert_eq!(reparsed.number_suffix2, def.number_suffix2);
        assert_eq!(reparsed.number_range, def.number_range);
        assert_eq!(reparsed.delimiters, def.delimiters);
        assert_eq!(reparsed.decimal_separator, def.decimal_separator);
        assert_eq!(reparsed.keyword_prefix, def.keyword_prefix);
        assert!(!reparsed.keyword_prefix_enabled("Keywords1"));
        assert!(reparsed.keyword_prefix_enabled("Keywords3"));
        // Unrelated original attributes are kept after edits.
        let text = reparsed.to_xml();
        assert!(text.contains("customOps=\"o\""));
        assert!(text.contains("customNum=\"n\""));
        assert!(text.contains("customPrefix=\"p\""));
    }

    #[test]
    fn delimiter_multiline_and_eol_groups_parse() {
        let xml = r#"<NotepadPlus><UserLang name="D" ext="d">
            <KeywordLists>
                <Keywords name="Delimiters">00![ 00[ 01\ 02] 02] 03``` 03` 03~~~ 04\ 05``` 05((EOL `)) 05~~~</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let def = &UdlDef::parse(xml)[0];
        assert_eq!(def.delimiters.len(), 12);
        let specs = def.delimiter_specs();
        assert_eq!(specs[0].open, vec!["![", "["]);
        assert_eq!(specs[0].escape, vec!["\\"]);
        assert_eq!(specs[0].close, vec!["]", "]"]);
        assert_eq!(specs[1].open, vec!["```", "`", "~~~"]);
        assert_eq!(specs[1].escape, vec!["\\"]);
        assert_eq!(specs[1].close, vec!["```", "`", "~~~"]);
        assert!(specs[1].close_at_eol);
    }

    #[test]
    fn modeled_lists_and_prefix_serialize_for_new_definitions() {
        let mut def = UdlDef::parse(SAMPLE)[0].clone();
        assert!(def.set_keyword_prefix("Keywords2", true));
        let reparsed = UdlDef::parse(&def.to_xml()).remove(0);
        assert!(reparsed.keyword_prefix_enabled("Keywords2"));
        assert!(!reparsed.keyword_prefix_enabled("Keywords1"));

        let def = UdlDef {
            name: "NewModeled".to_string(),
            extensions: vec!["nmd".to_string()],
            operators1: vec!["+".to_string()],
            number_range: vec!["..".to_string()],
            delimiters: vec![UdlDelimiterEntry {
                code: 0,
                raw: "[".to_string(),
            }],
            keyword_prefix: [true, false, false, false, false, false, false, false],
            ..Default::default()
        };
        let xml = def.to_xml();
        assert!(
            xml.contains("name=\"Numbers, range\">..</Keywords>"),
            "{xml}"
        );
        assert!(xml.contains("name=\"Operators1\">+</Keywords>"));
        assert!(xml.contains("name=\"Delimiters\">00[</Keywords>"));
        assert_eq!(xml.matches("<Prefix").count(), 1);
        let reparsed = UdlDef::parse(&xml).remove(0);
        assert_eq!(reparsed.operators1, vec!["+"]);
        assert_eq!(reparsed.number_range, vec![".."]);
        assert_eq!(reparsed.delimiters, def.delimiters);
        assert!(reparsed.keyword_prefix_enabled("Keywords1"));
    }

    #[test]
    fn added_modeled_keyword_lists_render_into_existing_layout() {
        let xml = r#"<NotepadPlus><UserLang name="LayoutAdd" ext="lay" udlVersion="2.1">
            <Settings><Global caseIgnored="no" /></Settings>
            <KeywordLists customKeywordLists="kl">
                <Keywords name="Comments" customComments="c">00// 01 02/* 03*/</Keywords>
                <Keywords name="Keywords1" customKeywords="k1">alpha beta</Keywords>
            </KeywordLists>
            <Styles><WordsStyle name="DEFAULT" /></Styles>
        </UserLang></NotepadPlus>"#;
        let mut def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert!(!def.preserved_xml.keyword_lists_children.is_empty());
        let mut form = UdlVocabularyForm::from_def(&def);
        form.operators1 = "=> +".to_string();
        form.operators2 = "**".to_string();
        form.number_prefix1 = "0x".to_string();
        form.delimiters = r"1: [ | \ | ]".to_string();
        form.apply_to(&mut def).unwrap();

        let xml_out = def.to_xml();
        assert_eq!(xml_out.matches("<Keywords name=\"Comments\"").count(), 1);
        assert_eq!(xml_out.matches("<Keywords name=\"Keywords1\"").count(), 1);
        assert_eq!(xml_out.matches("<Keywords name=\"Operators1\"").count(), 1);
        assert_eq!(xml_out.matches("<Keywords name=\"Operators2\"").count(), 1);
        assert_eq!(
            xml_out
                .matches("<Keywords name=\"Numbers, prefix1\"")
                .count(),
            1
        );
        assert_eq!(xml_out.matches("<Keywords name=\"Delimiters\"").count(), 1);
        for marker in [
            "customKeywordLists=\"kl\"",
            "customComments=\"c\"",
            "customKeywords=\"k1\"",
            "Operators1\">=&gt; +</Keywords>",
            "Operators2\">**</Keywords>",
            "Numbers, prefix1\">0x</Keywords>",
            "Delimiters\">00[ 01\\ 02]</Keywords>",
        ] {
            assert!(
                xml_out.contains(marker),
                "missing {marker:?} in:\n{xml_out}"
            );
        }
        let reparsed = UdlDef::parse_strict(&xml_out).unwrap().remove(0);
        assert_eq!(reparsed.operators1, vec!["=>", "+"]);
        assert_eq!(reparsed.operators2, vec!["**"]);
        assert_eq!(reparsed.number_prefix1, vec!["0x"]);
        assert_eq!(reparsed.delimiter_specs(), def.delimiter_specs());
        assert_eq!(
            reparsed.keyword_class("Keywords1").as_deref(),
            Some("alpha beta")
        );
        assert_eq!(reparsed.to_xml(), xml_out);

        // Existing modeled alias entries are not duplicated by canonical names.
        let extended = UdlDef::parse_strict(EXTENDED).unwrap().remove(0);
        let extended_xml = extended.to_xml();
        assert_eq!(extended_xml.matches("customOperators=").count(), 1);
        assert!(!extended_xml.contains("name=\"Operators1\""));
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
        assert_eq!(
            r.keyword_class("Keywords1").as_deref(),
            Some("alpha beta gamma")
        );
        assert_eq!(r.keyword_class("Keywords2").as_deref(), Some("delta"));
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

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("npp-udl-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parse_extensions_normalizes_and_deduplicates() {
        assert_eq!(
            parse_extensions("  .MINI mn mini  .MN "),
            vec!["mini", "mn"]
        );
        assert!(parse_extensions("  . .. ").is_empty());
    }

    #[test]
    fn validate_requires_name_and_extension() {
        let mut def = UdlDef::parse(SAMPLE)[0].clone();
        assert!(def.validate().is_ok());
        def.name = "  ".to_string();
        assert!(matches!(def.validate(), Err(UdlError::MissingName)));
        def.name = "Mini".to_string();
        def.extensions.clear();
        assert!(matches!(
            def.validate(),
            Err(UdlError::MissingExtension(name)) if name == "Mini"
        ));
        def.extensions = vec![".".to_string()];
        assert!(matches!(def.validate(), Err(UdlError::MissingExtension(_))));
    }

    #[test]
    fn set_keyword_class_preserves_other_classes() {
        let mut def = UdlDef::parse(SAMPLE)[0].clone();
        def.set_keyword_class("Keywords1", "one two");
        assert_eq!(def.keyword_class("Keywords1").as_deref(), Some("one two"));
        assert_eq!(def.keyword_class("Keywords2").as_deref(), Some("delta"));
        def.set_keyword_class("Keywords2", "   ");
        assert_eq!(def.keyword_class("Keywords2"), None);
        def.set_keyword_class("Keywords3", "extra");
        assert_eq!(def.keyword_class("Keywords3").as_deref(), Some("extra"));
        assert_eq!(def.keywords.len(), 2);
    }

    #[test]
    fn parse_strict_rejects_invalid_documents() {
        assert!(matches!(
            UdlDef::parse_strict("not xml"),
            Err(UdlError::InvalidXml(_))
        ));
        assert!(matches!(
            UdlDef::parse_strict("<Other><UserLang name=\"X\" ext=\"x\" /></Other>"),
            Err(UdlError::InvalidXml(_))
        ));
        assert!(matches!(
            UdlDef::parse_strict("<NotepadPlus><UserLang name=\"X\" ext=\"x\">"),
            Err(UdlError::InvalidXml(_))
        ));
        assert!(matches!(
            UdlDef::parse_strict("<NotepadPlus></NotepadPlus>"),
            Err(UdlError::NoLanguages)
        ));
        assert!(matches!(
            UdlDef::parse_strict(
                "<NotepadPlus><UserLang name=\"X\" ext=\"x\"></UserLang></NotepadPlus>"
            ),
            Ok(defs) if defs.len() == 1
        ));
    }

    #[test]
    fn create_udl_rejects_duplicate_names() {
        let dir = temp_dir("create");
        let mut def = UdlDef::parse(SAMPLE)[0].clone();
        def.name = "First".to_string();
        let path = UdlTable::create_udl_in_dir(&dir, &def).unwrap();
        assert_eq!(path, dir.join("udl").join("First.xml"));
        assert!(matches!(
            UdlTable::create_udl_in_dir(&dir, &def),
            Err(UdlError::DuplicateName(name)) if name == "First"
        ));
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_udl_edits_in_place_and_preserves_fields() {
        let dir = temp_dir("update");
        let mut def = UdlDef::parse(SAMPLE)[0].clone();
        def.name = "Mini".to_string();
        let path = UdlTable::create_udl_in_dir(&dir, &def).unwrap();
        let mut edited = def.clone();
        edited.extensions = vec!["mini".to_string(), "mn".to_string(), "m2".to_string()];
        edited.comment_line = Some("#".to_string());
        edited.comment_start = Some("<#".to_string());
        edited.comment_end = Some("#>".to_string());
        edited.case_ignored = false;
        edited.set_keyword_class("Keywords1", "new words");
        let saved = UdlTable::update_udl_in_dir(&dir, "Mini", &edited).unwrap();
        assert_eq!(saved, path);
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 1);
        let got = &table.all()[0];
        assert_eq!(got.extensions, vec!["mini", "mn", "m2"]);
        assert_eq!(got.comment_line.as_deref(), Some("#"));
        assert_eq!(got.comment_start.as_deref(), Some("<#"));
        assert_eq!(got.comment_end.as_deref(), Some("#>"));
        assert!(!got.case_ignored);
        assert_eq!(got.keyword_class("Keywords1").as_deref(), Some("new words"));
        assert_eq!(got.keyword_class("Keywords2").as_deref(), Some("delta"));
        assert_eq!(got.styles, def.styles);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_udl_rename_moves_file_and_rejects_collisions() {
        let dir = temp_dir("rename");
        let def = UdlDef::parse(SAMPLE)[0].clone();
        UdlTable::create_udl_in_dir(&dir, &def).unwrap();
        let old_path = dir.join("udl").join("Mini.xml");
        assert!(old_path.exists());

        let mut renamed = def.clone();
        renamed.name = "Renamed Lang".to_string();
        let new_path = UdlTable::update_udl_in_dir(&dir, "Mini", &renamed).unwrap();
        assert_eq!(new_path, dir.join("udl").join("Renamed_Lang.xml"));
        assert!(!old_path.exists());
        let table = UdlTable::load_from_dir(&dir);
        let names: Vec<_> = table.all().iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["Renamed Lang"]);
        assert!(table.by_extension("mn").is_some());

        // Colliding with an existing name must fail without changing files.
        let mut other = def.clone();
        other.name = "Other".to_string();
        UdlTable::create_udl_in_dir(&dir, &other).unwrap();
        let mut conflict = renamed.clone();
        conflict.name = "Other".to_string();
        assert!(matches!(
            UdlTable::update_udl_in_dir(&dir, "Renamed Lang", &conflict),
            Err(UdlError::DuplicateName(name)) if name == "Other"
        ));
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 2);
        assert_eq!(
            table
                .all()
                .iter()
                .find(|d| d.name == "Renamed Lang")
                .unwrap()
                .extensions,
            vec!["mini", "mn"]
        );
        assert!(matches!(
            UdlTable::update_udl_in_dir(&dir, "Missing", &def),
            Err(UdlError::NotFound(name)) if name == "Missing"
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_udl_from_main_file_stays_in_main() {
        let dir = temp_dir("main-update");
        let mut a = UdlDef::parse(SAMPLE)[0].clone();
        a.name = "MainA".to_string();
        let mut b = UdlDef::parse(SAMPLE)[0].clone();
        b.name = "MainB".to_string();
        let main_path = dir.join("userDefineLang.xml");
        std::fs::write(&main_path, defs_to_xml(&[a.clone(), b.clone()])).unwrap();
        let mut edited = a.clone();
        edited.name = "MainRenamed".to_string();
        edited.extensions = vec!["mren".to_string()];
        let saved = UdlTable::update_udl_in_dir(&dir, "MainA", &edited).unwrap();
        assert_eq!(saved, main_path);
        assert!(!dir.join("udl").exists());
        let table = UdlTable::load_from_dir(&dir);
        let names: Vec<_> = table.all().iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["MainRenamed", "MainB"]);
        assert!(table.by_extension("mren").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_udl_drops_duplicate_definitions_from_other_sources() {
        let dir = temp_dir("dedupe");
        let udl_dir = dir.join("udl");
        std::fs::create_dir_all(&udl_dir).unwrap();
        let mut a = UdlDef::parse(SAMPLE)[0].clone();
        a.name = "Dup".to_string();
        std::fs::write(dir.join("userDefineLang.xml"), a.to_xml()).unwrap();
        std::fs::write(udl_dir.join("dup-copy.xml"), a.to_xml()).unwrap();
        let mut edited = a.clone();
        edited.extensions = vec!["edited".to_string()];
        UdlTable::update_udl_in_dir(&dir, "Dup", &edited).unwrap();
        assert!(!udl_dir.join("dup-copy.xml").exists());
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 1);
        assert_eq!(table.all()[0].extensions, vec!["edited"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_udl_rename_avoids_clobbering_unrelated_file() {
        let dir = temp_dir("rename-clash");
        let udl_dir = dir.join("udl");
        std::fs::create_dir_all(&udl_dir).unwrap();
        let mut a = UdlDef::parse(SAMPLE)[0].clone();
        a.name = "A".to_string();
        UdlTable::create_udl_in_dir(&dir, &a).unwrap();
        let mut other = a.clone();
        other.name = "Other".to_string();
        // A file whose sanitized name matches the future target but holds a
        // different definition must not be overwritten.
        std::fs::write(udl_dir.join("B.xml"), other.to_xml()).unwrap();
        let mut renamed = a.clone();
        renamed.name = "B".to_string();
        let target = UdlTable::update_udl_in_dir(&dir, "A", &renamed).unwrap();
        assert_eq!(target, udl_dir.join("B-2.xml"));
        assert_eq!(
            UdlDef::parse(&std::fs::read_to_string(udl_dir.join("B.xml")).unwrap())[0].name,
            "Other"
        );
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_export_roundtrip_applies_to_tabs_and_rejects_invalid() {
        let dir = temp_dir("import");
        let src_dir = temp_dir("import-src");
        let mut a = UdlDef::parse(SAMPLE)[0].clone();
        a.name = "Imported".to_string();
        let mut b = UdlDef::parse(SAMPLE)[0].clone();
        b.name = "Second".to_string();
        b.extensions = vec!["snd".to_string()];
        let src = src_dir.join("bundle.xml");
        std::fs::write(&src, defs_to_xml(&[a.clone(), b.clone()])).unwrap();

        let imported = UdlTable::import_udl_file_in_dir(&dir, &src).unwrap();
        assert_eq!(imported.len(), 2);
        assert_eq!(imported[0].name, "Imported");
        assert_eq!(imported[0].path, dir.join("udl").join("Imported.xml"));
        assert_eq!(imported[1].path, dir.join("udl").join("Second.xml"));

        let table = UdlTable::load_from_dir(&dir);
        assert!(table.by_extension("mn").is_some());
        assert_eq!(
            table.by_extension("snd").map(|d| d.name.as_str()),
            Some("Second")
        );

        // Export -> remove imported files -> re-import round-trips.
        let export_path = src_dir.join("exported.xml");
        UdlTable::export_udl(&a, &export_path).unwrap();
        assert_eq!(
            UdlTable::export_file_name("Imported Lang"),
            "Imported_Lang.xml"
        );
        let reparsed =
            UdlDef::parse_strict(&std::fs::read_to_string(&export_path).unwrap()).unwrap();
        assert_eq!(reparsed, vec![a.clone()]);
        let _ = std::fs::remove_dir_all(dir.join("udl"));
        let reimported = UdlTable::import_udl_file_in_dir(&dir, &export_path).unwrap();
        assert_eq!(reimported.len(), 1);
        assert_eq!(reimported[0].name, "Imported");
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 1);
        assert_eq!(table.all()[0].name, "Imported");

        // Name collision with an installed UDL is rejected.
        let err = UdlTable::import_udl_file_in_dir(&dir, &export_path).unwrap_err();
        assert!(matches!(err, UdlError::DuplicateName(name) if name == "Imported"));
        // An import with one colliding definition writes nothing.
        let mut c = a.clone();
        c.name = "Third".to_string();
        let mut dup = a.clone();
        dup.name = "Imported".to_string();
        let mixed = src_dir.join("mixed.xml");
        std::fs::write(&mixed, defs_to_xml(&[c.clone(), dup])).unwrap();
        assert!(matches!(
            UdlTable::import_udl_file_in_dir(&dir, &mixed),
            Err(UdlError::DuplicateName(_))
        ));
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 1);

        // Invalid XML and missing extensions are rejected without writing.
        let bad = src_dir.join("bad.xml");
        std::fs::write(&bad, "<NotepadPlus><UserLang").unwrap();
        assert!(matches!(
            UdlTable::import_udl_file_in_dir(&dir, &bad),
            Err(UdlError::InvalidXml(_))
        ));
        let wrong_root = src_dir.join("wrong.xml");
        std::fs::write(
            &wrong_root,
            "<Other><UserLang name=\"X\" ext=\"x\" /></Other>",
        )
        .unwrap();
        assert!(matches!(
            UdlTable::import_udl_file_in_dir(&dir, &wrong_root),
            Err(UdlError::InvalidXml(_))
        ));
        let no_ext = src_dir.join("no_ext.xml");
        std::fs::write(
            &no_ext,
            "<NotepadPlus><UserLang name=\"NoExt\" ext=\"\" /></NotepadPlus>",
        )
        .unwrap();
        assert!(matches!(
            UdlTable::import_udl_file_in_dir(&dir, &no_ext),
            Err(UdlError::MissingExtension(name)) if name == "NoExt"
        ));
        let no_name = src_dir.join("no_name.xml");
        std::fs::write(
            &no_name,
            "<NotepadPlus><UserLang name=\"\" ext=\"x\" /></NotepadPlus>",
        )
        .unwrap();
        assert!(matches!(
            UdlTable::import_udl_file_in_dir(&dir, &no_name),
            Err(UdlError::MissingName)
        ));
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 1);
        assert!(!dir.join("udl").join("Third.xml").exists());
        assert!(!dir.join("udl").join("NoExt.xml").exists());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&src_dir);
    }

    #[test]
    fn import_sanitizes_traversal_names_and_export_rejects_invalid() {
        let dir = temp_dir("traversal");
        let src_dir = temp_dir("traversal-src");
        let src = src_dir.join("evil.xml");
        std::fs::write(
            &src,
            "<NotepadPlus><UserLang name=\"../../evil\" ext=\"ev\" /></NotepadPlus>",
        )
        .unwrap();
        let imported = UdlTable::import_udl_file_in_dir(&dir, &src).unwrap();
        assert_eq!(imported[0].path.parent(), Some(dir.join("udl").as_path()));
        assert_eq!(
            imported[0].path.file_name().and_then(|n| n.to_str()),
            Some(".._.._evil.xml")
        );
        assert!(!dir.parent().unwrap().join("evil.xml").exists());
        let mut invalid = UdlDef::parse(SAMPLE)[0].clone();
        invalid.extensions.clear();
        let dest = src_dir.join("bad-export.xml");
        assert!(matches!(
            UdlTable::export_udl(&invalid, &dest),
            Err(UdlError::MissingExtension(_))
        ));
        assert!(!dest.exists());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&src_dir);
    }

    #[test]
    fn load_prefers_main_file_over_udl_dir() {
        let dir = temp_dir("priority");
        let udl_dir = dir.join("udl");
        std::fs::create_dir_all(&udl_dir).unwrap();
        let mut main = UdlDef::parse(SAMPLE)[0].clone();
        main.name = "MainVersion".to_string();
        main.extensions = vec!["pri".to_string()];
        let mut file = UdlDef::parse(SAMPLE)[0].clone();
        file.name = "FileVersion".to_string();
        file.extensions = vec!["pri".to_string()];
        std::fs::write(dir.join("userDefineLang.xml"), main.to_xml()).unwrap();
        std::fs::write(udl_dir.join("z.xml"), file.to_xml()).unwrap();
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.by_extension("pri").unwrap().name, "MainVersion");
        assert_eq!(table.all().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    const EXTENDED: &str = r#"<?xml version="1.0" encoding="UTF-8" ?>
<!-- leading comment -->
<NotepadPlus customRoot="root-value">
    <UserLang name="Extended" ext="ext1 ext2" darkModeTheme="yes" udlVersion="2.1" customLang="lang-value">
        <!-- inside userlang -->
        <Settings customSettings="settings-value">
            <Global caseIgnored="yes" allowFoldOfComments="yes" foldCompact="no" forcePureLC="2" decimalSeparator="0" customGlobal="global-value" />
            <Prefix Keywords1="yes" Keywords2="no" />
        </Settings>
        <KeywordLists customKeywordLists="kl-value">
            <Keywords name="Comments" customComments="comments-value">00# 01 02/* 03*/ 04--&gt;</Keywords>
            <Keywords name="Numbers, prefix1">0x</Keywords>
            <Keywords name="Operators" customOperators="operators-value">&lt; &gt; + -</Keywords>
            <Keywords name="Numbers">0 1 2</Keywords>
            <Keywords name="Delimiters">00[ 00[ 01] 02] 03`</Keywords>
            <Keywords name="Keywords1" customKeywords="keywords-value">alpha beta</Keywords>
            <Keywords name="Keywords2"><![CDATA[gamma < delta]]></Keywords>
        </KeywordLists>
        <Styles customStyles="styles-value">
            <WordsStyle name="DEFAULT" fgColor="111111" bgColor="FFFFFF" colorStyle="1" fontName="" fontStyle="0" nesting="0" customStyle="style-value" />
            <CustomStyle name="X" foo="bar" />
        </Styles>
        <UnknownChild attr="unknown-value"><Nested /></UnknownChild>
    </UserLang>
    <LexerType name="cpp" desc="C++">
        <WordsStyle name="DEFAULT" fgColor="000000" bgColor="FFFFFF" fontStyle="0" />
    </LexerType>
</NotepadPlus>
"#;

    fn assert_extended_markers(xml: &str) {
        for marker in [
            "<!-- leading comment -->",
            "customRoot=\"root-value\"",
            "<LexerType name=\"cpp\" desc=\"C++\">",
        ] {
            assert!(
                xml.contains(marker),
                "missing preserved marker {marker:?} in:\n{xml}"
            );
        }
        assert_extended_userlang_markers(xml);
    }

    fn assert_extended_userlang_markers(xml: &str) {
        for marker in [
            "darkModeTheme=\"yes\"",
            "customLang=\"lang-value\"",
            "<!-- inside userlang -->",
            "customSettings=\"settings-value\"",
            "allowFoldOfComments=\"yes\"",
            "foldCompact=\"no\"",
            "forcePureLC=\"2\"",
            "decimalSeparator=\"0\"",
            "customGlobal=\"global-value\"",
            "<Prefix Keywords1=\"yes\" Keywords2=\"no\" />",
            "customKeywordLists=\"kl-value\"",
            "customComments=\"comments-value\"",
            " 01 ",
            "04--&gt;",
            "name=\"Numbers, prefix1\">0x</Keywords>",
            "customOperators=\"operators-value\"",
            "&lt; &gt; + -",
            "name=\"Numbers\">0 1 2</Keywords>",
            "name=\"Delimiters\">00[ 00[ 01] 02] 03`</Keywords>",
            "customKeywords=\"keywords-value\"",
            "customStyles=\"styles-value\"",
            "colorStyle=\"1\"",
            "nesting=\"0\"",
            "customStyle=\"style-value\"",
            "<CustomStyle name=\"X\" foo=\"bar\" />",
            "<UnknownChild attr=\"unknown-value\"><Nested /></UnknownChild>",
        ] {
            assert!(
                xml.contains(marker),
                "missing preserved marker {marker:?} in:\n{xml}"
            );
        }
    }

    #[test]
    fn edit_preserves_unmodeled_xml_elements_and_attributes() {
        let dir = temp_dir("preserve-edit");
        let main_path = dir.join("userDefineLang.xml");
        std::fs::write(&main_path, EXTENDED).unwrap();
        let mut edited = UdlDef::parse_strict(EXTENDED).unwrap()[0].clone();
        assert_eq!(
            edited.keyword_class("Keywords2").as_deref(),
            Some("gamma < delta"),
            "CDATA keyword text must decode"
        );
        edited.extensions = vec!["ext1".to_string(), "ext3".to_string()];
        edited.comment_line = Some("#".to_string());
        edited.comment_start = Some("<#".to_string());
        edited.comment_end = Some("#>".to_string());
        edited.case_ignored = false;
        edited.set_keyword_class("Keywords1", "omega");
        let saved = UdlTable::update_udl_in_dir(&dir, "Extended", &edited).unwrap();
        assert_eq!(saved, main_path);
        let saved_text = std::fs::read_to_string(&main_path).unwrap();
        assert_extended_markers(&saved_text);
        assert!(saved_text.contains("ext=\"ext1 ext3\""));
        assert!(saved_text.contains("caseIgnored=\"no\""));
        assert!(saved_text.contains("00# 01 02&lt;# 03#&gt; 04--&gt;"));
        assert!(saved_text.contains(">omega</Keywords>"));
        assert!(!saved_text.contains(">alpha beta</Keywords>"));

        let table = UdlTable::load_from_dir(&dir);
        let reloaded = table.all().iter().find(|d| d.name == "Extended").unwrap();
        assert_eq!(reloaded.extensions, vec!["ext1", "ext3"]);
        assert!(!reloaded.case_ignored);
        assert_eq!(reloaded.comment_line.as_deref(), Some("#"));
        assert_eq!(reloaded.comment_start.as_deref(), Some("<#"));
        assert_eq!(reloaded.comment_end.as_deref(), Some("#>"));
        assert_eq!(
            reloaded.keyword_class("Keywords1").as_deref(),
            Some("omega")
        );
        assert_eq!(
            reloaded.keyword_class("Keywords2").as_deref(),
            Some("gamma < delta")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_export_roundtrip_preserves_unmodeled_xml() {
        let dir = temp_dir("preserve-import");
        let src_dir = temp_dir("preserve-import-src");
        let src = src_dir.join("extended.xml");
        let with_bom = format!("\u{feff}{EXTENDED}");
        std::fs::write(&src, with_bom).unwrap();
        let imported = UdlTable::import_udl_file_in_dir(&dir, &src).unwrap();
        assert_eq!(imported.len(), 1);
        let imported_text = std::fs::read_to_string(&imported[0].path).unwrap();
        assert_extended_userlang_markers(&imported_text);

        let table = UdlTable::load_from_dir(&dir);
        let def = table
            .all()
            .iter()
            .find(|d| d.name == "Extended")
            .unwrap()
            .clone();
        let exported = src_dir.join("exported.xml");
        UdlTable::export_udl(&def, &exported).unwrap();
        let exported_text = std::fs::read_to_string(&exported).unwrap();
        assert_extended_userlang_markers(&exported_text);
        let reparsed = UdlDef::parse_strict(&exported_text).unwrap();
        assert_eq!(reparsed, vec![def.clone()]);

        std::fs::remove_dir_all(dir.join("udl")).unwrap();
        let reimported = UdlTable::import_udl_file_in_dir(&dir, &exported).unwrap();
        assert_eq!(reimported.len(), 1);
        let reimported_text = std::fs::read_to_string(&reimported[0].path).unwrap();
        assert_extended_userlang_markers(&reimported_text);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&src_dir);
    }

    const UNKNOWN_CHILDREN_XML: &str = r#"<NotepadPlus><UserLang name="UnknownKids" ext="unk" udlVersion="2.1">
        <Settings>
            <Global caseIgnored="no" />
        </Settings>
        <KeywordLists>
            <Keywords name="Comments" customComments="c">00# 02&lt;&lt; 03&gt;&gt;<CommentNote attr="1">line<Inner>text</Inner>&amp;more</CommentNote></Keywords>
            <Keywords name="Keywords1" customKeywords="k1">alpha<Nested a="1">inner<Deep>text</Deep></Nested>beta</Keywords>
            <Keywords name="Keywords2">gamma<Global caseIgnored="yes" /><Styles /><Keywords name="Inner">hidden</Keywords></Keywords>
            <Keywords name="Operators" customOperators="o">+ =&gt; <Sorted><Second /><First /></Sorted></Keywords>
        </KeywordLists>
        <Styles>
            <WordsStyle name="DEFAULT" fgColor="000000" fontStyle="0"><StyleNote key="v">note<Sub>inner</Sub></StyleNote></WordsStyle>
            <WordsStyle name="KEYWORDS1" fgColor="0000FF" fontStyle="1"><WordsStyle name="Nested">keep</WordsStyle><Global caseIgnored="yes" /><Second /></WordsStyle>
        </Styles>
    </UserLang></NotepadPlus>"#;

    const UNKNOWN_CHILD_MARKERS: [&str; 6] = [
        "<CommentNote attr=\"1\">line<Inner>text</Inner>&amp;more</CommentNote>",
        "<Nested a=\"1\">inner<Deep>text</Deep></Nested>",
        "<Global caseIgnored=\"yes\" /><Styles /><Keywords name=\"Inner\">hidden</Keywords>",
        "<Sorted><Second /><First /></Sorted>",
        "<StyleNote key=\"v\">note<Sub>inner</Sub></StyleNote>",
        "<WordsStyle name=\"Nested\">keep</WordsStyle><Global caseIgnored=\"yes\" /><Second />",
    ];

    fn assert_unknown_child_markers(xml: &str) {
        let mut offset = 0;
        for marker in UNKNOWN_CHILD_MARKERS {
            let relative = xml[offset..].find(marker).unwrap_or_else(|| {
                panic!("missing or out-of-order unknown child {marker:?} in:\n{xml}")
            });
            offset += relative + marker.len();
        }
    }

    #[test]
    fn modeled_elements_preserve_unknown_child_elements_and_text() {
        let def = UdlDef::parse_strict(UNKNOWN_CHILDREN_XML)
            .unwrap()
            .remove(0);
        assert_eq!(def.keyword_class("Keywords1").as_deref(), Some("alphabeta"));
        assert_eq!(def.keyword_class("Keywords2").as_deref(), Some("gamma"));
        assert_eq!(def.keyword_class("Inner"), None);
        assert_eq!(def.operators1, vec!["+", "=>"]);
        assert_eq!(def.comment_line.as_deref(), Some("#"));
        assert_eq!(def.comment_start.as_deref(), Some("<<"));
        assert_eq!(def.comment_end.as_deref(), Some(">>"));
        assert!(!def.case_ignored);
        assert_eq!(def.styles.len(), 2);

        let xml_out = def.to_xml();
        assert_unknown_child_markers(&xml_out);
        assert!(
            xml_out.contains(
                "<Keywords name=\"Keywords1\" customKeywords=\"k1\">alpha<Nested a=\"1\">inner<Deep>text</Deep></Nested>beta</Keywords>"
            ),
            "{xml_out}"
        );
        assert!(
            xml_out.contains(
                "<WordsStyle name=\"DEFAULT\" fgColor=\"000000\" fontStyle=\"0\"><StyleNote key=\"v\">note<Sub>inner</Sub></StyleNote></WordsStyle>"
            ),
            "{xml_out}"
        );
        let reparsed = UdlDef::parse_strict(&xml_out).unwrap();
        assert_eq!(reparsed, vec![def.clone()]);

        let form = UdlVocabularyForm::from_def(&def);
        let mut unchanged = def.clone();
        form.apply_to(&mut unchanged).unwrap();
        assert_eq!(unchanged, def);

        let mut cleared = def.clone();
        cleared.set_keyword_class("Keywords2", "");
        let cleared_xml = cleared.to_xml();
        assert!(!cleared_xml.contains("name=\"Keywords2\""), "{cleared_xml}");
        assert!(!cleared_xml.contains("name=\"Inner\""), "{cleared_xml}");
        assert!(
            cleared_xml.contains("<Sorted><Second /><First /></Sorted>"),
            "unrelated class children must stay: {cleared_xml}"
        );
    }

    #[test]
    fn edit_and_rename_preserve_unknown_children() {
        let dir = temp_dir("unknown-edit");
        let udl_dir = dir.join("udl");
        std::fs::create_dir_all(&udl_dir).unwrap();
        let old_path = udl_dir.join("UnknownKids.xml");
        std::fs::write(&old_path, UNKNOWN_CHILDREN_XML).unwrap();
        let mut edited = UdlTable::load_from_dir(&dir).all()[0].clone();
        edited.name = "Renamed".to_string();
        edited.extensions = vec!["rn".to_string()];
        edited.set_keyword_class("Keywords1", "omega sigma");
        edited.set_comment_line(Some("##".to_string()));
        edited.operators1 = vec!["+".to_string()];
        edited
            .styles
            .iter_mut()
            .find(|style| style.name == "DEFAULT")
            .unwrap()
            .fg_color = Some(0x123456);

        let target = UdlTable::update_udl_in_dir(&dir, "UnknownKids", &edited).unwrap();
        assert_eq!(target, udl_dir.join("Renamed.xml"));
        assert!(!old_path.exists());
        let text = std::fs::read_to_string(&target).unwrap();
        assert_unknown_child_markers(&text);
        assert!(
            text.contains("name=\"Keywords1\" customKeywords=\"k1\">omega sigma<Nested a=\"1\">inner<Deep>text</Deep></Nested>"),
            "{text}"
        );
        assert!(
            text.contains(
                "name=\"Comments\" customComments=\"c\">00## 02&lt;&lt; 03&gt;&gt;<CommentNote attr=\"1\">line<Inner>text</Inner>&amp;more</CommentNote></Keywords>"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "<WordsStyle name=\"DEFAULT\" fgColor=\"123456\" fontStyle=\"0\"><StyleNote key=\"v\">note<Sub>inner</Sub></StyleNote></WordsStyle>"
            ),
            "{text}"
        );

        let table = UdlTable::load_from_dir(&dir);
        let reloaded = &table.all()[0];
        assert_eq!(reloaded.name, "Renamed");
        assert_eq!(
            reloaded.keyword_class("Keywords1").as_deref(),
            Some("omega sigma")
        );
        assert_eq!(reloaded.comment_line.as_deref(), Some("##"));
        assert_eq!(reloaded.operators1, vec!["+"]);
        assert_unknown_child_markers(&reloaded.to_xml());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_export_preserve_unknown_children() {
        let dir = temp_dir("unknown-import");
        let src_dir = temp_dir("unknown-import-src");
        let src = src_dir.join("unknown.xml");
        std::fs::write(&src, UNKNOWN_CHILDREN_XML).unwrap();
        let imported = UdlTable::import_udl_file_in_dir(&dir, &src).unwrap();
        assert_eq!(imported.len(), 1);
        let imported_text = std::fs::read_to_string(&imported[0].path).unwrap();
        assert_unknown_child_markers(&imported_text);

        let table = UdlTable::load_from_dir(&dir);
        let def = table.all()[0].clone();
        let exported = src_dir.join("exported.xml");
        UdlTable::export_udl(&def, &exported).unwrap();
        let exported_text = std::fs::read_to_string(&exported).unwrap();
        assert_unknown_child_markers(&exported_text);
        let reparsed = UdlDef::parse_strict(&exported_text).unwrap();
        assert_eq!(reparsed, vec![def.clone()]);

        std::fs::remove_dir_all(dir.join("udl")).unwrap();
        let reimported = UdlTable::import_udl_file_in_dir(&dir, &exported).unwrap();
        assert_eq!(reimported.len(), 1);
        let reimported_text = std::fs::read_to_string(&reimported[0].path).unwrap();
        assert_unknown_child_markers(&reimported_text);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&src_dir);
    }

    #[test]
    fn legacy_comments_keyword_preserves_unknown_children() {
        let xml = r#"<NotepadPlus><UserLang name="LegacyKids" ext="lgk">
            <Settings>
                <Global caseIgnored="no" />
                <Keywords name="Comments" legacyAttr="k">00//<LegacyNote kind="a"><Inner>text</Inner></LegacyNote> 01</Keywords>
            </Settings>
            <KeywordLists>
                <Keywords name="Keywords1">alpha</Keywords>
            </KeywordLists>
            <Styles><WordsStyle name="DEFAULT" /></Styles>
        </UserLang></NotepadPlus>"#;
        let def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert_eq!(def.comment_line.as_deref(), Some("//"));
        let xml_out = def.to_xml();
        assert!(
            xml_out.contains(
                "<Keywords name=\"Comments\" legacyAttr=\"k\">00//<LegacyNote kind=\"a\"><Inner>text</Inner></LegacyNote> 01</Keywords>"
            ),
            "{xml_out}"
        );
        assert_eq!(xml_out.matches("<LegacyNote").count(), 1, "{xml_out}");
        assert_eq!(xml_out.matches("name=\"Comments\"").count(), 1, "{xml_out}");
        let reparsed = UdlDef::parse_strict(&xml_out).unwrap().remove(0);
        assert_eq!(reparsed.comment_line.as_deref(), Some("//"));
        assert_eq!(reparsed.to_xml(), xml_out);
        assert_eq!(
            reparsed.preserved_xml.comments_children,
            def.preserved_xml.comments_children
        );
    }

    const WHITESPACE_INLINE_CHILDREN_XML: &str = r#"<NotepadPlus><UserLang name="WhitespaceKids" ext="wsk">
        <Settings><Global caseIgnored="no" /></Settings>
        <KeywordLists>
            <Keywords name="Comments">00#
<FirstNote/>01  <SecondNote/>02/* 03*/</Keywords>
            <Keywords name="Operators">
+  <OperatorNote/> =</Keywords>
            <Keywords name="Delimiters">00[
  <DelimiterNote/>01]</Keywords>
            <Keywords name="Keywords1">alpha
<NestedNote/>  beta</Keywords>
        </KeywordLists>
        <Styles><WordsStyle name="DEFAULT" /></Styles>
    </UserLang></NotepadPlus>"#;

    #[test]
    fn multiline_and_spaced_inline_children_keep_unedited_order() {
        let def = UdlDef::parse_strict(WHITESPACE_INLINE_CHILDREN_XML)
            .unwrap()
            .remove(0);
        assert_eq!(def.comment_line.as_deref(), Some("#"));
        assert_eq!(def.comment_start.as_deref(), Some("/*"));
        assert_eq!(def.comment_end.as_deref(), Some("*/"));
        assert_eq!(def.operators1, vec!["+", "="]);
        assert_eq!(
            def.keyword_class("Keywords1").as_deref(),
            Some("alpha\n  beta")
        );
        let xml_out = def.to_xml();
        for interior in [
            "00#\n<FirstNote/>01  <SecondNote/>02/* 03*/",
            "\n+  <OperatorNote/> =",
            "00[\n  <DelimiterNote/>01]",
            "alpha\n<NestedNote/>  beta",
        ] {
            assert!(
                xml_out.contains(interior),
                "missing {interior:?} in:\n{xml_out}"
            );
        }
        assert_eq!(UdlDef::parse_strict(&xml_out).unwrap(), vec![def]);
    }

    #[test]
    fn edited_inline_children_update_model_and_keep_raw_order() {
        let mut def = UdlDef::parse_strict(WHITESPACE_INLINE_CHILDREN_XML)
            .unwrap()
            .remove(0);
        def.comment_line = Some("//".to_string());
        def.operators1 = vec!["+".to_string(), "=>".to_string()];
        def.delimiters = vec![
            UdlDelimiterEntry {
                code: 0,
                raw: "{".to_string(),
            },
            UdlDelimiterEntry {
                code: 1,
                raw: "}".to_string(),
            },
        ];
        def.set_keyword_class("Keywords1", "omega sigma");
        let xml_out = def.to_xml();
        for expected in [
            "name=\"Comments\">00// 01 02/* 03*/<FirstNote/><SecondNote/></Keywords>",
            "name=\"Operators\">+ =&gt;<OperatorNote/></Keywords>",
            "name=\"Delimiters\">00{ 01}<DelimiterNote/></Keywords>",
            "name=\"Keywords1\">omega sigma<NestedNote/></Keywords>",
        ] {
            assert!(
                xml_out.contains(expected),
                "missing {expected:?} in:\n{xml_out}"
            );
        }
        let reparsed = UdlDef::parse_strict(&xml_out).unwrap().remove(0);
        assert_eq!(reparsed.comment_line.as_deref(), Some("//"));
        assert_eq!(reparsed.operators1, vec!["+", "=>"]);
        assert_eq!(reparsed.delimiters, def.delimiters);
        assert_eq!(
            reparsed.keyword_class("Keywords1").as_deref(),
            Some("omega sigma")
        );
    }

    #[test]
    fn update_main_preserves_other_definitions_and_foreign_siblings() {
        let dir = temp_dir("preserve-main");
        let main_path = dir.join("userDefineLang.xml");
        let main_xml = r#"<?xml version="1.0" encoding="UTF-8" ?>
<!-- main header -->
<NotepadPlus customRoot="keep-root">
    <UserLang name="First" ext="fst" udlVersion="2.1" customFirst="one">
        <Settings>
            <Global caseIgnored="no" customGlobal="first-g" />
        </Settings>
        <KeywordLists>
            <Keywords name="Comments">00// 01 02/* 03*/</Keywords>
            <Keywords name="Operators">+ -</Keywords>
            <Keywords name="Keywords1">one</Keywords>
        </KeywordLists>
        <Styles>
            <WordsStyle name="DEFAULT" fgColor="000000" bgColor="FFFFFF" fontStyle="0" colorStyle="1" />
        </Styles>
    </UserLang>
    <!-- between defs -->
    <UserLang name="Second" ext="snd" udlVersion="2.1" customSecond="two">
        <Settings>
            <Global caseIgnored="yes" />
        </Settings>
        <KeywordLists>
            <Keywords name="Comments">00; 04--&gt;</Keywords>
            <Keywords name="Delimiters">00[ 01]</Keywords>
            <Keywords name="Keywords1">two</Keywords>
        </KeywordLists>
        <Styles>
            <WordsStyle name="DEFAULT" fgColor="111111" bgColor="FFFFFF" fontStyle="0" />
        </Styles>
    </UserLang>
    <LexerType name="rust" desc="Rust">
        <WordsStyle name="DEFAULT" />
    </LexerType>
</NotepadPlus>
"#;
        std::fs::write(&main_path, main_xml).unwrap();
        let mut edited = UdlTable::load_from_dir(&dir)
            .all()
            .iter()
            .find(|d| d.name == "First")
            .unwrap()
            .clone();
        edited.extensions = vec!["fst".to_string(), "fst2".to_string()];
        edited.set_keyword_class("Keywords1", "updated");
        edited.comment_line = Some("//!".to_string());

        let saved = UdlTable::update_udl_in_dir(&dir, "First", &edited).unwrap();
        assert_eq!(saved, main_path);
        let text = std::fs::read_to_string(&main_path).unwrap();
        for marker in [
            "<!-- main header -->",
            "customRoot=\"keep-root\"",
            "customFirst=\"one\"",
            "customGlobal=\"first-g\"",
            "name=\"Operators\">+ -</Keywords>",
            "colorStyle=\"1\"",
            "<!-- between defs -->",
            "customSecond=\"two\"",
            "name=\"Comments\">00; 04--&gt;</Keywords>",
            "name=\"Delimiters\">00[ 01]</Keywords>",
            ">two</Keywords>",
            "<LexerType name=\"rust\" desc=\"Rust\">",
            "<WordsStyle name=\"DEFAULT\" />",
        ] {
            assert!(
                text.contains(marker),
                "missing marker {marker:?} in:\n{text}"
            );
        }
        assert!(text.contains("ext=\"fst fst2\""));
        assert!(text.contains(">updated</Keywords>"));
        assert!(text.contains("00//! 01 02/* 03*/"));

        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 2);
        let first = table.all().iter().find(|d| d.name == "First").unwrap();
        assert_eq!(first.keyword_class("Keywords1").as_deref(), Some("updated"));
        let second = table.all().iter().find(|d| d.name == "Second").unwrap();
        assert_eq!(second.keyword_class("Keywords1").as_deref(), Some("two"));
        assert_eq!(second.comment_line.as_deref(), Some(";"));

        assert_eq!(UdlTable::delete_udl_in_dir(&dir, "Second").unwrap(), 1);
        let after_delete = std::fs::read_to_string(&main_path).unwrap();
        assert!(after_delete.contains("customRoot=\"keep-root\""));
        assert!(after_delete.contains("<!-- between defs -->"));
        assert!(after_delete.contains("<LexerType name=\"rust\" desc=\"Rust\">"));
        assert!(after_delete.contains("customFirst=\"one\""));
        assert!(after_delete.contains(">updated</Keywords>"));
        assert!(!after_delete.contains("customSecond=\"two\""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rename_preserves_unmodeled_xml_and_file_metadata() {
        let dir = temp_dir("preserve-rename");
        let udl_dir = dir.join("udl");
        std::fs::create_dir_all(&udl_dir).unwrap();
        let old_path = udl_dir.join("Old.xml");
        let xml = r#"<?xml version="1.0" encoding="UTF-8" ?>
<!-- rename header -->
<NotepadPlus customRoot="rename-root">
    <UserLang name="Old" ext="old" darkModeTheme="yes" customLang="lang">
        <Settings>
            <Global caseIgnored="yes" allowFoldOfComments="yes" />
        </Settings>
        <KeywordLists>
            <Keywords name="Comments">00# 01</Keywords>
            <Keywords name="Operators">+</Keywords>
            <Keywords name="Keywords1">old</Keywords>
        </KeywordLists>
        <Styles>
            <WordsStyle name="DEFAULT" colorStyle="1" />
        </Styles>
    </UserLang>
</NotepadPlus>
"#;
        std::fs::write(&old_path, xml).unwrap();
        let mut renamed = UdlTable::load_from_dir(&dir)
            .all()
            .iter()
            .find(|d| d.name == "Old")
            .unwrap()
            .clone();
        renamed.name = "New Name".to_string();
        renamed.extensions = vec!["new".to_string()];
        renamed.set_keyword_class("Keywords1", "new words");
        let target = UdlTable::update_udl_in_dir(&dir, "Old", &renamed).unwrap();
        assert_eq!(target, udl_dir.join("New_Name.xml"));
        assert!(!old_path.exists());
        let text = std::fs::read_to_string(&target).unwrap();
        for marker in [
            "<!-- rename header -->",
            "customRoot=\"rename-root\"",
            "name=\"New Name\" ext=\"new\"",
            "darkModeTheme=\"yes\"",
            "customLang=\"lang\"",
            "allowFoldOfComments=\"yes\"",
            "name=\"Comments\">00# 01</Keywords>",
            "name=\"Operators\">+</Keywords>",
            "colorStyle=\"1\"",
            ">new words</Keywords>",
        ] {
            assert!(
                text.contains(marker),
                "missing marker {marker:?} in:\n{text}"
            );
        }
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 1);
        assert_eq!(table.all()[0].name, "New Name");
        assert_eq!(
            table.all()[0].keyword_class("Keywords1").as_deref(),
            Some("new words")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_settings_comments_parse_and_normalize_to_keyword_lists() {
        let dir = temp_dir("legacy-comments");
        let main_path = dir.join("userDefineLang.xml");
        let xml = r#"<NotepadPlus>
    <UserLang name="Legacy" ext="lgc" udlVersion="2.1">
        <Settings>
            <Global caseIgnored="no" />
            <Keywords name="Comments" legacyAttr="k">00# 02/* 03*/</Keywords>
        </Settings>
        <KeywordLists>
            <Keywords name="Keywords1">foo bar</Keywords>
        </KeywordLists>
        <Styles>
            <WordsStyle name="DEFAULT" />
        </Styles>
    </UserLang>
</NotepadPlus>
"#;
        std::fs::write(&main_path, xml).unwrap();
        let loaded = UdlTable::load_from_dir(&dir);
        let def = loaded
            .all()
            .iter()
            .find(|d| d.name == "Legacy")
            .unwrap()
            .clone();
        assert_eq!(def.comment_line.as_deref(), Some("#"));
        assert_eq!(def.comment_start.as_deref(), Some("/*"));
        assert_eq!(def.comment_end.as_deref(), Some("*/"));

        let mut edited = def.clone();
        edited.comment_line = Some("//".to_string());
        UdlTable::update_udl_in_dir(&dir, "Legacy", &edited).unwrap();
        let saved = std::fs::read_to_string(&main_path).unwrap();
        assert_eq!(
            saved.matches("<Keywords name=\"Comments\"").count(),
            1,
            "legacy Comments must be emitted once:\n{saved}"
        );
        let settings_start = saved.find("<Settings").unwrap();
        let settings_end = saved.find("</Settings>").unwrap();
        assert!(
            !saved[settings_start..settings_end].contains("Comments"),
            "legacy Comments must be removed from Settings:\n{saved}"
        );
        assert!(
            saved
                .contains("<Keywords name=\"Comments\" legacyAttr=\"k\">00// 02/* 03*/</Keywords>"),
            "{saved}"
        );
        let reloaded = UdlTable::load_from_dir(&dir);
        let got = reloaded.all().iter().find(|d| d.name == "Legacy").unwrap();
        assert_eq!(got.comment_line.as_deref(), Some("//"));
        assert_eq!(got.comment_start.as_deref(), Some("/*"));
        assert_eq!(got.comment_end.as_deref(), Some("*/"));
        assert_eq!(got.keyword_class("Keywords1").as_deref(), Some("foo bar"));
        let _ = std::fs::remove_dir_all(&dir);

        // A definition with only the legacy layout still normalizes.
        let legacy_only = r#"<NotepadPlus>
    <UserLang name="LegacyOnly" ext="lgo">
        <Settings>
            <Global caseIgnored="no" />
            <Keywords name="Comments">00; 01</Keywords>
        </Settings>
    </UserLang>
</NotepadPlus>"#;
        let def = UdlDef::parse_strict(legacy_only).unwrap().remove(0);
        assert_eq!(def.comment_line.as_deref(), Some(";"));
        let serialized = def.to_xml();
        assert_eq!(serialized.matches("name=\"Comments\"").count(), 1);
        assert!(serialized.contains("00; 01"));
        assert!(
            !serialized
                [serialized.find("<Settings").unwrap()..serialized.find("</Settings>").unwrap()]
                .contains("Keywords")
        );
        let reparsed = UdlDef::parse_strict(&serialized).unwrap().remove(0);
        assert_eq!(reparsed.comment_line.as_deref(), Some(";"));
        assert_eq!(reparsed.to_xml(), serialized);
    }

    #[test]
    fn canonical_comments_in_first_definition_does_not_hide_second_legacy_comments() {
        let xml = r#"<NotepadPlus>
    <UserLang name="Canonical" ext="can" udlVersion="2.1">
        <Settings><Global caseIgnored="no" /></Settings>
        <KeywordLists>
            <Keywords name="Comments">00// 01 02/* 03*/</Keywords>
            <Keywords name="Keywords1">one</Keywords>
        </KeywordLists>
        <Styles />
    </UserLang>
    <UserLang name="LegacySecond" ext="lg2" udlVersion="2.1">
        <Settings>
            <Global caseIgnored="no" />
            <Keywords name="Comments" legacyAttr="k">00# 02&lt;# 03#&gt;</Keywords>
        </Settings>
        <KeywordLists>
            <Keywords name="Keywords1">two</Keywords>
        </KeywordLists>
        <Styles />
    </UserLang>
</NotepadPlus>"#;
        let defs = UdlDef::parse_strict(xml).unwrap();
        assert_eq!(defs.len(), 2);
        assert_eq!(defs[0].comment_line.as_deref(), Some("//"));
        assert_eq!(defs[1].comment_line.as_deref(), Some("#"));
        assert_eq!(defs[1].comment_start.as_deref(), Some("<#"));
        assert_eq!(defs[1].comment_end.as_deref(), Some("#>"));
        let saved = defs_to_xml(&defs);
        assert!(saved.contains("legacyAttr=\"k\""), "{saved}");
        assert_eq!(
            saved.matches("<Keywords name=\"Comments\"").count(),
            2,
            "{saved}"
        );
        let reparsed = UdlDef::parse_strict(&saved).unwrap();
        assert_eq!(reparsed[0].comment_line.as_deref(), Some("//"));
        assert_eq!(reparsed[1].comment_line.as_deref(), Some("#"));
        assert_eq!(reparsed[1].comment_start.as_deref(), Some("<#"));
        assert_eq!(reparsed[1].comment_end.as_deref(), Some("#>"));
    }

    #[test]
    fn cleared_comment_markers_are_omitted_and_raw_markers_survive() {
        let xml = r#"<NotepadPlus>
    <UserLang name="Cleared" ext="clr">
        <KeywordLists>
            <Keywords name="Comments">00# 00## 02/* 02&lt;!-- 03*/ 03--&gt; 01 04--&gt;</Keywords>
        </KeywordLists>
    </UserLang>
</NotepadPlus>"#;
        let mut def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert_eq!(def.comment_line.as_deref(), Some("#"));
        assert_eq!(def.comment_start.as_deref(), Some("/*"));
        assert_eq!(def.comment_end.as_deref(), Some("*/"));

        def.comment_line = None;
        def.comment_start = None;
        def.comment_end = None;
        let serialized = def.to_xml();
        let start = serialized.find("<Keywords name=\"Comments\"").unwrap();
        let end = serialized[start..].find("</Keywords>").unwrap() + start;
        let comments = &serialized[start..end];
        assert!(comments.ends_with(">01 04--&gt;"), "{comments}");
        assert!(!comments.contains("00"), "{comments}");
        assert!(!comments.contains("02"), "{comments}");
        assert!(!comments.contains("03"), "{comments}");

        let reparsed = UdlDef::parse_strict(&serialized).unwrap().remove(0);
        assert_eq!(reparsed.comment_line, None);
        assert_eq!(reparsed.comment_start, None);
        assert_eq!(reparsed.comment_end, None);
        assert_eq!(reparsed.to_xml(), serialized);
    }

    #[test]
    fn repeated_comment_markers_roundtrip_and_edit_first_only() {
        let xml = r#"<NotepadPlus>
    <UserLang name="Markers" ext="mrk">
        <Settings>
            <Global caseIgnored="no" />
        </Settings>
        <KeywordLists>
            <Keywords name="Comments">00# 00## 00### 02/* 02&lt;!-- 03*/ 03--&gt;</Keywords>
        </KeywordLists>
        <Styles />
    </UserLang>
</NotepadPlus>"#;
        let mut def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert_eq!(def.comment_line.as_deref(), Some("#"));
        assert_eq!(def.comment_start.as_deref(), Some("/*"));
        assert_eq!(def.comment_end.as_deref(), Some("*/"));
        let serialized = def.to_xml();
        assert!(
            serialized.contains("00# 00## 00### 02/* 02&lt;!-- 03*/ 03--&gt;"),
            "{serialized}"
        );
        assert!(!serialized.contains("00### 00###"));
        let reparsed = UdlDef::parse_strict(&serialized).unwrap();
        assert_eq!(reparsed, vec![def.clone()]);

        def.comment_line = Some("//".to_string());
        def.comment_start = Some("<#".to_string());
        def.comment_end = Some("#>".to_string());
        let edited = def.to_xml();
        assert!(
            edited.contains("00// 00## 00### 02&lt;# 02&lt;!-- 03#&gt; 03--&gt;"),
            "{edited}"
        );
        let reparsed = UdlDef::parse_strict(&edited).unwrap();
        assert_eq!(reparsed[0].comment_line.as_deref(), Some("//"));
        assert_eq!(reparsed[0].to_xml(), edited);
    }

    #[test]
    fn unresolved_entity_references_survive_roundtrip() {
        let xml = r#"<NotepadPlus>
    <UserLang name="Entities" ext="ent" customLang="&foo;">
        <Settings>
            <Global caseIgnored="no" />
        </Settings>
        <KeywordLists>
            <Keywords name="Comments">00&amp; 02&lt;&lt; 03&gt;&gt;</Keywords>
            <Keywords name="Keywords1">a &foo; b &amp; c</Keywords>
            <Keywords name="Keywords2" customKeywords="&bar;">x</Keywords>
        </KeywordLists>
        <Styles />
    </UserLang>
</NotepadPlus>"#;
        let def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert_eq!(def.comment_line.as_deref(), Some("&"));
        let keywords = def.keyword_class("Keywords1").unwrap();
        assert_eq!(keywords, "a &foo; b & c");
        let serialized = def.to_xml();
        assert!(serialized.contains("a &foo; b &amp; c"), "{serialized}");
        assert!(!serialized.contains("&amp;foo;"), "{serialized}");
        assert!(serialized.contains("customLang=\"&foo;\""), "{serialized}");
        assert!(
            serialized.contains("customKeywords=\"&bar;\""),
            "{serialized}"
        );
        let reparsed = UdlDef::parse_strict(&serialized).unwrap();
        assert_eq!(reparsed, vec![def]);
    }

    #[test]
    fn entity_markers_do_not_collide_with_pua_text_or_numeric_refs() {
        let exploit = r#"<NotepadPlus>
    <UserLang name="X" ext="x">
        <KeywordLists>
            <Keywords name="Keywords1">&#xE000;quot;&lt;UserLang name="X" ext="x"/&gt;&#xE001;</Keywords>
        </KeywordLists>
    </UserLang>
</NotepadPlus>"#;
        let def = UdlDef::parse_strict(exploit).unwrap().remove(0);
        let words = def.keyword_class("Keywords1").unwrap();
        assert!(!words.contains(&encode_entity_ref("quot")), "{words:?}");
        let xml = def.to_xml();
        assert!(!xml.contains("&quot;<UserLang"), "{xml}");
        assert!(
            xml.contains("&lt;UserLang name=&quot;X&quot; ext=&quot;x&quot;/&gt;"),
            "{xml}"
        );
        assert_eq!(UdlDef::parse(&xml).len(), 1);
        let reparsed = UdlDef::parse_strict(&xml).unwrap().remove(0);
        assert_eq!(
            reparsed.keyword_class("Keywords1"),
            def.keyword_class("Keywords1")
        );
        assert_eq!(reparsed.to_xml(), xml);

        // Literal PUA marker characters in the source stay literal text and
        // are never interpreted as an unresolved entity reference.
        let literal = "<NotepadPlus><UserLang name=\"P\" ext=\"p\"><KeywordLists><Keywords name=\"Keywords1\">\u{E000}quot;\u{E001}</Keywords></KeywordLists></UserLang></NotepadPlus>";
        let def = UdlDef::parse_strict(literal).unwrap().remove(0);
        let xml = def.to_xml();
        assert!(xml.contains("\u{E000}quot;\u{E001}"), "{xml}");
        assert!(!xml.contains("&quot;"), "{xml}");
        let reparsed = UdlDef::parse_strict(&xml).unwrap().remove(0);
        assert_eq!(
            reparsed.keyword_class("Keywords1"),
            def.keyword_class("Keywords1")
        );
        assert_eq!(reparsed.to_xml(), xml);

        // Numeric references that decode to PUA characters are literal PUA
        // text too.
        let numeric = "<NotepadPlus><UserLang name=\"N\" ext=\"n\"><KeywordLists><Keywords name=\"Keywords1\">&#xE000;x&#xE001;</Keywords></KeywordLists></UserLang></NotepadPlus>";
        let def = UdlDef::parse_strict(numeric).unwrap().remove(0);
        let xml = def.to_xml();
        assert!(xml.contains("\u{E000}x\u{E001}"), "{xml}");
        let reparsed = UdlDef::parse_strict(&xml).unwrap().remove(0);
        assert_eq!(
            reparsed.keyword_class("Keywords1"),
            def.keyword_class("Keywords1")
        );
        assert_eq!(reparsed.to_xml(), xml);

        // Predefined entities still resolve and re-escape normally.
        let amp = "<NotepadPlus><UserLang name=\"A\" ext=\"a\"><KeywordLists><Keywords name=\"Keywords1\">a &amp; b &lt; c</Keywords></KeywordLists></UserLang></NotepadPlus>";
        let def = UdlDef::parse_strict(amp).unwrap().remove(0);
        assert_eq!(def.keyword_class("Keywords1").as_deref(), Some("a & b < c"));
        assert!(def.to_xml().contains("a &amp; b &lt; c"));
    }

    #[test]
    fn setter_and_form_roundtrip_unresolved_refs_and_literal_pua() {
        let pua_open = '\u{E000}';
        let pua_close = '\u{E001}';
        let literal_pua = format!("lit{pua_open}foo{pua_close}");
        let xml = format!(
            "<NotepadPlus><UserLang name=\"Ent\" ext=\"ent\">\
             <Settings><Global caseIgnored=\"no\" /></Settings>\
             <KeywordLists>\
             <Keywords name=\"Comments\">00&foo; 01 02/* 03*/</Keywords>\
             <Keywords name=\"Keywords1\">a &foo; b</Keywords>\
             <Keywords name=\"Keywords2\">x {literal_pua} y</Keywords>\
             <Keywords name=\"Keywords3\">a &amp;bar; b</Keywords>\
             <Keywords name=\"Operators1\">&foo; +</Keywords>\
             <Keywords name=\"Delimiters\">00&foo; 01\\ 02&bar;</Keywords>\
             </KeywordLists></UserLang></NotepadPlus>"
        );
        let mut def = UdlDef::parse_strict(&xml).unwrap().remove(0);
        let serialized_before = def.to_xml();
        assert!(serialized_before.contains(">a &foo; b</Keywords>"));
        assert!(serialized_before.contains(&literal_pua));
        assert!(serialized_before.contains(">a &amp;bar; b</Keywords>"));
        assert!(
            !serialized_before.contains('\u{E002}'),
            "{serialized_before}"
        );

        assert_eq!(def.comment_line().as_deref(), Some("&foo;"));
        assert_eq!(def.keyword_class("Keywords1").as_deref(), Some("a &foo; b"));
        assert_eq!(
            def.keyword_class("Keywords2").as_deref(),
            Some(format!("x {literal_pua} y").as_str())
        );
        assert_eq!(
            def.keyword_class("Keywords3").as_deref(),
            Some("a &amp;bar; b")
        );
        assert_eq!(def.operators1(), vec!["&foo;", "+"]);
        let specs = def.delimiter_specs();
        assert_eq!(specs[0].open, vec!["&foo;"]);
        assert_eq!(specs[0].escape, vec!["\\"]);
        assert_eq!(specs[0].close, vec!["&bar;"]);

        // Repeating unchanged values through the setters preserves both
        // unresolved entity references and literal PUA characters.
        let mut unchanged = def.clone();
        let keywords1 = unchanged.keyword_class("Keywords1").unwrap();
        unchanged.set_keyword_class("Keywords1", &keywords1);
        let keywords2 = unchanged.keyword_class("Keywords2").unwrap();
        unchanged.set_keyword_class("Keywords2", &keywords2);
        let line = unchanged.comment_line();
        unchanged.set_comment_line(line);
        assert_eq!(unchanged.to_xml(), serialized_before);

        // The vocabulary form is symmetric too: unchanged values keep the raw
        // model representation and changed values encode both kinds.
        let form = UdlVocabularyForm::from_def(&def);
        assert_eq!(form.keywords2, format!("x {literal_pua} y"));
        assert_eq!(form.keywords3, "a &amp;bar; b");
        assert_eq!(form.operators1, "&foo; +");
        assert_eq!(form.delimiters, "1: \"&foo;\" | \\ | \"&bar;\"");
        let mut unchanged_form = def.clone();
        form.apply_to(&mut unchanged_form).unwrap();
        assert_eq!(unchanged_form, def);
        assert_eq!(unchanged_form.to_xml(), serialized_before);

        // Changed keyword/comment fields keep `&bar;` as an unresolved
        // reference and keep literal PUA as literal PUA.
        let changed_keywords = format!("x &bar; y {literal_pua}");
        def.set_keyword_class("Keywords1", &changed_keywords);
        def.set_comment_line(Some("&baz;".to_string()));
        let changed_xml = def.to_xml();
        assert!(
            changed_xml.contains(&format!(">x &bar; y {literal_pua}</Keywords>")),
            "{changed_xml}"
        );
        assert!(changed_xml.contains("00&baz;"), "{changed_xml}");
        assert!(!changed_xml.contains('\u{E002}'), "{changed_xml}");
        let reparsed = UdlDef::parse_strict(&changed_xml).unwrap().remove(0);
        assert_eq!(reparsed.comment_line().as_deref(), Some("&baz;"));
        assert_eq!(
            reparsed.keyword_class("Keywords1").as_deref(),
            Some(changed_keywords.as_str())
        );

        let mut changed_form = UdlVocabularyForm::from_def(&def);
        changed_form.keywords2 = format!("omega &qux; {literal_pua}");
        changed_form.operators1 = "&op; -".to_string();
        changed_form.delimiters = "1: \"&cur;\" | \\ | \"&end;\"".to_string();
        changed_form.apply_to(&mut def).unwrap();
        let changed_form_xml = def.to_xml();
        assert!(
            changed_form_xml.contains(&format!(">omega &qux; {literal_pua}</Keywords>")),
            "{changed_form_xml}"
        );
        assert!(
            changed_form_xml.contains("name=\"Operators1\">&op; -</Keywords>"),
            "{changed_form_xml}"
        );
        assert!(
            changed_form_xml.contains("00&cur; 01\\ 02&end;"),
            "{changed_form_xml}"
        );
        assert!(
            changed_form_xml.contains(">a &amp;bar; b</Keywords>"),
            "{changed_form_xml}"
        );
        assert!(!changed_form_xml.contains('\u{E002}'), "{changed_form_xml}");
        let reparsed = UdlDef::parse_strict(&changed_form_xml).unwrap().remove(0);
        assert_eq!(
            reparsed.keyword_class("Keywords2").as_deref(),
            Some(format!("omega &qux; {literal_pua}").as_str())
        );
        assert_eq!(reparsed.operators1(), vec!["&op;", "-"]);
        let specs = reparsed.delimiter_specs();
        assert_eq!(specs[0].open, vec!["&cur;"]);
        assert_eq!(specs[0].close, vec!["&end;"]);
    }

    #[test]
    fn numeric_character_references_must_be_xml_1_0_chars() {
        for bad in ["&#0;", "&#1;", "&#x1F;", "&#xD800;", "&#x110000;"] {
            let xml = format!(
                "<NotepadPlus><UserLang name=\"B\" ext=\"b\"><KeywordLists><Keywords name=\"Keywords1\">{bad}</Keywords></KeywordLists></UserLang></NotepadPlus>"
            );
            assert!(
                matches!(UdlDef::parse_strict(&xml), Err(UdlError::InvalidXml(_))),
                "strict must reject {bad}"
            );
            for def in UdlDef::parse(&xml) {
                let out = def.to_xml();
                assert!(
                    out.chars().all(is_xml_char),
                    "lenient output for {bad} contains forbidden characters: {out:?}"
                );
            }
        }
        let attr_bad = "<NotepadPlus><UserLang name=\"&#1;\" ext=\"b\"/></NotepadPlus>";
        assert!(matches!(
            UdlDef::parse_strict(attr_bad),
            Err(UdlError::InvalidXml(_))
        ));

        let good = "<NotepadPlus><UserLang name=\"T\" ext=\"t\"><KeywordLists><Keywords name=\"Keywords1\">a&#9;b</Keywords></KeywordLists></UserLang></NotepadPlus>";
        let def = UdlDef::parse_strict(good).unwrap().remove(0);
        assert_eq!(def.keyword_class("Keywords1").as_deref(), Some("a\tb"));

        let mut def = UdlDef::parse_strict(good).unwrap().remove(0);
        def.name = "bad\u{1}name".to_string();
        let xml = def.to_xml();
        assert!(xml.chars().all(is_xml_char), "{xml:?}");
        assert!(xml.contains("name=\"badname\""), "{xml}");
    }

    #[test]
    fn parse_strict_rejects_bad_references_and_doctype() {
        let wrap = |body: &str| {
            format!(
                "<NotepadPlus><UserLang name=\"X\" ext=\"x\"><KeywordLists><Keywords name=\"Keywords1\">{body}</Keywords></KeywordLists></UserLang></NotepadPlus>"
            )
        };
        for bad in [
            "&#xZZ;",
            "&#;",
            "&#x;",
            "&#X41;",
            "&foo bar;",
            "&1bad;",
            "&123;",
        ] {
            let xml = wrap(bad);
            assert!(
                matches!(UdlDef::parse_strict(&xml), Err(UdlError::InvalidXml(_))),
                "strict must reject {bad}"
            );
        }
        let attr_bad =
            "<NotepadPlus><UserLang name=\"X\" ext=\"x\" custom=\"&bad name;\"/></NotepadPlus>";
        assert!(matches!(
            UdlDef::parse_strict(attr_bad),
            Err(UdlError::InvalidXml(_))
        ));
        let doctype = "<!DOCTYPE NotepadPlus [<!ENTITY foo \"bar\">]><NotepadPlus><UserLang name=\"X\" ext=\"x\"/></NotepadPlus>";
        assert!(matches!(
            UdlDef::parse_strict(doctype),
            Err(UdlError::InvalidXml(_))
        ));
        assert_eq!(UdlDef::parse(doctype).len(), 1);

        let good = wrap("a &foo; &amp; &#x41;");
        let def = UdlDef::parse_strict(&good).unwrap().remove(0);
        let words = def.keyword_class("Keywords1").unwrap();
        assert_eq!(words, "a &foo; & A");
    }

    #[test]
    fn parse_strict_rejects_control_chars_in_tag_and_attribute_names() {
        for bad in [
            "<NotepadPlus><Bad\u{1}/></NotepadPlus>".to_string(),
            "<NotepadPlus><Bad\u{1}></Bad\u{1}></NotepadPlus>".to_string(),
            "<NotepadPlus><UserLang name=\"X\" ext=\"x\" bad\u{1}=\"x\" /></NotepadPlus>"
                .to_string(),
            "<NotepadPlus><UserLang name=\"X\" ext=\"x\"></UserLang\u{1}></NotepadPlus>"
                .to_string(),
            "<NotepadPlus><UserLang name=\"X\" ext=\"x\" /></NotepadPlus\u{1}>".to_string(),
        ] {
            assert!(
                matches!(UdlDef::parse_strict(&bad), Err(UdlError::InvalidXml(_))),
                "strict must reject forbidden control character in tag: {bad:?}"
            );
        }
        let good = "<NotepadPlus><UserLang name=\"X\" ext=\"x\" /></NotepadPlus>";
        assert!(matches!(
            UdlDef::parse_strict(good),
            Ok(defs) if defs.len() == 1
        ));
    }

    #[test]
    fn parse_strict_rejects_outside_text_and_invalid_attributes() {
        let body = "<NotepadPlus><UserLang name=\"X\" ext=\"x\" /></NotepadPlus>";
        for bad in [
            format!("junk{body}"),
            format!("{body}junk"),
            format!("<!---->junk{body}"),
            "<NotepadPlus dup=\"1\" dup=\"2\"><UserLang name=\"X\" ext=\"x\" /></NotepadPlus>"
                .to_string(),
            "<NotepadPlus><UserLang name=X ext=\"x\" /></NotepadPlus>".to_string(),
            "<NotepadPlus><UserLang name=\"X\" ext /></NotepadPlus>".to_string(),
        ] {
            assert!(
                matches!(UdlDef::parse_strict(&bad), Err(UdlError::InvalidXml(_))),
                "expected InvalidXml for {bad:?}"
            );
        }
        // Whitespace and leading/trailing comments stay valid.
        let good = format!("\n  <!-- header -->\n{body}\n<!-- footer -->\n");
        assert!(matches!(UdlDef::parse_strict(&good), Ok(defs) if defs.len() == 1));
    }

    #[test]
    fn parse_strict_rejects_forbidden_chars_in_comments_pis_and_declarations() {
        let body = "<NotepadPlus><UserLang name=\"X\" ext=\"x\" /></NotepadPlus>";
        for bad in [
            format!("<!-- bad\u{1} -->{body}"),
            format!("{body}<!-- bad\u{1} -->"),
            "<NotepadPlus><!-- bad\u{1} --><UserLang name=\"X\" ext=\"x\" /></NotepadPlus>"
                .to_string(),
            format!("<?pi bad\u{1}?>{body}"),
            format!("<?xml version=\"1.0\" encoding=\"UTF\u{1}8\"?>{body}"),
            "<NotepadPlus><Unknown><!-- bad\u{1} --></Unknown><UserLang name=\"X\" ext=\"x\" /></NotepadPlus>"
                .to_string(),
        ] {
            assert!(
                matches!(UdlDef::parse_strict(&bad), Err(UdlError::InvalidXml(_))),
                "strict must reject forbidden control character in {bad:?}"
            );
        }
        let good = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<?pi ok?>\n<!-- header -->\n{body}\n<!-- footer -->\n"
        );
        assert!(matches!(UdlDef::parse_strict(&good), Ok(defs) if defs.len() == 1));
    }

    #[test]
    fn pua_keywords_and_comments_roundtrip_and_decode_for_public_access() {
        let pua = "\u{E000}";
        let escaped_marker = format!("{ENTITY_REF_ESCAPE}{pua}");
        let xml = format!(
            "<NotepadPlus><UserLang name=\"Pua\" ext=\"pua\"><Settings><Global caseIgnored=\"no\" /></Settings><KeywordLists><Keywords name=\"Comments\">00{pua} 01 02/* 03*/</Keywords><Keywords name=\"Keywords1\">alpha beta</Keywords><Keywords name=\"Keywords2\" customKeywords=\"keep\"></Keywords></KeywordLists><Styles><WordsStyle name=\"DEFAULT\" /></Styles></UserLang></NotepadPlus>"
        );
        let mut def = UdlDef::parse_strict(&xml).unwrap().remove(0);
        assert!(
            def.comment_line
                .as_deref()
                .is_some_and(|line| line.contains(&escaped_marker)),
            "model comment should keep the escape marker: {:?}",
            def.comment_line
        );
        assert!(
            def.keywords
                .iter()
                .find(|(name, _)| name == "Keywords2")
                .is_some_and(|(_, words)| words.is_empty())
        );
        assert!(
            def.keywords
                .iter()
                .find(|(name, _)| name == "Keywords2")
                .is_some()
        );

        // Public accessors expose the real PUA characters rather than model
        // escape prefixes.
        assert_eq!(def.comment_line(), Some(pua.to_string()));
        assert_eq!(def.keyword_class("Keywords2"), Some(String::new()));

        let mut form = UdlVocabularyForm::from_def(&def);
        assert_eq!(form.keywords2, "");
        form.keywords2 = format!("beta {pua}kw");
        form.apply_to(&mut def).unwrap();
        assert_eq!(
            def.keyword_class("Keywords2"),
            Some(format!("beta {pua}kw"))
        );
        assert!(
            def.keywords
                .iter()
                .any(|(name, words)| { name == "Keywords2" && words.contains(&escaped_marker) })
        );
        assert!(def.to_xml().contains(&format!(
            "<Keywords name=\"Keywords2\" customKeywords=\"keep\">beta {pua}kw</Keywords>"
        )));

        // Writing a literal escape-prefix character re-escapes it in the
        // model and restores it on read.
        let marker_char = "\u{E002}";
        def.set_keyword_class("Keywords1", &format!("gamma {marker_char}delta"));
        def.set_comment_line(Some(format!("{pua}!")));
        assert!(
            def.comment_line
                .as_deref()
                .is_some_and(|line| line.contains(&escaped_marker))
        );
        let saved = def.to_xml();
        assert!(
            saved.contains(&format!(
                "<Keywords name=\"Keywords1\">gamma {marker_char}delta</Keywords>"
            )),
            "{saved}"
        );
        assert!(!saved.contains(&format!("{ENTITY_REF_ESCAPE}{pua}")));
        assert!(saved.contains(&format!("00{pua}!")));

        let reparsed = UdlDef::parse_strict(&saved).unwrap().remove(0);
        assert_eq!(reparsed.comment_line(), Some(format!("{pua}!")));
        assert_eq!(
            reparsed.keyword_class("Keywords1"),
            Some(format!("gamma {marker_char}delta"))
        );
        assert_eq!(
            reparsed.keyword_class("Keywords2"),
            Some(format!("beta {pua}kw"))
        );
        assert_eq!(reparsed.to_xml(), saved);
    }

    #[test]
    fn export_writes_chosen_destination_and_validates_destination() {
        let dir = temp_dir("export-path");
        let mut def = UdlDef::parse(SAMPLE)[0].clone();
        def.name = "../../Traversal Name".to_string();
        let default_name = UdlTable::export_file_name(&def.name);
        assert_eq!(
            Path::new(&default_name).components().count(),
            1,
            "default export name must be a single safe component: {default_name}"
        );
        assert!(!default_name.contains('/') && !default_name.contains('\\'));
        let out_dir = dir.join("chosen");
        std::fs::create_dir_all(&out_dir).unwrap();
        let dest = out_dir.join("custom.xml");
        UdlTable::export_udl(&def, &dest).unwrap();
        assert!(dest.exists());
        let exported = UdlDef::parse_strict(&std::fs::read_to_string(&dest).unwrap()).unwrap();
        assert_eq!(exported[0].name, def.name);
        assert!(!dir.join("udl").exists());
        assert!(matches!(
            UdlTable::export_udl(&def, Path::new("")),
            Err(UdlError::Io(_))
        ));
        assert!(matches!(
            UdlTable::export_udl(&def, Path::new("..")),
            Err(UdlError::Io(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clearing_keyword_class_removes_orphaned_element_and_attributes() {
        let xml = r#"<NotepadPlus>
    <UserLang name="Cleared" ext="clr">
        <KeywordLists>
            <Keywords name="Comments">00#</Keywords>
            <Keywords name="Keywords1" customKeywords="keep">one</Keywords>
            <Keywords name="Keywords2" customKeywords="two">two</Keywords>
        </KeywordLists>
    </UserLang>
</NotepadPlus>"#;
        let mut def = UdlDef::parse_strict(xml).unwrap().remove(0);
        def.set_keyword_class("Keywords1", "   ");
        assert_eq!(def.keyword_class("Keywords1"), None);
        assert_eq!(def.keyword_class("Keywords2").as_deref(), Some("two"));
        let serialized = def.to_xml();
        assert!(!serialized.contains("name=\"Keywords1\""), "{serialized}");
        assert!(!serialized.contains("keep"), "{serialized}");
        assert!(serialized.contains("name=\"Keywords2\" customKeywords=\"two\">two</Keywords>"));
        let reparsed = UdlDef::parse_strict(&serialized).unwrap().remove(0);
        assert_eq!(reparsed.keyword_class("Keywords1"), None);
        assert_eq!(reparsed.keyword_class("Keywords2").as_deref(), Some("two"));
    }

    #[test]
    fn entities_and_cdata_survive_roundtrip() {
        let xml = r#"<NotepadPlus>
    <UserLang name="Entities" ext="ent">
        <Settings>
            <Global caseIgnored="no" />
        </Settings>
        <KeywordLists>
            <Keywords name="Comments">00// 02&lt;&lt; 03&gt;&gt;</Keywords>
            <Keywords name="Keywords1">a &lt; b &amp; c</Keywords>
            <Keywords name="Keywords2"><![CDATA[x < y & z]]></Keywords>
        </KeywordLists>
        <Styles>
            <WordsStyle name="DEFAULT" />
        </Styles>
    </UserLang>
</NotepadPlus>"#;
        let def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert_eq!(def.comment_start.as_deref(), Some("<<"));
        assert_eq!(def.comment_end.as_deref(), Some(">>"));
        assert_eq!(def.keyword_class("Keywords1").as_deref(), Some("a < b & c"));
        assert_eq!(def.keyword_class("Keywords2").as_deref(), Some("x < y & z"));
        let serialized = def.to_xml();
        assert!(serialized.contains("00// 02&lt;&lt; 03&gt;&gt;"));
        assert!(serialized.contains("a &lt; b &amp; c"));
        let reparsed = UdlDef::parse_strict(&serialized).unwrap();
        assert_eq!(reparsed, vec![def]);
    }

    #[test]
    fn vocabulary_token_decimal_and_prefix_fields_validate() {
        assert_eq!(
            parse_udl_token_list("Operators1", "  + - << ").unwrap(),
            vec!["+", "-", "<<"]
        );
        assert_eq!(
            format_udl_token_list(&["+".to_string(), "<<".to_string()]),
            "+ <<"
        );
        assert!(parse_udl_token_list("Operators1", "").unwrap().is_empty());
        let err = parse_udl_token_list("Operators1", "+ +").unwrap_err();
        assert_eq!(err.field(), "Operators1");
        assert!(err.to_string().contains("duplicate token"));
        assert!(parse_udl_token_list("Numbers range", ".. ..").is_err());

        assert_eq!(parse_udl_decimal_separator("").unwrap(), 0);
        assert_eq!(parse_udl_decimal_separator("0").unwrap(), 0);
        assert_eq!(parse_udl_decimal_separator(".").unwrap(), 0);
        assert_eq!(parse_udl_decimal_separator("1").unwrap(), 1);
        assert_eq!(parse_udl_decimal_separator("comma").unwrap(), 1);
        assert_eq!(parse_udl_decimal_separator("2").unwrap(), 2);
        assert_eq!(parse_udl_decimal_separator("both").unwrap(), 2);
        assert!(parse_udl_decimal_separator("3").is_err());
        assert!(parse_udl_decimal_separator("dot,comma").is_err());

        assert_eq!(parse_udl_keyword_prefix("").unwrap(), [false; 8]);
        let flags = parse_udl_keyword_prefix("keywords1, Keywords3\nKeywords8").unwrap();
        assert_eq!(
            format_udl_keyword_prefix(&flags),
            "Keywords1 Keywords3 Keywords8"
        );
        assert!(parse_udl_keyword_prefix("Keywords9").is_err());
        assert!(parse_udl_keyword_prefix("Keywords0").is_err());
        assert!(parse_udl_keyword_prefix("KeywordsX").is_err());
        assert!(parse_udl_keyword_prefix("Other").is_err());
        let err = parse_udl_keyword_prefix("Keywords1 Keywords1").unwrap_err();
        assert!(err.to_string().contains("duplicate keyword class"));
    }

    #[test]
    fn vocabulary_delimiters_format_and_parse_roundtrip() {
        let raw = r"00[ 01\ 02] 03` 04\ 05` 06** 07\ 08((EOL **))";
        let entries = parse_delimiter_entries(raw);
        let formatted = format_udl_delimiter_groups(&entries);
        assert_eq!(
            formatted,
            r"1: [ | \ | ] ; 2: ` | \ | ` ; 3: ** | \ | ** EOL"
        );
        let parsed = parse_udl_delimiter_groups(&formatted).unwrap();
        assert_eq!(
            delimiter_specs_from_entries(&parsed),
            delimiter_specs_from_entries(&entries)
        );

        let quoted = parse_udl_delimiter_groups(r#"1: { | \ | } ; 2: "|" | ";" | EOL"#).unwrap();
        let specs = delimiter_specs_from_entries(&quoted);
        assert_eq!(specs[0].open, vec!["{"]);
        assert_eq!(specs[0].escape, vec!["\\"]);
        assert_eq!(specs[0].close, vec!["}"]);
        assert_eq!(specs[1].open, vec!["|"]);
        assert_eq!(specs[1].escape, vec![";"]);
        assert!(specs[1].close.is_empty());
        assert!(specs[1].close_at_eol);
        let rendered = format_udl_delimiter_groups(&quoted);
        assert_eq!(rendered, r#"1: { | \ | } ; 2: "|" | ";" | EOL"#);
        assert_eq!(
            delimiter_specs_from_entries(&parse_udl_delimiter_groups(&rendered).unwrap()),
            specs
        );

        // Quoted double quote survives a round-trip (`""` escape).
        let quote_token = parse_udl_delimiter_groups(r#"1: "a""b" | | "a""b""#).unwrap();
        let quote_specs = delimiter_specs_from_entries(&quote_token);
        assert_eq!(quote_specs[0].open, vec!["a\"b"]);
        assert_eq!(quote_specs[0].close, vec!["a\"b"]);
        assert_eq!(
            delimiter_specs_from_entries(
                &parse_udl_delimiter_groups(&format_udl_delimiter_groups(&quote_token)).unwrap()
            ),
            quote_specs
        );

        assert!(parse_udl_delimiter_groups("").unwrap().is_empty());
        assert_eq!(
            parse_udl_delimiter_groups("1: [ | \\ | ] ;").unwrap(),
            parse_udl_delimiter_groups("1: [ | \\ | ]").unwrap()
        );
        // Multiple (including repeated) tokens per slot are preserved.
        let multi = parse_udl_delimiter_groups("1: ![ [ | \\ | ] ]").unwrap();
        let multi_specs = delimiter_specs_from_entries(&multi);
        assert_eq!(multi_specs[0].open, vec!["![", "["]);
        assert_eq!(multi_specs[0].close, vec!["]", "]"]);
    }

    #[test]
    fn vocabulary_delimiters_tokens_starting_with_double_paren_roundtrip() {
        let entries = parse_udl_delimiter_groups(r#"1: "((x" | \ | "(([" ; 2: "((" | | "))""#)
            .expect("tokens starting with (( are accepted");
        let specs = delimiter_specs_from_entries(&entries);
        assert_eq!(specs[0].open, vec!["((x"]);
        assert_eq!(specs[0].escape, vec!["\\"]);
        assert_eq!(specs[0].close, vec!["((["]);
        assert_eq!(specs[1].open, vec!["(("]);
        assert_eq!(specs[1].close, vec!["))"]);

        let formatted = format_udl_delimiter_groups(&entries);
        assert_eq!(formatted, r#"1: "((x" | \ | "(([" ; 2: "((" |  | ))"#);
        let reparsed_form = parse_udl_delimiter_groups(&formatted).unwrap();
        assert_eq!(reparsed_form, entries);
        assert_eq!(delimiter_specs_from_entries(&reparsed_form), specs);

        // XML storage wraps tokens starting with `((` in `((...))` so they
        // survive parse_delimiter_entries.
        let def = UdlDef {
            name: "DelimParen".to_string(),
            extensions: vec!["dp".to_string()],
            delimiters: entries.clone(),
            ..Default::default()
        };
        let xml = def.to_xml();
        let reparsed = UdlDef::parse_strict(&xml).unwrap().remove(0);
        assert_eq!(reparsed.delimiters, entries);
        assert_eq!(delimiter_specs_from_entries(&reparsed.delimiters), specs);
        let form = UdlVocabularyForm::from_def(&reparsed);
        assert_eq!(form.delimiters, formatted);
        assert_eq!(
            parse_udl_delimiter_groups(&form.delimiters).unwrap(),
            entries
        );
    }

    #[test]
    fn vocabulary_delimiters_reject_invalid_input() {
        for (input, expected) in [
            ("[ | \\ | ]", "must start with a number"),
            ("x: [ | | ]", "invalid group number"),
            ("0: [ | | ]", "out of range"),
            ("9: [ | | ]", "out of range"),
            ("1: [ | | ] ; 1: ( | | )", "duplicate delimiter group"),
            ("1: [ | \\ | ] | extra", "more than 3 slots"),
            ("1: [ | \\ | \"unterminated", "unterminated quoted token"),
            ("1: | |", "is empty"),
            ("1: [ | | ] ; ; 2: ( | | )", "empty delimiter group"),
            ("1: \"a b\" | | ]", "cannot contain whitespace"),
        ] {
            let err = parse_udl_delimiter_groups(input).unwrap_err();
            assert_eq!(err.field(), "Delimiters");
            assert!(err.to_string().contains(expected), "{input:?} -> {err}");
        }
    }

    const VOCAB_XML: &str = r#"<NotepadPlus><UserLang name="Rich" ext="rch" udlVersion="2.1">
        <Settings>
            <Global caseIgnored="no" decimalSeparator="1" customGlobal="g" />
            <Prefix Keywords1="yes" customPrefix="p" />
        </Settings>
        <KeywordLists>
            <Keywords name="Comments" customComments="c">00// 01 02/* 03*/</Keywords>
            <Keywords name="Numbers, prefix1">0x</Keywords>
            <Keywords name="Numbers, prefix2" customNum="n">$</Keywords>
            <Keywords name="Numbers, extras1">0123456789abcdef</Keywords>
            <Keywords name="Numbers, extras2">_</Keywords>
            <Keywords name="Numbers, suffix1">u</Keywords>
            <Keywords name="Numbers, suffix2">l</Keywords>
            <Keywords name="Numbers, range">..</Keywords>
            <Keywords name="Operators1" customOps="o">&lt;&lt; + -</Keywords>
            <Keywords name="Operators2">**</Keywords>
            <Keywords name="Delimiters">00[ 01\ 02] 03` 04\ 05` 06** 07\ 08((EOL **))</Keywords>
        </KeywordLists>
        <Styles><WordsStyle name="DEFAULT" /></Styles>
    </UserLang></NotepadPlus>"#;

    #[test]
    fn vocabulary_form_loads_and_applies_existing_values() {
        let mut def = UdlDef::parse_strict(VOCAB_XML).unwrap().remove(0);
        let original_delimiters = def.delimiters.clone();
        let form = UdlVocabularyForm::from_def(&def);
        assert_eq!(form.operators1, "<< + -");
        assert_eq!(form.operators2, "**");
        assert_eq!(form.number_prefix1, "0x");
        assert_eq!(form.number_prefix2, "$");
        assert_eq!(form.number_extras1, "0123456789abcdef");
        assert_eq!(form.number_extras2, "_");
        assert_eq!(form.number_suffix1, "u");
        assert_eq!(form.number_suffix2, "l");
        assert_eq!(form.number_range, "..");
        assert_eq!(form.decimal_separator, "1");
        assert_eq!(form.keyword_prefix, "Keywords1");
        assert_eq!(
            form.delimiters,
            r"1: [ | \ | ] ; 2: ` | \ | ` ; 3: ** | \ | ** EOL"
        );

        // Re-applying the unchanged form keeps the exact original entries.
        let mut unchanged = def.clone();
        form.apply_to(&mut unchanged).unwrap();
        assert_eq!(unchanged.delimiters, original_delimiters);
        let unchanged_xml = unchanged.to_xml();
        assert!(unchanged_xml.contains("customOps=\"o\""));
        assert!(unchanged_xml.contains("customNum=\"n\""));
        assert!(unchanged_xml.contains("customPrefix=\"p\""));
        assert!(unchanged_xml.contains("customGlobal=\"g\""));
        assert!(unchanged_xml.contains("customComments=\"c\""));

        let edited = UdlVocabularyForm {
            operators1: "=> <<".to_string(),
            operators2: String::new(),
            number_prefix1: "0x 0b".to_string(),
            number_prefix2: String::new(),
            number_extras1: "0123456789abcdef".to_string(),
            number_extras2: "_".to_string(),
            number_suffix1: "u".to_string(),
            number_suffix2: "l".to_string(),
            number_range: "..".to_string(),
            delimiters: r"1: { | \ | } ; 4: /* | | */ EOL".to_string(),
            decimal_separator: "2".to_string(),
            keyword_prefix: "Keywords2 Keywords4".to_string(),
            ..UdlVocabularyForm::default()
        };
        edited.apply_to(&mut def).unwrap();
        assert_eq!(def.operators1, vec!["=>", "<<"]);
        assert!(def.operators2.is_empty());
        assert_eq!(def.number_prefix1, vec!["0x", "0b"]);
        assert!(def.number_prefix2.is_empty());
        assert_eq!(def.decimal_separator, 2);
        assert_eq!(
            def.keyword_prefix,
            [false, true, false, true, false, false, false, false]
        );
        let specs = def.delimiter_specs();
        assert_eq!(specs[0].open, vec!["{"]);
        assert_eq!(specs[0].escape, vec!["\\"]);
        assert_eq!(specs[0].close, vec!["}"]);
        assert_eq!(specs[3].open, vec!["/*"]);
        assert_eq!(specs[3].close, vec!["*/"]);
        assert!(specs[3].close_at_eol);

        let xml_out = def.to_xml();
        assert!(xml_out.contains("customOps=\"o\""));
        assert!(xml_out.contains("customNum=\"n\""));
        assert!(xml_out.contains("customPrefix=\"p\""));
        assert!(xml_out.contains("customGlobal=\"g\""));
        assert!(xml_out.contains("customComments=\"c\""));
        assert!(xml_out.contains("decimalSeparator=\"2\""));
        let reparsed = UdlDef::parse_strict(&xml_out).unwrap().remove(0);
        assert_eq!(reparsed.operators1, def.operators1);
        assert_eq!(reparsed.operators2, def.operators2);
        assert_eq!(reparsed.number_prefix1, def.number_prefix1);
        assert_eq!(reparsed.number_prefix2, def.number_prefix2);
        assert_eq!(reparsed.number_extras1, def.number_extras1);
        assert_eq!(reparsed.number_extras2, def.number_extras2);
        assert_eq!(reparsed.number_suffix1, def.number_suffix1);
        assert_eq!(reparsed.number_suffix2, def.number_suffix2);
        assert_eq!(reparsed.number_range, def.number_range);
        assert_eq!(reparsed.decimal_separator, def.decimal_separator);
        assert_eq!(reparsed.keyword_prefix, def.keyword_prefix);
        assert_eq!(reparsed.delimiter_specs(), def.delimiter_specs());
    }

    #[test]
    fn vocabulary_form_keeps_empty_keyword_class_element_and_attributes() {
        let xml = r#"<NotepadPlus><UserLang name="EmptyKw" ext="ekw" udlVersion="2.1">
            <KeywordLists>
                <Keywords name="Comments">00//</Keywords>
                <Keywords name="Keywords1">one</Keywords>
                <Keywords name="Keywords2" customKeywords="keep"></Keywords>
            </KeywordLists>
            <Styles />
        </UserLang></NotepadPlus>"#;
        let mut def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert_eq!(def.keyword_class("Keywords2").as_deref(), Some(""));
        let form = UdlVocabularyForm::from_def(&def);
        assert_eq!(form.keywords2, "");
        form.apply_to(&mut def).unwrap();
        assert_eq!(def.keyword_class("Keywords2").as_deref(), Some(""));
        let xml_out = def.to_xml();
        assert!(
            xml_out.contains("<Keywords name=\"Keywords2\" customKeywords=\"keep\"></Keywords>"),
            "{xml_out}"
        );
        let reparsed = UdlDef::parse_strict(&xml_out).unwrap().remove(0);
        assert_eq!(reparsed.to_xml(), xml_out);
    }

    #[test]
    fn vocabulary_form_empty_clears_fields_and_invalid_is_atomic() {
        let mut def = UdlDef::parse_strict(VOCAB_XML).unwrap().remove(0);
        let before = def.clone();
        let mut invalid = UdlVocabularyForm::from_def(&def);
        invalid.operators1 = "+ +".to_string();
        invalid.keyword_prefix = "Keywords1".to_string();
        let err = invalid.apply_to(&mut def).unwrap_err();
        assert_eq!(err.field(), "Operators1");
        assert_eq!(def, before);

        let cleared = UdlVocabularyForm {
            decimal_separator: "  ".to_string(),
            ..UdlVocabularyForm::default()
        };
        cleared.apply_to(&mut def).unwrap();
        assert!(def.operators1.is_empty());
        assert!(def.operators2.is_empty());
        assert!(def.number_prefix1.is_empty());
        assert!(def.number_prefix2.is_empty());
        assert!(def.number_extras1.is_empty());
        assert!(def.number_extras2.is_empty());
        assert!(def.number_suffix1.is_empty());
        assert!(def.number_suffix2.is_empty());
        assert!(def.number_range.is_empty());
        assert!(def.delimiters.is_empty());
        assert_eq!(def.decimal_separator, 0);
        assert_eq!(def.keyword_prefix, [false; 8]);
        let reparsed = UdlDef::parse_strict(&def.to_xml()).unwrap().remove(0);
        assert!(reparsed.operators1.is_empty());
        assert!(reparsed.delimiters.is_empty());
        assert_eq!(reparsed.decimal_separator, 0);
        assert_eq!(reparsed.keyword_prefix, [false; 8]);
        let cleared_xml = def.to_xml();
        assert!(cleared_xml.contains("customOps=\"o\""));
        assert!(cleared_xml.contains("customPrefix=\"p\""));
    }

    #[test]
    fn vocabulary_form_saves_through_table_update_and_export() {
        let dir = temp_dir("vocab-table");
        let original = UdlDef::parse_strict(VOCAB_XML).unwrap().remove(0);
        UdlTable::create_udl_in_dir(&dir, &original).unwrap();
        let mut loaded = UdlTable::load_from_dir(&dir).all()[0].clone();
        let mut form = UdlVocabularyForm::from_def(&loaded);
        form.operators1 = "=> +".to_string();
        form.number_extras2 = "xyz".to_string();
        form.delimiters = r"1: { | \ | } ; 2: ` | | ` EOL".to_string();
        form.keyword_prefix = "Keywords1 Keywords8".to_string();
        form.decimal_separator = "2".to_string();
        form.apply_to(&mut loaded).unwrap();
        UdlTable::update_udl_in_dir(&dir, &original.name, &loaded).unwrap();

        let table = UdlTable::load_from_dir(&dir);
        let got = &table.all()[0];
        assert_eq!(got.operators1, vec!["=>", "+"]);
        assert_eq!(got.number_extras2, vec!["xyz"]);
        assert_eq!(got.decimal_separator, 2);
        assert!(got.keyword_prefix_enabled("Keywords1"));
        assert!(got.keyword_prefix_enabled("Keywords8"));
        let specs = got.delimiter_specs();
        assert_eq!(specs[0].open, vec!["{"]);
        assert_eq!(specs[0].close, vec!["}"]);
        assert_eq!(specs[1].open, vec!["`"]);
        assert_eq!(specs[1].close, vec!["`"]);
        assert!(specs[1].close_at_eol);
        let source = std::fs::read_to_string(dir.join("udl").join("Rich.xml")).unwrap();
        assert!(source.contains("customOps=\"o\""));
        assert!(source.contains("customNum=\"n\""));

        let export = dir.join("export.xml");
        UdlTable::export_udl(got, &export).unwrap();
        let exported = UdlDef::parse_strict(&std::fs::read_to_string(&export).unwrap()).unwrap();
        assert_eq!(exported, vec![got.clone()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nesting_attribute_round_trips_through_xml() {
        let xml = r#"<NotepadPlus><UserLang name="NestingRt" ext="nrt">
            <KeywordLists>
                <Keywords name="Delimiters">00[ 01\ 02]</Keywords>
            </KeywordLists>
            <Styles>
                <WordsStyle name="DELIMITERS1" fgColor="000000" nesting="3" />
                <WordsStyle name="COMMENTS" fgColor="000000" nesting="0x100" />
            </Styles>
        </UserLang></NotepadPlus>"#;
        let def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert_eq!(def.style_nesting_mask("DELIMITERS1"), 3);
        assert_eq!(def.style_nesting_mask("COMMENTS"), 0x100);
        let xml_out = def.to_xml();
        assert!(xml_out.contains("nesting=\"3\""), "{xml_out}");
        assert!(xml_out.contains("nesting=\"0x100\""), "{xml_out}");
        let reparsed = UdlDef::parse_strict(&xml_out).unwrap().remove(0);
        assert_eq!(reparsed.style_nesting_mask("DELIMITERS1"), 3);
        assert_eq!(reparsed.style_nesting_mask("COMMENTS"), 0x100);
        assert_eq!(reparsed.to_xml(), xml_out);
    }

    const KEYWORD_CLASSES_XML: &str = r#"<NotepadPlus><UserLang name="Classes" ext="cls" udlVersion="2.1">
        <Settings>
            <Global caseIgnored="no" />
            <Prefix Keywords2="yes" />
        </Settings>
        <KeywordLists>
            <Keywords name="Comments">00// 01</Keywords>
            <Keywords name="Keywords1">one two</Keywords>
            <Keywords name="Keywords2" customKeywords="k2">alpha beta</Keywords>
            <Keywords name="Keywords3" customKeywords="k3">gamma</Keywords>
            <Keywords name="Keywords4">delta  epsilon</Keywords>
            <Keywords name="Keywords5">zeta</Keywords>
            <Keywords name="Keywords6">eta</Keywords>
            <Keywords name="Keywords7">theta</Keywords>
            <Keywords name="Keywords8" customKeywords="k8">iota  kappa</Keywords>
            <Keywords name="Folders" customFold="fold">keep</Keywords>
            <!-- keep-comment -->
        </KeywordLists>
        <Styles>
            <WordsStyle name="KEYWORDS1" fgColor="0000FF" />
            <WordsStyle name="KEYWORDS2" fgColor="110000" />
            <WordsStyle name="KEYWORDS3" fgColor="220000" />
            <WordsStyle name="KEYWORDS4" fgColor="330000" />
            <WordsStyle name="KEYWORDS5" fgColor="440000" />
            <WordsStyle name="KEYWORDS6" fgColor="550000" />
            <WordsStyle name="KEYWORDS7" fgColor="660000" />
            <WordsStyle name="KEYWORDS8" fgColor="770000" />
        </Styles>
    </UserLang></NotepadPlus>"#;

    #[test]
    fn vocabulary_form_loads_and_edits_keyword_classes_2_to_8() {
        let mut def = UdlDef::parse_strict(KEYWORD_CLASSES_XML).unwrap().remove(0);
        let form = UdlVocabularyForm::from_def(&def);
        assert_eq!(form.keywords2, "alpha beta");
        assert_eq!(form.keywords3, "gamma");
        // Whitespace is normalized in the form while the XML keeps its text.
        assert_eq!(form.keywords4, "delta epsilon");
        assert_eq!(form.keywords5, "zeta");
        assert_eq!(form.keywords6, "eta");
        assert_eq!(form.keywords7, "theta");
        assert_eq!(form.keywords8, "iota kappa");

        let mut edited = form.clone();
        edited.keywords2 = "omega sigma".to_string();
        edited.keywords3.clear();
        edited.keywords4 = "delta  epsilon".to_string();
        edited.keywords8 = "iota kappa lambda".to_string();
        edited.apply_to(&mut def).unwrap();

        assert_eq!(def.keyword_class("Keywords1").as_deref(), Some("one two"));
        assert_eq!(
            def.keyword_class("Keywords2").as_deref(),
            Some("omega sigma")
        );
        assert_eq!(def.keyword_class("Keywords3"), None);
        // Unchanged class keeps its original XML spacing and attributes.
        assert_eq!(
            def.keyword_class("Keywords4").as_deref(),
            Some("delta  epsilon")
        );
        assert_eq!(def.keyword_class("Keywords5").as_deref(), Some("zeta"));
        assert_eq!(def.keyword_class("Keywords6").as_deref(), Some("eta"));
        assert_eq!(def.keyword_class("Keywords7").as_deref(), Some("theta"));
        assert_eq!(
            def.keyword_class("Keywords8").as_deref(),
            Some("iota kappa lambda")
        );

        let xml_out = def.to_xml();
        assert!(xml_out.contains("customKeywords=\"k2\""), "{xml_out}");
        assert!(!xml_out.contains("name=\"Keywords3\""), "{xml_out}");
        assert!(!xml_out.contains("customKeywords=\"k3\""), "{xml_out}");
        assert!(
            xml_out.contains("name=\"Keywords4\">delta  epsilon</Keywords>"),
            "{xml_out}"
        );
        assert!(xml_out.contains("customKeywords=\"k8\""), "{xml_out}");
        assert!(xml_out.contains("customFold=\"fold\""), "{xml_out}");
        assert!(xml_out.contains("<!-- keep-comment -->"), "{xml_out}");
        for n in 1..=8 {
            assert!(
                xml_out.contains(&format!("name=\"KEYWORDS{n}\"")),
                "missing KEYWORDS{n} style:\n{xml_out}"
            );
        }
        let reparsed = UdlDef::parse_strict(&xml_out).unwrap().remove(0);
        assert_eq!(
            reparsed.keyword_class("Keywords2").as_deref(),
            Some("omega sigma")
        );
        assert_eq!(reparsed.keyword_class("Keywords3"), None);
        assert_eq!(reparsed.to_xml(), xml_out);
    }

    #[test]
    fn vocabulary_keyword_classes_validate_and_clear_atomically() {
        let mut def = UdlDef::parse_strict(KEYWORD_CLASSES_XML).unwrap().remove(0);
        let before = def.clone();
        let mut invalid = UdlVocabularyForm::from_def(&def);
        invalid.keywords2 = "omega sigma".to_string();
        invalid.keywords8 = "iota iota".to_string();
        let err = invalid.apply_to(&mut def).unwrap_err();
        assert_eq!(err.field(), "Keywords8");
        assert!(err.to_string().contains("duplicate token"), "{err}");
        assert_eq!(def, before);

        let mut invalid = UdlVocabularyForm::from_def(&def);
        invalid.keywords5 = "ok \u{0001}bad".to_string();
        let err = invalid.apply_to(&mut def).unwrap_err();
        assert_eq!(err.field(), "Keywords5");
        assert!(err.to_string().contains("control characters"), "{err}");
        assert_eq!(def, before);

        let err = parse_udl_keyword_words("Keywords2", "alpha alpha").unwrap_err();
        assert_eq!(err.field(), "Keywords2");

        let cleared = UdlVocabularyForm::default();
        cleared.apply_to(&mut def).unwrap();
        for class in [
            "Keywords2",
            "Keywords3",
            "Keywords4",
            "Keywords5",
            "Keywords6",
            "Keywords7",
            "Keywords8",
        ] {
            assert_eq!(def.keyword_class(class), None, "{class}");
        }
        assert_eq!(def.keyword_class("Keywords1").as_deref(), Some("one two"));
        assert_eq!(def.keyword_class("Folders").as_deref(), Some("keep"));
        let cleared_xml = def.to_xml();
        for n in 2..=8 {
            assert!(
                !cleared_xml.contains(&format!("name=\"Keywords{n}\"")),
                "{cleared_xml}"
            );
        }
        assert!(!cleared_xml.contains("customKeywords="), "{cleared_xml}");
        assert!(cleared_xml.contains("customFold=\"fold\""), "{cleared_xml}");
        assert!(
            cleared_xml.contains("<!-- keep-comment -->"),
            "{cleared_xml}"
        );
        assert!(cleared_xml.contains("name=\"KEYWORDS8\""), "{cleared_xml}");
    }

    #[test]
    fn vocabulary_keyword_classes_roundtrip_through_table_export_and_import() {
        let dir = temp_dir("kw-roundtrip");
        let source_dir = dir.join("source");
        let import_dir = dir.join("import");
        std::fs::create_dir_all(&source_dir).unwrap();
        let original = UdlDef::parse_strict(KEYWORD_CLASSES_XML).unwrap().remove(0);
        UdlTable::create_udl_in_dir(&source_dir, &original).unwrap();

        let mut loaded = UdlTable::load_from_dir(&source_dir).all()[0].clone();
        let mut form = UdlVocabularyForm::from_def(&loaded);
        form.keywords2 = "omega sigma".to_string();
        form.keywords3.clear();
        form.keywords4 = "delta2".to_string();
        form.keywords5 = "zeta2".to_string();
        form.keywords6 = "eta2".to_string();
        form.keywords7 = "theta2".to_string();
        form.keywords8 = "iota kappa lambda".to_string();
        form.apply_to(&mut loaded).unwrap();
        UdlTable::update_udl_in_dir(&source_dir, &original.name, &loaded).unwrap();

        let table = UdlTable::load_from_dir(&source_dir);
        let got = table.all()[0].clone();
        assert_eq!(got.keyword_class("Keywords1").as_deref(), Some("one two"));
        assert_eq!(
            got.keyword_class("Keywords2").as_deref(),
            Some("omega sigma")
        );
        assert_eq!(got.keyword_class("Keywords3"), None);
        assert_eq!(got.keyword_class("Keywords4").as_deref(), Some("delta2"));
        assert_eq!(got.keyword_class("Keywords5").as_deref(), Some("zeta2"));
        assert_eq!(got.keyword_class("Keywords6").as_deref(), Some("eta2"));
        assert_eq!(got.keyword_class("Keywords7").as_deref(), Some("theta2"));
        assert_eq!(
            got.keyword_class("Keywords8").as_deref(),
            Some("iota kappa lambda")
        );
        assert_eq!(got.keyword_class("Folders").as_deref(), Some("keep"));

        let export = dir.join("export.xml");
        UdlTable::export_udl(&got, &export).unwrap();
        let exported_text = std::fs::read_to_string(&export).unwrap();
        assert!(exported_text.contains("customKeywords=\"k2\""));
        assert!(exported_text.contains("customKeywords=\"k8\""));
        assert!(exported_text.contains("customFold=\"fold\""));
        assert!(exported_text.contains("<!-- keep-comment -->"));
        assert!(exported_text.contains("name=\"KEYWORDS8\""));
        let exported = UdlDef::parse_strict(&exported_text).unwrap();
        assert_eq!(exported, vec![got.clone()]);

        UdlTable::import_udl_file_in_dir(&import_dir, &export).unwrap();
        let imported = UdlTable::load_from_dir(&import_dir);
        assert_eq!(imported.all().len(), 1);
        let imported_def = imported.all()[0].clone();
        assert_eq!(
            imported_def.keyword_class("Keywords2").as_deref(),
            Some("omega sigma")
        );
        assert_eq!(
            imported_def.keyword_class("Keywords8").as_deref(),
            Some("iota kappa lambda")
        );
        assert_eq!(
            imported_def.keyword_class("Folders").as_deref(),
            Some("keep")
        );
        assert_eq!(imported_def, got);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vocabulary_keyword_classes_resolve_to_lexer_kinds_and_styles() {
        let mut def = UdlDef::parse_strict(KEYWORD_CLASSES_XML).unwrap().remove(0);
        let mut form = UdlVocabularyForm::from_def(&def);
        form.keywords2 = "kw2".to_string();
        form.keywords3 = "kw3".to_string();
        form.keywords4 = "kw4".to_string();
        form.keywords5 = "kw5".to_string();
        form.keywords6 = "kw6".to_string();
        form.keywords7 = "kw7".to_string();
        form.keywords8 = "kw8".to_string();
        form.apply_to(&mut def).unwrap();

        let lexer = crate::lexer::Lexer::for_udl(&def);
        let line = "one kw2 kw3 kw4 kw5 kw6 kw7 kw8";
        let (tokens, _) = lexer.tokenize_line(line, crate::lexer::LexState::default());
        let styles = crate::style::LexerStyle::from_udl(&def);
        let cases = [
            (crate::lexer::TokenKind::Keyword, "one", "KEYWORDS1"),
            (crate::lexer::TokenKind::Keyword2, "kw2", "KEYWORDS2"),
            (crate::lexer::TokenKind::Type, "kw3", "KEYWORDS3"),
            (crate::lexer::TokenKind::Type2, "kw4", "KEYWORDS4"),
            (crate::lexer::TokenKind::Type3, "kw5", "KEYWORDS5"),
            (crate::lexer::TokenKind::Type4, "kw6", "KEYWORDS6"),
            (crate::lexer::TokenKind::Type5, "kw7", "KEYWORDS7"),
            (crate::lexer::TokenKind::Type6, "kw8", "KEYWORDS8"),
        ];
        for (kind, word, style_name) in cases {
            assert!(
                tokens
                    .iter()
                    .any(|token| { token.kind == kind && &line[token.start..token.end] == word }),
                "missing {kind:?} token for {word} in {tokens:?}"
            );
            assert_eq!(
                styles.style_for_kind(kind).map(|style| style.name.as_str()),
                Some(style_name)
            );
        }
    }

    #[test]
    fn force_pure_lc_and_multipart_keyword_xml_roundtrip() {
        let xml = r#"<NotepadPlus><UserLang name="Lc" ext="lc" udlVersion="2.1">
            <Settings><Global caseIgnored="no" forcePureLC="2" customGlobal="g" /></Settings>
            <KeywordLists>
                <Keywords name="Keywords1">"else if" 'begin end' else\vif else\bif "say \"hi\" there" plain</Keywords>
                <Keywords name="Keywords2">"else if" plain</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let mut def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert_eq!(def.force_pure_lc, 2);
        let raw = def.keyword_class("Keywords1").unwrap();
        assert_eq!(
            raw,
            r#""else if" 'begin end' else\vif else\bif "say \"hi\" there" plain"#
        );
        let patterns = parse_udl_keyword_patterns(&raw);
        assert_eq!(patterns.len(), 6);
        assert_eq!(patterns[0].parts, vec!["else", "if"]);
        assert_eq!(
            patterns[0].separators,
            vec![UdlKeywordSeparator::Whitespace]
        );
        assert_eq!(patterns[1].parts, vec!["begin", "end"]);
        assert_eq!(
            patterns[1].separators,
            vec![UdlKeywordSeparator::Horizontal]
        );
        assert_eq!(patterns[2].parts, vec!["else", "if"]);
        assert_eq!(
            patterns[2].separators,
            vec![UdlKeywordSeparator::Whitespace]
        );
        assert_eq!(patterns[3].parts, vec!["else", "if"]);
        assert_eq!(
            patterns[3].separators,
            vec![UdlKeywordSeparator::Horizontal]
        );
        assert_eq!(patterns[4].parts, vec!["say", "\"hi\"", "there"]);
        assert_eq!(
            patterns[4].separators,
            vec![
                UdlKeywordSeparator::Whitespace,
                UdlKeywordSeparator::Whitespace
            ]
        );
        assert_eq!(patterns[5].parts, vec!["plain"]);
        assert!(patterns[5].separators.is_empty());

        // Actual VT/BS characters act as separators too.
        let actual = parse_udl_keyword_patterns("one\u{000B}two three\u{0008}four");
        assert_eq!(actual[0].parts, vec!["one", "two"]);
        assert_eq!(actual[0].separators, vec![UdlKeywordSeparator::Whitespace]);
        assert_eq!(actual[1].parts, vec!["three", "four"]);
        assert_eq!(actual[1].separators, vec![UdlKeywordSeparator::Horizontal]);

        // The form keeps quoted phrases as single tokens and applies them
        // back without breaking the XML representation.
        let form = UdlVocabularyForm::from_def(&def);
        assert_eq!(form.keywords2, r#""else if" plain"#);
        let mut unchanged = def.clone();
        form.apply_to(&mut unchanged).unwrap();
        assert_eq!(unchanged, def);

        let mut form = UdlVocabularyForm::from_def(&def);
        form.keywords2 = r#""else if" plain 'do while'"#.to_string();
        form.apply_to(&mut def).unwrap();
        assert_eq!(
            def.keyword_class("Keywords2").as_deref(),
            Some(r#""else if" plain 'do while'"#)
        );
        let xml_out = def.to_xml();
        assert!(xml_out.contains("forcePureLC=\"2\""), "{xml_out}");
        assert!(xml_out.contains("customGlobal=\"g\""), "{xml_out}");
        let reparsed = UdlDef::parse_strict(&xml_out).unwrap().remove(0);
        assert_eq!(reparsed.force_pure_lc, 2);
        assert_eq!(
            reparsed.keyword_class("Keywords1"),
            def.keyword_class("Keywords1")
        );
        assert_eq!(
            reparsed.keyword_class("Keywords2"),
            def.keyword_class("Keywords2")
        );
        assert_eq!(reparsed.to_xml(), xml_out);

        // forcePureLC presence is preserved for 0/1/2 and absent attributes
        // stay absent.
        for value in ["0", "1", "2"] {
            let xml = format!(
                "<NotepadPlus><UserLang name=\"P\" ext=\"p\"><Settings><Global caseIgnored=\"no\" forcePureLC=\"{value}\" /></Settings></UserLang></NotepadPlus>"
            );
            let def = UdlDef::parse_strict(&xml).unwrap().remove(0);
            assert_eq!(def.force_pure_lc, value.parse::<u8>().unwrap());
            let saved = def.to_xml();
            assert!(
                saved.contains(&format!("forcePureLC=\"{value}\"")),
                "{saved}"
            );
            let reparsed = UdlDef::parse_strict(&saved).unwrap().remove(0);
            assert_eq!(reparsed.force_pure_lc, def.force_pure_lc);
            assert_eq!(reparsed.to_xml(), saved);
        }
        let absent = UdlDef::parse_strict(
            "<NotepadPlus><UserLang name=\"N\" ext=\"n\"><Settings><Global caseIgnored=\"no\" /></Settings></UserLang></NotepadPlus>",
        )
        .unwrap()
        .remove(0);
        assert_eq!(absent.force_pure_lc, 0);
        assert!(!absent.to_xml().contains("forcePureLC"));
    }

    #[test]
    fn vocabulary_form_normalizes_actual_vt_bs_on_roundtrip() {
        let mut def = UdlDef::parse_strict(KEYWORD_CLASSES_XML).unwrap().remove(0);
        def.set_keyword_class("Keywords2", "one\u{000B}two three\u{0008}four");
        let original_patterns =
            parse_udl_keyword_patterns(&def.keyword_class("Keywords2").unwrap());

        let form = UdlVocabularyForm::from_def(&def);
        assert_eq!(form.keywords2, r"one\vtwo three\bfour");
        let mut applied = def.clone();
        form.apply_to(&mut applied).unwrap();
        assert_eq!(
            applied.keyword_class("Keywords2").as_deref(),
            Some(r"one\vtwo three\bfour")
        );
        assert_eq!(
            parse_udl_keyword_patterns(&applied.keyword_class("Keywords2").unwrap()),
            original_patterns
        );
        let xml_out = applied.to_xml();
        assert!(xml_out.contains(r"one\vtwo three\bfour"), "{xml_out}");
        assert!(xml_out.contains("customKeywords=\"k2\""), "{xml_out}");
        let reparsed = UdlDef::parse_strict(&xml_out).unwrap().remove(0);
        assert_eq!(
            reparsed.keyword_class("Keywords2").as_deref(),
            Some(r"one\vtwo three\bfour")
        );

        // Actual VT/BS pasted into a form field are accepted as explicit escapes.
        let mut form = UdlVocabularyForm::from_def(&applied);
        form.keywords3 = "alpha\u{000B}beta gamma\u{0008}delta".to_string();
        form.apply_to(&mut applied).unwrap();
        assert_eq!(
            applied.keyword_class("Keywords3").as_deref(),
            Some(r"alpha\vbeta gamma\bdelta")
        );
    }

    #[test]
    fn vocabulary_form_loads_edits_and_saves_explicit_vt_bs_escapes() {
        let xml = r#"<NotepadPlus><UserLang name="Esc" ext="esc" udlVersion="2.1">
            <Settings><Global caseIgnored="no" /></Settings>
            <KeywordLists>
                <Keywords name="Keywords2">one\vtwo 'a b' three\bfour "quoted phrase"</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let mut def = UdlDef::parse_strict(xml).unwrap().remove(0);
        let form = UdlVocabularyForm::from_def(&def);
        assert_eq!(
            form.keywords2,
            r#"one\vtwo 'a b' three\bfour "quoted phrase""#
        );
        let mut unchanged = def.clone();
        form.apply_to(&mut unchanged).unwrap();
        assert_eq!(unchanged, def);

        let mut edited = form;
        edited.keywords2 = r#"one\vtwo 'a b' three\bfour "x y" plain"#.to_string();
        edited.apply_to(&mut def).unwrap();
        assert_eq!(
            def.keyword_class("Keywords2").as_deref(),
            Some(r#"one\vtwo 'a b' three\bfour "x y" plain"#)
        );
        let xml_out = def.to_xml();
        assert!(xml_out.contains(r"one\vtwo"), "{xml_out}");
        assert!(xml_out.contains(r"three\bfour"), "{xml_out}");
        let reparsed = UdlDef::parse_strict(&xml_out).unwrap().remove(0);
        assert_eq!(
            reparsed.keyword_class("Keywords2"),
            def.keyword_class("Keywords2")
        );
        let patterns = parse_udl_keyword_patterns(&reparsed.keyword_class("Keywords2").unwrap());
        assert_eq!(patterns.len(), 5);
        assert_eq!(patterns[0].parts, vec!["one", "two"]);
        assert_eq!(patterns[1].parts, vec!["a", "b"]);
        assert_eq!(patterns[2].parts, vec!["three", "four"]);
        assert_eq!(patterns[3].parts, vec!["x", "y"]);
        assert_eq!(patterns[4].parts, vec!["plain"]);
    }

    #[test]
    fn upstream_comment_codes_parse_roundtrip_and_edit() {
        let xml = r#"<NotepadPlus><UserLang name="UpComments" ext="upc">
            <KeywordLists>
                <Keywords name="Comments">00# 01\ 02((EOL)) 03&lt;!-- 04--&gt;</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let mut def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert_eq!(def.comment_line.as_deref(), Some("#"));
        assert_eq!(def.comment_line_continue.as_deref(), Some("\\"));
        assert_eq!(def.comment_line_close.as_deref(), Some("((EOL))"));
        assert_eq!(def.comment_start.as_deref(), Some("<!--"));
        assert_eq!(def.comment_end.as_deref(), Some("-->"));
        assert!(def.preserved_xml.comments_upstream_codes);
        let xml_out = def.to_xml();
        assert!(
            xml_out.contains("00# 01\\ 02((EOL)) 03&lt;!-- 04--&gt;"),
            "{xml_out}"
        );
        let reparsed = UdlDef::parse_strict(&xml_out).unwrap().remove(0);
        assert_eq!(reparsed.comment_line().as_deref(), Some("#"));
        assert_eq!(reparsed.comment_line_continue().as_deref(), Some("\\"));
        assert_eq!(reparsed.comment_line_close().as_deref(), Some("((EOL))"));
        assert_eq!(reparsed.comment_start.as_deref(), Some("<!--"));
        assert_eq!(reparsed.comment_end.as_deref(), Some("-->"));
        assert!(reparsed.preserved_xml.comments_upstream_codes);
        assert_eq!(reparsed.to_xml(), xml_out);

        def.comment_line = Some("//".to_string());
        def.comment_line_continue = Some("\\".to_string());
        def.comment_line_close = Some("END".to_string());
        def.comment_start = Some("<#".to_string());
        def.comment_end = Some("#>".to_string());
        let edited = def.to_xml();
        assert!(
            edited.contains("00// 01\\ 02END 03&lt;# 04#&gt;"),
            "{edited}"
        );
        let reparsed = UdlDef::parse_strict(&edited).unwrap().remove(0);
        assert_eq!(reparsed.comment_line().as_deref(), Some("//"));
        assert_eq!(reparsed.comment_line_continue().as_deref(), Some("\\"));
        assert_eq!(reparsed.comment_line_close().as_deref(), Some("END"));
        assert_eq!(reparsed.comment_start.as_deref(), Some("<#"));
        assert_eq!(reparsed.comment_end.as_deref(), Some("#>"));
        assert_eq!(reparsed.to_xml(), edited);
    }

    #[test]
    fn delimiter_entries_align_per_open_and_parse_slot_eol() {
        let xml = r#"<NotepadPlus><UserLang name="Entries" ext="ent">
            <KeywordLists>
                <Keywords name="Delimiters">00[ 00{ 01\ 02] 02} 03((EOL &lt;)) 05&gt; 06[ 07((EOL \)) 08]</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let def = UdlDef::parse_strict(xml).unwrap().remove(0);
        let specs = def.delimiter_specs();
        assert_eq!(specs[0].entries.len(), 2);
        assert_eq!(specs[0].entries[0].open, vec!["["]);
        assert_eq!(specs[0].entries[0].close, vec!["]"]);
        assert_eq!(specs[0].entries[1].open, vec!["{"]);
        assert_eq!(specs[0].entries[1].close, vec!["}"]);
        // Missing per-entry escape falls back to the first escape entry.
        assert_eq!(specs[0].entries[0].escape, vec!["\\"]);
        assert_eq!(specs[0].entries[1].escape, vec!["\\"]);
        // EOL in open/escape slots is parsed as a flag, not a literal token.
        assert!(specs[1].open_at_eol);
        assert_eq!(specs[1].entries[0].open, vec!["<"]);
        assert_eq!(specs[1].entries[0].close, vec![">"]);
        assert!(specs[2].escape_at_eol);
        assert_eq!(specs[2].entries[0].open, vec!["["]);
        assert_eq!(specs[2].entries[0].escape, vec!["\\"]);
        assert_eq!(specs[2].entries[0].close, vec!["]"]);

        // The flat compatibility fields remain available for callers/forms.
        assert_eq!(specs[0].open, vec!["[", "{"]);
        assert_eq!(specs[0].close, vec!["]", "}"]);
        assert_eq!(specs[2].escape, vec!["\\"]);

        // A form round-trip preserves single-entry slot EOL flags.
        let mut roundtrip = def.clone();
        let form = UdlVocabularyForm::from_def(&def);
        assert!(form.delimiters.contains("EOL"), "{}", form.delimiters);
        form.apply_to(&mut roundtrip).unwrap();
        assert_eq!(roundtrip.delimiter_specs(), specs);
    }

    #[test]
    fn delimiter_form_preserves_per_entry_candidates_and_eol() {
        let xml = r#"<NotepadPlus><UserLang name="EntryMeta" ext="emt">
            <KeywordLists>
                <Keywords name="Delimiters">00((A B)) 00C 01\ 02] 02} 03((EOL &lt;)) 03{ 05((EOL &gt;)) 05}</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let def = UdlDef::parse_strict(xml).unwrap().remove(0);
        let original_specs = def.delimiter_specs();
        assert_eq!(original_specs[0].entries[0].open, vec!["A", "B"]);
        assert_eq!(original_specs[0].entries[1].open, vec!["C"]);
        assert!(original_specs[1].entries[0].open_at_eol);
        assert!(!original_specs[1].entries[1].open_at_eol);
        assert!(original_specs[1].entries[0].close_at_eol);
        assert!(!original_specs[1].entries[1].close_at_eol);
        let original_group2: Vec<UdlDelimiterEntry> = def
            .delimiters
            .iter()
            .filter(|entry| (3..6).contains(&entry.code))
            .cloned()
            .collect();

        let form = UdlVocabularyForm::from_def(&def);
        assert_eq!(
            form.delimiters,
            r"1: A + B, C | \ | ] } ; 2: < EOL { |  | > EOL }"
        );

        // Unchanged apply keeps every raw XML entry.
        let mut unchanged = def.clone();
        form.apply_to(&mut unchanged).unwrap();
        assert_eq!(unchanged, def);
        assert_eq!(unchanged.to_xml(), def.to_xml());

        // Editing group 1 leaves group 2's raw per-entry candidates/EOL intact.
        let mut form_edit = form.clone();
        form_edit.delimiters = r"1: A + B, C | \ | ] ) ; 2: < EOL { |  | > EOL }".to_string();
        let mut edited = def.clone();
        form_edit.apply_to(&mut edited).unwrap();
        let edited_group2: Vec<UdlDelimiterEntry> = edited
            .delimiters
            .iter()
            .filter(|entry| (3..6).contains(&entry.code))
            .cloned()
            .collect();
        assert_eq!(edited_group2, original_group2);
        let edited_specs = edited.delimiter_specs();
        assert_eq!(edited_specs[0].entries[0].open, vec!["A", "B"]);
        assert_eq!(edited_specs[0].entries[1].close, vec![")"]);
        assert_eq!(edited_specs[1], original_specs[1]);
        assert!(
            edited
                .delimiters
                .iter()
                .any(|entry| entry.code == 0 && entry.raw == "((A B))")
        );

        // Save and re-parse keep candidate grouping and per-entry EOL ownership.
        let saved = edited.to_xml();
        let reparsed = UdlDef::parse_strict(&saved).unwrap().remove(0);
        assert_eq!(reparsed.delimiter_specs(), edited_specs);
        let reparsed_group2: Vec<UdlDelimiterEntry> = reparsed
            .delimiters
            .iter()
            .filter(|entry| (3..6).contains(&entry.code))
            .cloned()
            .collect();
        assert_eq!(reparsed_group2, original_group2);

        // Per-entry EOL can also be edited through the extended form syntax.
        let mut form_eol = form.clone();
        form_eol.delimiters = r"1: A + B, C | \ | ] } ; 2: < EOL { |  | > }".to_string();
        let mut eol_edited = def.clone();
        form_eol.apply_to(&mut eol_edited).unwrap();
        let eol_specs = eol_edited.delimiter_specs();
        assert!(eol_specs[1].entries[0].open_at_eol);
        assert!(!eol_specs[1].entries[0].close_at_eol);
        assert!(!eol_specs[1].entries[1].close_at_eol);
        assert_eq!(eol_specs[0], original_specs[0]);
        let eol_reparsed = UdlDef::parse_strict(&eol_edited.to_xml())
            .unwrap()
            .remove(0);
        assert_eq!(eol_reparsed.delimiter_specs(), eol_specs);
    }

    #[test]
    fn delimiter_close_parens_and_special_tokens_roundtrip() {
        let source = r#"1: A))B + "((x)" + "q""uote", "((y))", "" | \ + "((EOL" | )) + x) + "|" + "," + "+" + ";" + """" ; 2: "", )) | ( | ) EOL"#;
        let entries = parse_udl_delimiter_groups(source).unwrap();
        let specs = delimiter_specs_from_entries(&entries);
        assert_eq!(specs[0].open, vec!["A))B", "((x)", "q\"uote", "((y))"]);
        assert_eq!(specs[0].entries[0].open, vec!["A))B", "((x)", "q\"uote"]);
        assert_eq!(specs[0].entries[1].open, vec!["((y))"]);
        assert!(specs[0].entries[2].open.is_empty());
        assert_eq!(specs[0].escape, vec!["\\", "((EOL"]);
        assert_eq!(specs[0].close, vec!["))", "x)", "|", ",", "+", ";", "\""]);
        assert_eq!(specs[1].entries[0].open, Vec::<String>::new());
        assert_eq!(specs[1].entries[1].open, vec!["))"]);
        assert_eq!(specs[1].escape, vec!["("]);
        assert_eq!(specs[1].entries[0].close, vec![")"]);
        assert!(specs[1].entries[0].close_at_eol);
        assert_eq!(specs[1].entries[1].close, vec![")"]);
        assert!(specs[1].entries[1].close_at_eol);

        // Form -> XML -> reparse -> form keeps every token and the XML output.
        let mut def = UdlDef {
            name: "SpecialDelim".to_string(),
            extensions: vec!["sdl".to_string()],
            delimiters: entries.clone(),
            ..Default::default()
        };
        let xml = def.to_xml();
        let reparsed = UdlDef::parse_strict(&xml).unwrap().remove(0);
        assert_eq!(delimiter_specs_from_entries(&reparsed.delimiters), specs);
        let form = UdlVocabularyForm::from_def(&reparsed);
        assert_eq!(form.delimiters, source);
        let form_entries = parse_udl_delimiter_groups(&form.delimiters).unwrap();
        assert_eq!(delimiter_specs_from_entries(&form_entries), specs);

        // Unchanged apply keeps the generated XML entries verbatim.
        let mut unchanged = reparsed.clone();
        form.apply_to(&mut unchanged).unwrap();
        assert_eq!(unchanged.delimiters, reparsed.delimiters);
        assert_eq!(unchanged.to_xml(), xml);

        // Editing group 1 re-encodes its quoted tokens and leaves group 2's
        // original XML entries intact.
        let original_group2: Vec<UdlDelimiterEntry> = reparsed
            .delimiters
            .iter()
            .filter(|entry| entry.code >= 3)
            .cloned()
            .collect();
        let mut edited_form = form.clone();
        assert!(edited_form.delimiters.starts_with("1: "));
        edited_form.delimiters = format!("1: Z9 + {}", &edited_form.delimiters[3..]);
        edited_form.apply_to(&mut def).unwrap();
        let edited_specs = def.delimiter_specs();
        assert_eq!(edited_specs[0].entries[0].open[0], "Z9");
        assert_eq!(edited_specs[0].entries[0].open[1], "A))B");
        assert_eq!(edited_specs[0].entries[0].open[2], "((x)");
        assert_eq!(edited_specs[0].entries[0].open[3], "q\"uote");
        assert_eq!(edited_specs[0].entries[0].close, specs[0].entries[0].close);
        assert_eq!(edited_specs[1], specs[1]);
        let edited_group2: Vec<UdlDelimiterEntry> = def
            .delimiters
            .iter()
            .filter(|entry| entry.code >= 3)
            .cloned()
            .collect();
        assert_eq!(edited_group2, original_group2);
        let saved = def.to_xml();
        let reparsed_edit = UdlDef::parse_strict(&saved).unwrap().remove(0);
        assert_eq!(reparsed_edit.delimiter_specs(), edited_specs);
        let edited_form_again = UdlVocabularyForm::from_def(&reparsed_edit);
        assert_eq!(
            delimiter_specs_from_entries(
                &parse_udl_delimiter_groups(&edited_form_again.delimiters).unwrap()
            ),
            edited_specs
        );
        // The saved XML actually quotes tokens containing `)`, `"`, or `))`.
        assert!(saved.contains("&quot;A))B&quot;"), "{saved}");
        assert!(saved.contains("&quot;((x)&quot;"), "{saved}");
        assert!(saved.contains("&quot;q&quot;&quot;uote&quot;"), "{saved}");
    }

    #[test]
    fn delimiter_xml_quoted_group_tokens_parse_and_roundtrip() {
        let xml = r#"<NotepadPlus><UserLang name="QuotedDelim" ext="qdl">
            <KeywordLists>
                <Keywords name="Delimiters">00(("A))B" "((x)" "q""uote")) 00(("((y))")) 00 01\ 02(("))" "x)")) 03((EOL "))")) 04\ 05))</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let def = UdlDef::parse_strict(xml).unwrap().remove(0);
        let specs = def.delimiter_specs();
        assert_eq!(specs[0].entries[0].open, vec!["A))B", "((x)", "q\"uote"]);
        assert_eq!(specs[0].entries[1].open, vec!["((y))"]);
        assert!(specs[0].entries[2].open.is_empty());
        assert_eq!(specs[0].entries[0].escape, vec!["\\"]);
        assert_eq!(specs[0].entries[0].close, vec!["))", "x)"]);
        assert_eq!(specs[1].entries[0].open, vec!["))"]);
        assert!(specs[1].entries[0].open_at_eol);
        assert_eq!(specs[1].entries[0].escape, vec!["\\"]);
        assert_eq!(specs[1].entries[0].close, vec!["))"]);

        let form = UdlVocabularyForm::from_def(&def);
        let form_entries = parse_udl_delimiter_groups(&form.delimiters).unwrap();
        assert_eq!(delimiter_specs_from_entries(&form_entries), specs);

        let mut unchanged = def.clone();
        form.apply_to(&mut unchanged).unwrap();
        assert_eq!(unchanged.delimiters, def.delimiters);
        assert_eq!(unchanged.to_xml(), def.to_xml());
        let reparsed = UdlDef::parse_strict(&unchanged.to_xml()).unwrap().remove(0);
        assert_eq!(reparsed.delimiter_specs(), specs);
    }

    #[test]
    fn delimiter_legacy_quoted_group_tokens_keep_whitespace_split() {
        // Older versions wrote candidate tokens without XML quoting, joining
        // them with spaces. `["\"", "a\""]` became `((" a"))`, which must
        // still split into two literal tokens instead of one whitespace token.
        let xml = r#"<NotepadPlus><UserLang name="LegacyQuoted" ext="lqd">
            <KeywordLists>
                <Keywords name="Delimiters">00((" a")) 00(("a b" c)) 00(("a" b)) 01\ 02]</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let def = UdlDef::parse_strict(xml).unwrap().remove(0);
        let specs = def.delimiter_specs();
        assert_eq!(specs[0].entries.len(), 3);
        assert_eq!(specs[0].entries[0].open, vec!["\"", "a\""]);
        assert_eq!(specs[0].entries[1].open, vec!["\"a", "b\"", "c"]);
        assert_eq!(specs[0].entries[2].open, vec!["\"a\"", "b"]);
        assert!(
            specs[0]
                .entries
                .iter()
                .flat_map(|entry| &entry.open)
                .all(|token| !token.chars().any(char::is_whitespace))
        );

        // Form conversion and save validation accept the legacy tokens, and
        // an unchanged apply keeps the old XML entries verbatim.
        let form = UdlVocabularyForm::from_def(&def);
        let form_entries = parse_udl_delimiter_groups(&form.delimiters).unwrap();
        assert_eq!(delimiter_specs_from_entries(&form_entries), specs);
        let mut unchanged = def.clone();
        form.apply_to(&mut unchanged).unwrap();
        assert_eq!(unchanged.delimiters, def.delimiters);
        assert_eq!(unchanged.to_xml(), def.to_xml());

        // Editing the group re-encodes the quote-containing tokens with XML
        // quoting and escapes, and still round-trips through parse and form.
        let mut edited_form = form.clone();
        edited_form.delimiters = format!("1: Z9 + {}", &edited_form.delimiters[3..]);
        let mut edited = def.clone();
        edited_form.apply_to(&mut edited).unwrap();
        let edited_specs = edited.delimiter_specs();
        assert_eq!(edited_specs[0].entries[0].open, vec!["Z9", "\"", "a\""]);
        let saved = edited.to_xml();
        let reparsed = UdlDef::parse_strict(&saved).unwrap().remove(0);
        assert_eq!(reparsed.delimiter_specs(), edited_specs);
        let reparsed_form = UdlVocabularyForm::from_def(&reparsed);
        assert_eq!(
            delimiter_specs_from_entries(
                &parse_udl_delimiter_groups(&reparsed_form.delimiters).unwrap()
            ),
            edited_specs
        );
    }

    #[test]
    fn delimiter_empty_placeholder_entries_roundtrip_and_preserve_xml() {
        let xml = r#"<NotepadPlus><UserLang name="EmptyEntry" ext="epe">
            <KeywordLists>
                <Keywords name="Delimiters">00 00C 01\ 02] 06 07 08 09 10 11</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let def = UdlDef::parse_strict(xml).unwrap().remove(0);
        let original_delimiters = def.delimiters.clone();
        assert!(
            original_delimiters
                .iter()
                .any(|entry| entry.code == 0 && entry.raw.is_empty())
        );

        let form = UdlVocabularyForm::from_def(&def);
        assert_eq!(form.delimiters, r#"1: "", C | \ | ]"#);
        assert!(!form.delimiters.starts_with(','));
        assert!(!form.delimiters.contains(", |"));
        assert!(!form.delimiters.contains("3:"));

        // Form round-trip keeps the empty placeholder and never turns the
        // separator into a comma delimiter token.
        let parsed = parse_udl_delimiter_groups(&form.delimiters).unwrap();
        assert_eq!(
            parser_group_entries(&parsed, 0),
            parser_group_entries(&original_delimiters, 0)
        );
        assert!(!parsed.iter().any(|entry| entry.raw == ","));

        // Re-applying the unchanged form keeps the exact original XML entries
        // (including placeholder-only groups outside the formatted range).
        let mut unchanged = def.clone();
        form.apply_to(&mut unchanged).unwrap();
        assert_eq!(unchanged.delimiters, original_delimiters);
        assert_eq!(unchanged, def);
        assert_eq!(unchanged.to_xml(), def.to_xml());

        // Editing one group still handles `""` and keeps untouched
        // placeholder-only groups intact.
        let mut edited_form = form.clone();
        edited_form.delimiters = r#"1: "", C | \ | )"#.to_string();
        let mut edited = def.clone();
        edited_form.apply_to(&mut edited).unwrap();
        let edited_specs = edited.delimiter_specs();
        assert_eq!(edited_specs[0].entries.len(), 2);
        assert!(edited_specs[0].entries[0].open.is_empty());
        assert_eq!(edited_specs[0].entries[1].close, vec![")"]);
        assert!(!edited.delimiters.iter().any(|entry| entry.raw == ","));
        assert!(
            edited
                .delimiters
                .iter()
                .any(|entry| entry.code == 6 && entry.raw.is_empty())
        );
        let reparsed = UdlDef::parse_strict(&edited.to_xml()).unwrap().remove(0);
        assert_eq!(reparsed.delimiter_specs(), edited_specs);
    }

    fn parser_group_entries(entries: &[UdlDelimiterEntry], group: u8) -> Vec<UdlDelimiterEntry> {
        entries
            .iter()
            .filter(|entry| entry.code / 3 == group)
            .cloned()
            .collect()
    }

    #[test]
    fn comment_line_close_without_upstream_signal_emits_bare_02_placeholder() {
        let xml = r#"<NotepadPlus><UserLang name="CloseOnlyAfterEdit" ext="cca">
            <KeywordLists>
                <Keywords name="Comments">00# 01\ 02!</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let mut def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert!(def.preserved_xml.comments_upstream_codes);
        def.set_comment_line_continue(None);
        def.set_comment_line_closes(vec!["!".to_string(), "?".to_string()]);
        let saved = def.to_xml();
        assert!(saved.contains("00# 02 02! 02?"), "{saved}");
        let reparsed = UdlDef::parse_strict(&saved).unwrap().remove(0);
        assert!(reparsed.preserved_xml.comments_upstream_codes);
        assert_eq!(reparsed.comment_line().as_deref(), Some("#"));
        assert_eq!(reparsed.comment_line_continue, None);
        assert_eq!(reparsed.comment_line_closes(), vec!["!", "?"]);
        assert_eq!(reparsed.to_xml(), saved);
    }

    #[test]
    fn upstream_comment_continue_and_close_lists_edit_and_roundtrip() {
        let xml = r#"<NotepadPlus><UserLang name="MultiComments" ext="mcm">
            <KeywordLists>
                <Keywords name="Comments">00# 01\ 01^ 02! 02? 03&lt;!-- 04--&gt;</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let mut def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert_eq!(def.comment_line_continue().as_deref(), Some("\\"));
        assert_eq!(def.comment_line_continues(), vec!["\\", "^"]);
        assert_eq!(def.comment_line_close().as_deref(), Some("!"));
        assert_eq!(def.comment_line_closes(), vec!["!", "?"]);
        assert_eq!(def.comment_line_continue_extras, vec!["^"]);
        assert_eq!(def.comment_line_close_extras, vec!["?"]);

        let xml_out = def.to_xml();
        assert!(
            xml_out.contains("00# 01\\ 01^ 02! 02? 03&lt;!-- 04--&gt;"),
            "{xml_out}"
        );
        let reparsed = UdlDef::parse_strict(&xml_out).unwrap().remove(0);
        assert_eq!(reparsed.comment_line_continues(), vec!["\\", "^"]);
        assert_eq!(reparsed.comment_line_closes(), vec!["!", "?"]);
        assert_eq!(reparsed.to_xml(), xml_out);

        // Editing only the primary marker keeps the additional modeled markers.
        def.set_comment_line_continue(Some("/".to_string()));
        def.set_comment_line_close(Some(";".to_string()));
        assert_eq!(def.comment_line_continues(), vec!["/", "^"]);
        assert_eq!(def.comment_line_closes(), vec![";", "?"]);
        let edited = def.to_xml();
        assert!(edited.contains("01/ 01^"), "{edited}");
        assert!(edited.contains("02; 02?"), "{edited}");

        // Full-list setters can change, shorten, or extend all markers.
        def.set_comment_line_continues(vec!["\\".to_string(), "#".to_string()]);
        def.set_comment_line_closes(vec!["!".to_string()]);
        assert_eq!(def.comment_line_continues(), vec!["\\", "#"]);
        assert_eq!(def.comment_line_closes(), vec!["!"]);
        let list_edited = UdlDef::parse_strict(&def.to_xml()).unwrap().remove(0);
        assert_eq!(list_edited.comment_line_continues(), vec!["\\", "#"]);
        assert_eq!(list_edited.comment_line_closes(), vec!["!"]);
        assert!(list_edited.comment_line_close_extras.is_empty());

        def.set_comment_line_continue(None);
        def.set_comment_line_close(None);
        assert!(def.comment_line_continue.is_none());
        assert!(def.comment_line_continue_extras.is_empty());
        assert!(def.comment_line_close.is_none());
        assert!(def.comment_line_close_extras.is_empty());
        let cleared = UdlDef::parse_strict(&def.to_xml()).unwrap().remove(0);
        assert_eq!(cleared.comment_line_continues(), Vec::<String>::new());
        assert_eq!(cleared.comment_line_closes(), Vec::<String>::new());
        assert!(!cleared.to_xml().contains("01\\"));
        assert!(!cleared.to_xml().contains("02!"));
    }

    #[test]
    fn ambiguous_legacy_comment_codes_stay_legacy() {
        let xml = r#"<NotepadPlus><UserLang name="LegacyAmb" ext="lga">
            <KeywordLists>
                <Keywords name="Comments">00# 01 02/* 03*/ 04--&gt;</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert!(!def.preserved_xml.comments_upstream_codes);
        assert_eq!(def.comment_line.as_deref(), Some("#"));
        assert_eq!(def.comment_start.as_deref(), Some("/*"));
        assert_eq!(def.comment_end.as_deref(), Some("*/"));
        assert_eq!(def.comment_line_continue, None);
        assert_eq!(def.comment_line_close, None);
        assert!(def.to_xml().contains("00# 01 02/* 03*/ 04--&gt;"));
    }

    #[test]
    fn legacy_non_mirrored_block_pair_with_raw_04_stays_legacy() {
        let xml = r#"<NotepadPlus><UserLang name="LegacyRaw04" ext="lr4">
            <KeywordLists>
                <Keywords name="Comments">00# 02BEGIN 03END 04foo</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert!(!def.preserved_xml.comments_upstream_codes);
        assert_eq!(def.comment_line.as_deref(), Some("#"));
        assert_eq!(def.comment_start.as_deref(), Some("BEGIN"));
        assert_eq!(def.comment_end.as_deref(), Some("END"));
        assert_eq!(def.comment_line_continue, None);
        assert_eq!(def.comment_line_close, None);
        let serialized = def.to_xml();
        assert!(
            serialized.contains("00# 02BEGIN 03END 04foo"),
            "{serialized}"
        );
    }

    #[test]
    fn upstream_mirrored_pair_with_line_close_marker_stays_upstream() {
        let xml = r#"<NotepadPlus><UserLang name="UpMirrored" ext="upm">
            <KeywordLists>
                <Keywords name="Comments">00# 02END 03&lt;!-- 04--&gt;</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let def = UdlDef::parse_strict(xml).unwrap().remove(0);
        assert!(def.preserved_xml.comments_upstream_codes);
        assert_eq!(def.comment_line.as_deref(), Some("#"));
        assert_eq!(def.comment_line_close.as_deref(), Some("END"));
        assert_eq!(def.comment_start.as_deref(), Some("<!--"));
        assert_eq!(def.comment_end.as_deref(), Some("-->"));
        assert!(def.to_xml().contains("00# 02END 03&lt;!-- 04--&gt;"));
    }

    #[test]
    fn comment_continue_close_setters_serialize_for_default_and_legacy_defs() {
        let mut def = UdlDef {
            name: "Fresh".to_string(),
            extensions: vec!["frsh".to_string()],
            ..Default::default()
        };
        def.set_comment_line(Some("#".to_string()));
        def.set_comment_line_continue(Some("\\".to_string()));
        def.set_comment_line_close(Some("END".to_string()));
        def.set_comment_start(Some("/*".to_string()));
        def.set_comment_end(Some("*/".to_string()));
        let xml = def.to_xml();
        assert!(
            xml.contains("00# 01\\ 02END 03/* 04*/"),
            "fresh definition lost upstream comment markers: {xml}"
        );
        let parsed = UdlDef::parse_strict(&xml).unwrap().remove(0);
        assert!(parsed.preserved_xml.comments_upstream_codes);
        assert_eq!(parsed.comment_line().as_deref(), Some("#"));
        assert_eq!(parsed.comment_line_continue().as_deref(), Some("\\"));
        assert_eq!(parsed.comment_line_close().as_deref(), Some("END"));
        assert_eq!(parsed.comment_start().as_deref(), Some("/*"));
        assert_eq!(parsed.comment_end().as_deref(), Some("*/"));
        assert_eq!(parsed.to_xml(), xml);

        // A close marker alone needs a bare 02 placeholder so the re-parse
        // does not mistake the non-empty 02 for a legacy block opener.
        let mut close_only = UdlDef {
            name: "CloseOnly".to_string(),
            extensions: vec!["cls".to_string()],
            ..Default::default()
        };
        close_only.set_comment_line(Some("#".to_string()));
        close_only.set_comment_line_close(Some("END".to_string()));
        let close_xml = close_only.to_xml();
        assert!(close_xml.contains("00# 02 02END"), "{close_xml}");
        let reparsed = UdlDef::parse_strict(&close_xml).unwrap().remove(0);
        assert!(reparsed.preserved_xml.comments_upstream_codes);
        assert_eq!(reparsed.comment_line().as_deref(), Some("#"));
        assert_eq!(reparsed.comment_line_close().as_deref(), Some("END"));
        assert_eq!(reparsed.comment_start, None);
        assert_eq!(reparsed.to_xml(), close_xml);

        let legacy_xml = r#"<NotepadPlus><UserLang name="LegacySet" ext="lgs">
            <KeywordLists>
                <Keywords name="Comments">00# 02/* 03*/ 04--&gt;</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let mut legacy = UdlDef::parse_strict(legacy_xml).unwrap().remove(0);
        assert!(!legacy.preserved_xml.comments_upstream_codes);
        legacy.set_comment_line_continue(Some("\\".to_string()));
        legacy.set_comment_line_close(Some("END".to_string()));
        let legacy_out = legacy.to_xml();
        assert!(
            legacy_out.contains("00# 03/* 04*/ 04--&gt; 01\\ 02END"),
            "{legacy_out}"
        );
        let reparsed = UdlDef::parse_strict(&legacy_out).unwrap().remove(0);
        assert!(reparsed.preserved_xml.comments_upstream_codes);
        assert_eq!(reparsed.comment_line().as_deref(), Some("#"));
        assert_eq!(reparsed.comment_line_continue().as_deref(), Some("\\"));
        assert_eq!(reparsed.comment_line_close().as_deref(), Some("END"));
        assert_eq!(reparsed.comment_start().as_deref(), Some("/*"));
        assert_eq!(reparsed.comment_end().as_deref(), Some("*/"));
        assert_eq!(reparsed.to_xml(), legacy_out);
        assert!(legacy_out.contains("04--&gt;"), "{legacy_out}");
    }
}
