//! pascal language tokenizer.

use crate::lexer::*;

/// Whether `ch` is whitespace that LexPascal treats as string indentation
/// (`IsASpaceOrTab`).
pub(in crate::lexer) fn is_pascal_space_or_tab(ch: char) -> bool {
    matches!(ch, ' ' | '\t')
}

/// Whether `ch` starts a Pascal word (`setWordStart`: ASCII alpha, `_`, or a
/// non-ASCII character).
pub(in crate::lexer) fn is_pascal_word_start(ch: char) -> bool {
    !ch.is_ascii() || ch.is_ascii_alphabetic() || ch == '_'
}

/// Whether `ch` continues a Pascal word (`setWord`: ASCII alphanumeric, `_`,
/// or a non-ASCII character).
pub(in crate::lexer) fn is_pascal_word_char(ch: char) -> bool {
    !ch.is_ascii() || ch.is_ascii_alphanumeric() || ch == '_'
}

/// Whether `ch` is in LexPascal's `setOperator` character set.
pub(in crate::lexer) fn is_pascal_operator(ch: char) -> bool {
    matches!(
        ch,
        '#' | '$'
            | '&'
            | '\''
            | '('
            | ')'
            | '*'
            | '+'
            | ','
            | '-'
            | '.'
            | '/'
            | ':'
            | ';'
            | '<'
            | '='
            | '>'
            | '@'
            | '['
            | ']'
            | '^'
            | '{'
            | '}'
    )
}

/// Scan a Pascal number starting at `start` (a decimal digit).
///
/// Upstream keeps the `NUMBER` state while the character is in
/// `setNumber` (digits, `.`, `-`, `+`, `e`, `E`), except that `..` ends the
/// number and `+`/`-` only continue after `e`/`E`. The caller tokenizes any
/// terminating character normally.
pub(in crate::lexer) fn scan_pascal_number(chars: &[char], start: usize) -> usize {
    let n = chars.len();
    let mut j = start + 1;
    while j < n {
        let ch = chars[j];
        let in_number = ch.is_ascii_digit() || matches!(ch, '.' | '-' | '+' | 'e' | 'E');
        if !in_number {
            break;
        }
        if ch == '.' && chars.get(j + 1) == Some(&'.') {
            break;
        }
        if matches!(ch, '-' | '+')
            && !chars
                .get(j.wrapping_sub(1))
                .is_some_and(|prev| matches!(*prev, 'e' | 'E'))
        {
            break;
        }
        j += 1;
    }
    j
}

/// Scan a Pascal binary literal (`%1010`) starting at `start` (`%`).
/// Returns `None` when `%` is not followed by a binary digit.
pub(in crate::lexer) fn scan_pascal_binary(chars: &[char], start: usize) -> Option<usize> {
    if !chars
        .get(start + 1)
        .is_some_and(|ch| matches!(*ch, '0' | '1'))
    {
        return None;
    }
    let mut j = start + 2;
    while chars.get(j).is_some_and(|ch| matches!(*ch, '0' | '1')) {
        j += 1;
    }
    Some(j)
}

/// Scan a Pascal single-quoted string starting at `start`; `''` is an escaped
/// quote. Returns the end index and whether the string closed on this line.
pub(in crate::lexer) fn scan_pascal_string(chars: &[char], start: usize) -> (usize, bool) {
    let n = chars.len();
    let mut j = start + 1;
    while j < n {
        if chars[j] == '\'' {
            if chars.get(j + 1) == Some(&'\'') {
                j += 2;
                continue;
            }
            return (j + 1, true);
        }
        j += 1;
    }
    (n, false)
}

/// Find the end (just past `}`) of a `{ ... }` comment or directive starting
/// the search at `start`.
pub(in crate::lexer) fn find_pascal_brace_close(chars: &[char], start: usize) -> Option<usize> {
    (start..chars.len())
        .find(|&j| chars[j] == '}')
        .map(|j| j + 1)
}

/// Find the end (just past `*)`) of a `(* ... *)` comment or `(*$ ... *)`
/// directive starting the search at `start`.
pub(in crate::lexer) fn find_pascal_paren_close(chars: &[char], start: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = start;
    while j + 1 < n {
        if chars[j] == '*' && chars[j + 1] == ')' {
            return Some(j + 2);
        }
        j += 1;
    }
    None
}

/// Whether `chars[pos]` starts a construct that ends an inline-assembler run.
fn is_pascal_asm_boundary(chars: &[char], pos: usize) -> bool {
    let ch = chars[pos];
    ch.is_whitespace()
        || is_pascal_word_start(ch)
        || matches!(ch, '{' | '\'' | '#')
        || (ch == '/' && chars.get(pos + 1) == Some(&'/'))
        || (ch == '(' && chars.get(pos + 1) == Some(&'*'))
}

/// Token kind for a block comment/preprocessor state that crosses line ends.
fn pascal_multiline_comment_kind(state: PascalLineState) -> TokenKind {
    match state {
        PascalLineState::Preprocessor => TokenKind::Preprocessor,
        PascalLineState::Preprocessor2 => TokenKind::Preprocessor2,
        _ => TokenKind::Comment,
    }
}

