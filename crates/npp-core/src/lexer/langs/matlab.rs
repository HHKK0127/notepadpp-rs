//! matlab language tokenizer.

use crate::lexer::*;

/// Whether `ch` is whitespace for LexMatlab's `IsASpace` check
/// (space or `\t`..`\r`).
pub(in crate::lexer) fn is_matlab_space(ch: char) -> bool {
    ch == ' ' || ('\t'..='\r').contains(&ch)
}

/// Whether `ch` is a Lexilla operator character usable by LexMatlab.
pub(in crate::lexer) fn is_matlab_operator(ch: char) -> bool {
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

/// Whether `ch` continues a MATLAB numeric literal in LexMatlab's `NUMBER`
/// state (upstream accepts a broad, permissive set of suffix characters).
pub(in crate::lexer) fn matlab_number_continues(ch: char, prev: char) -> bool {
    ch.is_ascii_digit()
        || ch == '.'
        || matches!(
            ch,
            'a'..='f' | 'A'..='F' | 's' | 'S' | 'u' | 'U' | 'i' | 'I' | 'j' | 'J' | '_'
        )
        || ((ch == '+' || ch == '-') && matches!(prev, 'e' | 'E'))
        || (matches!(ch, 'x' | 'X') && prev == '0')
}

/// LexMatlab `CheckKeywordFoldPoint`: fold delta for a MATLAB keyword.
pub(in crate::lexer) fn matlab_keyword_fold_point(word: &str) -> i32 {
    if matches!(
        word,
        "if" | "for"
            | "switch"
            | "while"
            | "try"
            | "do"
            | "parfor"
            | "classdef"
            | "spmd"
            | "arguments"
            | "methods"
            | "properties"
            | "events"
            | "function"
    ) {
        return 1;
    }
    if word.starts_with("end") || word == "until" {
        return -1;
    }
    0
}

/// Whether `ch` starts a MATLAB comment (`%`) or, in Octave mode, `#` too.
pub(in crate::lexer) fn matlab_is_comment_char(ch: char, octave: bool) -> bool {
    ch == '%' || (octave && ch == '#')
}

/// Return the first non-space `%{` / `%}` (or Octave `#{` / `#}`)
/// block-comment marker on `chars`, when it is the first non-space text and
/// only whitespace follows it.
pub(in crate::lexer) fn matlab_comment_marker(
    chars: &[char],
    octave: bool,
) -> Option<(usize, char)> {
    let pos = chars.iter().position(|ch| !is_matlab_space(*ch))?;
    if !matlab_is_comment_char(*chars.get(pos)?, octave) {
        return None;
    }
    let mark = *chars.get(pos + 1)?;
    if !matches!(mark, '{' | '}') {
        return None;
    }
    if !chars[pos + 2..].iter().all(|ch| is_matlab_space(*ch)) {
        return None;
    }
    Some((pos, mark))
}

/// Scan an Octave double-quoted string starting at `start` (just after the
/// opening quote, or at 0 for a line continuing a string). Returns the end
/// index, whether the closing quote was found, and whether an unescaped
/// trailing backslash escapes the line end (continuing on the next line).
pub(in crate::lexer) fn scan_matlab_octave_double_string(
    chars: &[char],
    start: usize,
) -> (usize, bool, bool) {
    let n = chars.len();
    let mut j = start;
    while j < n {
        match chars[j] {
            '\\' => {
                if j + 1 >= n {
                    return (n, false, true);
                }
                j += 2;
            }
            '"' => return (j + 1, true, false),
            _ => j += 1,
        }
    }
    (n, false, false)
}

/// Save the MATLAB sub-lexer state, clearing the class scope when the fold
/// level returned to zero (matching `ColouriseMatlabOctaveDoc`).
pub(in crate::lexer) fn save_matlab_state(
    mut state: LexState,
    comment_depth: u32,
    folding_level: i32,
    allow_end_op: usize,
    expecting_arguments_block: bool,
    in_arguments_scope: bool,
    in_class_scope: bool,
) -> LexState {
    state.matlab_comment_depth = comment_depth;
    state.matlab_fold_level = folding_level;
    state.matlab_allow_end_op = allow_end_op;
    state.matlab_expecting_arguments_block = expecting_arguments_block;
    state.matlab_in_arguments_scope = in_arguments_scope;
    state.matlab_in_class_scope = in_class_scope && folding_level != 0;
    state
}

impl Lexer {
    /// Tokenize one line of MATLAB following Lexilla's `LexMatlab`.
    ///
    /// `%` starts line comments and `%{ ... %}` starts a nested block comment
    /// (the marker must be the first non-space text with only trailing
    /// whitespace). Single-quoted strings use `''` escaping, `'` after a
    /// value is a transpose operator, and double-quoted strings use the
    /// separate `DOUBLE QUOTE STRING` style without avoiding `""` (upstream
    /// treats each `"..."` pair as its own string). `!` (except `!=`) starts a
    /// command line, `...` is a continuation comment (upstream styles the
    /// first `.` as an operator and the remainder as a comment), numbers use
    /// LexMatlab's permissive continuation characters, `end` inside brackets
    /// is coloured as `NUMBER`, and `arguments` / class `properties` /
    /// `methods` / `events` keywords are recognised using the keyword fold
    /// and scope state carried across lines. Block-comment depth and the
    /// related scope flags live in [`LexState`]; unterminated strings stay in
    /// their string style until the line end and do not carry over (upstream
    /// has no error or string-EOL style).
    ///
    /// With `matlab_octave` enabled (Lexilla's `ColouriseOctaveDoc`,
    /// `ismatlab=false`), `#` is also a comment character (including `#{` /
    /// `#}` block markers), `!` is an operator instead of a command start,
    /// double-quoted strings honour backslash escapes and continue across a
    /// line ending in an unescaped trailing backslash, and the `arguments`
    /// block awaiting state is disabled.
    pub(in crate::lexer) fn tokenize_matlab(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        while chars.last().is_some_and(|ch| matches!(*ch, '\r' | '\n')) {
            chars.pop();
        }
        let n = chars.len();
        let octave = self.matlab_octave;
        let mut tokens = Vec::new();
        let mut comment_depth = state.matlab_comment_depth;
        let mut folding_level = state.matlab_fold_level;
        let mut allow_end_op = state.matlab_allow_end_op;
        let mut expecting_arguments_block = state.matlab_expecting_arguments_block;
        let mut in_arguments_scope = state.matlab_in_arguments_scope;
        let mut in_class_scope = state.matlab_in_class_scope;
        let mut octave_string_continued =
            octave && state.matlab_octave_string_continued && comment_depth == 0;
        if octave {
            // Upstream keeps `arguments` block tracking MATLAB-only.
            expecting_arguments_block = false;
            in_arguments_scope = false;
        }
        let mut i = 0usize;
        let mut transpose = false;
        let mut func_declaration_line = false;

        // Continue a nested block comment (`%{ ... %}` / `#{ ... #}`) from a
        // previous line.
        if comment_depth > 0 {
            match matlab_comment_marker(&chars, octave) {
                Some((_, '{')) => {
                    comment_depth += 1;
                    if n > 0 {
                        tokens.push(Token::new(0, n, TokenKind::Comment));
                    }
                }
                Some((pos, '}')) => {
                    comment_depth -= 1;
                    let end = if comment_depth == 0 { pos + 2 } else { n };
                    if end > 0 {
                        tokens.push(Token::new(0, end, TokenKind::Comment));
                    }
                }
                _ => {
                    if n > 0 {
                        tokens.push(Token::new(0, n, TokenKind::Comment));
                    }
                }
            }
            octave_string_continued = false;
            state.matlab_octave_string_continued = octave_string_continued;
            return (
                tokens,
                save_matlab_state(
                    state,
                    comment_depth,
                    folding_level,
                    allow_end_op,
                    expecting_arguments_block,
                    in_arguments_scope,
                    in_class_scope,
                ),
            );
        }

        // Continue an Octave double-quoted string whose previous line ended
        // with a trailing backslash escaping the newline.
        if octave_string_continued {
            let (end, closed, continues) = scan_matlab_octave_double_string(&chars, 0);
            if end > 0 {
                tokens.push(Token::new(0, end, TokenKind::DoubleQuoteString));
            }
            octave_string_continued = continues;
            if !closed {
                state.matlab_octave_string_continued = octave_string_continued;
                return (
                    tokens,
                    save_matlab_state(
                        state,
                        comment_depth,
                        folding_level,
                        allow_end_op,
                        expecting_arguments_block,
                        in_arguments_scope,
                        in_class_scope,
                    ),
                );
            }
            i = end;
        }

        while i < n {
            if folding_level == 0 && in_class_scope {
                in_class_scope = false;
            }
            let ch = chars[i];
            if i > 0 && chars[i - 1] == ';' {
                func_declaration_line = false;
            }
            if matlab_is_comment_char(ch, octave) {
                let first_nonspace = chars[..i].iter().all(|c| is_matlab_space(*c));
                if first_nonspace && matlab_comment_marker(&chars, octave) == Some((i, '{')) {
                    comment_depth = 1;
                }
                tokens.push(Token::new(i, n, TokenKind::Comment));
                break;
            }
            if is_matlab_space(ch) {
                transpose = false;
                i += 1;
                continue;
            }
            if !octave && ch == '!' && chars.get(i + 1) != Some(&'=') {
                tokens.push(Token::new(i, n, TokenKind::Command));
                if expecting_arguments_block && !(func_declaration_line || in_arguments_scope) {
                    expecting_arguments_block = false;
                }
                break;
            }
            if ch == '\'' {
                if transpose {
                    tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    if expecting_arguments_block && !(func_declaration_line || in_arguments_scope) {
                        expecting_arguments_block = false;
                    }
                    i += 1;
                    continue;
                }
                let start = i;
                let mut j = i + 1;
                while j < n {
                    if chars[j] == '\'' {
                        if chars.get(j + 1) == Some(&'\'') {
                            j += 2;
                            continue;
                        }
                        j += 1;
                        break;
                    }
                    j += 1;
                }
                tokens.push(Token::new(start, j, TokenKind::String));
                transpose = false;
                if expecting_arguments_block && !(func_declaration_line || in_arguments_scope) {
                    expecting_arguments_block = false;
                }
                i = j;
                continue;
            }
            if ch == '"' {
                let start = i;
                let (j, closed, continues) = if octave {
                    scan_matlab_octave_double_string(&chars, i + 1)
                } else {
                    let mut j = i + 1;
                    while j < n && chars[j] != '"' {
                        j += 1;
                    }
                    if j < n {
                        j += 1;
                    }
                    (j, true, false)
                };
                tokens.push(Token::new(start, j, TokenKind::DoubleQuoteString));
                if expecting_arguments_block && !(func_declaration_line || in_arguments_scope) {
                    expecting_arguments_block = false;
                }
                octave_string_continued = octave && continues;
                i = j;
                if octave && !closed {
                    break;
                }
                continue;
            }
            if ch.is_ascii_digit()
                || (ch == '.' && chars.get(i + 1).is_some_and(|next| next.is_ascii_digit()))
            {
                let start = i;
                let mut j = i + 1;
                while j < n && matlab_number_continues(chars[j], chars[j - 1]) {
                    j += 1;
                }
                tokens.push(Token::new(start, j, TokenKind::Number));
                transpose = true;
                if expecting_arguments_block && !(func_declaration_line || in_arguments_scope) {
                    expecting_arguments_block = false;
                }
                i = j;
                continue;
            }
            if ch.is_ascii_alphabetic() {
                let start = i;
                let mut j = i + 1;
                while j < n && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                    j += 1;
                }
                let word: String = chars[start..j].iter().collect();
                transpose = false;
                let kind;
                let not_keyword;
                if self.keywords.contains(&word) {
                    if !(func_declaration_line || in_arguments_scope) {
                        expecting_arguments_block = false;
                    }
                    if word == "end" && allow_end_op > 0 {
                        kind = TokenKind::Number;
                        not_keyword = true;
                    } else {
                        if word == "end" {
                            in_arguments_scope = false;
                        }
                        if word == "function" {
                            func_declaration_line = true;
                            expecting_arguments_block = !octave;
                        }
                        if word == "classdef" {
                            in_class_scope = true;
                        }
                        kind = TokenKind::Keyword;
                        not_keyword = false;
                    }
                } else if expecting_arguments_block
                    && !(func_declaration_line || in_arguments_scope)
                    && word == "arguments"
                {
                    in_arguments_scope = true;
                    kind = TokenKind::Keyword;
                    not_keyword = false;
                } else {
                    if !(func_declaration_line || in_arguments_scope) {
                        expecting_arguments_block = false;
                    }
                    if !(in_class_scope
                        && folding_level <= 2
                        && matches!(word.as_str(), "properties" | "methods" | "events"))
                    {
                        kind = TokenKind::Identifier;
                        transpose = true;
                        not_keyword = true;
                    } else {
                        kind = TokenKind::Keyword;
                        not_keyword = false;
                    }
                }
                tokens.push(Token::new(start, j, kind));
                if !not_keyword {
                    folding_level += matlab_keyword_fold_point(&word);
                }
                i = j;
                continue;
            }
            if is_matlab_operator(ch) || ch == '@' || ch == '\\' {
                if ch == '.' {
                    if chars.get(i + 1) == Some(&'\'') {
                        tokens.push(Token::new(i, i + 2, TokenKind::Operator));
                        transpose = true;
                        if expecting_arguments_block
                            && !(func_declaration_line || in_arguments_scope)
                        {
                            expecting_arguments_block = false;
                        }
                        i += 2;
                        continue;
                    }
                    if matches!(chars.get(i + 1).copied(), Some('*' | '/' | '\\' | '^')) {
                        tokens.push(Token::new(i, i + 2, TokenKind::Operator));
                        transpose = false;
                        if expecting_arguments_block
                            && !(func_declaration_line || in_arguments_scope)
                        {
                            expecting_arguments_block = false;
                        }
                        i += 2;
                        continue;
                    }
                    if chars.get(i + 1) == Some(&'.') && chars.get(i + 2) == Some(&'.') {
                        tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                        tokens.push(Token::new(i + 1, n, TokenKind::Comment));
                        if expecting_arguments_block
                            && !(func_declaration_line || in_arguments_scope)
                        {
                            expecting_arguments_block = false;
                        }
                        break;
                    }
                }
                match ch {
                    '(' | '[' | '{' => allow_end_op += 1,
                    ')' | ']' | '}' => allow_end_op = allow_end_op.saturating_sub(1),
                    _ => {}
                }
                transpose = matches!(ch, ')' | ']' | '}');
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                if ch != ';'
                    && expecting_arguments_block
                    && !(func_declaration_line || in_arguments_scope)
                {
                    expecting_arguments_block = false;
                }
                i += 1;
                continue;
            }
            transpose = false;
            i += 1;
        }
        state.matlab_octave_string_continued = octave_string_continued;
        (
            tokens,
            save_matlab_state(
                state,
                comment_depth,
                folding_level,
                allow_end_op,
                expecting_arguments_block,
                in_arguments_scope,
                in_class_scope,
            ),
        )
    }
}
