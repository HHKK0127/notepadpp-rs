//! markdown language tokenizer.

use super::markup::{is_tag_name_char, is_tag_name_start};
use crate::lexer::*;

/// Determine the tokenizer kind for `language`. Returns `None` (no
/// highlighting) for languages without comments and without registered
pub(in crate::lexer) fn is_markdown_escapable(ch: char) -> bool {
    matches!(
        ch,
        '!' | '"'
            | '#'
            | '$'
            | '%'
            | '&'
            | '\''
            | '('
            | ')'
            | '*'
            | '+'
            | ','
            | '-'
            | '.'
            | '/'
            | ':'
            | ';'
            | '<'
            | '='
            | '>'
            | '?'
            | '@'
            | '['
            | '\\'
            | ']'
            | '^'
            | '_'
            | '`'
            | '{'
            | '|'
            | '}'
            | '~'
    )
}

/// Advance a column position by one character, expanding tabs to 4-column
/// stops.
fn markdown_advance_column(column: usize, ch: char) -> usize {
    if ch == '\t' {
        (column / 4 + 1) * 4
    } else {
        column + 1
    }
}

/// Leading whitespace character count and indentation width in columns,
/// expanding tabs to 4-column stops anchored at `base_column`.
pub(in crate::lexer) fn markdown_indent_span(
    chars: &[char],
    start: usize,
    base_column: usize,
) -> (usize, usize) {
    let mut column = base_column;
    let mut i = start;
    while i < chars.len() {
        match chars[i] {
            ' ' | '\t' => {
                column = markdown_advance_column(column, chars[i]);
                i += 1;
            }
            _ => break,
        }
    }
    (i - start, column - base_column)
}

/// Index of the first non-whitespace character when `chars[start..]` is
/// indented by at most three columns from `base_column`, or `chars.len()` when
/// it is indented by four or more columns (an indented code block, not a
/// block opener).
pub(in crate::lexer) fn markdown_block_start(
    chars: &[char],
    start: usize,
    base_column: usize,
) -> usize {
    let (ws_chars, columns) = markdown_indent_span(chars, start, base_column);
    if columns <= 3 {
        start + ws_chars
    } else {
        chars.len()
    }
}

/// Column position of `end` in `chars`, expanding tabs to 4-column stops.
pub(in crate::lexer) fn markdown_column_at(chars: &[char], end: usize) -> usize {
    let mut columns = 0usize;
    for &ch in &chars[..end.min(chars.len())] {
        columns = markdown_advance_column(columns, ch);
    }
    columns
}

/// Content-column indentation of a list marker ending at `marker_end`.
pub(in crate::lexer) fn markdown_list_content_indent(chars: &[char], marker_end: usize) -> usize {
    let marker_end_col = markdown_column_at(chars, marker_end);
    let mut i = marker_end;
    while i < chars.len() && matches!(chars[i], ' ' | '\t') {
        i += 1;
    }
    let padding = markdown_column_at(chars, i) - marker_end_col;
    let padding = if (1..=4).contains(&padding) {
        padding
    } else {
        1
    };
    marker_end_col + padding
}

pub(in crate::lexer) fn is_markdown_fence_close(
    chars: &[char],
    fence: MarkdownFenceState,
    base_indent: usize,
    base_column: usize,
) -> bool {
    let (mut i, indent) = markdown_indent_span(chars, 0, base_column);
    if indent > base_indent + 3 {
        return false;
    }
    if chars.get(i) != Some(&fence.marker) {
        return false;
    }
    let mut len = 0usize;
    while i < chars.len() && chars[i] == fence.marker {
        i += 1;
        len += 1;
    }
    len >= fence.len && chars[i..].iter().all(|ch| ch.is_whitespace())
}

/// Parsed CommonMark block quote prefix at the start of a line.
struct MarkdownQuotePrefix {
    markers: Vec<(usize, usize)>,
    content_start: usize,
    content_column: usize,
}

