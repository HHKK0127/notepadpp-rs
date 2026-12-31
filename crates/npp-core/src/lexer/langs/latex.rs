//! latex language tokenizer.

use crate::lexer::*;

/// Whether `ch` is one of LaTeX's special characters (`latexIsSpecial`).
pub(in crate::lexer) fn latex_is_special(ch: char) -> bool {
    matches!(ch, '#' | '$' | '%' | '&' | '_' | '{' | '}' | ' ')
}

/// Whether `chars[start..end]` is `\name` (ASCII command comparison).
pub(in crate::lexer) fn latex_command_is(
    chars: &[char],
    start: usize,
    end: usize,
    name: &str,
) -> bool {
    let expected = name.chars().count() + 1;
    if end - start != expected || chars[start] != '\\' {
        return false;
    }
    chars[start + 1..end].iter().copied().eq(name.chars())
}

/// Parsed `{environment}` tag following `\begin` or `\end`.
pub(in crate::lexer) struct LatexTagMatch {
    /// Character index just past the closing `}`.
    end: usize,
    /// Content between the braces (letters and `*` only).
    name: String,
}

/// Validate a LaTeX environment tag starting at `start`, matching upstream
/// `latexIsTagValid`: optional blanks, then `{` with letters / `*` until `}`.
///
/// On failure returns the exclusive end of the invalid span (including the
/// offending character, or the line end when the tag is incomplete).
pub(in crate::lexer) fn latex_tag_match(
    chars: &[char],
    start: usize,
) -> Result<LatexTagMatch, usize> {
    let n = chars.len();
    let mut j = start;
    while j < n && matches!(chars[j], ' ' | '\t') {
        j += 1;
    }
    if chars.get(j) != Some(&'{') {
        return Err((j + 1).min(n));
    }
    j += 1;
    let name_start = j;
    while j < n {
        if chars[j] == '}' {
            return Ok(LatexTagMatch {
                end: j + 1,
                name: chars[name_start..j].iter().collect(),
            });
        }
        if !chars[j].is_ascii_alphabetic() && chars[j] != '*' {
            return Err(j + 1);
        }
        j += 1;
    }
    Err(n)
}

/// Whether `name` is one of LexLaTeX's display-math environments, allowing
/// one trailing `*` (`align*`, `equation*`, ...).
pub(in crate::lexer) fn latex_is_math_env(name: &str) -> bool {
    let base = name.strip_suffix('*').unwrap_or(name);
    matches!(
        base,
        "align"
            | "alignat"
            | "flalign"
            | "gather"
            | "multiline"
            | "displaymath"
            | "eqnarray"
            | "equation"
    )
}

/// Find `\end{name}` for one of `names` at or after `from`.
pub(in crate::lexer) fn latex_find_end_tag(
    chars: &[char],
    from: usize,
    names: &[&str],
) -> Option<(usize, LatexTagMatch)> {
    let n = chars.len();
    let mut p = from;
    while p + 4 <= n {
        if chars[p] == '\\'
            && chars[p + 1] == 'e'
            && chars[p + 2] == 'n'
            && chars[p + 3] == 'd'
            && let Ok(tag) = latex_tag_match(chars, p + 4)
            && names.contains(&tag.name.as_str())
        {
            return Some((p, tag));
        }
        p += 1;
    }
    None
}

/// Emit the body of a LaTeX block comment / verbatim region from `start`,
/// stopping at its `\end{...}` tag. Returns the index after the closing tag,
/// or `None` when the region continues onto the next line.
pub(in crate::lexer) fn consume_latex_block_region(
    chars: &[char],
    start: usize,
    end_names: &[&str],
    kind: TokenKind,
    tokens: &mut Vec<Token>,
) -> Option<usize> {
    let n = chars.len();
    match latex_find_end_tag(chars, start, end_names) {
        Some((p, tag)) => {
            if p > start {
                tokens.push(Token::new(start, p, kind));
            }
            tokens.push(Token::new(p, p + 4, TokenKind::Command));
            tokens.push(Token::new(p + 4, tag.end, TokenKind::TagClosing));
            Some(tag.end)
        }
        None => {
            if n > start {
                tokens.push(Token::new(start, n, kind));
            }
            None
        }
    }
}

/// Result of scanning the text after a LaTeX command for `[optional]`.
pub(in crate::lexer) enum LatexCmdOpt {
    /// No optional argument starts here.
    None,
    /// Optional argument closed at this `]` index (inclusive).
    Complete(usize),
    /// `[` opened and no `]` or invalid character before the line end.
    Open,
}

