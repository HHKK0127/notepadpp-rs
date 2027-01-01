//! caml (OCaml / Standard ML) language tokenizer.
//!
//! Ports Lexilla `LexCaml`. The `lexer.caml.magic` (`@rc` magic comments)
//! option is not wired; its upstream default is 0.

use crate::lexer::*;

/// Whether `ch` starts a LexCaml identifier (`iscamlf`: ASCII letter or `_`).
pub(in crate::lexer) fn is_caml_word_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_'
}

/// Whether `ch` continues a LexCaml identifier (`iscaml`: ASCII alphanumeric
/// or `_`).
pub(in crate::lexer) fn is_caml_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// Whether `ch` continues an identifier, tag or quoted word (`iscaml` or the
/// OCaml `'` identifier character).
pub(in crate::lexer) fn is_caml_word_cont(ch: char) -> bool {
    is_caml_word_char(ch) || ch == '\''
}

/// Lexilla `IsASpace`: space or `\t`..`\r`.
pub(in crate::lexer) fn is_caml_space(ch: char) -> bool {
    ch == ' ' || ('\t'..='\r').contains(&ch)
}

/// Lexilla `IsADigit(ch, base)` for the bases LexCaml uses (2, 8, 10, 16).
pub(in crate::lexer) fn is_caml_digit(ch: char, base: u32) -> bool {
    if base <= 10 {
        ch >= '0' && (ch as u32) < '0' as u32 + base
    } else {
        ch.is_ascii_digit()
            || (ch >= 'A' && (ch as u32) < 'A' as u32 + base - 10)
            || (ch >= 'a' && (ch as u32) < 'a' as u32 + base - 10)
    }
}

/// Whether `ch` starts a LexCaml operator (prefix/infix symbol, bracket,
/// `;,:.#`, and SML's extra `\` / `` ` `` identifier characters).
pub(in crate::lexer) fn is_caml_operator_start(ch: char, is_sml: bool) -> bool {
    matches!(
        ch,
        '!' | '?'
            | '~'
            | '='
            | '<'
            | '>'
            | '@'
            | '^'
            | '|'
            | '&'
            | '+'
            | '-'
            | '*'
            | '/'
            | '$'
            | '%'
            | '('
            | ')'
            | '['
            | ']'
            | '{'
            | '}'
            | ';'
            | ','
            | ':'
            | '.'
            | '#'
    ) || (is_sml && matches!(ch, '\\' | '`'))
}

/// Whether `ch` continues an active LexCaml operator token.
pub(in crate::lexer) fn is_caml_operator_cont(ch: char, is_sml: bool) -> bool {
    matches!(
        ch,
        '!' | '$'
            | '%'
            | '&'
            | '*'
            | '+'
            | '-'
            | '.'
            | '/'
            | ':'
            | '<'
            | '='
            | '>'
            | '?'
            | '@'
            | '^'
            | '|'
            | '~'
    ) || (is_sml && matches!(ch, '\\' | '`'))
}

/// Token kind for an open comment nesting level (`levels` is 1 for the outer
/// comment, 2 for the first nested comment, ...).
pub(in crate::lexer) fn caml_comment_kind(levels: u32) -> TokenKind {
    match levels {
        0 | 1 => TokenKind::Comment,
        2 => TokenKind::CommentLine,
        3 => TokenKind::CommentDoc,
        _ => TokenKind::CommentLineDoc,
    }
}

impl CamlWhiteOuter {
    /// Token kind of the literal wrapping an SML whitespace escape.
    fn token_kind(self) -> TokenKind {
        match self {
            CamlWhiteOuter::String => TokenKind::String,
            CamlWhiteOuter::Char => TokenKind::Char,
        }
    }
}

