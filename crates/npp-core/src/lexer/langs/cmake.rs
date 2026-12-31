//! cmake language tokenizer.

use crate::lexer::*;

/// Whether `ch` continues a CMake word in LexCmake (`isCmakeChar`).
pub(in crate::lexer) fn is_cmake_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.')
}

/// Whether `word` is a non-empty string of ASCII decimal digits.
pub(in crate::lexer) fn is_cmake_number(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_digit())
}

/// Recognize a CMake bracket comment opener `#[[...]]` / `#[=[...]=]` at
/// `start` and return the delimiter level (`=` count, arbitrary length) and
/// the index just after the opening bracket. A `#` not followed by a valid
/// bracket opener remains a line comment.
pub(in crate::lexer) fn cmake_bracket_comment_open(
    chars: &[char],
    start: usize,
) -> Option<(usize, usize)> {
    if chars.get(start) != Some(&'#') || chars.get(start + 1) != Some(&'[') {
        return None;
    }
    let mut j = start + 2;
    let mut level = 0usize;
    while j < chars.len() && chars[j] == '=' {
        level += 1;
        j += 1;
    }
    if chars.get(j) == Some(&'[') {
        Some((level, j + 1))
    } else {
        None
    }
}

/// Find the closing delimiter of a CMake bracket comment starting at `from`.
/// Returns the index just after the closing delimiter. CMake brackets do not
/// nest: opening delimiters and closing delimiters with a different `=` count
/// are comment content, and the first closing delimiter with the same level
/// ends the comment.
pub(in crate::lexer) fn find_cmake_bracket_close(
    chars: &[char],
    from: usize,
    level: usize,
) -> Option<usize> {
    let mut j = from;
    while j < chars.len() {
        if chars[j] == ']' {
            let mut k = j + 1;
            let mut equals = 0usize;
            while k < chars.len() && chars[k] == '=' {
                equals += 1;
                k += 1;
            }
            if equals == level && chars.get(k) == Some(&']') {
                return Some(k + 1);
            }
        }
        j += 1;
    }
    None
}

