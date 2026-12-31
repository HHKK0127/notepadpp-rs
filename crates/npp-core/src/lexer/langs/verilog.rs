//! verilog language tokenizer.

use crate::lexer::*;

/// Push a Verilog token, replacing active token kinds with
/// [`TokenKind::Inactive`] inside an inactive conditional branch.
pub(in crate::lexer) fn push_verilog_token(
    tokens: &mut Vec<Token>,
    start: usize,
    end: usize,
    kind: TokenKind,
    inactive: bool,
) {
    if end > start {
        tokens.push(Token::new(
            start,
            end,
            if inactive { TokenKind::Inactive } else { kind },
        ));
    }
}

/// Token kind for an active Verilog port declaration.
pub(in crate::lexer) fn verilog_port_style_kind(style: VerilogPortStyle) -> TokenKind {
    match style {
        VerilogPortStyle::Input => TokenKind::PortInput,
        VerilogPortStyle::Output => TokenKind::PortOutput,
        VerilogPortStyle::Inout => TokenKind::PortInout,
        VerilogPortStyle::Other => TokenKind::Identifier,
    }
}

/// Whether `word` has no ASCII lowercase letters (upstream `AllUpperCase`).
pub(in crate::lexer) fn is_verilog_all_upper(word: &str) -> bool {
    !word.chars().any(|ch| ch.is_ascii_lowercase())
}

/// Parse initial preprocessor definitions from wordlist 5 (`ppDefinitions`,
/// keyword class `type4`). Each word is `NAME=VALUE`, `NAME(args)=VALUE`, or
/// a bare `NAME` whose value becomes `"1"`, matching `LexerVerilog::WordListSet`.
pub(in crate::lexer) fn verilog_initial_definitions(
    words: &HashSet<String>,
) -> BTreeMap<String, VerilogMacroDefinition> {
    let mut definitions = BTreeMap::new();
    for word in words {
        let (name, value, arguments) = if let Some((name_part, value)) = word.split_once('=') {
            match (name_part.find('('), name_part.find(')')) {
                (Some(open), Some(close)) if open < close => (
                    &name_part[..open],
                    value.to_string(),
                    Some(name_part[open + 1..close].to_string()),
                ),
                _ => (name_part, value.to_string(), None),
            }
        } else {
            (word.as_str(), "1".to_string(), None)
        };
        if !name.is_empty() {
            definitions.insert(
                name.to_string(),
                VerilogMacroDefinition { value, arguments },
            );
        }
    }
    definitions
}

/// Push a Verilog comment, splitting out documentation keywords from
/// wordlist 4 (`keywords5`, keyword class `type3`, upstream
/// `SCE_V_COMMENT_WORD`). Only words (`IsAWordStart` .. `IsAWordChar`) are
/// matched; the comment delimiter and other text stay in `kind`.
pub(in crate::lexer) fn push_verilog_comment_tokens(
    tokens: &mut Vec<Token>,
    chars: &[char],
    start: usize,
    end: usize,
    kind: TokenKind,
    inactive: bool,
    comment_words: &HashSet<String>,
) {
    if inactive || comment_words.is_empty() {
        push_verilog_token(tokens, start, end, kind, inactive);
        return;
    }
    let mut segment_start = start;
    let mut i = start;
    while i < end {
        if is_verilog_word_start(chars[i]) {
            let word_start = i;
            i += 1;
            while i < end && is_verilog_word_char(chars[i]) {
                i += 1;
            }
            let word: String = chars[word_start..i].iter().collect();
            if comment_words.contains(&word) {
                push_verilog_token(tokens, segment_start, word_start, kind, false);
                push_verilog_token(tokens, word_start, i, TokenKind::CommentDocKeyword, false);
                segment_start = i;
            }
        } else {
            i += 1;
        }
    }
    push_verilog_token(tokens, segment_start, end, kind, false);
}

