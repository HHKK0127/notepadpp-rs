//! Rust language tokenizer.
//!
//! Ports Lexilla `LexRust` (`LexRust.cxx`). The lexer is line-based: the
//! multi-line constructs upstream carries through Scintilla's line state and
//! `initStyle` (nested block comments and every string family) are carried in
//! [`LexState`] fields instead.
//!
//! Upstream quirks reproduced on purpose:
//!
//! * An identifier immediately followed by `!` is a macro, even when the next
//!   character is `=` (`a!=b` yields the macro `a!`), matching
//!   `ScanIdentifier`.
//! * A C string left open at the end of a line resumes through
//!   `ResumeRawString` with a hash count of 0, because `LexerRust::Lex`
//!   dispatches `SCE_RUST_CSTRING` to `ResumeRawString`.
//! * The `#!` shebang line comment is recognised at the start of any line here
//!   rather than only at document position 0, because the line tokenizer has no
//!   document offset.

use crate::lexer::*;

/// Upstream `MAX_RUST_IDENT_CHARS`: identifier/keyword lookup truncates at this
/// many characters.
const MAX_RUST_IDENT_CHARS: usize = 1023;

/// Character at `index`, or `'\0'` past the end (Lexilla `SafeGetCharAt`).
fn ch_at(chars: &[char], index: usize) -> char {
    chars.get(index).copied().unwrap_or('\0')
}

/// Lexilla `IsWhitespace`.
fn is_rust_whitespace(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\r' | '\n')
}

/// Lexilla `IsIdentifierStart` for Rust (`IsUpperOrLowerCase` / `_` or
/// non-ASCII).
fn is_rust_ident_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_' || !ch.is_ascii()
}

/// Lexilla `IsIdentifierContinue` for Rust (`IsAlphaNumeric` / `_` or
/// non-ASCII).
fn is_rust_ident_continue(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || !ch.is_ascii()
}

/// Lexilla `IsADigit(ch, base)`.
fn is_rust_digit(ch: char, base: u32) -> bool {
    if base <= 10 {
        ch >= '0' && (ch as u32) < '0' as u32 + base
    } else {
        ch.is_ascii_hexdigit()
    }
}

/// Lexilla `IsValidCharacterEscape`.
fn is_valid_character_escape(ch: char) -> bool {
    matches!(ch, 'n' | 'r' | 't' | '\\' | '\'' | '"' | '0')
}

/// Lexilla `IsValidStringEscape`.
fn is_valid_string_escape(ch: char) -> bool {
    is_valid_character_escape(ch) || ch == '\n' || ch == '\r'
}

/// Whether `chars[pos..]` starts with `text` (Lexilla `styler.Match`).
fn matches_at(chars: &[char], pos: usize, text: &str) -> bool {
    for (i, want) in (pos..).zip(text.chars()) {
        if ch_at(chars, i) != want {
            return false;
        }
    }
    true
}

/// Scan digits in `base`, allowing `_` separators. Returns whether any digit
/// was consumed (Lexilla `ScanDigits`).
fn scan_rust_digits(chars: &[char], pos: &mut usize, base: u32) -> bool {
    let old = *pos;
    loop {
        let ch = ch_at(chars, *pos);
        if is_rust_digit(ch, base) || ch == '_' {
            *pos += 1;
        } else {
            break;
        }
    }
    old != *pos
}

/// Lexilla `ScanNumericEscape`: consume up to `num_digits` hex digits and
/// report whether exactly `num_digits` were found. With `stop_asap` the scan
/// returns as soon as the count is reached.
fn scan_numeric_escape(
    chars: &[char],
    pos: &mut usize,
    mut num_digits: i32,
    stop_asap: bool,
) -> bool {
    loop {
        let ch = ch_at(chars, *pos);
        if !is_rust_digit(ch, 16) {
            break;
        }
        num_digits -= 1;
        *pos += 1;
        if num_digits == 0 && stop_asap {
            return true;
        }
    }
    num_digits == 0
}

