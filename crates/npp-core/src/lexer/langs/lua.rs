//! lua language tokenizer.

use crate::lexer::*;

impl Lexer {
    /// Scan a Lua identifier / keyword chain at `start`.
    ///
    /// Mirrors LexLua's dotted and colon-separated longest-match lookup:
    /// segments joined by `.` or `:` are accumulated into one identifier chain,
    /// the longest prefix matching a keyword list wins, and a later segment
    /// that is itself an `instre1` keyword stops the chain before the
    /// separator. Returns `(chain_len, matched_style, matched_len)` in
    /// character offsets from `start`.
    pub(in crate::lexer) fn scan_lua_identifier(
        &self,
        chars: &[char],
        start: usize,
    ) -> (usize, Option<TokenKind>, usize) {
        let mut ident = String::new();
        let mut pos = 0usize;
        let mut style: Option<TokenKind> = None;
        let mut word_end = 0usize;
        loop {
            let old = pos;
            let Some(&first) = chars.get(start + pos) else {
                break;
            };
            let mut seg = String::new();
            seg.push(first);
            pos += 1;
            let c_ident;
            loop {
                match chars.get(start + pos) {
                    Some(&c) if is_lua_word_char(c) => {
                        seg.push(c);
                        pos += 1;
                    }
                    Some(&c) => {
                        c_ident = c;
                        break;
                    }
                    None => {
                        c_ident = '\0';
                        break;
                    }
                }
            }
            if self.keywords.contains(&seg) && old > 0 {
                pos = old - 1;
                ident.pop();
                break;
            }
            ident.push_str(&seg);
            let new_style = if self.keywords.contains(&ident) {
                Some(TokenKind::Keyword)
            } else if self.keywords2.contains(&ident) {
                Some(TokenKind::Keyword2)
            } else if self.types.contains(&ident) {
                Some(TokenKind::Type)
            } else if self.types2.contains(&ident) {
                Some(TokenKind::Type2)
            } else if self.types3.contains(&ident) {
                Some(TokenKind::Type3)
            } else if self.types4.contains(&ident) {
                Some(TokenKind::Type4)
            } else if self.types5.contains(&ident) {
                Some(TokenKind::Type5)
            } else if self.types6.contains(&ident) {
                Some(TokenKind::Type6)
            } else if self.types7.contains(&ident) {
                Some(TokenKind::Type7)
            } else if self.types8.contains(&ident) {
                Some(TokenKind::Type8)
            } else {
                self.substyles
                    .iter()
                    .position(|set| set.contains(&ident))
                    .map(|index| TokenKind::Substyle(index as u8 + 1))
            };
            if let Some(kind) = new_style {
                style = Some(kind);
                word_end = pos;
            }
            if style == Some(TokenKind::Keyword) {
                break;
            }
            let next_after_sep = chars.get(start + pos + 1).copied().unwrap_or('\0');
            if (c_ident == '.' || c_ident == ':') && is_lua_word_start(next_after_sep) {
                ident.push(c_ident);
                pos += 1;
            } else {
                break;
            }
        }
        (pos, style, word_end)
    }
}

