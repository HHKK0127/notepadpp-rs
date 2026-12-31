//! powershell language tokenizer.

use crate::lexer::*;

/// Token kind for a PowerShell here-string opened with `quote` (`"` or `'`).
pub(in crate::lexer) fn powershell_here_kind(quote: char) -> TokenKind {
    if quote == '"' {
        TokenKind::HereString
    } else {
        TokenKind::HereCharacter
    }
}

/// LexPowerShell's `IsAWordChar`: ASCII alphanumerics, `-`, `_` and non-ASCII.
pub(in crate::lexer) fn powershell_is_word_char(c: char) -> bool {
    (c as u32) >= 0x80 || c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}

/// Lexilla's `isoperator` character set used by LexPowerShell.
pub(in crate::lexer) fn powershell_is_operator(c: char) -> bool {
    matches!(
        c,
        '%' | '^'
            | '&'
            | '*'
            | '('
            | ')'
            | '-'
            | '+'
            | '='
            | '|'
            | '{'
            | '}'
            | '['
            | ']'
            | ':'
            | ';'
            | '<'
            | '>'
            | ','
            | '/'
            | '?'
            | '!'
            | '.'
            | '~'
    )
}

/// LexPowerShell's `IsNumericLiteral` on lowercased neighbouring characters.
pub(in crate::lexer) fn powershell_is_numeric_char(
    prev: Option<char>,
    ch: char,
    next: Option<char>,
) -> bool {
    let lower = |c: char| c.to_ascii_lowercase();
    let ch = lower(ch);
    let prev = prev.map(lower);
    let next = next.map(lower);
    ch.is_ascii_digit()
        || (ch == 'x' && prev == Some('0'))
        || ('a'..='f').contains(&ch)
        || (ch == '.' && next != Some('.'))
        || (matches!(ch, '+' | '-') && prev == Some('e'))
        || matches!(
            ch,
            'g' | 'k' | 'l' | 'm' | 'n' | 'p' | 's' | 't' | 'u' | 'y'
        )
}

/// Scan a PowerShell double-quoted string body from `start`; a backtick
/// escapes the next character. Returns `(end, closed)`.
pub(in crate::lexer) fn scan_powershell_double_string(
    chars: &[char],
    start: usize,
) -> (usize, bool) {
    let n = chars.len();
    let mut j = start;
    while j < n {
        match chars[j] {
            '`' => {
                if j + 1 >= n {
                    return (n, false);
                }
                j += 2;
            }
            '"' => return (j + 1, true),
            _ => j += 1,
        }
    }
    (n, false)
}

/// Scan a PowerShell single-quoted string body from `start`. Returns
/// `(end, closed)`.
pub(in crate::lexer) fn scan_powershell_single_string(
    chars: &[char],
    start: usize,
) -> (usize, bool) {
    let n = chars.len();
    if start >= n {
        return (n, false);
    }
    match chars[start..].iter().position(|&ch| ch == '\'') {
        Some(offset) => (start + offset + 1, true),
        None => (n, false),
    }
}

