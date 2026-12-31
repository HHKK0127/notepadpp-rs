//! Shared bash tokenizer helpers used by the generic code tokenizer.

use crate::lexer::*;

/// Parenthesis depth of a bash arithmetic expansion (`$((...))` / `((...))`)
/// after scanning `chars[..end]`, starting from `depth` carried from earlier
/// lines. A positive result means a `<<` inside is a shift operator, not a
/// heredoc opener.
/// Whether the `$` at `i` starts a bash variable/expansion token handled by
/// the `$` branch (everything except arithmetic `$((`).
pub(in crate::lexer) fn bash_dollar_token_starts_at(chars: &[char], i: usize) -> bool {
    chars.get(i) == Some(&'$')
        && !(chars.get(i + 1) == Some(&'(') && chars.get(i + 2) == Some(&'('))
}

pub(in crate::lexer) fn bash_arithmetic_depth_after(
    mut depth: usize,
    initial_quote: Option<char>,
    chars: &[char],
    end: usize,
) -> usize {
    let mut quote: Option<char> = initial_quote;
    let mut i = 0usize;
    while i < end {
        let ch = chars[i];
        if let Some(q) = quote {
            if q == '"' && ch == '\\' {
                i = (i + 2).min(end);
                continue;
            }
            if ch == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if ch == '\\' {
            i = (i + 2).min(end);
            continue;
        }
        if matches!(ch, '\'' | '"') {
            quote = Some(ch);
            i += 1;
            continue;
        }
        if depth == 0
            && ch == '#'
            && (i == 0
                || chars[i - 1].is_whitespace()
                || matches!(chars[i - 1], ';' | '&' | '|' | '(' | ')' | '<' | '>'))
        {
            // A shell comment hides anything later on the line.
            break;
        }
        if depth == 0
            && ch == '$'
            && (chars.get(i + 1) == Some(&'{')
                || (chars.get(i + 1) == Some(&'(') && chars.get(i + 2) != Some(&'(')))
        {
            let kind = if chars.get(i + 1) == Some(&'{') {
                BashExpansionKind::BraceParameter
            } else {
                BashExpansionKind::CommandSubstitution
            };
            let mut frames = vec![BashExpansionFrame {
                kind,
                depth: 1,
                quote: None,
                ansi_quote: false,
                backtick_quote: None,
            }];
            let scan = scan_bash_expansion(chars, i + 2, &mut frames);
            if scan.closed {
                i = scan.end;
                continue;
            }
            break;
        }
        if depth == 0
            && ch == '$'
            && chars.get(i + 1) == Some(&'(')
            && chars.get(i + 2) == Some(&'(')
        {
            depth += 2;
            i += 3;
            continue;
        }
        if depth == 0
            && ch == '('
            && chars.get(i + 1) == Some(&'(')
            && (i == 0
                || chars[i - 1].is_whitespace()
                || matches!(chars[i - 1], ';' | '&' | '|' | '('))
        {
            depth += 2;
            i += 2;
            continue;
        }
        if depth > 0 {
            match ch {
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        i += 1;
    }
    depth
}

/// Arithmetic depth after `chars[from..end]`, skipping a continued expansion
/// prefix that closed at `from`. A synthetic leading space lets a `((` right
/// after the closing delimiter count as an arithmetic start.
pub(in crate::lexer) fn bash_arithmetic_depth_after_offset(
    depth: usize,
    initial_quote: Option<char>,
    chars: &[char],
    from: usize,
    end: usize,
) -> usize {
    if from == 0 {
        return bash_arithmetic_depth_after(depth, initial_quote, chars, end);
    }
    if from >= end || from >= chars.len() {
        return depth;
    }
    let end = end.min(chars.len());
    let mut tail = Vec::with_capacity(end - from + 1);
    tail.push(' ');
    tail.extend_from_slice(&chars[from..end]);
    bash_arithmetic_depth_after(depth, None, &tail, tail.len())
}

/// Whether a bash `#` at `i` starts a word-boundary comment. Upstream
/// LexBash treats `#` at column 0 or after a shell metacharacter / whitespace
/// as a comment, matching `setMetaCharacter` (`|&;()<>` plus whitespace).
pub(in crate::lexer) fn bash_comment_starts_at(chars: &[char], i: usize) -> bool {
    if i == 0 {
        return true;
    }
    let prev = chars[i - 1];
    if !(prev.is_whitespace() || matches!(prev, ';' | '&' | '|' | '(' | ')' | '<' | '>')) {
        return false;
    }
    // An odd run of backslashes before the boundary escapes it (`a\ #b`),
    // so the following `#` is part of the same word, not a comment.
    let mut backslashes = 0usize;
    let mut k = i - 1;
    while k > 0 && chars[k - 1] == '\\' {
        backslashes += 1;
        k -= 1;
    }
    backslashes % 2 == 0
}

/// End index of a bash scalar parameter (`$var`, `$1`, `$?`, `$@`, ...) at
/// `i`, or `None` when `chars[i]` is not a scalar expansion.
pub(in crate::lexer) fn bash_scalar_end(chars: &[char], i: usize) -> Option<usize> {
    let next = *chars.get(i + 1)?;
    if next.is_ascii_alphanumeric() || next == '_' {
        let mut j = i + 2;
        while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
            j += 1;
        }
        Some(j)
    } else if matches!(next, '*' | '@' | '#' | '?' | '-' | '$' | '!') {
        Some(i + 2)
    } else {
        None
    }
}

/// Literal context in which a bash interpolated region is scanned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::lexer) enum BashInterpolatedContext {
    DoubleQuotedString,
    Heredoc,
}

impl BashInterpolatedContext {
    fn expansion_outer(self) -> BashExpansionOuter {
        match self {
            Self::DoubleQuotedString => BashExpansionOuter::DoubleQuotedString,
            Self::Heredoc => BashExpansionOuter::Heredoc,
        }
    }

    fn backtick_outer(self) -> BashBacktickOuter {
        match self {
            Self::DoubleQuotedString => BashBacktickOuter::DoubleQuotedString,
            Self::Heredoc => BashBacktickOuter::Heredoc,
        }
    }
}

/// Push a bash token range when it is non-empty.
pub(in crate::lexer) fn push_bash_token(
    tokens: &mut Vec<Token>,
    start: usize,
    end: usize,
    kind: TokenKind,
) {
    if end > start {
        tokens.push(Token::new(start, end, kind));
    }
}

/// Result of scanning bash backtick command-substitution content on one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::lexer) struct BashBacktickScan {
    /// Index just past the closing backtick, or `limit` when the substitution
    /// stays open or a comment hides the rest of the line.
    pub(in crate::lexer) end: usize,
    /// Whether the closing backtick was found on this line.
    pub(in crate::lexer) closed: bool,
    /// Start of a `#` comment that hides the rest of the line, if any.
    pub(in crate::lexer) comment_start: Option<usize>,
}

