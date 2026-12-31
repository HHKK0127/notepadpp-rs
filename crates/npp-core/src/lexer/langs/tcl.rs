//! tcl language tokenizer.

use crate::lexer::*;

/// Whether `ch` continues an Erlang word (upstream `IsAWordChar`).
/// Whether `ch` starts a Tcl word (`LexTCL::IsAWordStart`).
pub(in crate::lexer) fn is_tcl_word_start(ch: char) -> bool {
    ch as u32 >= 0x80 || ch == ':' || ch == '_' || ch.is_ascii_alphabetic()
}

/// Whether `ch` continues a Tcl word (`LexTCL::IsAWordChar`).
pub(in crate::lexer) fn is_tcl_word_char(ch: char) -> bool {
    ch as u32 >= 0x80 || ch.is_ascii_alphanumeric() || matches!(ch, '_' | ':' | '.')
}

/// Whether `ch` continues a Tcl number (`LexTCL::IsANumberChar`).
pub(in crate::lexer) fn is_tcl_number_char(ch: char) -> bool {
    ch.is_ascii_hexdigit() || matches!(ch, '.' | '-' | '+')
}

/// Whether `ch` is whitespace for Tcl's `visibleChars` / `expected` tracking.
pub(in crate::lexer) fn is_tcl_space(ch: char) -> bool {
    ch.is_whitespace()
}

