//! Shared PHP tokenizer helpers used by the generic code tokenizer.

use crate::lexer::*;

/// Scan a PHP interpolated string segment (double-quoted string or heredoc
/// body), emitting literal `String` tokens and `StringVariable` /
/// `ComplexVariable` tokens for `$name` (including `$arr[...]` / `$obj->prop`
/// shorthand), `{$expr}`, and `${expr}`. `opening_quote` skips the opening
/// quote of a new double-quoted string. `state.php_complex_depth` and
/// `state.php_complex_quote` carry an unfinished `{$...}` / `${...}` across
/// lines. Returns `(end, closed)`.
pub(in crate::lexer) fn scan_php_interpolated(
    chars: &[char],
    start: usize,
    limit: usize,
    closing_quote: Option<char>,
    opening_quote: bool,
    state: &mut LexState,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let mut j = start;
    if opening_quote {
        state.php_complex_depth = 0;
        state.php_complex_quote = None;
        if j < limit {
            j += 1;
        }
    }
    let mut literal_start = start;
    if state.php_complex_depth > 0 {
        let (closed, remaining_depth, remaining_quote) = scan_php_brace_expr(
            chars,
            j,
            limit,
            state.php_complex_depth,
            state.php_complex_quote,
        );
        if let Some(end) = closed {
            if end > j {
                tokens.push(Token::new(j, end, TokenKind::ComplexVariable));
            }
            state.php_complex_depth = 0;
            state.php_complex_quote = None;
            j = end;
            literal_start = end;
        } else {
            if limit > j {
                tokens.push(Token::new(j, limit, TokenKind::ComplexVariable));
            }
            state.php_complex_depth = remaining_depth;
            state.php_complex_quote = remaining_quote;
            return (limit, false);
        }
    }
    while j < limit {
        let c = chars[j];
        if c == '\\' {
            j = (j + 2).min(limit);
            continue;
        }
        if Some(c) == closing_quote {
            j += 1;
            if j > literal_start {
                tokens.push(Token::new(literal_start, j, TokenKind::String));
            }
            state.php_complex_depth = 0;
            state.php_complex_quote = None;
            return (j, true);
        }
        if c == '{' && chars.get(j + 1) == Some(&'$') {
            if j > literal_start {
                tokens.push(Token::new(literal_start, j, TokenKind::String));
            }
            let (closed, remaining_depth, remaining_quote) =
                scan_php_brace_expr(chars, j, limit, 0, None);
            match closed {
                Some(end) => {
                    tokens.push(Token::new(j, end, TokenKind::ComplexVariable));
                    j = end;
                    literal_start = end;
                }
                None => {
                    tokens.push(Token::new(j, limit, TokenKind::ComplexVariable));
                    state.php_complex_depth = remaining_depth;
                    state.php_complex_quote = remaining_quote;
                    return (limit, false);
                }
            }
            continue;
        }
        if c == '$' && chars.get(j + 1) == Some(&'{') {
            if j > literal_start {
                tokens.push(Token::new(literal_start, j, TokenKind::String));
            }
            let (closed, remaining_depth, remaining_quote) =
                scan_php_brace_expr(chars, j + 1, limit, 0, None);
            match closed {
                Some(end) => {
                    tokens.push(Token::new(j, end, TokenKind::ComplexVariable));
                    j = end;
                    literal_start = end;
                }
                None => {
                    tokens.push(Token::new(j, limit, TokenKind::ComplexVariable));
                    state.php_complex_depth = remaining_depth;
                    state.php_complex_quote = remaining_quote;
                    return (limit, false);
                }
            }
            continue;
        }
        if c == '$' {
            let mut name_start = j;
            while name_start < limit && chars[name_start] == '$' {
                name_start += 1;
            }
            if name_start > j && name_start < limit && is_ident_start(chars[name_start]) {
                let mut end = name_start + 1;
                while end < limit && is_ident_continue(chars[end]) {
                    end += 1;
                }
                end = scan_php_variable_postfix(chars, end, limit);
                if j > literal_start {
                    tokens.push(Token::new(literal_start, j, TokenKind::String));
                }
                tokens.push(Token::new(j, end, TokenKind::StringVariable));
                j = end;
                literal_start = end;
                continue;
            }
        }
        j += 1;
    }
    if limit > literal_start {
        tokens.push(Token::new(literal_start, limit, TokenKind::String));
    }
    (limit, false)
}

/// Consume PHP simple-interpolation postfix shorthand (`->prop`, `[key]`)
/// after a `$variable` name.
pub(in crate::lexer) fn scan_php_variable_postfix(
    chars: &[char],
    mut end: usize,
    limit: usize,
) -> usize {
    loop {
        if end + 2 < limit
            && chars[end] == '-'
            && chars[end + 1] == '>'
            && is_ident_start(chars[end + 2])
        {
            end += 3;
            while end < limit && is_ident_continue(chars[end]) {
                end += 1;
            }
            continue;
        }
        if end < limit
            && chars[end] == '['
            && let Some(close) = scan_php_bracket(chars, end, limit)
        {
            end = close;
            continue;
        }
        break;
    }
    end
}

/// Find the `]` matching `[` at `open`, ignoring brackets inside quoted text.
/// Returns the index just past the closing `]`.
pub(in crate::lexer) fn scan_php_bracket(
    chars: &[char],
    open: usize,
    limit: usize,
) -> Option<usize> {
    let mut depth = 0u8;
    let mut j = open;
    while j < limit {
        match chars[j] {
            '\\' => {
                j = (j + 2).min(limit);
                continue;
            }
            '\'' | '"' => {
                let quote = chars[j];
                j += 1;
                while j < limit {
                    if chars[j] == '\\' {
                        j = (j + 2).min(limit);
                        continue;
                    }
                    let ch = chars[j];
                    j += 1;
                    if ch == quote {
                        break;
                    }
                }
                continue;
            }
            '[' => depth = depth.saturating_add(1),
            ']' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    return Some(j + 1);
                }
            }
            _ => {}
        }
        j += 1;
    }
    None
}

/// Scan a PHP complex interpolation starting at `start` with `initial_depth`
/// open braces and an optional in-progress quote. Returns
/// `(Some(end), 0, None)` when the matching `}` is found, or
/// `(None, remaining_depth, remaining_quote)` when it continues onto the next
/// line.
pub(in crate::lexer) fn scan_php_brace_expr(
    chars: &[char],
    start: usize,
    limit: usize,
    initial_depth: u8,
    initial_quote: Option<char>,
) -> (Option<usize>, u8, Option<char>) {
    let mut depth = initial_depth;
    let mut quote = initial_quote;
    let mut j = start;
    while j < limit {
        if let Some(q) = quote {
            if chars[j] == '\\' {
                j = (j + 2).min(limit);
                continue;
            }
            if chars[j] == q {
                quote = None;
            }
            j += 1;
            continue;
        }
        match chars[j] {
            '\\' => {
                j = (j + 2).min(limit);
                continue;
            }
            '\'' | '"' => {
                quote = Some(chars[j]);
                j += 1;
                continue;
            }
            '{' => depth = depth.saturating_add(1),
            '}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    return (Some(j + 1), 0, None);
                }
            }
            _ => {}
        }
        j += 1;
    }
    (None, depth, quote)
}
