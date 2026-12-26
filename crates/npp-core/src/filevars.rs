//! File content flags: markers *inside* a document that change how it opens.
//!
//! Ported from Notepad3 (`src/uchardet/EncodingDetection.cpp`:
//! `FileVars_GetFromData`, `FileVars_ParseInt`, `FileVars_ParseStr`,
//! `_SetFileVars`, `_ParseVimModeline`; `src/Styles.cpp`: `Style_SniffShebang`;
//! `src/Notepad3.cpp`: `IsFileVarLogFile`), BSD 3-Clause License,
//! Copyright © Rizonesoft, Florian Balmer and contributors.
//! <https://github.com/rizonesoft/Notepad3>
//!
//! These markers travel with the file and apply on every load:
//!
//! * Emacs file variables — `/* -*- mode: python; tab-width: 4 -*- */` or a
//!   trailing `Local Variables:` block.
//! * Vim modelines — `# vim: set ft=python ts=4 et :` (also `vim:ts=2:sw=2`).
//! * Encoding tags — `# coding: utf-8`, `encoding:` or `charset:`.
//! * Shebang lines — `#!/usr/bin/env python3` selects the language.
//! * A `.LOG` first line marks a log book ([`is_log_file`]).

use crate::encoding::Encoding;
use crate::language::{Language, LanguageTable};

/// Default head/tail scan window in bytes (Notepad3's `FileVarScanBytes`).
pub const DEFAULT_SCAN_BYTES: usize = 512;

/// Resolved file variables. Every field is `None` unless the file set it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileVariables {
    /// `tab-width` / Vim `ts`, clamped to 1..=256.
    pub tab_width: Option<usize>,
    /// `c-basic-indent` / Vim `sw`, clamped to 0..=256.
    pub indent_width: Option<usize>,
    /// `indent-tabs-mode` / Vim `et` / `noet`: whether Tab inserts spaces.
    pub tabs_as_spaces: Option<bool>,
    /// `c-tab-always-indent`: whether Tab always indents.
    pub tab_indents: Option<bool>,
    /// `truncate-lines` / Vim `wrap` / `nowrap`: whether long lines wrap.
    pub word_wrap: Option<bool>,
    /// `fill-column` / Vim `tw`: long-line edge marker columns.
    pub long_line_columns: Option<Vec<usize>>,
    /// `mode` / Vim `ft`: the language hint (resolved by [`resolve_mode`]).
    pub mode: Option<String>,
    /// `coding` / `encoding` / `charset`: the encoding tag, resolved by
    /// [`encoding_from_tag`].
    pub encoding: Option<String>,
}

impl FileVariables {
    /// Whether no variable at all was found.
    pub fn is_empty(&self) -> bool {
        self.tab_width.is_none()
            && self.indent_width.is_none()
            && self.tabs_as_spaces.is_none()
            && self.tab_indents.is_none()
            && self.word_wrap.is_none()
            && self.long_line_columns.is_none()
            && self.mode.is_none()
            && self.encoding.is_none()
    }

    /// Merge `other` into `self` — `other`'s non-`None` fields take
    /// precedence.  Used so that tail (Vim modeline) values can override
    /// head (Emacs file variable) values.
    fn override_with(mut self, other: FileVariables) -> Self {
        if other.tab_width.is_some() {
            self.tab_width = other.tab_width;
        }
        if other.indent_width.is_some() {
            self.indent_width = other.indent_width;
        }
        if other.tabs_as_spaces.is_some() {
            self.tabs_as_spaces = other.tabs_as_spaces;
        }
        if other.tab_indents.is_some() {
            self.tab_indents = other.tab_indents;
        }
        if other.word_wrap.is_some() {
            self.word_wrap = other.word_wrap;
        }
        if other.long_line_columns.is_some() {
            self.long_line_columns = other.long_line_columns;
        }
        if other.mode.is_some() {
            self.mode = other.mode;
        }
        if other.encoding.is_some() {
            self.encoding = other.encoding;
        }
        self
    }
}