/// Consume a `\u{...}` escape body, returning whether it was well formed
/// (Lexilla's inline `n_digits` loop).
fn scan_unicode_braced_escape(chars: &[char], pos: &mut usize) -> bool {
    let mut n_digits = 0i32;
    loop {
        *pos += 1;
        if !is_rust_digit(ch_at(chars, *pos), 16) {
            break;
        }
        let was = n_digits;
        n_digits += 1;
        if !(was < 6) {
            break;
        }
    }
    if n_digits > 0 && ch_at(chars, *pos) == '}' {
        *pos += 1;
        true
    } else {
        false
    }
}

/// Map a [`RustStringType`] to its token kind.
fn rust_string_kind(kind: RustStringType) -> TokenKind {
    match kind {
        RustStringType::String => TokenKind::RustString,
        RustStringType::ByteString => TokenKind::RustByteString,
        RustStringType::CString => TokenKind::RustCString,
        RustStringType::RawString => TokenKind::RustRawString,
        RustStringType::RawByteString => TokenKind::RustRawByteString,
        RustStringType::RawCString => TokenKind::RustRawCString,
    }
}

/// Lexilla `IsOneCharOperator`.
fn is_rust_one_char_operator(ch: char) -> bool {
    matches!(
        ch,
        ';' | ','
            | '('
            | ')'
            | '{'
            | '}'
            | '['
            | ']'
            | '@'
            | '#'
            | '~'
            | '+'
            | '*'
            | '/'
            | '^'
            | '%'
            | '.'
            | ':'
            | '!'
            | '<'
            | '>'
            | '='
            | '-'
            | '&'
            | '|'
            | '$'
            | '?'
    )
}

/// Lexilla `IsTwoCharOperator`.
fn is_rust_two_char_operator(c: char, n: char) -> bool {
    matches!(
        (c, n),
        ('.', '.')
            | (':', ':')
            | ('!', '=')
            | ('<', '<')
            | ('<', '=')
            | ('>', '>')
            | ('>', '=')
            | ('=', '=')
            | ('=', '>')
            | ('-', '>')
            | ('&', '&')
            | ('|', '|')
            | ('-', '=')
            | ('&', '=')
            | ('|', '=')
            | ('+', '=')
            | ('*', '=')
            | ('/', '=')
            | ('^', '=')
            | ('%', '=')
    )
}

/// Lexilla `IsThreeCharOperator`.
fn is_rust_three_char_operator(c: char, n: char, n2: char) -> bool {
    matches!((c, n, n2), ('<', '<', '=') | ('>', '>', '='))
}

/// Scan an integer or floating-point literal (Lexilla `ScanNumber`). Returns
/// the end index and whether the literal is malformed.
fn scan_rust_number(chars: &[char], start: usize) -> (usize, bool) {
    let mut pos = start;
    let mut base = 10u32;
    let mut c = ch_at(chars, pos);
    let mut n = ch_at(chars, pos + 1);
    let mut error = false;
    if c == '0' && n == 'x' {
        pos += 2;
        base = 16;
    } else if c == '0' && n == 'b' {
        pos += 2;
        base = 2;
    } else if c == '0' && n == 'o' {
        pos += 2;
        base = 8;
    }

    error |= !scan_rust_digits(chars, &mut pos, base);
    c = ch_at(chars, pos);
    if c == 'u' || c == 'i' {
        pos += 1;
        if ch_at(chars, pos) == '8' {
            pos += 1;
        } else if matches_at(chars, pos, "16")
            || matches_at(chars, pos, "32")
            || matches_at(chars, pos, "64")
        {
            pos += 2;
        } else if matches_at(chars, pos, "128") {
            pos += 3;
        } else if matches_at(chars, pos, "size") {
            pos += 4;
        } else {
            error = true;
        }
    } else if !error {
        n = ch_at(chars, pos + 1);
        if c == '.' && !(is_rust_ident_start(n) || n == '.') {
            error |= base != 10;
            pos += 1;
            scan_rust_digits(chars, &mut pos, 10);
        }

        c = ch_at(chars, pos);
        if c == 'e' || c == 'E' {
            error |= base != 10;
            pos += 1;
            c = ch_at(chars, pos);
            if c == '-' || c == '+' {
                pos += 1;
            }
            error |= !scan_rust_digits(chars, &mut pos, 10);
        }

        c = ch_at(chars, pos);
        if c == 'f' {
            error |= base != 10;
            pos += 1;
            if matches_at(chars, pos, "32") || matches_at(chars, pos, "64") {
                pos += 2;
            } else {
                error = true;
            }
        }
    }

    (pos, error)
}