/// Scan bash backtick command-substitution content from `start` (the
/// character after the opening backtick or the current continuation
/// position). Tracks quotes and backslash escapes inside the substitution and
/// splits a `#` comment that starts at the beginning of a command word (line
/// start, after whitespace/metacharacters, or right after the opening
/// backtick). When a comment starts, the substitution stays open because the
/// comment hides the closing backtick on this line.
pub(in crate::lexer) fn scan_bash_backtick(
    chars: &[char],
    start: usize,
    limit: usize,
    quote: &mut Option<char>,
    ansi_quote: &mut bool,
) -> BashBacktickScan {
    let limit = limit.min(chars.len());
    let mut j = start.min(limit);
    // A `#` starts a comment only at a word boundary, tracked while scanning
    // so escaped whitespace/metacharacters do not look like separators.
    let mut word_start = quote.is_none();
    while j < limit {
        let ch = chars[j];
        if ch == '\\' && (*quote != Some('\'') || *ansi_quote) {
            j = (j + 2).min(limit);
            word_start = false;
            continue;
        }
        if ch == '`' {
            *quote = None;
            *ansi_quote = false;
            return BashBacktickScan {
                end: j + 1,
                closed: true,
                comment_start: None,
            };
        }
        if let Some(q) = *quote {
            if ch == q {
                *quote = None;
                *ansi_quote = false;
            }
            j += 1;
            continue;
        }
        if ch == '#' && word_start && bash_backtick_comment_starts_at(chars, j) {
            return BashBacktickScan {
                end: limit,
                closed: false,
                comment_start: Some(j),
            };
        }
        if ch == '$' && matches!(chars.get(j + 1), Some('\'') | Some('"')) {
            *quote = chars.get(j + 1).copied();
            *ansi_quote = true;
            word_start = false;
            j += 2;
            continue;
        }
        if matches!(ch, '\'' | '"') {
            *quote = Some(ch);
            *ansi_quote = false;
            word_start = false;
            j += 1;
            continue;
        }
        word_start = ch.is_whitespace() || matches!(ch, ';' | '&' | '|' | '(' | ')' | '<' | '>');
        j += 1;
    }
    BashBacktickScan {
        end: limit,
        closed: false,
        comment_start: None,
    }
}