/// Parse up to `max_depth` block quote markers at the start of `chars`.
///
/// Each marker is `>` optionally followed by one space or tab, and consecutive
/// markers may be separated by up to three columns of spaces or tabs (tab
/// stops at 4 columns). Returns `None` when no marker is present.
fn markdown_parse_quote_prefix(chars: &[char], max_depth: usize) -> Option<MarkdownQuotePrefix> {
    let n = chars.len();
    if max_depth == 0 || n == 0 {
        return None;
    }
    let (leading_ws, leading_columns) = markdown_indent_span(chars, 0, 0);
    if leading_columns > 3 {
        return None;
    }
    let mut i = leading_ws;
    let mut column = leading_columns;
    let mut markers = Vec::new();
    loop {
        if markers.len() >= max_depth || chars.get(i) != Some(&'>') {
            break;
        }
        markers.push((i, i + 1));
        column = markdown_advance_column(column, '>');
        i += 1;
        if i < n && matches!(chars[i], ' ' | '\t') {
            column = markdown_advance_column(column, chars[i]);
            i += 1;
        }
        if markers.len() >= max_depth {
            break;
        }
        // Allow up to three columns of indentation between nested markers.
        // Track the column incrementally so nested markers are parsed in one
        // pass rather than rescanning from the start of the line.
        let base_column = column;
        let mut scan_column = column;
        let mut j = i;
        while j < n && matches!(chars[j], ' ' | '\t') {
            let next_column = markdown_advance_column(scan_column, chars[j]);
            if next_column - base_column > 3 {
                break;
            }
            scan_column = next_column;
            j += 1;
        }
        if j < n && chars[j] == '>' && scan_column - base_column <= 3 {
            i = j;
            column = scan_column;
            continue;
        }
        break;
    }
    if markers.is_empty() {
        return None;
    }
    Some(MarkdownQuotePrefix {
        markers,
        content_start: i,
        content_column: column,
    })
}

/// Emit the fence opener tokens at `fence_start` and return the new fence state.
fn push_markdown_fence_open(
    chars: &[char],
    n: usize,
    fence_start: usize,
    marker: char,
    run_len: usize,
    tokens: &mut Vec<Token>,
) -> MarkdownFenceState {
    let run_end = fence_start + run_len;
    tokens.push(Token::new(
        fence_start,
        run_end,
        TokenKind::MarkdownCodeBlock,
    ));
    if chars[run_end..].iter().any(|ch| !ch.is_whitespace()) {
        tokens.push(Token::new(run_end, n, TokenKind::MarkdownFenceInfo));
    }
    MarkdownFenceState {
        marker,
        len: run_len,
    }
}

/// A fence opener placed at the content column of a list marker.
fn markdown_list_fence_open(
    chars: &[char],
    marker_end: usize,
    content_base_col: usize,
    content_col: usize,
) -> Option<(usize, char, usize)> {
    let n = chars.len();
    let mut i = marker_end;
    while i < n && matches!(chars[i], ' ' | '\t') {
        i += 1;
    }
    if markdown_column_at(chars, i) - content_base_col != content_col {
        return None;
    }
    let (marker, len) = markdown_fence_open(chars, i)?;
    Some((i, marker, len))
}

pub(in crate::lexer) fn is_markdown_setext_underline(chars: &[char], start: usize) -> bool {
    let mut end = chars.len();
    while end > start && matches!(chars[end - 1], ' ' | '\t') {
        end -= 1;
    }
    if end <= start {
        return false;
    }
    let marker = chars[start];
    matches!(marker, '=' | '-') && chars[start..end].iter().all(|&ch| ch == marker)
}

pub(in crate::lexer) fn is_markdown_hrule(chars: &[char], start: usize) -> bool {
    let mut marker = None;
    let mut count = 0usize;
    for &ch in &chars[start..] {
        if matches!(ch, ' ' | '\t') {
            continue;
        }
        if !matches!(ch, '-' | '*' | '_') {
            return false;
        }
        match marker {
            Some(existing) if existing != ch => return false,
            None => marker = Some(ch),
            _ => {}
        }
        count += 1;
    }
    count >= 3
}

pub(in crate::lexer) fn markdown_fence_open(chars: &[char], start: usize) -> Option<(char, usize)> {
    let marker = *chars.get(start)?;
    if !matches!(marker, '`' | '~') {
        return None;
    }
    let mut end = start;
    while end < chars.len() && chars[end] == marker {
        end += 1;
    }
    let len = end - start;
    if len < 3 {
        return None;
    }
    if marker == '`' && chars[end..].contains(&'`') {
        return None;
    }
    Some((marker, len))
}

pub(in crate::lexer) fn markdown_ordered_list_marker(
    chars: &[char],
    start: usize,
) -> Option<usize> {
    let n = chars.len();
    if start >= n {
        return None;
    }
    if chars[start] == '#'
        && chars.get(start + 1) == Some(&'.')
        && (start + 2 == n || matches!(chars[start + 2], ' ' | '\t'))
    {
        return Some(start + 2);
    }
    if !chars[start].is_ascii_digit() {
        return None;
    }
    let mut j = start;
    while j < n && chars[j].is_ascii_digit() && j - start < 9 {
        j += 1;
    }
    if j - start == 0 || j - start > 9 {
        return None;
    }
    if j < n && matches!(chars[j], '.' | ')') && (j + 1 == n || matches!(chars[j + 1], ' ' | '\t'))
    {
        return Some(j + 1);
    }
    None
}