impl Lexer {
    /// Tokenize one line of Lua following Lexilla's `LexLua`.
    ///
    /// `--` starts a line comment (`COMMENT LINE`, or `COMMENT DOC` after a
    /// `---` line until code breaks the doc run) and `--[[…]]` / `--[=[…]=]`
    /// starts a long-bracket block comment (`COMMENT`). `[[…]]` / `[=[…]=]`
    /// are long-bracket literal strings (`LITERAL STRING`); delimiters match
    /// by `=` level and continue across lines. Double- and single-quoted
    /// strings (`STRING` / `CHARACTER`) support escapes, backslash line
    /// continuation and `\z` whitespace skipping; unclosed strings are
    /// `STRING EOL`. Numbers include hex, decimals, exponents and hex floats.
    /// Identifiers follow LexLua's dotted/colon chain lookup across
    /// `instre1` / `instre2` / `type1`..`type6` and `substyle1`..`substyle8`;
    /// `goto` labels and `::label::` constructs are `LABEL`. A leading `#!`
    /// line is a line comment and a `$` at column 0 is `PREPROCESSOR`.
    pub(in crate::lexer) fn tokenize_lua(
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
        let mut long_level = state.in_long_bracket;
        let mut long_comment = state.in_block_comment && long_level > 0;
        let mut string_quote = state.in_string;
        let mut string_ws = state.lua_string_ws && string_quote.is_some();
        let mut doc_comment = state.lua_doc_comment;
        let mut i = 0usize;

        if n == 0 {
            if string_quote.is_some() && !string_ws {
                string_quote = None;
                doc_comment = false;
            }
        } else {
            while i < n {
                if long_level > 0 {
                    let kind = if long_comment {
                        TokenKind::Comment
                    } else {
                        TokenKind::LiteralString
                    };
                    match find_long_bracket_close(&chars, i, long_level) {
                        Some(end) => {
                            tokens.push(Token::new(i, end, kind));
                            i = end;
                            long_level = 0;
                            long_comment = false;
                        }
                        None => {
                            tokens.push(Token::new(i, n, kind));
                            i = n;
                        }
                    }
                    continue;
                }
                if let Some(quote) = string_quote {
                    let base = if quote == '"' {
                        TokenKind::String
                    } else {
                        TokenKind::Char
                    };
                    let (end, outcome, next_ws) =
                        scan_lua_quoted_string(&chars, i, quote, string_ws);
                    match outcome {
                        LuaStringOutcome::Closed => {
                            tokens.push(Token::new(i, end, base));
                            string_quote = None;
                            string_ws = false;
                        }
                        LuaStringOutcome::Continued => {
                            tokens.push(Token::new(i, end, base));
                            string_quote = Some(quote);
                            string_ws = next_ws;
                        }
                        LuaStringOutcome::Eol => {
                            tokens.push(Token::new(i, end, TokenKind::StringEol));
                            string_quote = None;
                            string_ws = false;
                            doc_comment = false;
                        }
                    }
                    i = end;
                    continue;
                }

                let ch = chars[i];
                if i == 0 && n >= 2 && ch == '#' && chars[1] == '!' {
                    tokens.push(Token::new(0, n, TokenKind::CommentLine));
                    doc_comment = false;
                    break;
                }

                let is_number = ch.is_ascii_digit()
                    || (ch == '.' && chars.get(i + 1).is_some_and(|next| next.is_ascii_digit()));
                if is_number {
                    let start = i;
                    let mut j = if ch == '0'
                        && chars
                            .get(i + 1)
                            .is_some_and(|next| matches!(next, 'x' | 'X'))
                    {
                        i + 2
                    } else {
                        i + 1
                    };
                    let mut prev = chars[j - 1];
                    while j < n {
                        let c = chars[j];
                        if !is_lua_number_char(c) {
                            break;
                        }
                        if (c == '-' || c == '+') && !is_lua_exponent_char(prev) {
                            break;
                        }
                        prev = c;
                        j += 1;
                    }
                    tokens.push(Token::new(start, j, TokenKind::Number));
                    doc_comment = false;
                    i = j;
                    continue;
                }

                if is_lua_word_start(ch) {
                    let start = i;
                    let (chain_len, style, word_end) = self.scan_lua_identifier(&chars, start);
                    let end = start + chain_len;
                    if let Some(kind) = style {
                        let prefix_end = start + word_end;
                        if prefix_end > start {
                            tokens.push(Token::new(start, prefix_end, kind));
                        }
                        if end > prefix_end {
                            tokens.push(Token::new(prefix_end, end, TokenKind::Identifier));
                        }
                    } else if end > start {
                        tokens.push(Token::new(start, end, TokenKind::Identifier));
                    }
                    doc_comment = false;
                    let is_goto = style == Some(TokenKind::Keyword)
                        && word_end == 4
                        && chars.get(start..start + 4) == Some(&['g', 'o', 't', 'o'][..]);
                    i = end;
                    if is_goto {
                        let mut k = i;
                        while k < n && matches!(chars[k], ' ' | '\t') {
                            k += 1;
                        }
                        if k < n && is_lua_word_start(chars[k]) {
                            let label_start = k;
                            k += 1;
                            while k < n && is_lua_word_char(chars[k]) {
                                k += 1;
                            }
                            let label: String = chars[label_start..k].iter().collect();
                            let kind = if self.keywords.contains(&label) {
                                TokenKind::Keyword
                            } else {
                                TokenKind::Label
                            };
                            tokens.push(Token::new(label_start, k, kind));
                            i = k;
                        }
                    }
                    continue;
                }

                if ch == '"' || ch == '\'' {
                    let quote = ch;
                    let kind = if quote == '"' {
                        TokenKind::String
                    } else {
                        TokenKind::Char
                    };
                    doc_comment = false;
                    let (end, outcome, ws) = scan_lua_quoted_string(&chars, i + 1, quote, false);
                    match outcome {
                        LuaStringOutcome::Closed => {
                            tokens.push(Token::new(i, end, kind));
                            string_quote = None;
                            string_ws = false;
                        }
                        LuaStringOutcome::Continued => {
                            tokens.push(Token::new(i, end, kind));
                            string_quote = Some(quote);
                            string_ws = ws;
                        }
                        LuaStringOutcome::Eol => {
                            tokens.push(Token::new(i, end, TokenKind::StringEol));
                            string_quote = None;
                            string_ws = false;
                        }
                    }
                    i = end;
                    continue;
                }

                if ch == '['
                    && let Some((level, body_start)) = scan_long_bracket_open(&chars, i)
                {
                    doc_comment = false;
                    match find_long_bracket_close(&chars, body_start, level) {
                        Some(end) => {
                            tokens.push(Token::new(i, end, TokenKind::LiteralString));
                            i = end;
                        }
                        None => {
                            tokens.push(Token::new(i, n, TokenKind::LiteralString));
                            long_level = level;
                            long_comment = false;
                            i = n;
                        }
                    }
                    continue;
                }
                if ch == '[' {
                    tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    doc_comment = false;
                    i += 1;
                    continue;
                }

                if ch == '-' && chars.get(i + 1) == Some(&'-') {
                    let third = chars.get(i + 2).copied();
                    if third == Some('[')
                        && let Some((level, body_start)) = scan_long_bracket_open(&chars, i + 2)
                    {
                        doc_comment = false;
                        match find_long_bracket_close(&chars, body_start, level) {
                            Some(end) => {
                                tokens.push(Token::new(i, end, TokenKind::Comment));
                                i = end;
                            }
                            None => {
                                tokens.push(Token::new(i, n, TokenKind::Comment));
                                long_level = level;
                                long_comment = true;
                                i = n;
                            }
                        }
                        continue;
                    }
                    if third == Some('-') {
                        tokens.push(Token::new(i, n, TokenKind::CommentDoc));
                        doc_comment = true;
                    } else if doc_comment {
                        tokens.push(Token::new(i, n, TokenKind::CommentDoc));
                    } else {
                        tokens.push(Token::new(i, n, TokenKind::CommentLine));
                    }
                    break;
                }

                if ch == ':' && chars.get(i + 1) == Some(&':') {
                    let after_open = i + 2;
                    let mut ln = after_open;
                    while ln < n && matches!(chars[ln], ' ' | '\t') {
                        ln += 1;
                    }
                    let ws1 = ln - after_open;
                    if ln < n && is_lua_word_start(chars[ln]) {
                        let label_start = ln;
                        ln += 1;
                        while ln < n && is_lua_word_char(chars[ln]) {
                            ln += 1;
                        }
                        let label_end = ln;
                        let label: String = chars[label_start..label_end].iter().collect();
                        if !self.keywords.contains(&label) {
                            let mut close = label_end;
                            while close < n && matches!(chars[close], ' ' | '\t') {
                                close += 1;
                            }
                            if chars.get(close) == Some(&':') && chars.get(close + 1) == Some(&':')
                            {
                                doc_comment = false;
                                let ws2 = close - label_end;
                                if ws1 == 0 && ws2 == 0 {
                                    tokens.push(Token::new(i, close + 2, TokenKind::Label));
                                } else {
                                    tokens.push(Token::new(i, i + 2, TokenKind::Label));
                                    tokens.push(Token::new(
                                        label_start,
                                        label_end,
                                        TokenKind::Label,
                                    ));
                                    tokens.push(Token::new(close, close + 2, TokenKind::Label));
                                }
                                i = close + 2;
                                continue;
                            }
                        }
                    }
                    tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    tokens.push(Token::new(i + 1, i + 2, TokenKind::Operator));
                    doc_comment = false;
                    i += 2;
                    continue;
                }

                if i == 0 && ch == '$' {
                    tokens.push(Token::new(i, n, TokenKind::Preprocessor));
                    doc_comment = false;
                    break;
                }

                if is_lua_operator(ch) {
                    tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    doc_comment = false;
                    i += 1;
                    continue;
                }

                i += 1;
            }
        }

        state.in_long_bracket = long_level;
        state.in_block_comment = long_level > 0 && long_comment;
        state.in_string = string_quote;
        state.lua_string_ws = string_quote.is_some() && string_ws;
        state.lua_doc_comment = doc_comment;
        (tokens, state)
    }
}