/// Scan a bash interpolated literal region (a double-quoted string or an
/// interpolating heredoc body), splitting shell expansions into `Scalar`,
/// `Param`, and `Backtick` tokens and keeping literal text as `literal_kind`.
/// `closing_quote` is `Some('"')` for double-quoted strings and `None` for
/// heredoc body lines (which stop at `limit`). Returns `(end, closed)`.
#[allow(clippy::too_many_arguments)]
pub(in crate::lexer) fn scan_bash_interpolated(
    chars: &[char],
    token_start: usize,
    start: usize,
    limit: usize,
    literal_kind: TokenKind,
    closing_quote: Option<char>,
    context: BashInterpolatedContext,
    state: &mut LexState,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let limit = limit.min(chars.len());
    let mut i = start.min(limit);
    let mut literal_start = token_start.min(limit);
    let outer = context.expansion_outer();
    let backtick_outer = context.backtick_outer();

    // Continue a `$(...)` / `${...}` expansion from the previous line.
    if !state.bash_expansion.is_empty() && state.bash_expansion.outer == outer {
        let kind = state.bash_expansion.token_kind().unwrap_or(literal_kind);
        let scan = scan_bash_expansion(chars, i, &mut state.bash_expansion.frames);
        if let Some(comment_start) = scan.comment_start {
            push_bash_token(tokens, token_start, comment_start, kind);
            push_bash_token(tokens, comment_start, limit, TokenKind::CommentLine);
            return (limit, false);
        }
        push_bash_token(tokens, token_start, scan.end, kind);
        if !scan.closed {
            return (limit, false);
        }
        state.bash_expansion.clear();
        i = scan.end.min(limit);
        literal_start = i;
    }

    // Continue a backtick substitution that started inside the literal on a
    // previous line.
    if state.bash_backtick_outer == backtick_outer {
        let scan = scan_bash_backtick(
            chars,
            i,
            limit,
            &mut state.bash_backtick_quote,
            &mut state.bash_backtick_ansi_quote,
        );
        if let Some(comment_start) = scan.comment_start {
            push_bash_token(tokens, token_start, comment_start, TokenKind::Backtick);
            push_bash_token(tokens, comment_start, limit, TokenKind::CommentLine);
            return (limit, false);
        }
        push_bash_token(tokens, token_start, scan.end, TokenKind::Backtick);
        if !scan.closed {
            return (limit, false);
        }
        state.bash_backtick_outer = BashBacktickOuter::None;
        i = scan.end.min(limit);
        literal_start = i;
    }

    let mut closed_string = false;
    while i < limit {
        let ch = chars[i];
        if let Some(q) = closing_quote
            && ch == q
        {
            i += 1;
            closed_string = true;
            break;
        }
        if ch == '\\' {
            i = (i + 2).min(limit);
            continue;
        }
        if ch == '`' {
            let scan = scan_bash_backtick(
                chars,
                i + 1,
                limit,
                &mut state.bash_backtick_quote,
                &mut state.bash_backtick_ansi_quote,
            );
            push_bash_token(tokens, literal_start, i, literal_kind);
            if let Some(comment_start) = scan.comment_start {
                push_bash_token(tokens, i, comment_start, TokenKind::Backtick);
                push_bash_token(tokens, comment_start, limit, TokenKind::CommentLine);
                state.bash_backtick_outer = backtick_outer;
                return (limit, false);
            }
            tokens.push(Token::new(i, scan.end, TokenKind::Backtick));
            i = scan.end;
            literal_start = i;
            if !scan.closed {
                state.bash_backtick_outer = backtick_outer;
                return (limit, false);
            }
            continue;
        }
        if ch == '$' {
            let next = chars.get(i + 1).copied();
            if next == Some('{') || (next == Some('(') && chars.get(i + 2) != Some(&'(')) {
                let (kind, expansion_kind) = if next == Some('{') {
                    (TokenKind::Param, BashExpansionKind::BraceParameter)
                } else {
                    (TokenKind::Backtick, BashExpansionKind::CommandSubstitution)
                };
                let mut frames = vec![BashExpansionFrame {
                    kind: expansion_kind,
                    depth: 1,
                    quote: None,
                    ansi_quote: false,
                    backtick_quote: None,
                }];
                let scan = scan_bash_expansion(chars, i + 2, &mut frames);
                push_bash_token(tokens, literal_start, i, literal_kind);
                if let Some(comment_start) = scan.comment_start {
                    push_bash_token(tokens, i, comment_start, kind);
                    push_bash_token(tokens, comment_start, limit, TokenKind::CommentLine);
                    state.bash_expansion.frames = frames;
                    state.bash_expansion.outer = outer;
                    return (limit, false);
                }
                if !scan.closed {
                    push_bash_token(tokens, i, scan.end, kind);
                    state.bash_expansion.frames = frames;
                    state.bash_expansion.outer = outer;
                    return (limit, false);
                }
                tokens.push(Token::new(i, scan.end, kind));
                i = scan.end;
                literal_start = i;
                continue;
            }
            if let Some(j) = bash_scalar_end(chars, i) {
                push_bash_token(tokens, literal_start, i, literal_kind);
                tokens.push(Token::new(i, j, TokenKind::Scalar));
                i = j;
                literal_start = i;
                continue;
            }
        }
        i += 1;
    }
    push_bash_token(tokens, literal_start, i, literal_kind);
    (i, closed_string)
}