pub(in crate::lexer) fn markdown_autolink_end(chars: &[char], start: usize) -> Option<usize> {
    if chars.get(start) != Some(&'<') {
        return None;
    }
    let n = chars.len();
    let mut end = start + 1;
    while end < n && chars[end] != '>' {
        if chars[end].is_whitespace() || chars[end] == '<' {
            return None;
        }
        end += 1;
    }
    if end >= n || end == start + 1 {
        return None;
    }
    let inner = &chars[start + 1..end];
    let is_scheme = inner[0].is_ascii_alphabetic() && {
        let mut k = 1;
        while k < inner.len()
            && (inner[k].is_ascii_alphanumeric() || matches!(inner[k], '+' | '-' | '.'))
        {
            k += 1;
        }
        k + 1 < inner.len() && inner[k] == ':'
    };
    let is_email = inner
        .iter()
        .position(|&ch| ch == '@')
        .is_some_and(|at| at > 0 && at + 1 < inner.len() && inner[at + 1..].contains(&'.'));
    (is_scheme || is_email).then_some(end + 1)
}

pub(in crate::lexer) fn markdown_link_end(chars: &[char], start: usize) -> Option<usize> {
    let n = chars.len();
    let open = if chars[start] == '!' {
        if chars.get(start + 1) != Some(&'[') {
            return None;
        }
        start + 1
    } else if chars[start] == '[' {
        start
    } else {
        return None;
    };
    let mut j = open + 1;
    let mut depth = 1usize;
    while j < n {
        if chars[j] == '\\' {
            j = (j + 2).min(n);
            continue;
        }
        match chars[j] {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    if j >= n || chars[j] != ']' {
        return None;
    }
    let after = j + 1;
    if after < n && chars[after] == '(' {
        let mut k = after + 1;
        let mut parens = 1usize;
        while k < n {
            if chars[k] == '\\' {
                k = (k + 2).min(n);
                continue;
            }
            match chars[k] {
                '(' => parens += 1,
                ')' => {
                    parens -= 1;
                    if parens == 0 {
                        return Some(k + 1);
                    }
                }
                _ => {}
            }
            k += 1;
        }
        return None;
    }
    if after < n && chars[after] == '[' {
        let mut k = after + 1;
        while k < n {
            if chars[k] == '\\' {
                k = (k + 2).min(n);
                continue;
            }
            if chars[k] == ']' {
                return Some(k + 1);
            }
            if chars[k] == '[' {
                break;
            }
            k += 1;
        }
        return Some(after);
    }
    if after < n && chars[after] == ':' {
        return Some(n);
    }
    let inner: String = chars[open + 1..j].iter().collect();
    if inner.trim().is_empty() {
        return None;
    }
    Some(j + 1)
}

/// Continue scanning a Markdown HTML open tag's attributes from `start`.
/// Keeps `tag_state` updated across lines; clears it when the tag closes or
/// restarts at a stray `<`.
pub(in crate::lexer) fn scan_markdown_tag_attributes(
    chars: &[char],
    start: usize,
    tokens: &mut Vec<Token>,
    tag_state: &mut Option<MarkdownHtmlTagState>,
) -> usize {
    let n = chars.len();
    let mut i = start;
    while i < n {
        if let Some(quote) = tag_state.as_ref().and_then(|state| state.quote) {
            let mut j = i;
            while j < n && chars[j] != quote {
                j += 1;
            }
            let (end, closed) = if j < n { (j + 1, true) } else { (n, false) };
            let kind = if quote == '"' {
                TokenKind::String
            } else {
                TokenKind::Char
            };
            tokens.push(Token::new(i, end, kind));
            i = end;
            if closed {
                if let Some(state) = tag_state.as_mut() {
                    state.quote = None;
                }
                continue;
            }
            break;
        }
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '>' {
            tokens.push(Token::new(i, i + 1, TokenKind::Tag));
            *tag_state = None;
            return i + 1;
        }
        if c == '/' && chars.get(i + 1) == Some(&'>') {
            tokens.push(Token::new(i, i + 2, TokenKind::Tag));
            *tag_state = None;
            return i + 2;
        }
        if c == '=' {
            tokens.push(Token::new(i, i + 1, TokenKind::Operator));
            i += 1;
            continue;
        }
        if c == '"' || c == '\'' {
            let mut j = i + 1;
            while j < n && chars[j] != c {
                j += 1;
            }
            let (end, closed) = if j < n { (j + 1, true) } else { (n, false) };
            let kind = if c == '"' {
                TokenKind::String
            } else {
                TokenKind::Char
            };
            tokens.push(Token::new(i, end, kind));
            if !closed && let Some(state) = tag_state.as_mut() {
                state.quote = Some(c);
            }
            i = end;
            continue;
        }
        if c == '/' {
            tokens.push(Token::new(i, i + 1, TokenKind::Operator));
            i += 1;
            continue;
        }
        if c == '<' {
            *tag_state = None;
            return i;
        }
        let attr_start = i;
        let mut j = i + 1;
        while j < n
            && !chars[j].is_whitespace()
            && !matches!(chars[j], '=' | '>' | '<' | '"' | '\'' | '/')
        {
            j += 1;
        }
        tokens.push(Token::new(attr_start, j, TokenKind::Attribute));
        i = j;
    }
    i
}

pub(in crate::lexer) fn scan_markdown_html_tag(
    chars: &[char],
    start: usize,
    tokens: &mut Vec<Token>,
    tag_state: &mut Option<MarkdownHtmlTagState>,
) -> Option<usize> {
    let n = chars.len();
    if chars.get(start) != Some(&'<') || starts_with(chars, start, "<!--") {
        return None;
    }
    if starts_with(chars, start, "<!") {
        let end = chars[start + 2..]
            .iter()
            .position(|&ch| ch == '>')
            .map_or(n, |pos| start + 2 + pos + 1);
        tokens.push(Token::new(start, end, TokenKind::Directive));
        return Some(end);
    }
    if starts_with(chars, start, "<?") {
        let end = find_seq(chars, start + 2, "?>")
            .map(|pos| pos + 2)
            .unwrap_or_else(|| {
                chars[start + 2..]
                    .iter()
                    .position(|&ch| ch == '>')
                    .map_or(n, |pos| start + 2 + pos + 1)
            });
        tokens.push(Token::new(start, end, TokenKind::Directive));
        return Some(end);
    }
    let is_close = chars.get(start + 1) == Some(&'/');
    let name_start = start + if is_close { 2 } else { 1 };
    let first = *chars.get(name_start)?;
    if !is_tag_name_start(first) {
        return None;
    }
    let mut k = name_start;
    while k < n && is_tag_name_char(chars[k]) {
        k += 1;
    }
    if is_close {
        let mut end = k;
        while end < n && chars[end] != '>' {
            end += 1;
        }
        if end < n {
            end += 1;
        }
        tokens.push(Token::new(start, end, TokenKind::TagEnd));
        return Some(end);
    }
    tokens.push(Token::new(start, k, TokenKind::Tag));
    *tag_state = Some(MarkdownHtmlTagState { quote: None });
    Some(scan_markdown_tag_attributes(chars, k, tokens, tag_state))
}

/// Whether the line starts a new CommonMark block, ending a lazy paragraph
/// continuation inside a block quote.
pub(in crate::lexer) fn is_markdown_block_opener(chars: &[char], start: usize) -> bool {
    let n = chars.len();
    if start >= n {
        return false;
    }
    if chars[start] == '#' {
        let mut run = start;
        while run < n && chars[run] == '#' {
            run += 1;
        }
        if (1..=6).contains(&(run - start)) {
            return true;
        }
    }
    if is_markdown_setext_underline(chars, start)
        || is_markdown_hrule(chars, start)
        || markdown_fence_open(chars, start).is_some()
    {
        return true;
    }
    if matches!(chars[start], '-' | '*' | '+')
        && (start + 1 == n || matches!(chars[start + 1], ' ' | '\t'))
    {
        return true;
    }
    markdown_ordered_list_marker(chars, start).is_some()
}

/// Record a list item's content column in the active list-indent stack.
pub(in crate::lexer) fn register_markdown_list_indent(
    state: &mut LexState,
    in_quote: bool,
    content_col: usize,
) {
    if in_quote {
        if state.markdown_quote_list_indent_stack.last() != Some(&content_col) {
            state.markdown_quote_list_indent_stack.push(content_col);
        }
        state.markdown_quote_list_indent = Some(content_col);
    } else {
        if state.markdown_list_indent_stack.last() != Some(&content_col) {
            state.markdown_list_indent_stack.push(content_col);
        }
        state.markdown_list_indent = Some(content_col);
    }
}

impl Lexer {
    pub(in crate::lexer) fn tokenize_markdown(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        let raw: Vec<char> = line.chars().collect();
        let n = raw
            .iter()
            .rposition(|ch| !matches!(ch, '\r' | '\n'))
            .map_or(0, |pos| pos + 1);
        let chars = &raw[..n];
        let mut tokens = Vec::new();
        if n == 0 {
            if !state.markdown_html_comment {
                state.markdown_html_tag = None;
            }
            state.markdown_prev_content = false;
            state.markdown_prev_paragraph = false;
            state.markdown_block_state = MarkdownBlockState::Boundary;
            if state.markdown_quote_depth > 0 {
                state.markdown_quote_depth = 0;
                state.markdown_quote_list_indent = None;
                state.markdown_quote_list_indent_stack.clear();
                state.markdown_indented_code = false;
                state.markdown_fence = None;
            }
            return (tokens, state);
        }

        // Continue an open fenced code block until a matching closing fence.
        if let Some(fence) = state.markdown_fence {
            if state.markdown_quote_depth == 0 {
                if is_markdown_fence_close(chars, fence, state.markdown_list_indent.unwrap_or(0), 0)
                {
                    state.markdown_fence = None;
                }
                tokens.push(Token::new(0, n, TokenKind::MarkdownCodeBlock));
                state.markdown_prev_content = false;
                state.markdown_prev_paragraph = false;
                state.markdown_block_state = MarkdownBlockState::Boundary;
                return (tokens, state);
            }
            let depth = state.markdown_quote_depth;
            if let Some(prefix) = markdown_parse_quote_prefix(chars, depth)
                && prefix.markers.len() == depth
            {
                let MarkdownQuotePrefix {
                    markers,
                    content_start,
                    content_column,
                } = prefix;
                for (start, end) in markers {
                    tokens.push(Token::new(start, end, TokenKind::MarkdownQuote));
                }
                let content = &chars[content_start..];
                if is_markdown_fence_close(
                    content,
                    fence,
                    state.markdown_quote_list_indent.unwrap_or(0),
                    content_column,
                ) {
                    state.markdown_fence = None;
                }
                if content_start < n {
                    tokens.push(Token::new(content_start, n, TokenKind::MarkdownCodeBlock));
                }
                state.markdown_prev_content = false;
                state.markdown_prev_paragraph = false;
                state.markdown_block_state = MarkdownBlockState::Boundary;
                return (tokens, state);
            }
            // Fewer quote markers than the fence's quote depth: the quoted
            // container (and its fence) ends here, so parse the line normally
            // to update the quote state consistently.
            state.markdown_fence = None;
        }

        // A blank line closes a multi-line HTML tag but stays inside an open
        // HTML comment (comments may span blank lines).
        if chars.iter().all(|ch| ch.is_whitespace()) && !state.markdown_html_comment {
            state.markdown_html_tag = None;
            state.markdown_prev_content = false;
            state.markdown_prev_paragraph = false;
            state.markdown_block_state = MarkdownBlockState::Boundary;
            // An unquoted blank line ends an active block quote (a blank line
            // inside a quote is written with a `>` marker).
            if state.markdown_quote_depth > 0 {
                state.markdown_quote_depth = 0;
                state.markdown_quote_list_indent = None;
                state.markdown_quote_list_indent_stack.clear();
                state.markdown_indented_code = false;
            }
            return (tokens, state);
        }

        let mut inline_start = 0usize;
        if !state.markdown_html_comment && state.markdown_html_tag.is_none() {
            let raw_block_start = markdown_block_start(chars, 0, 0);
            let quote_prefix = markdown_parse_quote_prefix(chars, usize::MAX);
            let has_quote_marker = quote_prefix.is_some();
            let mut container_start = 0usize;
            let mut content_base_col = 0usize;
            let mut allow_blocks = true;
            if let Some(prefix) = quote_prefix {
                let depth = prefix.markers.len();
                for (start, end) in prefix.markers {
                    tokens.push(Token::new(start, end, TokenKind::MarkdownQuote));
                }
                if depth != state.markdown_quote_depth {
                    state.markdown_quote_list_indent = None;
                    state.markdown_quote_list_indent_stack.clear();
                    if state.markdown_indented_code {
                        state.markdown_indented_code = false;
                    }
                    state.markdown_quote_depth = depth;
                }
                container_start = prefix.content_start;
                content_base_col = prefix.content_column;
            } else if state.markdown_quote_depth > 0 {
                // Lazy continuation of an open quote paragraph keeps the quote
                // context; any other unquoted line leaves the block quote.
                let lazy = state.markdown_prev_paragraph
                    && chars.iter().any(|ch| !ch.is_whitespace())
                    && !is_markdown_block_opener(chars, raw_block_start);
                if lazy {
                    allow_blocks = false;
                } else {
                    state.markdown_quote_depth = 0;
                    state.markdown_quote_list_indent = None;
                    state.markdown_quote_list_indent_stack.clear();
                    if state.markdown_indented_code {
                        state.markdown_indented_code = false;
                    }
                }
            }
            inline_start = container_start;
            let content = &chars[container_start..];
            let m = content.len();
            let in_quote = state.markdown_quote_depth > 0;
            if has_quote_marker && content.iter().all(|ch| ch.is_whitespace()) {
                // Blank line inside a block quote (`>`): a block boundary that
                // keeps the quote, list, and indented-code context active.
                state.markdown_prev_content = false;
                state.markdown_prev_paragraph = false;
                state.markdown_block_state = MarkdownBlockState::Boundary;
                return (tokens, state);
            }
            let (rel_ws_chars, rel_indent_columns) =
                markdown_indent_span(chars, container_start, content_base_col);
            let required_indent = 4 + if in_quote {
                state.markdown_quote_list_indent.unwrap_or(0)
            } else {
                state.markdown_list_indent.unwrap_or(0)
            };
            // Continue or start a CommonMark 4-space/tab indented code block.
            if state.markdown_indented_code {
                if rel_indent_columns >= required_indent {
                    tokens.push(Token::new(container_start, n, TokenKind::MarkdownCodeBlock));
                    // Indented code is a block, not paragraph content: a
                    // following `---` is a thematic break, not Setext.
                    state.markdown_prev_content = false;
                    state.markdown_prev_paragraph = false;
                    state.markdown_block_state = MarkdownBlockState::Boundary;
                    return (tokens, state);
                }
                state.markdown_indented_code = false;
            } else if state.markdown_block_state == MarkdownBlockState::Boundary
                && !state.markdown_prev_paragraph
                && allow_blocks
                && rel_indent_columns >= required_indent
            {
                state.markdown_indented_code = true;
                tokens.push(Token::new(container_start, n, TokenKind::MarkdownCodeBlock));
                state.markdown_prev_content = false;
                state.markdown_prev_paragraph = false;
                state.markdown_block_state = MarkdownBlockState::Boundary;
                return (tokens, state);
            }
            if allow_blocks {
                // Leave nested lists whose content starts to the right of this
                // line, keeping outer list context. Quote-scoped lists use
                // indentation relative to the quote content start.
                if in_quote {
                    while state
                        .markdown_quote_list_indent_stack
                        .last()
                        .is_some_and(|&content_col| rel_indent_columns < content_col)
                    {
                        state.markdown_quote_list_indent_stack.pop();
                    }
                    state.markdown_quote_list_indent =
                        state.markdown_quote_list_indent_stack.last().copied();
                } else {
                    while state
                        .markdown_list_indent_stack
                        .last()
                        .is_some_and(|&content_col| rel_indent_columns < content_col)
                    {
                        state.markdown_list_indent_stack.pop();
                    }
                    state.markdown_list_indent = state.markdown_list_indent_stack.last().copied();
                }
            }
            let rel_block_start = markdown_block_start(content, 0, content_base_col);
            let active_list_indent = if in_quote {
                state.markdown_quote_list_indent.unwrap_or(0)
            } else {
                state.markdown_list_indent.unwrap_or(0)
            };
            let fence_start = if rel_indent_columns <= 3
                || (active_list_indent > 0
                    && rel_indent_columns >= active_list_indent
                    && rel_indent_columns <= active_list_indent + 3)
            {
                Some(rel_ws_chars)
            } else {
                None
            };
            // Fenced code block opener (` ``` ` / `~~~`), at top level or
            // inside a block quote/list container.
            if allow_blocks
                && let Some(fence_start) = fence_start
                && let Some((marker, run_len)) = markdown_fence_open(content, fence_start)
            {
                let abs_start = container_start + fence_start;
                state.markdown_fence = Some(push_markdown_fence_open(
                    chars,
                    n,
                    abs_start,
                    marker,
                    run_len,
                    &mut tokens,
                ));
                state.markdown_prev_content = false;
                state.markdown_prev_paragraph = false;
                state.markdown_block_state = MarkdownBlockState::Boundary;
                return (tokens, state);
            }
            let mut handled = false;
            if allow_blocks && rel_block_start < m {
                // ATX heading or alternate ordered list marker (`#.`).
                if content[rel_block_start] == '#' {
                    let mut run = rel_block_start;
                    while run < m && content[run] == '#' {
                        run += 1;
                    }
                    let run_len = run - rel_block_start;
                    let alt_list = run_len == 1
                        && content.get(run) == Some(&'.')
                        && content
                            .get(run + 1)
                            .is_some_and(|ch| matches!(*ch, ' ' | '\t'));
                    if alt_list {
                        let abs_start = container_start + rel_block_start;
                        let abs_end = abs_start + 2;
                        tokens.push(Token::new(
                            abs_start,
                            abs_end,
                            TokenKind::MarkdownOlistMarker,
                        ));
                        let content_col =
                            markdown_list_content_indent(chars, abs_end) - content_base_col;
                        register_markdown_list_indent(&mut state, in_quote, content_col);
                        if let Some((fence_start, marker, run_len)) =
                            markdown_list_fence_open(chars, abs_end, content_base_col, content_col)
                        {
                            state.markdown_fence = Some(push_markdown_fence_open(
                                chars,
                                n,
                                fence_start,
                                marker,
                                run_len,
                                &mut tokens,
                            ));
                            state.markdown_prev_content = false;
                            state.markdown_prev_paragraph = false;
                            state.markdown_block_state = MarkdownBlockState::Boundary;
                            return (tokens, state);
                        }
                        inline_start = abs_end;
                        handled = true;
                    } else if (1..=6).contains(&run_len) {
                        tokens.push(Token::new(container_start, n, TokenKind::Keyword));
                        state.markdown_prev_content = true;
                        state.markdown_prev_paragraph = false;
                        state.markdown_block_state = MarkdownBlockState::Boundary;
                        return (tokens, state);
                    }
                }

                if !handled {
                    // Setext heading underline (`===` / `---`) after content.
                    if state.markdown_prev_content
                        && is_markdown_setext_underline(content, rel_block_start)
                    {
                        tokens.push(Token::new(container_start, n, TokenKind::Keyword));
                        state.markdown_prev_content = true;
                        state.markdown_prev_paragraph = false;
                        state.markdown_block_state = MarkdownBlockState::Boundary;
                        return (tokens, state);
                    }
                    // Horizontal rule (`---`, `***`, `___`).
                    if is_markdown_hrule(content, rel_block_start) {
                        tokens.push(Token::new(container_start, n, TokenKind::MarkdownHrule));
                        state.markdown_prev_content = true;
                        state.markdown_prev_paragraph = false;
                        state.markdown_block_state = MarkdownBlockState::Boundary;
                        return (tokens, state);
                    }
                    // Unordered list marker.
                    if matches!(content[rel_block_start], '-' | '*' | '+')
                        && (rel_block_start + 1 == m
                            || matches!(content[rel_block_start + 1], ' ' | '\t'))
                    {
                        let abs_start = container_start + rel_block_start;
                        let abs_end = abs_start + 1;
                        tokens.push(Token::new(
                            abs_start,
                            abs_end,
                            TokenKind::MarkdownUlistMarker,
                        ));
                        let content_col =
                            markdown_list_content_indent(chars, abs_end) - content_base_col;
                        register_markdown_list_indent(&mut state, in_quote, content_col);
                        if let Some((fence_start, marker, run_len)) =
                            markdown_list_fence_open(chars, abs_end, content_base_col, content_col)
                        {
                            state.markdown_fence = Some(push_markdown_fence_open(
                                chars,
                                n,
                                fence_start,
                                marker,
                                run_len,
                                &mut tokens,
                            ));
                            state.markdown_prev_content = false;
                            state.markdown_prev_paragraph = false;
                            state.markdown_block_state = MarkdownBlockState::Boundary;
                            return (tokens, state);
                        }
                        inline_start = abs_end;
                        handled = true;
                    } else if let Some(marker_end_rel) =
                        markdown_ordered_list_marker(content, rel_block_start)
                    {
                        let abs_start = container_start + rel_block_start;
                        let abs_end = container_start + marker_end_rel;
                        tokens.push(Token::new(
                            abs_start,
                            abs_end,
                            TokenKind::MarkdownOlistMarker,
                        ));
                        let content_col =
                            markdown_list_content_indent(chars, abs_end) - content_base_col;
                        register_markdown_list_indent(&mut state, in_quote, content_col);
                        if let Some((fence_start, marker, run_len)) =
                            markdown_list_fence_open(chars, abs_end, content_base_col, content_col)
                        {
                            state.markdown_fence = Some(push_markdown_fence_open(
                                chars,
                                n,
                                fence_start,
                                marker,
                                run_len,
                                &mut tokens,
                            ));
                            state.markdown_prev_content = false;
                            state.markdown_prev_paragraph = false;
                            state.markdown_block_state = MarkdownBlockState::Boundary;
                            return (tokens, state);
                        }
                        inline_start = abs_end;
                        handled = true;
                    }
                    if !handled {
                        inline_start = container_start + rel_block_start;
                    }
                }
            } else {
                inline_start = container_start;
            }
        }

        let mut i = inline_start;
        if state.markdown_html_tag.is_some() {
            i = scan_markdown_tag_attributes(chars, 0, &mut tokens, &mut state.markdown_html_tag);
        }
        while i < n {
            if state.markdown_html_comment {
                if let Some(pos) = find_seq(chars, i, "-->") {
                    let end = pos + 3;
                    tokens.push(Token::new(i, end, TokenKind::Comment));
                    state.markdown_html_comment = false;
                    i = end;
                } else {
                    tokens.push(Token::new(i, n, TokenKind::Comment));
                    i = n;
                }
                continue;
            }
            let c = chars[i];
            if c == '\\' && i + 1 < n && is_markdown_escapable(chars[i + 1]) {
                tokens.push(Token::new(i, i + 2, TokenKind::MarkdownEscape));
                i += 2;
                continue;
            }
            if c == '`' {
                let mut run = i;
                while run < n && chars[run] == '`' {
                    run += 1;
                }
                let delim_len = run - i;
                let mut j = run;
                let mut close = None;
                while j < n {
                    if chars[j] == '`' {
                        let mut k = j;
                        while k < n && chars[k] == '`' {
                            k += 1;
                        }
                        if k - j == delim_len {
                            close = Some(k);
                            break;
                        }
                        j = k;
                    } else {
                        j += 1;
                    }
                }
                let end = close.unwrap_or(n);
                tokens.push(Token::new(i, end, TokenKind::String));
                i = end;
                continue;
            }
            if c == '*' || c == '_' {
                let mut j = i + 1;
                while j < n && (chars[j] == '*' || chars[j] == '_') {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Operator));
                i = j;
                continue;
            }
            if c == '~' && i + 1 < n && chars[i + 1] == '~' {
                let mut j = i + 2;
                let mut close = None;
                while j + 1 < n {
                    if chars[j] == '\\' {
                        j = (j + 2).min(n);
                        continue;
                    }
                    if chars[j] == '~' && chars[j + 1] == '~' {
                        close = Some(j + 2);
                        break;
                    }
                    j += 1;
                }
                let end = close.unwrap_or(i + 2);
                tokens.push(Token::new(i, end, TokenKind::MarkdownStrikeout));
                i = end;
                continue;
            }
            if starts_with(chars, i, "<!--") {
                if let Some(pos) = find_seq(chars, i + 4, "-->") {
                    let end = pos + 3;
                    tokens.push(Token::new(i, end, TokenKind::Comment));
                    i = end;
                } else {
                    tokens.push(Token::new(i, n, TokenKind::Comment));
                    state.markdown_html_comment = true;
                    i = n;
                }
                continue;
            }
            if c == '<' {
                if let Some(end) = markdown_autolink_end(chars, i) {
                    tokens.push(Token::new(i, end, TokenKind::MarkdownLink));
                    i = end;
                    continue;
                }
                if let Some(end) =
                    scan_markdown_html_tag(chars, i, &mut tokens, &mut state.markdown_html_tag)
                {
                    i = end;
                    continue;
                }
            }
            if (c == '[' || (c == '!' && chars.get(i + 1) == Some(&'[')))
                && let Some(end) = markdown_link_end(chars, i)
            {
                tokens.push(Token::new(i, end, TokenKind::MarkdownLink));
                i = end;
                continue;
            }
            i += 1;
        }
        // Paragraph state reflects non-comment content on the line. An HTML
        // comment (single-line or the closing line of a multi-line comment)
        // is not paragraph content, so a following `---` is a thematic break;
        // text before or after the comment still counts as content.
        let mut content_pos = 0usize;
        let mut has_content = false;
        for token in &tokens {
            if !matches!(
                token.kind,
                TokenKind::Comment
                    | TokenKind::MarkdownQuote
                    | TokenKind::MarkdownUlistMarker
                    | TokenKind::MarkdownOlistMarker
            ) {
                continue;
            }
            if chars[content_pos..token.start]
                .iter()
                .any(|ch| !ch.is_whitespace())
            {
                has_content = true;
                break;
            }
            content_pos = token.end;
        }
        if !has_content && chars[content_pos..n].iter().any(|ch| !ch.is_whitespace()) {
            has_content = true;
        }
        state.markdown_prev_content = has_content;
        state.markdown_prev_paragraph = has_content;
        state.markdown_block_state = if has_content {
            MarkdownBlockState::Content
        } else {
            MarkdownBlockState::Boundary
        };
        (tokens, state)
    }
}
