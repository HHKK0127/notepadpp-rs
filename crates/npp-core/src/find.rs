//! Search and replace engine.
//!
//! Mirrors the search behaviour Notepad++ gets from Scintilla's search API
//! (`ScintillaEditView::find` / `FindReplaceDlg.cpp`): literal or regular
//! expression search, match case, whole word, wrap-around, backward search
//! and "in selection". Regular expressions use `fancy-regex`, which supports
//! look-around, backreferences and `\K` in addition to the `regex` syntax
//! subset used by default.
//!
//! All offsets in this module are UTF-8 byte offsets into the searched text.

use std::collections::{HashMap, HashSet};
use std::fmt;

use fancy_regex::{Captures, Regex, RegexBuilder, RegexInput};

mod unicode_blocks;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Backward,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchOptions {
    pub match_case: bool,
    pub whole_word: bool,
    pub regex: bool,
    pub wrap_around: bool,
    pub search_in_selection: bool,
    pub direction: Direction,
    /// Fold kana (katakana/hiragana), full/half-width and case before matching
    /// (literal search only). A romaji query also matches its kana reading
    /// (`ringo` finds リンゴ). Ignored when `regex` is set.
    pub fold_kana: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            match_case: false,
            whole_word: false,
            regex: false,
            wrap_around: true,
            search_in_selection: false,
            direction: Direction::Forward,
            fold_kana: false,
        }
    }
}

/// A match as a byte range `start..end` in the searched text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindError {
    EmptyPattern,
    InvalidRegex(String),
    /// The regex compiled but failed while matching (for example, the
    /// backtracking limit was exceeded).
    RegexRuntime(String),
}

impl fmt::Display for FindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FindError::EmptyPattern => write!(f, "search pattern is empty"),
            FindError::InvalidRegex(msg) => write!(f, "invalid regular expression: {msg}"),
            FindError::RegexRuntime(msg) => write!(f, "regular expression matching failed: {msg}"),
        }
    }
}

impl std::error::Error for FindError {}

fn is_regex_meta_char(c: char) -> bool {
    matches!(
        c,
        '\\' | '.'
            | '+'
            | '*'
            | '?'
            | '('
            | ')'
            | '|'
            | '['
            | ']'
            | '{'
            | '}'
            | '^'
            | '$'
            | '#'
            | '&'
            | '-'
            | '~'
    )
}

/// Escape literal text so it matches exactly in both normal and `(?x)` mode.
fn push_quoted_literal(literal: &str, out: &mut String) {
    for c in literal.chars() {
        if is_regex_meta_char(c) {
            out.push('\\');
            out.push(c);
        } else if c.is_whitespace() {
            out.push_str(&format!("\\x{{{:X}}}", c as u32));
        } else {
            out.push(c);
        }
    }
}

/// Inline flag group at `start` (`(?flags)` or `(?flags:`), used to track
/// whether `(?x)` extended mode is active.
#[derive(Debug, Clone, Copy)]
struct InlineFlagGroup {
    extended: Option<bool>,
    scoped: bool,
    len: usize,
}

fn parse_inline_flag_group(pattern: &str, start: usize) -> Option<InlineFlagGroup> {
    let bytes = pattern.as_bytes();
    if bytes.get(start) != Some(&b'(') || bytes.get(start + 1) != Some(&b'?') {
        return None;
    }
    let mut i = start + 2;
    let mut negating = false;
    let mut extended = None;
    while i < bytes.len() {
        match bytes[i] {
            b'-' if !negating => {
                negating = true;
                i += 1;
            }
            b'i' | b'm' | b's' | b'U' | b'u' | b'R' | b'x' => {
                if bytes[i] == b'x' {
                    extended = Some(!negating);
                }
                i += 1;
            }
            b')' => {
                return Some(InlineFlagGroup {
                    extended,
                    scoped: false,
                    len: i + 1 - start,
                });
            }
            b':' => {
                return Some(InlineFlagGroup {
                    extended,
                    scoped: true,
                    len: i + 1 - start,
                });
            }
            _ => return None,
        }
    }
    None
}

/// Extended-mode (`(?x)`) scope: each group restores the previous mode on `)`.
#[derive(Debug, Clone, Default)]
struct ExtendedModeState {
    enabled: bool,
    stack: Vec<bool>,
}

impl ExtendedModeState {
    fn enter_group(&mut self) {
        self.stack.push(self.enabled);
    }

    fn exit_group(&mut self) {
        if let Some(previous) = self.stack.pop() {
            self.enabled = previous;
        }
    }

    fn apply(&mut self, group: InlineFlagGroup) {
        if group.scoped {
            self.enter_group();
        }
        if let Some(enabled) = group.extended {
            self.enabled = enabled;
        }
    }

    fn is_extended(&self) -> bool {
        self.enabled
    }
}

/// Byte offset of the end of a `# ...` comment in extended mode (the newline
/// itself is left for the caller).
fn extended_comment_end(pattern: &str, start: usize) -> usize {
    match pattern[start..].find('\n') {
        Some(offset) => start + offset,
        None => pattern.len(),
    }
}

/// Report whether `name` is a standard Unicode general category (`L`, `Lu`,
/// `Nd`, ...). These are passed through to `fancy-regex` unchanged instead of
/// being lowercased into Boost's single-letter POSIX class names (`L` ->
/// `lower`, `S` -> `space`).
fn is_unicode_general_category(name: &str) -> bool {
    matches!(
        name,
        "L" | "Lu"
            | "Ll"
            | "Lt"
            | "Lm"
            | "Lo"
            | "M"
            | "Mn"
            | "Mc"
            | "Me"
            | "N"
            | "Nd"
            | "Nl"
            | "No"
            | "P"
            | "Pc"
            | "Pd"
            | "Ps"
            | "Pe"
            | "Pi"
            | "Pf"
            | "Po"
            | "S"
            | "Sm"
            | "Sc"
            | "Sk"
            | "So"
            | "Z"
            | "Zs"
            | "Zl"
            | "Zp"
            | "C"
            | "Cc"
            | "Cf"
            | "Cs"
            | "Co"
            | "Cn"
    )
}

/// Expand a Boost.Regex character class name (`\h`, `\p{digit}`, ...) into
/// syntax understood by `fancy-regex`. Returns `None` for unknown names and
/// for standard Unicode general categories, which take precedence over
/// Boost's case-insensitive POSIX class names.
fn boost_class_expansion(name: &str, negated: bool) -> Option<&'static str> {
    if is_unicode_general_category(name) {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    let (positive, negative) = match lower.as_str() {
        "d" | "digit" => (r"\p{digit}", r"\P{digit}"),
        "s" | "space" => (r"\p{space}", r"\P{space}"),
        "l" | "lower" => (r"\p{lower}", r"\P{lower}"),
        "u" | "upper" => (r"\p{upper}", r"\P{upper}"),
        // `regex-syntax` has no aliases for these Boost class names; use its
        // `\w`/`\W` or explicit Unicode classes equivalent to Boost's POSIX
        // classifications.
        "w" | "word" => (r"\w", r"\W"),
        "alnum" => (r"[\p{L}\p{N}]", r"[^\p{L}\p{N}]"),
        "graph" => (r"[^\p{Z}\p{C}]", r"[\p{Z}\p{C}]"),
        "print" => (r"[^\p{C}\p{Zl}\p{Zp}]", r"[\p{C}\p{Zl}\p{Zp}]"),
        "punct" => (r"\p{punct}", r"\P{punct}"),
        "cntrl" => (r"\p{cntrl}", r"\P{cntrl}"),
        "blank" => (r"[\p{Zs}\t]", r"[^\p{Zs}\t]"),
        "xdigit" => (r"[0-9A-Fa-f]", r"[^0-9A-Fa-f]"),
        "h" => (r"[\x20\t]", r"[^\x20\t]"),
        "v" => (
            r"[\n\x0B\f\r\x{85}\x{2028}\x{2029}]",
            r"[^\n\x0B\f\r\x{85}\x{2028}\x{2029}]",
        ),
        "unicode" => (r"[\x{100}-\x{10FFFF}]", r"[^\x{100}-\x{10FFFF}]"),
        _ => return None,
    };
    Some(if negated { negative } else { positive })
}

fn format_unicode_range(start: u32, end: u32) -> String {
    if start == end {
        format!("\\x{{{start:X}}}")
    } else {
        format!("\\x{{{start:X}}}-\\x{{{end:X}}}")
    }
}

/// Format a Unicode block as a character-class expression. Inside a character
/// class the ranges are emitted without brackets; a negated block is emitted
/// as the complement over Unicode scalar values (excluding surrogates).
fn format_unicode_block(start: u32, end: u32, negated: bool, in_class: bool) -> String {
    let mut out = String::new();
    if in_class {
        if negated {
            const SCALAR_RANGES: [(u32, u32); 2] = [(0, 0xD7FF), (0xE000, 0x10FFFF)];
            for (scalar_start, scalar_end) in SCALAR_RANGES {
                if end < scalar_start || start > scalar_end {
                    out.push_str(&format_unicode_range(scalar_start, scalar_end));
                } else {
                    if start > scalar_start {
                        out.push_str(&format_unicode_range(scalar_start, start - 1));
                    }
                    if end < scalar_end {
                        out.push_str(&format_unicode_range(end + 1, scalar_end));
                    }
                }
            }
        } else {
            out.push_str(&format_unicode_range(start, end));
        }
    } else {
        out.push('[');
        if negated {
            out.push('^');
        }
        out.push_str(&format_unicode_range(start, end));
        out.push(']');
    }
    out
}

/// Normalize a `\p{In...}` / `\P{In...}` property name into an equivalent
/// `fancy-regex` class. Returns `None` for names that are not a known `In`
/// block or script alias, leaving the original spelling for `fancy-regex` to
/// reject as an unknown property.
///
/// Unicode loose matching ignores case, whitespace, hyphens and underscores.
/// Block names take precedence over script names, so `InGreek` denotes the
/// `Greek and Coptic` block (as in Perl/Oniguruma) while script-only names such
/// as `InCanadianAboriginal` fall back to the script property.
fn boost_in_property_expansion(name: &str, negated: bool, in_class: bool) -> Option<String> {
    let mut normalized = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            normalized.push(c.to_ascii_lowercase());
        } else if c == '-' || c == '_' || c.is_ascii_whitespace() {
            continue;
        } else {
            return None;
        }
    }
    let key = normalized.strip_prefix("in")?;
    if key.is_empty() {
        return None;
    }
    if let Some((start, end)) = unicode_blocks::lookup_block_range(key) {
        return Some(format_unicode_block(start, end, negated, in_class));
    }
    let script = unicode_blocks::lookup_script_name(key)?;
    Some(format!("\\{}{{{script}}}", if negated { 'P' } else { 'p' }))
}

/// Boost.Regex's default collating element names (`lookup_default_collate_name`
/// in `regex_traits_defaults.hpp`), indexed by character code 0..=127.
const BOOST_COLLATING_NAMES: [&str; 128] = [
    "NUL",
    "SOH",
    "STX",
    "ETX",
    "EOT",
    "ENQ",
    "ACK",
    "alert",
    "backspace",
    "tab",
    "newline",
    "vertical-tab",
    "form-feed",
    "carriage-return",
    "SO",
    "SI",
    "DLE",
    "DC1",
    "DC2",
    "DC3",
    "DC4",
    "NAK",
    "SYN",
    "ETB",
    "CAN",
    "EM",
    "SUB",
    "ESC",
    "IS4",
    "IS3",
    "IS2",
    "IS1",
    "space",
    "exclamation-mark",
    "quotation-mark",
    "number-sign",
    "dollar-sign",
    "percent-sign",
    "ampersand",
    "apostrophe",
    "left-parenthesis",
    "right-parenthesis",
    "asterisk",
    "plus-sign",
    "comma",
    "hyphen",
    "period",
    "slash",
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "colon",
    "semicolon",
    "less-than-sign",
    "equals-sign",
    "greater-than-sign",
    "question-mark",
    "commercial-at",
    "A",
    "B",
    "C",
    "D",
    "E",
    "F",
    "G",
    "H",
    "I",
    "J",
    "K",
    "L",
    "M",
    "N",
    "O",
    "P",
    "Q",
    "R",
    "S",
    "T",
    "U",
    "V",
    "W",
    "X",
    "Y",
    "Z",
    "left-square-bracket",
    "backslash",
    "right-square-bracket",
    "circumflex",
    "underscore",
    "grave-accent",
    "a",
    "b",
    "c",
    "d",
    "e",
    "f",
    "g",
    "h",
    "i",
    "j",
    "k",
    "l",
    "m",
    "n",
    "o",
    "p",
    "q",
    "r",
    "s",
    "t",
    "u",
    "v",
    "w",
    "x",
    "y",
    "z",
    "left-curly-bracket",
    "vertical-line",
    "right-curly-bracket",
    "tilde",
    "DEL",
];

/// Combining character ranges that Boost.Regex's `\X` uses
/// (`is_combining_implementation` in `regex_traits_defaults.hpp`).
const BOOST_COMBINING_RANGES: &str = concat!(
    r"\x{0300}-\x{0361}",
    r"\x{0483}-\x{0486}",
    r"\x{0903}",
    r"\x{093E}-\x{0940}",
    r"\x{0949}-\x{094C}",
    r"\x{0982}-\x{0983}",
    r"\x{09BE}-\x{09C0}",
    r"\x{09C7}-\x{09CC}",
    r"\x{09D7}",
    r"\x{0A3E}-\x{0A40}",
    r"\x{0A83}",
    r"\x{0ABE}-\x{0AC0}",
    r"\x{0AC9}-\x{0ACC}",
    r"\x{0B02}-\x{0B03}",
    r"\x{0B3E}",
    r"\x{0B40}",
    r"\x{0B47}-\x{0B4C}",
    r"\x{0B57}",
    r"\x{0B83}",
    r"\x{0BBE}-\x{0BBF}",
    r"\x{0BC1}-\x{0BCC}",
    r"\x{0BD7}",
    r"\x{0C01}-\x{0C03}",
    r"\x{0C41}-\x{0C44}",
    r"\x{0C82}-\x{0C83}",
    r"\x{0CBE}",
    r"\x{0CC0}-\x{0CC4}",
    r"\x{0CC7}-\x{0CCB}",
    r"\x{0CD5}-\x{0CD6}",
    r"\x{0D02}-\x{0D03}",
    r"\x{0D3E}-\x{0D40}",
    r"\x{0D46}-\x{0D4C}",
    r"\x{0D57}",
    r"\x{0F7F}",
    r"\x{20D0}-\x{20E1}",
    r"\x{3099}-\x{309A}",
    r"\x{FE20}-\x{FE23}",
);

/// Resolve a Boost.Regex `\N{name}` collating name to a single character.
/// Multi-character collating elements (such as `ch`) are rejected by Boost's
/// `\N{...}` parser too, so they are reported as unknown here.
fn boost_collating_char(name: &str) -> Option<char> {
    if let Some(index) = BOOST_COLLATING_NAMES
        .iter()
        .position(|entry| *entry == name)
    {
        return char::from_u32(index as u32);
    }
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) => Some(ch),
        _ => None,
    }
}

/// Resolve `\g{-N}` / `\g- N` relative backreference offsets against the
/// number of capture groups opened before the reference, matching Boost's
/// `1 + (m_mark_count - N)` formula.
fn boost_relative_backref_target(group_count: usize, offset: usize) -> Result<usize, FindError> {
    let target = group_count as i128 + 1 - offset as i128;
    usize::try_from(target).ok().filter(|t| *t > 0).ok_or_else(|| {
        FindError::InvalidRegex(format!(
            "relative backreference offset -{offset} refers to a group before the start of the pattern"
        ))
    })
}

/// Rewrite a Boost.Regex group extension that `fancy-regex` either rejects or
/// interprets differently into the equivalent `fancy-regex` form. Relative
/// recursion is resolved against `group_count` (the number of capture groups
/// opened before the extension); branch reset is rejected separately.
fn normalize_boost_group(
    pattern: &str,
    start: usize,
    group_count: usize,
) -> Result<Option<(usize, String)>, FindError> {
    let rest = &pattern[start + 2..];
    if rest.starts_with("R)") {
        return Ok(Some((start + 4, "(?P>0)".to_string())));
    }
    if let Some(after) = rest.strip_prefix('+') {
        let digits_len = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits_len > 0 && after.as_bytes().get(digits_len) == Some(&b')') {
            let digits = &after[..digits_len];
            let offset = digits.parse::<usize>().map_err(|_| {
                FindError::InvalidRegex(format!("relative recursion (?+{digits}) is out of range"))
            })?;
            if offset == 0 {
                return Err(FindError::InvalidRegex(
                    "relative recursion offset must be positive".to_string(),
                ));
            }
            let target = group_count.checked_add(offset).ok_or_else(|| {
                FindError::InvalidRegex(format!("relative recursion (?+{digits}) is out of range"))
            })?;
            let next = start + 2 + 1 + digits_len + 1;
            return Ok(Some((next, format!("(?P>{target})"))));
        }
    }
    if let Some(after) = rest.strip_prefix('-') {
        let digits_len = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits_len > 0 && after.as_bytes().get(digits_len) == Some(&b')') {
            let digits = &after[..digits_len];
            let offset = digits.parse::<usize>().map_err(|_| {
                FindError::InvalidRegex(format!("relative recursion (?-{digits}) is out of range"))
            })?;
            if offset > 0 {
                let target = group_count as i128 + 1 - offset as i128;
                if target <= 0 {
                    return Err(FindError::InvalidRegex(format!(
                        "relative recursion (?-{digits}) refers to a group before the start of the pattern"
                    )));
                }
                let next = start + 2 + 1 + digits_len + 1;
                return Ok(Some((next, format!("(?P>{target})"))));
            }
            // `(?-0)` is not relative recursion in Boost; let fancy-regex
            // reject it as an invalid flag group.
        }
    }
    let digits_len = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits_len > 0 && rest.as_bytes().get(digits_len) == Some(&b')') {
        let digits = &rest[..digits_len];
        return Ok(Some((start + 2 + digits_len + 1, format!("(?P>{digits})"))));
    }
    if let Some(after) = rest.strip_prefix('&')
        && let Some(close) = after.find(')')
    {
        let name = &after[..close];
        if !name.is_empty() && !name.contains('(') {
            return Ok(Some((start + 2 + 1 + close + 1, format!("(?P>{name})"))));
        }
    }
    Ok(None)
}