/// Find the start of a `//` or `/*` comment on a Verilog line (upstream
/// `GetRestOfLine` stops at either).
pub(in crate::lexer) fn verilog_line_comment_start(chars: &[char], from: usize) -> Option<usize> {
    let mut i = from;
    while i + 1 < chars.len() {
        if chars[i] == '/' && matches!(chars[i + 1], '/' | '*') {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Whether a Verilog preprocessor line ends with a trailing backslash
/// continuation (upstream `continuationLine`). A backslash inside a comment
/// does not continue the directive.
pub(in crate::lexer) fn verilog_preprocessor_continues(chars: &[char]) -> bool {
    chars.last() == Some(&'\\') && verilog_line_comment_start(chars, 0).is_none()
}

/// Text appended to a continued `` `define `` body. The trailing backslash is
/// removed so backslash-newline is joined away; comments are stripped like
/// upstream `GetRestOfLine`.
pub(in crate::lexer) fn verilog_continuation_body(chars: &[char], continues: bool) -> String {
    let end = if continues {
        chars.len().saturating_sub(1)
    } else {
        verilog_line_comment_start(chars, 0).unwrap_or(chars.len())
    };
    chars[..end].iter().collect()
}

/// Operand of `ifdef` / `ifndef` / `elsif` / `undef`: the first
/// whitespace-delimited word before a comment.
pub(in crate::lexer) fn verilog_pp_operand(chars: &[char], from: usize) -> String {
    let end = verilog_line_comment_start(chars, from).unwrap_or(chars.len());
    let start = from.min(end);
    let rest: String = chars[start..end].iter().collect();
    rest.split_whitespace().next().unwrap_or("").to_string()
}

/// Whether `ch` may appear in a Verilog macro name (upstream `setWord`:
/// alphanumeric, `_`, `.` and non-ASCII characters).
pub(in crate::lexer) fn is_verilog_macro_name_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.') || !ch.is_ascii()
}

/// Parse the name, optional parameter list and body of an active `` `define ``
/// directive starting at `from` (just after the directive word).
pub(in crate::lexer) fn parse_verilog_define(
    chars: &[char],
    from: usize,
    continues: bool,
) -> Option<(String, VerilogMacroDefinition)> {
    let end = if continues {
        chars.len().saturating_sub(1)
    } else {
        verilog_line_comment_start(chars, from).unwrap_or(chars.len())
    };
    let mut pos = from.min(end);
    while pos < end && matches!(chars[pos], ' ' | '\t') {
        pos += 1;
    }
    let name_start = pos;
    while pos < end && is_verilog_macro_name_char(chars[pos]) {
        pos += 1;
    }
    if pos == name_start {
        return None;
    }
    let name: String = chars[name_start..pos].iter().collect();
    let (arguments, mut value_start) = if pos < end && chars[pos] == '(' {
        let args_start = pos + 1;
        let mut args_end = args_start;
        while args_end < end && chars[args_end] != ')' {
            args_end += 1;
        }
        let arguments: String = chars[args_start..args_end].iter().collect();
        let after_args = if args_end < end { args_end + 1 } else { end };
        (Some(arguments), after_args)
    } else {
        (None, pos)
    };
    while value_start < end && matches!(chars[value_start], ' ' | '\t') {
        value_start += 1;
    }
    let value: String = chars[value_start.min(end)..end].iter().collect();
    Some((name, VerilogMacroDefinition { value, arguments }))
}

/// Whether `ch` starts a Verilog word (upstream `IsAWordStart`: alphanumeric,
/// `_` or `$`).
pub(in crate::lexer) fn is_verilog_word_start(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '$'
}

/// Whether `ch` continues a Verilog word (upstream `IsAWordChar`: alphanumeric,
/// `_`, `'` or `$`).
pub(in crate::lexer) fn is_verilog_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '\'' | '$')
}

/// Lexilla `isoperator()` plus Verilog `@` and `#`.
pub(in crate::lexer) fn is_verilog_operator(ch: char) -> bool {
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
            | '@'
            | '#'
    )
}

/// Whether a number starts at `i`: a digit, `'` (unsized based literal), or
/// `.` followed by a digit (upstream `SCE_V_NUMBER` entry condition).
pub(in crate::lexer) fn is_verilog_number_start(chars: &[char], i: usize) -> bool {
    let ch = chars[i];
    ch.is_ascii_digit()
        || ch == '\''
        || (ch == '.' && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit()))
}

