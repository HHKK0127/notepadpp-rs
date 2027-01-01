//! erlang language tokenizer.

use crate::lexer::*;

pub(in crate::lexer) fn is_erlang_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// Whether `ch` is an operator in Lexilla's `isoperator` set or `\`.
pub(in crate::lexer) fn is_erlang_operator(ch: char) -> bool {
    matches!(
        ch,
        '^' | '&'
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
            | '!'
            | '.'
            | '~'
            | '\\'
    )
}

/// Whether `ch` is a valid digit for an Erlang `base#digits` numeral.
pub(in crate::lexer) fn is_erlang_radix_digit(ch: char, radix: usize) -> bool {
    if !(2..=36).contains(&radix) {
        return false;
    }
    let digit = if ch.is_ascii_digit() {
        ch as usize - '0' as usize
    } else if ch.is_ascii_alphabetic() {
        ch.to_ascii_uppercase() as usize - 'A' as usize + 10
    } else {
        return false;
    };
    digit < radix
}

/// Token kind for a quoted literal in `quote_state`.
pub(in crate::lexer) fn erlang_quote_token_kind(quote_state: ErlangQuoteState) -> TokenKind {
    match quote_state {
        ErlangQuoteState::String => TokenKind::String,
        ErlangQuoteState::Atom => TokenKind::AtomQuoted,
        ErlangQuoteState::NodeName => TokenKind::NodeNameQuoted,
        ErlangQuoteState::Macro => TokenKind::MacroQuoted,
        ErlangQuoteState::Record => TokenKind::RecordQuoted,
    }
}

/// Result of scanning an Erlang quoted literal.
pub(in crate::lexer) enum ErlangQuoteScan {
    /// The scan reached the closing quote or the end of the line.
    Finished {
        end: usize,
        closed: bool,
        state: ErlangQuoteState,
    },
    /// A quoted atom/node name contained a second `@`. Upstream flushes the
    /// characters before that `@` with the current state and resets to
    /// DEFAULT at the `@`, so lexing resumes just after `at`.
    NodeNameSplit { at: usize },
}

/// Scan an Erlang quoted literal starting at `content_start` (just after the
/// opening quote for a fresh literal, or `0` when resuming on a later line).
///
/// A closing quote is escaped only when preceded by an odd number of
/// consecutive backslashes (e.g. `"C:\\"` closes correctly). A quoted atom
/// switches to a quoted node name when it contains `@`; a second `@` in
/// `NODE_NAME_QUOTED` ends the literal early as in `LexErlang`.
pub(in crate::lexer) fn scan_erlang_quoted(
    chars: &[char],
    content_start: usize,
    mut quote_state: ErlangQuoteState,
) -> ErlangQuoteScan {
    let n = chars.len();
    let quote = if quote_state == ErlangQuoteState::String {
        '"'
    } else {
        '\''
    };
    let mut backslashes = 0usize;
    let mut j = content_start;
    while j < n {
        let ch = chars[j];
        if ch == quote && backslashes % 2 == 0 {
            return ErlangQuoteScan::Finished {
                end: j + 1,
                closed: true,
                state: quote_state,
            };
        }
        if ch == '@' {
            if quote_state == ErlangQuoteState::Atom {
                quote_state = ErlangQuoteState::NodeName;
            } else if quote_state == ErlangQuoteState::NodeName {
                return ErlangQuoteScan::NodeNameSplit { at: j };
            }
        }
        if ch == '\\' {
            backslashes += 1;
        } else {
            backslashes = 0;
        }
        j += 1;
    }
    ErlangQuoteScan::Finished {
        end: n,
        closed: false,
        state: quote_state,
    }
}

/// Emit a freshly opened `'...'` atom/node-name literal at `quote_start`.
///
/// `split_kind` is the style upstream's state has leaked into the literal
/// when a second `@` splits it or before it closes (`Error` normally,
/// `ModuleName` right after a module prefix). When it closes on this line it
/// takes its final quoted style (`ATOM QUOTED` / `NODE NAME QUOTED`). Returns
/// the index at which lexing should resume, or `None` when an unterminated
/// literal consumed the rest of the line.
pub(in crate::lexer) fn push_erlang_quoted_atom(
    chars: &[char],
    quote_start: usize,
    split_kind: TokenKind,
    tokens: &mut Vec<Token>,
    state: &mut LexState,
) -> Option<usize> {
    match scan_erlang_quoted(chars, quote_start + 1, ErlangQuoteState::Atom) {
        ErlangQuoteScan::Finished {
            end,
            closed,
            state: effective,
        } => {
            let kind = if closed {
                erlang_quote_token_kind(effective)
            } else {
                split_kind
            };
            tokens.push(Token::new(quote_start, end, kind));
            if closed {
                Some(end)
            } else {
                state.erlang_quote = Some(effective);
                None
            }
        }
        ErlangQuoteScan::NodeNameSplit { at } => {
            if at > quote_start {
                tokens.push(Token::new(quote_start, at, split_kind));
            }
            Some(at + 1)
        }
    }
}