/// Normalize the Boost.Regex ECMAScript syntax that Notepad++ accepts but
/// `fancy-regex` rejects or interprets with a different meaning. Constructs
/// already supported with the same semantics are passed through unchanged.
fn normalize_boost_regex_core(pattern: &str) -> Result<String, FindError> {
    if !pattern.contains('\\') && !pattern.contains("(?") {
        return Ok(pattern.to_owned());
    }
    let bytes = pattern.as_bytes();
    let mut out = String::with_capacity(pattern.len());
    let mut i = 0usize;
    let mut class_depth = 0usize;
    let mut class_first = false;
    // Number of capture groups opened so far, used to resolve Boost's
    // relative backreferences and relative recursion.
    let mut group_count = 0usize;
    let mut extended = ExtendedModeState::default();

    while i < pattern.len() {
        let b = bytes[i];
        if b == b'\\' {
            if class_depth > 0 {
                class_first = false;
            }
            if i + 1 >= pattern.len() {
                out.push('\\');
                i += 1;
                continue;
            }
            let esc = bytes[i + 1];
            if !esc.is_ascii() {
                out.push('\\');
                i += 1;
                continue;
            }
            match esc {
                b'Q' => {
                    if class_depth > 0 {
                        // Boost treats \Q inside a character class as a literal Q.
                        out.push('Q');
                        i += 2;
                        continue;
                    }
                    let mut j = i + 2;
                    let mut literal = String::new();
                    loop {
                        if j >= pattern.len() {
                            break;
                        }
                        let ch = pattern[j..].chars().next().unwrap();
                        if ch == '\\' {
                            let k = j + 1;
                            if k >= pattern.len() {
                                return Err(FindError::InvalidRegex(
                                    "Unterminated \\Q...\\E sequence.".to_string(),
                                ));
                            }
                            let next = pattern[k..].chars().next().unwrap();
                            if next == 'E' {
                                j = k + 1;
                                break;
                            }
                            literal.push('\\');
                            j = k;
                        } else {
                            literal.push(ch);
                            j += ch.len_utf8();
                        }
                    }
                    push_quoted_literal(&literal, &mut out);
                    i = j;
                    continue;
                }
                b'E' => {
                    // Outside \Q...\E, Boost also treats \E as a literal E.
                    out.push('E');
                    i += 2;
                    continue;
                }
                b'C' => {
                    if class_depth > 0 {
                        out.push('C');
                    } else {
                        out.push('.');
                    }
                    i += 2;
                    continue;
                }
                b'X' => {
                    if class_depth > 0 {
                        // Boost's character class parser treats \X as a literal X.
                        out.push('X');
                    } else {
                        // Boost matches one non-combining character followed by
                        // any number of combining characters.
                        out.push_str("(?:[^");
                        out.push_str(BOOST_COMBINING_RANGES);
                        out.push_str("][");
                        out.push_str(BOOST_COMBINING_RANGES);
                        out.push_str("]*)");
                    }
                    i += 2;
                    continue;
                }
                b'h' | b'H' | b'v' | b'V' | b'l' | b'L' | b'u' | b'U' => {
                    let name = (esc | 32) as char;
                    let name = name.to_string();
                    let negated = esc.is_ascii_uppercase();
                    out.push_str(boost_class_expansion(&name, negated).unwrap());
                    i += 2;
                    continue;
                }
                b'p' | b'P' => {
                    let negated = esc == b'P';
                    if i + 2 < pattern.len() && bytes[i + 2] == b'{' {
                        if let Some(rel_close) = pattern[i + 3..].find('}') {
                            let close = i + 3 + rel_close;
                            let name = &pattern[i + 3..close];
                            if let Some(expanded) =
                                boost_in_property_expansion(name, negated, class_depth > 0)
                            {
                                out.push_str(&expanded);
                                i = close + 1;
                                continue;
                            }
                            if let Some(expanded) = boost_class_expansion(name, negated) {
                                out.push_str(expanded);
                                i = close + 1;
                                continue;
                            }
                            out.push('\\');
                            out.push(esc as char);
                            out.push('{');
                            out.push_str(name);
                            out.push('}');
                            i = close + 1;
                            continue;
                        }
                        out.push('\\');
                        out.push(esc as char);
                        i += 2;
                        continue;
                    }
                    if i + 2 < pattern.len() {
                        let ch = pattern[i + 2..].chars().next().unwrap();
                        if ch.is_ascii()
                            && let Some(expanded) = boost_class_expansion(&ch.to_string(), negated)
                        {
                            out.push_str(expanded);
                            i += 3;
                            continue;
                        }
                    }
                    out.push('\\');
                    out.push(esc as char);
                    i += 2;
                    continue;
                }
                b'0' => {
                    let mut j = i + 2;
                    let mut value = 0u32;
                    let mut count = 0usize;
                    while j < pattern.len() && count < 3 {
                        let d = bytes[j];
                        if (b'0'..=b'7').contains(&d) {
                            value = value * 8 + u32::from(d - b'0');
                            j += 1;
                            count += 1;
                        } else {
                            break;
                        }
                    }
                    out.push_str(&format!("\\x{{{value:X}}}"));
                    i = j;
                    continue;
                }
                b'c' => {
                    if i + 2 < pattern.len() && bytes[i + 2].is_ascii() {
                        let control = bytes[i + 2] % 32;
                        out.push_str(&format!("\\x{{{control:02X}}}"));
                        i += 3;
                    } else {
                        out.push('\\');
                        out.push('c');
                        i += 2;
                    }
                    continue;
                }
                b'N' => {
                    if i + 2 < pattern.len() && bytes[i + 2] == b'{' {
                        let Some(rel_close) = pattern[i + 3..].find('}') else {
                            return Err(FindError::InvalidRegex(
                                "unterminated \\N{...} named character escape".to_string(),
                            ));
                        };
                        let close = i + 3 + rel_close;
                        let name = &pattern[i + 3..close];
                        if let Some(ch) = boost_collating_char(name) {
                            out.push_str(&format!("\\x{{{:X}}}", ch as u32));
                            i = close + 1;
                            continue;
                        }
                        return Err(FindError::InvalidRegex(format!(
                            "unknown \\N{{{name}}} named character escape"
                        )));
                    }
                    // Boost rejects \N without a {name} list.
                    return Err(FindError::InvalidRegex(
                        "\\N must be followed by {name}".to_string(),
                    ));
                }
                b'g' => {
                    if class_depth > 0 {
                        out.push('g');
                        i += 2;
                        continue;
                    }
                    if i + 2 < pattern.len() && bytes[i + 2].is_ascii_digit() {
                        let mut j = i + 2;
                        while j < pattern.len() && bytes[j].is_ascii_digit() {
                            j += 1;
                        }
                        out.push_str(&format!("\\k<{}>", &pattern[i + 2..j]));
                        i = j;
                        continue;
                    }
                    if i + 2 < pattern.len() && bytes[i + 2] == b'-' {
                        let mut j = i + 3;
                        while j < pattern.len() && bytes[j].is_ascii_digit() {
                            j += 1;
                        }
                        if j > i + 3 {
                            let digits = &pattern[i + 3..j];
                            let offset = digits.parse::<usize>().map_err(|_| {
                                FindError::InvalidRegex(format!(
                                    "relative backreference offset -{digits} is out of range"
                                ))
                            })?;
                            let target = boost_relative_backref_target(group_count, offset)?;
                            out.push_str(&format!("\\k<{target}>"));
                            i = j;
                            continue;
                        }
                    }
                    if i + 2 < pattern.len() && matches!(bytes[i + 2], b'{' | b'<' | b'\'') {
                        let open = bytes[i + 2];
                        let close = match open {
                            b'{' => b'}',
                            b'<' => b'>',
                            _ => b'\'',
                        };
                        if let Some(rel) = pattern[i + 3..].find(close as char) {
                            let close_idx = i + 3 + rel;
                            let content = &pattern[i + 3..close_idx];
                            let numeric =
                                !content.is_empty() && content.bytes().all(|b| b.is_ascii_digit());
                            let relative = content.len() > 1
                                && content.starts_with('-')
                                && content[1..].bytes().all(|b| b.is_ascii_digit());
                            if numeric {
                                // Keep a delimited form so a following digit
                                // cannot merge into the group number.
                                out.push_str(&format!("\\k<{content}>"));
                                i = close_idx + 1;
                                continue;
                            }
                            if relative {
                                let digits = &content[1..];
                                let offset = digits.parse::<usize>().map_err(|_| {
                                    FindError::InvalidRegex(format!(
                                        "relative backreference offset -{digits} is out of range"
                                    ))
                                })?;
                                let target = boost_relative_backref_target(group_count, offset)?;
                                out.push_str(&format!("\\k<{target}>"));
                                i = close_idx + 1;
                                continue;
                            }
                            if !content.is_empty()
                                && !content.contains('>')
                                && !content.contains('\'')
                            {
                                if open == b'\'' {
                                    out.push_str("\\k'");
                                    out.push_str(content);
                                    out.push('\'');
                                } else {
                                    out.push_str("\\k<");
                                    out.push_str(content);
                                    out.push('>');
                                }
                                i = close_idx + 1;
                                continue;
                            }
                            out.push_str(&pattern[i..=close_idx]);
                            i = close_idx + 1;
                            continue;
                        }
                    }
                    out.push('\\');
                    out.push('g');
                    i += 2;
                    continue;
                }
                b'k' => {
                    if class_depth > 0 {
                        out.push('k');
                        i += 2;
                        continue;
                    }
                    if i + 2 < pattern.len() && bytes[i + 2] == b'-' {
                        let mut j = i + 3;
                        while j < pattern.len() && bytes[j].is_ascii_digit() {
                            j += 1;
                        }
                        if j > i + 3 {
                            let digits = &pattern[i + 3..j];
                            let offset = digits.parse::<usize>().map_err(|_| {
                                FindError::InvalidRegex(format!(
                                    "relative backreference offset -{digits} is out of range"
                                ))
                            })?;
                            let target = boost_relative_backref_target(group_count, offset)?;
                            out.push_str(&format!("\\k<{target}>"));
                            i = j;
                            continue;
                        }
                    }
                    if i + 2 < pattern.len() && matches!(bytes[i + 2], b'<' | b'\'' | b'{') {
                        let open = bytes[i + 2];
                        let close = match open {
                            b'{' => b'}',
                            b'<' => b'>',
                            _ => b'\'',
                        };
                        if let Some(rel) = pattern[i + 3..].find(close as char) {
                            let close_idx = i + 3 + rel;
                            let content = &pattern[i + 3..close_idx];
                            let relative = content.len() > 1
                                && content.starts_with('-')
                                && content[1..].bytes().all(|b| b.is_ascii_digit());
                            if relative {
                                let digits = &content[1..];
                                let offset = digits.parse::<usize>().map_err(|_| {
                                    FindError::InvalidRegex(format!(
                                        "relative backreference offset -{digits} is out of range"
                                    ))
                                })?;
                                let target = boost_relative_backref_target(group_count, offset)?;
                                out.push_str(&format!("\\k<{target}>"));
                                i = close_idx + 1;
                                continue;
                            }
                            if open == b'{' {
                                out.push_str("\\k<");
                                out.push_str(content);
                                out.push('>');
                                i = close_idx + 1;
                                continue;
                            }
                        }
                    }
                    out.push('\\');
                    out.push('k');
                    i += 2;
                    continue;
                }
                _ => {
                    if class_depth > 0 {
                        if esc.is_ascii_alphabetic()
                            && !matches!(
                                esc,
                                b'a' | b'b'
                                    | b'd'
                                    | b'D'
                                    | b'e'
                                    | b'f'
                                    | b'n'
                                    | b'r'
                                    | b's'
                                    | b'S'
                                    | b't'
                                    | b'w'
                                    | b'W'
                                    | b'x'
                            )
                        {
                            out.push(esc as char);
                        } else {
                            out.push('\\');
                            out.push(esc as char);
                        }
                    } else if matches!(
                        esc,
                        b'F' | b'I'
                            | b'J'
                            | b'M'
                            | b'O'
                            | b'T'
                            | b'Y'
                            | b'i'
                            | b'j'
                            | b'm'
                            | b'o'
                            | b'q'
                            | b'y'
                    ) {
                        // Boost treats these escapes as literal characters.
                        out.push(esc as char);
                    } else {
                        out.push('\\');
                        out.push(esc as char);
                    }
                    i += 2;
                    continue;
                }
            }
        }
        if b == b'[' {
            class_depth += 1;
            class_first = true;
            out.push('[');
            i += 1;
            continue;
        }
        if b == b']' {
            if class_depth > 0 {
                if class_first {
                    out.push(']');
                    class_first = false;
                } else {
                    class_depth -= 1;
                    out.push(']');
                }
            } else {
                out.push(']');
            }
            i += 1;
            continue;
        }
        if class_depth > 0 {
            if class_first && b == b'^' {
                out.push('^');
                i += 1;
                continue;
            }
            class_first = false;
            let ch = pattern[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if extended.is_extended() && b == b'#' {
            let end = extended_comment_end(pattern, i);
            out.push_str(&pattern[i..end]);
            i = end;
            continue;
        }
        if b == b'(' {
            if i + 1 < pattern.len() && bytes[i + 1] == b'?' {
                if pattern[i..].starts_with("(?#") {
                    let mut j = i + 3;
                    while j < pattern.len() {
                        if bytes[j] == b'\\' {
                            j = (j + 2).min(pattern.len());
                        } else if bytes[j] == b')' {
                            j += 1;
                            break;
                        } else {
                            j += 1;
                        }
                    }
                    out.push_str(&pattern[i..j]);
                    i = j;
                    continue;
                }
                if pattern[i..].starts_with("(?|") {
                    return Err(FindError::InvalidRegex(
                        "branch reset groups (?|...) are not supported".to_string(),
                    ));
                }
                if pattern[i..].starts_with("(?(R") {
                    let next = bytes.get(i + 4).copied();
                    if matches!(next, Some(b')' | b'&')) || next.is_some_and(|b| b.is_ascii_digit())
                    {
                        return Err(FindError::InvalidRegex(
                            "recursive conditions (?(R...)) are not supported".to_string(),
                        ));
                    }
                }
                if let Some((next, replacement)) = normalize_boost_group(pattern, i, group_count)? {
                    out.push_str(&replacement);
                    i = next;
                    continue;
                }
                if let Some(flags) = parse_inline_flag_group(pattern, i) {
                    extended.apply(flags);
                    out.push_str(&pattern[i..i + flags.len]);
                    i += flags.len;
                    continue;
                }
                let is_named_capture = pattern[i..].starts_with("(?P<")
                    || pattern[i..].starts_with("(?'")
                    || (pattern[i..].starts_with("(?<")
                        && !pattern[i..].starts_with("(?<=")
                        && !pattern[i..].starts_with("(?<!"));
                if is_named_capture {
                    group_count += 1;
                }
                extended.enter_group();
            } else {
                group_count += 1;
                extended.enter_group();
            }
        }
        if b == b')' {
            extended.exit_group();
            out.push(')');
            i += 1;
            continue;
        }
        let ch = pattern[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    Ok(out)
}

/// Mapping from Boost's logical capture numbers (where branch reset `(?|...)`
/// alternatives reuse the same numbers) to `fancy-regex`'s physical capture
/// numbers, plus the same mapping for named captures.
#[derive(Debug, Clone, Default)]
struct BranchResetCaptureMap {
    logical_to_physical: Vec<Vec<usize>>,
    name_to_physical: HashMap<String, Vec<usize>>,
}

/// Whether `pattern` contains an actual branch reset group outside character
/// classes, `\Q...\E` quotes and `(?#...)` comments.
fn pattern_has_branch_reset(pattern: &str) -> bool {
    if !pattern.contains("(?|") {
        return false;
    }
    let bytes = pattern.as_bytes();
    let mut i = 0usize;
    let mut class_depth = 0usize;
    let mut class_first = false;
    let mut extended = ExtendedModeState::default();
    while i < pattern.len() {
        let b = bytes[i];
        if b == b'\\' {
            if i + 1 >= pattern.len() {
                break;
            }
            let esc = bytes[i + 1];
            if !esc.is_ascii() {
                i += 1;
                continue;
            }
            if class_depth > 0 {
                class_first = false;
                i += 2;
                continue;
            }
            if esc == b'Q' {
                let mut j = i + 2;
                while j < pattern.len() {
                    let ch = pattern[j..].chars().next().unwrap();
                    if ch == '\\' {
                        if j + 1 >= pattern.len() {
                            j = pattern.len();
                            break;
                        }
                        let next = pattern[j + 1..].chars().next().unwrap();
                        if next == 'E' {
                            j += 2;
                            break;
                        }
                        j += 1;
                    } else {
                        j += ch.len_utf8();
                    }
                }
                i = j;
                continue;
            }
            i += 2;
            continue;
        }
        if b == b'[' {
            class_depth += 1;
            class_first = true;
            i += 1;
            continue;
        }
        if b == b']' {
            if class_depth > 0 {
                if class_first {
                    class_first = false;
                } else {
                    class_depth -= 1;
                }
            }
            i += 1;
            continue;
        }
        if class_depth > 0 {
            if class_first && b == b'^' {
                i += 1;
                continue;
            }
            class_first = false;
            let ch = pattern[i..].chars().next().unwrap();
            i += ch.len_utf8();
            continue;
        }
        if extended.is_extended() && b == b'#' {
            i = extended_comment_end(pattern, i);
            continue;
        }
        if pattern[i..].starts_with("(?#") {
            let mut j = i + 3;
            while j < pattern.len() {
                if bytes[j] == b'\\' {
                    j = (j + 2).min(pattern.len());
                } else if bytes[j] == b')' {
                    j += 1;
                    break;
                } else {
                    j += 1;
                }
            }
            i = j;
            continue;
        }
        if pattern[i..].starts_with("(?|") {
            return true;
        }
        if b == b'(' {
            if let Some(flags) = parse_inline_flag_group(pattern, i) {
                extended.apply(flags);
                i += flags.len;
                continue;
            }
            extended.enter_group();
        } else if b == b')' {
            extended.exit_group();
        }
        let ch = pattern[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }
    false
}

/// Whether the quantifier at the start of `rest` can execute its atom more
/// than once. Returns `false` for optional/fixed-zero-or-one quantifiers.
fn quantifier_repeats(rest: &str) -> bool {
    let bytes = rest.as_bytes();
    match bytes.first() {
        Some(b'*') | Some(b'+') => true,
        Some(b'?') => false,
        Some(b'{') => {
            let mut j = 1usize;
            let min_start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let min = if j > min_start {
                rest[min_start..j].parse::<usize>().ok()
            } else {
                None
            };
            if j < bytes.len() && bytes[j] == b'}' {
                return min.is_some_and(|m| m > 1);
            }
            if j < bytes.len() && bytes[j] == b',' {
                j += 1;
                let max_start = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'}' {
                    if j == max_start {
                        return true;
                    }
                    return rest[max_start..j].parse::<usize>().map_or(true, |m| m > 1);
                }
            }
            false
        }
        _ => false,
    }
}

/// Length of a Boost recursion/subroutine extension at the start of `rest`
/// (`(?R)`, `(?N)`, `(?+N)`, `(?-N)`, `(?&name)`), if any.
fn boost_recursion_ext_len(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    if rest.starts_with("(?R)") {
        return Some(4);
    }
    if bytes.starts_with(b"(?+") || bytes.starts_with(b"(?-") {
        let mut j = 3usize;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > 3 && bytes.get(j) == Some(&b')') {
            return Some(j + 1);
        }
    }
    if bytes.starts_with(b"(?") && bytes.get(2).is_some_and(|b| b.is_ascii_digit()) {
        let mut j = 2usize;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if bytes.get(j) == Some(&b')') {
            return Some(j + 1);
        }
    }
    if let Some(after) = rest.strip_prefix("(?&")
        && let Some(close) = after.find(')')
    {
        let name = &after[..close];
        if !name.is_empty() && !name.contains('(') {
            return Some(3 + close + 1);
        }
    }
    None
}

enum BranchResetFrame {
    Group {
        contains_branch_reset: bool,
    },
    ConditionExpr {
        contains_branch_reset: bool,
    },
    BranchReset {
        base_logical: usize,
        max_logical: usize,
        snapshot_active: HashMap<usize, Vec<usize>>,
        accumulated: HashMap<usize, Vec<usize>>,
    },
}

struct BranchResetRewriter<'a> {
    pattern: &'a str,
    bytes: &'a [u8],
    out: String,
    logical_count: usize,
    physical_count: usize,
    active: HashMap<usize, Vec<usize>>,
    names: HashMap<String, Vec<usize>>,
    names_in_branch_reset: HashSet<String>,
    frames: Vec<BranchResetFrame>,
    has_branch_reset: bool,
    has_recursion: bool,
    class_depth: usize,
    class_first: bool,
    extended: ExtendedModeState,
}

impl<'a> BranchResetRewriter<'a> {
    fn new(pattern: &'a str) -> Self {
        Self {
            pattern,
            bytes: pattern.as_bytes(),
            out: String::with_capacity(pattern.len()),
            logical_count: 0,
            physical_count: 0,
            active: HashMap::new(),
            names: HashMap::new(),
            names_in_branch_reset: HashSet::new(),
            frames: Vec::new(),
            has_branch_reset: false,
            has_recursion: false,
            class_depth: 0,
            class_first: false,
            extended: ExtendedModeState::default(),
        }
    }

    fn push_group_frame(&mut self, frame: BranchResetFrame) {
        self.extended.enter_group();
        self.frames.push(frame);
    }

    fn pop_group_frame(&mut self) -> Option<BranchResetFrame> {
        let frame = self.frames.pop();
        if frame.is_some() {
            self.extended.exit_group();
        }
        frame
    }

    fn in_branch_reset(&self) -> bool {
        self.frames
            .iter()
            .any(|frame| matches!(frame, BranchResetFrame::BranchReset { .. }))
    }

    fn mark_parent_contains_branch_reset(&mut self) {
        if let Some(frame) = self.frames.last_mut() {
            match frame {
                BranchResetFrame::Group {
                    contains_branch_reset,
                }
                | BranchResetFrame::ConditionExpr {
                    contains_branch_reset,
                } => *contains_branch_reset = true,
                BranchResetFrame::BranchReset { .. } => {}
            }
        }
    }

    fn register_capture(&mut self, name: Option<&str>) -> Result<(), FindError> {
        self.logical_count += 1;
        self.physical_count += 1;
        let logical = self.logical_count;
        let physical = self.physical_count;
        self.active.insert(logical, vec![physical]);
        if let Some(name) = name {
            let entry = self.names.entry(name.to_string()).or_default();
            if let Some(other) = entry.iter().find(|&&existing| existing != logical) {
                return Err(FindError::InvalidRegex(format!(
                    "capture group name '{name}' is reused for group {other} and group {logical} across a branch reset group"
                )));
            }
            if !entry.contains(&logical) {
                entry.push(logical);
            }
            if self.in_branch_reset() {
                self.names_in_branch_reset.insert(name.to_string());
            }
        }
        Ok(())
    }

    fn physicals_for_logical(&self, logical: usize) -> Vec<usize> {
        self.active.get(&logical).cloned().unwrap_or_default()
    }

    fn physicals_for_name(&self, name: &str) -> Vec<usize> {
        let mut physicals = Vec::new();
        if let Some(logicals) = self.names.get(name) {
            for logical in logicals {
                if let Some(list) = self.active.get(logical) {
                    for &physical in list {
                        if !physicals.contains(&physical) {
                            physicals.push(physical);
                        }
                    }
                }
            }
        }
        physicals
    }

    fn format_backref(&self, physicals: &[usize]) -> String {
        if physicals.len() == 1 {
            return format!("\\k<{}>", physicals[0]);
        }
        let mut out = String::from("(?:");
        for (index, physical) in physicals.iter().enumerate() {
            if index > 0 {
                out.push('|');
            }
            out.push_str(&format!("\\k<{physical}>"));
        }
        out.push(')');
        out
    }

    /// Rewrite an absolute numeric backreference to `logical` if its physical
    /// group list differs from the identity `[logical]`. Returns `None` when
    /// the original spelling is still valid and can be left for the core
    /// normalizer.
    fn rewrite_absolute_backref(&self, logical: usize) -> Option<String> {
        let physicals = self.physicals_for_logical(logical);
        if physicals.is_empty() {
            return None;
        }
        if physicals.len() == 1 && physicals[0] == logical {
            return None;
        }
        Some(self.format_backref(&physicals))
    }

    fn rewrite_relative_backref(&self, offset: usize) -> Result<String, FindError> {
        let logical = boost_relative_backref_target(self.logical_count, offset)?;
        let physicals = self.physicals_for_logical(logical);
        if physicals.is_empty() {
            return Err(FindError::InvalidRegex(format!(
                "relative backreference refers to group {logical}, which is not available here"
            )));
        }
        Ok(self.format_backref(&physicals))
    }

    fn check_no_repeat_after(&self, mut pos: usize, what: &str) -> Result<(), FindError> {
        loop {
            if pos < self.bytes.len() {
                let ch = self.pattern[pos..].chars().next().unwrap();
                if ch.is_whitespace() {
                    pos += ch.len_utf8();
                    continue;
                }
                if self.extended.is_extended() && ch == '#' {
                    pos = extended_comment_end(self.pattern, pos);
                    continue;
                }
            }
            if self.pattern[pos..].starts_with("(?#") {
                let mut j = pos + 3;
                while j < self.bytes.len() {
                    if self.bytes[j] == b'\\' {
                        j = (j + 2).min(self.bytes.len());
                    } else if self.bytes[j] == b')' {
                        j += 1;
                        break;
                    } else {
                        j += 1;
                    }
                }
                pos = j;
                continue;
            }
            break;
        }
        if quantifier_repeats(&self.pattern[pos..]) {
            return Err(FindError::InvalidRegex(format!(
                "{what} is repeated; branch reset groups (?|...) are only supported when matched at most once"
            )));
        }
        Ok(())
    }

    fn copy_quoted_sequence(&mut self, start: usize) -> usize {
        let mut j = start + 2;
        while j < self.pattern.len() {
            let ch = self.pattern[j..].chars().next().unwrap();
            if ch == '\\' {
                if j + 1 >= self.pattern.len() {
                    j = self.pattern.len();
                    break;
                }
                let next = self.pattern[j + 1..].chars().next().unwrap();
                if next == 'E' {
                    j += 2;
                    break;
                }
                j += 1;
            } else {
                j += ch.len_utf8();
            }
        }
        j
    }

    fn scan_g_escape(&mut self, start: usize) -> Result<usize, FindError> {
        let bytes = self.bytes;
        if start + 2 < self.pattern.len() && bytes[start + 2].is_ascii_digit() {
            let mut j = start + 2;
            while j < self.pattern.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let digits = &self.pattern[start + 2..j];
            if let Ok(logical) = digits.parse::<usize>()
                && let Some(replacement) = self.rewrite_absolute_backref(logical)
            {
                self.out.push_str(&replacement);
            } else {
                self.out.push_str(&self.pattern[start..j]);
            }
            return Ok(j);
        }
        if start + 2 < self.pattern.len() && bytes[start + 2] == b'-' {
            let mut j = start + 3;
            while j < self.pattern.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > start + 3 {
                let digits = &self.pattern[start + 3..j];
                let offset = digits.parse::<usize>().map_err(|_| {
                    FindError::InvalidRegex(format!(
                        "relative backreference offset -{digits} is out of range"
                    ))
                })?;
                let replacement = self.rewrite_relative_backref(offset)?;
                self.out.push_str(&replacement);
                return Ok(j);
            }
        }
        if start + 2 < self.pattern.len() && matches!(bytes[start + 2], b'{' | b'<' | b'\'') {
            let open = bytes[start + 2];
            let close = match open {
                b'{' => b'}',
                b'<' => b'>',
                _ => b'\'',
            };
            if let Some(rel) = self.pattern[start + 3..].find(close as char) {
                let close_idx = start + 3 + rel;
                let content = &self.pattern[start + 3..close_idx];
                if !content.is_empty()
                    && content.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(logical) = content.parse::<usize>()
                {
                    if let Some(replacement) = self.rewrite_absolute_backref(logical) {
                        self.out.push_str(&replacement);
                    } else {
                        self.out.push_str(&self.pattern[start..=close_idx]);
                    }
                    return Ok(close_idx + 1);
                }
                let relative = content.len() > 1
                    && content.starts_with('-')
                    && content[1..].bytes().all(|b| b.is_ascii_digit());
                if relative {
                    let digits = &content[1..];
                    let offset = digits.parse::<usize>().map_err(|_| {
                        FindError::InvalidRegex(format!(
                            "relative backreference offset -{digits} is out of range"
                        ))
                    })?;
                    let replacement = self.rewrite_relative_backref(offset)?;
                    self.out.push_str(&replacement);
                    return Ok(close_idx + 1);
                }
                if !content.is_empty() && self.names_in_branch_reset.contains(content) {
                    let physicals = self.physicals_for_name(content);
                    if !physicals.is_empty() {
                        self.out.push_str(&self.format_backref(&physicals));
                        return Ok(close_idx + 1);
                    }
                }
                self.out.push_str(&self.pattern[start..=close_idx]);
                return Ok(close_idx + 1);
            }
        }
        self.out.push('\\');
        self.out.push('g');
        Ok(start + 2)
    }

    fn scan_k_escape(&mut self, start: usize) -> Result<usize, FindError> {
        let bytes = self.bytes;
        if start + 2 < self.pattern.len() && bytes[start + 2] == b'-' {
            let mut j = start + 3;
            while j < self.pattern.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > start + 3 {
                let digits = &self.pattern[start + 3..j];
                let offset = digits.parse::<usize>().map_err(|_| {
                    FindError::InvalidRegex(format!(
                        "relative backreference offset -{digits} is out of range"
                    ))
                })?;
                let replacement = self.rewrite_relative_backref(offset)?;
                self.out.push_str(&replacement);
                return Ok(j);
            }
        }
        if start + 2 < self.pattern.len() && matches!(bytes[start + 2], b'{' | b'<' | b'\'') {
            let open = bytes[start + 2];
            let close = match open {
                b'{' => b'}',
                b'<' => b'>',
                _ => b'\'',
            };
            if let Some(rel) = self.pattern[start + 3..].find(close as char) {
                let close_idx = start + 3 + rel;
                let content = &self.pattern[start + 3..close_idx];
                let relative = content.len() > 1
                    && content.starts_with('-')
                    && content[1..].bytes().all(|b| b.is_ascii_digit());
                if relative {
                    let digits = &content[1..];
                    let offset = digits.parse::<usize>().map_err(|_| {
                        FindError::InvalidRegex(format!(
                            "relative backreference offset -{digits} is out of range"
                        ))
                    })?;
                    let replacement = self.rewrite_relative_backref(offset)?;
                    self.out.push_str(&replacement);
                    return Ok(close_idx + 1);
                }
                if !content.is_empty()
                    && content.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(logical) = content.parse::<usize>()
                {
                    if let Some(replacement) = self.rewrite_absolute_backref(logical) {
                        self.out.push_str(&replacement);
                    } else {
                        self.out.push_str(&self.pattern[start..=close_idx]);
                    }
                    return Ok(close_idx + 1);
                }
                if !content.is_empty() && self.names_in_branch_reset.contains(content) {
                    let physicals = self.physicals_for_name(content);
                    if !physicals.is_empty() {
                        self.out.push_str(&self.format_backref(&physicals));
                        return Ok(close_idx + 1);
                    }
                }
                self.out.push_str(&self.pattern[start..=close_idx]);
                return Ok(close_idx + 1);
            }
        }
        self.out.push('\\');
        self.out.push('k');
        Ok(start + 2)
    }

    fn scan_escape(&mut self, start: usize) -> Result<usize, FindError> {
        if start + 1 >= self.pattern.len() {
            self.out.push('\\');
            return Ok(start + 1);
        }
        let bytes = self.bytes;
        let esc = bytes[start + 1];
        if !esc.is_ascii() {
            self.out.push('\\');
            return Ok(start + 1);
        }
        match esc {
            b'Q' => {
                let end = self.copy_quoted_sequence(start);
                self.out.push_str(&self.pattern[start..end]);
                Ok(end)
            }
            b'g' => self.scan_g_escape(start),
            b'k' => self.scan_k_escape(start),
            b'1'..=b'9' => {
                let mut j = start + 1;
                while j < self.pattern.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                let digits = &self.pattern[start + 1..j];
                if let Ok(logical) = digits.parse::<usize>()
                    && let Some(replacement) = self.rewrite_absolute_backref(logical)
                {
                    self.out.push_str(&replacement);
                    return Ok(j);
                }
                self.out.push_str(&self.pattern[start..j]);
                Ok(j)
            }
            b'c' => {
                let end = if start + 2 < self.pattern.len() && bytes[start + 2].is_ascii() {
                    start + 3
                } else {
                    start + 2
                };
                self.out.push_str(&self.pattern[start..end]);
                Ok(end)
            }
            b'p' | b'P' | b'N' | b'x' | b'u' | b'U' => {
                if start + 2 < self.pattern.len()
                    && bytes[start + 2] == b'{'
                    && let Some(rel) = self.pattern[start + 3..].find('}')
                {
                    let end = start + 3 + rel + 1;
                    self.out.push_str(&self.pattern[start..end]);
                    return Ok(end);
                }
                self.out.push_str(&self.pattern[start..start + 2]);
                Ok(start + 2)
            }
            _ => {
                self.out.push_str(&self.pattern[start..start + 2]);
                Ok(start + 2)
            }
        }
    }

    fn handle_named_capture(
        &mut self,
        start: usize,
        name_offset: usize,
        delimiter: char,
    ) -> Result<usize, FindError> {
        let name_start = start + name_offset;
        let Some(rel) = self.pattern[name_start..].find(delimiter) else {
            return Err(FindError::InvalidRegex(
                "unterminated named capture group".to_string(),
            ));
        };
        let close = name_start + rel;
        let name = &self.pattern[name_start..close];
        if name.is_empty() {
            return Err(FindError::InvalidRegex(
                "empty capture group name".to_string(),
            ));
        }
        let inside = self.in_branch_reset();
        self.register_capture(Some(name))?;
        self.push_group_frame(BranchResetFrame::Group {
            contains_branch_reset: false,
        });
        if inside {
            // Branch-reset named groups are turned into plain numbered groups so
            // fancy-regex cannot resolve duplicate names to a single branch.
            self.out.push('(');
        } else {
            self.out.push_str(&self.pattern[start..=close]);
        }
        Ok(close + 1)
    }

    fn handle_named_backref_extension(&mut self, start: usize) -> Result<usize, FindError> {
        let name_start = start + 4;
        let Some(rel) = self.pattern[name_start..].find(')') else {
            return Err(FindError::InvalidRegex(
                "unterminated (?P=name) backreference".to_string(),
            ));
        };
        let close = name_start + rel;
        let name = &self.pattern[name_start..close];
        if self.names_in_branch_reset.contains(name) {
            let physicals = self.physicals_for_name(name);
            if !physicals.is_empty() {
                self.out.push_str(&self.format_backref(&physicals));
                return Ok(close + 1);
            }
        }
        self.out.push_str(&self.pattern[start..=close]);
        Ok(close + 1)
    }

    fn handle_conditional(&mut self, start: usize) -> Result<usize, FindError> {
        let target_start = start + 3;
        if target_start >= self.pattern.len() {
            return Err(FindError::InvalidRegex(
                "unterminated conditional group".to_string(),
            ));
        }
        if self.pattern[start..].starts_with("(?(R") {
            let next = self.bytes.get(start + 4).copied();
            if matches!(next, Some(b')' | b'&')) || next.is_some_and(|b| b.is_ascii_digit()) {
                return Err(FindError::InvalidRegex(
                    "recursive conditions (?(R...)) are not supported".to_string(),
                ));
            }
        }
        let first = self.pattern[target_start..].chars().next().unwrap();
        if first == '\'' || first == '<' {
            let close_quote = if first == '\'' { '\'' } else { '>' };
            let after_open = target_start + 1;
            let Some(rel) = self.pattern[after_open..].find(close_quote) else {
                return Err(FindError::InvalidRegex(
                    "unterminated conditional group name".to_string(),
                ));
            };
            let close_q = after_open + rel;
            if !self.pattern[close_q + 1..].starts_with(')') {
                return Err(FindError::InvalidRegex(
                    "malformed conditional group target".to_string(),
                ));
            }
            let name = &self.pattern[after_open..close_q];
            let end = close_q + 2;
            let mut rewritten = None;
            if self.names_in_branch_reset.contains(name) {
                let physicals = self.physicals_for_name(name);
                if physicals.len() == 1 {
                    rewritten = Some(physicals[0].to_string());
                } else if physicals.len() > 1 {
                    return Err(FindError::InvalidRegex(format!(
                        "conditional on branch reset group '{name}' with multiple capture slots is not supported"
                    )));
                }
            }
            if let Some(physical) = rewritten {
                self.out.push_str("(?(");
                self.out.push_str(&physical);
                self.out.push(')');
            } else {
                self.out.push_str(&self.pattern[start..end]);
            }
            self.push_group_frame(BranchResetFrame::Group {
                contains_branch_reset: false,
            });
            return Ok(end);
        }
        if first == '+' || first == '-' || first.is_ascii_digit() {
            let mut j = target_start;
            let sign = match self.bytes[j] {
                b'+' => {
                    j += 1;
                    Some(b'+')
                }
                b'-' => {
                    j += 1;
                    Some(b'-')
                }
                _ => None,
            };
            let digits_start = j;
            while j < self.pattern.len() && self.bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > digits_start && self.bytes.get(j) == Some(&b')') {
                let digits = &self.pattern[digits_start..j];
                let amount = digits.parse::<usize>().map_err(|_| {
                    FindError::InvalidRegex(format!(
                        "conditional group reference {digits} is out of range"
                    ))
                })?;
                let logical_i128 = match sign {
                    Some(b'+') => self.logical_count as i128 + amount as i128,
                    Some(b'-') => self.logical_count as i128 + 1 - amount as i128,
                    _ => amount as i128,
                };
                let logical = usize::try_from(logical_i128)
                    .ok()
                    .filter(|&v| v > 0)
                    .ok_or_else(|| {
                        FindError::InvalidRegex(
                            "conditional group reference is out of range".to_string(),
                        )
                    })?;
                let end = j + 1;
                let physicals = self.physicals_for_logical(logical);
                if physicals.is_empty() {
                    return Err(FindError::InvalidRegex(format!(
                        "conditional group reference {logical} cannot be resolved with branch reset groups"
                    )));
                }
                if physicals.len() > 1 {
                    return Err(FindError::InvalidRegex(format!(
                        "conditional on branch reset group {logical} with multiple capture slots is not supported"
                    )));
                }
                let physical = physicals[0];
                if sign.is_none() && physical == logical {
                    self.out.push_str(&self.pattern[start..end]);
                } else {
                    self.out.push_str("(?(");
                    self.out.push_str(&physical.to_string());
                    self.out.push(')');
                }
                self.push_group_frame(BranchResetFrame::Group {
                    contains_branch_reset: false,
                });
                return Ok(end);
            }
        }
        // Condition is an arbitrary expression such as `(?((?=...))...)`.
        self.out.push_str("(?(");
        self.push_group_frame(BranchResetFrame::Group {
            contains_branch_reset: false,
        });
        self.push_group_frame(BranchResetFrame::ConditionExpr {
            contains_branch_reset: false,
        });
        Ok(target_start)
    }

    fn handle_open_paren(&mut self, start: usize) -> Result<usize, FindError> {
        if start + 1 >= self.pattern.len() {
            self.out.push('(');
            return Ok(start + 1);
        }
        if self.bytes[start + 1] != b'?' {
            self.register_capture(None)?;
            self.push_group_frame(BranchResetFrame::Group {
                contains_branch_reset: false,
            });
            self.out.push('(');
            return Ok(start + 1);
        }
        let rest = &self.pattern[start..];
        if rest.starts_with("(?#") {
            let mut j = start + 3;
            while j < self.pattern.len() {
                if self.bytes[j] == b'\\' {
                    j = (j + 2).min(self.pattern.len());
                } else if self.bytes[j] == b')' {
                    j += 1;
                    break;
                } else {
                    j += 1;
                }
            }
            self.out.push_str(&self.pattern[start..j]);
            return Ok(j);
        }
        if rest.starts_with("(?|") {
            self.has_branch_reset = true;
            self.push_group_frame(BranchResetFrame::BranchReset {
                base_logical: self.logical_count,
                max_logical: 0,
                snapshot_active: self.active.clone(),
                accumulated: HashMap::new(),
            });
            self.out.push_str("(?:");
            return Ok(start + 3);
        }
        if rest.starts_with("(?(") {
            return self.handle_conditional(start);
        }
        if rest.starts_with("(?P<") {
            return self.handle_named_capture(start, 4, '>');
        }
        if rest.starts_with("(?P=") {
            return self.handle_named_backref_extension(start);
        }
        if rest.starts_with("(?P>") {
            self.has_recursion = true;
            let Some(rel) = self.pattern[start + 4..].find(')') else {
                return Err(FindError::InvalidRegex(
                    "unterminated subroutine call".to_string(),
                ));
            };
            let end = start + 4 + rel + 1;
            self.out.push_str(&self.pattern[start..end]);
            return Ok(end);
        }
        if rest.starts_with("(?'") {
            return self.handle_named_capture(start, 3, '\'');
        }
        if rest.starts_with("(?<") && !rest.starts_with("(?<=") && !rest.starts_with("(?<!") {
            return self.handle_named_capture(start, 3, '>');
        }
        if let Some(len) = boost_recursion_ext_len(rest) {
            self.has_recursion = true;
            self.out.push_str(&self.pattern[start..start + len]);
            return Ok(start + len);
        }
        if let Some(flags) = parse_inline_flag_group(self.pattern, start) {
            self.extended.apply(flags);
            if flags.scoped {
                self.frames.push(BranchResetFrame::Group {
                    contains_branch_reset: false,
                });
            }
            self.out.push_str(&self.pattern[start..start + flags.len]);
            return Ok(start + flags.len);
        }
        self.push_group_frame(BranchResetFrame::Group {
            contains_branch_reset: false,
        });
        self.out.push('(');
        Ok(start + 1)
    }

    fn handle_close_paren(&mut self, start: usize) -> Result<usize, FindError> {
        match self.pop_group_frame() {
            Some(BranchResetFrame::ConditionExpr {
                contains_branch_reset,
            }) => {
                self.out.push(')');
                if contains_branch_reset {
                    self.mark_parent_contains_branch_reset();
                }
            }
            Some(BranchResetFrame::Group {
                contains_branch_reset,
            }) => {
                self.out.push(')');
                let next = start + 1;
                if contains_branch_reset {
                    self.check_no_repeat_after(next, "a group containing a branch reset")?;
                    self.mark_parent_contains_branch_reset();
                }
            }
            Some(BranchResetFrame::BranchReset {
                base_logical,
                mut max_logical,
                snapshot_active,
                mut accumulated,
            }) => {
                let current = self.logical_count.saturating_sub(base_logical);
                if current > max_logical {
                    max_logical = current;
                }
                for (logical, physicals) in &self.active {
                    if *logical > base_logical {
                        let entry = accumulated.entry(*logical).or_default();
                        for &physical in physicals {
                            if !entry.contains(&physical) {
                                entry.push(physical);
                            }
                        }
                    }
                }
                self.logical_count = base_logical + max_logical;
                self.active = snapshot_active;
                for (logical, physicals) in accumulated {
                    if logical > base_logical {
                        self.active.insert(logical, physicals);
                    }
                }
                self.out.push(')');
                let next = start + 1;
                self.check_no_repeat_after(next, "a branch reset group")?;
                self.mark_parent_contains_branch_reset();
            }
            None => {
                self.out.push(')');
            }
        }
        Ok(start + 1)
    }

    fn handle_alt_bar(&mut self, start: usize) -> Result<usize, FindError> {
        let base = match self.frames.last() {
            Some(BranchResetFrame::BranchReset { base_logical, .. }) => *base_logical,
            _ => {
                self.out.push('|');
                return Ok(start + 1);
            }
        };
        let current = self.logical_count.saturating_sub(base);
        let branch_entries: Vec<(usize, Vec<usize>)> = self
            .active
            .iter()
            .filter(|(logical, _)| **logical > base)
            .map(|(logical, physicals)| (*logical, physicals.clone()))
            .collect();
        let snapshot = match self.frames.last_mut() {
            Some(BranchResetFrame::BranchReset {
                max_logical,
                snapshot_active,
                accumulated,
                ..
            }) => {
                if current > *max_logical {
                    *max_logical = current;
                }
                for (logical, physicals) in branch_entries {
                    let entry = accumulated.entry(logical).or_default();
                    for physical in physicals {
                        if !entry.contains(&physical) {
                            entry.push(physical);
                        }
                    }
                }
                snapshot_active.clone()
            }
            _ => unreachable!(),
        };
        self.active = snapshot;
        self.logical_count = base;
        self.out.push('|');
        Ok(start + 1)
    }

    fn rewrite(mut self) -> Result<(String, BranchResetCaptureMap), FindError> {
        let mut i = 0usize;
        while i < self.pattern.len() {
            let b = self.bytes[i];
            if self.class_depth > 0 {
                if b == b'[' {
                    self.class_depth += 1;
                    self.class_first = true;
                    self.out.push('[');
                    i += 1;
                    continue;
                }
                if b == b'\\' {
                    if i + 1 >= self.pattern.len() {
                        self.out.push('\\');
                        i += 1;
                        continue;
                    }
                    let esc = self.bytes[i + 1];
                    if !esc.is_ascii() {
                        self.out.push('\\');
                        i += 1;
                        self.class_first = false;
                        continue;
                    }
                    if matches!(esc, b'p' | b'P' | b'N' | b'x' | b'u' | b'U')
                        && i + 2 < self.pattern.len()
                        && self.bytes[i + 2] == b'{'
                        && let Some(rel) = self.pattern[i + 3..].find('}')
                    {
                        let end = i + 3 + rel + 1;
                        self.out.push_str(&self.pattern[i..end]);
                        i = end;
                        self.class_first = false;
                        continue;
                    }
                    if esc == b'c' && i + 2 < self.pattern.len() && self.bytes[i + 2].is_ascii() {
                        self.out.push_str(&self.pattern[i..i + 3]);
                        i += 3;
                        self.class_first = false;
                        continue;
                    }
                    self.out.push_str(&self.pattern[i..i + 2]);
                    i += 2;
                    self.class_first = false;
                    continue;
                }
                if b == b']' {
                    if self.class_first {
                        self.out.push(']');
                        self.class_first = false;
                        i += 1;
                        continue;
                    }
                    self.class_depth -= 1;
                    self.out.push(']');
                    i += 1;
                    continue;
                }
                if self.class_first && b == b'^' {
                    self.out.push('^');
                    i += 1;
                    continue;
                }
                self.class_first = false;
                let ch = self.pattern[i..].chars().next().unwrap();
                self.out.push(ch);
                i += ch.len_utf8();
                continue;
            }
            if self.extended.is_extended() && b == b'#' {
                let end = extended_comment_end(self.pattern, i);
                self.out.push_str(&self.pattern[i..end]);
                i = end;
                continue;
            }
            if b == b'\\' {
                i = self.scan_escape(i)?;
                continue;
            }
            if b == b'[' {
                self.class_depth += 1;
                self.class_first = true;
                self.out.push('[');
                i += 1;
                continue;
            }
            if b == b']' {
                self.out.push(']');
                i += 1;
                continue;
            }
            if b == b'(' {
                i = self.handle_open_paren(i)?;
                continue;
            }
            if b == b')' {
                i = self.handle_close_paren(i)?;
                continue;
            }
            if b == b'|' {
                i = self.handle_alt_bar(i)?;
                continue;
            }
            let ch = self.pattern[i..].chars().next().unwrap();
            self.out.push(ch);
            i += ch.len_utf8();
        }
        if self.has_branch_reset && self.has_recursion {
            return Err(FindError::InvalidRegex(
                "branch reset groups (?|...) cannot be combined with recursion or subroutine calls"
                    .to_string(),
            ));
        }
        let mut logical_to_physical = vec![Vec::new(); self.logical_count + 1];
        for (logical, slot) in logical_to_physical.iter_mut().enumerate().skip(1) {
            if let Some(physicals) = self.active.get(&logical) {
                *slot = physicals.clone();
            }
        }
        let mut name_to_physical = HashMap::new();
        for (name, logicals) in &self.names {
            let mut physicals = Vec::new();
            for logical in logicals {
                if let Some(list) = self.active.get(logical) {
                    for &physical in list {
                        if !physicals.contains(&physical) {
                            physicals.push(physical);
                        }
                    }
                }
            }
            name_to_physical.insert(name.clone(), physicals);
        }
        Ok((
            self.out,
            BranchResetCaptureMap {
                logical_to_physical,
                name_to_physical,
            },
        ))
    }
}

fn normalize_boost_regex_with_map(
    pattern: &str,
) -> Result<(String, Option<BranchResetCaptureMap>), FindError> {
    if pattern_has_branch_reset(pattern) {
        let (rewritten, map) = BranchResetRewriter::new(pattern).rewrite()?;
        let normalized = normalize_boost_regex_core(&rewritten)?;
        Ok((normalized, Some(map)))
    } else {
        Ok((normalize_boost_regex_core(pattern)?, None))
    }
}

/// Normalize Boost.Regex syntax for `fancy-regex` (see
/// [`normalize_boost_regex_core`] and the branch reset translation in
/// [`normalize_boost_regex_with_map`]).
#[cfg(test)]
fn normalize_boost_regex(pattern: &str) -> Result<String, FindError> {
    normalize_boost_regex_with_map(pattern).map(|(pattern, _)| pattern)
}

struct CompiledSearchRegex {
    regex: Regex,
    capture_map: Option<BranchResetCaptureMap>,
}

fn build_regex(pattern: &str, opts: &SearchOptions) -> Result<CompiledSearchRegex, FindError> {
    if pattern.is_empty() {
        return Err(FindError::EmptyPattern);
    }
    let (body, capture_map) = if opts.regex {
        normalize_boost_regex_with_map(pattern)?
    } else {
        (regex::escape(pattern), None)
    };
    // `fancy-regex` delegates plain patterns to its `regex-automata` fast
    // path and switches to a backtracking engine for look-around,
    // backreferences and `\K`, matching the Boost.Regex features Notepad++
    // exposes. Boost-only spellings such as `\Q...\E` and `\g{name}` are
    // normalized to equivalent syntax first (see [`normalize_boost_regex`]).
    // Note: whole-word is NOT applied here via regex wrapping.  `\b` uses
    // Unicode word boundaries that don't match between CJK characters (they
    // are all word characters).  Instead, [`is_whole_word_match`] is applied
    // after the regex match to do a character-class boundary check.
    let regex = RegexBuilder::new(&body)
        .case_insensitive(!opts.match_case)
        .multi_line(true)
        .build()
        .map_err(|e| FindError::InvalidRegex(e.to_string()))?;
    Ok(CompiledSearchRegex { regex, capture_map })
}

fn regex_runtime_error(err: fancy_regex::Error) -> FindError {
    FindError::RegexRuntime(err.to_string())
}

/// Parse a `$name` / `${name}` reference at the start of `replacement`,
/// returning the capture name and the byte index just past the reference.
/// Mirrors the `regex` crate's interpolation rules: unbraced names are ASCII
/// alphanumeric/underscore only, while braced names allow any UTF-8 text.
fn find_cap_ref(replacement: &str) -> Option<(&str, usize)> {
    let bytes = replacement.as_bytes();
    if bytes.len() < 2 || bytes[0] != b'$' {
        return None;
    }
    if bytes[1] == b'{' {
        let rest = &replacement[2..];
        let close = rest.find('}')?;
        return Some((&rest[..close], 2 + close + 1));
    }
    let mut end = 1;
    while bytes
        .get(end)
        .is_some_and(|b| matches!(b, b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'_'))
    {
        end += 1;
    }
    if end == 1 {
        return None;
    }
    Some((&replacement[1..end], end))
}

/// Expand `$0` / `$1` / `$name` / `${name}` / `$$` in `replacement` using
/// `captures`, matching the replacement semantics of the old `regex`-crate
/// implementation (in particular, `$1円` is group 1 followed by `円`).
fn lookup_capture<'t>(
    captures: &Captures<'t, str>,
    capture_map: Option<&BranchResetCaptureMap>,
    name: &str,
) -> Option<&'t str> {
    if let Ok(index) = name.parse::<usize>() {
        if index == 0 {
            return captures.get(0).map(|m| m.as_str());
        }
        if let Some(map) = capture_map {
            let physicals = map.logical_to_physical.get(index)?;
            for &physical in physicals {
                if let Some(m) = captures.get(physical) {
                    return Some(m.as_str());
                }
            }
            return None;
        }
        return captures.get(index).map(|m| m.as_str());
    }
    if let Some(map) = capture_map
        && let Some(physicals) = map.name_to_physical.get(name)
    {
        for &physical in physicals {
            if let Some(m) = captures.get(physical) {
                return Some(m.as_str());
            }
        }
        return None;
    }
    captures.name(name).map(|m| m.as_str())
}

fn expand_captures(
    captures: &Captures<'_, str>,
    capture_map: Option<&BranchResetCaptureMap>,
    replacement: &str,
    dst: &mut String,
) {
    let mut rest = replacement;
    while !rest.is_empty() {
        let Some(dollar) = rest.find('$') else {
            dst.push_str(rest);
            break;
        };
        dst.push_str(&rest[..dollar]);
        rest = &rest[dollar..];
        if rest.as_bytes().get(1) == Some(&b'$') {
            dst.push('$');
            rest = &rest[2..];
            continue;
        }
        match find_cap_ref(rest) {
            Some((name, end)) => {
                if let Some(text) = lookup_capture(captures, capture_map, name) {
                    dst.push_str(text);
                }
                rest = &rest[end..];
            }
            None => {
                dst.push('$');
                rest = &rest[1..];
            }
        }
    }
}

/// Whether `(start, end)` is a whole-word match in `text`: the characters
/// immediately before and after the match must not be word characters
/// (alphanumeric or `_`).  This works for CJK text where CJK characters
/// are word characters (`\w`), so boundaries appear at punctuation,
/// whitespace and string edges — not between CJK characters.
fn is_whole_word_match(text: &str, start: usize, end: usize) -> bool {
    let is_word_char = |c: char| c.is_alphanumeric() || c == '_';
    let left_ok = start == 0 || !text[..start].chars().next_back().is_some_and(is_word_char);
    let right_ok = end >= text.len() || !text[end..].chars().next().is_some_and(is_word_char);
    left_ok && right_ok
}

/// Literal matches using kana/width/case folding (see [`crate::kana`]).
/// Offsets in the returned [`Match`]es are byte offsets into the full
/// `haystack`; when `range` is given only matches contained in that range are
/// returned. Whole-word boundaries are always evaluated against the full
/// document, so a range edge is not mistaken for a document edge.
fn folded_matches(
    haystack: &str,
    pattern: &str,
    opts: &SearchOptions,
    range: Option<(usize, usize)>,
) -> Vec<Match> {
    let (lo, hi) = clamp_range(haystack, range);
    let (folded, offsets) = crate::kana::fold_with_offsets(haystack);
    // A romaji query may also match its kana reading; try each needle.
    let needles: Vec<Vec<char>> = crate::kana::needles(pattern)
        .into_iter()
        .map(|n| n.chars().collect::<Vec<char>>())
        .filter(|n| !n.is_empty())
        .collect();
    if needles.is_empty() {
        return Vec::new();
    }
    let hay: Vec<char> = folded.chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out: Vec<Match> = Vec::new();
    for needle in &needles {
        let n = needle.len();
        if n > hay.len() {
            continue;
        }
        let mut i = 0;
        while i + n <= hay.len() {
            if hay[i..i + n] == needle[..] {
                let start = offsets[i];
                let end = offsets[i + n];
                let in_range = start >= lo && end <= hi;
                let boundary_ok = !opts.whole_word
                    || ((i == 0 || !is_word(hay[i - 1]))
                        && (i + n == hay.len() || !is_word(hay[i + n])));
                if in_range && boundary_ok {
                    out.push(Match { start, end });
                }
                i += n;
            } else {
                i += 1;
            }
        }
    }
    out.sort_by_key(|m| (m.start, m.end));
    out.dedup();
    out
}

fn clamp_range(haystack: &str, range: Option<(usize, usize)>) -> (usize, usize) {
    match range {
        Some((start, end)) => {
            let len = haystack.len();
            let start = start.min(len);
            let end = end.min(len).max(start);
            (start, end)
        }
        None => (0, haystack.len()),
    }
}

/// A match found by [`find_in_files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatch {
    pub path: std::path::PathBuf,
    /// 0-based line index within the file.
    pub line: usize,
    /// The matching line's text (truncated for display).
    pub text: String,
}

/// One file changed by [`replace_in_files_filtered_with_options`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileReplace {
    pub path: std::path::PathBuf,
    pub count: usize,
}