/// Scan a Verilog number starting at `start`. Supports based literals
/// (`8'hFF`, `4'b1010`, `'d10`, `?` digits), decimals, fractions and
/// exponents, matching upstream's broad word-character continuation.
pub(in crate::lexer) fn scan_verilog_number(chars: &[char], start: usize) -> usize {
    let n = chars.len();
    let mut j = start;
    if chars[j] == '\'' {
        j += 1;
        while j < n && (is_verilog_word_char(chars[j]) || chars[j] == '?') {
            j += 1;
        }
        return j;
    }
    if chars[j] == '.' {
        j += 1;
        while j < n && (chars[j].is_ascii_digit() || chars[j] == '_') {
            j += 1;
        }
    } else {
        while j < n && (chars[j].is_ascii_digit() || chars[j] == '_') {
            j += 1;
        }
    }
    if j < n && chars[j] == '\'' {
        j += 1;
        while j < n && (is_verilog_word_char(chars[j]) || chars[j] == '?') {
            j += 1;
        }
        return j;
    }
    if j + 1 < n && chars[j] == '.' && chars[j + 1].is_ascii_digit() {
        j += 1;
        while j < n && (chars[j].is_ascii_digit() || chars[j] == '_') {
            j += 1;
        }
    }
    if j < n && matches!(chars[j], 'e' | 'E') {
        let mut k = j + 1;
        if k < n && matches!(chars[k], '+' | '-') {
            k += 1;
        }
        if k < n && chars[k].is_ascii_digit() {
            k += 1;
            while k < n && (chars[k].is_ascii_digit() || chars[k] == '_') {
                k += 1;
            }
            j = k;
        }
    }
    while j < n && (is_verilog_word_char(chars[j]) || chars[j] == '?') {
        j += 1;
    }
    j
}

/// Whether `(` at `i` starts a Verilog attribute `(* ... *)` rather than a
/// sensitivity list such as `always @(*)` or `always @ (*)`.
pub(in crate::lexer) fn verilog_attribute_starts(chars: &[char], i: usize) -> bool {
    if chars.get(i) != Some(&'(') || chars.get(i + 1) != Some(&'*') {
        return false;
    }
    let mut before = i;
    while before > 0 && chars[before - 1].is_whitespace() {
        before -= 1;
    }
    if before > 0 && chars[before - 1] == '@' {
        return false;
    }
    let mut after = i + 2;
    while after < chars.len() && chars[after].is_whitespace() {
        after += 1;
    }
    // `(*)` (with no attribute body before `)`) is a sensitivity list.
    chars.get(after) != Some(&')')
}

/// Find the closing `*)` of a Verilog attribute, skipping string literals.
pub(in crate::lexer) fn find_verilog_attribute_close(chars: &[char], from: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = from;
    let mut in_string = false;
    while j < n {
        if in_string {
            if chars[j] == '\\' && j + 1 < n {
                j += 2;
                continue;
            }
            if chars[j] == '"' {
                in_string = false;
            }
            j += 1;
            continue;
        }
        if chars[j] == '"' {
            in_string = true;
            j += 1;
            continue;
        }
        if chars[j] == '*' && chars.get(j + 1) == Some(&')') {
            return Some(j + 2);
        }
        j += 1;
    }
    None
}

/// Find the first `first` + `second` pair at or after `from`, returning the
/// index just past it.
pub(in crate::lexer) fn find_verilog_pair_close(
    chars: &[char],
    from: usize,
    first: char,
    second: char,
) -> Option<usize> {
    let n = chars.len();
    let mut j = from;
    while j + 1 < n {
        if chars[j] == first && chars[j + 1] == second {
            return Some(j + 2);
        }
        j += 1;
    }
    None
}

/// Scan a Verilog double-quoted string starting at `content_start` (just after
/// the opening `"`). `\"`, `\'` and `\\` skip the escaped character. Returns
/// the end index and whether the closing quote was found on this line.
pub(in crate::lexer) fn scan_verilog_string(chars: &[char], content_start: usize) -> (usize, bool) {
    let n = chars.len();
    let mut j = content_start;
    while j < n {
        match chars[j] {
            '\\' => {
                if j + 1 < n && matches!(chars[j + 1], '"' | '\'' | '\\') {
                    j += 2;
                } else {
                    j += 1;
                }
            }
            '"' => return (j + 1, true),
            _ => j += 1,
        }
    }
    (n, false)
}