/// Resume or open a `/* ... */` block comment (Lexilla `ResumeBlockComment`).
///
/// `seg_start` is where the comment token begins (the `/*` when newly opened,
/// or 0 when resumed). `pos` points just past `/*` (or at the resume point).
/// `level` is the number of open `/*` levels. Returns the end index and the
/// remaining open level (0 when the comment closed).
fn resume_rust_block_comment(
    chars: &[char],
    seg_start: usize,
    mut pos: usize,
    mut level: u32,
    doc: bool,
    tokens: &mut Vec<Token>,
) -> (usize, u32) {
    let n = chars.len();
    let mut c = ch_at(chars, pos);
    loop {
        let nn = ch_at(chars, pos + 1);
        if c == '*' {
            pos += 1;
            if nn == '/' {
                pos += 1;
                level -= 1;
                if level == 0 {
                    let kind = if doc {
                        TokenKind::CommentDoc
                    } else {
                        TokenKind::Comment
                    };
                    tokens.push(Token::new(seg_start, pos, kind));
                    return (pos, 0);
                }
            }
        } else if c == '/' {
            pos += 1;
            if nn == '*' {
                pos += 1;
                level += 1;
            }
        } else if pos < n {
            pos += 1;
        }
        if pos >= n {
            let kind = if doc {
                TokenKind::CommentDoc
            } else {
                TokenKind::Comment
            };
            if n > seg_start {
                tokens.push(Token::new(seg_start, n, kind));
            }
            return (n, level);
        }
        c = ch_at(chars, pos);
    }
}

/// Open a `/* ... */` comment at `start` (the `/`). Returns the end index, the
/// remaining open level and whether it is a doc comment.
fn open_rust_block_comment(
    chars: &[char],
    start: usize,
    tokens: &mut Vec<Token>,
) -> (usize, u32, bool) {
    let after = start + 2;
    let c = ch_at(chars, after);
    let maybe_doc = if c == '*' {
        let nn = ch_at(chars, after + 1);
        nn != '*' && nn != '/'
    } else {
        c == '!'
    };
    let (end, level) = resume_rust_block_comment(chars, start, after, 1, maybe_doc, tokens);
    (end, level, maybe_doc)
}

/// Emit a line comment spanning `[seg_start, line end)`.
fn push_rust_line_comment(
    chars: &[char],
    seg_start: usize,
    doc: bool,
    tokens: &mut Vec<Token>,
) -> usize {
    let n = chars.len();
    let kind = if doc {
        TokenKind::CommentLineDoc
    } else {
        TokenKind::CommentLine
    };
    if n > seg_start {
        tokens.push(Token::new(seg_start, n, kind));
    }
    n
}

/// Whether a `//` line comment starting just after the slashes (`pos` points at
/// the character after `//`) is a doc comment (Lexilla `ResumeLineComment`).
fn rust_line_comment_is_doc(chars: &[char], pos: usize) -> bool {
    let c = ch_at(chars, pos);
    if c == '/' {
        ch_at(chars, pos + 1) != '/'
    } else {
        c == '!'
    }
}