/// Mirror LexLaTeX's `latexIsCmdOpt`: blanks and `*` may precede `[`; the
/// optional body may not contain special characters (`#$%&_{}`) before `]`.
pub(in crate::lexer) fn latex_scan_cmdopt(chars: &[char], start: usize) -> LatexCmdOpt {
    let n = chars.len();
    let mut j = start;
    let mut before = true;
    while j < n {
        let ch = chars[j];
        if before {
            if ch == '[' {
                before = false;
            } else if !matches!(ch, ' ' | '\t') && ch != '*' {
                return LatexCmdOpt::None;
            }
        } else if ch == ']' {
            return LatexCmdOpt::Complete(j);
        } else if ch > ' ' && latex_is_special(ch) {
            return LatexCmdOpt::None;
        }
        j += 1;
    }
    if before {
        LatexCmdOpt::None
    } else {
        LatexCmdOpt::Open
    }
}

/// Result of [`latex_scan_cmdopt_with_lookahead`].
pub(in crate::lexer) enum LatexCmdOptLookahead {
    /// No valid optional argument (including EOF before `]`).
    None { span: u32 },
    /// Closed on the current line at this `]` index (inclusive).
    Complete { close: usize, span: u32 },
    /// Valid optional argument closes on a following line; `span` is that
    /// line's offset (1 = next line).
    MultiLine { span: u32 },
}

/// Document-wide variant of [`latex_scan_cmdopt`] matching Lexilla's
/// `latexIsCmdOpt`: spaces, tabs, `*`, and newlines may precede `[`, and the
/// optional body continues across lines until `]` or a special character.
/// `span` reports how many following lines were inspected so incremental
/// caches know which line a decision depends on (EOF counts as one more line
/// that could change the result).
pub(in crate::lexer) fn latex_scan_cmdopt_with_lookahead(
    chars: &[char],
    start: usize,
    lookahead: &mut dyn FnMut(usize) -> Option<String>,
) -> LatexCmdOptLookahead {
    let mut before = true;
    let mut depth = 0usize;
    let mut span = 0u32;
    let mut idx = start;
    let mut next_chars: Vec<char> = Vec::new();
    loop {
        let current: &[char] = if depth == 0 { chars } else { &next_chars };
        while idx < current.len() {
            let ch = current[idx];
            if before {
                if ch == '[' {
                    before = false;
                } else if !matches!(ch, ' ' | '\t') && ch != '*' {
                    return LatexCmdOptLookahead::None { span };
                }
            } else if ch == ']' {
                return if depth == 0 {
                    LatexCmdOptLookahead::Complete { close: idx, span }
                } else {
                    LatexCmdOptLookahead::MultiLine { span }
                };
            } else if ch > ' ' && latex_is_special(ch) {
                return LatexCmdOptLookahead::None { span };
            }
            idx += 1;
        }
        depth += 1;
        let offset = depth - 1;
        match lookahead(offset) {
            Some(text) => {
                span = span.max(depth as u32);
                next_chars = text.chars().collect();
                let end = next_chars
                    .iter()
                    .rposition(|ch| !matches!(ch, '\r' | '\n'))
                    .map_or(0, |pos| pos + 1);
                next_chars.truncate(end);
                idx = 0;
            }
            None => {
                span = span.max(depth as u32);
                return LatexCmdOptLookahead::None { span };
            }
        }
    }
}

impl Lexer {
    /// Tokenize one line of a LaTeX document following Lexilla's
    /// `LexLaTeX`.
    ///
    /// `%` starts a line comment (`COMMENT`), `\command` is a `COMMAND`,
    /// `\#` / `\$` / `\%` / `\ ` (and the other special characters) are
    /// `SPECIAL CHAR`, and other `\x` pairs are `SHORT COMMAND` (`\(` /
    /// `\)` toggle inline math, `\[` / `\]` and `$$` toggle display math).
    /// `\begin{env}` / `\end{env}` emit `TAG OPENING` / `TAG CLOSING`;
    /// `math`, the standard math environments, `comment`, `verbatim`, and
    /// `lstlisting` switch the persistent state carried in [`LexState`].
    /// Command optional arguments (`[...]`) are `COMMAND OPTIONAL ARGUMENT`
    /// and inline `\verb<delim>...<delim>` bodies are `VERBATIM SEGMENT`.
    /// Invalid tags and unterminated `\verb` segments or trailing
    /// backslashes are `Error` (`SYNTAX ERROR`).
    ///
    /// When `lookahead` is provided, optional-argument decisions scan following
    /// lines like Lexilla's `latexIsCmdOpt`, so a command at line end can open
    /// an optional argument on a later line and an invalid continuation is
    /// never emitted on the start line. Without it, `tokenize_line` keeps its
    /// line-local behavior and can only continue an optional argument whose
    /// `[` opened on the same line.
    pub(in crate::lexer) fn tokenize_latex(
        &self,
        line: &str,
        mut state: LexState,
        mut lookahead: Option<&mut dyn FnMut(usize) -> Option<String>>,
    ) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = {
            let all: Vec<char> = line.chars().collect();
            let end = all
                .iter()
                .rposition(|ch| !matches!(ch, '\r' | '\n'))
                .map_or(0, |pos| pos + 1);
            all[..end].to_vec()
        };
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut mode = state.latex_math_mode.min(2);
        let mut lookahead_span = 0u32;
        state.latex_lookahead_span = 0;
        let mut i = 0usize;