impl Lexer {
    /// Tokenize one PowerShell line following Lexilla's `LexPowerShell`.
    ///
    /// `#` line comments, `<# ... #>` comment stream blocks, comment-based
    /// help keywords (`.SYNOPSIS`), single/double-quoted strings (both may
    /// span lines), here-strings (`HERE STRING` / `HERE CHARACTER`, closed by
    /// a delimiter at column 0), `$variables`, numbers, operators and
    /// case-insensitive keyword classes (`INSTRUCTION WORD`, `CMDLET`,
    /// `ALIAS`, `FUNCTION`, `USER KEYWORDS`) are distinguished.
    pub(in crate::lexer) fn tokenize_powershell(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        let end = chars
            .iter()
            .rposition(|ch| !matches!(ch, '\r' | '\n'))
            .map_or(0, |pos| pos + 1);
        chars.truncate(end);
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0usize;

        // Continue a here-string from the previous line; its closing delimiter
        // must start at column 0.
        if let Some(quote) = state.powershell_here_quote {
            let kind = powershell_here_kind(quote);
            if n >= 2 && chars[0] == quote && chars[1] == '@' {
                tokens.push(Token::new(0, 2, kind));
                state.powershell_here_quote = None;
                i = 2;
            } else {
                if n > 0 {
                    tokens.push(Token::new(0, n, kind));
                }
                return (tokens, state);
            }
        }

        // Continue a single/double-quoted string from the previous line.
        if let Some(quote) = state.in_string {
            match quote {
                '"' => {
                    let (end, closed) = scan_powershell_double_string(&chars, 0);
                    if end > 0 {
                        tokens.push(Token::new(0, end, TokenKind::String));
                    }
                    if !closed {
                        return (tokens, state);
                    }
                    state.in_string = None;
                    i = end;
                }
                '\'' => {
                    let (end, closed) = scan_powershell_single_string(&chars, 0);
                    if end > 0 {
                        tokens.push(Token::new(0, end, TokenKind::Char));
                    }
                    if !closed {
                        return (tokens, state);
                    }
                    state.in_string = None;
                    i = end;
                }
                _ => state.in_string = None,
            }
        }

        // Continue a `<# ... #>` comment stream from the previous line.
        if state.in_block_comment {
            let mut ws = 0usize;
            while ws < n && matches!(chars[ws], ' ' | '\t') {
                ws += 1;
            }
            if chars.get(ws) == Some(&'.')
                && chars
                    .get(ws + 1)
                    .is_some_and(|ch| powershell_is_word_char(*ch))
            {
                let mut key_end = ws + 2;
                while key_end < n && powershell_is_word_char(chars[key_end]) {
                    key_end += 1;
                }
                let word: String = chars[ws + 1..key_end].iter().collect();
                let kind = if self.types4.contains(&word.to_ascii_lowercase()) {
                    TokenKind::CommentDocKeyword
                } else {
                    TokenKind::CommentStream
                };
                if ws > 0 {
                    tokens.push(Token::new(0, ws, TokenKind::CommentStream));
                }
                tokens.push(Token::new(ws, key_end, kind));
                i = key_end;
            } else {
                i = 0;
            }
            if let Some(pos) = find_seq(&chars, i, "#>") {
                let close_end = pos + 2;
                if close_end > i {
                    tokens.push(Token::new(i, close_end, TokenKind::CommentStream));
                }
                state.in_block_comment = false;
                i = close_end;
            } else {
                if n > i {
                    tokens.push(Token::new(i, n, TokenKind::CommentStream));
                }
                return (tokens, state);
            }
        }

        while i < n {
            let c = chars[i];
            if matches!(c, ' ' | '\t') {
                i += 1;
                continue;
            }
            if c == '#' {
                tokens.push(Token::new(i, n, TokenKind::Comment));
                break;
            }
            if c == '<' && chars.get(i + 1) == Some(&'#') {
                if let Some(pos) = find_seq(&chars, i + 1, "#>") {
                    let close_end = pos + 2;
                    tokens.push(Token::new(i, close_end, TokenKind::CommentStream));
                    i = close_end;
                } else {
                    tokens.push(Token::new(i, n, TokenKind::CommentStream));
                    state.in_block_comment = true;
                    return (tokens, state);
                }
                continue;
            }
            if c == '"' {
                let (end, closed) = scan_powershell_double_string(&chars, i + 1);
                tokens.push(Token::new(i, end, TokenKind::String));
                i = end;
                if !closed {
                    state.in_string = Some('"');
                    return (tokens, state);
                }
                continue;
            }
            if c == '\'' {
                let (end, closed) = scan_powershell_single_string(&chars, i + 1);
                tokens.push(Token::new(i, end, TokenKind::Char));
                i = end;
                if !closed {
                    state.in_string = Some('\'');
                    return (tokens, state);
                }
                continue;
            }
            if c == '@' && matches!(chars.get(i + 1).copied(), Some('"') | Some('\'')) {
                let quote = chars[i + 1];
                tokens.push(Token::new(i, n, powershell_here_kind(quote)));
                state.powershell_here_quote = Some(quote);
                return (tokens, state);
            }
            if c == '$' {
                let start = i;
                let mut j = i + 1;
                while j < n && powershell_is_word_char(chars[j]) {
                    j += 1;
                }
                // Scope-qualified variables (`$env:PATH`, `$global:x`).
                while j + 1 < n && chars[j] == ':' && powershell_is_word_char(chars[j + 1]) {
                    j += 1;
                    while j < n && powershell_is_word_char(chars[j]) {
                        j += 1;
                    }
                }
                tokens.push(Token::new(start, j, TokenKind::Variable));
                i = j;
                continue;
            }
            let prev = i.checked_sub(1).map(|idx| chars[idx]);
            if c.is_ascii_digit()
                || (prev != Some('.')
                    && c == '.'
                    && chars.get(i + 1).is_some_and(|ch| ch.is_ascii_digit()))
            {
                let start = i;
                let mut j = i + 1;
                while j < n
                    && powershell_is_numeric_char(
                        Some(chars[j - 1]),
                        chars[j],
                        chars.get(j + 1).copied(),
                    )
                {
                    j += 1;
                }
                if j < n {
                    let next = chars[j];
                    let boundary = matches!(next, ' ' | '\t') || powershell_is_operator(next);
                    if !boundary {
                        if powershell_is_word_char(next) {
                            let mut word_end = j + 1;
                            while word_end < n && powershell_is_word_char(chars[word_end]) {
                                word_end += 1;
                            }
                            let word: String = chars[start..word_end].iter().collect();
                            let kind = self.powershell_word_kind(&word);
                            tokens.push(Token::new(start, word_end, kind));
                            i = word_end;
                        } else {
                            tokens.push(Token::new(start, j, TokenKind::Identifier));
                            i = j;
                        }
                        continue;
                    }
                }
                tokens.push(Token::new(start, j, TokenKind::Number));
                i = j;
                continue;
            }
            if powershell_is_operator(c) {
                let start = i;
                let mut j = i + 1;
                while j < n && powershell_is_operator(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::new(start, j, TokenKind::Operator));
                i = j;
                continue;
            }
            if powershell_is_word_char(c) {
                let start = i;
                let mut j = i + 1;
                while j < n && powershell_is_word_char(chars[j]) {
                    j += 1;
                }
                let word: String = chars[start..j].iter().collect();
                let kind = self.powershell_word_kind(&word);
                tokens.push(Token::new(start, j, kind));
                i = j;
                continue;
            }
            if c == '`' {
                i = (i + 2).min(n);
                continue;
            }
            i += 1;
        }
        (tokens, state)
    }
}

impl Lexer {
    /// Resolve a PowerShell identifier to its keyword class token, ignoring
    /// ASCII case like LexPowerShell's lowered word-list lookup.
    pub(in crate::lexer) fn powershell_word_kind(&self, word: &str) -> TokenKind {
        let lower = word.to_ascii_lowercase();
        if self.keywords.contains(&lower) {
            TokenKind::Keyword
        } else if self.keywords2.contains(&lower) {
            TokenKind::Keyword2
        } else if self.types.contains(&lower) {
            TokenKind::Type
        } else if self.types2.contains(&lower) {
            TokenKind::Function
        } else if self.types3.contains(&lower) {
            TokenKind::Type3
        } else {
            TokenKind::Identifier
        }
    }
}