impl Lexer {
    /// Tokenize one line of Pascal following Lexilla's `LexPascal`.
    ///
    /// `{ ... }` and `(* ... *)` are block comments (not nested, can span
    /// lines) and `//` starts a line comment. `{$ ... }` and `(*$ ... *)`
    /// are preprocessor directives with their own token kinds. Strings use
    /// `'...'` with `''` escapes; an unclosed string is `STRING EOL`, while
    /// an odd run of three or more quotes at end of line opens a
    /// triple-quoted multiline string carried across lines by
    /// [`PascalLineState::MultiLineString`]. `#65` / `#$41` are character
    /// literals, `$FF` is a hex number, decimal numbers accept `.`, signed
    /// exponents and `..` terminators, and `%1010` is accepted as a binary
    /// number. Keywords match case-insensitively against `instre1`.
    ///
    /// With `lexer.pascal.smart.highlighting` (default on), `property` and
    /// `exports` set context flags carried by [`LexState::pascal_in_property`]
    /// / [`LexState::pascal_in_export`] until the next `;`, so keywords such
    /// as `read`, `write`, `index`, `default` and `name` are only highlighted
    /// in their appropriate context. `asm` enters inline-assembly mode carried
    /// by [`LexState::pascal_in_asm`] until a keyword `end` (unless preceded
    /// by `@`).
    pub(in crate::lexer) fn tokenize_pascal(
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
        let smart = self.pascal_smart_highlighting;

        match state.pascal_line_state {
            PascalLineState::Default => {}
            PascalLineState::Comment
            | PascalLineState::Comment2
            | PascalLineState::Preprocessor
            | PascalLineState::Preprocessor2 => {
                let active = state.pascal_line_state;
                let kind = pascal_multiline_comment_kind(active);
                let close = match active {
                    PascalLineState::Comment | PascalLineState::Preprocessor => {
                        find_pascal_brace_close(&chars, 0)
                    }
                    _ => find_pascal_paren_close(&chars, 0),
                };
                if let Some(close) = close {
                    tokens.push(Token::new(0, close, kind));
                    state.pascal_line_state = PascalLineState::Default;
                    i = close;
                } else {
                    if n > 0 {
                        tokens.push(Token::new(0, n, kind));
                    }
                    return (tokens, state);
                }
            }
            PascalLineState::MultiLineString(quotes) => {
                let mut in_string_indent = true;
                let mut close_at = None;
                let mut j = 0usize;
                while j < n {
                    let ch = chars[j];
                    if in_string_indent {
                        in_string_indent = is_pascal_space_or_tab(ch);
                        if ch == '\''
                            && chars.get(j + 1) == Some(&'\'')
                            && chars.get(j + 2) == Some(&'\'')
                        {
                            let mut found = 3usize;
                            while chars.get(j + found) == Some(&'\'') {
                                found += 1;
                            }
                            if found >= quotes {
                                close_at = Some(j + quotes);
                                break;
                            }
                        }
                    }
                    j += 1;
                }
                if let Some(close) = close_at {
                    tokens.push(Token::new(0, close, TokenKind::MultiLineString));
                    state.pascal_line_state = PascalLineState::Default;
                    // LexPascal advances past the quote run and then the
                    // outer `for` loop's `Forward()` skips one more character
                    // before the next state transition.
                    i = (close + 1).min(n);
                } else {
                    if n > 0 {
                        tokens.push(Token::new(0, n, TokenKind::MultiLineString));
                    }
                    return (tokens, state);
                }
            }
        }

        while i < n {
            let ch = chars[i];
            if ch.is_whitespace() {
                i += 1;
                continue;
            }
            if ch == '{' {
                let is_preprocessor = chars.get(i + 1) == Some(&'$');
                if is_preprocessor {
                    if let Some(close) = find_pascal_brace_close(&chars, i + 2) {
                        tokens.push(Token::new(i, close, TokenKind::Preprocessor));
                        i = close;
                    } else {
                        tokens.push(Token::new(i, n, TokenKind::Preprocessor));
                        state.pascal_line_state = PascalLineState::Preprocessor;
                        break;
                    }
                } else if let Some(close) = find_pascal_brace_close(&chars, i + 1) {
                    tokens.push(Token::new(i, close, TokenKind::Comment));
                    i = close;
                } else {
                    tokens.push(Token::new(i, n, TokenKind::Comment));
                    state.pascal_line_state = PascalLineState::Comment;
                    break;
                }
                continue;
            }
            if ch == '(' && chars.get(i + 1) == Some(&'*') {
                let is_preprocessor = chars.get(i + 2) == Some(&'$');
                if is_preprocessor {
                    if let Some(close) = find_pascal_paren_close(&chars, i + 2) {
                        tokens.push(Token::new(i, close, TokenKind::Preprocessor2));
                        i = close;
                    } else {
                        tokens.push(Token::new(i, n, TokenKind::Preprocessor2));
                        state.pascal_line_state = PascalLineState::Preprocessor2;
                        break;
                    }
                } else if let Some(close) = find_pascal_paren_close(&chars, i + 2) {
                    tokens.push(Token::new(i, close, TokenKind::Comment));
                    i = close;
                } else {
                    tokens.push(Token::new(i, n, TokenKind::Comment));
                    state.pascal_line_state = PascalLineState::Comment2;
                    break;
                }
                continue;
            }
            if ch == '/' && chars.get(i + 1) == Some(&'/') {
                tokens.push(Token::new(i, n, TokenKind::CommentLine));
                break;
            }
            if ch == '\'' {
                if chars.get(i + 1) == Some(&'\'') && chars.get(i + 2) == Some(&'\'') {
                    let mut quote_count = 3usize;
                    while chars.get(i + quote_count) == Some(&'\'') {
                        quote_count += 1;
                    }
                    if quote_count % 2 == 1 && i + quote_count >= n {
                        tokens.push(Token::new(i, i + quote_count, TokenKind::MultiLineString));
                        state.pascal_line_state = PascalLineState::MultiLineString(quote_count);
                        break;
                    }
                }
                let (end, closed) = scan_pascal_string(&chars, i);
                let kind = if closed {
                    TokenKind::String
                } else {
                    TokenKind::StringEol
                };
                tokens.push(Token::new(i, end, kind));
                i = end;
                continue;
            }
            if ch == '#' {
                let mut j = i + 1;
                while j < n && (chars[j].is_ascii_hexdigit() || chars[j] == '$') {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Char));
                i = j;
                continue;
            }
            if ch.is_ascii_digit() && !state.pascal_in_asm {
                let end = scan_pascal_number(&chars, i);
                tokens.push(Token::new(i, end, TokenKind::Number));
                i = end;
                continue;
            }
            if is_pascal_word_start(ch) {
                let start = i;
                let mut j = i + 1;
                while j < n && is_pascal_word_char(chars[j]) {
                    j += 1;
                }
                let word: String = chars[start..j]
                    .iter()
                    .collect::<String>()
                    .to_ascii_lowercase();
                let prev = if start > 0 {
                    Some(chars[start - 1])
                } else {
                    None
                };
                let kind = self.classify_pascal_word(&word, prev, &mut state);
                tokens.push(Token::new(start, j, kind));
                i = j;
                continue;
            }
            if ch == '$' && !state.pascal_in_asm {
                let mut j = i + 1;
                while j < n && chars[j].is_ascii_hexdigit() {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::HexNumber));
                i = j;
                continue;
            }
            if ch == '%'
                && !state.pascal_in_asm
                && let Some(end) = scan_pascal_binary(&chars, i)
            {
                tokens.push(Token::new(i, end, TokenKind::Number));
                i = end;
                continue;
            }
            if is_pascal_operator(ch) && !state.pascal_in_asm {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                if smart && ch == ';' {
                    state.pascal_in_property = false;
                    state.pascal_in_export = false;
                }
                i += 1;
                continue;
            }
            if state.pascal_in_asm {
                let start = i;
                let mut j = i + 1;
                while j < n && !is_pascal_asm_boundary(&chars, j) {
                    j += 1;
                }
                tokens.push(Token::new(start, j, TokenKind::Asm));
                i = j;
                continue;
            }
            i += 1;
        }
        (tokens, state)
    }
}