/// Whether a `#` at `i` inside backtick command substitution content starts a
/// comment. In addition to line start, whitespace, and shell metacharacters,
/// a `#` immediately after the opening backtick begins the substituted command.
pub(in crate::lexer) fn bash_backtick_comment_starts_at(chars: &[char], i: usize) -> bool {
    bash_comment_starts_at(chars, i) || (i > 0 && chars[i - 1] == '`')
}

/// Result of scanning a bash expansion on one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::lexer) struct BashExpansionScan {
    /// Index just past the closing delimiter, or the line end when open.
    pub(in crate::lexer) end: usize,
    /// Whether the outermost expansion closed on this line.
    pub(in crate::lexer) closed: bool,
    /// Start of a `#` comment that hides the rest of the line, if any. The
    /// expansion stays open when this is set.
    pub(in crate::lexer) comment_start: Option<usize>,
}

/// Tokenize a bash expansion segment from `scan_start` (the first character
/// after its opening delimiter) into `tokens`. The token from `token_start`
/// uses `kind` until a `#` comment starts inside a command substitution, at
/// which point the comment tail becomes a separate `CommentLine` token and
/// `frames` stays open. Returns `(end, closed)`.
pub(in crate::lexer) fn push_bash_expansion_tokens(
    chars: &[char],
    token_start: usize,
    scan_start: usize,
    kind: TokenKind,
    frames: &mut Vec<BashExpansionFrame>,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let n = chars.len();
    let scan = scan_bash_expansion(chars, scan_start, frames);
    if let Some(comment_start) = scan.comment_start {
        if comment_start > token_start {
            tokens.push(Token::new(token_start, comment_start, kind));
        }
        tokens.push(Token::new(comment_start, n, TokenKind::CommentLine));
        return (n, false);
    }
    if scan.end > token_start {
        tokens.push(Token::new(token_start, scan.end, kind));
    }
    if scan.closed {
        frames.clear();
    }
    (scan.end, scan.closed)
}