/// Whether `ch` is a Scintilla `isoperator` character (excludes quotes,
/// `#`, `$`, `'`, `@`, `\`, `_` and backticks).
pub(in crate::lexer) fn is_tcl_operator(ch: char) -> bool {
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

/// Whether the line ends with an odd number of backslashes (LexTCL skips
/// escaped pairs when tracking comment continuation).
pub(in crate::lexer) fn tcl_ends_with_odd_backslash(chars: &[char]) -> bool {
    let mut count = 0usize;
    for &ch in chars.iter().rev() {
        if ch != '\\' {
            break;
        }
        count += 1;
    }
    count % 2 == 1
}

/// Outcome of scanning a Tcl comment run on one line.
pub(in crate::lexer) enum TclCommentScan {
    /// The comment stayed active through the rest of the line.
    EndLine {
        /// Whether the line ends with an odd number of backslashes, so the
        /// comment continues on the next line (`LS_OPEN_COMMENT`).
        continues: bool,
    },
    /// LexTCL's prevSlash branch switched to NUMBER on `\#<number char>`:
    /// comment and number tokens were emitted and normal lexing resumes at
    /// the first character after the numeric run.
    Resumed {
        /// Resume index on the same line.
        index: usize,
    },
}

/// Scan a Tcl comment starting at `start` with the given comment token kind.
///
/// Mirrors LexTCL's `prevSlash` handling inside comment states: the backslash
/// and following `#` stay styled as the comment, the number character after
/// `#` and the rest of the numeric run become `NUMBER`, and normal lexing
/// resumes after the run (the error/identifier state is no longer a comment).
pub(in crate::lexer) fn scan_tcl_comment_line(
    chars: &[char],
    start: usize,
    kind: TokenKind,
    tokens: &mut Vec<Token>,
) -> TclCommentScan {
    let n = chars.len();
    let mut prev_slash = false;
    let mut j = start;
    while j < n {
        let ch = chars[j];
        if prev_slash {
            prev_slash = false;
            if ch == '#' && chars.get(j + 1).is_some_and(|&c| is_tcl_number_char(c)) {
                let number_start = j + 1;
                let mut end = number_start;
                while end < n && is_tcl_number_char(chars[end]) {
                    end += 1;
                }
                tokens.push(Token::new(start, number_start, kind));
                tokens.push(Token::new(number_start, end, TokenKind::Number));
                return TclCommentScan::Resumed { index: end };
            }
            j += 1;
            continue;
        }
        prev_slash = ch == '\\';
        j += 1;
    }
    tokens.push(Token::new(start, n, kind));
    TclCommentScan::EndLine {
        continues: tcl_ends_with_odd_backslash(chars),
    }
}

/// Outcome of scanning one line in Tcl `SUBSTITUTION` state.
pub(in crate::lexer) enum TclSubstitutionOutcome {
    /// Continue normal lexing at this character index on the same line.
    Next(usize),
    /// LexTCL's `(` handler skipped the line-end character, so the
    /// substitution state and `subParen` carry to the next line.
    CarryLine,
}

/// Scan a Tcl `$var` / `$arr(idx)` substitution in `SUBSTITUTION` state.
///
/// `run_start` is the start of the current substitution token run and
/// `scan_from` is the next character to interpret; both may be zero when a
/// carried substitution continues at the start of a line. Operators inside
/// `$arr(...)` split the substitution run, and a non-word character ends the
/// substitution and is left for normal lexing. The `(` case mirrors
/// LexTCL's `ForwardSetState` followed by the loop's `Forward`, which skips
/// the character after `(` (styled `SUBSTITUTION` without being interpreted)
/// and, when `(` ends the line, skips the line-end handling as well.
pub(in crate::lexer) fn scan_tcl_substitution(
    chars: &[char],
    mut run_start: usize,
    mut j: usize,
    mut sub_paren: bool,
    tokens: &mut Vec<Token>,
) -> TclSubstitutionOutcome {
    let n = chars.len();
    let flush = |tokens: &mut Vec<Token>, run_start: usize, end: usize| {
        if end > run_start {
            tokens.push(Token::new(run_start, end, TokenKind::Substitution));
        }
    };
    while j < n {
        let ch = chars[j];
        if is_tcl_word_char(ch) || ch == '$' {
            j += 1;
            continue;
        }
        match ch {
            '(' => {
                flush(tokens, run_start, j);
                tokens.push(Token::new(j, j + 1, TokenKind::Operator));
                sub_paren = true;
                let skipped = j + 1;
                if skipped >= n {
                    return TclSubstitutionOutcome::CarryLine;
                }
                run_start = skipped;
                j = skipped + 1;
            }
            ')' => {
                flush(tokens, run_start, j);
                tokens.push(Token::new(j, j + 1, TokenKind::Operator));
                return TclSubstitutionOutcome::Next(j + 1);
            }
            ',' => {
                flush(tokens, run_start, j);
                tokens.push(Token::new(j, j + 1, TokenKind::Operator));
                if sub_paren {
                    let next = j + 1;
                    if next >= n {
                        return TclSubstitutionOutcome::Next(n);
                    }
                    run_start = next;
                    j = next;
                } else {
                    return TclSubstitutionOutcome::Next(j + 1);
                }
            }
            _ => {
                flush(tokens, run_start, j);
                return TclSubstitutionOutcome::Next(j);
            }
        }
    }
    flush(tokens, run_start, n);
    TclSubstitutionOutcome::Next(n)
}

impl Lexer {
    /// Tokenize one line of Tcl following Lexilla's `LexTCL` line state.
    ///
    /// Handles `#` comments (`COMMENT` / `COMMENT LINE` / `COMMENT BOX` /
    /// `BLOCK COMMENT`), command-position keywords (`instre1`, `instre2`,
    /// `type1`, `type2`, `{expand}` from `type3`, and `type4`..`type7`),
    /// `"..."` strings (`IN QUOTE`), brace and bracket operators, `$var` /
    /// `$arr(idx)` substitutions, `${...}` sub-braces, numbers, `-modifier`
    /// tokens, operators and backslash escapes. The upstream line-state
    /// behaviours (continued comments, open double quotes, comment boxes,
    /// `${...}` braces and the expected-command flag) carry across lines,
    /// as does a substitution whose `(` handler skipped the line end;
    /// brace nesting is used for style only (upstream folding is not ported).
    pub(in crate::lexer) fn tokenize_tcl(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Mode {
            Normal,
            Quote,
            SubBrace,
        }

        let mut chars: Vec<char> = line.chars().collect();
        while chars.last().is_some_and(|ch| matches!(*ch, '\r' | '\n')) {
            chars.pop();
        }
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut line_state = state.tcl_line_state;
        let mut sub_brace = state.tcl_sub_brace;
        let mut expected = state.tcl_command_expected;
        let in_substitution = state.tcl_in_substitution;
        let sub_paren = state.tcl_sub_paren;

        // A comment line continued with a trailing backslash stays COMMENT LINE.
        // Comment boxes continue only on lines starting with `#` or ` #`.
        // Both start in a comment state, but LexTCL's prevSlash branch can
        // switch the rest of the line to NUMBER and normal lexing.
        let mut initial_comment: Option<TokenKind> = None;
        if line_state == TclLineState::OpenComment {
            if n > 0 {
                initial_comment = Some(TokenKind::CommentLine);
            } else {
                line_state = TclLineState::Default;
                state.tcl_line_state = line_state;
                state.tcl_sub_brace = sub_brace;
                state.tcl_command_expected = expected;
                state.tcl_in_substitution = false;
                state.tcl_sub_paren = false;
                return (tokens, state);
            }
        }
        if initial_comment.is_none()
            && line_state == TclLineState::CommentBox
            && n > 0
            && (chars[0] == '#' || (chars[0] == ' ' && chars.get(1) == Some(&'#')))
        {
            initial_comment = Some(TokenKind::CommentBox);
        }

        if initial_comment.is_none() && n == 0 {
            match line_state {
                TclLineState::CommentBox => {
                    line_state = TclLineState::Default;
                    expected = true;
                }
                TclLineState::Default if !sub_brace => {
                    expected = true;
                }
                _ => {}
            }
            state.tcl_line_state = line_state;
            state.tcl_sub_brace = sub_brace;
            state.tcl_command_expected = expected;
            state.tcl_in_substitution = false;
            state.tcl_sub_paren = false;
            return (tokens, state);
        }

        let mut mode = if sub_brace {
            Mode::SubBrace
        } else if line_state == TclLineState::OpenDoubleQuote {
            Mode::Quote
        } else {
            Mode::Normal
        };
        let mut visible_chars = false;
        let mut quote_run_start = 0usize;
        let mut comment_kind: Option<TokenKind> = None;
        let mut carry_substitution = false;
        let mut reset_expected_on_start = mode == Mode::Normal;
        let mut i = 0usize;

        if let Some(kind) = initial_comment {
            match scan_tcl_comment_line(&chars, 0, kind, &mut tokens) {
                TclCommentScan::EndLine { continues } => {
                    line_state = if continues {
                        TclLineState::OpenComment
                    } else if kind == TokenKind::CommentBox {
                        TclLineState::CommentBox
                    } else {
                        TclLineState::Default
                    };
                    state.tcl_line_state = line_state;
                    state.tcl_sub_brace = sub_brace;
                    state.tcl_command_expected = expected;
                    state.tcl_in_substitution = false;
                    state.tcl_sub_paren = false;
                    return (tokens, state);
                }
                TclCommentScan::Resumed { index } => {
                    visible_chars = true;
                    reset_expected_on_start = false;
                    i = index;
                }
            }
        }

        if mode == Mode::Normal && in_substitution {
            // LexTCL's `(` handler forwards twice, so when `(` ends a line
            // the line-end update is skipped and SUBSTITUTION plus subParen
            // carry into the next line. Word characters and other non-word
            // characters fall through to the normal line-start reset; `$`,
            // `(`, `)` and `,` are handled by the SUBSTITUTION branch before
            // that reset.
            if matches!(chars[0], '$' | '(' | ')' | ',') {
                visible_chars = true;
                reset_expected_on_start = false;
                match scan_tcl_substitution(&chars, 0, 0, sub_paren, &mut tokens) {
                    TclSubstitutionOutcome::Next(next) => {
                        i = next;
                    }
                    TclSubstitutionOutcome::CarryLine => {
                        carry_substitution = true;
                        i = n;
                    }
                }
            }
        }
        if mode == Mode::Normal && reset_expected_on_start {
            expected = is_tcl_word_start(chars[0]) || is_tcl_space(chars[0]);
        }

        while i < n {
            match mode {
                Mode::SubBrace => {
                    if let Some(offset) = chars[i..].iter().position(|&ch| ch == '}') {
                        let close = i + offset;
                        if close > i {
                            tokens.push(Token::new(i, close, TokenKind::SubBrace));
                        }
                        tokens.push(Token::new(close, close + 1, TokenKind::Operator));
                        sub_brace = false;
                        i = close + 1;
                        mode = Mode::Normal;
                    } else {
                        tokens.push(Token::new(i, n, TokenKind::SubBrace));
                        i = n;
                    }
                }
                Mode::Quote => {
                    let mut j = i;
                    let mut closed = false;
                    while j < n {
                        let ch = chars[j];
                        if ch == '\\' {
                            if chars.get(j + 1) == Some(&'#')
                                && chars.get(j + 2).is_some_and(|&c| is_tcl_number_char(c))
                            {
                                // LexTCL's prevSlash branch runs before the
                                // quote state switch: an escaped `#` followed
                                // by a number character switches to NUMBER
                                // and ends the quote run.
                                let quote_end = j + 2;
                                if quote_end > quote_run_start {
                                    tokens.push(Token::new(
                                        quote_run_start,
                                        quote_end,
                                        TokenKind::InQuote,
                                    ));
                                }
                                let start = quote_end;
                                let mut k = start + 1;
                                while k < n && is_tcl_number_char(chars[k]) {
                                    k += 1;
                                }
                                tokens.push(Token::new(start, k, TokenKind::Number));
                                visible_chars = true;
                                i = k;
                                quote_run_start = k;
                                mode = Mode::Normal;
                                closed = true;
                                break;
                            }
                            j += if j + 1 < n { 2 } else { 1 };
                            continue;
                        }
                        if ch == '"' {
                            j += 1;
                            if j > quote_run_start {
                                tokens.push(Token::new(quote_run_start, j, TokenKind::InQuote));
                            }
                            quote_run_start = j;
                            visible_chars = true;
                            i = j;
                            mode = Mode::Normal;
                            closed = true;
                            break;
                        }
                        if matches!(ch, '[' | ']' | '$') {
                            if j > quote_run_start {
                                tokens.push(Token::new(quote_run_start, j, TokenKind::InQuote));
                            }
                            tokens.push(Token::new(j, j + 1, TokenKind::Operator));
                            expected = ch == '[';
                            j += 1;
                            quote_run_start = j;
                            i = j;
                            break;
                        }
                        j += 1;
                    }
                    if !closed && j >= n {
                        if n > quote_run_start {
                            tokens.push(Token::new(quote_run_start, n, TokenKind::InQuote));
                        }
                        quote_run_start = n;
                        i = n;
                    }
                }
                Mode::Normal => {
                    let ch = chars[i];
                    if is_tcl_space(ch) {
                        i += 1;
                        continue;
                    }
                    expected = expected && (is_tcl_word_start(ch) || ch == '#');

                    if ch == '\\' {
                        visible_chars = true;
                        if chars.get(i + 1) == Some(&'#')
                            && chars.get(i + 2).is_some_and(|&c| is_tcl_number_char(c))
                        {
                            // LexTCL's prevSlash branch switches to NUMBER
                            // when an escaped `#` is followed by a number char.
                            let start = i + 2;
                            let mut j = start + 1;
                            while j < n && is_tcl_number_char(chars[j]) {
                                j += 1;
                            }
                            tokens.push(Token::new(start, j, TokenKind::Number));
                            i = j;
                        } else {
                            i += if i + 1 < n { 2 } else { 1 };
                        }
                        continue;
                    }
                    if ch == '#' {
                        if !visible_chars {
                            let kind = if chars.get(i + 1) == Some(&'~') {
                                TokenKind::CommentBlock
                            } else if i == 0 && matches!(chars.get(i + 1), Some('#' | '-')) {
                                TokenKind::CommentBox
                            } else {
                                TokenKind::CommentLine
                            };
                            match scan_tcl_comment_line(&chars, i, kind, &mut tokens) {
                                TclCommentScan::EndLine { .. } => {
                                    comment_kind = Some(kind);
                                    break;
                                }
                                TclCommentScan::Resumed { index } => {
                                    visible_chars = true;
                                    i = index;
                                    continue;
                                }
                            }
                        }
                        if expected {
                            match scan_tcl_comment_line(&chars, i, TokenKind::Comment, &mut tokens)
                            {
                                TclCommentScan::EndLine { .. } => {
                                    comment_kind = Some(TokenKind::Comment);
                                    break;
                                }
                                TclCommentScan::Resumed { index } => {
                                    visible_chars = true;
                                    i = index;
                                    continue;
                                }
                            }
                        }
                        let prev_ok =
                            i > 0 && (is_tcl_space(chars[i - 1]) || is_tcl_operator(chars[i - 1]));
                        if prev_ok && chars.get(i + 1).is_some_and(|c| c.is_ascii_hexdigit()) {
                            let start = i;
                            let mut j = i + 1;
                            while j < n && is_tcl_number_char(chars[j]) {
                                j += 1;
                            }
                            tokens.push(Token::new(start, j, TokenKind::Number));
                            visible_chars = true;
                            i = j;
                            continue;
                        }
                        visible_chars = true;
                        i += 1;
                        continue;
                    }
                    if ch == '"' {
                        visible_chars = true;
                        mode = Mode::Quote;
                        quote_run_start = i;
                        i += 1;
                        continue;
                    }
                    if ch == '$' {
                        visible_chars = true;
                        if chars.get(i + 1) == Some(&'{') {
                            tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                            tokens.push(Token::new(i + 1, i + 2, TokenKind::Operator));
                            sub_brace = true;
                            i += 2;
                            mode = Mode::SubBrace;
                            // LexTCL's `$` handler forwards to the character
                            // after `{` and the loop's Forward skips it before
                            // the subBrace branch runs, so a `}` right after
                            // `${` is styled SUB BRACE and does not close the
                            // substitution.
                            if i < n && chars[i] == '}' {
                                if let Some(offset) =
                                    chars[i + 1..].iter().position(|&ch| ch == '}')
                                {
                                    let close = i + 1 + offset;
                                    tokens.push(Token::new(i, close, TokenKind::SubBrace));
                                    tokens.push(Token::new(close, close + 1, TokenKind::Operator));
                                    sub_brace = false;
                                    i = close + 1;
                                    mode = Mode::Normal;
                                } else {
                                    tokens.push(Token::new(i, n, TokenKind::SubBrace));
                                    i = n;
                                }
                            }
                        } else {
                            match scan_tcl_substitution(&chars, i, i + 1, false, &mut tokens) {
                                TclSubstitutionOutcome::Next(next) => i = next,
                                TclSubstitutionOutcome::CarryLine => {
                                    carry_substitution = true;
                                    i = n;
                                }
                            }
                        }
                        continue;
                    }
                    if matches!(ch, '{' | '}' | '[' | ']' | '(' | ')') {
                        visible_chars = true;
                        tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                        if matches!(ch, '{' | '}' | '[') {
                            expected = true;
                        }
                        i += 1;
                        continue;
                    }
                    if ch == ';' {
                        visible_chars = true;
                        expected = true;
                        i += 1;
                        continue;
                    }
                    if ch == '-' {
                        visible_chars = true;
                        if chars.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
                            let start = i;
                            let mut j = i + 1;
                            while j < n && is_tcl_number_char(chars[j]) {
                                j += 1;
                            }
                            tokens.push(Token::new(start, j, TokenKind::Number));
                            i = j;
                        } else {
                            let start = i;
                            let mut j = i + 1;
                            while j < n && is_tcl_word_char(chars[j]) {
                                j += 1;
                            }
                            tokens.push(Token::new(start, j, TokenKind::Modifier));
                            i = j;
                        }
                        continue;
                    }
                    if ch.is_ascii_digit() && (i == 0 || !is_tcl_word_char(chars[i - 1])) {
                        visible_chars = true;
                        let start = i;
                        let mut j = i + 1;
                        while j < n && is_tcl_number_char(chars[j]) {
                            j += 1;
                        }
                        tokens.push(Token::new(start, j, TokenKind::Number));
                        i = j;
                        continue;
                    }
                    if is_tcl_word_start(ch) {
                        visible_chars = true;
                        let start = i;
                        let mut j = i + 1;
                        while j < n && is_tcl_word_char(chars[j]) {
                            j += 1;
                        }
                        let word: String = chars[start..j].iter().collect();
                        let prev = if start > 0 {
                            Some(chars[start - 1])
                        } else {
                            None
                        };
                        let next = chars.get(j).copied();
                        let kind = if expected {
                            self.classify_tcl_word(&word, prev, next)
                                .unwrap_or(TokenKind::Identifier)
                        } else {
                            TokenKind::Identifier
                        };
                        expected = false;
                        tokens.push(Token::new(start, j, kind));
                        i = j;
                        continue;
                    }
                    visible_chars = true;
                    if is_tcl_operator(ch) {
                        tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    }
                    i += 1;
                }
            }
        }

        if mode == Mode::Quote && quote_run_start < n {
            tokens.push(Token::new(quote_run_start, n, TokenKind::InQuote));
        }

        let next_line_state = if mode == Mode::Quote {
            TclLineState::OpenDoubleQuote
        } else if let Some(kind) = comment_kind {
            if tcl_ends_with_odd_backslash(&chars) {
                TclLineState::OpenComment
            } else if kind == TokenKind::CommentBox {
                TclLineState::CommentBox
            } else {
                TclLineState::Default
            }
        } else {
            TclLineState::Default
        };
        state.tcl_line_state = next_line_state;
        state.tcl_sub_brace = sub_brace;
        state.tcl_command_expected = expected;
        state.tcl_in_substitution = carry_substitution;
        state.tcl_sub_paren = carry_substitution;
        (tokens, state)
    }
}