/// Scan an Erlang numeral starting at `start` (a digit or a sign followed by
/// a digit). Supports decimals, floats, exponents and `base#digits` forms.
/// Invalid digits or an incomplete exponent produce a `TokenKind::Error` span
/// ending where normal tokenization resumes.
///
/// The exponent scanner follows upstream's `NUMERAL_EXPONENT`: a `+` / `-`
/// directly before a digit consumes both the sign and that first digit
/// without incrementing `exponent_digits`, so `1e3` and `1e-34` are numbers
/// while `1e-3` remains `UNKNOWN: ERROR` upstream.
pub(in crate::lexer) fn scan_erlang_number(chars: &[char], start: usize) -> (usize, TokenKind) {
    let n = chars.len();
    let mut j = start;
    if matches!(chars[j], '+' | '-') {
        j += 1;
    }
    let mut radix = 0usize;
    while j < n && chars[j].is_ascii_digit() {
        radix = radix
            .saturating_mul(10)
            .saturating_add(chars[j] as usize - '0' as usize);
        j += 1;
    }
    if j < n && chars[j] == '#' {
        if !(2..=36).contains(&radix) {
            return (j, TokenKind::Error);
        }
        let base = radix;
        j += 1;
        let digits_start = j;
        while j < n && is_erlang_radix_digit(chars[j], base) {
            j += 1;
        }
        if j == digits_start {
            return (j, TokenKind::Error);
        }
        if j < n && chars[j].is_ascii_alphanumeric() {
            return (j, TokenKind::Error);
        }
        return (j, TokenKind::Number);
    }
    if j + 1 < n && chars[j] == '.' && chars[j + 1].is_ascii_digit() {
        j += 2;
        while j < n && chars[j].is_ascii_digit() {
            j += 1;
        }
    }
    if j < n && matches!(chars[j], 'e' | 'E') {
        j += 1;
        let mut exponent_digits = 0usize;
        while j < n {
            let ch = chars[j];
            if matches!(ch, '+' | '-') && j + 1 < n && chars[j + 1].is_ascii_digit() {
                // Upstream calls Forward() on the sign and the loop's Forward()
                // skips the following digit without counting it.
                j += 2;
            } else if !ch.is_ascii_digit() {
                return (
                    j,
                    if exponent_digits > 0 {
                        TokenKind::Number
                    } else {
                        TokenKind::Error
                    },
                );
            } else {
                exponent_digits += 1;
                j += 1;
            }
        }
        return (
            j,
            if exponent_digits > 0 {
                TokenKind::Number
            } else {
                TokenKind::Error
            },
        );
    }
    (j, TokenKind::Number)
}