/// Scan an open bash `$(...)` / `${...}` expansion from `start`, updating the
/// frame stack until the outermost expansion closes, a `#` comment starts
/// inside a command substitution, or the line ends. A `#` inside a `${...}`
/// parameter expansion is a bash operator or literal character, not a comment.
pub(in crate::lexer) fn scan_bash_expansion(
    chars: &[char],
    start: usize,
    frames: &mut Vec<BashExpansionFrame>,
) -> BashExpansionScan {
    let n = chars.len();
    let mut j = start;
    while j < n {
        let Some(index) = frames.len().checked_sub(1) else {
            return BashExpansionScan {
                end: j,
                closed: true,
                comment_start: None,
            };
        };
        let ch = chars[j];
        if let Some(q) = frames[index].quote {
            if (q == '"' || q == '`' || (q == '\'' && frames[index].ansi_quote)) && ch == '\\' {
                j = (j + 2).min(n);
                continue;
            }
            if q == '`' {
                if ch == '`' {
                    frames[index].quote = None;
                    frames[index].ansi_quote = false;
                    frames[index].backtick_quote = None;
                    j += 1;
                    continue;
                }
                if let Some(inner) = frames[index].backtick_quote {
                    if ch == inner {
                        frames[index].backtick_quote = None;
                    }
                    j += 1;
                    continue;
                }
                if matches!(ch, '\'' | '"') {
                    frames[index].backtick_quote = Some(ch);
                    j += 1;
                    continue;
                }
                if ch == '#' && bash_backtick_comment_starts_at(chars, j) {
                    // A shell comment inside backticks hides the rest of the
                    // line, including any closing backtick or expansion
                    // delimiter, but keeps the backtick and outer frames open.
                    return BashExpansionScan {
                        end: n,
                        closed: false,
                        comment_start: Some(j),
                    };
                }
                j += 1;
                continue;
            }
            if ch == q {
                frames[index].quote = None;
                frames[index].ansi_quote = false;
            }
            j += 1;
            continue;
        }
        if ch == '\\' {
            j = (j + 2).min(n);
            continue;
        }
        if ch == '$' && matches!(chars.get(j + 1), Some('\'') | Some('"')) {
            frames[index].quote = chars.get(j + 1).copied();
            frames[index].ansi_quote = true;
            frames[index].backtick_quote = None;
            j += 2;
            continue;
        }
        if matches!(ch, '\'' | '"' | '`') {
            frames[index].quote = Some(ch);
            frames[index].ansi_quote = false;
            frames[index].backtick_quote = None;
            j += 1;
            continue;
        }
        match frames[index].kind {
            BashExpansionKind::CommandSubstitution => {
                if ch == '#' && bash_comment_starts_at(chars, j) {
                    // A shell comment hides the rest of the line, including
                    // any closing delimiter, but the expansion stays open.
                    return BashExpansionScan {
                        end: n,
                        closed: false,
                        comment_start: Some(j),
                    };
                }
                match ch {
                    '$' if chars.get(j + 1) == Some(&'{') => {
                        frames.push(BashExpansionFrame {
                            kind: BashExpansionKind::BraceParameter,
                            depth: 1,
                            quote: None,
                            ansi_quote: false,
                            backtick_quote: None,
                        });
                        j += 2;
                    }
                    '(' => {
                        frames[index].depth += 1;
                        j += 1;
                    }
                    ')' => {
                        frames[index].depth -= 1;
                        j += 1;
                        if frames[index].depth == 0 {
                            frames.pop();
                            if frames.is_empty() {
                                return BashExpansionScan {
                                    end: j,
                                    closed: true,
                                    comment_start: None,
                                };
                            }
                        }
                    }
                    _ => j += 1,
                }
            }
            BashExpansionKind::BraceParameter => match ch {
                '$' if chars.get(j + 1) == Some(&'(') => {
                    frames.push(BashExpansionFrame {
                        kind: BashExpansionKind::CommandSubstitution,
                        depth: 1,
                        quote: None,
                        ansi_quote: false,
                        backtick_quote: None,
                    });
                    j += 2;
                }
                '{' => {
                    frames[index].depth += 1;
                    j += 1;
                }
                '}' => {
                    frames[index].depth -= 1;
                    j += 1;
                    if frames[index].depth == 0 {
                        frames.pop();
                        if frames.is_empty() {
                            return BashExpansionScan {
                                end: j,
                                closed: true,
                                comment_start: None,
                            };
                        }
                    }
                }
                _ => j += 1,
            },
        }
    }
    BashExpansionScan {
        end: n,
        closed: false,
        comment_start: None,
    }
}

