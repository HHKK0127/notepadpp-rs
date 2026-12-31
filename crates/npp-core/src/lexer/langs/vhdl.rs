//! vhdl language tokenizer.

use crate::lexer::*;

/// Whether `ch` starts a VHDL identifier (upstream `IsAWordStart`).
pub(in crate::lexer) fn is_vhdl_word_start(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// Whether `ch` continues a VHDL identifier (upstream `IsAWordChar` without
/// the dot, which terminates identifiers in `LexVHDL`).
pub(in crate::lexer) fn is_vhdl_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// Whether `ch` is a VHDL operator (upstream `isoperator`).
pub(in crate::lexer) fn is_vhdl_operator(ch: char) -> bool {
    matches!(
        ch,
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

/// Scan a VHDL number starting at `start` (a digit or `.` followed by a
/// digit). Upstream keeps the `NUMBER` state while `IsAWordChar` is true
/// (alphanumeric, `.`, `_`) or the character is `#` (for `16#FF#` based
/// literals); `+` and `-` always terminate the number, so signed exponents
/// such as `1.0e-3` split into `1.0e`, `-`, `3` just like upstream.
pub(in crate::lexer) fn scan_vhdl_number(chars: &[char], start: usize) -> usize {
    let n = chars.len();
    let mut j = start;
    while j < n {
        let ch = chars[j];
        if ch == '#' || ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' {
            j += 1;
            continue;
        }
        break;
    }
    j
}

/// Scan a VHDL double-quoted string starting at `start`; `""` is an escaped
/// quote. Returns the end index and whether the string closed on this line.
pub(in crate::lexer) fn scan_vhdl_string(chars: &[char], start: usize) -> (usize, bool) {
    let n = chars.len();
    let mut j = start + 1;
    while j < n {
        if chars[j] == '"' {
            if chars.get(j + 1) == Some(&'"') {
                j += 2;
                continue;
            }
            return (j + 1, true);
        }
        j += 1;
    }
    (n, false)
}

/// Find the end (just past `*/`) of a VHDL block comment starting the search
/// at `start`.
pub(in crate::lexer) fn find_vhdl_block_comment_end(chars: &[char], start: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = start;
    while j + 1 < n {
        if chars[j] == '*' && chars[j + 1] == '/' {
            return Some(j + 2);
        }
        j += 1;
    }
    None
}

impl Lexer {
    /// Tokenize one line of VHDL following Lexilla's `LexVHDL`.
    ///
    /// `--` starts a `COMMENT` line comment, `--!` a `COMMENT LINE BANG`
    /// comment, and `/* ... */` a `COMMENT BLOCK` comment carried across
    /// lines by [`LexState::vhdl_block_comment`]. Strings escape `"` by
    /// doubling it (`""`), character literals `'x'` use the `STRING` style,
    /// and an unterminated string is `STRING EOL` with no carry-over.
    /// Numbers use the upstream wide continuation set (including `#` for
    /// based literals), so a sign ends the `NUMBER` token and `1.0e-3`
    /// splits into `1.0e`, `-`, `3`. Words match case-insensitively against
    /// `instre1`/`instre2`/`type1`..`type5`.
    /// Extended identifiers `\...\` stay identifiers, and every operator
    /// character is emitted individually (so `<<...>>` and `?` are plain
    /// operators, matching upstream).
    pub(in crate::lexer) fn tokenize_vhdl(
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

        if state.vhdl_block_comment {
            if let Some(close) = find_vhdl_block_comment_end(&chars, 0) {
                tokens.push(Token::new(0, close, TokenKind::CommentBlock));
                state.vhdl_block_comment = false;
                i = close;
            } else {
                if n > 0 {
                    tokens.push(Token::new(0, n, TokenKind::CommentBlock));
                }
                return (tokens, state);
            }
        }

        while i < n {
            let ch = chars[i];
            if ch.is_whitespace() {
                i += 1;
                continue;
            }
            if ch == '-' && chars.get(i + 1) == Some(&'-') {
                let kind = if chars.get(i + 2) == Some(&'!') {
                    TokenKind::CommentLineBang
                } else {
                    TokenKind::Comment
                };
                tokens.push(Token::new(i, n, kind));
                break;
            }
            if ch == '/' && chars.get(i + 1) == Some(&'*') {
                // Upstream can match the `*/` over the opening `*`.
                if let Some(close) = find_vhdl_block_comment_end(&chars, i + 1) {
                    tokens.push(Token::new(i, close, TokenKind::CommentBlock));
                    i = close;
                } else {
                    tokens.push(Token::new(i, n, TokenKind::CommentBlock));
                    state.vhdl_block_comment = true;
                    break;
                }
                continue;
            }
            if ch == '"' {
                let (end, closed) = scan_vhdl_string(&chars, i);
                let kind = if closed {
                    TokenKind::String
                } else {
                    TokenKind::StringEol
                };
                tokens.push(Token::new(i, end, kind));
                i = end;
                continue;
            }
            if ch == '\'' {
                // `'x'` is a character literal unless upstream's ambiguous
                // tick before `'('x')` (chNext == '(' && relative 4 == '\'').
                if chars.get(i + 2) == Some(&'\'')
                    && (chars.get(i + 1) != Some(&'(') || chars.get(i + 4) != Some(&'\''))
                {
                    tokens.push(Token::new(i, i + 3, TokenKind::String));
                    i += 3;
                } else {
                    i += 1;
                }
                continue;
            }
            if ch == '\\' {
                // Extended identifier ends at the closing `\` or line end.
                let mut end = i + 1;
                while end < n && chars[end] != '\\' {
                    end += 1;
                }
                if end < n {
                    end += 1;
                }
                tokens.push(Token::new(i, end, TokenKind::Identifier));
                i = end;
                continue;
            }
            let number_start = ch.is_ascii_digit()
                || (ch == '.' && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit()));
            if number_start {
                let end = scan_vhdl_number(&chars, i);
                tokens.push(Token::new(i, end, TokenKind::Number));
                i = end;
                continue;
            }
            if is_vhdl_word_start(ch) {
                let start = i;
                let mut j = i + 1;
                while j < n && is_vhdl_word_char(chars[j]) {
                    j += 1;
                }
                let word = chars[start..j]
                    .iter()
                    .collect::<String>()
                    .to_ascii_lowercase();
                tokens.push(Token::new(start, j, self.classify_vhdl_word(&word)));
                i = j;
                continue;
            }
            if is_vhdl_operator(ch) {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            i += 1;
        }
        (tokens, state)
    }
}

impl Lexer {
    /// Classify a lowercased VHDL word using upstream's keyword-list order.
    pub(in crate::lexer) fn classify_vhdl_word(&self, word: &str) -> TokenKind {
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