impl Lexer {
    /// Tokenize one line of Erlang following Lexilla's `LexErlang`.
    ///
    /// Handles `%` comments with `%%` function and `%%%` module comment
    /// levels plus `type3`/`type4` documentation keywords, double-quoted
    /// strings, `$` character literals, quoted and unquoted atoms, variables,
    /// macros (`?MACRO`, `?'…'`), records (`#rec`, `#'…'`), node names
    /// (`node@host`), base-prefixed and floating numbers, keywords
    /// (`instre1`/`instre2`), directives/attributes (`-module`, `-define`),
    /// function/module names, and operators. Strings and quoted
    /// atoms/macros/records carry across lines in [`LexState::erlang_quote`];
    /// unterminated single-quoted literals stay `Error` until they close, and
    /// a colon-space `UNKNOWN` carry persists in
    /// [`LexState::erlang_unknown_carry`]. The upstream folding pass is not
    /// ported.
    pub(in crate::lexer) fn tokenize_erlang(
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

        // A colon-space `UNKNOWN` error leaves upstream's lexer state stuck
        // in UNKNOWN for the rest of the colouring range, so following lines
        // stay `UNKNOWN: ERROR` as well.
        if state.erlang_unknown_carry {
            if n > 0 {
                tokens.push(Token::new(0, n, TokenKind::Error));
            }
            return (tokens, state);
        }

        // Continue a quoted literal carried over from the previous line.
        if let Some(quote) = state.erlang_quote.take() {
            match scan_erlang_quoted(&chars, 0, quote) {
                ErlangQuoteScan::Finished {
                    end,
                    closed,
                    state: effective,
                } => {
                    if !closed && quote != ErlangQuoteState::String {
                        // Single-quoted atoms/macros/records stay UNKNOWN
                        // upstream until their closing quote appears.
                        if n > 0 {
                            tokens.push(Token::new(0, n, TokenKind::Error));
                        }
                        state.erlang_quote = Some(effective);
                        return (tokens, state);
                    }
                    if end > 0 {
                        tokens.push(Token::new(0, end, erlang_quote_token_kind(effective)));
                    }
                    if !closed {
                        state.erlang_quote = Some(effective);
                        return (tokens, state);
                    }
                    i = end;
                }
                ErlangQuoteScan::NodeNameSplit { at } => {
                    if at > 0 {
                        tokens.push(Token::new(0, at, TokenKind::Error));
                    }
                    i = at + 1;
                }
            }
        }

        while i < n {
            let ch = chars[i];
            if ch.is_whitespace() {
                i += 1;
                continue;
            }
            if ch == '%' {
                self.emit_erlang_comment(&chars, i, &mut tokens);
                break;
            }
            if ch == '"' {
                let ErlangQuoteScan::Finished {
                    end,
                    closed,
                    state: effective,
                } = scan_erlang_quoted(&chars, i + 1, ErlangQuoteState::String)
                else {
                    unreachable!("strings never split on @");
                };
                tokens.push(Token::new(i, end, erlang_quote_token_kind(effective)));
                if !closed {
                    state.erlang_quote = Some(effective);
                }
                i = end;
                continue;
            }
            if ch == '$' {
                let end = if i + 1 < n {
                    if chars[i + 1] == '\\' && i + 2 < n {
                        i + 3
                    } else {
                        i + 2
                    }
                } else {
                    i + 1
                };
                tokens.push(Token::new(i, end, TokenKind::Char));
                i = end;
                continue;
            }
            if ch == '\'' {
                if let Some(next) =
                    push_erlang_quoted_atom(&chars, i, TokenKind::Error, &mut tokens, &mut state)
                {
                    i = next;
                    continue;
                }
                return (tokens, state);
            }
            if ch == '?' {
                if chars.get(i + 1) == Some(&'\'') {
                    let ErlangQuoteScan::Finished {
                        end,
                        closed,
                        state: effective,
                    } = scan_erlang_quoted(&chars, i + 2, ErlangQuoteState::Macro)
                    else {
                        unreachable!("quoted macros never split on @");
                    };
                    let kind = if closed {
                        erlang_quote_token_kind(effective)
                    } else {
                        TokenKind::Error
                    };
                    tokens.push(Token::new(i, end, kind));
                    if !closed {
                        state.erlang_quote = Some(effective);
                    }
                    i = end;
                    continue;
                }
                if chars.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic()) {
                    let mut j = i + 2;
                    while j < n && is_erlang_word_char(chars[j]) {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Macro));
                    i = j;
                    continue;
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Error));
                i += 1;
                continue;
            }
            if ch == '#' {
                if chars.get(i + 1) == Some(&'\'') {
                    let ErlangQuoteScan::Finished {
                        end,
                        closed,
                        state: effective,
                    } = scan_erlang_quoted(&chars, i + 2, ErlangQuoteState::Record)
                    else {
                        unreachable!("quoted records never split on @");
                    };
                    let kind = if closed {
                        erlang_quote_token_kind(effective)
                    } else {
                        TokenKind::Error
                    };
                    tokens.push(Token::new(i, end, kind));
                    if !closed {
                        state.erlang_quote = Some(effective);
                    }
                    i = end;
                    continue;
                }
                if chars.get(i + 1).is_some_and(|c| c.is_ascii_lowercase()) {
                    let mut j = i + 2;
                    while j < n && is_erlang_word_char(chars[j]) {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Record));
                    i = j;
                    continue;
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Error));
                i += 1;
                continue;
            }
            if ch == '+' || ch == '-' {
                if chars.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
                    let (end, kind) = scan_erlang_number(&chars, i);
                    tokens.push(Token::new(i, end, kind));
                    i = end;
                    continue;
                }
                if ch == '-' {
                    let mut j = i + 1;
                    while j < n && is_erlang_word_char(chars[j]) {
                        j += 1;
                    }
                    let word: String = chars[i..j].iter().collect();
                    if self.types.contains(&word) {
                        tokens.push(Token::new(i, j, TokenKind::Type));
                    } else if self.types2.contains(&word) {
                        tokens.push(Token::new(i, j, TokenKind::Type2));
                    }
                    // Upstream starts a PREPROCESSOR candidate on `-` when
                    // the next character is not a digit and leaves unmatched
                    // candidates (including a standalone `-`) in DEFAULT.
                    i = j;
                    continue;
                }
                // A standalone `+` (not followed by a digit) stays DEFAULT
                // upstream, not an operator.
                i += 1;
                continue;
            }
            if ch.is_ascii_digit() {
                let (end, kind) = scan_erlang_number(&chars, i);
                tokens.push(Token::new(i, end, kind));
                i = end;
                continue;
            }
            if ch.is_ascii_uppercase() || ch == '_' {
                let mut j = i + 1;
                while j < n && is_erlang_word_char(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Variable));
                i = j;
                continue;
            }
            if ch.is_ascii_lowercase() {
                // Reproduce LexErlang's ATOM_UNQUOTED / NODE_NAME_UNQUOTED
                // state machine: `seg_start` is the current unstyled segment,
                // `j` the next character to examine, and `flush_kind` the
                // style left over from `MODULES` when a second `@` ends a
                // node name (normally UNKNOWN/Error).
                let mut seg_start = i;
                let mut j = i + 1;
                let mut in_node = false;
                let mut flush_kind = TokenKind::Error;
                loop {
                    if j >= n {
                        let kind = if in_node {
                            TokenKind::NodeName
                        } else {
                            let word: String = chars[seg_start..n].iter().collect();
                            self.classify_erlang_atom(&word, None)
                        };
                        tokens.push(Token::new(seg_start, n, kind));
                        i = n;
                        break;
                    }
                    let current = chars[j];
                    if in_node {
                        if current == '@' {
                            tokens.push(Token::new(seg_start, j, flush_kind));
                            i = j + 1;
                            break;
                        }
                        if !is_erlang_word_char(current) {
                            tokens.push(Token::new(seg_start, j, TokenKind::NodeName));
                            i = j;
                            break;
                        }
                        j += 1;
                        continue;
                    }
                    if current == '@' {
                        in_node = true;
                        j += 1;
                        continue;
                    }
                    if current == ':' {
                        let next_pos = j + 1;
                        if chars.get(next_pos) == Some(&' ') {
                            // Upstream leaves the state at UNKNOWN and clears
                            // the parse state, so the rest of the line and
                            // every following line stay `UNKNOWN: ERROR`.
                            tokens.push(Token::new(seg_start, n, TokenKind::Error));
                            state.erlang_unknown_carry = true;
                            i = n;
                            break;
                        }
                        let next_char = chars.get(next_pos).copied();
                        if next_char.is_some_and(|c| c.is_ascii_alphanumeric() || c == '\'') {
                            tokens.push(Token::new(seg_start, j + 1, TokenKind::ModuleName));
                            if next_char == Some('\'') {
                                let resumed = push_erlang_quoted_atom(
                                    &chars,
                                    next_pos,
                                    TokenKind::ModuleName,
                                    &mut tokens,
                                    &mut state,
                                );
                                match resumed {
                                    Some(next) => {
                                        i = next;
                                        break;
                                    }
                                    None => return (tokens, state),
                                }
                            }
                            // Upstream's `Forward()` consumes the first
                            // character after the colon without processing
                            // it, but keeps it in the next segment.
                            seg_start = next_pos;
                            flush_kind = TokenKind::ModuleName;
                            j = next_pos + 1;
                            continue;
                        }
                        // Non-space, non-alphanumeric/non-quote followers
                        // (e.g. `foo:@bar`, `foo::bar`) skip the colon and
                        // the following character without ending the atom.
                        j = next_pos + 1;
                        continue;
                    }
                    if !is_erlang_word_char(current) {
                        let word: String = chars[seg_start..j].iter().collect();
                        let kind = self.classify_erlang_atom(&word, chars.get(j).copied());
                        tokens.push(Token::new(seg_start, j, kind));
                        i = j;
                        break;
                    }
                    j += 1;
                }
                continue;
            }
            if is_erlang_operator(ch) {
                let end = if ch == '.'
                    && chars
                        .get(i + 1)
                        .is_some_and(|c| matches!(*c, '*' | '/' | '\\' | '^' | '\''))
                {
                    i + 2
                } else {
                    i + 1
                };
                tokens.push(Token::new(i, end, TokenKind::Operator));
                i = end;
                continue;
            }
            i += 1;
        }
        (tokens, state)
    }
}

