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

/// Leading indentation width in columns, expanding tabs to 4-column stops.
pub(in crate::lexer) fn markdown_indent_columns(chars: &[char]) -> usize {
    let mut columns = 0usize;
    for &ch in chars {
        match ch {
            ' ' => columns += 1,
            '\t' => columns = (columns / 4 + 1) * 4,
            _ => break,
        }
    }
    columns
}

/// Column position of `end` in `chars`, expanding tabs to 4-column stops.
pub(in crate::lexer) fn markdown_column_at(chars: &[char], end: usize) -> usize {
    let mut columns = 0usize;
    for &ch in &chars[..end.min(chars.len())] {
        if ch == '\t' {
            columns = (columns / 4 + 1) * 4;
        } else {
            columns += 1;
        }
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

pub(in crate::lexer) fn is_markdown_fence_close(chars: &[char], fence: MarkdownFenceState) -> bool {
    let mut i = 0usize;
    while i < chars.len() && i < 3 && chars[i] == ' ' {
        i += 1;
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
            return (tokens, state);
        }

        // Continue an open fenced code block until a matching closing fence.
        if let Some(fence) = state.markdown_fence {
            if is_markdown_fence_close(chars, fence) {
                state.markdown_fence = None;
            }
            tokens.push(Token::new(0, n, TokenKind::MarkdownCodeBlock));
            state.markdown_prev_content = false;
            state.markdown_prev_paragraph = false;
            return (tokens, state);
        }

        // A blank line closes a multi-line HTML tag but stays inside an open
        // HTML comment (comments may span blank lines).
        if chars.iter().all(|ch| ch.is_whitespace()) && !state.markdown_html_comment {
            state.markdown_html_tag = None;
            state.markdown_prev_content = false;
            state.markdown_prev_paragraph = false;
            return (tokens, state);
        }

        let mut inline_start = 0usize;
        if !state.markdown_html_comment && state.markdown_html_tag.is_none() {
            let indent_columns = markdown_indent_columns(chars);
            let required_indent = 4 + state.markdown_list_indent.unwrap_or(0);
            // Continue or start a CommonMark 4-space/tab indented code block.
            if state.markdown_indented_code {
                if indent_columns >= required_indent {
                    tokens.push(Token::new(0, n, TokenKind::MarkdownCodeBlock));
                    // Indented code is a block, not paragraph content: a
                    // following `---` is a thematic break, not Setext.
                    state.markdown_prev_content = false;
                    state.markdown_prev_paragraph = false;
                    return (tokens, state);
                }
                state.markdown_indented_code = false;
            } else if !state.markdown_prev_paragraph && indent_columns >= required_indent {
                state.markdown_indented_code = true;
                tokens.push(Token::new(0, n, TokenKind::MarkdownCodeBlock));
                state.markdown_prev_content = false;
                state.markdown_prev_paragraph = false;
                return (tokens, state);
            }
            // Leave nested lists whose content starts to the right of this
            // line, keeping outer list context.
            while state
                .markdown_list_indent_stack
                .last()
                .is_some_and(|&content_col| indent_columns < content_col)
            {
                state.markdown_list_indent_stack.pop();
            }
            state.markdown_list_indent = state.markdown_list_indent_stack.last().copied();
            let indent = chars
                .iter()
                .take_while(|ch| matches!(**ch, ' ' | '\t'))
                .count();
            let block_start = if indent <= 3 { indent } else { n };

            // ATX heading or alternate ordered list marker (`#.`).
            if block_start < n && chars[block_start] == '#' {
                let mut run = block_start;
                while run < n && chars[run] == '#' {
                    run += 1;
                }
                let run_len = run - block_start;
                let alt_list = run_len == 1
                    && chars.get(run) == Some(&'.')
                    && chars
                        .get(run + 1)
                        .is_some_and(|ch| matches!(*ch, ' ' | '\t'));
                if alt_list {
                    tokens.push(Token::new(
                        block_start,
                        block_start + 2,
                        TokenKind::MarkdownOlistMarker,
                    ));
                    let content_col = markdown_list_content_indent(chars, block_start + 2);
                    if state.markdown_list_indent_stack.last() != Some(&content_col) {
                        state.markdown_list_indent_stack.push(content_col);
                    }
                    state.markdown_list_indent = Some(content_col);
                    inline_start = block_start + 2;
                } else if (1..=6).contains(&run_len) {
                    tokens.push(Token::new(0, n, TokenKind::Keyword));
                    state.markdown_prev_content = true;
                    state.markdown_prev_paragraph = false;
                    return (tokens, state);
                }
            }

            if inline_start == 0 && block_start < n {
                // Setext heading underline (`===` / `---`) after content.
                if state.markdown_prev_content && is_markdown_setext_underline(chars, block_start) {
                    tokens.push(Token::new(0, n, TokenKind::Keyword));
                    state.markdown_prev_content = true;
                    state.markdown_prev_paragraph = false;
                    return (tokens, state);
                }
                // Horizontal rule (`---`, `***`, `___`).
                if is_markdown_hrule(chars, block_start) {
                    tokens.push(Token::new(0, n, TokenKind::MarkdownHrule));
                    state.markdown_prev_content = true;
                    state.markdown_prev_paragraph = false;
                    return (tokens, state);
                }
                // Fenced code block opener (` ``` ` / `~~~`).
                if let Some((marker, run_len)) = markdown_fence_open(chars, block_start) {
                    let run_end = block_start + run_len;
                    tokens.push(Token::new(
                        block_start,
                        run_end,
                        TokenKind::MarkdownCodeBlock,
                    ));
                    if chars[run_end..].iter().any(|ch| !ch.is_whitespace()) {
                        tokens.push(Token::new(run_end, n, TokenKind::MarkdownFenceInfo));
                    }
                    state.markdown_fence = Some(MarkdownFenceState {
                        marker,
                        len: run_len,
                    });
                    state.markdown_prev_content = false;
                    state.markdown_prev_paragraph = false;
                    return (tokens, state);
                }
                // Block quote markers (`>`, `> >`).
                if chars[block_start] == '>' {
                    let mut i = block_start;
                    while i < n {
                        if chars[i] != '>' {
                            break;
                        }
                        tokens.push(Token::new(i, i + 1, TokenKind::MarkdownQuote));
                        i += 1;
                        if i < n && chars[i] == ' ' {
                            i += 1;
                        }
                    }
                    inline_start = i;
                } else if matches!(chars[block_start], '-' | '*' | '+')
                    && (block_start + 1 == n || matches!(chars[block_start + 1], ' ' | '\t'))
                {
                    tokens.push(Token::new(
                        block_start,
                        block_start + 1,
                        TokenKind::MarkdownUlistMarker,
                    ));
                    let content_col = markdown_list_content_indent(chars, block_start + 1);
                    if state.markdown_list_indent_stack.last() != Some(&content_col) {
                        state.markdown_list_indent_stack.push(content_col);
                    }
                    state.markdown_list_indent = Some(content_col);
                    inline_start = block_start + 1;
                } else if let Some(marker_end) = markdown_ordered_list_marker(chars, block_start) {
                    tokens.push(Token::new(
                        block_start,
                        marker_end,
                        TokenKind::MarkdownOlistMarker,
                    ));
                    let content_col = markdown_list_content_indent(chars, marker_end);
                    if state.markdown_list_indent_stack.last() != Some(&content_col) {
                        state.markdown_list_indent_stack.push(content_col);
                    }
                    state.markdown_list_indent = Some(content_col);
                    inline_start = marker_end;
                } else {
                    inline_start = block_start;
                }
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
            if token.kind != TokenKind::Comment {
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
        (tokens, state)
    }
}
