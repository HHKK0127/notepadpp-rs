//! markup language tokenizer.

use crate::lexer::bash::scan_heredoc;
use crate::lexer::code::scan_number;
use crate::lexer::php::scan_php_brace_expr;
use crate::lexer::*;

/// Find the next PHP closing tag `?>` at or after `start`, ignoring it inside
/// single/double-quoted strings, heredoc bodies, and block comments. Line
/// comments (`//`, `#`) do allow `?>` to close PHP, matching PHP semantics.
pub(in crate::lexer) fn find_php_close_tag(
    chars: &[char],
    start: usize,
    state: &LexState,
) -> Option<usize> {
    if state.heredoc.is_active() {
        let rel_end = state.heredoc.terminator_end(&chars[start..])?;
        let end = start + rel_end;
        let mut rest_state = state.clone();
        rest_state.heredoc = HeredocState::default();
        rest_state.in_string = None;
        rest_state.in_block_comment = false;
        rest_state.php_complex_depth = 0;
        rest_state.php_complex_quote = None;
        return find_php_close_tag(chars, end, &rest_state);
    }
    let n = chars.len();
    let mut i = start;
    let mut in_string = state.in_string;
    let mut in_block_comment = state.in_block_comment;
    let mut complex_depth = state.php_complex_depth;
    let mut complex_quote = state.php_complex_quote;
    while i < n {
        if in_block_comment {
            if starts_with(chars, i, "*/") {
                in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if complex_depth > 0 {
            let (closed, remaining_depth, remaining_quote) =
                scan_php_brace_expr(chars, i, n, complex_depth, complex_quote);
            if let Some(end) = closed {
                complex_depth = 0;
                complex_quote = None;
                i = end;
                continue;
            }
            let _ = (remaining_depth, remaining_quote);
            return None;
        }
        if let Some(quote) = in_string {
            if chars[i] == '\\' {
                i += 2;
                continue;
            }
            if chars[i] == quote {
                in_string = None;
                i += 1;
                continue;
            }
            if quote == '"' {
                if chars[i] == '{' && chars.get(i + 1) == Some(&'$') {
                    let (closed, _, _) = scan_php_brace_expr(chars, i, n, 0, None);
                    if let Some(end) = closed {
                        i = end;
                        continue;
                    }
                    return None;
                }
                if chars[i] == '$' && chars.get(i + 1) == Some(&'{') {
                    let (closed, _, _) = scan_php_brace_expr(chars, i + 1, n, 0, None);
                    if let Some(end) = closed {
                        i = end;
                        continue;
                    }
                    return None;
                }
            }
            i += 1;
            continue;
        }
        if starts_with(chars, i, "/*") {
            in_block_comment = true;
            i += 2;
            continue;
        }
        if starts_with(chars, i, "//") || (chars[i] == '#' && chars.get(i + 1) != Some(&'[')) {
            return find_seq(chars, i + 1, "?>");
        }
        if matches!(chars[i], '\'' | '"' | '`') {
            in_string = Some(chars[i]);
            i += 1;
            continue;
        }
        if starts_with(chars, i, "<<<") && scan_heredoc(chars, i, false).is_some() {
            // The heredoc body begins on the next line; `?>` on this line is
            // part of the opener, not a closing tag.
            return None;
        }
        if chars[i] == '?' && chars.get(i + 1) == Some(&'>') {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Tokenize `chars[start..end]` with the dedicated embedded lexer `lexer`,
/// shifting token offsets back to the enclosing line and tagging the style
/// scope. The returned state is merged into `state` so multi-line strings and
/// block comments carry over.
pub(in crate::lexer) fn tokenize_embedded_with(
    lexer: &Lexer,
    chars: &[char],
    start: usize,
    end: usize,
    state: &mut LexState,
    tokens: &mut Vec<Token>,
    embedded: Embedded,
) {
    let segment: String = chars[start..end].iter().collect();
    let (segment_tokens, next_state) = lexer.tokenize_line(&segment, state.clone());
    *state = next_state;
    for mut token in segment_tokens {
        token.start += start;
        token.end += start;
        token.embedded = embedded;
        tokens.push(token);
    }
}

pub(in crate::lexer) fn is_tag_name_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_' || !ch.is_ascii()
}

pub(in crate::lexer) fn is_tag_name_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ':' | '.') || !ch.is_ascii()
}

impl Lexer {
    pub(in crate::lexer) fn tokenize_markup(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.chars().collect();
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0;
        while i < n {
            // Inside an embedded language: tokenize the code, then the closer.
            if state.embedded != Embedded::None {
                let was_php = state.embedded == Embedded::Php;
                let marker: &str = match state.embedded {
                    Embedded::Script => "</script",
                    Embedded::Style => "</style",
                    Embedded::Php => "?>",
                    Embedded::None => unreachable!(),
                };
                let end = if was_php {
                    find_php_close_tag(&chars, i, &state)
                } else {
                    find_seq_ascii_case_insensitive(&chars, i, marker)
                }
                .unwrap_or(n);
                if end > i {
                    match state.embedded {
                        Embedded::Style => {
                            if let Some(css) = self.embedded_css.as_deref() {
                                tokenize_embedded_with(
                                    css,
                                    &chars,
                                    i,
                                    end,
                                    &mut state,
                                    &mut tokens,
                                    Embedded::Style,
                                );
                            } else {
                                self.tokenize_embedded_code(
                                    &chars,
                                    i,
                                    end,
                                    &mut state,
                                    &mut tokens,
                                );
                            }
                        }
                        Embedded::Script => {
                            if let Some(js) = self.embedded_js.as_deref() {
                                tokenize_embedded_with(
                                    js,
                                    &chars,
                                    i,
                                    end,
                                    &mut state,
                                    &mut tokens,
                                    Embedded::Script,
                                );
                            } else {
                                self.tokenize_embedded_code(
                                    &chars,
                                    i,
                                    end,
                                    &mut state,
                                    &mut tokens,
                                );
                            }
                        }
                        Embedded::Php => {
                            if let Some(php) = self.embedded_php.as_deref() {
                                tokenize_embedded_with(
                                    php,
                                    &chars,
                                    i,
                                    end,
                                    &mut state,
                                    &mut tokens,
                                    Embedded::Php,
                                );
                            } else {
                                self.tokenize_embedded_code(
                                    &chars,
                                    i,
                                    end,
                                    &mut state,
                                    &mut tokens,
                                );
                            }
                        }
                        Embedded::None => {
                            self.tokenize_embedded_code(&chars, i, end, &mut state, &mut tokens);
                        }
                    }
                }
                if end < n {
                    let e = if was_php {
                        end + 2
                    } else {
                        let mut j = end;
                        while j < n && chars[j] != '>' {
                            j += 1;
                        }
                        if j < n {
                            j += 1;
                        }
                        j
                    };
                    let kind = if was_php {
                        TokenKind::QuestionMark
                    } else {
                        TokenKind::TagEnd
                    };
                    let embedded = if was_php {
                        Embedded::Php
                    } else {
                        Embedded::None
                    };
                    tokens.push(Token {
                        start: end,
                        end: e,
                        kind,
                        embedded,
                    });
                    state.reset_embedded_code_state();
                    state.embedded = Embedded::None;
                    i = e;
                } else {
                    i = n;
                }
                continue;
            }
            if state.in_cdata {
                match find_seq(&chars, 0, "]]>") {
                    Some(pos) => {
                        let e = pos + 3;
                        tokens.push(Token::new(0, e, TokenKind::CData));
                        state.in_cdata = false;
                        i = e;
                    }
                    None => {
                        if n > 0 {
                            tokens.push(Token::new(0, n, TokenKind::CData));
                        }
                        i = n;
                    }
                }
                continue;
            }
            if let Some(mut depth) = state.markup_declaration_depth {
                let mut j = 0;
                while j < n {
                    match chars[j] {
                        '[' => depth = depth.saturating_add(1),
                        ']' => depth = depth.saturating_sub(1),
                        '>' if depth == 0 => {
                            j += 1;
                            break;
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if j > 0 {
                    tokens.push(Token::new(0, j, TokenKind::Directive));
                }
                state.markup_declaration_depth = if depth == 0 && j > 0 && chars[j - 1] == '>' {
                    None
                } else {
                    Some(depth)
                };
                i = j;
                continue;
            }
            if state.in_block_comment {
                match find_seq(&chars, i, "-->") {
                    Some(pos) => {
                        let e = pos + 3;
                        tokens.push(Token::new(i, e, TokenKind::Comment));
                        i = e;
                        state.in_block_comment = false;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::Comment));
                        i = n;
                    }
                }
                continue;
            }
            if starts_with(&chars, i, "<!--") {
                match find_seq(&chars, i + 4, "-->") {
                    Some(pos) => {
                        let e = pos + 3;
                        tokens.push(Token::new(i, e, TokenKind::Comment));
                        i = e;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::Comment));
                        state.in_block_comment = true;
                        i = n;
                    }
                }
                continue;
            }
            if starts_with(&chars, i, "<![CDATA[") {
                match find_seq(&chars, i + 9, "]]>") {
                    Some(pos) => {
                        let end = pos + 3;
                        tokens.push(Token::new(i, end, TokenKind::CData));
                        i = end;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::CData));
                        state.in_cdata = true;
                        i = n;
                    }
                }
                continue;
            }
            if chars[i] == '<' {
                if starts_with(&chars, i, "<!") {
                    let mut depth = 0u8;
                    let mut j = i + 2;
                    let mut ended = false;
                    while j < n {
                        match chars[j] {
                            '[' => depth = depth.saturating_add(1),
                            ']' => depth = depth.saturating_sub(1),
                            '>' if depth == 0 => {
                                j += 1;
                                ended = true;
                                break;
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Directive));
                    if !ended {
                        state.markup_declaration_depth = Some(depth);
                    }
                    i = j;
                    continue;
                }
                // PHP opening tag (but `<?xml` / processing instructions are
                // markup directives, not PHP).
                if starts_with(&chars, i, "<?") {
                    let is_php = starts_with_ascii_case_insensitive(&chars, i, "<?php")
                        || starts_with(&chars, i, "<?=");
                    if is_php {
                        let e = i + if starts_with_ascii_case_insensitive(&chars, i, "<?php") {
                            5
                        } else {
                            3
                        };
                        tokens.push(Token {
                            start: i,
                            end: e,
                            kind: TokenKind::QuestionMark,
                            embedded: Embedded::Php,
                        });
                        state.reset_embedded_code_state();
                        state.embedded = Embedded::Php;
                        i = e;
                        continue;
                    }
                    let end = find_seq(&chars, i + 2, "?>")
                        .map(|pos| pos + 2)
                        .unwrap_or_else(|| {
                            let mut j = i + 2;
                            while j < n && chars[j] != '>' {
                                j += 1;
                            }
                            if j < n { j + 1 } else { n }
                        });
                    tokens.push(Token::new(i, end, TokenKind::Directive));
                    i = end;
                    continue;
                }
                let is_close = chars.get(i + 1) == Some(&'/');
                let name_start = i + if is_close { 2 } else { 1 };
                if name_start >= n || !is_tag_name_start(chars[name_start]) {
                    tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    i += 1;
                    continue;
                }
                let mut k = name_start;
                while k < n && is_tag_name_char(chars[k]) {
                    k += 1;
                }
                let name: String = chars[name_start..k].iter().collect();
                if is_close {
                    let mut j = k;
                    while j < n && chars[j] != '>' {
                        j += 1;
                    }
                    if j < n {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::TagEnd));
                    i = j;
                    continue;
                }
                tokens.push(Token::new(i, k, TokenKind::Tag));
                i = k;
                let mut self_closing = false;
                let mut expect_value = false;
                while i < n {
                    let c = chars[i];
                    if c == '\n' || c == '\r' {
                        i += 1;
                        continue;
                    }
                    if c.is_whitespace() {
                        i += 1;
                        continue;
                    }
                    if c == '>' {
                        tokens.push(Token::new(i, i + 1, TokenKind::Tag));
                        i += 1;
                        break;
                    }
                    if c == '/' && i + 1 < n && chars[i + 1] == '>' {
                        tokens.push(Token::new(i, i + 2, TokenKind::Tag));
                        self_closing = true;
                        i += 2;
                        break;
                    }
                    if c == '=' {
                        tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                        expect_value = true;
                        i += 1;
                        continue;
                    }
                    if c == '"' || c == '\'' {
                        let (end, _) = self.scan_string(&chars, i, c, false);
                        let kind = if c == '"' {
                            TokenKind::String
                        } else {
                            TokenKind::Char
                        };
                        if end > i {
                            tokens.push(Token::new(i, end, kind));
                        }
                        i = end.max(i + 1);
                        expect_value = false;
                        continue;
                    }
                    if c == '/' {
                        tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                        i += 1;
                        expect_value = false;
                        continue;
                    }
                    let start = i;
                    let mut end = i + 1;
                    while end < n {
                        let ch = chars[end];
                        if ch.is_whitespace() || matches!(ch, '=' | '>' | '<' | '"' | '\'') {
                            break;
                        }
                        if ch == '/' && end + 1 < n && chars[end + 1] == '>' {
                            break;
                        }
                        end += 1;
                    }
                    let kind = if expect_value {
                        TokenKind::Value
                    } else {
                        TokenKind::Attribute
                    };
                    tokens.push(Token::new(start, end, kind));
                    i = end;
                    expect_value = false;
                }
                if !self_closing {
                    match name.to_ascii_lowercase().as_str() {
                        "script" => {
                            state.reset_embedded_code_state();
                            state.embedded = Embedded::Script;
                        }
                        "style" => {
                            state.reset_embedded_code_state();
                            state.embedded = Embedded::Style;
                        }
                        _ => {}
                    }
                }
                continue;
            }
            if chars[i] == '&' {
                let mut j = i + 1;
                if j < n && chars[j] == '#' {
                    j += 1;
                    if j < n && (chars[j] == 'x' || chars[j] == 'X') {
                        j += 1;
                    }
                }
                let name_start = j;
                while j < n && chars[j].is_ascii_alphanumeric() {
                    j += 1;
                }
                if j > name_start && j < n && chars[j] == ';' && j - i <= 32 {
                    tokens.push(Token::new(i, j + 1, TokenKind::Entity));
                    i = j + 1;
                } else {
                    i += 1;
                }
                continue;
            }
            i += 1;
        }
        (tokens, state)
    }
}

