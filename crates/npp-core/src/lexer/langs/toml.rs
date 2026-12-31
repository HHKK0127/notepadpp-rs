//! toml language tokenizer.

use crate::lexer::*;

pub(in crate::lexer) fn is_toml_ident_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

pub(in crate::lexer) fn is_toml_unquoted_key_char(ch: char) -> bool {
    is_toml_ident_char(ch) || ch == '-'
}

pub(in crate::lexer) fn is_toml_operator(ch: char) -> bool {
    matches!(ch, '[' | ']' | '{' | '}' | ',' | '=' | '.' | '+' | '-')
}

pub(in crate::lexer) fn is_toml_number_continue(
    prev: Option<char>,
    ch: char,
    next: Option<char>,
) -> bool {
    ((ch == '+' || ch == '-') && matches!(prev, Some('e' | 'E')))
        || (ch == '.' && next != Some('.'))
}

pub(in crate::lexer) fn is_toml_datetime_continue(ch: char, next: Option<char>) -> bool {
    ((matches!(ch, '+' | '-' | ':' | '.')) && next.is_some_and(|n| n.is_ascii_digit()))
        || (ch == ' ' && next.is_some_and(|n| matches!(n, '+' | '-') || n.is_ascii_digit()))
}

/// Whether the next non-whitespace character after `after` makes the
/// preceding token a key inside an array or inline table.
pub(in crate::lexer) fn toml_key_follows(chars: &[char], after: usize) -> bool {
    let mut j = after;
    while j < chars.len() && matches!(chars[j], ' ' | '\t') {
        j += 1;
    }
    matches!(chars.get(j), Some('=' | '.' | '-'))
}

/// Find the closing quote of a single-line TOML string starting at `start`.
pub(in crate::lexer) fn toml_ends_with_continuation(chars: &[char]) -> bool {
    let trailing = chars.iter().rev().take_while(|&&ch| ch == '\\').count();
    trailing % 2 == 1
}

pub(in crate::lexer) fn find_toml_single_line_close(
    chars: &[char],
    start: usize,
    quote: char,
) -> Option<usize> {
    let n = chars.len();
    let mut j = start + 1;
    while j < n {
        let ch = chars[j];
        if quote == '"' && ch == '\\' {
            j += if j + 1 < n { 2 } else { 1 };
            continue;
        }
        if ch == quote {
            return Some(j);
        }
        j += 1;
    }
    None
}

/// Length in characters of a valid TOML escape sequence beginning with `\`
/// at `i`, or `None` when the escape is invalid or has too few hex digits.
pub(in crate::lexer) fn toml_escape_len(chars: &[char], i: usize) -> Option<usize> {
    let next = *chars.get(i + 1)?;
    match next {
        'b' | 't' | 'n' | 'f' | 'r' | '"' | '\\' => Some(2),
        'x' if toml_hex_digits(chars, i + 2, 2) => Some(4),
        'u' if toml_hex_digits(chars, i + 2, 4) => Some(6),
        'U' if toml_hex_digits(chars, i + 2, 8) => Some(10),
        _ => None,
    }
}

pub(in crate::lexer) fn toml_hex_digits(chars: &[char], start: usize, count: usize) -> bool {
    chars
        .get(start..start.saturating_add(count))
        .is_some_and(|slice| slice.len() == count && slice.iter().all(|c| c.is_ascii_hexdigit()))
}

/// Characters to consume for an invalid escape at `i` (never past the closing
/// quote, which is handled by the caller's string bounds).
pub(in crate::lexer) fn toml_escape_error_len(chars: &[char], i: usize) -> usize {
    let n = chars.len();
    if i + 1 >= n {
        return 1;
    }
    let digits = match chars[i + 1] {
        'x' => 2,
        'u' => 4,
        'U' => 8,
        _ => return 2.min(n - i),
    };
    let mut len = 2;
    while len - 2 < digits && i + len < n && chars[i + len].is_ascii_hexdigit() {
        len += 1;
    }
    len.min(n - i)
}

