//! batch language tokenizer.

use crate::lexer::*;

/// Batch operator characters (LexBatch `IsBOperator`).
pub(in crate::lexer) fn is_batch_operator(ch: char) -> bool {
    matches!(
        ch,
        '=' | '+' | '>' | '<' | '|' | '?' | '*' | '&' | '(' | ')'
    )
}

/// Batch separator characters (LexBatch `IsBSeparator`).
pub(in crate::lexer) fn is_batch_separator(ch: char) -> bool {
    matches!(ch, '\\' | '.' | ';' | '"' | '\'' | '/')
}

/// Batch operator or separator characters (LexBatch `IsBPunctuation`).
pub(in crate::lexer) fn is_batch_punctuation(ch: char) -> bool {
    is_batch_operator(ch) || is_batch_separator(ch)
}

/// Characters that terminate a batch word (LexBatch `IsBEndWord`).
pub(in crate::lexer) fn is_batch_end_word(ch: char) -> bool {
    is_batch_punctuation(ch) || matches!(ch, '%' | '!')
}

/// Length of the next word up to a batch word terminator.
pub(in crate::lexer) fn batch_word_length(word: &[char]) -> usize {
    word.iter()
        .position(|&ch| is_batch_end_word(ch))
        .unwrap_or(word.len())
}

pub(in crate::lexer) fn is_batch_letter(ch: Option<char>) -> bool {
    ch.is_some_and(|ch| ch.is_ascii_alphabetic())
}

/// Whether the character at `pos` is escaped by an odd run of `^` before it.
pub(in crate::lexer) fn batch_is_escaped(line: &[char], pos: usize) -> bool {
    let mut i = pos;
    let mut escaped = false;
    while i > 0 {
        i -= 1;
        if line[i] == '^' {
            escaped = !escaped;
        } else {
            break;
        }
    }
    escaped
}

pub(in crate::lexer) fn batch_is_quoted_by(prefix: &[char], quote: char) -> bool {
    let mut quoted = false;
    for (index, &ch) in prefix.iter().enumerate() {
        if ch == quote && !batch_is_escaped(prefix, index) {
            quoted = !quoted;
        }
    }
    quoted
}

/// Whether `line[..end_pos]` leaves a double or single quote open.
pub(in crate::lexer) fn batch_text_quoted(line: &[char], end_pos: usize) -> bool {
    let prefix = &line[..end_pos.min(line.len())];
    batch_is_quoted_by(prefix, '"') || batch_is_quoted_by(prefix, '\'')
}

pub(in crate::lexer) fn skip_batch_space(chars: &[char], mut i: usize, end: usize) -> usize {
    while i < end && chars[i].is_whitespace() {
        i += 1;
    }
    i
}

pub(in crate::lexer) fn skip_batch_nonspace(chars: &[char], mut i: usize, end: usize) -> usize {
    while i < end && !chars[i].is_whitespace() {
        i += 1;
    }
    i
}

/// Whether a drive change (`C: ` / `C:\ `) starts at `offset`.
pub(in crate::lexer) fn batch_drive_change(chars: &[char], offset: usize) -> bool {
    match chars.get(offset + 2) {
        None => true,
        Some(ch) if ch.is_whitespace() => true,
        Some(&'\\') => chars.get(offset + 3).is_none_or(|ch| ch.is_whitespace()),
        _ => false,
    }
}

/// Whether the line ends with an unescaped, unquoted `^` continuation.
pub(in crate::lexer) fn batch_is_continuation(chars: &[char]) -> bool {
    let Some(&last) = chars.last() else {
        return false;
    };
    let pos = chars.len() - 1;
    last == '^' && !batch_is_escaped(chars, pos) && !batch_text_quoted(chars, pos)
}