/// What to look for and how far into the file to look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseOptions {
    /// Head/tail scan window in bytes.
    pub scan_bytes: usize,
    /// Parse Emacs file variables and Vim modelines.
    pub file_variables: bool,
    /// Parse `coding:` / `encoding:` / `charset:` tags. Notepad3 defaults this
    /// *off* because an innocuous mention of `coding:` in a comment would
    /// otherwise be honored.
    pub encoding_tags: bool,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            scan_bytes: DEFAULT_SCAN_BYTES,
            file_variables: true,
            encoding_tags: false,
        }
    }
}

/// Parse file variables from raw file bytes with the default options.
pub fn parse(data: &[u8]) -> FileVariables {
    parse_with(data, &ParseOptions::default())
}

/// Parse file variables from raw file bytes.
///
/// The head window is scanned first; then the tail is scanned separately
/// and its values override any head values (matching Notepad3's behaviour
/// where a Vim modeline in the tail takes precedence over Emacs variables
/// in the head).
pub fn parse_with(data: &[u8], opts: &ParseOptions) -> FileVariables {
    let scan = opts.scan_bytes.max(1);
    let has_signature = has_bom(data);

    let fv = parse_chunk(window(data, 0, scan - 1), has_signature, opts);
    if data.len() > scan {
        let start = data.len() - (scan - 1);
        let tail = parse_chunk(window(data, start, scan - 1), has_signature, opts);
        // Override head with tail values (tail has Vim modeline, etc.).
        fv.override_with(tail)
    } else {
        fv
    }
}

/// The `[start, start + len)` slice, or all of `data` when shorter.
fn window(data: &[u8], start: usize, len: usize) -> &[u8] {
    let start = start.min(data.len());
    &data[start..(start + len).min(data.len())]
}

/// Whether `data` starts with a UTF-8, UTF-16LE or UTF-16BE BOM.
fn has_bom(data: &[u8]) -> bool {
    data.starts_with(&[0xEF, 0xBB, 0xBF])
        || data.starts_with(&[0xFE, 0xFF])
        || data.starts_with(&[0xFF, 0xFE])
}

/// Parse one scan window. NUL bytes are turned into blanks so that variables
/// behind a stray NUL are still found (Notepad3's `_CopyScanBuffer`).
fn parse_chunk(bytes: &[u8], has_signature: bool, opts: &ParseOptions) -> FileVariables {
    let mut fv = FileVariables::default();
    let text: String = String::from_utf8_lossy(bytes)
        .chars()
        .map(|c| if c == '\0' { ' ' } else { c })
        .collect();
    // Every marker needs a `:` or `=` separator.
    if !text.contains([':', '=']) {
        return fv;
    }

    if opts.file_variables && !parse_disables_file_variables(&text) {
        if let Some(i) = parse_int(&text, "tab-width") {
            fv.tab_width = Some(i.clamp(1, 256) as usize);
        }
        if let Some(i) = parse_int(&text, "c-basic-indent") {
            fv.indent_width = Some(i.clamp(0, 256) as usize);
        }
        if let Some(i) = parse_int(&text, "indent-tabs-mode") {
            fv.tabs_as_spaces = Some(i == 0);
        }
        if let Some(i) = parse_int(&text, "c-tab-always-indent") {
            fv.tab_indents = Some(i != 0);
        }
        if let Some(i) = parse_int(&text, "truncate-lines") {
            fv.word_wrap = Some(i == 0);
        }
        if let Some(cols) = parse_columns_value(&text) {
            let columns = parse_columns(&cols);
            if !columns.is_empty() {
                fv.long_line_columns = Some(columns);
            }
        }
        if let Some(mode) = parse_str(&text, "mode") {
            fv.mode = Some(mode);
        }
        parse_vim_modeline(&text, &mut fv);
    }

    if opts.encoding_tags && !has_signature {
        for name in ["coding", "encoding", "charset"] {
            if let Some(value) = parse_str(&text, name) {
                fv.encoding = Some(value);
                break;
            }
        }
    }

    fv
}