        // Continue a `\begin{comment}` block from a previous line.
        if state.latex_block_comment {
            match consume_latex_block_region(
                &chars,
                0,
                &["comment"],
                TokenKind::CommentBlock,
                &mut tokens,
            ) {
                Some(next) => {
                    state.latex_block_comment = false;
                    i = next;
                }
                None => {
                    state.latex_math_mode = mode;
                    return (tokens, state);
                }
            }
        }
        // Continue a `\begin{verbatim}` / `\begin{lstlisting}` block.
        if state.latex_verbatim_env {
            match consume_latex_block_region(
                &chars,
                0,
                &["verbatim", "lstlisting"],
                TokenKind::VerbatimSegment,
                &mut tokens,
            ) {
                Some(next) => {
                    state.latex_verbatim_env = false;
                    i = next;
                }
                None => {
                    state.latex_math_mode = mode;
                    return (tokens, state);
                }
            }
        }
        // Continue a multi-line command optional argument until `]`. A
        // special character before `]` cancels the optional argument and the
        // line is re-tokenized normally (tokens already emitted for earlier
        // lines cannot be reverted in a line-by-line lexer).
        if state.latex_cmdopt {
            let close = (i..n).find(|&j| chars[j] == ']');
            let invalid =
                (i..close.unwrap_or(n)).any(|j| chars[j] > ' ' && latex_is_special(chars[j]));
            if invalid {
                state.latex_cmdopt = false;
            } else if let Some(pos) = close {
                tokens.push(Token::new(i, pos + 1, TokenKind::CommandOptionalArgument));
                state.latex_cmdopt = false;
                i = pos + 1;
            } else {
                if i < n {
                    tokens.push(Token::new(i, n, TokenKind::CommandOptionalArgument));
                }
                state.latex_math_mode = mode;
                return (tokens, state);
            }
        }