/// Scan or resume a regular/byte/C string (Lexilla `ResumeString`).
///
/// `token_start` is where the token begins (the opening quote, or the prefix
/// for byte/C strings, or 0 when resumed). `pos` is the first content
/// character. Returns the end index and whether the string closed.
fn scan_rust_string(
    chars: &[char],
    token_start: usize,
    mut pos: usize,
    kind: RustStringType,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let n = chars.len();
    let mut error = false;
    let mut c = ch_at(chars, pos);
    while c != '"' && !error {
        if pos >= n {
            error = true;
            break;
        }
        if c == '\\' {
            let nn = ch_at(chars, pos + 1);
            if is_valid_string_escape(nn) {
                pos += 2;
            } else if nn == 'x' {
                pos += 2;
                error = !scan_numeric_escape(chars, &mut pos, 2, true);
            } else if nn == 'u' && kind != RustStringType::ByteString {
                pos += 2;
                if ch_at(chars, pos) != '{' {
                    error = !scan_numeric_escape(chars, &mut pos, 4, true);
                } else {
                    error = !scan_unicode_braced_escape(chars, &mut pos);
                }
            } else if nn == 'U' && kind != RustStringType::ByteString {
                pos += 2;
                error = !scan_numeric_escape(chars, &mut pos, 8, true);
            } else {
                pos += 1;
                error = true;
            }
        } else if kind == RustStringType::ByteString && !c.is_ascii() {
            error = true;
        } else {
            pos += 1;
        }
        c = ch_at(chars, pos);
    }
    if !error {
        pos += 1;
    }
    pos = pos.min(n);
    tokens.push(Token::new(token_start, pos, rust_string_kind(kind)));
    (pos, !error)
}

/// Scan or resume a raw string (Lexilla `ResumeRawString`).
///
/// `token_start` is where the token begins (the `r`/`br`/`cr` prefix, or 0 when
/// resumed). `pos` is the first content character. Returns the end index and
/// whether the string closed.
fn scan_rust_raw_string(
    chars: &[char],
    token_start: usize,
    mut pos: usize,
    num_hashes: u8,
    kind: RustStringType,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let n = chars.len();
    let mut closed = false;
    loop {
        let c = ch_at(chars, pos);
        if c == '"' {
            pos += 1;
            let mut trailing = 0u8;
            while ch_at(chars, pos) == '#' && trailing < num_hashes {
                trailing += 1;
                pos += 1;
            }
            if trailing == num_hashes {
                closed = true;
                break;
            }
        } else if pos >= n || (kind == RustStringType::RawByteString && !c.is_ascii()) {
            break;
        } else {
            pos += 1;
        }
    }
    pos = pos.min(n);
    tokens.push(Token::new(token_start, pos, rust_string_kind(kind)));
    (pos, closed)
}

/// Open a raw string at `r_pos` (the `r`), with the token starting at
/// `token_start` (the `b`/`c` prefix for byte/C raw strings). Returns the end
/// index and the open hash count when the string did not close.
fn open_rust_raw_string(
    chars: &[char],
    token_start: usize,
    r_pos: usize,
    kind: RustStringType,
    tokens: &mut Vec<Token>,
) -> (usize, Option<u8>) {
    let mut pos = r_pos + 1;
    let mut num_hashes = 0u8;
    while ch_at(chars, pos) == '#' {
        num_hashes = num_hashes.saturating_add(1);
        pos += 1;
    }
    if ch_at(chars, pos) != '"' {
        tokens.push(Token::new(token_start, pos, TokenKind::RustLexError));
        return (pos, None);
    }
    pos += 1;
    let (end, closed) = scan_rust_raw_string(chars, token_start, pos, num_hashes, kind, tokens);
    if closed || end < chars.len() {
        // Closed on this line, or `ResumeRawString` broke early on a non-ASCII
        // byte in a raw byte string without carrying a line state; either way
        // the rest of the line is tokenized normally.
        (end, None)
    } else {
        (end, Some(num_hashes))
    }
}