/// `enable-local-variables: 0` turns off the rest of the file variables.
fn parse_disables_file_variables(text: &str) -> bool {
    parse_int(text, "enable-local-variables") == Some(0)
}

/// Read a `fill-column` value, which unlike other string variables may hold
/// several column numbers separated by spaces and/or commas
/// (`fill-column: 80, 120`).
fn parse_columns_value(text: &str) -> Option<String> {
    let sep = find_separator(text, "fill-column")?;
    let bytes = text.as_bytes();
    let (start, _) = skip_separators(bytes, sep);
    let token = read_while(bytes, start, |c| {
        c.is_ascii_digit() || c == b' ' || c == b',' || c == b'\t'
    });
    let token = token.trim().to_string();
    if token.is_empty() { None } else { Some(token) }
}

/// Parse a `fill-column` / `textwidth` value into column numbers. Values are
/// separated by spaces and/or commas.
fn parse_columns(value: &str) -> Vec<usize> {
    value
        .split([' ', ',', '\t'])
        .filter_map(|s| s.trim().parse::<usize>().ok())
        .filter(|&n| n > 0)
        .collect()
}

/// Index of the separator (`:` or `=`) that follows `name`, matching
/// Notepad3's `FileVars_ParseInt`/`FileVars_ParseStr` name search: the name
/// must not be preceded by an alphanumeric, `-` or `_`.
fn find_separator(text: &str, name: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    let needle = name.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(rel) = lower[from..].find(&needle) {
        let idx = from + rel;
        let prev_ok = idx == 0 || {
            let c = bytes[idx - 1];
            !c.is_ascii_alphanumeric() && c != b'-' && c != b'_'
        };
        let after = idx + needle.len();
        if prev_ok {
            let mut j = after;
            while j < bytes.len() && bytes[j] == b' ' {
                j += 1;
            }
            if j < bytes.len() && (bytes[j] == b':' || bytes[j] == b'=') {
                return Some(j);
            }
        }
        from = after;
    }
    None
}

/// The separator and any surrounding quote/space/equals characters are skipped
/// before a value is read.
fn skip_separators(bytes: &[u8], mut i: usize) -> (usize, bool) {
    let mut quoted = false;
    while i < bytes.len() {
        match bytes[i] {
            b':' | b'=' | b'"' | b'\'' | b' ' | b'\t' => {
                if bytes[i] == b'"' || bytes[i] == b'\'' {
                    quoted = true;
                }
                i += 1;
            }
            _ => break,
        }
    }
    (i, quoted)
}

/// Read an integer file variable (`%i`: decimal, `0x` hex, leading-0 octal, or
/// a `t`/`n`/`f` truth word), like Notepad3's `FileVars_ParseInt`.
fn parse_int(text: &str, name: &str) -> Option<i64> {
    let sep = find_separator(text, name)?;
    let bytes = text.as_bytes();
    let (start, _) = skip_separators(bytes, sep);
    let token = read_while(bytes, start, |c| c.is_ascii_alphanumeric());
    if token.is_empty() {
        return None;
    }
    if let Some(v) = parse_c_int(&token) {
        return Some(v);
    }
    match token.as_bytes()[0] {
        b't' | b'T' => Some(1),
        b'n' | b'N' | b'f' | b'F' => Some(0),
        _ => None,
    }
}

/// Read a string file variable, like Notepad3's `FileVars_ParseStr`. A quoted
/// value may contain spaces.
fn parse_str(text: &str, name: &str) -> Option<String> {
    let sep = find_separator(text, name)?;
    let bytes = text.as_bytes();
    let (start, quoted) = skip_separators(bytes, sep);
    let token = read_while(bytes, start, |c| {
        c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'/' | b'_') || (quoted && c == b' ')
    });
    let token = token.trim().to_string();
    if token.is_empty() { None } else { Some(token) }
}