/// Outcome of a Replace in Files run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplaceInFilesResult {
    /// Files whose contents were rewritten, with the number of replacements.
    pub files: Vec<FileReplace>,
    /// Total number of replaced occurrences across all files.
    pub total: usize,
    /// Files whose replacement could not be written (e.g. permission errors,
    /// lossy/fallback encoding) or was refused to avoid corrupting bytes.
    pub failed: Vec<std::path::PathBuf>,
    /// True when the walk stopped at `max_files` with files left unprocessed.
    pub truncated: bool,
}

/// Find in Files traversal options (`isRecursive` / `isInHiddenDir` in upstream).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalkOptions {
    /// Descend into sub-folders.
    pub recursive: bool,
    /// Include hidden files and folders (dot-prefixed names).
    pub include_hidden: bool,
}

impl Default for WalkOptions {
    fn default() -> Self {
        Self {
            recursive: true,
            include_hidden: false,
        }
    }
}

impl WalkOptions {
    /// Whether a path relative to the search root passes the walk options.
    pub fn allows_relative_path(&self, relative: &std::path::Path) -> bool {
        let mut components = 0usize;
        for component in relative.components() {
            let name = component.as_os_str().to_string_lossy();
            components += 1;
            // VCS directories are always skipped by `walk_files`.
            if matches!(name.as_ref(), ".git" | ".svn" | ".hg" | ".bzr") {
                return false;
            }
            if !self.include_hidden && name.starts_with('.') {
                return false;
            }
        }
        self.recursive || components <= 1
    }
}