/// Parse a heredoc opener at `i` (`<<EOF`, `<<-EOF`, `<<'EOF'`, `<<"EOF"`,
/// PHP `<<<EOT`). Bash additionally accepts whitespace after `<<[-]` and
/// escaped/quoted delimiters such as `<<\EOF` / `<<"A\"B"`. Returns
/// `(terminator, dash, end, quote, quoted)` where `quoted` is true when the
/// delimiter was quoted or backslash-escaped (so bash does not interpolate).
pub(in crate::lexer) fn scan_heredoc(
    chars: &[char],
    i: usize,
    bash: bool,
) -> Option<(String, bool, usize, Option<char>, bool)> {
    let n = chars.len();
    let mut j = i + 2;
    if chars.get(j) == Some(&'<') {
        j += 1;
    }
    let mut dash = false;
    if j < n && chars[j] == '-' {
        dash = true;
        j += 1;
    }
    if !bash {
        let quote = match chars.get(j) {
            Some(&q @ ('\'' | '"' | '`')) => {
                j += 1;
                Some(q)
            }
            _ => None,
        };
        let start = j;
        while j < n && is_ident_continue(chars[j]) {
            j += 1;
        }
        if j == start {
            return None;
        }
        let term: String = chars[start..j].iter().collect();
        if let Some(q) = quote
            && chars.get(j) == Some(&q)
        {
            j += 1;
        }
        return Some((term, dash, j, quote, quote.is_some()));
    }
    while chars.get(j).is_some_and(|ch| matches!(*ch, ' ' | '\t')) {
        j += 1;
    }
    let quote = match chars.get(j) {
        Some(&q @ ('\'' | '"' | '`')) => {
            j += 1;
            Some(q)
        }
        _ => None,
    };
    let mut term = String::new();
    if let Some(q) = quote {
        let mut closed = false;
        while j < n {
            let ch = chars[j];
            if ch == q {
                j += 1;
                closed = true;
                break;
            }
            if ch == '\\'
                && q != '\''
                && let Some(&escaped) = chars.get(j + 1)
            {
                if q == '"' && !matches!(escaped, '"' | '\\') {
                    term.push(ch);
                }
                term.push(escaped);
                j += 2;
                continue;
            }
            term.push(ch);
            j += 1;
        }
        if !closed || term.is_empty() {
            return None;
        }
        Some((term, dash, j, quote, true))
    } else {
        let mut escaped = false;
        while j < n {
            let ch = chars[j];
            if matches!(
                ch,
                ' ' | '\t' | '\r' | '\n' | ';' | '&' | '|' | '(' | ')' | '<' | '>'
            ) {
                break;
            }
            if ch == '\\' {
                if let Some(&escaped_ch) = chars.get(j + 1) {
                    term.push(escaped_ch);
                    j += 2;
                    escaped = true;
                    continue;
                }
                break;
            }
            term.push(ch);
            j += 1;
        }
        if term.is_empty() {
            return None;
        }
        Some((term, dash, j, quote, escaped))
    }
}