/// Collect ASCII bytes from `start` while `keep` holds, as a `String`.
fn read_while(bytes: &[u8], start: usize, keep: impl Fn(u8) -> bool) -> String {
    let mut out = Vec::new();
    let mut i = start;
    while i < bytes.len() && keep(bytes[i]) {
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parse a C `%i` integer: optional sign, `0x` hex, leading-0 octal, else
/// decimal.
fn parse_c_int(token: &str) -> Option<i64> {
    let (sign, rest) = match token.as_bytes().first() {
        Some(b'-') => (-1i64, &token[1..]),
        Some(b'+') => (1i64, &token[1..]),
        _ => (1i64, token),
    };
    if rest.is_empty() {
        return None;
    }
    let (radix, digits) =
        if let Some(hex) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
            (16, hex)
        } else if rest.len() > 1 && rest.starts_with('0') {
            (8, &rest[1..])
        } else {
            (10, rest)
        };
    i64::from_str_radix(digits, radix).ok().map(|v| sign * v)
}

/// Parse a Vim modeline (`vim:` / `vi:` / `ex:`) into `fv`, like Notepad3's
/// `_ParseVimModeline`. The marker must follow whitespace or start the buffer.
fn parse_vim_modeline(text: &str, fv: &mut FileVariables) {
    let lower = text.to_ascii_lowercase();
    let mut marker_end = None;
    for marker in ["vim:", "ex:", "vi:"] {
        let mut from = 0;
        while let Some(rel) = lower[from..].find(marker) {
            let idx = from + rel;
            let prev_ok = idx == 0 || matches!(lower.as_bytes()[idx - 1], b' ' | b'\t');
            if prev_ok {
                marker_end = Some(idx + marker.len());
                break;
            }
            from = idx + 1;
        }
        if marker_end.is_some() {
            break;
        }
    }
    let Some(start) = marker_end else {
        return;
    };
    let rest = &text[start..];
    let line = rest.lines().next().unwrap_or("");
    let line = line.trim_end_matches(['\r', '\n']);

    // `set ` / `se ` prefixes; the set form separates options by spaces.
    let (body, set_form) = if let Some(b) = strip_prefix_ci(line.trim_start(), "set ") {
        (b, true)
    } else if let Some(b) = strip_prefix_ci(line.trim_start(), "se ") {
        (b, true)
    } else {
        (line, false)
    };

    let mut p = body;
    loop {
        let trimmed = p.trim_start_matches([' ', '\t', ':']);
        if trimmed.is_empty() {
            break;
        }
        // Name runs until `=`, `:`, space or tab.
        let name_end = trimmed.find(['=', ':', ' ', '\t']).unwrap_or(trimmed.len());
        let name = trimmed[..name_end].to_ascii_lowercase();
        let after_name = &trimmed[name_end..];

        let mut value = String::new();
        let mut consumed = after_name;
        if let Some(after_eq) = after_name.strip_prefix('=') {
            let stop = if set_form {
                after_eq.find([' ', '\t', ':']).unwrap_or(after_eq.len())
            } else {
                after_eq.find(':').unwrap_or(after_eq.len())
            };
            value = after_eq[..stop].to_string();
            consumed = &after_eq[stop..];
        }

        apply_vim_option(fv, &name, &value);
        if consumed == p {
            break;
        }
        p = consumed;
    }
}

/// Case-insensitive `strip_prefix`.
fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    // Compare bytes rather than slicing `s`, which would panic when the prefix
    // length falls inside a multibyte character (e.g. `vim: 設定 ...`).
    let bytes = s.as_bytes();
    if bytes.len() >= prefix.len() && bytes[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

/// Apply one Vim option (`ts`, `sw`, `et`, `noet`, `wrap`, `nowrap`, `tw`,
/// `ft`) to `fv`.
fn apply_vim_option(fv: &mut FileVariables, name: &str, value: &str) {
    match name {
        "ts" | "tabstop" => {
            if let Ok(i) = value.parse::<i64>()
                && i > 0
            {
                fv.tab_width = Some(i.clamp(1, 256) as usize);
            }
        }
        "sw" | "shiftwidth" => {
            if let Ok(i) = value.parse::<i64>() {
                fv.indent_width = Some(i.clamp(0, 256) as usize);
            }
        }
        "et" | "expandtab" => fv.tabs_as_spaces = Some(true),
        "noet" | "noexpandtab" => fv.tabs_as_spaces = Some(false),
        "wrap" => fv.word_wrap = Some(true),
        "nowrap" => fv.word_wrap = Some(false),
        "tw" | "textwidth" => {
            if let Ok(i) = value.parse::<i64>()
                && i > 0
            {
                fv.long_line_columns = Some(vec![i as usize]);
            }
        }
        "ft" | "filetype" if !value.is_empty() && fv.mode.is_none() => {
            fv.mode = Some(value.to_string());
        }
        _ => {}
    }
}

/// Whether the file is a log book: the first four bytes are exactly `.LOG`
/// followed by a line break or end of file (Notepad3's `IsFileVarLogFile`).
pub fn is_log_file(data: &[u8]) -> bool {
    data.len() >= 4
        && &data[..4] == b".LOG"
        && (data.len() == 4 || matches!(data[4], b'\r' | b'\n'))
}

/// Pick the language from a shebang line (`#!/usr/bin/env python3`), like
/// Notepad3's `Style_SniffShebang`. Returns `None` when the first line is not
/// a shebang or the interpreter has no matching language.
pub fn shebang_language(text: &str) -> Option<Language> {
    let first = text.lines().next()?;
    let first = first.strip_prefix('\u{FEFF}').unwrap_or(first);
    let rest = first.strip_prefix("#!")?;

    let mut tokens = rest.trim_start_matches([' ', '\t']).split_whitespace();
    let mut token = tokens.next()?;
    // `env` (optionally with flags) defers to the next token.
    if basename(token).eq_ignore_ascii_case("env") {
        for t in tokens.by_ref() {
            if t.starts_with('-') {
                continue;
            }
            token = t;
            break;
        }
    }
    // Strip a trailing version suffix (`python3.11` → `python`).
    let name =
        basename(token).trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
    if name.is_empty() {
        return None;
    }

    let model = match name.to_ascii_lowercase().as_str() {
        "python" => "python",
        "perl" => "perl",
        "ruby" => "ruby",
        "php" => "php",
        "node" | "nodejs" | "deno" | "bun" => "javascript",
        "tclsh" | "wish" | "tcl" => "tcl",
        "sh" | "bash" | "zsh" | "ksh" | "dash" | "ash" | "fish" | "csh" | "tcsh" => "bash",
        "lua" | "luajit" => "lua",
        "awk" | "gawk" | "mawk" | "nawk" => "awk",
        "rscript" | "littler" => "r",
        "pwsh" | "powershell" => "powershell",
        "julia" => "julia",
        "dart" => "dart",
        "nim" | "nimrod" => "nim",
        _ => return None,
    };
    // Only return languages this build actually has.
    if LanguageTable::embedded().by_name(model).is_some() {
        Some(Language::from_name(model))
    } else {
        None
    }
}

/// The last path component of a shebang token.
fn basename(token: &str) -> &str {
    token.rsplit(['/', '\\']).next().unwrap_or(token)
}

/// Resolve an Emacs `mode:` / Vim `ft=` value to a language, like Notepad3:
/// strip a known suffix, then match a file extension, then a display-name
/// prefix (minimum length 2).
pub fn resolve_mode(mode: &str) -> Option<Language> {
    let value = mode.trim().to_ascii_lowercase();
    if value.is_empty() {
        return None;
    }
    let normalized = ["-major-mode", "-minor-mode", "-script", "-mode"]
        .iter()
        .find_map(|suffix| value.strip_suffix(suffix))
        .unwrap_or(&value);

    let table = LanguageTable::embedded();
    if let Some(def) = table.by_ext(normalized) {
        return Some(Language::from_name(&def.name));
    }
    if normalized.len() >= 2 {
        for def in table.all() {
            if def.short_name.to_ascii_lowercase().starts_with(normalized)
                || def.long_name.to_ascii_lowercase().starts_with(normalized)
            {
                return Some(Language::from_name(&def.name));
            }
        }
    }
    None
}

/// Resolve an encoding tag (`utf-8`, `Shift_JIS`, `windows-1252`, `cp932`, …)
/// to an encoding, like Notepad3's `Encoding_MatchA`.
pub fn encoding_from_tag(tag: &str) -> Option<Encoding> {
    let key: String = tag
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | ' '))
        .collect();
    if key.is_empty() {
        return None;
    }
    match key.as_str() {
        "utf8" => return Some(Encoding::Utf8),
        "utf8sig" | "utf8bom" => return Some(Encoding::Utf8Bom),
        "utf16" | "utf16le" | "utf16lebom" | "unicode" => return Some(Encoding::Utf16Le),
        "utf16be" | "utf16bebom" | "unicodebe" => return Some(Encoding::Utf16Be),
        "ansi" | "system" | "default" => return Some(Encoding::Ansi),
        _ => {}
    }
    if let Some(cp) = key.strip_prefix("cp").and_then(|d| d.parse::<u16>().ok()) {
        return code_page(cp);
    }
    if let Ok(cp) = key.parse::<u16>() {
        return code_page(cp);
    }
    let cp = match key.as_str() {
        "shiftjis" | "sjis" | "windows31j" | "mskanji" | "csshiftjis" | "xsjis" => 932,
        "gbk" | "gb2312" | "gb231280" | "euccn" | "cngb" | "chinese" => 936,
        "big5" | "cnbig5" | "csbig5" | "chinesebig5" => 950,
        "euckr" | "windows949" | "uhc" | "korean" | "ksx1001" | "ksc5601" => 949,
        "koi8r" => 20866,
        "koi8u" => 21866,
        "macintosh" | "macroman" | "maccyrillic" => 10007,
        "ibm866" | "oem866" => 866,
        "tis620" | "windows874" => 874,
        "iso88591" | "latin1" | "l1" => 28591,
        "iso88592" | "latin2" | "l2" => 28592,
        "iso88593" | "latin3" => 28593,
        "iso88594" | "latin4" => 28594,
        "iso88595" => 28595,
        "iso88596" => 28596,
        "iso88597" | "greek" => 28597,
        "iso88598" | "hebrew" => 28598,
        "iso88599" | "latin5" => 28599,
        "iso885913" => 28603,
        "iso885914" => 28604,
        "iso885915" | "latin9" => 28605,
        "windows1250" => 1250,
        "windows1251" => 1251,
        "windows1252" => 1252,
        "windows1253" => 1253,
        "windows1254" => 1254,
        "windows1255" => 1255,
        "windows1256" => 1256,
        "windows1257" => 1257,
        _ => return None,
    };
    code_page(cp)
}

