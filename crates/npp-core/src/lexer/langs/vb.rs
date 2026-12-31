//! vb language tokenizer.

use crate::lexer::*;

/// Whether `ch` is whitespace for LexVB's `visibleChars` tracking
/// (`IsASpace`: space or `\t`..`\r`).
pub(in crate::lexer) fn is_vb_space(ch: char) -> bool {
    ch == ' ' || ('\t'..='\r').contains(&ch)
}

/// Count non-space characters in `chars` for LexVB's `visibleChars`.
pub(in crate::lexer) fn count_vb_visible(chars: &[char]) -> usize {
    chars.iter().filter(|&&ch| !is_vb_space(ch)).count()
}

/// Whether `ch` starts a LexVB word (`IsAWordStart`).
pub(in crate::lexer) fn is_vb_word_start(ch: char) -> bool {
    !ch.is_ascii() || ch.is_ascii_alphabetic() || ch == '_'
}

/// Whether `ch` continues a LexVB word (`IsAWordChar` includes `.`).
pub(in crate::lexer) fn is_vb_word_char(ch: char) -> bool {
    !ch.is_ascii() || ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_')
}

/// Whether `ch` is a VB type-declaration suffix (`IsTypeCharacter`).
pub(in crate::lexer) fn is_vb_type_char(ch: char) -> bool {
    matches!(ch, '%' | '&' | '@' | '!' | '#' | '$')
}

/// Whether `ch` continues a LexVB number (`IsANumberChar`).
pub(in crate::lexer) fn is_vb_number_char(ch: char) -> bool {
    ch.is_ascii_hexdigit() || matches!(ch, '.' | '-' | '+' | '_')
}