impl Lexer {
    /// Classify a lowercased Pascal word using upstream `LexPascal`'s
    /// keyword and smart-highlighting rules, updating the carried flags.
    pub(in crate::lexer) fn classify_pascal_word(
        &self,
        word: &str,
        prev: Option<char>,
        state: &mut LexState,
    ) -> TokenKind {
        if self.keywords.contains(word) {
            if state.pascal_in_asm {
                if word == "end" && prev != Some('@') {
                    state.pascal_in_asm = false;
                    TokenKind::Keyword
                } else {
                    TokenKind::Asm
                }
            } else {
                let mut ignore_keyword = false;
                if word == "asm" {
                    state.pascal_in_asm = true;
                } else if self.pascal_smart_highlighting {
                    if word == "property" {
                        state.pascal_in_property = true;
                    } else if word == "exports" {
                        state.pascal_in_export = true;
                    } else {
                        let in_property = state.pascal_in_property;
                        let in_export = state.pascal_in_export;
                        ignore_keyword = (!(in_property || in_export) && word == "index")
                            || (!in_export && word == "name")
                            || (!in_property
                                && matches!(
                                    word,
                                    "read"
                                        | "write"
                                        | "default"
                                        | "nodefault"
                                        | "stored"
                                        | "implements"
                                        | "readonly"
                                        | "writeonly"
                                        | "add"
                                        | "remove"
                                ));
                    }
                }
                if ignore_keyword {
                    TokenKind::Identifier
                } else {
                    TokenKind::Keyword
                }
            }
        } else if state.pascal_in_asm {
            TokenKind::Asm
        } else {
            TokenKind::Identifier
        }
    }
}
