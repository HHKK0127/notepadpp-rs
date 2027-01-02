//! haskell language tokenizer.
//!
//! Ports the line-based tokenization of Lexilla's `LexHaskell` for the
//! `haskell` language (not `literatehaskell`). The upstream option defaults
//! are used: `lexer.haskell.allow.hash` and `lexer.haskell.allow.quotes` are
//! enabled, `lexer.haskell.allow.questionmark` is disabled,
//! `lexer.haskell.import.safe` and `lexer.haskell.cpp` are enabled, and
//! `styling.within.preprocessor` is disabled. The five boolean options are
//! read from the process-wide runtime settings
//! (`set_haskell_allow_hash` / `set_haskell_allow_quotes` /
//! `set_haskell_allow_questionmark` / `set_haskell_import_safe` /
//! `set_haskell_cpp`) at lexer construction time.

use crate::lexer::*;

/// Whether `ch` is a Haskell letter (upstream `IsHaskellLetter`).
fn is_haskell_letter(ch: char) -> bool {
    ch.is_alphabetic()
}

/// Whether `ch` is an uppercase Haskell letter (upstream `IsHaskellUpperCase`).
fn is_haskell_upper(ch: char) -> bool {
    ch.is_uppercase()
}

/// Whether `ch` continues a Haskell identifier (upstream `IsHaskellAlphaNumeric`).
fn is_haskell_alphanumeric(ch: char) -> bool {
    ch.is_alphanumeric()
}

/// Whether `ch` is a non-ASCII Haskell symbol (upstream `u_IsHaskellSymbol`).
fn is_haskell_symbol(ch: char) -> bool {
    !ch.is_ascii() && !ch.is_alphanumeric() && !ch.is_whitespace() && !ch.is_control()
}

/// Whether `ch` is an ASCII Haskell operator character
/// (upstream `IsAnHaskellOperatorChar`).
fn is_haskell_operator_char(ch: char) -> bool {
    if ch.is_ascii() {
        matches!(
            ch,
            '!' | '#'
                | '$'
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
                | '\\'
        )
    } else {
        is_haskell_symbol(ch)
    }
}

/// Whether `ch` starts a Haskell identifier (upstream `IsAHaskellWordStart`).
fn is_haskell_word_start(ch: char) -> bool {
    is_haskell_letter(ch) || ch == '_'
}

/// Whether `ch` continues a Haskell identifier (upstream `IsAHaskellWordChar`).
fn is_haskell_word_char(ch: char) -> bool {
    is_haskell_alphanumeric(ch) || ch == '_' || ch == '\''
}

/// Whether `ch` is a digit in `base` (matching Scintilla's `IsADigit`).
fn is_haskell_digit(ch: char, base: u32) -> bool {
    match base {
        2 => matches!(ch, '0' | '1'),
        8 => matches!(ch, '0'..='7'),
        10 => ch.is_ascii_digit(),
        16 => ch.is_ascii_hexdigit(),
        _ => false,
    }
}

/// Token kind for an open block comment at `depth` (`nestLevel >= 1`),
/// mirroring `CommentBlockStyleFromNestLevel`: styles cycle every 3 levels.
fn haskell_comment_kind(depth: u32) -> TokenKind {
    match depth.saturating_sub(1) % 3 {
        0 => TokenKind::CommentBlock,
        1 => TokenKind::CommentBlock2,
        _ => TokenKind::CommentBlock3,
    }
}