/// Scan a character literal or lifetime (Lexilla
/// `ScanCharacterLiteralOrLifetime`). `seg_start` is where the styled segment
/// begins (the `b` for a byte character, otherwise the quote) and `quote` is
/// the `'` index.
fn scan_rust_char_or_lifetime(
    chars: &[char],
    seg_start: usize,
    quote: usize,
    ascii_only: bool,
    tokens: &mut Vec<Token>,
) -> usize {
    let mut pos = quote + 1;
    let mut c = ch_at(chars, pos);
    let mut n = ch_at(chars, pos + 1);
    let mut done = false;
    let mut valid_lifetime = !ascii_only && is_rust_ident_start(c);
    let mut valid_char = true;
    let mut first = true;
    while !done {
        match c {
            '\\' => {
                done = true;
                if is_valid_character_escape(n) {
                    pos += 2;
                } else if n == 'x' {
                    pos += 2;
                    valid_char = scan_numeric_escape(chars, &mut pos, 2, false);
                } else if n == 'u' && !ascii_only {
                    pos += 2;
                    if ch_at(chars, pos) != '{' {
                        valid_char = scan_numeric_escape(chars, &mut pos, 4, false);
                    } else {
                        valid_char = scan_unicode_braced_escape(chars, &mut pos);
                    }
                } else if n == 'U' && !ascii_only {
                    pos += 2;
                    valid_char = scan_numeric_escape(chars, &mut pos, 8, false);
                } else {
                    valid_char = false;
                }
            }
            '\'' => {
                valid_char = !first;
                done = true;
            }
            '\t' | '\n' | '\r' | '\0' => {
                valid_char = false;
                done = true;
            }
            _ => {
                if ascii_only && !c.is_ascii() {
                    done = true;
                    valid_char = false;
                } else if !is_rust_ident_continue(c) && !first {
                    done = true;
                } else {
                    pos += 1;
                }
            }
        }
        c = ch_at(chars, pos);
        n = ch_at(chars, pos + 1);
        first = false;
    }
    if ch_at(chars, pos) == '\'' {
        valid_lifetime = false;
    } else {
        valid_char = false;
    }
    if valid_lifetime {
        tokens.push(Token::new(seg_start, pos, TokenKind::Lifetime));
        pos
    } else if valid_char {
        pos += 1;
        let kind = if ascii_only {
            TokenKind::RustByteCharacter
        } else {
            TokenKind::Char
        };
        tokens.push(Token::new(seg_start, pos, kind));
        pos
    } else {
        tokens.push(Token::new(seg_start, pos, TokenKind::RustLexError));
        pos
    }
}

/// Scan a raw identifier starting just after `r#` (Lexilla
/// `ScanRawIdentifier`). The emitted token includes the `r#` prefix.
fn scan_rust_raw_identifier(chars: &[char], after: usize, tokens: &mut Vec<Token>) -> usize {
    let n = chars.len();
    let mut pos = after;
    while pos < n && is_rust_ident_continue(chars[pos]) {
        pos += 1;
    }
    let len = (pos - after).min(MAX_RUST_IDENT_CHARS);
    let word: String = chars[after..after + len].iter().collect();
    let kind = if matches!(word.as_str(), "crate" | "self" | "super" | "Self") {
        TokenKind::RustLexError
    } else {
        TokenKind::Identifier
    };
    tokens.push(Token::new(after - 2, pos, kind));
    pos
}