pub(in crate::lexer) fn emit_toml_string_tokens(
    chars: &[char],
    start: usize,
    end: usize,
    kind: TokenKind,
    tokens: &mut Vec<Token>,
) {
    let mut segment_start = start;
    let mut j = start + 1;
    while j + 1 < end {
        if chars[j] == '\\' {
            let (len, token_kind) = match toml_escape_len(chars, j) {
                Some(len) => (len, TokenKind::EscapeChar),
                None => (toml_escape_error_len(chars, j), TokenKind::Error),
            };
            let len = len.max(1).min(end - j);
            if j > segment_start {
                tokens.push(Token::new(segment_start, j, kind));
            }
            tokens.push(Token::new(j, j + len, token_kind));
            j += len;
            segment_start = j;
        } else {
            j += 1;
        }
    }
    if end > segment_start {
        tokens.push(Token::new(segment_start, end, kind));
    }
}

/// Scan a triple-quoted string from `content_start` (the token itself starts
/// at `token_start`, including the opening quotes). Returns the next index
/// and whether the closing delimiter was found.
pub(in crate::lexer) fn scan_toml_triple_string(
    chars: &[char],
    token_start: usize,
    content_start: usize,
    quote: char,
    kind: TokenKind,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let n = chars.len();
    let mut i = content_start;
    let mut segment_start = token_start;
    while i < n {
        let ch = chars[i];
        if quote == '"' && ch == '\\' {
            if i + 1 < n {
                let (len, token_kind) = match toml_escape_len(chars, i) {
                    Some(len) => (len, TokenKind::EscapeChar),
                    None => (toml_escape_error_len(chars, i), TokenKind::Error),
                };
                if i > segment_start {
                    tokens.push(Token::new(segment_start, i, kind));
                }
                let escape_end = (i + len.max(1)).min(n);
                tokens.push(Token::new(i, escape_end, token_kind));
                i = escape_end;
                segment_start = i;
                continue;
            }
            i += 1;
            continue;
        }
        if ch == quote {
            let mut run_end = i;
            while run_end < n && chars[run_end] == quote {
                run_end += 1;
            }
            if run_end - i >= 3 {
                i = run_end;
                if i > segment_start {
                    tokens.push(Token::new(segment_start, i, kind));
                }
                return (i, true);
            }
            i = run_end;
            continue;
        }
        i += 1;
    }
    if i > segment_start {
        tokens.push(Token::new(segment_start, i, kind));
    }
    (i, false)
}

/// Scan a top-level line-start dotted/quoted key at `start`, emitting `Key`
/// tokens and `Operator` dots, and return the next index.
pub(in crate::lexer) fn scan_toml_dotted_key(
    chars: &[char],
    start: usize,
    tokens: &mut Vec<Token>,
) -> usize {
    let n = chars.len();
    let mut i = start;
    loop {
        if i >= n {
            return i;
        }
        if chars[i] == '"' || chars[i] == '\'' {
            let quote = chars[i];
            match find_toml_single_line_close(chars, i, quote) {
                Some(close) => {
                    tokens.push(Token::new(i, close + 1, TokenKind::Key));
                    i = close + 1;
                }
                None => {
                    tokens.push(Token::new(i, n, TokenKind::Key));
                    return n;
                }
            }
        } else if is_toml_unquoted_key_char(chars[i]) {
            let component_start = i;
            while i < n && is_toml_unquoted_key_char(chars[i]) {
                i += 1;
            }
            tokens.push(Token::new(component_start, i, TokenKind::Key));
        } else {
            return i;
        }
        let mut dot = i;
        while dot < n && matches!(chars[dot], ' ' | '\t') {
            dot += 1;
        }
        if dot < n && chars[dot] == '.' {
            tokens.push(Token::new(dot, dot + 1, TokenKind::Operator));
            i = dot + 1;
            while i < n && matches!(chars[i], ' ' | '\t') {
                i += 1;
            }
            if i < n && (chars[i] == '"' || chars[i] == '\'' || is_toml_unquoted_key_char(chars[i]))
            {
                continue;
            }
            return i;
        }
        return i;
    }
}

/// Scan a `[table]` / `[[array.of.tables]]` header starting at `[`.
pub(in crate::lexer) fn scan_toml_table_header(chars: &[char], start: usize) -> usize {
    let n = chars.len();
    let array = chars.get(start + 1) == Some(&'[');
    let mut i = start + if array { 2 } else { 1 };
    let mut quote: Option<char> = None;
    while i < n {
        let ch = chars[i];
        if let Some(q) = quote {
            if q == '"' && ch == '\\' {
                i += if i + 1 < n { 2 } else { 1 };
                continue;
            }
            if ch == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
            i += 1;
            continue;
        }
        if ch == ']' {
            i += 1;
            if array && chars.get(i) == Some(&']') {
                i += 1;
            }
            return i;
        }
        i += 1;
    }
    n
}