/// Whether `ch` is a LexVB operator (Scintilla `isoperator`, excluding the
/// eight punctuation marks it omits); `\` is handled separately by the lexer.
pub(in crate::lexer) fn is_vb_operator(ch: char) -> bool {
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

/// Scan a VB double-quoted string starting at `start`; returns the end index
/// and whether the closing quote was found (`""` is an embedded quote and a
/// trailing `c` after the closing quote belongs to the string).
pub(in crate::lexer) fn scan_vb_string(chars: &[char], start: usize) -> (usize, bool) {
    scan_vb_string_body(chars, start + 1)
}

/// Scan the body of a VB double-quoted string from `start` (just after the
/// opening quote, or the first character of a continuation line), returning
/// the end index and whether the closing quote was found.
pub(in crate::lexer) fn scan_vb_string_body(chars: &[char], start: usize) -> (usize, bool) {
    let n = chars.len();
    let mut i = start;
    while i < n {
        if chars[i] == '"' {
            if chars.get(i + 1) == Some(&'"') {
                i += 2;
                continue;
            }
            i += 1;
            if chars.get(i).is_some_and(|ch| ch.eq_ignore_ascii_case(&'c')) {
                i += 1;
            }
            return (i, true);
        }
        i += 1;
    }
    (n, false)
}

/// Scan from a `#` that is not at the start of the line: LexVB treats 1–3
/// digits followed by line end or `,` as a file number (`NUMBER`), and any
/// other content as a date literal, `DATE` if closed by `#`, otherwise
/// `STRING EOL`.
pub(in crate::lexer) fn scan_vb_hash(chars: &[char], start: usize) -> (usize, TokenKind) {
    let n = chars.len();
    let mut i = start + 1;
    let mut digits = 0usize;
    while i < n {
        let ch = chars[i];
        if ch.is_ascii_digit() {
            digits += 1;
            i += 1;
            if digits > 3 {
                return scan_vb_date(chars, i);
            }
        } else if ch == ',' {
            return (i, TokenKind::Number);
        } else if ch == '#' {
            return (i + 1, TokenKind::Date);
        } else {
            return scan_vb_date(chars, i);
        }
    }
    (n, TokenKind::Number)
}

/// Scan the body of a VB date literal from `start` to the closing `#`.
pub(in crate::lexer) fn scan_vb_date(chars: &[char], start: usize) -> (usize, TokenKind) {
    let n = chars.len();
    let mut i = start;
    while i < n {
        if chars[i] == '#' {
            return (i + 1, TokenKind::Date);
        }
        i += 1;
    }
    (n, TokenKind::StringEol)
}

impl Lexer {
    /// Tokenize one line of Visual Basic following Lexilla's `LexVB`.
    ///
    /// `'` and the keyword `Rem` start a comment to end of line. Strings use
    /// `""` for an embedded quote and may carry a trailing `c` after the
    /// closing quote; an unterminated string is `STRING EOL` by default. A
    /// leading `#` starts a preprocessor line, while `#...#` elsewhere is a
    /// date literal (or a `#1`..`#511` file number / comma-terminated form).
    /// Keywords match case-insensitively against `instre1` (`keywords`),
    /// `instre2` (`keywords2`), `type1` (`keywords3`) and `type2`
    /// (`keywords4`) in that order; the bundled vb model only populates
    /// `instre1`.
    ///
    /// With `vb_multiline_strings` (`lexer.vb.strings.multiline`, default
    /// off), an unclosed string stays `STRING` and carries over through
    /// [`LexState::vb_multiline_string`] until a closing quote; it is never
    /// converted to `STRING EOL`. With the option off everything ends at the
    /// line end and no state is carried across lines.
    pub(in crate::lexer) fn tokenize_vb(
        &self,
        line: &str,
        state: LexState,
    ) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        while chars.last().is_some_and(|ch| matches!(*ch, '\r' | '\n')) {
            chars.pop();
        }
        let end = chars.len();
        let mut tokens = Vec::new();
        let mut visible_chars = 0usize;
        let multiline = self.vb_multiline_strings;
        let mut in_string = multiline && state.vb_multiline_string;
        let mut state = state;
        state.vb_multiline_string = false;
        let mut i = 0usize;
        if in_string && end > 0 {
            let (str_end, closed) = scan_vb_string_body(&chars, 0);
            tokens.push(Token::new(0, str_end, TokenKind::String));
            visible_chars += count_vb_visible(&chars[..str_end]);
            i = str_end;
            in_string = !closed;
        }
        while i < end {
            let ch = chars[i];
            match ch {
                '\'' => {
                    tokens.push(Token::new(i, end, TokenKind::Comment));
                    break;
                }
                '"' => {
                    let (str_end, closed) = scan_vb_string(&chars, i);
                    let kind = if closed || multiline {
                        TokenKind::String
                    } else {
                        TokenKind::StringEol
                    };
                    tokens.push(Token::new(i, str_end, kind));
                    visible_chars += count_vb_visible(&chars[i..str_end]);
                    i = str_end;
                    if !closed {
                        in_string = multiline;
                    }
                    continue;
                }
                '#' if visible_chars == 0 => {
                    tokens.push(Token::new(i, end, TokenKind::Preprocessor));
                    break;
                }
                '#' => {
                    let (hash_end, kind) = scan_vb_hash(&chars, i);
                    tokens.push(Token::new(i, hash_end, kind));
                    visible_chars += count_vb_visible(&chars[i..hash_end]);
                    i = hash_end;
                    continue;
                }
                '&' if chars
                    .get(i + 1)
                    .is_some_and(|next| matches!(next.to_ascii_lowercase(), 'h' | 'o' | 'b')) =>
                {
                    let mut j = i + 2;
                    while j < end && is_vb_number_char(chars[j]) {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Number));
                    visible_chars += count_vb_visible(&chars[i..j]);
                    i = j;
                    continue;
                }
                _ if ch.is_ascii_digit()
                    || (ch == '.'
                        && chars.get(i + 1).is_some_and(|next| next.is_ascii_digit())) =>
                {
                    let mut j = i + 1;
                    while j < end && is_vb_number_char(chars[j]) {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Number));
                    visible_chars += count_vb_visible(&chars[i..j]);
                    i = j;
                    continue;
                }
                _ if is_vb_word_start(ch) || ch == '[' => {
                    let start = i;
                    let mut j = i + 1;
                    while j < end && is_vb_word_char(chars[j]) {
                        j += 1;
                    }
                    let mut token_end = j;
                    let mut keyword_end = j;
                    if j < end && is_vb_type_char(chars[j]) {
                        // VB type-declaration suffix (`x%`, `fn$`, ...) is part
                        // of the identifier but not part of the keyword text.
                        token_end = j + 1;
                    } else if j < end && chars[j] == ']' {
                        token_end = j + 1;
                        keyword_end = token_end;
                    }
                    let word: String = chars[start..keyword_end]
                        .iter()
                        .map(|ch| ch.to_ascii_lowercase())
                        .collect();
                    if word == "rem" {
                        tokens.push(Token::new(start, end, TokenKind::Comment));
                        break;
                    }
                    let kind = self.classify_vb_word(&word);
                    tokens.push(Token::new(start, token_end, kind));
                    visible_chars += count_vb_visible(&chars[start..token_end]);
                    i = token_end;
                    continue;
                }
                _ if is_vb_operator(ch) || ch == '\\' => {
                    tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    visible_chars += 1;
                    i += 1;
                    continue;
                }
                _ => {}
            }
            if !is_vb_space(ch) {
                visible_chars += 1;
            }
            i += 1;
        }
        state.vb_multiline_string = multiline && in_string;
        (tokens, state)
    }
}

impl Lexer {
    /// Classify a lowercased VB word using upstream `LexVB` word-list order.
    ///
    /// LexVB word lists map to Notepad++ keyword classes as `keywords`
    /// (wordlist 0) -> `instre1` -> [`TokenKind::Keyword`], `keywords2`
    /// (wordlist 1) -> `instre2` -> [`TokenKind::Keyword2`], `keywords3`
    /// (wordlist 2) -> `type1` -> [`TokenKind::Type`], and `keywords4`
    /// (wordlist 3) -> `type2` -> [`TokenKind::Type2`]. The first matching
    /// list wins, matching `LexerVB::CheckIdentifier`.
    pub(in crate::lexer) fn classify_vb_word(&self, word: &str) -> TokenKind {
        if self.keywords.contains(word) {
            TokenKind::Keyword
        } else if self.keywords2.contains(word) {
            TokenKind::Keyword2
        } else if self.types.contains(word) {
            TokenKind::Type
        } else if self.types2.contains(word) {
            TokenKind::Type2
        } else {
            TokenKind::Identifier
        }
    }
}