impl Lexer {
    /// Tokenize one line of Rust following Lexilla `LexRust`.
    ///
    /// Nested block comments, regular/byte/C strings and raw strings carry
    /// across lines through [`LexState::rust_block_comment_depth`],
    /// [`LexState::rust_block_comment_doc`] and [`LexState::rust_string`].
    pub(in crate::lexer) fn tokenize_rust(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        while chars.last().is_some_and(|ch| matches!(*ch, '\r' | '\n')) {
            chars.pop();
        }
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0usize;

        // Resume an open block comment or string from the previous line
        // (upstream `initStyle` / line state).
        if state.rust_block_comment_depth > 0 {
            let doc = state.rust_block_comment_doc;
            let depth = state.rust_block_comment_depth;
            let (end, level) = resume_rust_block_comment(&chars, 0, 0, depth, doc, &mut tokens);
            if level > 0 {
                state.rust_block_comment_depth = level;
                state.rust_block_comment_doc = doc;
                state.rust_string = None;
                return (tokens, state);
            }
            state.rust_block_comment_depth = 0;
            state.rust_block_comment_doc = false;
            i = end;
        } else if let Some(open) = state.rust_string {
            state.rust_string = None;
            match open {
                RustStringState::Raw { hashes, kind } => {
                    let (end, closed) =
                        scan_rust_raw_string(&chars, 0, 0, hashes, kind, &mut tokens);
                    if !closed && end >= n {
                        state.rust_string = Some(open);
                        return (tokens, state);
                    }
                    i = end;
                }
                // Upstream dispatches `SCE_RUST_CSTRING` to `ResumeRawString`
                // with the previous line state (always 0).
                RustStringState::Quoted(RustStringType::CString) => {
                    let (end, closed) =
                        scan_rust_raw_string(&chars, 0, 0, 0, RustStringType::CString, &mut tokens);
                    if !closed && end >= n {
                        state.rust_string = Some(RustStringState::Raw {
                            hashes: 0,
                            kind: RustStringType::CString,
                        });
                        return (tokens, state);
                    }
                    i = end;
                }
                RustStringState::Quoted(kind) => {
                    let (end, closed) = scan_rust_string(&chars, 0, 0, kind, &mut tokens);
                    if !closed && end >= n {
                        state.rust_string = Some(RustStringState::Quoted(kind));
                        return (tokens, state);
                    }
                    i = end;
                }
            }
        }

        while i < n {
            let c = ch_at(&chars, i);
            let nn = ch_at(&chars, i + 1);
            let n2 = ch_at(&chars, i + 2);

            if i == 0 && c == '#' && nn == '!' && n2 != '[' {
                i = push_rust_line_comment(&chars, i, false, &mut tokens);
            } else if is_rust_whitespace(c) {
                i += 1;
            } else if c == '/' && (nn == '/' || nn == '*') {
                if nn == '/' {
                    let doc = rust_line_comment_is_doc(&chars, i + 2);
                    i = push_rust_line_comment(&chars, i, doc, &mut tokens);
                } else {
                    let (end, level, doc) = open_rust_block_comment(&chars, i, &mut tokens);
                    if level > 0 {
                        state.rust_block_comment_depth = level;
                        state.rust_block_comment_doc = doc;
                        state.rust_string = None;
                        return (tokens, state);
                    }
                    i = end;
                }
            } else if c == 'r' && nn == '#' && is_rust_ident_start(n2) {
                i = scan_rust_raw_identifier(&chars, i + 2, &mut tokens);
            } else if c == 'r' && (nn == '#' || nn == '"') {
                let (end, open) =
                    open_rust_raw_string(&chars, i, i, RustStringType::RawString, &mut tokens);
                if let Some(hashes) = open {
                    state.rust_string = Some(RustStringState::Raw {
                        hashes,
                        kind: RustStringType::RawString,
                    });
                    return (tokens, state);
                }
                i = end;
            } else if c == 'b' && nn == 'r' && (n2 == '#' || n2 == '"') {
                let (end, open) = open_rust_raw_string(
                    &chars,
                    i,
                    i + 1,
                    RustStringType::RawByteString,
                    &mut tokens,
                );
                if let Some(hashes) = open {
                    state.rust_string = Some(RustStringState::Raw {
                        hashes,
                        kind: RustStringType::RawByteString,
                    });
                    return (tokens, state);
                }
                i = end;
            } else if c == 'b' && nn == '"' {
                let (end, closed) =
                    scan_rust_string(&chars, i, i + 2, RustStringType::ByteString, &mut tokens);
                if !closed && end >= n {
                    state.rust_string = Some(RustStringState::Quoted(RustStringType::ByteString));
                    return (tokens, state);
                }
                i = end;
            } else if c == 'c' && nn == 'r' && (n2 == '#' || n2 == '"') {
                let (end, open) =
                    open_rust_raw_string(&chars, i, i + 1, RustStringType::RawCString, &mut tokens);
                if let Some(hashes) = open {
                    state.rust_string = Some(RustStringState::Raw {
                        hashes,
                        kind: RustStringType::RawCString,
                    });
                    return (tokens, state);
                }
                i = end;
            } else if c == 'c' && nn == '"' {
                let (end, closed) =
                    scan_rust_string(&chars, i, i + 2, RustStringType::CString, &mut tokens);
                if !closed && end >= n {
                    state.rust_string = Some(RustStringState::Quoted(RustStringType::CString));
                    return (tokens, state);
                }
                i = end;
            } else if c == 'b' && nn == '\'' {
                i = scan_rust_char_or_lifetime(&chars, i, i + 1, true, &mut tokens);
            } else if is_rust_ident_start(c) {
                i = self.scan_rust_identifier(&chars, i, &mut tokens);
            } else if is_rust_digit(c, 10) {
                let (end, error) = scan_rust_number(&chars, i);
                tokens.push(Token::new(
                    i,
                    end,
                    if error {
                        TokenKind::RustLexError
                    } else {
                        TokenKind::Number
                    },
                ));
                i = end;
            } else if is_rust_three_char_operator(c, nn, n2) {
                tokens.push(Token::new(i, i + 3, TokenKind::Operator));
                i += 3;
            } else if is_rust_two_char_operator(c, nn) {
                tokens.push(Token::new(i, i + 2, TokenKind::Operator));
                i += 2;
            } else if is_rust_one_char_operator(c) {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
            } else if c == '\'' {
                i = scan_rust_char_or_lifetime(&chars, i, i, false, &mut tokens);
            } else if c == '"' {
                let (end, closed) =
                    scan_rust_string(&chars, i, i + 1, RustStringType::String, &mut tokens);
                if !closed && end >= n {
                    state.rust_string = Some(RustStringState::Quoted(RustStringType::String));
                    return (tokens, state);
                }
                i = end;
            } else {
                tokens.push(Token::new(i, i + 1, TokenKind::RustLexError));
                i += 1;
            }
        }

        state.rust_block_comment_depth = 0;
        state.rust_block_comment_doc = false;
        state.rust_string = None;
        (tokens, state)
    }