/// Find in Files include/exclude filter parsed from the dialog filter text.
///
/// Mirrors upstream `matchInList` / `matchInExcludeDirList`
/// (`PowerEditor/src/MISC/Common/Common.cpp:1085-1123`): space-separated
/// filename wildcards; a leading `!` excludes, `!\name` excludes a first-level
/// directory, and `!+\name` excludes matching directories at any depth.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileFilter {
    includes: Vec<String>,
    excludes: Vec<String>,
    excluded_dirs: Vec<String>,
    recursive_excluded_dirs: Vec<String>,
}

impl FileFilter {
    /// Parse a filter expression (empty = all files).
    pub fn parse(spec: &str) -> Self {
        let mut filter = Self::default();
        for token in spec.split_whitespace() {
            if token.is_empty() {
                continue;
            }
            if let Some(rest) = token.strip_prefix('!') {
                if let Some(rec) = rest.strip_prefix('+') {
                    if let Some(dir) = rec.strip_prefix('\\').or_else(|| rec.strip_prefix('/'))
                        && !dir.is_empty()
                    {
                        filter.recursive_excluded_dirs.push(dir.to_string());
                    } else {
                        filter.excludes.push(rest.to_string());
                    }
                } else if let Some(dir) = rest.strip_prefix('\\').or_else(|| rest.strip_prefix('/'))
                    && !dir.is_empty()
                {
                    filter.excluded_dirs.push(dir.to_string());
                } else {
                    filter.excludes.push(rest.to_string());
                }
            } else {
                filter.includes.push(token.to_string());
            }
        }
        let has_exclusions = !filter.excludes.is_empty()
            || !filter.excluded_dirs.is_empty()
            || !filter.recursive_excluded_dirs.is_empty();
        if filter.includes.is_empty() && has_exclusions {
            filter.includes.push("*.*".to_string());
        }
        filter
    }

    /// Whether a path relative to the search root passes the filters.
    pub fn allows_relative_path(&self, relative: &std::path::Path) -> bool {
        let mut level = 0usize;
        let mut components = relative.components().peekable();
        while let Some(component) = components.next() {
            let name = component.as_os_str().to_string_lossy();
            if components.peek().is_some() {
                level += 1;
                if self.excludes_dir_name(&name, level) {
                    return false;
                }
            } else {
                return self.allows_file_name(&name);
            }
        }
        true
    }

    /// Whether `name` passes the include/exclude patterns.
    pub fn allows_file_name(&self, name: &str) -> bool {
        if self.excludes.iter().any(|p| wildcard_match(name, p)) {
            return false;
        }
        if self.includes.is_empty() && self.excludes.is_empty() {
            return true;
        }
        self.includes.iter().any(|p| wildcard_match(name, p))
    }

    fn excludes_dir_name(&self, name: &str, level: usize) -> bool {
        if self
            .recursive_excluded_dirs
            .iter()
            .any(|p| wildcard_match(name, p))
        {
            return true;
        }
        level <= 1 && self.excluded_dirs.iter().any(|p| wildcard_match(name, p))
    }
}