impl Lexer {
    /// Classify an unquoted Erlang atom as a reserved word, BIF, function name,
    /// or plain atom. Upstream checks reserved and BIF lists before treating
    /// `(` / `/` as a function-name terminator.
    pub(in crate::lexer) fn classify_erlang_atom(
        &self,
        word: &str,
        next: Option<char>,
    ) -> TokenKind {
        if self.keywords.contains(word) {
            TokenKind::Keyword
        } else if self.keywords2.contains(word) {
            TokenKind::Keyword2
        } else if matches!(next, Some('(' | '/')) {
            TokenKind::FunctionName
        } else {
            TokenKind::Atom
        }
    }
}

impl Lexer {
    /// Emit an Erlang `%` comment token (with `%%` / `%%%` header levels) and
    /// split `type3` (documentation helper) and `type4` (documentation macro)
    /// words inside function/module comments.
    ///
    /// The scan reproduces `LexErlang`'s comment state flow: a doc keyword is
    /// only started when the current character's next character is `@` inside
    /// a `%%` / `%%%` comment, and the `@` position immediately following the
    /// percent run can be skipped by upstream's internal `Forward()` calls.
    /// The terminating non-alphanumeric character of a doc word is likewise
    /// not reconsidered as a doc trigger.
    pub(in crate::lexer) fn emit_erlang_comment(
        &self,
        chars: &[char],
        start: usize,
        tokens: &mut Vec<Token>,
    ) {
        let line = &chars[start..];
        let n = line.len();
        let mut prefix_len = 0usize;
        while prefix_len < n && line[prefix_len] == '%' {
            prefix_len += 1;
        }
        let kind = match prefix_len {
            1 => TokenKind::Comment,
            2 => TokenKind::CommentFunction,
            _ => TokenKind::CommentModule,
        };
        if prefix_len < 2 {
            tokens.push(Token::new(start, chars.len(), kind));
            return;
        }

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum CommentState {
            Function,
            Module,
            Doc,
            DocMacro,
        }

        let mut spans: Vec<(usize, usize, TokenKind)> = Vec::new();
        let mut parse_state = if prefix_len == 2 {
            CommentState::Function
        } else {
            CommentState::Module
        };
        let mut old_parse_state = parse_state;
        let mut doc_start = 0usize;
        // Upstream consumes the first two `%` characters (and a third when
        // promoting to MODULE) with `Forward()` before checking `chNext == '@'`.
        let mut p = if prefix_len == 2 { 2 } else { 3 };
        // `p == n` models the line-end character processed by Lexilla.
        while p <= n {
            let ch = if p < n { line[p] } else { '\n' };
            match parse_state {
                CommentState::Function | CommentState::Module => {
                    if p + 1 < n && line[p + 1] == '@' {
                        old_parse_state = parse_state;
                        parse_state = if ch == '{' {
                            CommentState::DocMacro
                        } else {
                            CommentState::Doc
                        };
                        doc_start = p + 1;
                        // ForwardSetState moves to `@`; the loop's Forward
                        // then continues at `p + 2`.
                        p = doc_start + 1;
                        continue;
                    }
                    if p == n {
                        break;
                    }
                    p += 1;
                }
                CommentState::Doc | CommentState::DocMacro => {
                    if !ch.is_ascii_alphanumeric() {
                        let word: String = line[doc_start..p].iter().collect();
                        if parse_state == CommentState::DocMacro && self.types4.contains(&word) {
                            let mut end = p;
                            while end < n && line[end] != '}' {
                                end += 1;
                            }
                            spans.push((start + doc_start, start + end, TokenKind::Type4));
                            p = end;
                        } else if self.types3.contains(&word) {
                            spans.push((start + doc_start, start + p, TokenKind::Type3));
                        }
                        parse_state = old_parse_state;
                        if p == n {
                            break;
                        }
                        p += 1;
                    } else {
                        p += 1;
                    }
                }
            }
        }

        let mut cursor = start;
        for (span_start, span_end, span_kind) in spans {
            if span_start > cursor {
                tokens.push(Token::new(cursor, span_start, kind));
            }
            if span_end > span_start {
                tokens.push(Token::new(span_start, span_end, span_kind));
            }
            cursor = span_end.max(cursor);
        }
        if cursor < chars.len() {
            tokens.push(Token::new(cursor, chars.len(), kind));
        }
    }
}