    /// Scan an identifier or macro name (Lexilla `ScanIdentifier`). An
    /// identifier followed immediately by `!` is a macro.
    fn scan_rust_identifier(&self, chars: &[char], start: usize, tokens: &mut Vec<Token>) -> usize {
        let n = chars.len();
        let mut pos = start;
        while pos < n && is_rust_ident_continue(chars[pos]) {
            pos += 1;
        }
        if ch_at(chars, pos) == '!' {
            pos += 1;
            tokens.push(Token::new(start, pos, TokenKind::Macro));
            return pos;
        }
        let len = (pos - start).min(MAX_RUST_IDENT_CHARS);
        let word: String = chars[start..start + len].iter().collect();
        let kind = self.classify_rust_identifier(&word);
        tokens.push(Token::new(start, pos, kind));
        pos
    }

    /// Classify a Rust identifier using the upstream word-list order
    /// (`instre1`, `instre2`, `type1`..`type5`). Matching is case-sensitive.
    fn classify_rust_identifier(&self, word: &str) -> TokenKind {
        if self.keywords.contains(word) {
            TokenKind::Keyword
        } else if self.keywords2.contains(word) {
            TokenKind::Keyword2
        } else if self.types.contains(word) {
            TokenKind::Type
        } else if self.types2.contains(word) {
            TokenKind::Type2
        } else if self.types3.contains(word) {
            TokenKind::Type3
        } else if self.types4.contains(word) {
            TokenKind::Type4
        } else if self.types5.contains(word) {
            TokenKind::Type5
        } else {
            TokenKind::Identifier
        }
    }
}