/// Scan a TOML number or date/time literal starting at a digit.
pub(in crate::lexer) fn scan_toml_number_or_datetime(
    chars: &[char],
    start: usize,
) -> (usize, TokenKind) {
    let n = chars.len();
    let mut i = start + 1;
    while i < n {
        let prev = Some(chars[i - 1]);
        let ch = chars[i];
        let next = chars.get(i + 1).copied();
        if is_toml_ident_char(ch) || is_toml_number_continue(prev, ch, next) {
            i += 1;
        } else {
            break;
        }
    }
    if i < n && is_toml_datetime_continue(chars[i], chars.get(i + 1).copied()) {
        while i < n {
            let ch = chars[i];
            let next = chars.get(i + 1).copied();
            if is_toml_ident_char(ch) || is_toml_datetime_continue(ch, next) {
                i += 1;
            } else {
                break;
            }
        }
        return (i, TokenKind::Datetime);
    }
    (i, TokenKind::Number)
}

impl Lexer {
    /// Tokenize one line of TOML following Lexilla's `LexTOML`.
    ///
    /// Table headers, dotted/quoted keys, basic/literal/triple strings,
    /// escape sequences, numbers, date/time literals, comments, and operators
    /// are distinguished. The bracket/brace depth is carried in
    /// [`LexState::toml_brace_depth`] so keys in multi-line arrays and inline
    /// tables still tokenize correctly on continuation lines.
    pub(in crate::lexer) fn tokenize_toml(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.trim_end_matches(['\r', '\n']).chars().collect();
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0usize;
        let mut depth = state.toml_brace_depth as usize;
        let mut seen_visible = false;

        // Continue a multi-line triple-quoted string from the previous line.
        if state.in_triple {
            if let Some(quote) = state.in_string {
                let kind = if quote == '"' {
                    TokenKind::TripleDouble
                } else {
                    TokenKind::TripleSingle
                };
                let mut start = 0usize;
                if state.toml_trim_indent {
                    while start < n && matches!(chars[start], ' ' | '\t') {
                        start += 1;
                    }
                    if start >= n {
                        state.toml_brace_depth = depth.min(u8::MAX as usize) as u8;
                        return (tokens, state);
                    }
                    state.toml_trim_indent = false;
                }
                let (next, closed) =
                    scan_toml_triple_string(&chars, start, start, quote, kind, &mut tokens);
                if chars[..next].iter().any(|ch| !ch.is_whitespace()) {
                    seen_visible = true;
                }
                i = next;
                if closed {
                    state.in_string = None;
                    state.in_triple = false;
                } else {
                    state.toml_trim_indent = quote == '"' && toml_ends_with_continuation(&chars);
                    state.toml_brace_depth = depth.min(u8::MAX as usize) as u8;
                    return (tokens, state);
                }
            } else {
                state.in_triple = false;
            }
        } else {
            state.toml_trim_indent = false;
        }

        while i < n {
            let c = chars[i];
            if matches!(c, ' ' | '\t' | '\r' | '\n') {
                i += 1;
                continue;
            }
            if c == '#' {
                tokens.push(Token::new(i, n, TokenKind::CommentLine));
                break;
            }
            // A line whose first non-whitespace character is `[` starts a
            // table header (`[table]` / `[[array.of.tables]]`).
            if !seen_visible && depth == 0 && c == '[' {
                let end = scan_toml_table_header(&chars, i);
                tokens.push(Token::new(i, end, TokenKind::Table));
                i = end;
                seen_visible = true;
                continue;
            }
            // The first token on a top-level line is a (possibly dotted or
            // quoted) key.
            if !seen_visible && depth == 0 {
                if c == '"' || c == '\'' || is_toml_unquoted_key_char(c) {
                    let end = scan_toml_dotted_key(&chars, i, &mut tokens);
                    i = end;
                    seen_visible = true;
                    continue;
                }
                // Malformed line start (for example `~~~~ = true`): LexTOML
                // keeps ERROR until the next comment or the end of the line.
                let err_end = chars[i..]
                    .iter()
                    .position(|&ch| ch == '#')
                    .map_or(n, |offset| i + offset);
                let mut token_end = err_end;
                while token_end > i && chars[token_end - 1].is_whitespace() {
                    token_end -= 1;
                }
                tokens.push(Token::new(i, token_end, TokenKind::Error));
                i = err_end;
                seen_visible = true;
                continue;
            }
            if c == '"' || c == '\'' {
                let quote = c;
                let triple = chars
                    .get(i..i + 3)
                    .is_some_and(|slice| slice.iter().all(|&ch| ch == quote));
                if triple {
                    let kind = if quote == '"' {
                        TokenKind::TripleDouble
                    } else {
                        TokenKind::TripleSingle
                    };
                    let (end, closed) =
                        scan_toml_triple_string(&chars, i, i + 3, quote, kind, &mut tokens);
                    i = end;
                    seen_visible = true;
                    if closed {
                        continue;
                    }
                    state.in_string = Some(quote);
                    state.in_triple = true;
                    state.toml_trim_indent = quote == '"' && toml_ends_with_continuation(&chars);
                    state.toml_brace_depth = depth.min(u8::MAX as usize) as u8;
                    return (tokens, state);
                }
                let Some(close) = find_toml_single_line_close(&chars, i, quote) else {
                    tokens.push(Token::new(i, n, TokenKind::StringEol));
                    i = n;
                    seen_visible = true;
                    continue;
                };
                let end = close + 1;
                // Inside an array or inline table, a quoted string followed
                // by `=`, `.`, or `-` is a quoted key.
                if depth > 0 && toml_key_follows(&chars, end) {
                    tokens.push(Token::new(i, end, TokenKind::Key));
                } else if quote == '"' {
                    emit_toml_string_tokens(&chars, i, end, TokenKind::String, &mut tokens);
                } else {
                    tokens.push(Token::new(i, end, TokenKind::Char));
                }
                i = end;
                seen_visible = true;
                continue;
            }
            if c.is_ascii_digit() {
                let (mut end, mut kind) = scan_toml_number_or_datetime(&chars, i);
                while end > i && chars[end - 1].is_whitespace() {
                    end -= 1;
                }
                if depth > 0 && toml_key_follows(&chars, end) {
                    kind = TokenKind::Key;
                }
                tokens.push(Token::new(i, end, kind));
                i = end;
                seen_visible = true;
                continue;
            }
            if is_ident_start(c) {
                let start = i;
                let mut j = i + 1;
                while j < n && is_ident_continue(chars[j]) {
                    j += 1;
                }
                if depth > 0 {
                    // Allow hyphenated bare keys inside inline tables.
                    while j + 1 < n && chars[j] == '-' && is_toml_unquoted_key_char(chars[j + 1]) {
                        j += 2;
                        while j < n && is_ident_continue(chars[j]) {
                            j += 1;
                        }
                    }
                }
                let mut kind = TokenKind::Identifier;
                if depth > 0 && toml_key_follows(&chars, j) {
                    kind = TokenKind::Key;
                } else {
                    let word: String = chars[start..j].iter().collect();
                    if self.keywords.contains(&word.to_ascii_lowercase()) {
                        kind = TokenKind::Keyword;
                    }
                }
                tokens.push(Token::new(start, j, kind));
                i = j;
                seen_visible = true;
                continue;
            }
            if is_toml_operator(c) {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                match c {
                    '[' | '{' => depth += 1,
                    ']' | '}' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                i += 1;
                seen_visible = true;
                continue;
            }
            // Unexpected characters in a value position are marked as ERROR.
            let start = i;
            while i < n {
                let ch = chars[i];
                if ch.is_whitespace()
                    || ch == '#'
                    || ch == '"'
                    || ch == '\''
                    || ch.is_ascii_digit()
                    || is_ident_start(ch)
                    || is_toml_operator(ch)
                {
                    break;
                }
                i += 1;
            }
            if i == start {
                i += 1;
            }
            tokens.push(Token::new(start, i, TokenKind::Error));
            seen_visible = true;
        }

        state.toml_brace_depth = depth.min(u8::MAX as usize) as u8;
        (tokens, state)
    }
}