/// Scan Haskell block comment content starting at `pos` with `depth` open
/// nesting levels. `seg_start` is the start of the unflushed current style
/// segment. Returns the index just after the closing `-}` when balanced, or
/// `None` when the comment remains open at end of line (leaving `depth`
/// updated and the remaining segment emitted).
fn scan_haskell_comment_body(
    chars: &[char],
    mut seg_start: usize,
    mut pos: usize,
    depth: &mut u32,
    tokens: &mut Vec<Token>,
) -> Option<usize> {
    let n = chars.len();
    while pos < n {
        if chars[pos] == '{' && chars.get(pos + 1) == Some(&'-') {
            if pos > seg_start {
                tokens.push(Token::new(seg_start, pos, haskell_comment_kind(*depth)));
            }
            *depth = depth.saturating_add(1);
            seg_start = pos;
            pos += 2;
            continue;
        }
        if chars[pos] == '-' && chars.get(pos + 1) == Some(&'}') {
            let close_end = pos + 2;
            if close_end > seg_start {
                tokens.push(Token::new(
                    seg_start,
                    close_end,
                    haskell_comment_kind(*depth),
                ));
            }
            *depth -= 1;
            if *depth == 0 {
                return Some(close_end);
            }
            seg_start = close_end;
            pos = close_end;
            continue;
        }
        pos += 1;
    }
    if n > seg_start {
        tokens.push(Token::new(seg_start, n, haskell_comment_kind(*depth)));
    }
    None
}

/// Scan a Haskell double-quoted string; `body_start` is the index after the
/// opening quote (or 0 for a continued string line). `magic_hash` is
/// `lexer.haskell.allow.hash`.
/// Returns `(end, kind, continued)`: `continued` is true for a trailing
/// unescaped backslash that carries the string onto the next line.
fn scan_haskell_string(
    chars: &[char],
    body_start: usize,
    magic_hash: bool,
) -> (usize, TokenKind, bool) {
    let n = chars.len();
    let mut pos = body_start;
    while pos < n {
        let ch = chars[pos];
        if ch == '"' {
            let mut end = pos + 1;
            if magic_hash && chars.get(end) == Some(&'#') {
                end += 1;
            }
            return (end, TokenKind::String, false);
        }
        if ch == '\\' {
            if pos + 1 >= n {
                return (n, TokenKind::String, true);
            }
            pos += 2;
            continue;
        }
        pos += 1;
    }
    (n, TokenKind::StringEol, false)
}

/// Scan a Haskell character literal starting at the opening quote `start`.
/// `magic_hash` is `lexer.haskell.allow.hash`.
fn scan_haskell_character(chars: &[char], start: usize, magic_hash: bool) -> (usize, TokenKind) {
    let n = chars.len();
    let mut pos = start + 1;
    while pos < n {
        if chars[pos] == '\'' {
            let mut end = pos + 1;
            if magic_hash && chars.get(end) == Some(&'#') {
                end += 1;
            }
            return (end, TokenKind::Char);
        }
        if chars[pos] == '\\' {
            if pos + 1 >= n {
                return (n, TokenKind::StringEol);
            }
            pos += 2;
            continue;
        }
        pos += 1;
    }
    (n, TokenKind::StringEol)
}

/// Scan a Haskell numeric literal starting at `start` (a digit). Handles
/// decimal, `0x`/`0X` hex, `0o`/`0O` octal, `0b`/`0B` binary (an extension
/// over current upstream `LexHaskell`), fractional parts and `e` exponents,
/// plus up to two trailing `#` magic hashes. `magic_hash` is
/// `lexer.haskell.allow.hash`.
fn scan_haskell_number(chars: &[char], start: usize, magic_hash: bool) -> usize {
    let n = chars.len();
    let mut pos = start;
    let mut base = 10u32;
    let mut dot = true;
    if chars[pos] == '0' {
        match chars.get(pos + 1) {
            Some('x' | 'X') => {
                base = 16;
                dot = false;
                pos += 2;
            }
            Some('o' | 'O') => {
                base = 8;
                dot = false;
                pos += 2;
            }
            Some('b' | 'B') => {
                base = 2;
                dot = false;
                pos += 2;
            }
            _ => pos += 1,
        }
    } else {
        pos += 1;
    }
    while pos < n {
        let ch = chars[pos];
        if is_haskell_digit(ch, base) {
            pos += 1;
            continue;
        }
        if ch == '.'
            && dot
            && chars
                .get(pos + 1)
                .is_some_and(|next| is_haskell_digit(*next, base))
        {
            pos += 2;
            dot = false;
            continue;
        }
        if base == 10
            && (ch == 'e' || ch == 'E')
            && chars
                .get(pos + 1)
                .is_some_and(|next| next.is_ascii_digit() || *next == '+' || *next == '-')
        {
            pos += 1;
            if pos < n && (chars[pos] == '+' || chars[pos] == '-') {
                pos += 1;
            }
            continue;
        }
        if magic_hash && ch == '#' {
            pos += 1;
            if pos < n && chars[pos] == '#' {
                pos += 1;
            }
        }
        break;
    }
    pos
}

