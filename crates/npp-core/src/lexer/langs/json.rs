//! json language tokenizer.

use crate::lexer::*;

pub(in crate::lexer) const JSON_URI_SCHEMES: &[&str] = &[
    "https://", "http://", "ssh://", "git://", "svn://", "ftp://", "mailto:",
];

pub(in crate::lexer) fn json_string_close(
    chars: &[char],
    open: usize,
    quote: char,
) -> Option<usize> {
    let n = chars.len();
    let mut j = open + 1;
    while j < n {
        if chars[j] == '\\' {
            j += 2;
        } else if chars[j] == quote {
            return Some(j);
        } else {
            j += 1;
        }
    }
    None
}

/// Whether the opening quote at `open` starts a property name: its closing
/// quote is followed (after up to 50 spaces and no newline) by `:`.
pub(in crate::lexer) fn json_is_property_name(chars: &[char], open: usize, quote: char) -> bool {
    let mut escaped = false;
    for offset in 1..=100 {
        let Some(&ch) = chars.get(open + offset) else {
            return false;
        };
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == quote {
            let mut spaces = 0usize;
            let mut k = open + offset + 1;
            while spaces < 50 {
                let Some(&next) = chars.get(k) else {
                    return false;
                };
                if next == ':' {
                    return true;
                }
                if next == '\r' || next == '\n' || !next.is_whitespace() {
                    return false;
                }
                spaces += 1;
                k += 1;
            }
            return false;
        }
    }
    false
}

pub(in crate::lexer) fn is_json_word_start(c: char) -> bool {
    c.is_alphabetic() || matches!(c, '$' | '_')
}

pub(in crate::lexer) fn is_json_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '$' | '_')
}

pub(in crate::lexer) fn is_json_compact_iri_char(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '$' | '_' | '-')
}

pub(in crate::lexer) fn is_json_ld_keyword_char(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, ':' | '@')
}

pub(in crate::lexer) fn is_json_uri_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            '-' | '.'
                | '_'
                | '~'
                | ':'
                | '/'
                | '?'
                | '#'
                | '['
                | ']'
                | '@'
                | '!'
                | '$'
                | '&'
                | '\''
                | '('
                | ')'
                | '*'
                | '+'
                | ','
                | '='
        )
}

pub(in crate::lexer) fn json_uri_starts_at(chars: &[char], i: usize) -> bool {
    JSON_URI_SCHEMES
        .iter()
        .any(|scheme| starts_with(chars, i, scheme))
}

/// Length of a valid RFC 8259 escape sequence starting at `slash` (including
/// the backslash), or `None` when it is invalid or incomplete.
pub(in crate::lexer) fn json_escape_len(
    chars: &[char],
    slash: usize,
    close: usize,
    quote: char,
) -> Option<usize> {
    let next = *chars.get(slash + 1)?;
    if next == quote || matches!(next, '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't') {
        return Some(2);
    }
    if next == 'u' {
        if slash + 6 > close {
            return None;
        }
        let digits = chars.get(slash + 2..slash + 6)?;
        digits.iter().all(|c| c.is_ascii_hexdigit()).then_some(6)
    } else {
        None
    }
}

/// Whether the content of a closed JSON string is a JSON-LD compact IRI
/// (exactly one colon and only prefix/suffix characters from upstream's
/// `setCompactIRI`).
pub(in crate::lexer) fn json_is_compact_iri(
    chars: &[char],
    start: usize,
    close: usize,
    quote: char,
    keywords2: &HashSet<String>,
) -> bool {
    let mut colon_count = 0usize;
    let mut invalid = false;
    let mut j = start;
    while j < close {
        let c = chars[j];
        if c == '\\' {
            match json_escape_len(chars, j, close, quote) {
                Some(len) => {
                    j += len;
                    continue;
                }
                None => return false,
            }
        }
        if json_uri_starts_at(chars, j) {
            return false;
        }
        if c == '@' {
            let mut end = j;
            let mut word = String::new();
            while end < close && end - j < 50 && is_json_ld_keyword_char(chars[end]) {
                word.push(chars[end]);
                end += 1;
            }
            if keywords2.contains(word.as_str()) {
                end = j;
                while end < close && is_json_ld_keyword_char(chars[end]) {
                    end += 1;
                }
                if end >= close {
                    return false;
                }
                j = end + 1;
                continue;
            }
            j += 1;
            continue;
        }
        if c == ':' {
            colon_count += 1;
        } else if !is_json_compact_iri_char(c) {
            invalid = true;
        }
        j += 1;
    }
    !invalid && colon_count == 1
}