/// Scan a `${...}`, `$ENV{...}` / `$NAME{...}`, or `$<...>` reference
/// beginning at `start` (`$`). Returns the index just after the reference.
pub(in crate::lexer) fn scan_cmake_variable(chars: &[char], start: usize) -> Option<usize> {
    if chars.get(start) != Some(&'$') {
        return None;
    }
    match *chars.get(start + 1)? {
        '{' => {
            let end = scan_cmake_braced(chars, start + 2)?;
            (end - start > 3).then_some(end)
        }
        '<' => {
            let end = scan_cmake_genex(chars, start + 2)?;
            (end - start > 3).then_some(end)
        }
        next if next.is_ascii_alphabetic() || next == '_' => {
            let mut j = start + 1;
            while j < chars.len() && is_cmake_word_char(chars[j]) {
                j += 1;
            }
            if chars.get(j) == Some(&'{') {
                let end = scan_cmake_braced(chars, j + 1)?;
                (end > j + 2).then_some(end)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Scan the body of a braced CMake variable up to its matching `}`.
pub(in crate::lexer) fn scan_cmake_braced(chars: &[char], start: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut j = start;
    while j < chars.len() {
        match chars[j] {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                j += 1;
                if depth == 0 {
                    return Some(j);
                }
                continue;
            }
            _ => {}
        }
        j += 1;
    }
    None
}

/// Scan a CMake generator expression `$<...>` body up to its matching `>`.
pub(in crate::lexer) fn scan_cmake_genex(chars: &[char], start: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut j = start;
    while j < chars.len() {
        if chars[j] == '$' && chars.get(j + 1) == Some(&'<') {
            depth += 1;
            j += 2;
            continue;
        }
        if chars[j] == '>' {
            depth -= 1;
            j += 1;
            if depth == 0 {
                return Some(j);
            }
            continue;
        }
        j += 1;
    }
    None
}

/// Scan a CMake quoted string starting at `start` (with `has_opening` true
/// when `start` points at the opening quote, false for a continued line).
/// Returns `(next_index, closed, continues_to_next_line)`. Backslash escapes
/// the next character; `${...}` / `$ENV{...}` / `$<...>` inside the string
/// become `StringVariable` tokens.
pub(in crate::lexer) fn scan_cmake_string(
    chars: &[char],
    start: usize,
    quote: char,
    has_opening: bool,
    tokens: &mut Vec<Token>,
) -> (usize, bool, bool) {
    let n = chars.len();
    let base = match quote {
        '"' => TokenKind::StringD,
        '\'' => TokenKind::StringR,
        _ => TokenKind::StringL,
    };
    let mut segment_start = start;
    let mut j = if has_opening { start + 1 } else { start };
    while j < n {
        let ch = chars[j];
        if ch == '\\' {
            j += if j + 1 < n { 2 } else { 1 };
            continue;
        }
        if ch == quote {
            j += 1;
            if j > segment_start {
                tokens.push(Token::new(segment_start, j, base));
            }
            return (j, true, false);
        }
        if ch == '$'
            && let Some(var_end) = scan_cmake_variable(chars, j)
        {
            if j > segment_start {
                tokens.push(Token::new(segment_start, j, base));
            }
            tokens.push(Token::new(j, var_end, TokenKind::StringVariable));
            j = var_end;
            segment_start = j;
            continue;
        }
        j += 1;
    }
    if segment_start < n {
        tokens.push(Token::new(segment_start, n, base));
    }
    (n, false, cmake_line_continues(chars))
}

/// Whether a line ends with an odd number of backslashes (ignoring trailing
/// spaces/tabs), continuing a CMake quoted string onto the next line.
pub(in crate::lexer) fn cmake_line_continues(chars: &[char]) -> bool {
    let mut end = chars.len();
    while end > 0 && matches!(chars[end - 1], ' ' | '\t') {
        end -= 1;
    }
    let trailing = chars[..end]
        .iter()
        .rev()
        .take_while(|&&ch| ch == '\\')
        .count();
    trailing % 2 == 1
}

impl Lexer {
    /// Tokenize one CMake line following Lexilla's `LexCmake` token classes.
    /// Commands (`instre1`), parameters (`instre2`), user-defined words
    /// (`type1`), control keywords, `${...}` variables, `$ENV{...}`,
    /// generator expressions `$<...>`, numbers, comments, and quoted strings
    /// (with `${...}` interpolation) are highlighted.
    pub(in crate::lexer) fn tokenize_cmake(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.trim_end_matches(['\r', '\n']).chars().collect();
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0usize;

        // Continue a `#` comment whose previous line ended with `\`.
        if state.cmake_comment_continue {
            if n > 0 {
                let continues = chars[n - 1] == '\\';
                let comment_end = if continues { n - 1 } else { n };
                if comment_end > 0 {
                    tokens.push(Token::new(0, comment_end, TokenKind::Comment));
                }
                state.cmake_comment_continue = continues;
            } else {
                state.cmake_comment_continue = false;
            }
            return (tokens, state);
        }

        // Continue a bracket comment `#[[ ... ]]` / `#[=[ ... ]=]`.
        if let Some(level) = state.cmake_bracket_comment {
            match find_cmake_bracket_close(&chars, 0, level) {
                Some(close_end) => {
                    tokens.push(Token::new(0, close_end, TokenKind::Comment));
                    state.cmake_bracket_comment = None;
                    i = close_end;
                }
                None => {
                    if n > 0 {
                        tokens.push(Token::new(0, n, TokenKind::Comment));
                    }
                    return (tokens, state);
                }
            }
        }

        // Continue a quoted string from the previous line (backslash line
        // continuation).
        if let Some(quote) = state.in_string {
            if matches!(quote, '"' | '\'' | '`') {
                let (next, closed, continued) =
                    scan_cmake_string(&chars, 0, quote, false, &mut tokens);
                i = next;
                state.in_string = if closed || !continued {
                    None
                } else {
                    Some(quote)
                };
                if state.in_string.is_some() {
                    return (tokens, state);
                }
            } else {
                state.in_string = None;
            }
        }

        while i < n {
            let c = chars[i];
            if c.is_whitespace() {
                i += 1;
                continue;
            }
            if c == '#' {
                if let Some((level, content_start)) = cmake_bracket_comment_open(&chars, i) {
                    match find_cmake_bracket_close(&chars, content_start, level) {
                        Some(close_end) => {
                            tokens.push(Token::new(i, close_end, TokenKind::Comment));
                            i = close_end;
                        }
                        None => {
                            tokens.push(Token::new(i, n, TokenKind::Comment));
                            state.cmake_bracket_comment = Some(level);
                            return (tokens, state);
                        }
                    }
                } else {
                    let continues = chars[n - 1] == '\\';
                    let comment_end = if continues { n - 1 } else { n };
                    if comment_end > i {
                        tokens.push(Token::new(i, comment_end, TokenKind::Comment));
                    }
                    state.cmake_comment_continue = continues;
                    return (tokens, state);
                }
                continue;
            }
            if matches!(c, '"' | '\'' | '`') {
                let (next, closed, continued) = scan_cmake_string(&chars, i, c, true, &mut tokens);
                i = next;
                if !closed {
                    if continued {
                        state.in_string = Some(c);
                        return (tokens, state);
                    }
                    state.in_string = None;
                }
                continue;
            }
            if c == '$' {
                if let Some(var_end) = scan_cmake_variable(&chars, i) {
                    tokens.push(Token::new(i, var_end, TokenKind::Variable));
                    i = var_end;
                } else {
                    // Leave an unclosed `$...` reference unclassified until the
                    // next whitespace or syntactic token start, so words inside
                    // it (for example `${STATUS)`) are not classified on their
                    // own.
                    let mut j = i + 1;
                    while j < n
                        && !chars[j].is_whitespace()
                        && !matches!(chars[j], '"' | '\'' | '`' | '#')
                    {
                        j += 1;
                    }
                    i = j;
                }
                continue;
            }
            if is_cmake_word_char(c) {
                let start = i;
                i += 1;
                while i < n && is_cmake_word_char(chars[i]) {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                if let Some(kind) = self.classify_cmake_word(&word) {
                    tokens.push(Token::new(start, i, kind));
                }
                continue;
            }
            i += 1;
        }
        (tokens, state)
    }
}

impl Lexer {
    /// Classify one CMake word using the same precedence as
    /// `classifyWordCmake`: control words, commands, parameters, user-defined
    /// words, then plain decimal integers.
    pub(in crate::lexer) fn classify_cmake_word(&self, word: &str) -> Option<TokenKind> {
        if word.eq_ignore_ascii_case("macro") || word.eq_ignore_ascii_case("endmacro") {
            return Some(TokenKind::MacroDef);
        }
        if word.eq_ignore_ascii_case("if")
            || word.eq_ignore_ascii_case("endif")
            || word.eq_ignore_ascii_case("elseif")
            || word.eq_ignore_ascii_case("else")
        {
            return Some(TokenKind::IfDef);
        }
        if word.eq_ignore_ascii_case("while") || word.eq_ignore_ascii_case("endwhile") {
            return Some(TokenKind::WhileDef);
        }
        if word.eq_ignore_ascii_case("foreach") || word.eq_ignore_ascii_case("endforeach") {
            return Some(TokenKind::ForeachDef);
        }
        if self.keywords.contains(&word.to_ascii_lowercase()) {
            return Some(TokenKind::Command);
        }
        if self.keywords2.contains(word) {
            return Some(TokenKind::Parameter);
        }
        if self.types.contains(word) {
            return Some(TokenKind::UserDefined);
        }
        if is_cmake_number(word) {
            return Some(TokenKind::Number);
        }
        None
    }
}