impl Lexer {
    /// Scan an operator run starting at `op_start`; the token starts at
    /// `segment_start` (which may include a promoted `'` or leading dashes).
    fn scan_haskell_operator(
        &self,
        chars: &[char],
        segment_start: usize,
        op_start: usize,
        already_in_operator: bool,
        tokens: &mut Vec<Token>,
    ) -> usize {
        let n = chars.len();
        let first_is_colon = chars[op_start] == ':';
        let next = chars.get(op_start + 1).copied();
        let rel2 = chars.get(op_start + 2).copied();
        let mut kind = if first_is_colon
            && !already_in_operator
            && !(next == Some(':') && !rel2.is_some_and(is_haskell_operator_char))
        {
            TokenKind::Capital
        } else {
            TokenKind::Operator
        };
        let mut pos = op_start;
        while pos < n && is_haskell_operator_char(chars[pos]) {
            pos += 1;
        }
        let text: String = chars[segment_start..pos].iter().collect();
        if self.types.contains(&text) {
            kind = TokenKind::ReservedOperator;
        }
        tokens.push(Token::new(segment_start, pos, kind));
        pos
    }

    /// Scan a Haskell identifier starting at `word_start`; the token starts at
    /// `token_start` (which can include a leading `'` for promoted/quoted
    /// names). Returns the end index, token kind and next keyword mode.
    fn scan_haskell_identifier(
        &self,
        chars: &[char],
        token_start: usize,
        word_start: usize,
        mode: HaskellKeywordMode,
    ) -> (usize, TokenKind, HaskellKeywordMode) {
        let n = chars.len();
        let mut style_capital = is_haskell_upper(chars[word_start]);
        let mut pos = word_start + 1;
        let mut base_kind = None;
        while pos < n {
            let ch = chars[pos];
            if is_haskell_word_char(ch) {
                pos += 1;
                continue;
            }
            if ch == '.' && style_capital {
                let next = chars.get(pos + 1).copied();
                if next.is_some_and(is_haskell_upper) {
                    pos += 1;
                    style_capital = true;
                    continue;
                }
                if next.is_some_and(is_haskell_word_start) {
                    pos += 1;
                    style_capital = false;
                    continue;
                }
                if next.is_some_and(is_haskell_operator_char) {
                    pos += 1;
                    let first_op = chars[pos];
                    pos += 1;
                    while pos < n && is_haskell_operator_char(chars[pos]) {
                        pos += 1;
                    }
                    base_kind = Some(if first_op == ':' {
                        TokenKind::Capital
                    } else {
                        TokenKind::Operator
                    });
                    break;
                }
                break;
            }
            break;
        }
        if self.haskell_allow_hash {
            while pos < n && chars[pos] == '#' {
                pos += 1;
            }
        }
        let text: String = chars[token_start..pos].iter().collect();
        let initial = base_kind.unwrap_or(if style_capital {
            TokenKind::Capital
        } else {
            TokenKind::Identifier
        });
        let (kind, new_mode) = self.classify_haskell_identifier(&text, initial, mode);
        (pos, kind, new_mode)
    }