impl Lexer {
    /// Map a Tcl word at command position to its keyword token kind.
    ///
    /// Leading `:` characters are ignored for the lookup (like `::set`), and
    /// `type4`..`type7` user keywords override the earlier classes just as in
    /// `LexTCL`.
    pub(in crate::lexer) fn classify_tcl_word(
        &self,
        word: &str,
        prev: Option<char>,
        next: Option<char>,
    ) -> Option<TokenKind> {
        let trimmed = word.trim_start_matches(':');
        let mut kind = if self.keywords.contains(trimmed) {
            Some(TokenKind::Keyword)
        } else if self.keywords2.contains(trimmed) {
            Some(TokenKind::Keyword2)
        } else if self.types.contains(trimmed) {
            Some(TokenKind::Type)
        } else if self.types2.contains(trimmed) {
            Some(TokenKind::Type2)
        } else if prev == Some('{') && next == Some('}') && self.types3.contains(trimmed) {
            Some(TokenKind::Type3)
        } else {
            None
        };
        if self.types4.contains(trimmed) {
            kind = Some(TokenKind::Type4);
        } else if self.types5.contains(trimmed) {
            kind = Some(TokenKind::Type5);
        } else if self.types6.contains(trimmed) {
            kind = Some(TokenKind::Type6);
        } else if self.types7.contains(trimmed) {
            kind = Some(TokenKind::Type7);
        }
        kind
    }
}
