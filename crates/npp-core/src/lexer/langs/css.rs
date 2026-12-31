//! css language tokenizer.

use crate::lexer::*;

pub(in crate::lexer) fn is_css_ident_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_' || ch == '-' || !ch.is_ascii()
}

pub(in crate::lexer) fn is_css_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || !ch.is_ascii()
}

pub(in crate::lexer) fn is_css_group_at_rule(name: &str) -> bool {
    matches!(
        name,
        "media" | "supports" | "document" | "layer" | "container" | "scope"
    ) || name.ends_with("keyframes")
}

pub(in crate::lexer) fn css_string_kind(quote: char) -> TokenKind {
    if quote == '"' {
        TokenKind::String
    } else {
        TokenKind::Char
    }
}

/// CSS strings continue across lines only when the line ends with an
/// unescaped backslash (an odd number of trailing backslashes).
pub(in crate::lexer) fn css_string_continues(chars: &[char]) -> bool {
    let trailing = chars.iter().rev().take_while(|&&ch| ch == '\\').count();
    trailing % 2 == 1
}

impl Lexer {
    pub(in crate::lexer) fn tokenize_css(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.chars().collect();
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0usize;
        if state.in_block_comment {
            match find_seq(&chars, 0, "*/") {
                Some(pos) => {
                    let end = pos + 2;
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
        if let Some(quote) = state.in_string {
            let (end, closed) = self.scan_string_body(&chars, 0, quote, false);
            if end > 0 {
                tokens.push(Token::new(0, end, css_string_kind(quote)));
            }
            if closed || !css_string_continues(&chars) {
                state.in_string = None;
            }
            i = end;
        }
        while i < n {
            let c = chars[i];
            if c == '\n' || c == '\r' || c.is_whitespace() {
                i += 1;
                continue;
            }
            if c == '/' && i + 1 < n && chars[i + 1] == '*' {
                match find_seq(&chars, i + 2, "*/") {
                    Some(pos) => {
                        let end = pos + 2;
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
            if c == '"' || c == '\'' {
                let (end, closed) = self.scan_string(&chars, i, c, false);
                if end > i {
                    tokens.push(Token::new(i, end, css_string_kind(c)));
                }
                if !closed && css_string_continues(&chars) {
                    state.in_string = Some(c);
                }
                i = end.max(i + 1);
                continue;
            }
            let in_decl = state.css_blocks.last().copied().unwrap_or(false);
            let prelude = state.css_at_prelude && !in_decl;
            if c == '@' {
                let mut j = i + 1;
                while j < n && is_css_ident_char(chars[j]) {
                    j += 1;
                }
                let word: String = chars[i + 1..j]
                    .iter()
                    .collect::<String>()
                    .to_ascii_lowercase();
                let kind = if word == "media" {
                    TokenKind::Media
                } else {
                    TokenKind::Directive
                };
                tokens.push(Token::new(i, j.max(i + 1), kind));
                state.css_at_prelude = true;
                if is_css_group_at_rule(&word) {
                    state.css_group_at_rule = true;
                }
                i = j.max(i + 1);
                continue;
            }
            if c == '{' {
                let declaration = !state.css_group_at_rule;
                state.css_blocks.push(declaration);
                state.css_group_at_rule = false;
                state.css_at_prelude = false;
                state.css_in_value = false;
                state.css_paren_depth = 0;
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            if c == '}' {
                state.css_blocks.pop();
                state.css_group_at_rule = false;
                state.css_at_prelude = false;
                state.css_in_value = false;
                state.css_paren_depth = 0;
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            if c == ';' {
                state.css_in_value = false;
                state.css_group_at_rule = false;
                state.css_at_prelude = false;
                state.css_paren_depth = 0;
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            if in_decl && c == ':' && !state.css_in_value {
                state.css_in_value = true;
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            if in_decl && state.css_in_value && c == '!' {
                let mut j = i + 1;
                while j < n && chars[j].is_whitespace() {
                    j += 1;
                }
                let word_start = j;
                while j < n && chars[j].is_ascii_alphabetic() {
                    j += 1;
                }
                let word: String = chars[word_start..j].iter().collect();
                if word.eq_ignore_ascii_case("important") {
                    tokens.push(Token::new(i, j, TokenKind::Important));
                    i = j;
                    continue;
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            if in_decl && state.css_in_value && c == '#' {
                let mut j = i + 1;
                while j < n && chars[j].is_ascii_hexdigit() {
                    j += 1;
                }
                if j > i + 1 {
                    tokens.push(Token::new(i, j, TokenKind::Value));
                    i = j;
                    continue;
                }
            }
            let number_start = (in_decl && state.css_in_value)
                || prelude
                || (!in_decl && state.css_paren_depth > 0);
            let unsigned_number = c.is_ascii_digit()
                || (c == '.' && i + 1 < n && chars[i + 1].is_ascii_digit())
                || ((c == '-' || c == '+')
                    && i + 1 < n
                    && (chars[i + 1].is_ascii_digit()
                        || (chars[i + 1] == '.' && i + 2 < n && chars[i + 2].is_ascii_digit())));
            if number_start && unsigned_number {
                let mut j = i;
                if chars[j] == '-' || chars[j] == '+' {
                    j += 1;
                }
                while j < n && chars[j].is_ascii_digit() {
                    j += 1;
                }
                if j < n && chars[j] == '.' {
                    j += 1;
                    while j < n && chars[j].is_ascii_digit() {
                        j += 1;
                    }
                }
                if j < n && (chars[j] == 'e' || chars[j] == 'E') {
                    let mut exponent = j + 1;
                    if exponent < n && (chars[exponent] == '+' || chars[exponent] == '-') {
                        exponent += 1;
                    }
                    let digits_start = exponent;
                    while exponent < n && chars[exponent].is_ascii_digit() {
                        exponent += 1;
                    }
                    if exponent > digits_start {
                        j = exponent;
                    }
                }
                if j < n && chars[j] == '%' {
                    j += 1;
                } else {
                    while j < n && chars[j].is_ascii_alphabetic() {
                        j += 1;
                    }
                }
                tokens.push(Token::new(i, j, TokenKind::Value));
                i = j;
                continue;
            }
            if !in_decl && c == '.' && i + 1 < n && is_css_ident_start(chars[i + 1]) {
                let mut j = i + 1;
                while j < n && is_css_ident_char(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Class));
                i = j;
                continue;
            }
            if !in_decl && c == '#' && i + 1 < n && is_css_ident_start(chars[i + 1]) {
                let mut j = i + 1;
                while j < n && is_css_ident_char(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Id));
                i = j;
                continue;
            }
            if !in_decl && c == ':' && !prelude {
                let double = i + 1 < n && chars[i + 1] == ':';
                let name_start = i + if double { 2 } else { 1 };
                let mut j = name_start;
                if j < n && is_css_ident_start(chars[j]) {
                    while j < n && is_css_ident_char(chars[j]) {
                        j += 1;
                    }
                    let name: String = chars[name_start..j]
                        .iter()
                        .collect::<String>()
                        .to_ascii_lowercase();
                    // CSS's `type5` list holds legacy pseudo-elements and
                    // `type3` the known pseudo-elements.
                    let kind = if double {
                        if self.types3.contains(&name) {
                            TokenKind::PseudoElement
                        } else {
                            TokenKind::UnknownPseudo
                        }
                    } else if self.keywords2.contains(&name) {
                        TokenKind::Pseudo
                    } else if self.types5.contains(&name) {
                        TokenKind::LegacyPseudoElement
                    } else {
                        TokenKind::UnknownPseudo
                    };
                    tokens.push(Token::new(i, j, kind));
                    i = j;
                    continue;
                }
            }
            if !in_decl && c == '[' {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                let mut j = i + 1;
                let mut expect_value = false;
                while j < n && chars[j] != ']' {
                    let ch = chars[j];
                    if ch.is_whitespace() {
                        j += 1;
                        continue;
                    }
                    if ch == '"' || ch == '\'' {
                        let (end, _) = self.scan_string(&chars, j, ch, false);
                        let kind = if ch == '"' {
                            TokenKind::String
                        } else {
                            TokenKind::Char
                        };
                        if end > j {
                            tokens.push(Token::new(j, end, kind));
                        }
                        j = end.max(j + 1);
                        expect_value = false;
                        continue;
                    }
                    if matches!(ch, '=' | '~' | '|' | '^' | '$' | '*' | '!' | '<' | '>') {
                        let mut end = j + 1;
                        if end < n && chars[end] == '=' {
                            end += 1;
                        }
                        tokens.push(Token::new(j, end, TokenKind::Operator));
                        expect_value = chars[end - 1] == '=';
                        j = end;
                        continue;
                    }
                    if is_css_ident_start(ch) {
                        let start = j;
                        let mut end = j + 1;
                        while end < n && is_css_ident_char(chars[end]) {
                            end += 1;
                        }
                        let kind = if expect_value {
                            TokenKind::Value
                        } else {
                            TokenKind::Attribute
                        };
                        tokens.push(Token::new(start, end, kind));
                        j = end;
                        expect_value = false;
                        continue;
                    }
                    j += 1;
                }
                if j < n {
                    tokens.push(Token::new(j, j + 1, TokenKind::Operator));
                    j += 1;
                }
                i = j;
                continue;
            }
            let ident_start_ok = is_css_ident_start(c)
                && (c != '-' || (i + 1 < n && is_css_ident_start(chars[i + 1])));
            if ident_start_ok {
                let mut j = i + 1;
                while j < n && is_css_ident_char(chars[j]) {
                    j += 1;
                }
                let word: String = chars[i..j].iter().collect();
                let lower = word.to_ascii_lowercase();
                if word.starts_with("--") {
                    tokens.push(Token::new(i, j, TokenKind::Variable));
                } else if in_decl && !state.css_in_value {
                    let mut next = j;
                    while next < n && chars[next].is_whitespace() {
                        next += 1;
                    }
                    if next < n && chars[next] == ':' {
                        let kind = if self.keywords.contains(&lower) {
                            TokenKind::Identifier
                        } else {
                            TokenKind::UnknownIdentifier
                        };
                        tokens.push(Token::new(i, j, kind));
                    } else {
                        tokens.push(Token::new(i, j, TokenKind::Value));
                    }
                } else if in_decl && state.css_in_value {
                    tokens.push(Token::new(i, j, TokenKind::Value));
                } else if prelude {
                    let kind = if self.keywords.contains(&lower) {
                        TokenKind::Identifier
                    } else {
                        TokenKind::Value
                    };
                    tokens.push(Token::new(i, j, kind));
                } else if state.css_paren_depth > 0 {
                    tokens.push(Token::new(i, j, TokenKind::Value));
                } else {
                    tokens.push(Token::new(i, j, TokenKind::Tag));
                }
                i = j;
                continue;
            }
            if !in_decl && !prelude && c == '*' {
                tokens.push(Token::new(i, i + 1, TokenKind::Tag));
                i += 1;
                continue;
            }
            if matches!(
                c,
                '{' | '}'
                    | ':'
                    | ','
                    | ';'
                    | '.'
                    | '#'
                    | '!'
                    | '@'
                    | '*'
                    | '>'
                    | '+'
                    | '='
                    | '~'
                    | '|'
                    | '['
                    | ']'
                    | '('
                    | ')'
                    | '/'
                    | '-'
                    | '&'
                    | '$'
                    | '^'
            ) {
                if c == '(' {
                    state.css_paren_depth = state.css_paren_depth.saturating_add(1);
                } else if c == ')' {
                    state.css_paren_depth = state.css_paren_depth.saturating_sub(1);
                }
                let mut j = i + 1;
                if j < n
                    && chars[j] == '='
                    && matches!(c, '!' | '~' | '|' | '^' | '$' | '*' | '<' | '>' | '=')
                {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Operator));
                i = j;
                continue;
            }
            i += 1;
        }
        (tokens, state)
    }
}