    /// Classify a Haskell identifier/word exactly like `LexHaskell`'s
    /// `IDENTIFIER` state, including its keyword/mode branch ordering.
    fn classify_haskell_identifier(
        &self,
        text: &str,
        base_kind: TokenKind,
        mode: HaskellKeywordMode,
    ) -> (TokenKind, HaskellKeywordMode) {
        use HaskellKeywordMode::*;
        let mut style = base_kind;
        let mut new_mode = Default;
        if self.keywords.contains(text) {
            style = TokenKind::Keyword;
        } else if style == TokenKind::Capital {
            if matches!(mode, Import1 | Import3) {
                style = TokenKind::ModuleName;
                new_mode = Import2;
            } else if mode == Module {
                style = TokenKind::ModuleName;
            }
        } else if mode == Import1
            && (text == "qualified" || (self.haskell_import_safe && text == "safe"))
        {
            style = TokenKind::Keyword;
            new_mode = Import1;
        } else if mode == Import2 {
            if text == "as" {
                style = TokenKind::Keyword;
                new_mode = Import3;
            } else if text == "hiding" {
                style = TokenKind::Keyword;
            }
        } else if mode == Type && text == "family" {
            style = TokenKind::Keyword;
        }
        if mode == Ffi && self.keywords2.contains(text) {
            style = TokenKind::Keyword;
            new_mode = Ffi;
        }
        if text == "import" && mode != Ffi {
            new_mode = Import1;
        } else if text == "module" {
            new_mode = Module;
        } else if text == "foreign" {
            new_mode = Ffi;
        } else if text == "type" || text == "data" {
            new_mode = Type;
        }
        (style, new_mode)
    }

