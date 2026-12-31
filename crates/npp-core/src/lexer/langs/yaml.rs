//! yaml language tokenizer.

use crate::lexer::*;

/// Number of leading spaces before the first non-space character in
/// `chars[..end]`.
pub(in crate::lexer) fn yaml_space_count(chars: &[char], end: usize) -> usize {
    chars[..end].iter().take_while(|&&ch| ch == ' ').count()
}

/// Scan a YAML quoted string starting at `start` (which holds the opening
/// quote). Returns `(end, closed)`.
pub(in crate::lexer) fn scan_yaml_quoted(
    chars: &[char],
    start: usize,
    quote: char,
    end: usize,
) -> (usize, bool) {
    scan_yaml_quote_body(chars, start + 1, quote, end)
}

/// Scan the body of a YAML quoted string (no opening quote at `start`).
/// Double-quoted strings use backslash escapes; single-quoted strings escape a
/// quote by doubling it (`''`).
pub(in crate::lexer) fn scan_yaml_quote_body(
    chars: &[char],
    start: usize,
    quote: char,
    end: usize,
) -> (usize, bool) {
    let mut j = start;
    if quote == '"' {
        while j < end {
            if chars[j] == '\\' {
                j += 2;
                continue;
            }
            if chars[j] == '"' {
                return (j + 1, true);
            }
            j += 1;
        }
        (end, false)
    } else {
        while j < end {
            if chars[j] == '\'' {
                if j + 1 < end && chars[j + 1] == '\'' {
                    j += 2;
                    continue;
                }
                return (j + 1, true);
            }
            j += 1;
        }
        (end, false)
    }
}