impl Lexer {
    /// Tokenize embedded code (`<script>` / `<style>` / `<?php ?>`) with
    /// comment / string / number rules; block comments carry across lines.
    pub(in crate::lexer) fn tokenize_embedded_code(
        &self,
        chars: &[char],
        start: usize,
        end: usize,
        state: &mut LexState,
        tokens: &mut Vec<Token>,
    ) {
        let embedded = state.embedded;
        let first_token = tokens.len();
        let seg = &chars[..end];
        let mut i = start;
        while i < end {
            if state.in_block_comment {
                match find_seq(seg, i, "*/") {
                    Some(pos) => {
                        tokens.push(Token::new(i, pos + 2, TokenKind::Comment));
                        i = pos + 2;
                        state.in_block_comment = false;
                    }
                    None => {
                        tokens.push(Token::new(i, end, TokenKind::Comment));
                        i = end;
                    }
                }
                continue;
            }
            let c = chars[i];
            if c == '/' && i + 1 < end && chars[i + 1] == '*' {
                match find_seq(seg, i + 2, "*/") {
                    Some(pos) => {
                        tokens.push(Token::new(i, pos + 2, TokenKind::Comment));
                        i = pos + 2;
                    }
                    None => {
                        tokens.push(Token::new(i, end, TokenKind::Comment));
                        state.in_block_comment = true;
                        i = end;
                    }
                }
                continue;
            }
            if c == '/'
                && i + 1 < end
                && chars[i + 1] == '/'
                && matches!(embedded, Embedded::Script | Embedded::Php)
            {
                tokens.push(Token::new(i, end, TokenKind::CommentLine));
                i = end;
                continue;
            }
            if c == '#' && embedded == Embedded::Php {
                tokens.push(Token::new(i, end, TokenKind::CommentLine));
                i = end;
                continue;
            }
            if c == '"' || c == '\'' {
                let (e, _) = self.scan_string(seg, i, c, false);
                tokens.push(Token::new(i, e, TokenKind::String));
                i = e;
                continue;
            }
            if c.is_ascii_digit() {
                let e = scan_number(seg, i);
                tokens.push(Token::new(i, e, TokenKind::Number));
                i = e;
                continue;
            }
            i += 1;
        }
        for token in &mut tokens[first_token..] {
            token.embedded = embedded;
        }
    }
}