/// Case-insensitive `*` / `?` wildcard match for a single file or folder name.
fn wildcard_match(name: &str, pattern: &str) -> bool {
    if pattern == "*" || pattern == "*.*" {
        return true;
    }
    let name: Vec<char> = name.to_lowercase().chars().collect();
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let (mut ni, mut pi) = (0usize, 0usize);
    let (mut star, mut mark) = (None, 0usize);
    while ni < name.len() {
        if pi < pattern.len() && (pattern[pi] == '?' || pattern[pi] == name[ni]) {
            ni += 1;
            pi += 1;
        } else if pi < pattern.len() && pattern[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(star_pos) = star {
            pi = star_pos + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }
    pi == pattern.len()
}

/// Search every text file under `root` (recursively) for `pattern`.
///
/// `max_files` and `max_results` bound the work; hidden entries and files with
/// NUL bytes (binary) or larger than 5 MB are skipped. Results are ordered by
/// path then line.
pub fn find_in_files(
    root: &std::path::Path,
    pattern: &str,
    opts: &SearchOptions,
    max_files: usize,
    max_results: usize,
) -> Result<Vec<FileMatch>, FindError> {
    find_in_files_filtered(
        root,
        pattern,
        opts,
        &FileFilter::default(),
        max_files,
        max_results,
    )
}

/// Like [`find_in_files`], restricted by a [`FileFilter`].
pub fn find_in_files_filtered(
    root: &std::path::Path,
    pattern: &str,
    opts: &SearchOptions,
    filters: &FileFilter,
    max_files: usize,
    max_results: usize,
) -> Result<Vec<FileMatch>, FindError> {
    find_in_files_filtered_with_options(
        root,
        pattern,
        opts,
        filters,
        WalkOptions::default(),
        max_files,
        max_results,
    )
}

/// Like [`find_in_files_filtered`] with traversal options.
pub fn find_in_files_filtered_with_options(
    root: &std::path::Path,
    pattern: &str,
    opts: &SearchOptions,
    filters: &FileFilter,
    walk: WalkOptions,
    max_files: usize,
    max_results: usize,
) -> Result<Vec<FileMatch>, FindError> {
    let mut out = Vec::new();
    let mut files = 0usize;
    if pattern.is_empty() {
        return Ok(out);
    }
    // Validate the pattern even when no file matches the filters.
    find_all("", pattern, opts, None)?;
    let mut error: Option<FindError> = None;
    walk_files(root, filters, walk, &mut |path| {
        if error.is_some() {
            return false;
        }
        if out.len() >= max_results || files >= max_files {
            return false;
        }
        let Ok(meta) = std::fs::metadata(path) else {
            return true;
        };
        if meta.len() > 5 * 1024 * 1024 {
            return true;
        }
        let Ok(bytes) = std::fs::read(path) else {
            return true;
        };
        let detected = crate::encoding::detect_encoding(&bytes);
        let is_utf16 = matches!(
            detected,
            crate::encoding::Encoding::Utf16Le | crate::encoding::Encoding::Utf16Be
        );
        if bytes.contains(&0) && !is_utf16 {
            return true;
        }
        files += 1;
        let doc = crate::document::Document::from_bytes(&bytes);
        for (i, line) in doc.text().lines().enumerate() {
            match find_all(line, pattern, opts, None) {
                Ok(matches) if !matches.is_empty() => {
                    out.push(FileMatch {
                        path: path.to_path_buf(),
                        line: i,
                        text: line.trim_end().chars().take(200).collect(),
                    });
                    if out.len() >= max_results {
                        return false;
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    error = Some(err);
                    return false;
                }
            }
        }
        true
    });
    match error {
        Some(err) => Err(err),
        None => Ok(out),
    }
}

/// Replace every match in text files under `root`.
///
/// Mirrors upstream `Notepad_plus::replaceInFilelist`: files matching the
/// filters and walk options are decoded with their detected encoding and EOL,
/// rewritten atomically only when at least one match was replaced, and paths
/// in `skip_paths` (normally open editor tabs handled in memory) are left
/// untouched. Binary files, files larger than 5 MB and unreadable files are
/// skipped like [`find_in_files`]. Invalid patterns return [`FindError`].
#[allow(clippy::too_many_arguments)]
pub fn replace_in_files_filtered_with_options(
    root: &std::path::Path,
    pattern: &str,
    replacement: &str,
    opts: &SearchOptions,
    filters: &FileFilter,
    walk: WalkOptions,
    skip_paths: &[std::path::PathBuf],
    max_files: usize,
) -> Result<ReplaceInFilesResult, FindError> {
    // Validate the pattern even when no file matches the filters.
    replace_all("", pattern, replacement, opts, None)?;
    if pattern.is_empty() {
        return Err(FindError::EmptyPattern);
    }
    let skip: std::collections::HashSet<std::path::PathBuf> = skip_paths
        .iter()
        .map(|path| normalized_path(path))
        .collect();
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    walk_files(root, filters, walk, &mut |path| {
        if !skip.is_empty() && skip.contains(&normalized_path(path)) {
            return true;
        }
        if candidates.len() > max_files {
            return false;
        }
        if !is_searchable_candidate(path) {
            return true;
        }
        candidates.push(path.to_path_buf());
        candidates.len() <= max_files
    });
    let mut result = ReplaceInFilesResult {
        truncated: candidates.len() > max_files,
        ..ReplaceInFilesResult::default()
    };
    candidates.truncate(max_files);
    // Preflight every file before writing so a regex runtime error cannot
    // leave a partially rewritten directory behind.
    for path in &candidates {
        preflight_candidate_file(path, pattern, replacement, opts)?;
    }
    for path in &candidates {
        replace_candidate_file(path, pattern, replacement, opts, &mut result)?;
    }
    Ok(result)
}

/// Like [`replace_in_files_filtered_with_options`] but over an explicit file
/// list (Project Panel files).
pub fn replace_in_files_list(
    paths: &[std::path::PathBuf],
    pattern: &str,
    replacement: &str,
    opts: &SearchOptions,
    skip_paths: &[std::path::PathBuf],
    max_files: usize,
) -> Result<ReplaceInFilesResult, FindError> {
    replace_all("", pattern, replacement, opts, None)?;
    if pattern.is_empty() {
        return Err(FindError::EmptyPattern);
    }
    let skip: std::collections::HashSet<std::path::PathBuf> = skip_paths
        .iter()
        .map(|path| normalized_path(path))
        .collect();
    let mut candidates: Vec<&std::path::PathBuf> = Vec::new();
    for path in paths {
        if !skip.is_empty() && skip.contains(&normalized_path(path)) {
            continue;
        }
        if candidates.len() > max_files {
            break;
        }
        if is_searchable_candidate(path) {
            candidates.push(path);
        }
    }
    let mut result = ReplaceInFilesResult {
        truncated: candidates.len() > max_files,
        ..ReplaceInFilesResult::default()
    };
    candidates.truncate(max_files);
    for path in &candidates {
        preflight_candidate_file(path, pattern, replacement, opts)?;
    }
    for path in &candidates {
        replace_candidate_file(path, pattern, replacement, opts, &mut result)?;
    }
    Ok(result)
}

fn file_bytes_searchable(bytes: &[u8]) -> bool {
    if bytes.len() > 5 * 1024 * 1024 {
        return false;
    }
    let detected = crate::encoding::detect_encoding(bytes);
    let is_utf16 = matches!(
        detected,
        crate::encoding::Encoding::Utf16Le | crate::encoding::Encoding::Utf16Be
    );
    !bytes.contains(&0) || is_utf16
}

/// Whether `path` would pass the metadata/encoding checks of
/// [`replace_candidate_file`] (unreadable and non-regular files are skipped).
fn is_searchable_candidate(path: &std::path::Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.len() > 5 * 1024 * 1024 {
        return false;
    }
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    file_bytes_searchable(&bytes)
}

/// Check that replacing in `path` succeeds without writing anything.
fn preflight_candidate_file(
    path: &std::path::Path,
    pattern: &str,
    replacement: &str,
    opts: &SearchOptions,
) -> Result<(), FindError> {
    let Ok(bytes) = std::fs::read(path) else {
        return Ok(());
    };
    if !file_bytes_searchable(&bytes) {
        return Ok(());
    }
    let Ok(doc) = crate::document::Document::load(path) else {
        return Ok(());
    };
    replace_all(doc.text(), pattern, replacement, opts, None)?;
    Ok(())
}

/// Validate and replace in one candidate file. Returns `Ok(true)` when the
/// file passed the searchable-file checks (whether or not anything was
/// replaced), `Ok(false)` when it was skipped, and `Err` for regex runtime
/// failures.
fn replace_candidate_file(
    path: &std::path::Path,
    pattern: &str,
    replacement: &str,
    opts: &SearchOptions,
    result: &mut ReplaceInFilesResult,
) -> Result<bool, FindError> {
    let Ok(bytes) = std::fs::read(path) else {
        return Ok(false);
    };
    if !file_bytes_searchable(&bytes) {
        return Ok(false);
    }
    let Ok(mut doc) = crate::document::Document::load(path) else {
        return Ok(false);
    };
    let old_line_endings = doc.line_endings().to_vec();
    let (new_text, count) = replace_all(doc.text(), pattern, replacement, opts, None)?;
    if count == 0 {
        return Ok(true);
    }
    let newline_count = new_text.bytes().filter(|&b| b == b'\n').count();
    doc.set_text(new_text);
    // Keep mixed EOLs when replacements do not change the line count.
    if old_line_endings.len() == newline_count {
        doc.set_line_endings(old_line_endings);
    }
    // Refuse rewrites that would silently change encoding or discard bytes
    // that could not be decoded.
    if doc.would_fallback_to_utf8() || doc.was_decoded_lossily() {
        result.failed.push(path.to_path_buf());
        return Ok(true);
    }
    match doc.save_to(path) {
        Ok(()) => {
            result.total += count;
            result.files.push(FileReplace {
                path: path.to_path_buf(),
                count,
            });
        }
        Err(_) => result.failed.push(path.to_path_buf()),
    }
    Ok(true)
}

/// Search an explicit list of files (Project Panel files) for `pattern`.
pub fn find_in_files_list(
    paths: &[std::path::PathBuf],
    pattern: &str,
    opts: &SearchOptions,
    max_files: usize,
    max_results: usize,
) -> Result<Vec<FileMatch>, FindError> {
    let mut out = Vec::new();
    if pattern.is_empty() {
        return Ok(out);
    }
    find_all("", pattern, opts, None)?;
    let mut files = 0usize;
    for path in paths {
        if out.len() >= max_results || files >= max_files {
            break;
        }
        let Ok(meta) = std::fs::metadata(path) else {
            continue;
        };
        if meta.len() > 5 * 1024 * 1024 {
            continue;
        }
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let detected = crate::encoding::detect_encoding(&bytes);
        let is_utf16 = matches!(
            detected,
            crate::encoding::Encoding::Utf16Le | crate::encoding::Encoding::Utf16Be
        );
        if bytes.contains(&0) && !is_utf16 {
            continue;
        }
        files += 1;
        let doc = crate::document::Document::from_bytes(&bytes);
        for (i, line) in doc.text().lines().enumerate() {
            let matches = find_all(line, pattern, opts, None)?;
            if !matches.is_empty() {
                out.push(FileMatch {
                    path: path.to_path_buf(),
                    line: i,
                    text: line.trim_end().chars().take(200).collect(),
                });
                if out.len() >= max_results {
                    break;
                }
            }
        }
    }
    Ok(out)
}

fn normalized_path(path: &std::path::Path) -> std::path::PathBuf {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// Depth-first walk of `dir`, calling `visit` for each file. `visit` returns
/// `false` to stop the walk. Hidden entries and VCS directories are skipped.
/// Symlinks are followed but a visited-inode set prevents infinite loops.
fn walk_files(
    dir: &std::path::Path,
    filters: &FileFilter,
    walk: WalkOptions,
    visit: &mut impl FnMut(&std::path::Path) -> bool,
) -> bool {
    walk_files_inner(
        dir,
        filters,
        walk,
        visit,
        &mut std::collections::HashSet::new(),
        0,
        0,
    )
}

fn walk_files_inner(
    dir: &std::path::Path,
    filters: &FileFilter,
    walk: WalkOptions,
    visit: &mut impl FnMut(&std::path::Path) -> bool,
    visited: &mut std::collections::HashSet<std::path::PathBuf>,
    depth: usize,
    level: usize,
) -> bool {
    const MAX_DEPTH: usize = 64;

    if depth >= MAX_DEPTH {
        return true;
    }

    // Canonical paths resolve symlinks and uniquely identify directories on
    // every platform (Windows has no stable device/inode pair in std).
    if let Ok(key) = std::fs::canonicalize(dir)
        && !visited.insert(key)
    {
        return true;
    }

    let Ok(entries) = std::fs::read_dir(dir) else {
        return true;
    };
    let mut paths: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        // Skip `.` / `..` and VCS metadata.
        if name == "."
            || name == ".."
            || name == ".git"
            || name == ".svn"
            || name == ".hg"
            || name == ".bzr"
        {
            continue;
        }
        if !walk.include_hidden && name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if !walk.recursive {
                continue;
            }
            let child_level = level + 1;
            if filters.excludes_dir_name(&name, child_level) {
                continue;
            }
            if !walk_files_inner(&path, filters, walk, visit, visited, depth + 1, child_level) {
                return false;
            }
        } else if filters.allows_file_name(&name) && !visit(&path) {
            return false;
        }
    }
    true
}

pub fn find_all(
    haystack: &str,
    pattern: &str,
    opts: &SearchOptions,
    range: Option<(usize, usize)>,
) -> Result<Vec<Match>, FindError> {
    let (lo, hi) = clamp_range(haystack, range);
    if opts.fold_kana && !opts.regex {
        if pattern.is_empty() {
            return Err(FindError::EmptyPattern);
        }
        return Ok(folded_matches(haystack, pattern, opts, range));
    }
    let compiled = build_regex(pattern, opts)?;
    let input = RegexInput::new(&haystack[..hi]).range(lo..hi);
    let mut out = Vec::new();
    for item in compiled.regex.find_iter_input(input) {
        let m = item.map_err(regex_runtime_error)?;
        let start = m.start();
        let end = m.end();
        if !opts.whole_word || is_whole_word_match(haystack, start, end) {
            out.push(Match { start, end });
        }
    }
    Ok(out)
}

/// Find the next match starting from `from` (a byte offset).
///
/// Forward search finds a match whose start is `>= from`; backward search
/// finds a match whose start is `< from`. If `opts.wrap_around` is set the
/// search wraps to the other end of the range (or the text).
pub fn find_next(
    haystack: &str,
    pattern: &str,
    from: usize,
    opts: &SearchOptions,
    range: Option<(usize, usize)>,
) -> Result<Option<Match>, FindError> {
    let (lo, hi) = clamp_range(haystack, range);
    let from = from.clamp(lo, hi);
    let matches: Vec<Match> = if opts.fold_kana && !opts.regex {
        if pattern.is_empty() {
            return Err(FindError::EmptyPattern);
        }
        folded_matches(haystack, pattern, opts, range)
    } else {
        let compiled = build_regex(pattern, opts)?;
        let input = RegexInput::new(&haystack[..hi]).range(lo..hi);
        let mut out = Vec::new();
        for item in compiled.regex.find_iter_input(input) {
            let m = item.map_err(regex_runtime_error)?;
            let start = m.start();
            let end = m.end();
            if !opts.whole_word || is_whole_word_match(haystack, start, end) {
                out.push(Match { start, end });
            }
        }
        out
    };
    if matches.is_empty() {
        return Ok(None);
    }
    let found = match opts.direction {
        Direction::Forward => matches
            .iter()
            .copied()
            .find(|m| m.start >= from)
            .or_else(|| {
                if opts.wrap_around {
                    matches.first().copied()
                } else {
                    None
                }
            }),
        Direction::Backward => matches
            .iter()
            .rev()
            .copied()
            .find(|m| m.start < from)
            .or_else(|| {
                if opts.wrap_around {
                    matches.last().copied()
                } else {
                    None
                }
            }),
    };
    Ok(found)
}

/// Replace every match (optionally restricted to `range`).
///
/// In literal mode the replacement is inserted verbatim; in regex mode
/// `$1` / `${name}` capture references are expanded.
pub fn replace_all(
    haystack: &str,
    pattern: &str,
    replacement: &str,
    opts: &SearchOptions,
    range: Option<(usize, usize)>,
) -> Result<(String, usize), FindError> {
    let (lo, hi) = clamp_range(haystack, range);
    if opts.fold_kana && !opts.regex {
        if pattern.is_empty() {
            return Err(FindError::EmptyPattern);
        }
        let matches = folded_matches(haystack, pattern, opts, range);
        let count = matches.len();
        let mut replaced = String::with_capacity(hi - lo);
        let mut last = lo;
        for m in &matches {
            // Guard against overlapping matches where `last` has already
            // passed `m.start` (can happen when folded matches share a
            // starting position with different lengths).
            let start = last.max(m.start);
            replaced.push_str(&haystack[last..start]);
            replaced.push_str(replacement);
            last = m.end.max(start);
        }
        replaced.push_str(&haystack[last..hi]);
        let mut out = String::with_capacity(haystack.len() - (hi - lo) + replaced.len());
        out.push_str(&haystack[..lo]);
        out.push_str(&replaced);
        out.push_str(&haystack[hi..]);
        return Ok((out, count));
    }
    let compiled = build_regex(pattern, opts)?;
    let input = RegexInput::new(&haystack[..hi]).range(lo..hi);
    let mut replaced = String::with_capacity(hi - lo);
    let mut last = lo;
    let mut count = 0usize;
    if opts.regex {
        for item in compiled.regex.captures_iter_input(input) {
            let caps = item.map_err(regex_runtime_error)?;
            let Some(m) = caps.get(0) else {
                continue;
            };
            let (start, end) = (m.start(), m.end());
            if opts.whole_word && !is_whole_word_match(haystack, start, end) {
                continue;
            }
            let start = last.max(start);
            replaced.push_str(&haystack[last..start]);
            expand_captures(
                &caps,
                compiled.capture_map.as_ref(),
                replacement,
                &mut replaced,
            );
            last = end.max(start);
            count += 1;
        }
    } else {
        for item in compiled.regex.find_iter_input(input) {
            let m = item.map_err(regex_runtime_error)?;
            let (start, end) = (m.start(), m.end());
            if opts.whole_word && !is_whole_word_match(haystack, start, end) {
                continue;
            }
            let start = last.max(start);
            replaced.push_str(&haystack[last..start]);
            replaced.push_str(replacement);
            last = end.max(start);
            count += 1;
        }
    }
    if count == 0 {
        return Ok((haystack.to_string(), 0));
    }
    replaced.push_str(&haystack[last..hi]);
    let mut out = String::with_capacity(haystack.len() - (hi - lo) + replaced.len());
    out.push_str(&haystack[..lo]);
    out.push_str(&replaced);
    out.push_str(&haystack[hi..]);
    Ok((out, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> SearchOptions {
        SearchOptions::default()
    }

    #[test]
    fn regex_replace_preserves_boundary_context() {
        let mut o = opts();
        o.regex = true;
        let (out, n) = replace_all("xfoo", r"\Bfoo", "Z", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("xZ", 1));
        let (out, n) = replace_all("food", r"foo\B", "Z", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("Zd", 1));
    }

    #[test]
    fn folds_kana_width_and_romaji() {
        let mut o = opts();
        o.fold_kana = true;
        let text = "リンゴを買う\nみかん";
        // Hiragana, katakana, romaji and case all match.
        for q in ["りんご", "リンゴ", "ringo", "RINGO"] {
            let m = find_all(text, q, &o, None).unwrap();
            assert_eq!(m.len(), 1, "{q}: {m:?}");
            assert_eq!(&text[m[0].start..m[0].end], "リンゴ", "{q}");
        }
        // Full/half-width folding.
        let m = find_all("ＡＢＣ", "abc", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&"ＡＢＣ"[m[0].start..m[0].end], "ＡＢＣ");
    }

    #[test]
    fn folded_find_next_moves_forward() {
        let mut o = opts();
        o.fold_kana = true;
        let text = "すし\nスシ";
        let m = find_next(text, "sushi", 0, &o, None).unwrap().unwrap();
        assert_eq!(&text[m.start..m.end], "すし");
        let m2 = find_next(text, "sushi", m.end, &o, None).unwrap().unwrap();
        assert_eq!(&text[m2.start..m2.end], "スシ");
    }

    #[test]
    fn folded_replace_replaces_the_original_text() {
        let mut o = opts();
        o.fold_kana = true;
        let (out, n) = replace_all("リンゴとりんご", "ringo", "apple", &o, None).unwrap();
        assert_eq!(n, 2);
        assert_eq!(out, "appleとapple");
    }

    #[test]
    fn literal_case_insensitive_and_sensitive() {
        let text = "Hello hello HELLO";
        let all = find_all(text, "hello", &opts(), None).unwrap();
        assert_eq!(all.len(), 3);
        let mut o = opts();
        o.match_case = true;
        let all = find_all(text, "hello", &o, None).unwrap();
        assert_eq!(all, vec![Match { start: 6, end: 11 }]);
    }

    #[test]
    fn whole_word_only_matches_whole_words() {
        let mut o = opts();
        o.whole_word = true;
        let all = find_all("cat scatter cat_x cat", "cat", &o, None).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].start, all[1].start), (0, 18));
    }

    #[test]
    fn regex_search_and_replace() {
        let mut o = opts();
        o.regex = true;
        let all = find_all("a1 b22 c333", r"\d+", &o, None).unwrap();
        assert_eq!(all.len(), 3);
        let (out, count) = replace_all("a1 b22", r"(\d+)", "[$1]", &o, None).unwrap();
        assert_eq!(out, "a[1] b[22]");
        assert_eq!(count, 2);
    }

    #[test]
    fn regex_supports_look_around_and_backreferences() {
        let mut o = opts();
        o.regex = true;
        let text = "foo bar baz";
        let m = find_all(text, r"(?<=foo )\w+", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&text[m[0].start..m[0].end], "bar");
        let m = find_all(text, r"(?<!foo )bar", &o, None).unwrap();
        assert!(m.is_empty(), "bar is preceded by 'foo '");
        let m = find_all(text, r"(?<!foo )ba\w", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&text[m[0].start..m[0].end], "baz");
        // Variable-length lookbehind is supported by fancy-regex too.
        let m = find_all("abbb c", r"(?<=ab+) c", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&"abbb c"[m[0].start..m[0].end], " c");

        let text = "10px 20em 30px";
        let m = find_all(text, r"\d+(?=px)", &o, None).unwrap();
        let found: Vec<&str> = m.iter().map(|m| &text[m.start..m.end]).collect();
        assert_eq!(found, vec!["10", "30"]);

        let text = "ab ab cd cd ef";
        let m = find_all(text, r"(\w+) \1", &o, None).unwrap();
        let found: Vec<&str> = m.iter().map(|m| &text[m.start..m.end]).collect();
        assert_eq!(found, vec!["ab ab", "cd cd"]);

        let m = find_all("ab ab", r"(?<w>\w+) \k<w>", &o, None).unwrap();
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn regex_keep_out_and_captures_in_replacement() {
        let mut o = opts();
        o.regex = true;
        let text = "foo=1 bar=2";
        let m = find_all(text, r"\w+\K=", &o, None).unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!(&text[m[0].start..m[0].end], "=");
        assert_eq!(m[0].start, 3);
        assert_eq!(&text[m[1].start..m[1].end], "=");
        assert_eq!(m[1].start, 9);

        let (out, n) = replace_all(text, r"\w+\K=", ":", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("foo:1 bar:2", 2));
        let (out, n) = replace_all("ab ab cd", r"(\w+) \1", "$1", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("ab cd", 1));
        let (out, n) = replace_all("xfoo yfoo", r"(?<=x)foo", "bar", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("xbar yfoo", 1));
    }

    #[test]
    fn regex_named_capture_empty_match_and_backward_search() {
        let mut o = opts();
        o.regex = true;
        let (out, n) = replace_all("ab ab", r"(?<w>\w+) \k<w>", "${w}", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("ab", 1));
        let m = find_all("aa", r"(?<=a)", &o, None).unwrap();
        assert_eq!(
            m,
            vec![Match { start: 1, end: 1 }, Match { start: 2, end: 2 }]
        );
        let (out, n) = replace_all("aa", r"(?<=a)", "X", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("aXaX", 2));

        // Backward search and wrap-around use the same regex features.
        o.direction = Direction::Backward;
        let text = "xfoo yfoo";
        let m = find_next(text, r"(?<=[xy])foo", 6, &o, None)
            .unwrap()
            .unwrap();
        assert_eq!((m.start, m.end), (1, 4));
        let m = find_next(text, r"(?<=[xy])foo", 1, &o, None)
            .unwrap()
            .unwrap();
        assert_eq!((m.start, m.end), (6, 9));
    }

    #[test]
    fn find_and_replace_in_files_propagate_regex_runtime_errors() {
        let dir = std::env::temp_dir().join(format!("npp-fif-rt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let normal = dir.join("a.txt");
        std::fs::write(&normal, "foo\n").unwrap();
        let path = dir.join("b.txt");
        let original = format!("{}q\n", "x".repeat(40));
        std::fs::write(&path, &original).unwrap();
        let mut o = opts();
        o.regex = true;
        o.match_case = true;
        let pattern = r"(x+x+)+(?>z)|foo";

        let err = find_in_files(&dir, pattern, &o, 100, 100).unwrap_err();
        assert!(matches!(err, FindError::RegexRuntime(_)), "{err:?}");
        let err =
            find_in_files_list(&[normal.clone(), path.clone()], pattern, &o, 100, 100).unwrap_err();
        assert!(matches!(err, FindError::RegexRuntime(_)), "{err:?}");
        let err = replace_in_files_filtered_with_options(
            &dir,
            pattern,
            "bar",
            &o,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap_err();
        assert!(matches!(err, FindError::RegexRuntime(_)), "{err:?}");
        let err = replace_in_files_list(
            &[normal.clone(), path.clone()],
            pattern,
            "bar",
            &o,
            &[],
            100,
        )
        .unwrap_err();
        assert!(matches!(err, FindError::RegexRuntime(_)), "{err:?}");
        assert_eq!(std::fs::read_to_string(&normal).unwrap(), "foo\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn regex_backtrack_limit_error_is_reported() {
        let mut o = opts();
        o.regex = true;
        o.match_case = true;
        let text = format!("{}q", "x".repeat(40));
        let err = find_all(&text, r"(x+x+)+(?>z)", &o, None).unwrap_err();
        assert!(matches!(err, FindError::RegexRuntime(_)), "{err:?}");
        let err = replace_all(&text, r"(x+x+)+(?>z)", "z", &o, None).unwrap_err();
        assert!(matches!(err, FindError::RegexRuntime(_)), "{err:?}");
    }

    #[test]
    fn invalid_regex_reports_invalid_pattern() {
        let mut o = opts();
        o.regex = true;
        assert!(matches!(
            find_all("abc", "(", &o, None),
            Err(FindError::InvalidRegex(_))
        ));
        assert!(matches!(
            replace_all("abc", "(", "x", &o, None),
            Err(FindError::InvalidRegex(_))
        ));
    }

    #[test]
    fn boost_quote_escape_matches_literal_meta_characters() {
        let mut o = opts();
        o.regex = true;
        let text = "a+b [x] *+ aaa *+";
        let m = find_all(text, r"\Qa+b [x] *+\E", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&text[m[0].start..m[0].end], "a+b [x] *+");

        let text = "*+a *+aaa *+b";
        let m = find_all(text, r"\Q*+\Ea+", &o, None).unwrap();
        let found: Vec<&str> = m.iter().map(|m| &text[m.start..m.end]).collect();
        assert_eq!(found, vec!["*+a", "*+aaa"]);

        let text = "(123) 123";
        let m = find_all(text, r"\Q(\E\d+\Q)\E", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&text[m[0].start..m[0].end], "(123)");

        assert_eq!(normalize_boost_regex(r"\Q\E").unwrap(), "");
        let mut o = opts();
        o.regex = true;
        assert!(find_all("ab", r"\Q\E", &o, None).is_ok());

        // Boost quotes to the end of the pattern when \E is missing.
        assert_eq!(normalize_boost_regex(r"\Qa+b").unwrap(), r"a\+b");
        let m = find_all("a+b", r"\Qa+b", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        // A trailing backslash in an unterminated quote is still invalid.
        let err = find_all("abc", "\\Qabc\\", &o, None).unwrap_err();
        assert!(matches!(err, FindError::InvalidRegex(_)), "{err:?}");
        // Escaped backslashes before a closing \E remain literal.
        assert_eq!(normalize_boost_regex(r"\Qa\\E").unwrap(), r"a\\");
    }

    #[test]
    fn boost_quote_escape_handles_classes_and_verbose_mode() {
        let mut o = opts();
        o.regex = true;
        // Boost treats \Q inside a character class as a literal Q.
        let m = find_all("Q x", r"[\Q]", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].start, m[0].end), (0, 1));

        // Whitespace and # inside \Q stay literal even under (?x).
        let text = "a b#c x";
        let m = find_all(text, r"(?x)\Qa b#c\E", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&text[m[0].start..m[0].end], "a b#c");
    }

    #[test]
    fn extended_mode_comments_are_not_counted_or_rewritten() {
        let mut o = opts();
        o.regex = true;
        o.match_case = true;
        // The comment's fake group and backreference must not affect group
        // counting or be rewritten.
        let pattern = "(?x)([a-z]) # (b) \\g{-1}\n\\g{-1}";
        assert_eq!(
            normalize_boost_regex("(?x)([a-z]) # (b)\n\\g{-1}").unwrap(),
            "(?x)([a-z]) # (b)\n\\k<1>"
        );
        let m = find_all("aa bb", pattern, &o, None).unwrap();
        assert_eq!(m.len(), 2, "{m:?}");
        let (out, n) = replace_all("aa bb", pattern, "X", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("X X", 2));
        // Invalid relative references inside a comment are ignored.
        let m = find_all("a", "(?x) # \\g{-1}\n a", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        // A branch reset marker inside a comment does not trigger the rewriter.
        let m = find_all("a", "(?x) # (?|(a)|(b))\n a", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        // Branch reset rewriter also ignores comments containing parentheses,
        // a fake branch reset and backreferences.
        let pattern = "(?x)(?|(a)|(b)) # (c) (?| (d)\n\\g{-1}";
        let m = find_all("aa bb", pattern, &o, None).unwrap();
        assert_eq!(m.len(), 2, "{m:?}");
        let (out, n) = replace_all("aa bb", pattern, "$1", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a b", 2));
        // Scoped `(?x:...)` enables extended mode only inside the group.
        let m = find_all("a#b", "(?x:(a) # (b)\n)#b", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        let m = find_all("a#b", "(?x)a(?-x:#b)", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        // Escaped # and # inside a character class stay literal in (?x).
        let m = find_all("a#b", r"(?x)a\#b", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        let m = find_all("#", r"(?x)[#]", &o, None).unwrap();
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn boost_quote_escape_does_not_change_replacement_expansion() {
        let mut o = opts();
        o.regex = true;
        let (out, n) = replace_all("ab", r"(b)", r"\Q$1\E", &o, None).unwrap();
        assert_eq!((out.as_str(), n), (r"a\Qb\E", 1));
        let (out, n) = replace_all("ab", r"(b)", r"$1\Q\E", &o, None).unwrap();
        assert_eq!((out.as_str(), n), (r"ab\Q\E", 1));
    }

    #[test]
    fn boost_g_backrefs_normalize_to_standard_backrefs() {
        let mut o = opts();
        o.regex = true;
        assert_eq!(
            normalize_boost_regex(r"(?<w>\w+) \g{w}").unwrap(),
            r"(?<w>\w+) \k<w>"
        );
        assert_eq!(normalize_boost_regex(r"(a)\g{1}").unwrap(), r"(a)\k<1>");
        assert_eq!(normalize_boost_regex(r"(a)\g1").unwrap(), r"(a)\k<1>");
        assert_eq!(
            normalize_boost_regex(r"(?<w>\w+) \g'w'").unwrap(),
            r"(?<w>\w+) \k'w'"
        );

        let m = find_all("ab ab cd", r"(?<w>\w+) \g{w}", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&"ab ab cd"[m[0].start..m[0].end], "ab ab");
        let (out, n) = replace_all("aa bb", r"(\w)\g{1}", "$1", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a b", 2));
        // Relative backrefs resolve against the groups opened so far.
        assert_eq!(normalize_boost_regex(r"(a)\g{-1}").unwrap(), r"(a)\k<1>");
    }

    #[test]
    fn boost_numeric_g_backrefs_keep_following_digits_separate() {
        let mut o = opts();
        o.regex = true;
        o.match_case = true;
        assert_eq!(
            normalize_boost_regex(r"([a-z])\g{1}0").unwrap(),
            r"([a-z])\k<1>0"
        );
        assert_eq!(
            normalize_boost_regex(r"([a-z])\g<1>0").unwrap(),
            r"([a-z])\k<1>0"
        );
        assert_eq!(
            normalize_boost_regex(r"([a-z])\g'1'0").unwrap(),
            r"([a-z])\k<1>0"
        );
        let m = find_all("aa0 bb0", r"([a-z])\g{1}0", &o, None).unwrap();
        assert_eq!(m.len(), 2, "{m:?}");
        assert!(m.iter().all(|m| m.end - m.start == 3), "{m:?}");
        let (out, n) = replace_all("aa0 bb0", r"([a-z])\g{1}0", "[$1]", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("[a] [b]", 2));
        let (out, n) = replace_all("aa0 bb0", r"(?|(a)|(b))\g{1}0", "$1", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a b", 2));
    }

    #[test]
    fn boost_relative_backrefs_resolve_to_absolute_groups() {
        let mut o = opts();
        o.regex = true;
        assert_eq!(normalize_boost_regex(r"(a)\g{-1}").unwrap(), r"(a)\k<1>");
        assert_eq!(
            normalize_boost_regex(r"(a)(b)\g{-2}\g{-1}").unwrap(),
            r"(a)(b)\k<1>\k<2>"
        );
        assert_eq!(normalize_boost_regex(r"(a)\g-1").unwrap(), r"(a)\k<1>");
        assert_eq!(
            normalize_boost_regex(r"(a)(b)\g'-1'").unwrap(),
            r"(a)(b)\k<2>"
        );
        assert_eq!(
            normalize_boost_regex(r"(a)(b)\k{-2}").unwrap(),
            r"(a)(b)\k<1>"
        );
        assert_eq!(
            normalize_boost_regex(r"(a)(b)\k<-1>").unwrap(),
            r"(a)(b)\k<2>"
        );
        // Groups are counted as they open, including an enclosing group.
        assert_eq!(
            normalize_boost_regex(r"((a)\g{-2})").unwrap(),
            r"((a)\k<1>)"
        );
        assert_eq!(
            normalize_boost_regex(r"(?<w>a\g{-1})").unwrap(),
            r"(?<w>a\k<1>)"
        );

        let text = "ab ab cd cd";
        let m = find_all(text, r"(\w+)\s\g{-1}", &o, None).unwrap();
        let found: Vec<&str> = m.iter().map(|m| &text[m.start..m.end]).collect();
        assert_eq!(found, vec!["ab ab", "cd cd"]);
        let m = find_all("abab", r"(a)(b)\g{-2}\g{-1}", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        let m = find_all("aa bb", r"(\w)\g-1", &o, None).unwrap();
        assert_eq!(m.len(), 2);
        let (out, n) = replace_all("aa bb", r"(\w)\g{-1}", "$1", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a b", 2));
        let (out, n) = replace_all("ab ab", r"(?<w>ab) \g{-1}", "${w}", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("ab", 1));

        // Out-of-range relative backrefs fail as invalid regex.
        for pattern in [r"\g{-1}", r"(a)\g{-2}", r"\g-1", r"(a)\k<-2>"] {
            let err = find_all("a", pattern, &o, None).unwrap_err();
            assert!(
                matches!(err, FindError::InvalidRegex(_)),
                "{pattern}: {err:?}"
            );
        }
    }

    #[test]
    fn boost_relative_recursion_resolves_to_absolute_groups() {
        let mut o = opts();
        o.regex = true;
        assert_eq!(
            normalize_boost_regex(r"(a(?-1)?b)").unwrap(),
            r"(a(?P>1)?b)"
        );
        let m = find_all("aabb", r"(a(?-1)?b)", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].start, m[0].end), (0, 4));

        assert_eq!(
            normalize_boost_regex(r"(?<x>a(?-1)?b)").unwrap(),
            r"(?<x>a(?P>1)?b)"
        );
        let m = find_all("aabb", r"(?<x>a(?-1)?b)", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].start, m[0].end), (0, 4));

        assert_eq!(
            normalize_boost_regex(r"(a)(b(?-2)?c)").unwrap(),
            r"(a)(b(?P>1)?c)"
        );
        let m = find_all("abac", r"(a)(b(?-2)?c)", &o, None).unwrap();
        assert_eq!(m.len(), 1, "{m:?}");
        assert_eq!((m[0].start, m[0].end), (0, 4));

        assert_eq!(normalize_boost_regex(r"(?+1)(a)").unwrap(), r"(?P>1)(a)");
        let m = find_all("aa", r"(?+1)(a)", &o, None).unwrap();
        assert_eq!(m.len(), 1, "{m:?}");
        assert_eq!((m[0].start, m[0].end), (0, 2));

        assert_eq!(
            normalize_boost_regex(r"(?+2)(a)(b)").unwrap(),
            r"(?P>2)(a)(b)"
        );
        let m = find_all("bab", r"(?+2)(a)(b)", &o, None).unwrap();
        assert_eq!(m.len(), 1, "{m:?}");
        assert_eq!((m[0].start, m[0].end), (0, 3));

        for pattern in [r"(?-1)(a)", r"(?+0)(a)"] {
            let err = find_all("a", pattern, &o, None).unwrap_err();
            assert!(
                matches!(err, FindError::InvalidRegex(_)),
                "{pattern}: {err:?}"
            );
        }
    }

    #[test]
    fn boost_named_char_and_unknown_escapes() {
        let mut o = opts();
        o.regex = true;
        assert_eq!(normalize_boost_regex(r"\N{newline}").unwrap(), r"\x{A}");
        assert_eq!(normalize_boost_regex(r"\N{space}").unwrap(), r"\x{20}");
        assert_eq!(normalize_boost_regex(r"\N{zero}").unwrap(), r"\x{30}");
        assert_eq!(normalize_boost_regex(r"\N{*}").unwrap(), r"\x{2A}");
        assert_eq!(normalize_boost_regex(r"\N{A}").unwrap(), r"\x{41}");

        let m = find_all("a\nb", r"\N{newline}", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].start, m[0].end), (1, 2));
        let m = find_all("a.b", r"\N{period}", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].start, m[0].end), (1, 2));
        let m = find_all(".", r"[\N{period}]", &o, None).unwrap();
        assert_eq!(m.len(), 1);

        for pattern in [
            r"\N",
            r"a\Nb",
            r"\N{}",
            r"\N{LATIN SMALL LETTER A}",
            r"\N{ch}",
        ] {
            let err = find_all("a", pattern, &o, None).unwrap_err();
            assert!(
                matches!(err, FindError::InvalidRegex(_)),
                "{pattern}: {err:?}"
            );
        }

        // Unknown alphabetic escapes are literals in Boost.
        assert_eq!(normalize_boost_regex(r"\q\O\F\y").unwrap(), "qOFy");
        let m = find_all("qOFy", r"\q\O\F\y", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].start, m[0].end), (0, 4));
        let m = find_all("X", r"[\X]", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        let m = find_all("q", r"[\q]", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        // Known escapes keep their semantics.
        assert_eq!(normalize_boost_regex(r"\d\w\s\q").unwrap(), r"\d\w\sq");
    }

    #[test]
    fn boost_combining_sequence_escape_matches_like_boost() {
        let mut o = opts();
        o.regex = true;
        o.match_case = true;
        let text = "e\u{0301}x";
        let m = find_all(text, r"\X", &o, None).unwrap();
        let found: Vec<&str> = m.iter().map(|m| &text[m.start..m.end]).collect();
        assert_eq!(found, vec!["e\u{0301}", "x"]);
        // Quantifier applies to the whole expansion.
        let m = find_all(text, r"\X+", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].start, m[0].end), (0, text.len()));
        // A leading combining mark is not part of a cluster.
        let text = "\u{0301}a";
        let m = find_all(text, r"\X", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&text[m[0].start..m[0].end], "a");
        let (out, n) = replace_all("e\u{0301}x", r"\X", "-", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("--", 2));
        // Inside a character class \X is literal X in Boost.
        assert_eq!(normalize_boost_regex(r"[\X]").unwrap(), r"[X]");
    }

    #[test]
    fn boost_unsupported_group_forms_are_explicit_errors() {
        let mut o = opts();
        o.regex = true;
        for pattern in [r"(a)(?(R)b|c)", r"(a)(?(R1)b|c)", r"(a)(?(R&a)b|c)"] {
            let err = find_all("ab", pattern, &o, None).unwrap_err();
            assert!(
                matches!(err, FindError::InvalidRegex(_)),
                "{pattern}: {err:?}"
            );
        }
        // Known conditional groups and ordinary alternatives still work.
        let m = find_all("ab", r"(a)(?(1)b|c)", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        let m = find_all("ab", r"(a)(?:b|c)", &o, None).unwrap();
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn branch_reset_shares_capture_numbers_and_replacement_slots() {
        let mut o = opts();
        o.regex = true;
        o.match_case = true;
        assert_eq!(
            normalize_boost_regex(r"(?|(a)|(b))").unwrap(),
            r"(?:(a)|(b))"
        );
        let m = find_all("foo bar", r"(?|(foo)|(bar))", &o, None).unwrap();
        assert_eq!(m.len(), 2, "{m:?}");
        let (out, n) = replace_all("foo bar", r"(?|(foo)|(bar))", "[$1]", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("[foo] [bar]", 2));

        // `$1` and `$2` follow the logical numbering shared by both branches.
        let (out, n) = replace_all(
            "12-34 ab:cd",
            r"(?|(\d+)-(\d+)|(\w+):(\w+))",
            "$1/$2",
            &o,
            None,
        )
        .unwrap();
        assert_eq!((out.as_str(), n), ("12/34 ab/cd", 2));

        // Groups before and after the branch reset keep their Boost numbers.
        let (out, n) = replace_all("xay xby", r"(x)(?|(a)|(b))(y)", "$1$2$3", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("xay xby", 2));

        // A logical group missing from one branch stays unmatched there.
        let (out, n) = replace_all("ab c", r"(?|(a)(b)|(c))", "<$1><$2>", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("<a><b> <c><>", 2));

        // Optional repetition (at most one execution) is safe and mapped.
        let (out, n) = replace_all("ac bc c", r"(?|(a)|(b))?c", "$1", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a b ", 3));
    }

    #[test]
    fn branch_reset_backrefs_names_and_nesting() {
        let mut o = opts();
        o.regex = true;
        o.match_case = true;
        // Backreference after a branch reset selects the branch that matched.
        let m = find_all("aa bb", r"(?|(a)|(b))\1", &o, None).unwrap();
        assert_eq!(m.len(), 2, "{m:?}");
        let (out, n) = replace_all("aa bb", r"(?|(a)|(b))\1", "$1", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a b", 2));
        // A backreference inside a branch refers to that branch's slot.
        let (out, n) = replace_all("aa bb", r"(?|(a)\1|(b)\1)", "$1", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a b", 2));
        // Relative backrefs use the logical group count.
        let m = find_all("xaa ybb", r"(?|(x)|(y))(?|(a)|(b))\g{-1}", &o, None).unwrap();
        assert_eq!(m.len(), 2, "{m:?}");
        // Named groups share a logical number across branches.
        let m = find_all("aa bb", r"(?|(?<w>a)|(?<w>b))\k<w>", &o, None).unwrap();
        assert_eq!(m.len(), 2, "{m:?}");
        let (out, n) = replace_all("aa bb", r"(?|(?<w>a)|(?<w>b))\k<w>", "${w}", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a b", 2));
        let (out, n) = replace_all("aa bb", r"(?|(?<w>a)|(?<w>b))(?P=w)", "$1", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a b", 2));
        let (out, n) = replace_all("aa bb", r"(?|(a)|(b))\g{1}", "$1", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a b", 2));
        // Different names on the same logical group resolve to that group's slot.
        let (out, n) = replace_all("a b", r"(?|(?<x>a)|(?<y>b))", "${x}", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a b", 2));
        // Nested branch resets keep both levels of logical numbering.
        let pattern = r"(?|((?|(a)|(b)))c|(d)e)";
        let (out, n) = replace_all("ac de", pattern, "$1/$2", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a/a d/", 2));
        // `(?|` inside \Q...\E stays literal and does not break branch parsing.
        let m = find_all("(?| b", r"(?|(\Q(?|\E)|(b))", &o, None).unwrap();
        assert_eq!(m.len(), 2, "{m:?}");
        let (out, n) = replace_all("(?| b", r"(?|(\Q(?|\E)|(b))", "[$1]", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("[(?|] [b]", 2));
    }

    #[test]
    fn branch_reset_conditionals_and_physical_rewrites() {
        let mut o = opts();
        o.regex = true;
        o.match_case = true;
        // `(?(2)...)` is rewritten to the physical group after the branch reset.
        let m = find_all("aX! bY!", r"(?|(a)|(b))(X|Y)(?(2)!)", &o, None).unwrap();
        assert_eq!(m.len(), 2, "{m:?}");
        assert!(m.iter().all(|m| m.end - m.start == 3), "{m:?}");
        // Assertion-style conditions keep their internal groups intact.
        let m = find_all("aX bY", r"(?|(a)|(b))(?((?=X))X|Y)", &o, None).unwrap();
        assert_eq!(m.len(), 2, "{m:?}");
    }

    #[test]
    fn branch_reset_unsupported_forms_are_explicit_errors() {
        let mut o = opts();
        o.regex = true;
        for pattern in [
            r"(?|(a)|(b))+",
            r"(?:(?|(a)|(b)))+",
            r"(?|(a)|(b))*",
            r"(?|(a)|(b)){2}",
            r"(?|(a)|(b))(?1)",
            r"(?|(?<x>a)|(b))(?R)",
            r"(?|(a)|(b))(?P>x)",
            r"(?|(a)|(b))(?(1)x|y)",
            r"(?|(?<x>a)|(b))(?(<x>)x|y)",
            r"(?|(?<x>a)|(?<y>b))(?<y>c)",
            r"(?|(a)|(b))(?(R)c|d)",
        ] {
            let err = find_all("ab", pattern, &o, None).unwrap_err();
            assert!(
                matches!(err, FindError::InvalidRegex(_)),
                "{pattern}: {err:?}"
            );
        }
        // A malformed branch reset is still rejected as an invalid regex.
        let err = find_all("a", r"(?|(a)", &o, None).unwrap_err();
        assert!(matches!(err, FindError::InvalidRegex(_)), "{err:?}");
    }

    #[test]
    fn branch_reset_handles_non_ascii_class_escapes_without_panicking() {
        let mut o = opts();
        o.regex = true;
        o.match_case = true;
        for pattern in [
            r"(?|a)[\あ]",
            r"(?|(a)|(b))[\cあ]",
            r"(?|(a)|(b))[\あ\cあ]",
            r"(?|(a)|(b))[x\あy]",
        ] {
            let result = find_all("あ", pattern, &o, None);
            assert!(
                result.is_ok() || matches!(result, Err(FindError::InvalidRegex(_))),
                "{pattern}: {result:?}"
            );
        }
        // Branch reset with a non-ASCII character class still searches and
        // replaces successfully.
        let m = find_all("aあ bあ", r"(?|(a)|(b))[あ]", &o, None).unwrap();
        assert_eq!(m.len(), 2, "{m:?}");
        let (out, n) = replace_all("aあ bあ", r"(?|(a)|(b))[あ]", "$1", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a b", 2));
    }

    #[test]
    fn branch_reset_class_leading_escapes_close_class_and_keep_capture_map() {
        let mut o = opts();
        o.regex = true;
        o.match_case = true;

        // A class whose first element is a braced escape must still close at
        // `]`, so the surrounding group and branch-reset alternatives parse.
        let m = find_all("aα b", r"(?|(a[\p{InGreek}])|(b))", &o, None).unwrap();
        assert_eq!(m.len(), 2, "{m:?}");
        let (out, n) = replace_all("aα b", r"(?|(a[\p{InGreek}])|(b))", "<$1>", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("<aα> <b>", 2));

        // Capture numbering and `$1`/`$2` stay aligned across both branches
        // for each leading escape form.
        for (class, sample) in [
            (r"[\p{InGreek}]", "α"),
            (r"[\P{InGreek}]", "A"),
            (r"[\N{period}]", "."),
            (r"[\x{3B1}]", "α"),
            (r"[\u]", "A"),
            (r"[\U]", "a"),
        ] {
            let pattern = format!(r"(?|(a{class})({class})|(b)(c))");
            let text = format!("a{sample}{sample} bc");
            let m = find_all(&text, &pattern, &o, None).unwrap();
            assert_eq!(m.len(), 2, "{class}: {m:?}");
            let expected = format!("a{sample}/{sample} b/c");
            let (out, n) = replace_all(&text, &pattern, "$1/$2", &o, None).unwrap();
            assert_eq!((out.as_str(), n), (expected.as_str(), 2), "{class}");
        }

        // Backreferences use the shared logical group after the class closes.
        let m = find_all("αα bb", r"(?|([\p{InGreek}])|(b))\1", &o, None).unwrap();
        assert_eq!(m.len(), 2, "{m:?}");
        let (out, n) = replace_all("αα bb", r"(?|([\p{InGreek}])|(b))\1", "$1", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("α b", 2));
    }

    #[test]
    fn boost_class_escapes_use_boost_semantics() {
        let mut o = opts();
        o.regex = true;
        o.match_case = true;
        // fancy-regex treats \h as a hex digit; Boost treats it as
        // horizontal whitespace.
        let text = "a \tA";
        let m = find_all(text, r"\h+", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&text[m[0].start..m[0].end], " \t");
        let m = find_all("a \tA", r"[\h]+", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&"a \tA"[m[0].start..m[0].end], " \t");

        // fancy-regex treats \v as a literal VT; Boost treats it as vertical
        // whitespace.
        let text = "a\n\x0b\x0cb";
        let m = find_all(text, r"\v+", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&text[m[0].start..m[0].end], "\n\x0b\x0c");

        let text = "axb ab";
        let m = find_all(text, r"a\Cb", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&text[m[0].start..m[0].end], "axb");

        // \u is uppercase in Boost (not a \uXXXX hex escape).
        let text = "abcABCD";
        let m = find_all(text, r"\u+", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&text[m[0].start..m[0].end], "ABCD");
        assert_eq!(m[0].start, 3);
        let m = find_all(text, r"\l+", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&text[m[0].start..m[0].end], "abc");
        assert_eq!(
            normalize_boost_regex(r"\u\l+").unwrap(),
            r"\p{upper}\p{lower}+"
        );
        assert_eq!(
            normalize_boost_regex(r"\L\U").unwrap(),
            r"\P{lower}\P{upper}"
        );

        let m = find_all("8 9 F G", r"\p{xdigit}", &o, None).unwrap();
        let found: Vec<&str> = m.iter().map(|m| &"8 9 F G"[m.start..m.end]).collect();
        assert_eq!(found, vec!["8", "9", "F"]);
        assert_eq!(normalize_boost_regex(r"\pd+").unwrap(), r"\p{digit}+");
        assert_eq!(normalize_boost_regex(r"\Pw").unwrap(), r"\W");

        // \0ddd octal escapes are supported by Boost.
        let m = find_all("A", r"\0101", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].start, m[0].end), (0, 1));
        // \cX ASCII control escapes.
        let m = find_all("x\x01y", r"\cA", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].start, m[0].end), (1, 2));
    }

    #[test]
    fn boost_named_class_expansions_compile_and_match() {
        let mut o = opts();
        o.regex = true;
        o.match_case = true;
        assert_eq!(normalize_boost_regex(r"\p{word}+").unwrap(), r"\w+");
        assert_eq!(normalize_boost_regex(r"\P{word}+").unwrap(), r"\W+");
        assert_eq!(
            normalize_boost_regex(r"\p{alnum}").unwrap(),
            r"[\p{L}\p{N}]"
        );
        assert_eq!(
            normalize_boost_regex(r"\P{alnum}").unwrap(),
            r"[^\p{L}\p{N}]"
        );
        assert_eq!(
            normalize_boost_regex(r"\p{graph}").unwrap(),
            r"[^\p{Z}\p{C}]"
        );
        assert_eq!(
            normalize_boost_regex(r"\p{print}").unwrap(),
            r"[^\p{C}\p{Zl}\p{Zp}]"
        );
        assert_eq!(normalize_boost_regex(r"\p{blank}").unwrap(), r"[\p{Zs}\t]");

        let text = "ab_1 あ2!";
        let found: Vec<&str> = find_all(text, r"\p{word}+", &o, None)
            .unwrap()
            .iter()
            .map(|m| &text[m.start..m.end])
            .collect();
        assert_eq!(found, vec!["ab_1", "あ2"]);
        let (out, n) = replace_all("ab! cd?", r"\P{word}", "_", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("ab__cd_", 3));

        let text = "a1_あ2";
        let found: Vec<&str> = find_all(text, r"\p{alnum}+", &o, None)
            .unwrap()
            .iter()
            .map(|m| &text[m.start..m.end])
            .collect();
        assert_eq!(found, vec!["a1", "あ2"]);
        let (out, n) = replace_all("a1_!", r"\P{alnum}+", "-", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a1-", 1));

        let text = "a!\n \tあ";
        let found: Vec<&str> = find_all(text, r"\p{graph}+", &o, None)
            .unwrap()
            .iter()
            .map(|m| &text[m.start..m.end])
            .collect();
        assert_eq!(found, vec!["a!", "あ"]);
        let (out, n) = replace_all("a b", r"\P{graph}+", "_", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a_b", 1));

        let text = "a! \n\tあ";
        let found: Vec<&str> = find_all(text, r"\p{print}+", &o, None)
            .unwrap()
            .iter()
            .map(|m| &text[m.start..m.end])
            .collect();
        assert_eq!(found, vec!["a! ", "あ"]);
        let (out, n) = replace_all("a\nb", r"\P{print}+", "_", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a_b", 1));

        let text = "a \tb\n";
        let found: Vec<&str> = find_all(text, r"\p{blank}+", &o, None)
            .unwrap()
            .iter()
            .map(|m| &text[m.start..m.end])
            .collect();
        assert_eq!(found, vec![" \t"]);
        let (out, n) = replace_all("a \tb", r"\p{blank}+", "_", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a_b", 1));
        let found: Vec<&str> = find_all(text, r"\P{blank}+", &o, None)
            .unwrap()
            .iter()
            .map(|m| &text[m.start..m.end])
            .collect();
        assert_eq!(found, vec!["a", "b\n"]);
    }

    #[test]
    fn boost_unicode_general_categories_take_precedence_over_posix_names() {
        let mut o = opts();
        o.regex = true;
        o.match_case = true;

        // Standard Unicode general categories are forwarded untouched instead
        // of colliding with Boost's case-insensitive single-letter classes.
        for pattern in [
            r"\p{L}", r"\P{L}", r"\p{M}", r"\p{N}", r"\p{P}", r"\p{S}", r"\P{S}", r"\p{Z}",
            r"\p{C}", r"\p{Lu}", r"\p{Ll}", r"\p{Nd}", r"\p{Cn}", r"\pL", r"\PS",
        ] {
            assert_eq!(
                normalize_boost_regex(pattern).unwrap(),
                pattern,
                "{pattern}"
            );
        }

        // Boost's POSIX class names remain case-insensitive for non-category
        // spellings.
        for (pattern, expected) in [
            (r"\p{digit}", r"\p{digit}"),
            (r"\p{DIGIT}", r"\p{digit}"),
            (r"\p{space}", r"\p{space}"),
            (r"\p{SPACE}", r"\p{space}"),
            (r"\p{lower}", r"\p{lower}"),
            (r"\p{LOWER}", r"\p{lower}"),
            (r"\p{l}", r"\p{lower}"),
            (r"\p{s}", r"\p{space}"),
            (r"\pU", r"\p{upper}"),
        ] {
            assert_eq!(
                normalize_boost_regex(pattern).unwrap(),
                expected,
                "{pattern}"
            );
        }

        let matched = |text: &str, pattern: &str| -> Vec<String> {
            find_all(text, pattern, &o, None)
                .unwrap()
                .iter()
                .map(|m| text[m.start..m.end].to_string())
                .collect()
        };
        assert_eq!(matched("a1!αあ", r"\p{L}+"), vec!["a", "αあ"]);
        assert_eq!(matched("a1!αあ", r"\pL+"), vec!["a", "αあ"]);
        assert_eq!(matched("a $+ \t", r"\p{S}"), vec!["$", "+"]);
        assert_eq!(matched("a $+ \t", r"\pS"), vec!["$", "+"]);
        assert_eq!(matched("a $+ \t", r"\p{space}"), vec![" ", " ", "\t"]);
        assert_eq!(matched("AbγΔ", r"\p{Lu}"), vec!["A", "Δ"]);
        assert_eq!(matched("AbγΔ", r"\p{Ll}"), vec!["b", "γ"]);
        assert_eq!(matched("a$1", r"[\p{L}\p{S}]"), vec!["a", "$"]);

        let (out, n) = replace_all("a1α2", r"\p{L}", "X", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("X1X2", 2));
        let (out, n) = replace_all("a$b+ c", r"\p{S}", "?", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("a?b? c", 2));
        let (out, n) = replace_all("aa$$ b", r"(?|(\p{L})|(\p{S}))\1", "<$1>", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("<a><$> b", 2));
    }

    #[test]
    fn boost_recursion_and_unsupported_escapes() {
        let mut o = opts();
        o.regex = true;
        assert_eq!(normalize_boost_regex(r"a(?R)?b").unwrap(), r"a(?P>0)?b");
        let m = find_all("aabb", r"a(?R)?b", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].start, m[0].end), (0, 4));
        assert_eq!(
            normalize_boost_regex(r"(?<x>a(?&x)?b)").unwrap(),
            r"(?<x>a(?P>x)?b)"
        );
        let m = find_all("aabb", r"(?<x>a(?&x)?b)", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].start, m[0].end), (0, 4));

        // \N{...} cannot be ported without Boost's collating-name table;
        // report it instead of letting fancy-regex misparse it.
        let err = find_all("a", r"\N{LATIN SMALL LETTER A}", &o, None).unwrap_err();
        assert!(matches!(err, FindError::InvalidRegex(_)), "{err:?}");
        // Existing look-around/backreference patterns pass through unchanged.
        for pattern in [
            r"(?<=foo )\w+",
            r"(?<!foo )ba\w",
            r"\d+(?=px)",
            r"(\w+) \1",
            r"(?<w>\w+) \k<w>",
            r"\w+\K=",
            r"(?# comment)a",
        ] {
            assert_eq!(
                normalize_boost_regex(pattern).unwrap(),
                pattern,
                "{pattern}"
            );
        }
    }

    #[test]
    fn find_and_replace_in_files_support_boost_quote_escape() {
        let dir = std::env::temp_dir().join(format!("npp-fif-boost-q-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, "a+b\nplain\n").unwrap();
        let opts = SearchOptions {
            regex: true,
            ..SearchOptions::default()
        };
        let found = find_in_files(&dir, r"\Qa+b\E", &opts, 100, 100).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].line, 0);
        let result = replace_in_files_filtered_with_options(
            &dir,
            r"\Qa+b\E",
            "X",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(result.total, 1);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "X\nplain\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_and_replace_in_files_support_boost_relative_and_named_escapes() {
        let dir = std::env::temp_dir().join(format!("npp-fif-boost-rel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, "aa\nrr\n").unwrap();
        let opts = SearchOptions {
            regex: true,
            match_case: true,
            ..SearchOptions::default()
        };
        let found = find_in_files(&dir, r"(\w)\g{-1}", &opts, 100, 100).unwrap();
        assert_eq!(found.len(), 2, "{found:?}");
        let result = replace_in_files_filtered_with_options(
            &dir,
            r"(\w)\g{-1}",
            "$1",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(result.total, 2);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a\nr\n");

        std::fs::write(&path, "a.b\n").unwrap();
        let found = find_in_files(&dir, r"\N{period}", &opts, 100, 100).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        let result = replace_in_files_filtered_with_options(
            &dir,
            r"\N{period}",
            "!",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(result.total, 1);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a!b\n");

        std::fs::write(&path, "e\u{0301}x").unwrap();
        let found = find_in_files(&dir, r"\X", &opts, 100, 100).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        let result = replace_in_files_filtered_with_options(
            &dir,
            r"\X",
            "-",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(result.total, 2);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "--");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_and_replace_in_files_support_branch_reset() {
        let dir = std::env::temp_dir().join(format!("npp-fif-branch-reset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, "aa\nbb\n").unwrap();
        let opts = SearchOptions {
            regex: true,
            match_case: true,
            ..SearchOptions::default()
        };
        let found = find_in_files(&dir, r"(?|(a)|(b))\1", &opts, 100, 100).unwrap();
        assert_eq!(found.len(), 2, "{found:?}");
        let result = replace_in_files_filtered_with_options(
            &dir,
            r"(?|(a)|(b))\1",
            "[$1]",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(result.total, 2);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[a]\n[b]\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_and_replace_in_files_support_boost_classes_numeric_g_and_extended_comments() {
        let dir = std::env::temp_dir().join(format!("npp-fif-boost-review-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        let opts = SearchOptions {
            regex: true,
            match_case: true,
            ..SearchOptions::default()
        };

        std::fs::write(&path, "ab_1 あ!\n").unwrap();
        let found = find_in_files(&dir, r"\p{word}+", &opts, 100, 100).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        let result = replace_in_files_filtered_with_options(
            &dir,
            r"\p{word}+",
            "W",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(result.total, 2);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "W W!\n");

        std::fs::write(&path, "aa0 bb0\n").unwrap();
        let found = find_in_files(&dir, r"([a-z])\g{1}0", &opts, 100, 100).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        let result = replace_in_files_filtered_with_options(
            &dir,
            r"([a-z])\g{1}0",
            "[$1]",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(result.total, 2);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[a] [b]\n");

        std::fs::write(&path, "aa bb\n").unwrap();
        let pattern = "(?x)([a-z]) # (b)\n\\g{-1}";
        let found = find_in_files(&dir, pattern, &opts, 100, 100).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        let result = replace_in_files_filtered_with_options(
            &dir,
            pattern,
            "X",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(result.total, 2);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "X X\n");

        std::fs::write(&path, "aあ\nbあ\n").unwrap();
        let found = find_in_files(&dir, r"(?|(a)|(b))[あ]", &opts, 100, 100).unwrap();
        assert_eq!(found.len(), 2, "{found:?}");
        let result = replace_in_files_filtered_with_options(
            &dir,
            r"(?|(a)|(b))[あ]",
            "$1",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(result.total, 2);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a\nb\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn regex_replacement_keeps_ascii_capture_names() {
        let mut o = opts();
        o.regex = true;
        let (out, n) = replace_all("foo", "(foo)", "$1円", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("foo円", 1));
        let (out, n) = replace_all("foo", "(foo)", "${1}円", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("foo円", 1));
        let (out, n) = replace_all("foo", "(foo)", "$$1", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("$1", 1));
    }

    #[test]
    fn look_around_sees_context_outside_the_search_range() {
        let mut o = opts();
        o.regex = true;
        let m = find_all("xfoo", "(?<=x)foo", &o, Some((1, 4))).unwrap();
        assert_eq!(m, vec![Match { start: 1, end: 4 }]);
        // Scintilla/Boost stops at the range end, so lookahead cannot read past it.
        let m = find_all("fooy", "foo(?=y)", &o, Some((0, 3))).unwrap();
        assert!(m.is_empty());
        let m = find_all("fooy", "foo(?!y)", &o, Some((0, 3))).unwrap();
        assert_eq!(m, vec![Match { start: 0, end: 3 }]);
        let m = find_all("fooy", r"foo(?=y)\B", &o, Some((0, 3))).unwrap();
        assert!(m.is_empty());
        let m = find_all("fooy", "foo(?=y)", &o, Some((0, 4))).unwrap();
        assert_eq!(m, vec![Match { start: 0, end: 3 }]);
        let (out, n) = replace_all("xfoo", "(?<=x)foo", "bar", &o, Some((1, 4))).unwrap();
        assert_eq!((out.as_str(), n), ("xbar", 1));
        let (out, n) = replace_all("xfoo", r"x\Kfoo", "bar", &o, Some((0, 4))).unwrap();
        assert_eq!((out.as_str(), n), ("xbar", 1));
    }

    #[test]
    fn literal_replacement_is_not_expanded() {
        let (out, count) = replace_all("a b", "b", "$1\\n", &opts(), None).unwrap();
        assert_eq!(out, "a $1\\n");
        assert_eq!(count, 1);
    }

    #[test]
    fn forward_and_backward_with_wrap() {
        let text = "one two one two";
        let mut o = opts();
        let m = find_next(text, "one", 1, &o, None).unwrap().unwrap();
        assert_eq!(m.start, 8); // wraps around
        o.direction = Direction::Backward;
        let m = find_next(text, "one", 8, &o, None).unwrap().unwrap();
        assert_eq!(m.start, 0);
        let m = find_next(text, "one", 0, &o, None).unwrap().unwrap();
        assert_eq!(m.start, 8); // wraps backward
        o.wrap_around = false;
        assert!(find_next(text, "one", 0, &o, None).unwrap().is_none());
    }

    #[test]
    fn search_in_selection_range() {
        let text = "foo bar foo";
        let m = find_next(text, "foo", 0, &opts(), Some((4, 11))).unwrap();
        assert_eq!(m.unwrap().start, 8);
    }

    #[test]
    fn whole_word_boundaries_use_the_full_document_at_range_edges() {
        let mut o = opts();
        o.whole_word = true;
        // Range (0, 3) selects "foo" inside "foobar": it is not a whole word.
        assert!(
            find_all("foobar foo", "foo", &o, Some((0, 3)))
                .unwrap()
                .is_empty()
        );
        assert!(
            find_next("foobar foo", "foo", 0, &o, Some((0, 3)))
                .unwrap()
                .is_none()
        );
        let (out, n) = replace_all("foobar foo", "foo", "x", &o, Some((0, 3))).unwrap();
        assert_eq!((out.as_str(), n), ("foobar foo", 0));

        // Same through the folded-kana path.
        o.fold_kana = true;
        assert!(
            find_all("foobar foo", "foo", &o, Some((0, 3)))
                .unwrap()
                .is_empty()
        );
        assert!(
            find_next("foobar foo", "foo", 0, &o, Some((0, 3)))
                .unwrap()
                .is_none()
        );
        let (out, n) = replace_all("foobar foo", "foo", "x", &o, Some((0, 3))).unwrap();
        assert_eq!((out.as_str(), n), ("foobar foo", 0));

        // A non-word character outside the range still forms a boundary.
        o.fold_kana = false;
        let all = find_all("foo bar", "foo", &o, Some((0, 3))).unwrap();
        assert_eq!(all, vec![Match { start: 0, end: 3 }]);
    }

    #[test]
    fn errors() {
        assert_eq!(
            find_all("abc", "", &opts(), None),
            Err(FindError::EmptyPattern)
        );
        let mut o = opts();
        o.regex = true;
        assert!(matches!(
            find_all("abc", "(", &o, None),
            Err(FindError::InvalidRegex(_))
        ));
    }

    #[test]
    fn find_in_files_decodes_utf16_and_latin1() {
        use crate::encoding::{Encoding, encode};
        let dir = std::env::temp_dir().join(format!("npp-fif-enc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("utf16le.txt"),
            encode("日本語の検索\n", Encoding::Utf16Le),
        )
        .unwrap();
        std::fs::write(
            dir.join("utf16be.txt"),
            encode("日本語の検索\n", Encoding::Utf16Be),
        )
        .unwrap();
        std::fs::write(
            dir.join("latin1.txt"),
            encode("caf\u{00e9}\n", Encoding::Ansi),
        )
        .unwrap();
        let o = opts();
        let results = find_in_files(&dir, "日本語", &o, 10, 10).unwrap();
        assert_eq!(results.len(), 2, "{results:?}");
        assert!(results.iter().any(|m| m.path.ends_with("utf16le.txt")));
        assert!(results.iter().any(|m| m.path.ends_with("utf16be.txt")));
        let results = find_in_files(&dir, "caf\u{00e9}", &o, 10, 10).unwrap();
        assert_eq!(results.len(), 1, "{results:?}");
        assert!(results[0].path.ends_with("latin1.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_in_files_walks_directory() {
        let dir = std::env::temp_dir().join(format!("npp-fif-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), "hello\nworld\n").unwrap();
        std::fs::write(dir.join("sub/b.txt"), "HELLO\n").unwrap();
        std::fs::write(dir.join("bin.dat"), [0u8, 1, 2]).unwrap();
        let opts = SearchOptions::default();
        let matches = find_in_files(&dir, "hello", &opts, 100, 100).unwrap();
        assert_eq!(matches.len(), 2, "{matches:?}");
        assert!(
            matches
                .iter()
                .all(|m| m.path.to_string_lossy().ends_with(".txt"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn file_filters_include_exclude_and_dirs() {
        let dir = std::env::temp_dir().join(format!("npp-fif-filter-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("tests")).unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::create_dir_all(dir.join("sub/logs")).unwrap();
        std::fs::write(dir.join("a.rs"), "needle\n").unwrap();
        std::fs::write(dir.join("b.txt"), "needle\n").unwrap();
        std::fs::write(dir.join("tests/c.rs"), "needle\n").unwrap();
        std::fs::write(dir.join("sub/d.rs"), "needle\n").unwrap();
        std::fs::write(dir.join("sub/logs/e.rs"), "needle\n").unwrap();
        let opts = SearchOptions::default();

        let only_rs = FileFilter::parse("*.rs");
        let matches = find_in_files_filtered(&dir, "needle", &opts, &only_rs, 100, 100).unwrap();
        assert_eq!(matches.len(), 4, "{matches:?}");
        assert!(matches.iter().all(|m| !m.path.ends_with("b.txt")));

        let exclude_rs = FileFilter::parse("*.rs !d.rs");
        let matches = find_in_files_filtered(&dir, "needle", &opts, &exclude_rs, 100, 100).unwrap();
        assert_eq!(matches.len(), 3, "{matches:?}");
        assert!(matches.iter().all(|m| !m.path.ends_with("d.rs")));

        let excl_root_dir = FileFilter::parse("*.rs !\\tests");
        let matches =
            find_in_files_filtered(&dir, "needle", &opts, &excl_root_dir, 100, 100).unwrap();
        assert_eq!(matches.len(), 3, "{matches:?}");
        assert!(matches.iter().all(|m| !m.path.ends_with("c.rs")));

        let excl_recursive = FileFilter::parse("*.rs !+\\logs");
        let matches =
            find_in_files_filtered(&dir, "needle", &opts, &excl_recursive, 100, 100).unwrap();
        assert_eq!(matches.len(), 3, "{matches:?}");
        assert!(matches.iter().all(|m| !m.path.ends_with("e.rs")));

        let only_excl = FileFilter::parse("!*.txt");
        let matches = find_in_files_filtered(&dir, "needle", &opts, &only_excl, 100, 100).unwrap();
        assert_eq!(matches.len(), 4, "{matches:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn walk_options_control_recursion_and_hidden_entries() {
        let dir = std::env::temp_dir().join(format!("npp-fif-walk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        std::fs::write(dir.join("a.txt"), "needle\n").unwrap();
        std::fs::write(dir.join(".dot.txt"), "needle\n").unwrap();
        std::fs::write(dir.join("sub/b.txt"), "needle\n").unwrap();
        std::fs::write(dir.join(".hidden/c.txt"), "needle\n").unwrap();
        let opts = SearchOptions::default();
        let filters = FileFilter::parse("");

        let default = find_in_files_filtered_with_options(
            &dir,
            "needle",
            &opts,
            &filters,
            WalkOptions::default(),
            100,
            100,
        )
        .unwrap();
        assert_eq!(default.len(), 2, "{default:?}");
        assert!(default.iter().all(
            |m| !m.path.to_string_lossy().contains(".hidden") && !m.path.ends_with(".dot.txt")
        ));

        let hidden = find_in_files_filtered_with_options(
            &dir,
            "needle",
            &opts,
            &filters,
            WalkOptions {
                recursive: true,
                include_hidden: true,
            },
            100,
            100,
        )
        .unwrap();
        assert_eq!(hidden.len(), 4, "{hidden:?}");

        let non_recursive = find_in_files_filtered_with_options(
            &dir,
            "needle",
            &opts,
            &filters,
            WalkOptions {
                recursive: false,
                include_hidden: false,
            },
            100,
            100,
        )
        .unwrap();
        assert_eq!(non_recursive.len(), 1, "{non_recursive:?}");
        assert!(non_recursive[0].path.ends_with("a.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_in_files_rewrites_matching_files_and_preserves_formatting() {
        let dir = std::env::temp_dir().join(format!("npp-fif-replace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let crlf = dir.join("a.txt");
        std::fs::write(&crlf, b"foo\r\nbar\nfoo").unwrap();
        let excluded = dir.join("b.log");
        std::fs::write(&excluded, "foo\n").unwrap();
        let nested = dir.join("sub/c.txt");
        std::fs::write(&nested, "foo\n").unwrap();
        let skipped = dir.join("skip.txt");
        std::fs::write(&skipped, "foo\n").unwrap();

        let opts = SearchOptions::default();
        let filters = FileFilter::parse("*.txt");
        let result = replace_in_files_filtered_with_options(
            &dir,
            "foo",
            "baz",
            &opts,
            &filters,
            WalkOptions::default(),
            std::slice::from_ref(&skipped),
            100,
        )
        .unwrap();
        assert_eq!(result.total, 3, "{result:?}");
        assert!(result.failed.is_empty());
        assert_eq!(result.files.len(), 2);
        assert_eq!(std::fs::read(&crlf).unwrap(), b"baz\r\nbar\nbaz");
        assert_eq!(std::fs::read_to_string(&excluded).unwrap(), "foo\n");
        assert_eq!(std::fs::read_to_string(&nested).unwrap(), "baz\n");
        assert_eq!(std::fs::read_to_string(&skipped).unwrap(), "foo\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_in_files_regex_captures_and_utf16() {
        let dir = std::env::temp_dir().join(format!("npp-fif-replace-re-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let regex_file = dir.join("caps.txt");
        std::fs::write(&regex_file, "a1 b22\n").unwrap();
        let utf16_file = dir.join("wide.txt");
        std::fs::write(&utf16_file, [0xFF, 0xFE, b'f', 0, b'o', 0, b'o', 0]).unwrap();

        let opts = SearchOptions {
            regex: true,
            ..SearchOptions::default()
        };
        let result = replace_in_files_filtered_with_options(
            &dir,
            r"(\w)(\d+)",
            "$1[$2]",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(result.total, 2, "{result:?}");
        assert_eq!(
            std::fs::read_to_string(&regex_file).unwrap(),
            "a[1] b[22]\n"
        );
        assert_eq!(
            std::fs::read(&utf16_file).unwrap(),
            [0xFF, 0xFE, b'f', 0, b'o', 0, b'o', 0]
        );

        let literal = SearchOptions::default();
        replace_in_files_filtered_with_options(
            &dir,
            "foo",
            "bar",
            &literal,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(
            std::fs::read(&utf16_file).unwrap(),
            [0xFF, 0xFE, b'b', 0, b'a', 0, b'r', 0]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_in_files_rejects_invalid_regex_without_writing() {
        let dir = std::env::temp_dir().join(format!("npp-fif-replace-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, "foo\n").unwrap();
        let opts = SearchOptions {
            regex: true,
            ..SearchOptions::default()
        };
        let err = replace_in_files_filtered_with_options(
            &dir,
            "(",
            "bar",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap_err();
        assert!(matches!(err, FindError::InvalidRegex(_)));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "foo\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_in_files_reports_truncation_and_refuses_encoding_fallback() {
        let dir =
            std::env::temp_dir().join(format!("npp-fif-replace-limit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.txt", "b.txt"] {
            std::fs::write(dir.join(name), "foo\n").unwrap();
        }
        let opts = SearchOptions::default();
        let result = replace_in_files_filtered_with_options(
            &dir,
            "foo",
            "bar",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            1,
        )
        .unwrap();
        assert!(result.truncated);
        assert_eq!(result.files.len(), 1);

        let fallback_dir =
            std::env::temp_dir().join(format!("npp-fif-replace-fb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&fallback_dir);
        std::fs::create_dir_all(&fallback_dir).unwrap();
        let cp = fallback_dir.join("cp.txt");
        let original = b"# coding: windows-1252\nfoo\n";
        std::fs::write(&cp, original).unwrap();
        let result = replace_in_files_filtered_with_options(
            &fallback_dir,
            "foo",
            "日本",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(result.total, 0);
        assert_eq!(result.failed, vec![cp.clone()]);
        assert_eq!(std::fs::read(&cp).unwrap(), original);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&fallback_dir);
    }

    #[test]
    fn list_find_and_replace_work_on_explicit_files() {
        let dir = std::env::temp_dir().join(format!("npp-fif-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        std::fs::write(&a, "foo\nfoo\n").unwrap();
        std::fs::write(&b, "foo\n").unwrap();
        let opts = SearchOptions::default();
        let found = find_in_files_list(&[a.clone(), b.clone()], "foo", &opts, 100, 100).unwrap();
        assert_eq!(found.len(), 3, "{found:?}");
        let result = replace_in_files_list(
            &[a.clone(), b.clone()],
            "foo",
            "bar",
            &opts,
            std::slice::from_ref(&b),
            100,
        )
        .unwrap();
        assert_eq!(result.total, 2);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "bar\nbar\n");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "foo\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wildcard_filter_matching() {
        let f = FileFilter::parse("*.cpp *.h");
        assert!(f.allows_file_name("main.cpp"));
        assert!(f.allows_file_name("MAIN.H"));
        assert!(!f.allows_file_name("main.rs"));
        let f = FileFilter::parse("*.* !*.log");
        assert!(f.allows_file_name("Makefile"));
        assert!(f.allows_file_name("a.txt"));
        assert!(!f.allows_file_name("a.log"));
    }

    #[test]
    fn boost_in_blocks_and_scripts_are_normalized() {
        let mut o = opts();
        o.regex = true;
        o.match_case = true;
        let matched = |text: &str, pattern: &str| -> Vec<String> {
            find_all(text, pattern, &o, None)
                .unwrap()
                .iter()
                .map(|m| text[m.start..m.end].to_string())
                .collect()
        };

        assert_eq!(
            normalize_boost_regex(r"\p{InGreek}").unwrap(),
            r"[\x{370}-\x{3FF}]"
        );
        assert_eq!(
            normalize_boost_regex(r"\P{InGreek}").unwrap(),
            r"[^\x{370}-\x{3FF}]"
        );
        assert_eq!(
            normalize_boost_regex(r"\p{InBasicLatin}").unwrap(),
            r"[\x{0}-\x{7F}]"
        );
        assert_eq!(
            normalize_boost_regex(r"\p{InLatin-1 Supplement}").unwrap(),
            r"[\x{80}-\x{FF}]"
        );
        assert_eq!(
            normalize_boost_regex(r"\p{InLatin-1_Supplement}").unwrap(),
            r"[\x{80}-\x{FF}]"
        );
        assert_eq!(
            normalize_boost_regex(r"\p{in_greek}").unwrap(),
            r"[\x{370}-\x{3FF}]"
        );
        assert_eq!(normalize_boost_regex(r"\p{InHan}").unwrap(), r"\p{Han}");
        assert_eq!(
            normalize_boost_regex(r"\P{InCanadian_Aboriginal}").unwrap(),
            r"\P{Canadian_Aboriginal}"
        );
        // Existing Unicode script properties that begin with "In" are untouched.
        assert_eq!(
            normalize_boost_regex(r"\p{Inherited}").unwrap(),
            r"\p{Inherited}"
        );
        assert_eq!(
            normalize_boost_regex(r"\p{Inscriptional_Pahlavi}").unwrap(),
            r"\p{Inscriptional_Pahlavi}"
        );
        // Unknown block/script names are passed through for an explicit error.
        assert_eq!(
            normalize_boost_regex(r"\p{InNotARealBlock}").unwrap(),
            r"\p{InNotARealBlock}"
        );
        let err = find_all("abc", r"\p{InNotARealBlock}", &o, None).unwrap_err();
        assert!(matches!(err, FindError::InvalidRegex(_)), "{err:?}");
        assert_eq!(
            normalize_boost_regex(r"\p{IsGreek}").unwrap(),
            r"\p{IsGreek}"
        );
        assert_eq!(matched("α", r"\p{IsGreek}"), vec!["α"]);

        // Block semantics (not script semantics): InGreek is Greek and Coptic,
        // so Greek Extended is excluded.
        assert_eq!(
            matched("Aéαω\u{1F00}Жあア日", r"\p{InGreek}"),
            vec!["α", "ω"]
        );
        assert_eq!(matched("Aαb", r"\P{InGreek}"), vec!["A", "b"]);
        assert_eq!(matched("Aé", r"\p{InBasicLatin}"), vec!["A"]);
        assert_eq!(matched("Aé", r"\P{InBasicLatin}"), vec!["é"]);
        assert_eq!(matched("Aé", r"\p{InLatin-1 Supplement}"), vec!["é"]);
        assert_eq!(matched("Aé", r"\p{in_latin-1_supplement}"), vec!["é"]);
        assert_eq!(matched("Жaあア日", r"\p{InCyrillic}"), vec!["Ж"]);
        assert_eq!(matched("Жaあア日", r"\p{InHiragana}"), vec!["あ"]);
        assert_eq!(matched("Жaあア日", r"\p{InKatakana}"), vec!["ア"]);
        assert_eq!(matched("Жaあア日", r"\p{InHan}"), vec!["日"]);
        assert_eq!(
            matched("Жaあア日", r"\p{InCJKUnifiedIdeographs}"),
            vec!["日"]
        );
        assert_eq!(matched("Жaあア日", r"\p{InCJK}"), vec!["日"]);
        assert_eq!(matched("\u{0301}a", r"\p{Inherited}"), vec!["\u{0301}"]);

        // Flags around the escape do not interfere with normalization.
        assert_eq!(matched("Aα", r"(?i)\p{InGreek}"), vec!["α"]);
        assert_eq!(matched("Aα", r"(?i:\p{InGreek})"), vec!["α"]);

        // Character classes, negated classes, and negated properties.
        assert_eq!(matched("Aéα", r"[\p{InBasicLatin}]+"), vec!["A"]);
        assert_eq!(matched("Aé", r"[\p{InLatin-1 Supplement}]"), vec!["é"]);
        assert_eq!(matched("Aé", r"[\P{InBasicLatin}]"), vec!["é"]);
        assert_eq!(matched("Aα", r"[^\p{InGreek}]"), vec!["A"]);
        assert_eq!(matched("Aα", r"[^\P{InGreek}]"), vec!["α"]);
        assert_eq!(
            matched("AαЖ", r"[\p{InGreek}\p{InCyrillic}]"),
            vec!["α", "Ж"]
        );
        assert_eq!(matched("AαЖ", r"[^A\p{InGreek}]"), vec!["Ж"]);
        assert_eq!(matched("日あ", r"[\p{InHan}]"), vec!["日"]);
        assert_eq!(matched("日あ", r"[\P{InHan}]"), vec!["あ"]);

        // \Q...\E and escaped backslashes are not rewritten.
        let quoted = normalize_boost_regex(r"\Q\p{InGreek}\E").unwrap();
        assert!(!quoted.contains(r"\x{370}"), "{quoted}");
        assert_eq!(
            matched(r"\p{InGreek}", r"\Q\p{InGreek}\E"),
            vec![r"\p{InGreek}"]
        );
        assert_eq!(
            normalize_boost_regex(r"\\p{InGreek}").unwrap(),
            r"\\p{InGreek}"
        );

        // Existing normalizations compose with In blocks.
        let m = find_all("αα ЖЖ", r"(?|(\p{InGreek})|(\p{InCyrillic}))\1", &o, None).unwrap();
        assert_eq!(m.len(), 2);
        let (out, n) = replace_all("αβ", r"\p{InGreek}", "G", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("GG", 2));
    }

    #[test]
    fn find_and_replace_in_files_support_boost_in_blocks() {
        let dir = std::env::temp_dir().join(format!("npp-fif-boost-in-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, "αβ\nabc\n").unwrap();
        let opts = SearchOptions {
            regex: true,
            match_case: true,
            ..SearchOptions::default()
        };
        let found = find_in_files(&dir, r"\p{InGreek}+", &opts, 100, 100).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].line, 0);
        let result = replace_in_files_filtered_with_options(
            &dir,
            r"\p{InGreek}+",
            "G",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(result.total, 1);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "G\nabc\n");

        std::fs::write(&path, "abc\n").unwrap();
        let err = replace_in_files_filtered_with_options(
            &dir,
            r"\p{InNotARealBlock}",
            "x",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap_err();
        assert!(matches!(err, FindError::InvalidRegex(_)), "{err:?}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "abc\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