/// Scan a Caml number starting at `start` (an ASCII digit).
///
/// OCaml accepts `0b` / `0o` / `0x` prefixes (either case), `_` separators,
/// `l`/`L`/`n` suffixes, decimal points and signed decimal exponents. SML
/// accepts `0w` word prefixes, lowercase `0x` and `~` as the exponent sign,
/// without OCaml's underscores or suffixes.
pub(in crate::lexer) fn scan_caml_number(chars: &[char], start: usize, is_sml: bool) -> usize {
    let n = chars.len();
    let mut base = 10u32;
    let mut pos = start + 1;
    if chars[start] == '0' {
        if is_sml {
            if chars.get(start + 1) == Some(&'w') {
                pos = start + 2;
                if chars.get(start + 2) == Some(&'x') {
                    base = 16;
                    pos = start + 3;
                }
            } else if chars.get(start + 1) == Some(&'x') {
                base = 16;
                pos = start + 2;
            }
        } else if let Some(&prefix) = chars.get(start + 1) {
            let prefix_base = match prefix {
                'b' | 'B' => 2,
                'o' | 'O' => 8,
                'x' | 'X' => 16,
                _ => 0,
            };
            if prefix_base != 0 {
                base = prefix_base;
                pos = start + 2;
            }
        }
    }
    while pos < n {
        let ch = chars[pos];
        let prev = chars[pos - 1];
        if (!is_sml && ch == '_') || is_caml_digit(ch, base) {
            pos += 1;
            continue;
        }
        if !is_sml && matches!(ch, 'l' | 'L' | 'n') && (prev == '_' || is_caml_digit(prev, base)) {
            pos += 1;
            continue;
        }
        if base == 10 {
            if ch == '.' && ((!is_sml && prev == '_') || is_caml_digit(prev, 10)) {
                pos += 1;
                continue;
            }
            if matches!(ch, 'e' | 'E')
                && ((!is_sml && (prev == '.' || prev == '_')) || is_caml_digit(prev, 10))
            {
                pos += 1;
                continue;
            }
            if ((!is_sml && matches!(ch, '+' | '-')) || (is_sml && ch == '~'))
                && matches!(prev, 'e' | 'E')
            {
                pos += 1;
                continue;
            }
        }
        break;
    }
    pos
}

/// Scan an OCaml double-quoted string starting at `token_start` (`token_start`
/// may precede `pos` when resuming a string carried from the previous line, or
/// when resuming after an embedded whitespace gap). Returns the index after the
/// consumed text and whether the string is still open at the line end.
pub(in crate::lexer) fn scan_caml_ocaml_string(
    chars: &[char],
    token_start: usize,
    mut pos: usize,
    mut prev: char,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let n = chars.len();
    while pos < n {
        let ch = chars[pos];
        if ch == '\\' && prev == '\\' {
            // LexCaml pairs backslashes by blanking the second one so the
            // following quote sees an ordinary previous character.
            prev = ' ';
            pos += 1;
            continue;
        }
        if ch == '"' && prev != '\\' {
            tokens.push(Token::new(token_start, pos + 1, TokenKind::String));
            return (pos + 1, false);
        }
        prev = ch;
        pos += 1;
    }
    if n > token_start {
        tokens.push(Token::new(token_start, n, TokenKind::String));
    }
    (n, true)
}

/// Scan an SML string or `#"..."` character literal starting at `token_start`
/// with `pos` at its first content character. Handles SML embedded `\ ... \`
/// whitespace escapes (styled `SCE_CAML_WHITE`, which has no bundled
/// `WordsStyle` so the gap emits no token). Returns the index after the
/// consumed text and whether an SML whitespace escape is still open at line
/// end.
pub(in crate::lexer) fn scan_caml_sml_literal(
    chars: &[char],
    outer: CamlWhiteOuter,
    token_start: usize,
    mut pos: usize,
    mut prev: char,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let n = chars.len();
    let kind = outer.token_kind();
    let mut seg_start = token_start;
    while pos < n {
        let ch = chars[pos];
        if ch == '\\' && prev != '\\' {
            let next = chars.get(pos + 1).copied().unwrap_or('\n');
            if is_caml_space(next) {
                if pos > seg_start {
                    tokens.push(Token::new(seg_start, pos, kind));
                }
                let mut close = pos + 1;
                while close < n && chars[close] != '\\' {
                    close += 1;
                }
                if close < n {
                    pos = close + 1;
                    // Include the closing backslash in the resumed outer
                    // literal token (the bundled table has no WHITE style).
                    seg_start = close;
                    // The closing backslash is blanked by upstream, so the
                    // next character sees a space rather than a backslash.
                    prev = ' ';
                    continue;
                }
                return (n, true);
            }
        }
        if ch == '\\' && prev == '\\' {
            prev = ' ';
            pos += 1;
            continue;
        }
        if ch == '"' && prev != '\\' {
            tokens.push(Token::new(seg_start, pos + 1, kind));
            return (pos + 1, false);
        }
        prev = ch;
        pos += 1;
    }
    if pos > seg_start {
        tokens.push(Token::new(seg_start, pos, kind));
    }
    (n, false)
}