        while i < n {
            let c = chars[i];
            if c == '%' {
                tokens.push(Token::new(i, n, TokenKind::Comment));
                break;
            }
            if c == '$' {
                match mode {
                    0 => {
                        if chars.get(i + 1) == Some(&'$') {
                            tokens.push(Token::new(i, i + 2, TokenKind::ShortCommand));
                            mode = 2;
                            i += 2;
                        } else {
                            tokens.push(Token::new(i, i + 1, TokenKind::ShortCommand));
                            mode = 1;
                            i += 1;
                        }
                    }
                    1 => {
                        tokens.push(Token::new(i, i + 1, TokenKind::ShortCommand));
                        mode = 0;
                        i += 1;
                    }
                    _ => {
                        if chars.get(i + 1) == Some(&'$') {
                            tokens.push(Token::new(i, i + 2, TokenKind::ShortCommand));
                            mode = 0;
                            i += 2;
                        } else {
                            tokens.push(Token::new(i, i + 1, TokenKind::ShortCommand));
                            i += 1;
                        }
                    }
                }
                continue;
            }
            if c == '\\' {
                let start = i;
                let Some(&next) = chars.get(i + 1) else {
                    tokens.push(Token::new(start, start + 1, TokenKind::Error));
                    i += 1;
                    continue;
                };
                if next.is_ascii_alphabetic() {
                    let mut end = i + 1;
                    while end < n && chars[end].is_ascii_alphabetic() {
                        end += 1;
                    }
                    tokens.push(Token::new(start, end, TokenKind::Command));
                    i = end;
                    match lookahead.as_deref_mut() {
                        Some(cb) => match latex_scan_cmdopt_with_lookahead(&chars, i, cb) {
                            LatexCmdOptLookahead::Complete { close, span } => {
                                lookahead_span = lookahead_span.max(span);
                                tokens.push(Token::new(
                                    i,
                                    close + 1,
                                    TokenKind::CommandOptionalArgument,
                                ));
                                i = close + 1;
                                continue;
                            }
                            LatexCmdOptLookahead::MultiLine { span } => {
                                lookahead_span = lookahead_span.max(span);
                                if i < n {
                                    tokens.push(Token::new(
                                        i,
                                        n,
                                        TokenKind::CommandOptionalArgument,
                                    ));
                                }
                                state.latex_cmdopt = true;
                                break;
                            }
                            LatexCmdOptLookahead::None { span } => {
                                lookahead_span = lookahead_span.max(span);
                            }
                        },
                        None => match latex_scan_cmdopt(&chars, i) {
                            LatexCmdOpt::Complete(close) => {
                                tokens.push(Token::new(
                                    i,
                                    close + 1,
                                    TokenKind::CommandOptionalArgument,
                                ));
                                i = close + 1;
                                continue;
                            }
                            LatexCmdOpt::Open => {
                                if i < n {
                                    tokens.push(Token::new(
                                        i,
                                        n,
                                        TokenKind::CommandOptionalArgument,
                                    ));
                                }
                                state.latex_cmdopt = true;
                                break;
                            }
                            LatexCmdOpt::None => {}
                        },
                    }
                    if latex_command_is(&chars, start, end, "begin") {
                        match latex_tag_match(&chars, i) {
                            Ok(tag) => {
                                tokens.push(Token::new(i, tag.end, TokenKind::TagOpening));
                                i = tag.end;
                                if tag.name == "verbatim" || tag.name == "lstlisting" {
                                    state.latex_verbatim_env = true;
                                    match consume_latex_block_region(
                                        &chars,
                                        i,
                                        &["verbatim", "lstlisting"],
                                        TokenKind::VerbatimSegment,
                                        &mut tokens,
                                    ) {
                                        Some(next) => {
                                            state.latex_verbatim_env = false;
                                            i = next;
                                        }
                                        None => {
                                            break;
                                        }
                                    }
                                } else if tag.name == "comment" {
                                    state.latex_block_comment = true;
                                    match consume_latex_block_region(
                                        &chars,
                                        i,
                                        &["comment"],
                                        TokenKind::CommentBlock,
                                        &mut tokens,
                                    ) {
                                        Some(next) => {
                                            state.latex_block_comment = false;
                                            i = next;
                                        }
                                        None => {
                                            break;
                                        }
                                    }
                                } else if tag.name == "math" && mode == 0 {
                                    mode = 1;
                                } else if latex_is_math_env(&tag.name) && mode == 0 {
                                    mode = 2;
                                }
                            }
                            Err(error_end) => {
                                if error_end > i {
                                    tokens.push(Token::new(i, error_end, TokenKind::Error));
                                }
                                i = error_end.max(i);
                                continue;
                            }
                        }
                    } else if latex_command_is(&chars, start, end, "end") {
                        match latex_tag_match(&chars, i) {
                            Ok(tag) => {
                                tokens.push(Token::new(i, tag.end, TokenKind::TagClosing));
                                if (mode == 1 && tag.name == "math")
                                    || (mode == 2 && latex_is_math_env(&tag.name))
                                {
                                    mode = 0;
                                }
                                i = tag.end;
                            }
                            Err(error_end) => {
                                if error_end > i {
                                    tokens.push(Token::new(i, error_end, TokenKind::Error));
                                }
                                i = error_end.max(i);
                                continue;
                            }
                        }
                    } else if latex_command_is(&chars, start, end, "verb")
                        && i < n
                        && chars[i] != '*'
                        && chars[i] != ' '
                    {
                        let delim = chars[i];
                        if let Some(rel) = chars[i + 1..].iter().position(|&ch| ch == delim) {
                            let close_end = i + 1 + rel + 1;
                            tokens.push(Token::new(i, close_end, TokenKind::VerbatimSegment));
                            i = close_end;
                        } else {
                            tokens.push(Token::new(i, n, TokenKind::Error));
                            break;
                        }
                    }
                    continue;
                }
                if latex_is_special(next) {
                    tokens.push(Token::new(start, start + 2, TokenKind::SpecialChar));
                    i = start + 2;
                    continue;
                }
                if next.is_ascii() {
                    tokens.push(Token::new(start, start + 2, TokenKind::ShortCommand));
                    if mode == 0 {
                        if next == '(' {
                            mode = 1;
                        } else if next == '[' {
                            mode = 2;
                        }
                    } else if mode == 1 {
                        if next == ')' {
                            mode = 0;
                        }
                    } else if mode == 2 && next == ']' {
                        mode = 0;
                    }
                    i = start + 2;
                    continue;
                }
                if mode > 0 {
                    let kind = if mode == 1 {
                        TokenKind::MathInline
                    } else {
                        TokenKind::MathBlock
                    };
                    tokens.push(Token::new(start, start + 1, kind));
                }
                i = start + 1;
                continue;
            }
            if mode > 0 {
                let kind = if mode == 1 {
                    TokenKind::MathInline
                } else {
                    TokenKind::MathBlock
                };
                let start = i;
                i += 1;
                while i < n && !matches!(chars[i], '\\' | '$' | '%') {
                    i += 1;
                }
                tokens.push(Token::new(start, i, kind));
            } else {
                i += 1;
            }
        }
        state.latex_math_mode = mode;
        state.latex_lookahead_span = lookahead_span;
        (tokens, state)
    }
}