/// The encoding for `cp`, if this build knows it (code page or OEM page).
fn code_page(cp: u16) -> Option<Encoding> {
    let encoding = Encoding::CodePage(cp);
    (encoding.rs_encoding().is_some() || encoding.oem_page().is_some()).then_some(encoding)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emacs_header_form() {
        let src = b"/* -*- mode: python; tab-width: 8; indent-tabs-mode: 0 -*- */\nprint(1)\n";
        let fv = parse(src);
        assert_eq!(fv.tab_width, Some(8));
        assert_eq!(fv.tabs_as_spaces, Some(true));
        assert_eq!(fv.mode.as_deref(), Some("python"));
        assert_eq!(resolve_mode("python").map(|l| l.name()), Some("python"));
    }

    #[test]
    fn emacs_local_variables_block_in_tail() {
        let mut src = vec![b'x'; 2000];
        src.extend_from_slice(b"\n# Local Variables:\n# mode: cpp\n# tab-width: 2\n# End:\n");
        let fv = parse(&src);
        assert_eq!(fv.tab_width, Some(2));
        assert_eq!(fv.mode.as_deref(), Some("cpp"));
    }

    #[test]
    fn emacs_truth_words_and_disable() {
        assert_eq!(parse(b"tab-width: yes").tab_width, None);
        assert_eq!(parse(b"truncate-lines: nil").word_wrap, Some(true));
        // enable-local-variables: 0 turns off everything else.
        let fv = parse(b"enable-local-variables: 0\ntab-width: 8\n");
        assert!(fv.is_empty());
    }

    #[test]
    fn fill_column_vector() {
        let fv = parse(b"fill-column: 80, 120\n");
        assert_eq!(fv.long_line_columns, Some(vec![80, 120]));
    }

    #[test]
    fn vim_modeline_set_form() {
        let fv = parse(b"# vim: set ft=python ts=4 sw=4 noet tw=100 :\n");
        assert_eq!(fv.mode.as_deref(), Some("python"));
        assert_eq!(fv.tab_width, Some(4));
        assert_eq!(fv.indent_width, Some(4));
        assert_eq!(fv.tabs_as_spaces, Some(false));
        assert_eq!(fv.long_line_columns, Some(vec![100]));
    }

    #[test]
    fn vim_modeline_colon_form() {
        let fv = parse(b"// vim:ft=c:ts=8:sw=8:et:\n");
        assert_eq!(fv.mode.as_deref(), Some("c"));
        assert_eq!(fv.tab_width, Some(8));
        assert_eq!(fv.tabs_as_spaces, Some(true));
    }

    #[test]
    fn vim_marker_needs_leading_space() {
        // `avim:` must not be treated as a modeline marker.
        let fv = parse(b"xavim: ts=4\n");
        assert!(fv.is_empty());
    }

    #[test]
    fn vim_modeline_with_multibyte_body_does_not_panic() {
        // The `set ` prefix check must not slice inside a multibyte character.
        let fv = parse("vim: abc設定 ts=4\n".as_bytes());
        assert_eq!(fv.tab_width, Some(4));
    }

    #[test]
    fn encoding_tag_is_off_by_default() {
        let src = b"# coding: utf-8\n";
        assert_eq!(parse(src).encoding, None);
        let opts = ParseOptions {
            encoding_tags: true,
            ..ParseOptions::default()
        };
        assert_eq!(parse_with(src, &opts).encoding.as_deref(), Some("utf-8"));
    }

    #[test]
    fn encoding_tag_is_ignored_after_a_bom() {
        let mut src = vec![0xEF, 0xBB, 0xBF];
        src.extend_from_slice(b"# coding: shift_jis\n");
        let opts = ParseOptions {
            encoding_tags: true,
            ..ParseOptions::default()
        };
        assert_eq!(parse_with(&src, &opts).encoding, None);
    }

    #[test]
    fn encoding_tag_resolves() {
        assert_eq!(encoding_from_tag("utf-8"), Some(Encoding::Utf8));
        assert_eq!(encoding_from_tag("UTF-8-SIG"), Some(Encoding::Utf8Bom));
        assert_eq!(
            encoding_from_tag("Shift_JIS"),
            Some(Encoding::CodePage(932))
        );
        assert_eq!(
            encoding_from_tag("windows-1252"),
            Some(Encoding::CodePage(1252))
        );
        assert_eq!(encoding_from_tag("cp949"), Some(Encoding::CodePage(949)));
        assert_eq!(
            encoding_from_tag("ISO-8859-15"),
            Some(Encoding::CodePage(28605))
        );
        assert_eq!(encoding_from_tag("nonsense-9"), None);
    }

    #[test]
    fn log_file_detection() {
        assert!(is_log_file(b".LOG\n2026-01-01 entry"));
        assert!(is_log_file(b".LOG\r\n"));
        assert!(is_log_file(b".LOG"));
        assert!(!is_log_file(b".LOGX"));
        assert!(!is_log_file(b".LOGX\n"));
        assert!(!is_log_file(b"xLOG\n"));
        assert!(!is_log_file(b".LO"));
    }

    #[test]
    fn shebang_selects_language() {
        assert_eq!(
            shebang_language("#!/usr/bin/env python3\nprint(1)").map(|l| l.name()),
            Some("python")
        );
        assert_eq!(
            shebang_language("#!/bin/bash\necho hi").map(|l| l.name()),
            Some("bash")
        );
        assert_eq!(
            shebang_language("#!/usr/bin/env -S node --experimental").map(|l| l.name()),
            Some("javascript")
        );
        assert_eq!(
            shebang_language("#!/usr/local/bin/Rscript-4.3").map(|l| l.name()),
            Some("r")
        );
        // BOM in front of the shebang.
        assert_eq!(
            shebang_language("\u{FEFF}#!/usr/bin/perl").map(|l| l.name()),
            Some("perl")
        );
        assert_eq!(shebang_language("print('hi')"), None);
        assert_eq!(shebang_language("#!/usr/bin/env"), None);
    }

    #[test]
    fn mode_resolution_order() {
        assert_eq!(
            resolve_mode("python-mode").map(|l| l.name()),
            Some("python")
        );
        assert_eq!(resolve_mode("cpp").map(|l| l.name()), Some("cpp"));
        assert_eq!(
            resolve_mode("javascript").map(|l| l.lexer()),
            Some("javascript")
        );
        // Prefix match against the display name (>= 2 chars).
        assert_eq!(resolve_mode("py").map(|l| l.name()), Some("python"));
        assert_eq!(resolve_mode("zzz"), None);
    }

    #[test]
    fn nul_bytes_do_not_hide_variables() {
        let src = b"tab-width: 3\0trailing";
        assert_eq!(parse(src).tab_width, Some(3));
    }

    #[test]
    fn c_int_forms() {
        assert_eq!(parse_c_int("42"), Some(42));
        assert_eq!(parse_c_int("-7"), Some(-7));
        assert_eq!(parse_c_int("0x1F"), Some(31));
        assert_eq!(parse_c_int("010"), Some(8));
        assert_eq!(parse_c_int("x"), None);
    }

    #[test]
    fn utf8_multibyte_header_does_not_break_variables() {
        let src = "// café\n// vim: set ts=2 :\n".as_bytes();
        assert_eq!(parse(src).tab_width, Some(2));
    }

    #[test]
    fn parse_chunk_does_not_mangle_utf8() {
        let src = "// 日本語 comment\n// -*- tab-width: 3 -*-\n".as_bytes();
        let fv = parse(src);
        assert_eq!(fv.tab_width, Some(3));
    }

    #[test]
    fn tail_overrides_head() {
        // Create a file with an Emacs `tab-width` in the header and a Vim
        // modeline with a different `ts` in the tail.  The tail must win.
        let head = b"/* -*- tab-width: 8 -*- */\n";
        let modeline = b"\n// vim: set ts=4 :";
        let filler_len = 600usize.saturating_sub(head.len() + modeline.len());
        let mut data = Vec::with_capacity(600);
        data.extend_from_slice(head);
        data.resize(data.len() + filler_len, b'\n');
        data.extend_from_slice(modeline);
        assert_eq!(data.len(), 600);
        let fv = parse(&data);
        assert_eq!(
            fv.tab_width,
            Some(4),
            "Vim modeline in tail should override Emacs in head"
        );
    }
}