/// Resume an SML whitespace escape carried from the previous line, returning
/// the index after the consumed text and whether it is still open.
pub(in crate::lexer) fn resume_caml_sml_white(
    chars: &[char],
    outer: CamlWhiteOuter,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let n = chars.len();
    let mut close = 0usize;
    while close < n && chars[close] != '\\' {
        close += 1;
    }
    if close == n {
        return (n, true);
    }
    let after = close + 1;
    if after == n {
        tokens.push(Token::new(close, n, outer.token_kind()));
        return (n, false);
    }
    scan_caml_sml_literal(chars, outer, close, after, ' ', tokens)
}

/// Scan an open comment starting with its first content character at
/// `scan_start`. `levels` is the number of currently open `(*` levels (1 for
/// the outermost). `seg_start` is where the current level's token started.
/// Returns the index after the consumed text and the remaining open levels (0
/// when the comment closed).
pub(in crate::lexer) fn scan_caml_comment(
    chars: &[char],
    seg_start: usize,
    scan_start: usize,
    mut levels: u32,
    mut prev: char,
    tokens: &mut Vec<Token>,
) -> (usize, u32) {
    let n = chars.len();
    let mut seg_start = seg_start;
    let mut pos = scan_start;
    while pos < n {
        let ch = chars[pos];
        if ch == '(' && chars.get(pos + 1) == Some(&'*') {
            if pos > seg_start {
                tokens.push(Token::new(seg_start, pos, caml_comment_kind(levels)));
            }
            levels += 1;
            seg_start = pos;
            pos += 2;
            prev = ' ';
            continue;
        }
        if ch == ')' && prev == '*' {
            tokens.push(Token::new(seg_start, pos + 1, caml_comment_kind(levels)));
            pos += 1;
            if levels > 1 {
                levels -= 1;
                seg_start = pos;
                prev = ')';
                continue;
            }
            return (pos, 0);
        }
        prev = ch;
        pos += 1;
    }
    if n > seg_start {
        tokens.push(Token::new(seg_start, n, caml_comment_kind(levels)));
    }
    (n, levels)
}

/// Scan an operator token starting at `start`.
///
/// Operator continuation characters stay in the token; `)`, `]`, `}`, `;` and
/// `,` terminate inclusively, and a `)` / `]` that closes an immediately
/// preceding `(` / `[` promotes the whole operator token to a keyword
/// (`()` and `[]` are keyword tokens in LexCaml).
pub(in crate::lexer) fn scan_caml_operator(
    chars: &[char],
    start: usize,
    is_sml: bool,
) -> (usize, TokenKind) {
    let n = chars.len();
    let mut end = start + 1;
    while end < n && is_caml_operator_cont(chars[end], is_sml) {
        end += 1;
    }
    if end < n && matches!(chars[end], ')' | ']' | '}' | ';' | ',') {
        let terminator = chars[end];
        let prev = chars[end - 1];
        end += 1;
        if (terminator == ')' && prev == '(') || (terminator == ']' && prev == '[') {
            return (end, TokenKind::Keyword);
        }
    }
    (end, TokenKind::Operator)
}