/// Find a block-mapping `:` separator at top level in `chars[start..end]`,
/// ignoring quotes, flow collections, and comments.
pub(in crate::lexer) fn find_yaml_key_colon(
    chars: &[char],
    start: usize,
    end: usize,
) -> Option<usize> {
    let mut i = start;
    let mut quote: Option<char> = None;
    let mut depth = 0usize;
    while i < end {
        let ch = chars[i];
        if let Some(q) = quote {
            if q == '"' {
                if ch == '\\' {
                    i += 2;
                    continue;
                }
                if ch == '"' {
                    quote = None;
                }
            } else if ch == '\'' {
                if i + 1 < end && chars[i + 1] == '\'' {
                    i += 2;
                    continue;
                }
                quote = None;
            }
            i += 1;
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '[' | '{' => depth += 1,
            ']' | '}' => depth = depth.saturating_sub(1),
            '#' if i == start || chars[i - 1].is_whitespace() => return None,
            ':' if depth == 0 && yaml_colon_ends_token(chars, i, end) => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Whether the `:` at `at` terminates a mapping key / plain scalar token
/// (followed by whitespace, line end, or a flow indicator).
pub(in crate::lexer) fn yaml_colon_ends_token(chars: &[char], at: usize, end: usize) -> bool {
    at + 1 >= end
        || chars[at + 1].is_whitespace()
        || matches!(chars[at + 1], '[' | ']' | '{' | '}' | ',')
}

pub(in crate::lexer) fn is_yaml_anchor_delim(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, ',' | '[' | ']' | '{' | '}')
}

/// Scan a YAML tag (`!!str`, `!custom`, `!<verbatim>`) starting at `start`.
pub(in crate::lexer) fn scan_yaml_tag(chars: &[char], start: usize, end: usize) -> usize {
    let mut j = start + 1;
    if j < end && chars[j] == '<' {
        j += 1;
        while j < end && chars[j] != '>' {
            j += 1;
        }
        if j < end {
            j += 1;
        }
        return j;
    }
    while j < end && !is_yaml_anchor_delim(chars[j]) {
        j += 1;
    }
    j
}

/// Emit tokens for a block mapping key `chars[start..colon]`: leading tags
/// and anchors/aliases become `REFERENCE`, a flow collection key is parsed
/// as flow syntax, and the key itself is `IDENTIFIER`.
pub(in crate::lexer) fn emit_yaml_block_key(
    keywords: &HashSet<String>,
    chars: &[char],
    start: usize,
    colon: usize,
    state: &mut LexState,
    tokens: &mut Vec<Token>,
) {
    let mut key_end = colon;
    while key_end > start && chars[key_end - 1].is_whitespace() {
        key_end -= 1;
    }
    let mut i = start;
    while i < key_end {
        while i < key_end && matches!(chars[i], ' ' | '\t') {
            i += 1;
        }
        if i >= key_end {
            break;
        }
        match chars[i] {
            '!' => {
                let j = scan_yaml_tag(chars, i, key_end);
                tokens.push(Token::new(i, j, TokenKind::Reference));
                i = j;
            }
            '&' | '*' if i + 1 < key_end && !is_yaml_anchor_delim(chars[i + 1]) => {
                let mut j = i + 1;
                while j < key_end && !is_yaml_anchor_delim(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Reference));
                i = j;
            }
            '[' | '{' => {
                let stack_len = state.yaml_flow_stack.len();
                state
                    .yaml_flow_stack
                    .push(YamlFlowContext::Mapping { expect_key: true });
                scan_yaml_inline(
                    keywords, chars, i, key_end, start, true, false, state, tokens,
                );
                state.yaml_flow_stack.truncate(stack_len);
                i = key_end;
            }
            _ => {
                tokens.push(Token::new(i, key_end, TokenKind::Identifier));
                i = key_end;
            }
        }
    }
}

/// Tokenize the key part of a standalone explicit key line (`? key`) or an
/// indented key body line, including block sequence/mapping and block scalar
/// nodes. When `value_node` is true the line starts a nested value beneath a
/// mapping key, so plain scalars and flow sequences use value classification.
#[allow(clippy::too_many_arguments)]
pub(in crate::lexer) fn scan_yaml_explicit_key(
    keywords: &HashSet<String>,
    chars: &[char],
    start: usize,
    end: usize,
    line_indent: usize,
    value_node: bool,
    state: &mut LexState,
    tokens: &mut Vec<Token>,
) {
    if let Some(explicit) = state.yaml_explicit_key.as_mut() {
        explicit.value_continuation_indent = None;
        explicit.pending_value_indent = None;
    }
    let mut i = start;
    while i < end && matches!(chars[i], ' ' | '\t') {
        i += 1;
    }
    loop {
        if i < end && chars[i] == '-' && (i + 1 >= end || chars[i + 1].is_whitespace()) {
            tokens.push(Token::new(i, i + 1, TokenKind::Operator));
            i += 1;
            while i < end && matches!(chars[i], ' ' | '\t') {
                i += 1;
            }
        } else {
            break;
        }
    }
    while i < end && matches!(chars[i], '!' | '&' | '*') {
        let j = if chars[i] == '!' {
            scan_yaml_tag(chars, i, end)
        } else {
            let mut j = i + 1;
            while j < end && !is_yaml_anchor_delim(chars[j]) {
                j += 1;
            }
            j
        };
        if j == i + 1 && matches!(chars[i], '&' | '*') {
            break;
        }
        tokens.push(Token::new(i, j, TokenKind::Reference));
        i = j;
        while i < end && matches!(chars[i], ' ' | '\t') {
            i += 1;
        }
    }
    if i >= end {
        return;
    }
    if chars[i] == '#' && (i == 0 || chars[i - 1].is_whitespace()) {
        tokens.push(Token::new(i, end, TokenKind::Comment));
        return;
    }
    let c = chars[i];
    if c == '|' || c == '>' {
        emit_yaml_block_scalar_header(chars, i, end, line_indent, state, tokens);
        return;
    }
    if c == '[' {
        tokens.push(Token::new(i, i + 1, TokenKind::Operator));
        let context = if value_node {
            YamlFlowContext::Sequence
        } else {
            YamlFlowContext::KeySequence
        };
        state.yaml_flow_stack.push(context);
        scan_yaml_inline(keywords, chars, i + 1, end, i, false, false, state, tokens);
        return;
    }
    if c == '{' {
        tokens.push(Token::new(i, i + 1, TokenKind::Operator));
        state
            .yaml_flow_stack
            .push(YamlFlowContext::Mapping { expect_key: true });
        scan_yaml_inline(keywords, chars, i + 1, end, i, false, false, state, tokens);
        return;
    }
    if c == '"' || c == '\'' {
        let (j, closed) = scan_yaml_quoted(chars, i, c, end);
        let kind = if value_node {
            TokenKind::String
        } else {
            TokenKind::Identifier
        };
        tokens.push(Token::new(i, j, kind));
        if !closed {
            state.in_string = Some(c);
            state.yaml_string_is_value = kind == TokenKind::String;
            return;
        }
        let mut k = j;
        while k < end && matches!(chars[k], ' ' | '\t') {
            k += 1;
        }
        if k < end && chars[k] == '#' {
            tokens.push(Token::new(k, end, TokenKind::Comment));
        } else if k < end {
            scan_yaml_inline(
                keywords,
                chars,
                k,
                end,
                line_indent,
                false,
                false,
                state,
                tokens,
            );
        }
        return;
    }
    if let Some(colon) = find_yaml_key_colon(chars, i, end) {
        emit_yaml_block_key(keywords, chars, i, colon, state, tokens);
        tokens.push(Token::new(colon, colon + 1, TokenKind::Operator));
        set_yaml_explicit_mapping_value(chars, colon, end, i, state);
        scan_yaml_inline(
            keywords,
            chars,
            colon + 1,
            end,
            line_indent,
            true,
            false,
            state,
            tokens,
        );
        return;
    }
    let mut j = i;
    while j < end {
        if chars[j] == '#' && j > i && chars[j - 1].is_whitespace() {
            break;
        }
        j += 1;
    }
    let mut key_end = j;
    while key_end > i && chars[key_end - 1].is_whitespace() {
        key_end -= 1;
    }
    if key_end > i {
        let kind = if value_node {
            let text: String = chars[i..key_end].iter().collect();
            classify_yaml_scalar(keywords, &text)
        } else {
            TokenKind::Identifier
        };
        tokens.push(Token::new(i, key_end, kind));
    }
    if j < end {
        tokens.push(Token::new(j, end, TokenKind::Comment));
    }
}

/// Whether the text after a mapping `:` is empty (only whitespace or a
/// comment), so the value starts on a deeper-indented line.
pub(in crate::lexer) fn yaml_after_colon_is_empty(
    chars: &[char],
    start: usize,
    end: usize,
) -> bool {
    let mut i = start;
    while i < end && matches!(chars[i], ' ' | '\t') {
        i += 1;
    }
    i >= end || chars[i] == '#'
}

/// Whether the text after a mapping `:` begins a plain scalar value that can
/// continue on following deeper-indented lines.
pub(in crate::lexer) fn yaml_value_starts_plain_scalar(
    chars: &[char],
    start: usize,
    end: usize,
) -> bool {
    let mut i = start;
    loop {
        while i < end && matches!(chars[i], ' ' | '\t') {
            i += 1;
        }
        if i >= end {
            return false;
        }
        match chars[i] {
            '!' => i = scan_yaml_tag(chars, i, end),
            '&' | '*' if i + 1 < end && !is_yaml_anchor_delim(chars[i + 1]) => {
                i += 1;
                while i < end && !is_yaml_anchor_delim(chars[i]) {
                    i += 1;
                }
            }
            _ => break,
        }
    }
    i < end && !matches!(chars[i], '#' | '[' | '{' | '"' | '\'' | '|' | '>')
}

/// Record whether an explicit-key-body mapping entry's value continues as a
/// plain scalar on deeper lines or starts a nested block value node.
pub(in crate::lexer) fn set_yaml_explicit_mapping_value(
    chars: &[char],
    colon: usize,
    end: usize,
    key_indent: usize,
    state: &mut LexState,
) {
    let Some(explicit) = state.yaml_explicit_key.as_mut() else {
        return;
    };
    if yaml_after_colon_is_empty(chars, colon + 1, end) {
        explicit.pending_value_indent = Some(key_indent);
    } else if yaml_value_starts_plain_scalar(chars, colon + 1, end) {
        explicit.value_continuation_indent = Some(key_indent);
    }
}

/// Emit a plain scalar line continuing a mapping value inside an explicit key
/// body: the whole trimmed text is classified as a value scalar, not a key.
pub(in crate::lexer) fn emit_yaml_plain_value_continuation(
    keywords: &HashSet<String>,
    chars: &[char],
    start: usize,
    end: usize,
    tokens: &mut Vec<Token>,
) {
    let mut comment = None;
    let mut i = start;
    while i < end {
        if chars[i] == '#' && i > start && chars[i - 1].is_whitespace() {
            comment = Some(i);
            break;
        }
        i += 1;
    }
    let mut token_end = comment.unwrap_or(end);
    while token_end > start && chars[token_end - 1].is_whitespace() {
        token_end -= 1;
    }
    if token_end > start {
        let text: String = chars[start..token_end].iter().collect();
        tokens.push(Token::new(
            start,
            token_end,
            classify_yaml_scalar(keywords, &text),
        ));
    }
    if let Some(comment_start) = comment {
        tokens.push(Token::new(comment_start, end, TokenKind::Comment));
    }
}

/// Scan a YAML block scalar header (`|` / `>`) at `start`. A valid header has
/// at most one chomping indicator (`+` / `-`) and at most one indentation
/// digit (`1`..=`9`), in either order, followed by whitespace, a comment, or
/// end of line. Returns the header end offset when valid.
pub(in crate::lexer) fn scan_yaml_block_scalar_header(
    chars: &[char],
    start: usize,
    end: usize,
) -> Option<usize> {
    let mut j = start + 1;
    let mut chomp = false;
    let mut indent_digit = false;
    while j < end {
        match chars[j] {
            '+' | '-' if !chomp => {
                chomp = true;
                j += 1;
            }
            '1'..='9' if !indent_digit => {
                indent_digit = true;
                j += 1;
            }
            _ => break,
        }
    }
    if j >= end || chars[j].is_whitespace() || chars[j] == '#' {
        Some(j)
    } else {
        None
    }
}

/// Emit a block scalar header (`|` / `>`) and switch to block body mode, or
/// mark the indicator plus trailing text as `ERROR` when malformed.
pub(in crate::lexer) fn emit_yaml_block_scalar_header(
    chars: &[char],
    start: usize,
    end: usize,
    line_indent: usize,
    state: &mut LexState,
    tokens: &mut Vec<Token>,
) {
    if let Some(header_end) = scan_yaml_block_scalar_header(chars, start, end) {
        let mut k = header_end;
        while k < end && matches!(chars[k], ' ' | '\t') {
            k += 1;
        }
        if k >= end || chars[k] == '#' {
            tokens.push(Token::new(start, header_end, TokenKind::Text));
            state.yaml_block_indent = Some(line_indent);
            if k < end {
                tokens.push(Token::new(k, end, TokenKind::Comment));
            }
            return;
        }
    }
    tokens.push(Token::new(start, end, TokenKind::Error));
}

/// Whether a flow collection starting at `start` (which holds `[` or `{`)
/// closes on this line.
pub(in crate::lexer) fn yaml_flow_collection_closes_on_line(
    chars: &[char],
    start: usize,
    end: usize,
) -> bool {
    let mut i = start;
    let mut depth = 0usize;
    while i < end {
        let ch = chars[i];
        if ch == '"' || ch == '\'' {
            let (next, closed) = scan_yaml_quoted(chars, i, ch, end);
            if !closed {
                return false;
            }
            i = next;
            continue;
        }
        if ch == '#' && (i == start || chars[i - 1].is_whitespace()) {
            return false;
        }
        match ch {
            '[' | '{' => depth += 1,
            ']' | '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return true;
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// Whether this line closes the currently open flow collection and does not
/// follow the matching closing bracket with a mapping-key `:`. `depth` is the
/// current flow stack depth.
pub(in crate::lexer) fn yaml_flow_line_closes_root_without_separator(
    chars: &[char],
    start: usize,
    end: usize,
    mut depth: usize,
) -> bool {
    let mut i = start;
    while i < end {
        let ch = chars[i];
        if ch == '"' || ch == '\'' {
            let (next, closed) = scan_yaml_quoted(chars, i, ch, end);
            if !closed {
                return false;
            }
            i = next;
            continue;
        }
        if ch == '#' && (i == start || chars[i - 1].is_whitespace()) {
            return false;
        }
        match ch {
            '[' | '{' => depth += 1,
            ']' | '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let mut j = i + 1;
                    while j < end && matches!(chars[j], ' ' | '\t') {
                        j += 1;
                    }
                    let has_separator =
                        j < end && chars[j] == ':' && yaml_colon_ends_token(chars, j, end);
                    return !has_separator;
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// Return the index of the `[` when the block node at `start` begins an
/// unclosed flow sequence that can act as a multi-line mapping key
/// (`[a,\n b]: c`).
pub(in crate::lexer) fn yaml_block_flow_key_start(
    chars: &[char],
    start: usize,
    end: usize,
) -> Option<usize> {
    let mut i = start;
    loop {
        while i < end && matches!(chars[i], ' ' | '\t') {
            i += 1;
        }
        if i >= end {
            return None;
        }
        match chars[i] {
            '!' => i = scan_yaml_tag(chars, i, end),
            '&' | '*' if i + 1 < end && !is_yaml_anchor_delim(chars[i + 1]) => {
                i += 1;
                while i < end && !is_yaml_anchor_delim(chars[i]) {
                    i += 1;
                }
            }
            _ => break,
        }
    }
    (i < end && chars[i] == '[' && !yaml_flow_collection_closes_on_line(chars, i, end)).then_some(i)
}

/// Maximum number of following lines inspected when resolving whether a
/// block-level open flow collection is a mapping key.
pub(in crate::lexer) const YAML_FLOW_LOOKAHEAD_MAX_LINES: usize = 256;

/// Scan one line inside an open flow collection, updating bracket depth and
/// quote state. Returns the index of the character that closes the root
/// collection (`depth` reaches 0), if any.
pub(in crate::lexer) fn scan_yaml_flow_lookahead_line(
    chars: &[char],
    start: usize,
    end: usize,
    depth: &mut usize,
    quote: &mut Option<char>,
) -> Option<usize> {
    let mut i = start;
    while i < end {
        let ch = chars[i];
        if let Some(q) = *quote {
            if q == '"' {
                if ch == '\\' {
                    i += 2;
                    continue;
                }
                if ch == '"' {
                    *quote = None;
                }
            } else if ch == '\'' {
                if i + 1 < end && chars[i + 1] == '\'' {
                    i += 2;
                    continue;
                }
                *quote = None;
            }
            i += 1;
            continue;
        }
        if ch == '#' && (i == start || chars[i - 1].is_whitespace()) {
            break;
        }
        match ch {
            '"' | '\'' => *quote = Some(ch),
            '[' | '{' => *depth += 1,
            ']' | '}' => {
                *depth = depth.saturating_sub(1);
                if *depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Whether a root flow collection closing at `close` is followed by a
/// mapping-key `:` separator on the same line.
pub(in crate::lexer) fn yaml_flow_close_has_separator(
    chars: &[char],
    close: usize,
    end: usize,
) -> bool {
    let mut j = close + 1;
    while j < end && matches!(chars[j], ' ' | '\t' | '\r' | '\n') {
        j += 1;
    }
    j < end && chars[j] == ':' && yaml_colon_ends_token(chars, j, end)
}

/// Resolve a block-level open flow sequence as a key when its root closing
/// line is followed by `:`, or as a value otherwise. Returns the decision (if
/// the collection closed within the lookahead limit) and the number of
/// following lines inspected.
pub(in crate::lexer) fn yaml_flow_lookahead_decision(
    chars: &[char],
    root_start: usize,
    end: usize,
    lookahead: &mut dyn FnMut(usize) -> Option<String>,
) -> (Option<bool>, u32) {
    let mut depth = 0usize;
    let mut quote = None;
    if let Some(close) =
        scan_yaml_flow_lookahead_line(chars, root_start, end, &mut depth, &mut quote)
    {
        return (Some(yaml_flow_close_has_separator(chars, close, end)), 0);
    }
    for offset in 0..YAML_FLOW_LOOKAHEAD_MAX_LINES {
        let Some(next) = lookahead(offset) else {
            return (None, (offset + 1) as u32);
        };
        let line: Vec<char> = next.trim_end_matches(['\r', '\n']).chars().collect();
        let line_end = line.len();
        if let Some(close) =
            scan_yaml_flow_lookahead_line(&line, 0, line_end, &mut depth, &mut quote)
        {
            let is_key = yaml_flow_close_has_separator(&line, close, line_end);
            return (Some(is_key), (offset + 1) as u32);
        }
    }
    (None, YAML_FLOW_LOOKAHEAD_MAX_LINES as u32)
}

/// Tokenize a YAML value / scalar region `chars[start..end]`.
#[allow(clippy::too_many_arguments)]
pub(in crate::lexer) fn scan_yaml_inline(
    keywords: &HashSet<String>,
    chars: &[char],
    start: usize,
    end: usize,
    line_indent: usize,
    mut at_value_start: bool,
    mut key_flow_candidate: bool,
    state: &mut LexState,
    tokens: &mut Vec<Token>,
) {
    let mut i = start;
    while i < end {
        while i < end && matches!(chars[i], ' ' | '\t') {
            i += 1;
        }
        if i >= end {
            break;
        }
        let c = chars[i];
        if c == '#' && (i == 0 || chars[i - 1].is_whitespace()) {
            tokens.push(Token::new(i, end, TokenKind::Comment));
            break;
        }
        if at_value_start && matches!(c, '|' | '>') {
            // Trailing junk after the header is an error and must not start a
            // block scalar body on following lines.
            emit_yaml_block_scalar_header(chars, i, end, line_indent, state, tokens);
            break;
        }
        let flow_expects_key = matches!(
            state.yaml_flow_stack.last(),
            Some(YamlFlowContext::Mapping { expect_key: true })
        );
        let in_key_sequence = matches!(
            state.yaml_flow_stack.last(),
            Some(YamlFlowContext::KeySequence)
        );
        let in_flow = !state.yaml_flow_stack.is_empty();
        let key_flow_here = key_flow_candidate;
        if !matches!(c, '!' | '&' | '*') {
            key_flow_candidate = false;
        }
        match c {
            '"' | '\'' => {
                at_value_start = false;
                let (j, closed) = scan_yaml_quoted(chars, i, c, end);
                let mut k = j;
                while k < end && matches!(chars[k], ' ' | '\t') {
                    k += 1;
                }
                let kind = if in_key_sequence || (flow_expects_key && k < end && chars[k] == ':') {
                    TokenKind::Identifier
                } else {
                    TokenKind::String
                };
                tokens.push(Token::new(i, j, kind));
                i = j;
                if !closed {
                    state.in_string = Some(c);
                    state.yaml_string_is_value = kind == TokenKind::String;
                    break;
                }
                continue;
            }
            '&' | '*' => {
                if i + 1 < end && !is_yaml_anchor_delim(chars[i + 1]) {
                    let mut j = i + 1;
                    while j < end && !is_yaml_anchor_delim(chars[j]) {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Reference));
                    i = j;
                    // An anchor/alias may precede a block scalar indicator.
                    continue;
                }
                at_value_start = false;
            }
            '!' => {
                let j = scan_yaml_tag(chars, i, end);
                tokens.push(Token::new(i, j, TokenKind::Reference));
                i = j;
                // A tag may precede a block scalar indicator (`!!str |`).
                continue;
            }
            '?' if flow_expects_key && (i + 1 >= end || chars[i + 1].is_whitespace()) => {
                at_value_start = false;
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            '[' | '{' if in_flow || at_value_start => {
                at_value_start = false;
                let context = if c == '[' {
                    let parent_expects_key = matches!(
                        state.yaml_flow_stack.last(),
                        Some(YamlFlowContext::Mapping { expect_key: true })
                    );
                    if parent_expects_key || in_key_sequence || key_flow_here {
                        YamlFlowContext::KeySequence
                    } else {
                        YamlFlowContext::Sequence
                    }
                } else {
                    YamlFlowContext::Mapping { expect_key: true }
                };
                state.yaml_flow_stack.push(context);
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            ']' | '}' if in_flow => {
                at_value_start = false;
                let closes = matches!(
                    (c, state.yaml_flow_stack.last()),
                    (
                        ']',
                        Some(YamlFlowContext::Sequence | YamlFlowContext::KeySequence)
                    ) | ('}', Some(YamlFlowContext::Mapping { .. }))
                );
                if closes {
                    state.yaml_flow_stack.pop();
                    if state.yaml_flow_stack.is_empty() {
                        state.yaml_tentative_flow_key = false;
                    }
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            ',' if in_flow => {
                at_value_start = false;
                if let Some(YamlFlowContext::Mapping { expect_key }) =
                    state.yaml_flow_stack.last_mut()
                {
                    *expect_key = true;
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            ':' => {
                at_value_start = false;
                if let Some(YamlFlowContext::Mapping { expect_key }) =
                    state.yaml_flow_stack.last_mut()
                {
                    *expect_key = false;
                }
                if state.yaml_flow_stack.is_empty() {
                    state.yaml_explicit_key = None;
                    // A block-level separator after a closed flow key starts
                    // a value that may itself be a flow collection.
                    at_value_start = true;
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            _ => {
                at_value_start = false;
            }
        }
        // Plain scalar: runs to a comment, flow indicator (only inside a
        // flow collection; block plain scalars may contain `[`/`{`/`,`), or
        // `:` separator.
        let token_start = i;
        let mut j = i;
        while j < end {
            let d = chars[j];
            if matches!(d, '\r' | '\n') {
                break;
            }
            if in_flow && matches!(d, '[' | ']' | '{' | '}' | ',') {
                break;
            }
            if d == ':' && yaml_colon_ends_token(chars, j, end) {
                break;
            }
            if d == '#' && j > token_start && chars[j - 1].is_whitespace() {
                break;
            }
            j += 1;
        }
        let mut token_end = j;
        while token_end > token_start && chars[token_end - 1].is_whitespace() {
            token_end -= 1;
        }
        if token_end > token_start {
            let mut k = token_end;
            while k < end && matches!(chars[k], ' ' | '\t') {
                k += 1;
            }
            let kind = if in_key_sequence
                || (flow_expects_key
                    && k < end
                    && chars[k] == ':'
                    && yaml_colon_ends_token(chars, k, end))
            {
                TokenKind::Identifier
            } else {
                let text: String = chars[token_start..token_end].iter().collect();
                classify_yaml_scalar(keywords, &text)
            };
            tokens.push(Token::new(token_start, token_end, kind));
            i = token_end;
        } else {
            i = j.max(i + 1);
        }
    }
}

pub(in crate::lexer) fn classify_yaml_scalar(keywords: &HashSet<String>, text: &str) -> TokenKind {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return TokenKind::String;
    }
    if is_yaml_keyword(keywords, trimmed) {
        return TokenKind::Keyword;
    }
    if is_yaml_number(trimmed) {
        return TokenKind::Number;
    }
    TokenKind::String
}

pub(in crate::lexer) fn is_yaml_keyword(keywords: &HashSet<String>, text: &str) -> bool {
    if keywords.contains(text) {
        return true;
    }
    // `langs.model.xml` lists `true false yes no`; YAML also defines `null`
    // (and the YAML 1.1 forms) as core scalar keywords.
    let lower = text.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~"
    )
}

pub(in crate::lexer) fn is_yaml_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let mut i = 0;
    if matches!(bytes[i], b'+' | b'-') {
        i += 1;
    }
    if i >= bytes.len() {
        return false;
    }
    if i + 1 < bytes.len()
        && bytes[i] == b'0'
        && matches!(bytes[i + 1], b'x' | b'X' | b'o' | b'O' | b'b' | b'B')
    {
        let kind = bytes[i + 1];
        i += 2;
        let mut digits = 0;
        while i < bytes.len() {
            let byte = bytes[i];
            let valid = match kind {
                b'x' | b'X' => byte.is_ascii_hexdigit(),
                b'o' | b'O' => matches!(byte, b'0'..=b'7'),
                _ => matches!(byte, b'0' | b'1'),
            };
            if valid {
                digits += 1;
                i += 1;
            } else if byte == b'_' {
                i += 1;
            } else {
                return false;
            }
        }
        return digits > 0;
    }
    let mut digits = 0;
    let mut saw_dot = false;
    while i < bytes.len() {
        match bytes[i] {
            b'0'..=b'9' => {
                digits += 1;
                i += 1;
            }
            b'_' => {
                i += 1;
            }
            b',' if i > 0
                && i + 1 < bytes.len()
                && bytes[i - 1].is_ascii_digit()
                && bytes[i + 1].is_ascii_digit() =>
            {
                i += 1;
            }
            b'.' if !saw_dot => {
                saw_dot = true;
                i += 1;
            }
            b'e' | b'E' => {
                if digits == 0 {
                    return false;
                }
                i += 1;
                if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
                    i += 1;
                }
                let mut exp_digits = 0;
                while i < bytes.len() {
                    match bytes[i] {
                        b'0'..=b'9' => {
                            exp_digits += 1;
                            i += 1;
                        }
                        b'_' => {
                            i += 1;
                        }
                        _ => return false,
                    }
                }
                return exp_digits > 0;
            }
            _ => return false,
        }
    }
    digits > 0
}

impl Lexer {
    /// Tokenize one line of YAML (keys, comments, quoted strings, block
    /// scalars, anchors, document markers, and plain/typed scalar values).
    pub(in crate::lexer) fn tokenize_yaml(
        &self,
        line: &str,
        state: LexState,
    ) -> (Vec<Token>, LexState) {
        self.tokenize_yaml_line(line, state, None)
    }
}

impl Lexer {
    /// Tokenize one YAML line with optional lookahead over following lines.
    pub(in crate::lexer) fn tokenize_yaml_line(
        &self,
        line: &str,
        mut state: LexState,
        mut lookahead: Option<&mut dyn FnMut(usize) -> Option<String>>,
    ) -> (Vec<Token>, LexState) {
        state.yaml_lookahead_span = 0;
        let chars: Vec<char> = line.chars().collect();
        let end = chars
            .iter()
            .rposition(|ch| !matches!(ch, '\r' | '\n'))
            .map_or(0, |pos| pos + 1);
        let mut tokens = Vec::new();

        // Continue a quoted scalar from the previous line.
        if let Some(quote) = state.in_string {
            let in_explicit_key = state.yaml_explicit_key.is_some();
            let (token_end, closed) = scan_yaml_quote_body(&chars, 0, quote, end);
            if token_end > 0 {
                let kind = if state.yaml_string_is_value || !in_explicit_key {
                    TokenKind::String
                } else {
                    TokenKind::Identifier
                };
                tokens.push(Token::new(0, token_end, kind));
            }
            if closed {
                state.in_string = None;
                state.yaml_string_is_value = false;
                scan_yaml_inline(
                    &self.keywords,
                    &chars,
                    token_end,
                    end,
                    yaml_space_count(&chars, end),
                    false,
                    false,
                    &mut state,
                    &mut tokens,
                );
            }
            return (tokens, state);
        }

        // Continue a block scalar body while lines stay blank or deeper than
        // the parent line's indentation.
        if let Some(parent_indent) = state.yaml_block_indent {
            let indent = yaml_space_count(&chars, end);
            let blank = chars[..end].iter().all(|ch| ch.is_whitespace());
            if indent > parent_indent || blank {
                if end > 0 {
                    tokens.push(Token::new(0, end, TokenKind::Text));
                }
                return (tokens, state);
            }
            state.yaml_block_indent = None;
        }

        // Continue an open flow collection (`{...}` / `[...]`) on this line.
        if !state.yaml_flow_stack.is_empty() {
            let indent = yaml_space_count(&chars, end);
            if indent >= end {
                return (tokens, state);
            }
            if chars[indent] == '\t' {
                tokens.push(Token::new(0, end, TokenKind::Error));
                return (tokens, state);
            }
            if chars[indent] == '#' {
                tokens.push(Token::new(indent, end, TokenKind::Comment));
                return (tokens, state);
            }
            if state.yaml_tentative_flow_key
                && state.yaml_flow_stack.first() == Some(&YamlFlowContext::KeySequence)
                && yaml_flow_line_closes_root_without_separator(
                    &chars,
                    indent,
                    end,
                    state.yaml_flow_stack.len(),
                )
            {
                for context in &mut state.yaml_flow_stack {
                    if matches!(context, YamlFlowContext::KeySequence) {
                        *context = YamlFlowContext::Sequence;
                    }
                }
                state.yaml_tentative_flow_key = false;
            }
            scan_yaml_inline(
                &self.keywords,
                &chars,
                indent,
                end,
                indent,
                false,
                false,
                &mut state,
                &mut tokens,
            );
            if state.yaml_flow_stack.is_empty() {
                state.yaml_tentative_flow_key = false;
            }
            return (tokens, state);
        }

        state.yaml_tentative_flow_key = false;
        let document_marker = (starts_with(&chars, 0, "---") || starts_with(&chars, 0, "..."))
            && chars
                .get(3)
                .is_none_or(|ch| ch.is_whitespace() || *ch == '#');
        if document_marker {
            state.yaml_explicit_key = None;
            state.yaml_pending_value_indent = None;
            if end > 0 {
                tokens.push(Token::new(0, end, TokenKind::Document));
            }
            return (tokens, state);
        }

        let indent = yaml_space_count(&chars, end);
        if indent >= end {
            return (tokens, state);
        }
        if chars[indent] == '\t' {
            tokens.push(Token::new(0, end, TokenKind::Error));
            return (tokens, state);
        }
        if chars[indent] == '#' {
            tokens.push(Token::new(indent, end, TokenKind::Comment));
            return (tokens, state);
        }

        // Finish a block explicit key entry whose `?` indicator appeared on an
        // earlier line. Indented lines are key body/continuation, while a `:`
        // at the indicator column is the explicit value separator.
        if let Some(explicit) = state.yaml_explicit_key {
            if indent > explicit.indent {
                if let Some(value_indent) = explicit.value_continuation_indent
                    && indent > value_indent
                {
                    emit_yaml_plain_value_continuation(
                        &self.keywords,
                        &chars,
                        indent,
                        end,
                        &mut tokens,
                    );
                    state.yaml_explicit_key = Some(explicit);
                    return (tokens, state);
                }
                let mut next = explicit;
                next.has_key = true;
                if next
                    .value_continuation_indent
                    .is_some_and(|value_indent| indent <= value_indent)
                {
                    next.value_continuation_indent = None;
                }
                let value_node = next
                    .pending_value_indent
                    .is_some_and(|value_indent| indent > value_indent);
                next.pending_value_indent = None;
                state.yaml_explicit_key = Some(next);
                scan_yaml_explicit_key(
                    &self.keywords,
                    &chars,
                    indent,
                    end,
                    indent,
                    value_node,
                    &mut state,
                    &mut tokens,
                );
                match state.yaml_explicit_key {
                    Some(mut updated) => {
                        updated.has_key = true;
                        state.yaml_explicit_key = Some(updated);
                    }
                    None => {
                        next.has_key = true;
                        state.yaml_explicit_key = Some(next);
                    }
                }
                return (tokens, state);
            }
            if indent == explicit.indent
                && chars[indent] == ':'
                && yaml_colon_ends_token(&chars, indent, end)
            {
                state.yaml_explicit_key = None;
                tokens.push(Token::new(indent, indent + 1, TokenKind::Operator));
                scan_yaml_inline(
                    &self.keywords,
                    &chars,
                    indent + 1,
                    end,
                    explicit.indent,
                    true,
                    false,
                    &mut state,
                    &mut tokens,
                );
                return (tokens, state);
            }
            state.yaml_explicit_key = None;
        }

        let mut value_node = false;
        if let Some(value_indent) = state.yaml_pending_value_indent {
            if indent > value_indent {
                value_node = true;
            }
            state.yaml_pending_value_indent = None;
        }

        // Leading sequence indicators (`- item`, `- - item`).
        let mut i = indent;
        let mut last_sequence_indent = None;
        loop {
            if i < end && chars[i] == '-' && (i + 1 >= end || chars[i + 1].is_whitespace()) {
                last_sequence_indent = Some(i);
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                while i < end && chars[i].is_whitespace() {
                    i += 1;
                }
                continue;
            }
            break;
        }
        if i >= end {
            if let Some(dash_indent) = last_sequence_indent {
                state.yaml_pending_value_indent = Some(dash_indent);
            }
            return (tokens, state);
        }
        if chars[i] == '#' && (i == 0 || chars[i - 1].is_whitespace()) {
            tokens.push(Token::new(i, end, TokenKind::Comment));
            if let Some(dash_indent) = last_sequence_indent {
                state.yaml_pending_value_indent = Some(dash_indent);
            }
            return (tokens, state);
        }

        // Explicit key indicator (`? key`).
        let explicit_indent = i;
        let explicit_key = chars[i] == '?' && (i + 1 >= end || chars[i + 1].is_whitespace());
        if explicit_key {
            tokens.push(Token::new(i, i + 1, TokenKind::Operator));
            i += 1;
            while i < end && chars[i].is_whitespace() {
                i += 1;
            }
            if i >= end {
                state.yaml_explicit_key = Some(YamlExplicitKey {
                    indent: explicit_indent,
                    has_key: false,
                    value_continuation_indent: None,
                    pending_value_indent: None,
                });
                return (tokens, state);
            }
            if chars[i] == '#' && (i == 0 || chars[i - 1].is_whitespace()) {
                tokens.push(Token::new(i, end, TokenKind::Comment));
                state.yaml_explicit_key = Some(YamlExplicitKey {
                    indent: explicit_indent,
                    has_key: false,
                    value_continuation_indent: None,
                    pending_value_indent: None,
                });
                return (tokens, state);
            }
        }

        if let Some(colon) = find_yaml_key_colon(&chars, i, end) {
            emit_yaml_block_key(&self.keywords, &chars, i, colon, &mut state, &mut tokens);
            tokens.push(Token::new(colon, colon + 1, TokenKind::Operator));
            if !explicit_key && yaml_after_colon_is_empty(&chars, colon + 1, end) {
                state.yaml_pending_value_indent = Some(i);
            }
            scan_yaml_inline(
                &self.keywords,
                &chars,
                colon + 1,
                end,
                i,
                true,
                false,
                &mut state,
                &mut tokens,
            );
            if state.yaml_flow_stack.is_empty() {
                state.yaml_tentative_flow_key = false;
            }
        } else if explicit_key {
            state.yaml_explicit_key = Some(YamlExplicitKey {
                indent: explicit_indent,
                has_key: true,
                value_continuation_indent: None,
                pending_value_indent: None,
            });
            scan_yaml_explicit_key(
                &self.keywords,
                &chars,
                i,
                end,
                explicit_indent,
                false,
                &mut state,
                &mut tokens,
            );
        } else {
            let key_flow_start = if value_node {
                None
            } else {
                yaml_block_flow_key_start(&chars, i, end)
            };
            let mut key_flow_candidate = key_flow_start.is_some();
            if let Some(root_start) = key_flow_start {
                if let Some(callback) = lookahead.as_mut() {
                    let (decision, span) =
                        yaml_flow_lookahead_decision(&chars, root_start, end, &mut **callback);
                    state.yaml_lookahead_span = span;
                    if let Some(is_key) = decision {
                        key_flow_candidate = is_key;
                    }
                }
                if key_flow_candidate {
                    state.yaml_tentative_flow_key = true;
                }
            }
            scan_yaml_inline(
                &self.keywords,
                &chars,
                i,
                end,
                indent,
                true,
                key_flow_candidate,
                &mut state,
                &mut tokens,
            );
            if state.yaml_flow_stack.is_empty() {
                state.yaml_tentative_flow_key = false;
            }
        }

        (tokens, state)
    }
}