/// Push a non-default batch token, merging adjacent tokens of the same kind
/// so a contiguous style run (for example `mytool.exe`) is one token.
pub(in crate::lexer) fn push_batch_token(
    tokens: &mut Vec<Token>,
    start: usize,
    end: usize,
    kind: TokenKind,
) {
    if start >= end || kind == TokenKind::Default {
        return;
    }
    if let Some(last) = tokens.last_mut()
        && last.end == start
        && last.kind == kind
    {
        last.end = end;
        return;
    }
    tokens.push(Token::new(start, end, kind));
}

impl Lexer {
    /// Tokenize one batch line following Lexilla's `LexBatch` token classes.
    /// Internal commands use `KEYWORDS`, external commands `COMMAND`, labels
    /// `LABEL`, text after labels `AFTER LABEL`, a leading `@` `HIDE SYMBOL`,
    /// `%VAR%` / `%1` / `%%i` / `!var!` `VARIABLE`, operators `OPERATOR`, and
    /// `REM` / `::` comments `COMMENT`. Keyword and label matching is
    /// case-insensitive.
    pub(in crate::lexer) fn tokenize_batch(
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
        if end == 0 {
            state.batch_continued_line = false;
            state.batch_set_assignment = false;
            return (tokens, state);
        }
        let lower: Vec<char> = chars.iter().map(|ch| ch.to_ascii_lowercase()).collect();
        let mut continue_processing = !state.batch_continued_line;
        let mut is_not_assigned = state.batch_continued_line && state.batch_set_assignment;
        state.batch_continued_line = false;
        state.batch_set_assignment = false;

        let mut offset = skip_batch_space(&chars, 0, end);
        let mut cmd_loc = offset;
        let mut stop_line = false;

        // Labels and `::` fake labels.
        if chars.get(offset) == Some(&':') {
            if chars.get(offset + 1) == Some(&':') {
                push_batch_token(&mut tokens, offset, end, TokenKind::Comment);
            } else {
                let mut label_start = offset + 1;
                while label_start < end && matches!(chars[label_start], ' ' | '\t') {
                    label_start += 1;
                }
                let mut label_end = label_start;
                while label_end < end
                    && !matches!(
                        chars[label_end],
                        '\t' | ' ' | '&' | '+' | ':' | '<' | '>' | '|'
                    )
                {
                    label_end += 1;
                }
                if label_end > label_start && label_end < end {
                    push_batch_token(&mut tokens, offset, label_end, TokenKind::Label);
                    push_batch_token(&mut tokens, label_end, end, TokenKind::AfterLabel);
                } else {
                    push_batch_token(&mut tokens, offset, end, TokenKind::Label);
                }
            }
            stop_line = true;
        } else if is_batch_letter(chars.get(offset).copied())
            && chars.get(offset + 1) == Some(&':')
            && batch_drive_change(&chars, offset)
        {
            // Drive changes (`C: `, `C:\ `) are highlighted as keywords.
            push_batch_token(&mut tokens, offset, end, TokenKind::Keyword);
            stop_line = true;
        }

        // Hide symbol (`@ECHO OFF`).
        if chars.get(offset) == Some(&'@') {
            push_batch_token(&mut tokens, offset, offset + 1, TokenKind::HideSymbol);
            offset += 1;
        }
        offset = skip_batch_space(&chars, offset, end);

        while offset < end && !stop_line {
            let word_start = offset;
            offset = skip_batch_nonspace(&chars, offset, end);
            let word_chars = &lower[word_start..offset];
            let word: String = word_chars.iter().collect();
            let first = chars[word_start];

            // Comments (`REM`, `::`) when regular keyword checking is active.
            if continue_processing
                && (word == "rem" || word.starts_with("::"))
                && (word_start == 0 || !batch_text_quoted(&chars, word_start))
            {
                push_batch_token(&mut tokens, word_start, end, TokenKind::Comment);
                break;
            }

            if is_batch_separator(first) {
                let mut kind = TokenKind::Default;
                if cmd_loc == word_start && matches!(first, ':' | '\\' | '.') {
                    if self.keywords2.is_empty() || self.keywords2.contains(word.as_str()) {
                        kind = TokenKind::Command;
                    }
                    cmd_loc = word_start + 1;
                }
                offset = word_start + 1;
                push_batch_token(&mut tokens, word_start, offset, kind);
            } else if continue_processing && self.keywords.contains(word.as_str()) {
                if matches!(word.as_str(), "echo" | "goto" | "prompt") {
                    continue_processing = false;
                }
                if word == "set" {
                    continue_processing = false;
                    is_not_assigned = true;
                }
                if matches!(word.as_str(), "errorlevel" | "exist") {
                    cmd_loc = skip_batch_space(&chars, offset, end);
                    cmd_loc = skip_batch_nonspace(&chars, cmd_loc, end);
                    cmd_loc = skip_batch_space(&chars, cmd_loc, end);
                } else if matches!(word.as_str(), "call" | "do" | "loadhigh" | "lh") {
                    cmd_loc = skip_batch_space(&chars, offset, end);
                    if word == "call" && chars.get(cmd_loc) == Some(&':') {
                        continue_processing = false;
                    }
                }
                push_batch_token(&mut tokens, word_start, offset, TokenKind::Keyword);
            } else if continue_processing
                && !is_batch_operator(first)
                && !matches!(first, '%' | '!')
            {
                let mut special_found = false;
                for keyword_length in 2..=6 {
                    if keyword_length >= word_chars.len() {
                        break;
                    }
                    let candidate: String = word_chars[..keyword_length].iter().collect();
                    if self.keywords.contains(candidate.as_str()) {
                        let next = word_chars[keyword_length];
                        let is_special = is_batch_punctuation(next)
                            || (next == ':'
                                && matches!(candidate.as_str(), "call" | "echo" | "goto"));
                        if is_special {
                            special_found = true;
                            if candidate == "echo" {
                                continue_processing = false;
                            }
                            push_batch_token(
                                &mut tokens,
                                word_start,
                                word_start + keyword_length,
                                TokenKind::Keyword,
                            );
                            offset = word_start + keyword_length;
                            break;
                        }
                    }
                }
                if !special_found {
                    let length_word = batch_word_length(word_chars);
                    let mut kind = TokenKind::Default;
                    if cmd_loc == word_start {
                        cmd_loc = word_start + length_word;
                        if word == "choice" {
                            continue_processing = false;
                        }
                        if word == "start" {
                            cmd_loc = skip_batch_space(&chars, cmd_loc, end);
                            if chars.get(cmd_loc) == Some(&'/') {
                                cmd_loc = skip_batch_nonspace(&chars, cmd_loc, end);
                                cmd_loc = skip_batch_space(&chars, cmd_loc, end);
                            }
                        }
                        if self.keywords2.is_empty() || self.keywords2.contains(word.as_str()) {
                            kind = TokenKind::Command;
                        }
                    }
                    push_batch_token(&mut tokens, word_start, word_start + length_word, kind);
                    offset = word_start + length_word;
                }
            } else if first == '%' {
                let wbl = word_chars.len();
                let mut wbo = 1;
                while wbo < wbl && word_chars[wbo] != '%' {
                    wbo += 1;
                }
                let second = word_chars.get(1).copied();
                if matches!(second, Some(ch) if ch.is_ascii_digit() || ch == '*')
                    && word_chars.get(wbo) != Some(&'%')
                {
                    if cmd_loc == word_start {
                        cmd_loc = word_start + 2;
                    }
                    push_batch_token(&mut tokens, word_start, word_start + 2, TokenKind::Variable);
                    offset = word_start + 2;
                } else if (wbl > 1 && second == Some('~'))
                    || (wbl > 2 && second == Some('%') && word_chars.get(2) == Some(&'~'))
                {
                    if cmd_loc == word_start {
                        cmd_loc = word_start + wbo;
                    }
                    let is_argument = second == Some('~');
                    if is_argument {
                        let mut expansion = 2;
                        while expansion < wbl {
                            if word_chars[expansion].is_ascii_digit() {
                                expansion += 1;
                                wbo = expansion;
                                push_batch_token(
                                    &mut tokens,
                                    word_start,
                                    word_start + wbo,
                                    TokenKind::Variable,
                                );
                                break;
                            }
                            expansion += 1;
                        }
                    } else {
                        wbo = 3;
                        while wbo < wbl
                            && !(is_batch_punctuation(word_chars[wbo]) || word_chars[wbo] == '%')
                        {
                            wbo += 1;
                        }
                        if wbo > 3 {
                            push_batch_token(
                                &mut tokens,
                                word_start,
                                word_start + wbo,
                                TokenKind::Variable,
                            );
                        }
                    }
                    offset = word_start + wbo;
                } else if second != Some('%') && word_chars.get(wbo) == Some(&'%') {
                    wbo += 1;
                    if cmd_loc == word_start {
                        cmd_loc = word_start + wbo;
                    }
                    push_batch_token(
                        &mut tokens,
                        word_start,
                        word_start + wbo,
                        TokenKind::Variable,
                    );
                    offset = word_start + wbo;
                } else if wbl > 2
                    && second == Some('%')
                    && word_chars.get(2) != Some(&'%')
                    && !is_batch_punctuation(word_chars[2])
                {
                    if cmd_loc == word_start {
                        cmd_loc = word_start + 3;
                    }
                    push_batch_token(&mut tokens, word_start, word_start + 3, TokenKind::Variable);
                    offset = word_start + 3;
                } else if wbl > 1 && second == Some('%') {
                    offset = word_start + 2;
                }
            } else if first == '!' {
                if let Some(next) = word_chars.iter().skip(1).position(|&ch| ch == '!') {
                    let next = next + 1;
                    if cmd_loc == word_start {
                        cmd_loc = word_start + next + 1;
                    }
                    push_batch_token(
                        &mut tokens,
                        word_start,
                        word_start + next + 1,
                        TokenKind::Variable,
                    );
                    offset = word_start + next + 1;
                }
            } else if is_batch_operator(first) {
                if first == '=' && word_chars.get(1) == Some(&'=') {
                    cmd_loc = skip_batch_space(&chars, offset, end);
                    if continue_processing {
                        push_batch_token(
                            &mut tokens,
                            word_start,
                            word_start + 2,
                            TokenKind::Operator,
                        );
                    }
                    offset = word_start + 2;
                    is_not_assigned = false;
                } else if first == '|'
                    && !(batch_is_escaped(&chars, word_start)
                        || batch_text_quoted(&chars, word_start))
                {
                    cmd_loc = skip_batch_space(&chars, word_start + 1, end);
                    push_batch_token(&mut tokens, word_start, word_start + 1, TokenKind::Operator);
                    offset = word_start + 1;
                    continue_processing = true;
                    is_not_assigned = false;
                } else {
                    if matches!(first, '>' | ')' | '(' | '&')
                        && !(!continue_processing
                            && (batch_is_escaped(&chars, word_start)
                                || batch_text_quoted(&chars, word_start)))
                    {
                        continue_processing = true;
                        is_not_assigned = false;
                    }
                    let colored = !matches!(first, ')' | '(')
                        && !batch_text_quoted(&chars, word_start)
                        && !batch_is_escaped(&chars, word_start)
                        && !(first == '=' && !is_not_assigned);
                    if colored {
                        push_batch_token(
                            &mut tokens,
                            word_start,
                            word_start + 1,
                            TokenKind::Operator,
                        );
                    }
                    offset = word_start + 1;
                    if first == '=' && is_not_assigned {
                        is_not_assigned = false;
                    }
                }
            } else {
                let length_word = batch_word_length(word_chars);
                offset = word_start + length_word;
            }

            if offset <= word_start {
                offset = word_start + 1;
            }
            offset = skip_batch_space(&chars, offset, end);
        }

        if !continue_processing {
            state.batch_continued_line = batch_is_continuation(&chars);
        }
        state.batch_set_assignment = state.batch_continued_line && is_not_assigned;
        (tokens, state)
    }
}