    /// Tokenize one line of Haskell following Lexilla's `LexHaskell`.
    ///
    /// `--` line comments apply Haskell's rule that a dash run followed by a
    /// symbol becomes a single operator instead (`-->`); `{- -}` block
    /// comments nest and cycle through `COMMENT BLOCK` / `COMMENT BLOCK2` /
    /// `COMMENT BLOCK3` by depth. `{-# ... #-}` starts a multi-line pragma
    /// state. Strings and character literals use backslash escapes and allow
    /// a trailing magic hash; strings can continue across lines with a
    /// trailing backslash. Numbers cover decimal, hexadecimal, octal,
    /// binary, fractional and exponent forms, also allowing magic hashes.
    /// Identifiers distinguish lowercase (`IDENTIFIER`) and uppercase
    /// (`CAPITAL`) forms, track dotted module qualifications, keywords from
    /// `instre1`, and contextual `MODULE` naming after `module` / `import`.
    /// A leading `#` line (when `lexer.haskell.cpp` is enabled, its default)
    /// is a `HaskellPreprocessor` line with backslash continuation
    /// (`PREPROCESSOR`, falling back to `COMMENT LINE` in the bundled table).
    pub(in crate::lexer) fn tokenize_haskell(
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

        let mut hs = state.haskell_state;
        // Accept callers that only populated the shared legacy fields.
        if hs.nest_level == 0 && state.in_block_comment {
            hs.nest_level = u32::from(state.comment_depth.max(1));
        }
        if !hs.string_continued && state.in_string == Some('"') {
            hs.string_continued = true;
        }
        let mut pragma = hs.pragma;
        let mut mode = hs.mode;
        let mut depth = hs.nest_level;
        let mut string_continued = hs.string_continued;

        // Preprocessor lines: at line start with `#` (unless disabled), or a
        // line continued from a previous preprocessor line ending in `\`.
        // Upstream keeps the whole continuation machinery behind
        // `lexer.haskell.cpp`, so a disabled option also drops continuations.
        if self.haskell_cpp && (hs.preprocessor_continued || (n > 0 && chars[0] == '#')) {
            if n > 0 {
                tokens.push(Token::new(0, n, TokenKind::HaskellPreprocessor));
            }
            let next_continued = n > 0 && chars[n - 1] == '\\';
            hs.pragma = pragma;
            hs.mode = mode;
            hs.nest_level = depth;
            hs.string_continued = string_continued;
            hs.preprocessor_continued = next_continued;
            state.haskell_state = hs;
            state.in_block_comment = depth > 0;
            state.comment_depth = depth.min(u32::from(u8::MAX)) as u8;
            state.in_string = if string_continued { Some('"') } else { None };
            return (tokens, state);
        }

        let mut pos = 0usize;
        if depth > 0 {
            if let Some(end) = scan_haskell_comment_body(&chars, 0, 0, &mut depth, &mut tokens) {
                pos = end;
            } else {
                pos = n;
            }
        } else if string_continued && !pragma {
            let (end, kind, continued) = scan_haskell_string(&chars, 0, self.haskell_allow_hash);
            if end > 0 {
                tokens.push(Token::new(0, end, kind));
            }
            string_continued = continued;
            pos = end;
        }

        let mut pragma_seg_start: Option<usize> = None;
        'outer: while pos < n {
            if pragma {
                if pragma_seg_start.is_none() {
                    pragma_seg_start = Some(pos);
                }
                let seg_start = pragma_seg_start.unwrap_or(pos);
                if starts_with(&chars, pos, "#-}") {
                    tokens.push(Token::new(seg_start, pos + 3, TokenKind::Pragma));
                    pragma = false;
                    pragma_seg_start = None;
                    pos += 3;
                    continue 'outer;
                }
                if starts_with(&chars, pos, "--") {
                    if pos > seg_start {
                        tokens.push(Token::new(seg_start, pos, TokenKind::Pragma));
                    }
                    tokens.push(Token::new(pos, n, TokenKind::CommentLine));
                    pragma_seg_start = None;
                    break 'outer;
                }
                if starts_with(&chars, pos, "{-") {
                    if pos > seg_start {
                        tokens.push(Token::new(seg_start, pos, TokenKind::Pragma));
                    }
                    pragma_seg_start = None;
                    depth = 1;
                    match scan_haskell_comment_body(&chars, pos, pos + 2, &mut depth, &mut tokens) {
                        Some(end) => {
                            pos = end;
                            continue 'outer;
                        }
                        None => {
                            break 'outer;
                        }
                    }
                }
                pos += 1;
                continue 'outer;
            }

            let ch = chars[pos];
            if ch.is_ascii_digit() {
                mode = HaskellKeywordMode::Default;
                let end = scan_haskell_number(&chars, pos, self.haskell_allow_hash);
                tokens.push(Token::new(pos, end, TokenKind::Number));
                pos = end;
                continue 'outer;
            }
            if starts_with(&chars, pos, "{-#") {
                pragma = true;
                pragma_seg_start = Some(pos);
                pos += 3;
                continue 'outer;
            }
            if starts_with(&chars, pos, "--") {
                let mut j = pos;
                while j < n && chars[j] == '-' {
                    j += 1;
                }
                if j < n && is_haskell_operator_char(chars[j]) {
                    // Inline comment dashes followed by a symbol form one
                    // operator (`-->`), matching LexHaskell's COMMENTLINE
                    // transition with `alreadyInTheMiddleOfOperator`.
                    let end = self.scan_haskell_operator(&chars, pos, j, true, &mut tokens);
                    pos = end;
                    continue 'outer;
                }
                tokens.push(Token::new(pos, n, TokenKind::CommentLine));
                break 'outer;
            }
            if starts_with(&chars, pos, "{-") {
                depth = 1;
                match scan_haskell_comment_body(&chars, pos, pos + 2, &mut depth, &mut tokens) {
                    Some(end) => {
                        pos = end;
                        continue 'outer;
                    }
                    None => {
                        break 'outer;
                    }
                }
            }
            if ch == '"' {
                let (end, kind, continued) =
                    scan_haskell_string(&chars, pos + 1, self.haskell_allow_hash);
                if end > pos {
                    tokens.push(Token::new(pos, end, kind));
                }
                string_continued = continued;
                pos = end;
                if pos >= n {
                    break 'outer;
                }
                continue 'outer;
            }
            if ch == '\'' {
                mode = HaskellKeywordMode::Default;
                if pos + 1 >= n {
                    tokens.push(Token::new(pos, n, TokenKind::StringEol));
                    break 'outer;
                }
                let c1 = chars[pos + 1];
                if self.haskell_allow_quotes
                    && c1 == '\''
                    && chars
                        .get(pos + 2)
                        .is_some_and(|c| is_haskell_word_start(*c))
                {
                    let (end, kind, new_mode) =
                        self.scan_haskell_identifier(&chars, pos, pos + 2, mode);
                    tokens.push(Token::new(pos, end, kind));
                    mode = new_mode;
                    pos = end;
                    continue 'outer;
                }
                if self.haskell_allow_quotes && chars.get(pos + 2).copied() != Some('\'') {
                    if is_haskell_word_start(c1) {
                        let (end, kind, new_mode) =
                            self.scan_haskell_identifier(&chars, pos, pos + 1, mode);
                        tokens.push(Token::new(pos, end, kind));
                        mode = new_mode;
                        pos = end;
                        continue 'outer;
                    }
                    if c1 == ':' {
                        let end =
                            self.scan_haskell_operator(&chars, pos, pos + 1, false, &mut tokens);
                        pos = end;
                        continue 'outer;
                    }
                    if c1 == '[' || c1 == '(' {
                        tokens.push(Token::new(pos, pos + 2, TokenKind::Operator));
                        pos += 2;
                        continue 'outer;
                    }
                }
                let (end, kind) = scan_haskell_character(&chars, pos, self.haskell_allow_hash);
                tokens.push(Token::new(pos, end, kind));
                pos = end;
                if pos >= n {
                    break 'outer;
                }
                continue 'outer;
            }
            if ch == '?' {
                mode = HaskellKeywordMode::Default;
                // With `lexer.haskell.allow.questionmark`, a `?` followed by a
                // lowercase word start begins an implicit-parameter name:
                // LexHaskell extends the identifier over the `?` (GHC
                // `ImplicitParams`).
                if self.haskell_allow_questionmark
                    && chars
                        .get(pos + 1)
                        .is_some_and(|c| is_haskell_word_start(*c) && !is_haskell_upper(*c))
                {
                    let (end, kind, new_mode) =
                        self.scan_haskell_identifier(&chars, pos, pos + 1, mode);
                    tokens.push(Token::new(pos, end, kind));
                    mode = new_mode;
                    pos = end;
                    continue 'outer;
                }
                let end = self.scan_haskell_operator(&chars, pos, pos, false, &mut tokens);
                pos = end;
                continue 'outer;
            }
            if is_haskell_operator_char(ch) {
                mode = HaskellKeywordMode::Default;
                let end = self.scan_haskell_operator(&chars, pos, pos, false, &mut tokens);
                pos = end;
                continue 'outer;
            }
            if matches!(ch, ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}') {
                tokens.push(Token::new(pos, pos + 1, TokenKind::Operator));
                pos += 1;
                continue 'outer;
            }
            if is_haskell_word_start(ch) {
                let (end, kind, new_mode) = self.scan_haskell_identifier(&chars, pos, pos, mode);
                tokens.push(Token::new(pos, end, kind));
                mode = new_mode;
                pos = end;
                continue 'outer;
            }
            pos += 1;
        }
        if pragma
            && let Some(start) = pragma_seg_start
            && start < n
        {
            tokens.push(Token::new(start, n, TokenKind::Pragma));
        }

        hs.pragma = pragma;
        hs.mode = mode;
        hs.nest_level = depth;
        hs.string_continued = string_continued;
        hs.preprocessor_continued = false;
        state.haskell_state = hs;
        state.in_block_comment = depth > 0;
        state.comment_depth = depth.min(u32::from(u8::MAX)) as u8;
        state.in_string = if string_continued { Some('"') } else { None };
        (tokens, state)
    }
}