pub(in crate::lexer) fn json_number_end(chars: &[char], i: usize) -> Option<usize> {
    if !json_number_start_allowed(chars, i) {
        return None;
    }
    let c = *chars.get(i)?;
    let first_digit = if c == '-' || c == '+' {
        if !chars.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        i + 1
    } else if c.is_ascii_digit() {
        i
    } else {
        return None;
    };
    let n = chars.len();
    let mut j = first_digit;
    while j < n && chars[j].is_ascii_digit() {
        j += 1;
    }
    loop {
        if j < n && chars[j] == '.' && chars.get(j + 1).is_some_and(|c| c.is_ascii_digit()) {
            j += 1;
            while j < n && chars[j].is_ascii_digit() {
                j += 1;
            }
            continue;
        }
        if j < n && matches!(chars[j], 'e' | 'E') {
            let mut k = j + 1;
            if k < n && matches!(chars[k], '+' | '-') {
                k += 1;
            }
            if k < n && chars[k].is_ascii_digit() {
                j = k;
                while j < n && chars[j].is_ascii_digit() {
                    j += 1;
                }
                continue;
            }
        }
        break;
    }
    Some(j)
}

pub(in crate::lexer) fn json_number_start_allowed(chars: &[char], i: usize) -> bool {
    if i == 0 {
        return true;
    }
    let prev = chars[i - 1];
    prev.is_whitespace() || matches!(prev, '{' | '}' | '[' | ']' | ':' | ',')
}

impl Lexer {
    /// Tokenize one line of JSON / JSON5 following Lexilla's `LexJSON`.
    ///
    /// Strings do not continue across lines: an unterminated string becomes
    /// `StringEol` and resets on the next line. Only block comments carry over
    /// (and only for languages that enable them, such as JSON5).
    pub(in crate::lexer) fn tokenize_json(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.chars().collect();
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0usize;

        // Continue a block comment from a previous line.
        if state.in_block_comment {
            let end_seq = self.comment_end.as_deref().unwrap_or("*/");
            match find_seq(&chars, 0, end_seq) {
                Some(pos) => {
                    let end = pos + end_seq.chars().count();
                    tokens.push(Token::new(0, end, TokenKind::Comment));
                    state.in_block_comment = false;
                    i = end;
                }
                None => {
                    if n > 0 {
                        tokens.push(Token::new(0, n, TokenKind::Comment));
                    }
                    return (tokens, state);
                }
            }
        }

        while i < n {
            let c = chars[i];
            if c == '\r' || c == '\n' || c.is_whitespace() {
                i += 1;
                continue;
            }
            if let Some(cl) = self.comment_line.as_deref()
                && !cl.is_empty()
                && starts_with(&chars, i, cl)
            {
                tokens.push(Token::new(i, n, TokenKind::CommentLine));
                i = n;
                continue;
            }
            if let Some(cs) = self.comment_start.as_deref()
                && let Some(ce) = self.comment_end.as_deref()
                && !cs.is_empty()
                && starts_with(&chars, i, cs)
            {
                let start = i + cs.chars().count();
                match find_seq(&chars, start, ce) {
                    Some(pos) => {
                        let end = pos + ce.chars().count();
                        tokens.push(Token::new(i, end, TokenKind::Comment));
                        i = end;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::Comment));
                        state.in_block_comment = true;
                        i = n;
                    }
                }
                continue;
            }
            if c == '"' || (self.json5_mode && c == '\'') {
                let quote = c;
                if let Some(close) = json_string_close(&chars, i, quote) {
                    let property = json_is_property_name(&chars, i, quote);
                    if json_is_compact_iri(&chars, i + 1, close, quote, &self.keywords2) {
                        tokens.push(Token::new(i, close + 1, TokenKind::CompactIri));
                        i = close + 1;
                        continue;
                    }
                    let base = if property {
                        TokenKind::PropertyName
                    } else if quote == '\'' {
                        TokenKind::Char
                    } else {
                        TokenKind::String
                    };
                    i = self.tokenize_json_string(&chars, i, close, quote, base, &mut tokens);
                    continue;
                }
                // Strings do not span lines; the rest of the line is STRING EOL.
                tokens.push(Token::new(i, n, TokenKind::StringEol));
                i = n;
                continue;
            }
            if matches!(c, '{' | '}' | '[' | ']' | ':' | ',') {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            if is_json_word_start(c) {
                let start = i;
                let mut j = i + 1;
                while j < n && is_json_word_char(chars[j]) {
                    j += 1;
                }
                let word: String = chars[start..j].iter().collect();
                if self.keywords.contains(word.as_str()) {
                    tokens.push(Token::new(start, j, TokenKind::Keyword));
                    i = j;
                    continue;
                }
                if self.json5_mode {
                    // JSON5 permits unquoted keys and identifiers.
                    i = j;
                    continue;
                }
                // Like LexJSON, an unrecognised bare token is ERROR until EOL.
                tokens.push(Token::new(start, n, TokenKind::Error));
                i = n;
                continue;
            }
            if let Some(end) = json_number_end(&chars, i) {
                tokens.push(Token::new(i, end, TokenKind::Number));
                i = end;
                continue;
            }
            // Like LexJSON, other unexpected characters are ERROR until EOL.
            tokens.push(Token::new(i, n, TokenKind::Error));
            i = n;
        }
        (tokens, state)
    }
}