impl Lexer {
    /// Tokenize one line of OCaml / Standard ML following Lexilla's
    /// `LexCaml`.
    ///
    /// The language is OCaml unless the primary keyword list (`instre1`)
    /// contains `andalso`, in which case SML rules apply (`#"..."` character
    /// literals, `#` operators, `0w` numbers, no OCaml tags, line directives,
    /// char literals or multi-line strings). `(* ... *)` comments nest
    /// arbitrarily; each nesting level maps to `COMMENT`, `COMMENT LINE`,
    /// `COMMENT DOC`, then `COMMENT LINE DOC`. OCaml strings carry across
    /// lines through [`LexState::caml_in_string`]; SML whitespace escapes
    /// carry through [`LexState::caml_sml_white`].
    pub(in crate::lexer) fn tokenize_caml(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        while chars.last().is_some_and(|ch| matches!(*ch, '\r' | '\n')) {
            chars.pop();
        }
        let n = chars.len();
        let is_sml = self.keywords.contains("andalso");
        let mut tokens = Vec::new();
        let mut i = 0usize;

        let carried_comment = state.caml_comment_depth;
        let carried_string = state.caml_in_string && !is_sml;
        let carried_white = state.caml_sml_white;

        if carried_comment > 0 {
            let (end, depth) = scan_caml_comment(&chars, 0, 0, carried_comment, '\n', &mut tokens);
            i = end;
            if depth > 0 {
                state.caml_comment_depth = depth;
                state.caml_in_string = false;
                state.caml_sml_white = None;
                return (tokens, state);
            }
        } else if let Some(outer) = carried_white {
            let (end, still_white) = resume_caml_sml_white(&chars, outer, &mut tokens);
            i = end;
            if still_white {
                state.caml_comment_depth = 0;
                state.caml_in_string = false;
                state.caml_sml_white = Some(outer);
                return (tokens, state);
            }
        } else if carried_string {
            let (end, still_open) = scan_caml_ocaml_string(&chars, 0, 0, '\n', &mut tokens);
            i = end;
            if still_open {
                state.caml_comment_depth = 0;
                state.caml_in_string = true;
                state.caml_sml_white = None;
                return (tokens, state);
            }
        }

        while i < n {
            let ch = chars[i];
            if is_caml_word_start(ch) {
                let start = i;
                let mut end = i + 1;
                while end < n && is_caml_word_cont(chars[end]) {
                    end += 1;
                }
                let kind = if end - start < 24 {
                    let word: String = chars[start..end].iter().collect();
                    self.classify_caml_identifier(&word)
                } else {
                    TokenKind::Identifier
                };
                tokens.push(Token::new(start, end, kind));
                i = end;
                continue;
            }
            if !is_sml
                && ch == '`'
                && chars
                    .get(i + 1)
                    .is_some_and(|next| is_caml_word_start(*next))
            {
                let start = i;
                let mut end = i + 1;
                while end < n && is_caml_word_cont(chars[end]) {
                    end += 1;
                }
                tokens.push(Token::new(start, end, TokenKind::TagName));
                i = end;
                continue;
            }
            if !is_sml && ch == '#' && chars.get(i + 1).is_some_and(|next| next.is_ascii_digit()) {
                let start = i;
                let mut end = i + 1;
                while end < n && chars[end].is_ascii_digit() {
                    end += 1;
                }
                tokens.push(Token::new(start, end, TokenKind::LineNum));
                i = end;
                continue;
            }
            if ch.is_ascii_digit() {
                let end = scan_caml_number(&chars, i, is_sml);
                tokens.push(Token::new(i, end, TokenKind::Number));
                i = end;
                continue;
            }
            if !is_sml && ch == '\'' {
                i = self.scan_caml_ocaml_char(&chars, i, &mut tokens);
                continue;
            }
            if is_sml && ch == '#' && chars.get(i + 1) == Some(&'"') {
                let (end, white_open) =
                    scan_caml_sml_literal(&chars, CamlWhiteOuter::Char, i, i + 2, '"', &mut tokens);
                if white_open {
                    state.caml_comment_depth = 0;
                    state.caml_in_string = false;
                    state.caml_sml_white = Some(CamlWhiteOuter::Char);
                    return (tokens, state);
                }
                i = end;
                continue;
            }
            if ch == '"' {
                if is_sml {
                    let (end, white_open) = scan_caml_sml_literal(
                        &chars,
                        CamlWhiteOuter::String,
                        i,
                        i + 1,
                        '"',
                        &mut tokens,
                    );
                    if white_open {
                        state.caml_comment_depth = 0;
                        state.caml_in_string = false;
                        state.caml_sml_white = Some(CamlWhiteOuter::String);
                        return (tokens, state);
                    }
                    i = end;
                    continue;
                }
                let (end, still_open) = scan_caml_ocaml_string(&chars, i, i + 1, '"', &mut tokens);
                if still_open {
                    state.caml_comment_depth = 0;
                    state.caml_in_string = true;
                    state.caml_sml_white = None;
                    return (tokens, state);
                }
                i = end;
                continue;
            }
            if ch == '(' && chars.get(i + 1) == Some(&'*') {
                let (end, depth) = scan_caml_comment(&chars, i, i + 2, 1, ' ', &mut tokens);
                if depth > 0 {
                    state.caml_comment_depth = depth;
                    state.caml_in_string = false;
                    state.caml_sml_white = None;
                    return (tokens, state);
                }
                i = end;
                continue;
            }
            if is_caml_operator_start(ch, is_sml) {
                let (end, kind) = scan_caml_operator(&chars, i, is_sml);
                tokens.push(Token::new(i, end, kind));
                i = end;
                continue;
            }
            i += 1;
        }

        state.caml_comment_depth = 0;
        state.caml_in_string = false;
        state.caml_sml_white = None;
        (tokens, state)
    }
}