impl Lexer {
    /// Tokenize one line of Verilog following Lexilla's `LexVerilog`.
    ///
    /// `//` line comments (`//!` uses `COMMENT LINE BANG`), multi-line
    /// `/* ... */` block comments, `"..."` strings with `\"` / `\'` / `\\`
    /// escapes (an unterminated string is `STRING EOL` and does not continue),
    /// based/decimal/exponent numbers, `instre1` / `instre2` / `type*`
    /// keywords, `$system` tasks, backtick compiler directives, escaped
    /// identifiers, multi-line `(* ... *)` attributes, `` `protected ``
    /// regions, identifiers and operators. Tracks conditional compilation
    /// (`ifdef` / `ifndef` / `elsif` / `else` / `endif`) and `define` /
    /// `undef` / `undefineall` macros, emitting inactive code as
    /// [`TokenKind::Inactive`]. A trailing backslash continues a
    /// preprocessor line into the next line and joins a continued `define`
    /// body.
    pub(in crate::lexer) fn tokenize_verilog(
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
        let mut in_block_comment = state.in_block_comment;
        let mut in_attribute = state.verilog_attribute;
        let mut protected = state.verilog_protected;
        let mut after_dot = state.verilog_after_dot;
        let mut port_style = state.verilog_port_style;
        let mut pp = std::mem::take(&mut state.verilog_pp_state);
        let was_continuation = state.verilog_pp_continuation;
        let line_continues = verilog_preprocessor_continues(&chars);
        let mut saw_preprocessor = false;
        let track_pp = self.verilog_track_preprocessor;
        let update_pp = self.verilog_update_preprocessor;
        let port_styling = self.verilog_port_styling;
        let all_upper = self.verilog_allupper_keywords;
        let comment_words = &self.types3;

        // Initial definitions from wordlist 5 (`ppDefinitions`, keyword class
        // `type4`). Upstream rebuilds `preprocessorDefinitionsStart` from the
        // word list; merge them once into the carried macro table.
        if track_pp && !pp.initial_definitions_loaded && !self.types4.is_empty() {
            let initial = verilog_initial_definitions(&self.types4);
            if !initial.is_empty() {
                let macros = Arc::make_mut(&mut pp.macros);
                for (name, definition) in initial {
                    macros.entry(name).or_insert(definition);
                }
                pp.initial_definitions_loaded = true;
            }
        }

        // Finish a `` `define `` body continued with a trailing backslash.
        if was_continuation
            && track_pp
            && update_pp
            && let Some(name) = pp.pending_define.take()
        {
            let text = verilog_continuation_body(&chars, line_continues);
            if let Some(definition) = Arc::make_mut(&mut pp.macros).get_mut(&name) {
                definition.value.push_str(&text);
            }
            if line_continues {
                pp.pending_define = Some(name);
            }
        }
        let mut inactive = track_pp && pp.is_inactive();

        while i < n {
            if in_block_comment {
                match find_verilog_pair_close(&chars, i, '*', '/') {
                    Some(end) => {
                        push_verilog_comment_tokens(
                            &mut tokens,
                            &chars,
                            i,
                            end,
                            TokenKind::Comment,
                            inactive,
                            comment_words,
                        );
                        in_block_comment = false;
                        i = end;
                    }
                    None => {
                        push_verilog_comment_tokens(
                            &mut tokens,
                            &chars,
                            i,
                            n,
                            TokenKind::Comment,
                            inactive,
                            comment_words,
                        );
                        i = n;
                    }
                }
                continue;
            }
            if in_attribute {
                match find_verilog_attribute_close(&chars, i) {
                    Some(end) => {
                        push_verilog_token(&mut tokens, i, end, TokenKind::Attribute, inactive);
                        in_attribute = false;
                        i = end;
                    }
                    None => {
                        push_verilog_token(&mut tokens, i, n, TokenKind::Attribute, inactive);
                        i = n;
                    }
                }
                continue;
            }

            let ch = chars[i];
            if ch.is_whitespace() {
                i += 1;
                continue;
            }

            // Backtick compiler directive. Upstream styles the backtick, any
            // spaces after it and the directive word as one PREPROCESSOR run.
            if ch == '`' {
                let start = i;
                let mut j = i + 1;
                while j < n && matches!(chars[j], ' ' | '\t') {
                    j += 1;
                }
                let word_start = j;
                while j < n && is_verilog_word_char(chars[j]) {
                    j += 1;
                }
                let word: String = chars[word_start..j].iter().collect();
                let mut token_inactive = inactive;
                // Directives on a continued preprocessor line are part of the
                // continued macro body rather than new directives.
                if !was_continuation {
                    if word == "protected" {
                        protected = true;
                    } else if word == "endprotected" {
                        protected = false;
                    } else if !protected && track_pp {
                        match word.as_str() {
                            "ifdef" | "ifndef" => {
                                let is_ifdef = word == "ifdef";
                                let name = verilog_pp_operand(&chars, j);
                                let found = !name.is_empty() && pp.is_macro_defined(&name);
                                pp.start_section(is_ifdef == found);
                            }
                            "else" => {
                                let old_inactive = inactive;
                                if !pp.current_if_taken() || !pp.is_inactive() {
                                    pp.invert_current();
                                    inactive = pp.is_inactive();
                                }
                                token_inactive = old_inactive && inactive;
                            }
                            "elsif" => {
                                let old_inactive = inactive;
                                if !pp.current_if_taken() {
                                    let name = verilog_pp_operand(&chars, j);
                                    let if_good = !name.is_empty() && pp.is_macro_defined(&name);
                                    if if_good {
                                        pp.invert_current();
                                    }
                                } else if !pp.is_inactive() {
                                    pp.invert_current();
                                }
                                inactive = pp.is_inactive();
                                token_inactive = old_inactive && inactive;
                            }
                            "endif" => {
                                pp.end_section();
                                inactive = pp.is_inactive();
                                token_inactive = inactive;
                            }
                            "define" if !inactive && update_pp => {
                                if let Some((name, definition)) =
                                    parse_verilog_define(&chars, j, line_continues)
                                {
                                    if line_continues {
                                        pp.pending_define = Some(name.clone());
                                    }
                                    pp.define_macro(name, definition);
                                }
                            }
                            "undefineall" if !inactive && update_pp => {
                                pp.undefine_all();
                            }
                            "undef" if !inactive && update_pp => {
                                let name = verilog_pp_operand(&chars, j);
                                if !name.is_empty() {
                                    pp.undef_macro(&name);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                push_verilog_token(
                    &mut tokens,
                    start,
                    j,
                    if token_inactive {
                        TokenKind::Inactive
                    } else {
                        TokenKind::Preprocessor
                    },
                    false,
                );
                saw_preprocessor = true;
                i = j;
                continue;
            }

            // Inside `` `protected `` ... `` `endprotected `` upstream leaves
            // the text in the default style and recognises only directives.
            if protected {
                if inactive {
                    let start = i;
                    while i < n && chars[i] != '`' {
                        i += 1;
                    }
                    push_verilog_token(&mut tokens, start, i, TokenKind::Inactive, false);
                } else {
                    i += 1;
                }
                continue;
            }

            if ch == '/' && chars.get(i + 1) == Some(&'/') {
                let kind = if chars.get(i + 2) == Some(&'!') {
                    TokenKind::CommentLineBang
                } else {
                    TokenKind::CommentLine
                };
                push_verilog_comment_tokens(
                    &mut tokens,
                    &chars,
                    i,
                    n,
                    kind,
                    inactive,
                    comment_words,
                );
                i = n;
                continue;
            }
            if ch == '/' && chars.get(i + 1) == Some(&'*') {
                match find_verilog_pair_close(&chars, i + 2, '*', '/') {
                    Some(end) => {
                        push_verilog_comment_tokens(
                            &mut tokens,
                            &chars,
                            i,
                            end,
                            TokenKind::Comment,
                            inactive,
                            comment_words,
                        );
                        i = end;
                    }
                    None => {
                        push_verilog_comment_tokens(
                            &mut tokens,
                            &chars,
                            i,
                            n,
                            TokenKind::Comment,
                            inactive,
                            comment_words,
                        );
                        in_block_comment = true;
                        i = n;
                    }
                }
                continue;
            }
            if ch == '"' {
                let (end, closed) = scan_verilog_string(&chars, i + 1);
                let kind = if closed {
                    TokenKind::String
                } else {
                    TokenKind::StringEol
                };
                push_verilog_token(&mut tokens, i, end, kind, inactive);
                i = end;
                continue;
            }
            if ch == '\\' {
                if i + 1 < n {
                    // Escaped identifier: everything up to whitespace.
                    let mut j = i + 1;
                    while j < n && !chars[j].is_whitespace() {
                        j += 1;
                    }
                    push_verilog_token(&mut tokens, i, j, TokenKind::Identifier, inactive);
                    after_dot = false;
                    i = j;
                } else {
                    // A trailing backslash is a line continuation upstream and
                    // stays in the default style.
                    i += 1;
                }
                continue;
            }
            if is_verilog_number_start(&chars, i) {
                let end = scan_verilog_number(&chars, i);
                push_verilog_token(&mut tokens, i, end, TokenKind::Number, inactive);
                i = end;
                continue;
            }
            if is_verilog_word_start(ch) {
                let mut j = i + 1;
                while j < n && is_verilog_word_char(chars[j]) && chars[j] != '.' {
                    j += 1;
                }
                let word: String = chars[i..j].iter().collect();
                let kind = if port_styling && matches!(word.as_str(), "input" | "output" | "inout")
                {
                    after_dot = false;
                    let (style, kind) = match word.as_str() {
                        "input" => (VerilogPortStyle::Input, TokenKind::PortInput),
                        "output" => (VerilogPortStyle::Output, TokenKind::PortOutput),
                        _ => (VerilogPortStyle::Inout, TokenKind::PortInout),
                    };
                    port_style = style;
                    kind
                } else if port_styling && port_style != VerilogPortStyle::Other {
                    after_dot = false;
                    verilog_port_style_kind(port_style)
                } else if after_dot {
                    after_dot = false;
                    if port_styling {
                        TokenKind::PortConnect
                    } else {
                        TokenKind::Identifier
                    }
                } else {
                    self.classify_verilog_word(&word, all_upper)
                };
                push_verilog_token(&mut tokens, i, j, kind, inactive);
                i = j;
                continue;
            }
            if verilog_attribute_starts(&chars, i) {
                match find_verilog_attribute_close(&chars, i + 2) {
                    Some(end) => {
                        push_verilog_token(&mut tokens, i, end, TokenKind::Attribute, inactive);
                        i = end;
                    }
                    None => {
                        push_verilog_token(&mut tokens, i, n, TokenKind::Attribute, inactive);
                        in_attribute = true;
                        i = n;
                    }
                }
                continue;
            }
            if is_verilog_operator(ch) {
                push_verilog_token(&mut tokens, i, i + 1, TokenKind::Operator, inactive);
                if ch == '.' {
                    after_dot = true;
                    port_style = VerilogPortStyle::Other;
                } else if ch == ';' {
                    after_dot = false;
                    port_style = VerilogPortStyle::Other;
                }
                i += 1;
                continue;
            }
            i += 1;
        }

        state.in_block_comment = in_block_comment;
        state.verilog_attribute = in_attribute;
        state.verilog_protected = protected;
        state.verilog_after_dot = after_dot;
        state.verilog_pp_continuation = if was_continuation || saw_preprocessor {
            line_continues
        } else {
            false
        };
        state.verilog_pp_state = pp;
        state.verilog_port_style = port_style;
        (tokens, state)
    }
}

impl Lexer {
    /// Classify a Verilog word against the upstream `LexVerilog` word lists.
    ///
    /// `instre1` (`keywords`) -> `SCE_V_WORD`, `instre2` (`keywords2`) ->
    /// `SCE_V_WORD2`, `type1` (`keywords3`) -> `SCE_V_WORD3`, `type2`
    /// (`keywords4`) -> `SCE_V_USER`, and optionally all-uppercase
    /// identifiers (`lexer.verilog.allupperkeywords`) -> `SCE_V_USER`.
    /// `type3` (`keywords5`) is only matched inside comments and `type4`
    /// (`ppDefinitions`) supplies initial preprocessor definitions.
    pub(in crate::lexer) fn classify_verilog_word(&self, word: &str, all_upper: bool) -> TokenKind {
        if self.keywords.contains(word) {
            TokenKind::Keyword
        } else if self.keywords2.contains(word) {
            TokenKind::Keyword2
        } else if self.types.contains(word) {
            TokenKind::Type
        } else if self.types2.contains(word) || (all_upper && is_verilog_all_upper(word)) {
            TokenKind::Type2
        } else {
            TokenKind::Identifier
        }
    }
}