impl Lexer {
    /// Tokenize a closed JSON string spanning `open..=close`, splitting out
    /// escape sequences, URIs and JSON-LD keywords. Returns the next character
    /// index (`chars.len()` after an invalid escape consumes the line).
    pub(in crate::lexer) fn tokenize_json_string(
        &self,
        chars: &[char],
        open: usize,
        close: usize,
        quote: char,
        base: TokenKind,
        tokens: &mut Vec<Token>,
    ) -> usize {
        let mut segment_start = open;
        let mut j = open + 1;
        while j < close {
            let c = chars[j];
            if c == '\\' {
                match json_escape_len(chars, j, close, quote) {
                    Some(len) => {
                        if j > segment_start {
                            tokens.push(Token::new(segment_start, j, base));
                        }
                        tokens.push(Token::new(j, j + len, TokenKind::EscapeSequence));
                        j += len;
                        segment_start = j;
                    }
                    None => {
                        if j > segment_start {
                            tokens.push(Token::new(segment_start, j, base));
                        }
                        tokens.push(Token::new(j, chars.len(), TokenKind::Error));
                        return chars.len();
                    }
                }
                continue;
            }
            if json_uri_starts_at(chars, j) {
                let start = j;
                let mut end = j;
                while end < close && is_json_uri_char(chars[end]) {
                    end += 1;
                }
                if start > segment_start {
                    tokens.push(Token::new(segment_start, start, base));
                }
                tokens.push(Token::new(start, end, TokenKind::Uri));
                j = end;
                segment_start = end;
                continue;
            }
            if c == '@' {
                let mut end = j;
                let mut word = String::new();
                while end < close && end - j < 50 && is_json_ld_keyword_char(chars[end]) {
                    word.push(chars[end]);
                    end += 1;
                }
                if !word.is_empty() && self.keywords2.contains(word.as_str()) {
                    if j > segment_start {
                        tokens.push(Token::new(segment_start, j, base));
                    }
                    tokens.push(Token::new(j, end, TokenKind::Keyword2));
                    j = end;
                    segment_start = end;
                    continue;
                }
            }
            j += 1;
        }
        if close + 1 > segment_start {
            tokens.push(Token::new(segment_start, close + 1, base));
        }
        close + 1
    }
}