impl Lexer {
    /// Classify an OCaml / SML identifier using LexCaml word-list order.
    ///
    /// `instre1` (`keywords`) matches as [`TokenKind::Keyword`], `instre2`
    /// (`keywords2`) as [`TokenKind::Keyword2`], and `type1` (`types`) as
    /// [`TokenKind::Type`]. A lone `_` is always a keyword, matching
    /// LexCaml's special case.
    pub(in crate::lexer) fn classify_caml_identifier(&self, word: &str) -> TokenKind {
        if word == "_" || self.keywords.contains(word) {
            TokenKind::Keyword
        } else if self.keywords2.contains(word) {
            TokenKind::Keyword2
        } else if self.types.contains(word) {
            TokenKind::Type
        } else {
            TokenKind::Identifier
        }
    }

    /// Scan an OCaml character literal or type variable starting at `start`
    /// (`'`).
    ///
    /// Only a closed `'x'` / escaped `'\n'` / `'\\'` becomes
    /// [`TokenKind::Char`]; an unclosed `'a`, `'ab'` or `'` at line end is
    /// reclassified as an identifier like LexCaml's `SCE_CAML_CHAR` fallback.
    fn scan_caml_ocaml_char(&self, chars: &[char], start: usize, tokens: &mut Vec<Token>) -> usize {
        let n = chars.len();
        let mut pos = start + 1;
        let mut prev = '\'';
        let mut ch_lit = false;
        while pos < n {
            let ch = chars[pos];
            if ch == '\\' {
                ch_lit = true;
                prev = if prev == '\\' { ' ' } else { '\\' };
                pos += 1;
                continue;
            }
            if ch == '\'' && prev != '\\' {
                tokens.push(Token::new(start, pos + 1, TokenKind::Char));
                return pos + 1;
            }
            if !ch_lit && pos - start >= 2 {
                let mut end = pos;
                while end < n && is_caml_word_cont(chars[end]) {
                    end += 1;
                }
                let kind = if end - start < 24 {
                    let word: String = chars[start..end].iter().collect();
                    self.classify_caml_identifier(&word)
                } else {
                    TokenKind::Identifier
                };
                tokens.push(Token::new(start, end, kind));
                return end;
            }
            prev = ch;
            pos += 1;
        }
        tokens.push(Token::new(start, n, TokenKind::Identifier));
        n
    }
}
