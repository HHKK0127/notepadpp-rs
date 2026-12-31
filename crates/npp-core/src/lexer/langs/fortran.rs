//! fortran language tokenizer.

use crate::lexer::*;

/// Outcome of scanning a Fortran string literal within one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::lexer) enum FortranStringOutcome {
    /// The closing quote was found.
    Closed,
    /// A free-form trailing `&` continues the string on the next line.
    Continued,
    /// The line ended before the closing quote (`STRING EOL`).
    Unterminated,
    /// Fixed-form code ended at column 72 before the closing quote.
    Truncated,
}

/// Whether `ch` is a Fortran blank (`IsABlank` in LexFortran.cxx).
pub(in crate::lexer) fn is_fortran_blank(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\u{0b}')
}

/// Whether `ch` continues a Fortran identifier (upstream terminates on `%`).
pub(in crate::lexer) fn is_fortran_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// Whether `ch` continues a Fortran numeric literal in the upstream
/// `SCE_F_NUMBER` state.
pub(in crate::lexer) fn is_fortran_number_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '%' | '\'' | '"' | '.')
}

/// Whether `ch` is an operator recognised by Lexilla's `isoperator`.
pub(in crate::lexer) fn is_fortran_operator(ch: char) -> bool {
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

/// Whether `chars[start..]` starts with `needle`, ignoring ASCII case.
pub(in crate::lexer) fn fortran_starts_with_ignore_case(
    chars: &[char],
    start: usize,
    needle: &str,
) -> bool {
    let mut index = start;
    for expected in needle.chars() {
        match chars.get(index) {
            Some(actual) if actual.eq_ignore_ascii_case(&expected) => index += 1,
            _ => return false,
        }
    }
    true
}

/// Whether the comment starter at `pos` is an upstream Fortran compiler
/// directive (`!dir$`, `!dec$`, `cdec$`, `!$omp`, …) instead of a comment.
pub(in crate::lexer) fn fortran_preprocessor_at(chars: &[char], pos: usize) -> bool {
    [
        "cdec$", "*dec$", "!dec$", "cdir$", "*dir$", "!dir$", "cms$", "*ms$", "!ms$", "!gcc$",
    ]
    .iter()
    .any(|prefix| fortran_starts_with_ignore_case(chars, pos, prefix))
        || chars.get(pos + 1) == Some(&'$')
}

/// Scan a Fortran string body from `scan_from` up to `limit`.
///
/// `scan_from` is just after the opening quote for a fresh string, or the
/// first content character when resuming a continued string. Returns the
/// token end index and how the string ended.
pub(in crate::lexer) fn scan_fortran_string(
    chars: &[char],
    scan_from: usize,
    quote: char,
    free_form: bool,
    limit: usize,
    line_end: usize,
) -> (usize, FortranStringOutcome) {
    let mut j = scan_from;
    while j < limit {
        let ch = chars[j];
        if free_form && ch == '&' && (j + 1..line_end).all(|index| is_fortran_blank(chars[index])) {
            return (j, FortranStringOutcome::Continued);
        }
        if ch == quote {
            if j + 1 < limit && chars[j + 1] == quote {
                j += 2;
                continue;
            }
            return (j + 1, FortranStringOutcome::Closed);
        }
        j += 1;
    }
    if !free_form && line_end > limit {
        (limit, FortranStringOutcome::Truncated)
    } else {
        (limit, FortranStringOutcome::Unterminated)
    }
}

impl Lexer {
    /// Tokenize one line of Fortran following Lexilla's `LexFortran`.
    ///
    /// The free-form lexer (`fortran`) handles `!` comments, `!dir$` /
    /// `!$omp`-style directive comments, line-start `#` preprocessor lines,
    /// single- and double-quoted strings with doubled-quote escapes, numbers
    /// (including `b'…'` / `o'…'` / `z'…'` literals), dot operators
    /// (`.and.`, `.eq.`, …), case-insensitive keyword lists (`instre1` /
    /// `instre2` / `type1`), statement labels, operators, and `&` line
    /// continuation (including continued string literals). The fixed-form
    /// lexer (`fortran77`) additionally treats column 1 `C`/`c`/`*` lines as
    /// comments, columns 1–5 as labels, column 6 as a continuation marker,
    /// and columns 73+ as comments. The upstream folding pass (`fold`) is not
    /// ported.
    pub(in crate::lexer) fn tokenize_fortran(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        while chars.last().is_some_and(|ch| matches!(*ch, '\r' | '\n')) {
            chars.pop();
        }
        let end = chars.len();
        let mut tokens = Vec::new();
        let free_form = !self.fixed_form;
        if end == 0 {
            // Free-form continuations may span blank and comment lines, so
            // keep the continuation state across a blank line.
            if !free_form {
                state.fortran_continued_line = false;
                state.fortran_string = None;
            }
            return (tokens, state);
        }
        let line_limit = if self.fixed_form { end.min(72) } else { end };
        let mut seen_non_blank = false;
        let mut i = 0usize;
        let mut carry_quote: Option<char> = None;

        if self.fixed_form {
            let old_carry = state.fortran_string.take();
            let mut label_start: Option<usize> = None;
            let prefix_end = end.min(6);
            let mut j = 0usize;
            while j < prefix_end {
                let c = chars[j];
                let comment_starter = (j == 0 && matches!(c, '*' | 'c' | 'C')) || c == '!';
                if comment_starter {
                    if let Some(ls) = label_start.take() {
                        tokens.push(Token::new(ls, j, TokenKind::Label));
                    }
                    let kind = if fortran_preprocessor_at(&chars, j) {
                        TokenKind::Preprocessor
                    } else {
                        TokenKind::Comment
                    };
                    tokens.push(Token::new(j, end, kind));
                    state.fortran_string = None;
                    state.fortran_continued_line = false;
                    return (tokens, state);
                }
                if j < 5 {
                    if c.is_ascii_digit() {
                        if label_start.is_none() {
                            label_start = Some(j);
                        }
                    } else if let Some(ls) = label_start.take() {
                        tokens.push(Token::new(ls, j, TokenKind::Label));
                    }
                    if !matches!(c, ' ' | '\t') {
                        seen_non_blank = true;
                    }
                } else {
                    if let Some(ls) = label_start.take() {
                        tokens.push(Token::new(ls, j, TokenKind::Label));
                    }
                    if !matches!(c, ' ' | '\t') {
                        seen_non_blank = true;
                        tokens.push(Token::new(j, j + 1, TokenKind::Continuation));
                        if c != '0' {
                            carry_quote = old_carry;
                        }
                    }
                }
                j += 1;
            }
            if let Some(ls) = label_start.take() {
                tokens.push(Token::new(ls, prefix_end, TokenKind::Label));
            }
            if end <= 5 {
                state.fortran_string = None;
            }
            i = prefix_end;
        } else {
            let continued = state.fortran_continued_line;
            let old_carry = if continued {
                state.fortran_string.take()
            } else {
                state.fortran_string = None;
                None
            };
            if continued {
                let first = (0..end).find(|&k| !matches!(chars[k], ' ' | '\t'));
                let Some(first) = first else {
                    // A blank line inside a continued statement keeps the
                    // continuation active.
                    state.fortran_continued_line = true;
                    state.fortran_string = old_carry;
                    return (tokens, state);
                };
                if chars[first] == '!' {
                    // Comment lines may appear between continuation lines.
                    let kind = if fortran_preprocessor_at(&chars, first) {
                        TokenKind::Preprocessor
                    } else {
                        TokenKind::Comment
                    };
                    tokens.push(Token::new(first, end, kind));
                    state.fortran_continued_line = true;
                    state.fortran_string = old_carry;
                    return (tokens, state);
                }
                state.fortran_continued_line = false;
                if chars[first] == '&' {
                    tokens.push(Token::new(first, first + 1, TokenKind::Continuation));
                    i = first + 1;
                } else {
                    i = first;
                }
                seen_non_blank = true;
                carry_quote = old_carry;
            }
        }

        // Resume a string carried across a continuation marker.
        if let Some(quote) = carry_quote {
            if i < line_limit {
                let kind = if quote == '"' {
                    TokenKind::String2
                } else {
                    TokenKind::String
                };
                let (scan_end, outcome) =
                    scan_fortran_string(&chars, i, quote, free_form, line_limit, end);
                match outcome {
                    FortranStringOutcome::Closed | FortranStringOutcome::Truncated => {
                        if scan_end > i {
                            tokens.push(Token::new(i, scan_end, kind));
                        }
                        state.fortran_string = None;
                        i = scan_end;
                        seen_non_blank = true;
                    }
                    FortranStringOutcome::Unterminated => {
                        if scan_end > i {
                            tokens.push(Token::new(i, scan_end, TokenKind::StringEol));
                        }
                        state.fortran_string = if self.fixed_form { Some(quote) } else { None };
                        i = scan_end;
                        seen_non_blank = true;
                    }
                    FortranStringOutcome::Continued => {
                        if scan_end > i {
                            tokens.push(Token::new(i, scan_end, kind));
                        }
                        tokens.push(Token::new(scan_end, scan_end + 1, TokenKind::Continuation));
                        state.fortran_string = Some(quote);
                        state.fortran_continued_line = true;
                        return (tokens, state);
                    }
                }
            } else if self.fixed_form {
                state.fortran_string = Some(quote);
            }
        }

        while i < line_limit {
            let ch = chars[i];
            if matches!(ch, ' ' | '\t') {
                i += 1;
                continue;
            }
            if free_form && ch == '&' {
                let mut k = i + 1;
                while k < end && is_fortran_blank(chars[k]) {
                    k += 1;
                }
                if k >= end {
                    tokens.push(Token::new(i, i + 1, TokenKind::Continuation));
                    state.fortran_continued_line = true;
                    state.fortran_string = None;
                    return (tokens, state);
                }
                if chars[k] == '!' {
                    tokens.push(Token::new(i, i + 1, TokenKind::Continuation));
                    let kind = if fortran_preprocessor_at(&chars, k) {
                        TokenKind::Preprocessor
                    } else {
                        TokenKind::Comment
                    };
                    tokens.push(Token::new(k, end, kind));
                    state.fortran_string = None;
                    state.fortran_continued_line = true;
                    return (tokens, state);
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                seen_non_blank = true;
                i += 1;
                continue;
            }
            if ch == '#' && !seen_non_blank {
                tokens.push(Token::new(i, end, TokenKind::Preprocessor));
                state.fortran_string = None;
                return (tokens, state);
            }
            if ch == '!' {
                let kind = if fortran_preprocessor_at(&chars, i) {
                    TokenKind::Preprocessor
                } else {
                    TokenKind::Comment
                };
                tokens.push(Token::new(i, end, kind));
                state.fortran_string = None;
                return (tokens, state);
            }
            if free_form && ch.is_ascii_digit() && !seen_non_blank {
                let mut j = i;
                while j < line_limit && j < i + 5 && chars[j].is_ascii_digit() {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Label));
                seen_non_blank = true;
                i = j;
                continue;
            }
            if ch == '\'' || ch == '"' {
                let quote = ch;
                let kind = if quote == '"' {
                    TokenKind::String2
                } else {
                    TokenKind::String
                };
                let (scan_end, outcome) =
                    scan_fortran_string(&chars, i + 1, quote, free_form, line_limit, end);
                match outcome {
                    FortranStringOutcome::Closed | FortranStringOutcome::Truncated => {
                        tokens.push(Token::new(i, scan_end, kind));
                        state.fortran_string = None;
                        i = scan_end;
                        seen_non_blank = true;
                    }
                    FortranStringOutcome::Unterminated => {
                        tokens.push(Token::new(i, scan_end, TokenKind::StringEol));
                        state.fortran_string = if self.fixed_form { Some(quote) } else { None };
                        i = scan_end;
                        seen_non_blank = true;
                    }
                    FortranStringOutcome::Continued => {
                        if scan_end > i {
                            tokens.push(Token::new(i, scan_end, kind));
                        }
                        tokens.push(Token::new(scan_end, scan_end + 1, TokenKind::Continuation));
                        state.fortran_string = Some(quote);
                        state.fortran_continued_line = true;
                        return (tokens, state);
                    }
                }
                continue;
            }
            let is_bzo_quote = matches!(ch.to_ascii_lowercase(), 'b' | 'o' | 'z')
                && chars
                    .get(i + 1)
                    .is_some_and(|next| matches!(*next, '\'' | '"'));
            let is_number = ch.is_ascii_digit()
                || (ch == '.' && chars.get(i + 1).is_some_and(|next| next.is_ascii_digit()))
                || is_bzo_quote;
            if is_number {
                let mut j = i + 1;
                while j < line_limit && is_fortran_number_char(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Number));
                seen_non_blank = true;
                i = j;
                continue;
            }
            if ch == '.'
                && chars
                    .get(i + 1)
                    .is_some_and(|next| next.is_ascii_alphabetic())
            {
                let mut j = i + 1;
                while j < line_limit && chars[j] != '.' {
                    j += 1;
                }
                let token_end = if j < line_limit { j + 1 } else { line_limit };
                tokens.push(Token::new(i, token_end, TokenKind::Operator2));
                seen_non_blank = true;
                i = token_end;
                continue;
            }
            if ch.is_ascii_alphabetic() {
                let mut j = i + 1;
                while j < line_limit && is_fortran_ident_char(chars[j]) {
                    j += 1;
                }
                let word: String = chars[i..j].iter().map(|c| c.to_ascii_lowercase()).collect();
                let kind = if self.keywords.contains(&word) {
                    TokenKind::Keyword
                } else if self.keywords2.contains(&word) {
                    TokenKind::Keyword2
                } else if self.types.contains(&word) {
                    TokenKind::Type
                } else {
                    TokenKind::Identifier
                };
                tokens.push(Token::new(i, j, kind));
                seen_non_blank = true;
                i = j;
                continue;
            }
            if is_fortran_operator(ch) {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                seen_non_blank = true;
                i += 1;
                continue;
            }
            seen_non_blank = true;
            i += 1;
        }
        if self.fixed_form && end > line_limit {
            let kind = if chars.get(line_limit) == Some(&'!')
                && fortran_preprocessor_at(&chars, line_limit)
            {
                TokenKind::Preprocessor
            } else {
                TokenKind::Comment
            };
            tokens.push(Token::new(line_limit, end, kind));
        }
        state.fortran_continued_line = false;
        (tokens, state)
    }
}
