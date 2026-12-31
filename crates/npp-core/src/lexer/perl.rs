//! Shared Perl tokenizer helpers used by the generic code tokenizer.

use crate::lexer::*;

/// Scan a Perl package-qualified identifier at `start` (`name`, `Foo::Bar`,
/// `Foo'Bar` legacy separator, or `::Foo`). Returns the end index, or `None`
/// when no identifier starts there. A separator is only consumed when an
/// identifier segment follows, so a trailing `'` stays a quote delimiter.
pub(in crate::lexer) fn scan_perl_qualified_identifier(
    chars: &[char],
    start: usize,
) -> Option<usize> {
    let n = chars.len();
    let mut j = start;
    if chars.get(j) == Some(&':') && chars.get(j + 1) == Some(&':') {
        if !chars.get(j + 2).is_some_and(|ch| is_ident_start(*ch)) {
            return None;
        }
        j += 2;
    } else if !chars.get(j).is_some_and(|ch| is_ident_start(*ch)) {
        return None;
    }
    j += 1;
    while j < n && is_ident_continue(chars[j]) {
        j += 1;
    }
    loop {
        let separator_len = if chars.get(j) == Some(&':') && chars.get(j + 1) == Some(&':') {
            2
        } else if chars.get(j) == Some(&'\'') {
            1
        } else {
            break;
        };
        if !chars
            .get(j + separator_len)
            .is_some_and(|ch| is_ident_start(*ch))
        {
            break;
        }
        j += separator_len + 1;
        while j < n && is_ident_continue(chars[j]) {
            j += 1;
        }
    }
    Some(j)
}

/// Scan `$` dereference sigils followed by a qualified name (`@$ref`,
/// `%$hashref`). Returns the end index when a name follows.
pub(in crate::lexer) fn scan_perl_deref_name(chars: &[char], start: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = start;
    while j < n && chars[j] == '$' {
        j += 1;
    }
    if j == start {
        return None;
    }
    scan_perl_qualified_identifier(chars, j)
}

/// Whether `c` is one of the punctuation characters in Perl special scalar
/// variables (`$?`, `$@`, `$!`, `$&`, `$$`, `$"`, ...).
pub(in crate::lexer) fn is_perl_scalar_special(c: char) -> bool {
    matches!(
        c,
        '?' | '@'
            | '!'
            | '&'
            | '`'
            | '\''
            | '"'
            | '/'
            | '\\'
            | ','
            | ';'
            | '.'
            | '='
            | '-'
            | '~'
            | '+'
            | ':'
            | '*'
            | '<'
            | '>'
            | '('
            | ')'
            | '['
            | ']'
            | '%'
            | '|'
            | '^'
    )
}

/// Scan a Perl sigil variable at `i` (`$scalar`, `@array`, `%hash`, `*glob`)
/// and return `(end, kind)`. `prev_value` disambiguates `%` and `*` operators
/// that follow a value. Returns `None` for bare sigils and operators.
pub(in crate::lexer) fn scan_perl_variable(
    chars: &[char],
    i: usize,
    prev_value: bool,
) -> Option<(usize, TokenKind)> {
    let n = chars.len();
    let sigil = *chars.get(i)?;
    let next = *chars.get(i + 1)?;
    match sigil {
        '$' => {
            if next == '{' {
                // `${name}`: style the sigil; the brace stays an operator.
                return Some((i + 1, TokenKind::PerlScalar));
            }
            if next == '#' {
                let mut end = i + 2;
                if chars.get(end).is_some_and(|ch| is_ident_start(*ch))
                    && let Some(qualified) = scan_perl_qualified_identifier(chars, end)
                {
                    end = qualified;
                }
                return Some((end, TokenKind::PerlScalar));
            }
            if next.is_ascii_digit() {
                let mut j = i + 2;
                while j < n && chars[j].is_ascii_digit() {
                    j += 1;
                }
                return Some((j, TokenKind::PerlScalar));
            }
            if next == '$' {
                let mut j = i + 1;
                while j < n && chars[j] == '$' {
                    j += 1;
                }
                if chars.get(j).is_some_and(|ch| is_ident_start(*ch))
                    && let Some(end) = scan_perl_qualified_identifier(chars, j)
                {
                    j = end;
                }
                return Some((j, TokenKind::PerlScalar));
            }
            if next == '^' {
                if chars.get(i + 2).is_some_and(|ch| ch.is_ascii_alphabetic()) {
                    return Some((i + 3, TokenKind::PerlScalar));
                }
                return None;
            }
            if let Some(end) = scan_perl_qualified_identifier(chars, i + 1) {
                return Some((end, TokenKind::PerlScalar));
            }
            if is_perl_scalar_special(next) {
                return Some((i + 2, TokenKind::PerlScalar));
            }
            None
        }
        '@' if next != '[' => {
            if next == '{' {
                return Some((i + 1, TokenKind::PerlArray));
            }
            if let Some(end) = scan_perl_qualified_identifier(chars, i + 1) {
                return Some((end, TokenKind::PerlArray));
            }
            if next == '$'
                && let Some(end) = scan_perl_deref_name(chars, i + 1)
            {
                return Some((end, TokenKind::PerlArray));
            }
            if matches!(next, '+' | '-') {
                return Some((i + 2, TokenKind::PerlArray));
            }
            None
        }
        '%' if !prev_value => {
            if next == '{' {
                return Some((i + 1, TokenKind::PerlHash));
            }
            if let Some(end) = scan_perl_qualified_identifier(chars, i + 1) {
                return Some((end, TokenKind::PerlHash));
            }
            if next == '$'
                && let Some(end) = scan_perl_deref_name(chars, i + 1)
            {
                return Some((end, TokenKind::PerlHash));
            }
            if next == '^' {
                if chars.get(i + 2).is_some_and(|ch| ch.is_ascii_alphabetic()) {
                    return Some((i + 3, TokenKind::PerlHash));
                }
                return None;
            }
            if matches!(next, '!' | '+' | '-') {
                return Some((i + 2, TokenKind::PerlHash));
            }
            None
        }
        '*' if !prev_value && !(i > 0 && chars[i - 1] == '*') => {
            if let Some(end) = scan_perl_qualified_identifier(chars, i + 1) {
                return Some((end, TokenKind::PerlSymbolTable));
            }
            if next == '{' {
                return Some((i + 1, TokenKind::PerlSymbolTable));
            }
            if next == '$'
                && let Some(end) = scan_perl_deref_name(chars, i + 1)
            {
                return Some((end, TokenKind::PerlSymbolTable));
            }
            None
        }
        _ => None,
    }
}

/// Whether `c` is one of the punctuation characters in Perl interpolated
/// special scalar variables (`$$`, `$&`, `$'`, `$/`, `$;`, ...), matching
/// Lexilla's `InterpolateSegment`.
pub(in crate::lexer) fn is_perl_interpolated_special_scalar(c: char) -> bool {
    matches!(
        c,
        '"' | '$'
            | ';'
            | '<'
            | '>'
            | '&'
            | '`'
            | '\''
            | '+'
            | ','
            | '.'
            | '/'
            | '\\'
            | '%'
            | ':'
            | '='
            | '~'
            | '!'
            | '?'
            | '@'
            | '['
            | ']'
    )
}

/// Scan a Perl variable interpolated in a string, backtick, heredoc, or
/// regex (`$name`, `@name`, `${name}`, `$#array`, `$1`, `$_`, `$?`, `@_`,
/// `@$ref`, `$^W`, ...). Returns the end index. `limit` excludes any closing
/// delimiter, and `closing` prevents a special-character variable from
/// consuming the delimiter itself. `is_pattern` follows Lexilla's regex
/// pattern mode, where `$(`, `$)`, `$|`, `@+`, and `@-` are not variables.
pub(in crate::lexer) fn scan_perl_interpolated_variable(
    chars: &[char],
    i: usize,
    limit: usize,
    is_pattern: bool,
    closing: Option<char>,
) -> Option<usize> {
    let limit = limit.min(chars.len());
    if i >= limit {
        return None;
    }
    let sigil = chars[i];
    if sigil != '$' && sigil != '@' {
        return None;
    }

    // Word, braced word, `$#array`, and `@$ref` forms.
    let mut s = i + 1;
    let mut braces = false;
    if sigil == '$' && s < limit && chars[s] == '#' {
        s += 1;
    }
    while s < limit && chars[s] == '$' {
        s += 1;
    }
    if s < limit && chars[s] == '{' {
        s += 1;
        braces = true;
    }
    let mut word = false;
    if s < limit {
        if is_ident_start(chars[s]) {
            s += 1;
            while s < limit && is_ident_continue(chars[s]) {
                s += 1;
            }
            // Package-qualified segments (`$Foo::Bar`, legacy `$Foo'Bar`).
            // Do not consume a `'` that is the active string delimiter.
            loop {
                let separator_len = if s + 1 < limit && chars[s] == ':' && chars[s + 1] == ':' {
                    2
                } else if s < limit && chars[s] == '\'' && closing != Some('\'') {
                    1
                } else {
                    break;
                };
                if !(s + separator_len < limit && is_ident_start(chars[s + separator_len])) {
                    break;
                }
                s += separator_len + 1;
                while s < limit && is_ident_continue(chars[s]) {
                    s += 1;
                }
            }
            word = true;
        } else if braces && s == i + 2 && chars[s].is_ascii_digit() {
            s += 1;
            word = true;
        }
    }
    if braces && word && s < limit && chars[s] == '}' {
        return Some(s + 1);
    }
    if !braces && word {
        return Some(s);
    }

    // Single-character special variables (`$1`, `$?`, `$^W`, `@+`, ...).
    if i + 1 >= limit {
        return None;
    }
    let next = chars[i + 1];
    if closing == Some(next) {
        return None;
    }
    if sigil == '$' {
        if next.is_ascii_digit() {
            let mut end = i + 2;
            while end < limit && chars[end].is_ascii_digit() {
                end += 1;
            }
            return Some(end);
        }
        if is_perl_interpolated_special_scalar(next) {
            return Some(i + 2);
        }
        if !is_pattern && matches!(next, '(' | ')' | '|') {
            return Some(i + 2);
        }
        if next == '^'
            && i + 2 < limit
            && matches!(
                chars[i + 2],
                'A' | 'C'
                    | 'D'
                    | 'E'
                    | 'F'
                    | 'H'
                    | 'I'
                    | 'L'
                    | 'M'
                    | 'N'
                    | 'O'
                    | 'P'
                    | 'R'
                    | 'S'
                    | 'T'
                    | 'V'
                    | 'W'
                    | 'X'
            )
        {
            return Some(i + 3);
        }
    } else if !is_pattern && matches!(next, '+' | '-') {
        return Some(i + 2);
    }
    None
}

/// Styling for one part of a Perl quote-like literal.
#[derive(Clone, Copy)]
pub(in crate::lexer) struct PerlScanStyle {
    literal_kind: TokenKind,
    var_kind: Option<TokenKind>,
    is_pattern: bool,
}

/// Delimiter scan parameters for a Perl quote-like literal part.
#[derive(Clone, Copy)]
pub(in crate::lexer) struct PerlDelimitedScan {
    open_nest: Option<char>,
    close: char,
    depth: usize,
    style: PerlScanStyle,
}

/// Emit tokens for a delimited Perl quote-like region. Starts at
/// `content_start` with the given nesting `depth`, splits out interpolated
/// variables using `style` when enabled, and returns `(end, closed, depth)`.
pub(in crate::lexer) fn emit_perl_delimited_region(
    chars: &[char],
    literal_start: usize,
    content_start: usize,
    limit: usize,
    scan: PerlDelimitedScan,
    tokens: &mut Vec<Token>,
) -> (usize, bool, usize) {
    let limit = limit.min(chars.len());
    let mut literal_start = literal_start;
    let mut j = content_start.min(limit);
    let mut depth = scan.depth.max(1);
    while j < limit {
        let c = chars[j];
        if c == '\\' {
            j = (j + 2).min(limit);
            continue;
        }
        if c == scan.close {
            depth = depth.saturating_sub(1);
            j += 1;
            if depth == 0 {
                if j > literal_start {
                    tokens.push(Token::new(literal_start, j, scan.style.literal_kind));
                }
                return (j, true, 0);
            }
            continue;
        }
        if scan.open_nest == Some(c) {
            depth = depth.saturating_add(1);
            j += 1;
            continue;
        }
        if let Some(var_kind) = scan.style.var_kind
            && (c == '$' || c == '@')
            && let Some(end) = scan_perl_interpolated_variable(
                chars,
                j,
                limit,
                scan.style.is_pattern,
                if depth == 1 { Some(scan.close) } else { None },
            )
        {
            if j > literal_start {
                tokens.push(Token::new(literal_start, j, scan.style.literal_kind));
            }
            tokens.push(Token::new(j, end, var_kind));
            j = end;
            literal_start = j;
            continue;
        }
        j += 1;
    }
    if limit > literal_start {
        tokens.push(Token::new(literal_start, limit, scan.style.literal_kind));
    }
    (limit, false, depth)
}

/// What follows the first part of a bracketed two-part Perl literal after
/// skipping whitespace/comments before its second delimiter.
pub(in crate::lexer) enum PerlBetweenParts {
    /// Index of the second part's opening delimiter.
    Delimiter(usize),
    /// A `#` comment starts at this index and runs to the end of the line.
    Comment(usize),
    /// Only whitespace remains on this line.
    EndOfLine,
}

/// Skip whitespace between the first and second parts of a Perl two-part
/// literal and detect a `#` comment. Perl allows whitespace, newlines, and
/// comments between the bracketed parts (`s{foo} # note` on one line followed
/// by `{bar}`), but a `#` without preceding whitespace is the second delimiter
/// (`s{foo}#bar#`).
pub(in crate::lexer) fn skip_perl_between_parts(chars: &[char], start: usize) -> PerlBetweenParts {
    let n = chars.len();
    let mut k = start.min(n);
    while k < n && chars[k].is_whitespace() {
        k += 1;
    }
    if k >= n {
        return PerlBetweenParts::EndOfLine;
    }
    if chars[k] == '#' && (k == 0 || chars[k - 1].is_whitespace()) {
        return PerlBetweenParts::Comment(k);
    }
    PerlBetweenParts::Delimiter(k)
}

/// Emit tokens for an active Perl quote-like literal, advancing through the
/// first and (for `s`/`tr`/`y`) second part on `chars`. `literal_start` is the
/// start of the token span on this line and `content_start` is where scanning
/// of the current part begins. Returns `(end, finished)`; `finished` is true
/// when the final closing delimiter was reached.
pub(in crate::lexer) fn emit_perl_quote_like(
    chars: &[char],
    mut literal_start: usize,
    mut content_start: usize,
    state: &mut PerlQuoteState,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let n = chars.len();
    loop {
        if state.phase == PerlQuotePhase::AwaitingSecondDelimiter {
            let k = match skip_perl_between_parts(chars, content_start) {
                PerlBetweenParts::EndOfLine => return (n, false),
                PerlBetweenParts::Comment(start) => {
                    tokens.push(Token::new(start, n, TokenKind::CommentLine));
                    return (n, false);
                }
                PerlBetweenParts::Delimiter(k) => k,
            };
            let second_open = chars[k];
            let (open_nest, close) = perl_delimiter_pair(second_open);
            state.open = second_open;
            state.open_nest = open_nest;
            state.close = close;
            state.depth = 1;
            state.part = PerlQuotePart::Second;
            state.phase = PerlQuotePhase::Body;
            let (var_kind, is_pattern) = perl_quote_second_part_style(state.operator, second_open);
            state.var_kind = var_kind;
            state.is_pattern = is_pattern;
            literal_start = k;
            content_start = k + 1;
        }
        let style = PerlScanStyle {
            literal_kind: state.literal_kind,
            var_kind: state.var_kind,
            is_pattern: state.is_pattern,
        };
        let scan = PerlDelimitedScan {
            open_nest: state.open_nest,
            close: state.close,
            depth: state.depth,
            style,
        };
        let (end, closed, depth) =
            emit_perl_delimited_region(chars, literal_start, content_start, n, scan, tokens);
        if !closed {
            state.depth = depth;
            return (n, false);
        }
        let two_part = state.operator != PerlQuoteOperator::Single;
        if !two_part || state.part == PerlQuotePart::Second {
            return (end, true);
        }

        // The first part closed. For bracketed delimiters (`s{...}`) the
        // second delimiter is the next non-whitespace character, skipping
        // comments and line breaks; for other delimiters it is the same
        // delimiter with no intervening character.
        if state.open_nest.is_some() {
            let k = match skip_perl_between_parts(chars, end) {
                PerlBetweenParts::EndOfLine => {
                    state.phase = PerlQuotePhase::AwaitingSecondDelimiter;
                    return (n, false);
                }
                PerlBetweenParts::Comment(start) => {
                    tokens.push(Token::new(start, n, TokenKind::CommentLine));
                    state.phase = PerlQuotePhase::AwaitingSecondDelimiter;
                    return (n, false);
                }
                PerlBetweenParts::Delimiter(k) => k,
            };
            let second_open = chars[k];
            let (open_nest, close) = perl_delimiter_pair(second_open);
            state.open = second_open;
            state.open_nest = open_nest;
            state.close = close;
            state.depth = 1;
            state.part = PerlQuotePart::Second;
            let (var_kind, is_pattern) = perl_quote_second_part_style(state.operator, second_open);
            state.var_kind = var_kind;
            state.is_pattern = is_pattern;
            literal_start = end;
            content_start = k + 1;
            continue;
        }
        let second_open = state.open;
        state.depth = 1;
        state.part = PerlQuotePart::Second;
        let (var_kind, is_pattern) = perl_quote_second_part_style(state.operator, second_open);
        state.var_kind = var_kind;
        state.is_pattern = is_pattern;
        literal_start = end;
        content_start = end;
    }
}

/// Interpolation style for the second part of a two-part Perl literal.
pub(in crate::lexer) fn perl_quote_second_part_style(
    operator: PerlQuoteOperator,
    delimiter: char,
) -> (Option<TokenKind>, bool) {
    match operator {
        PerlQuoteOperator::Substitution if delimiter != '\'' => {
            (Some(TokenKind::PerlVarInRegexSubstitution), false)
        }
        _ => (None, false),
    }
}

/// Delimiter pair for a Perl quote-like literal: `(open_for_nesting, close)`.
pub(in crate::lexer) fn perl_delimiter_pair(open: char) -> (Option<char>, char) {
    match open {
        '(' => (Some('('), ')'),
        '[' => (Some('['), ']'),
        '{' => (Some('{'), '}'),
        '<' => (Some('<'), '>'),
        c => (None, c),
    }
}

/// Token styling for a Perl interpolated region.
#[derive(Clone, Copy)]
pub(in crate::lexer) struct PerlInterpolation {
    pub(in crate::lexer) var_kind: TokenKind,
    pub(in crate::lexer) literal_kind: TokenKind,
    pub(in crate::lexer) is_pattern: bool,
}

/// Emit literal and interpolated-variable tokens for a Perl string-like
/// region. `literal_start` includes any opening delimiter/prefix, while
/// `content_start` is where scanning begins. When `delimiter` is `None`
/// (heredoc bodies), the region runs to `limit`. Returns `(end, closed)`.
pub(in crate::lexer) fn emit_perl_interpolated_region(
    chars: &[char],
    literal_start: usize,
    content_start: usize,
    limit: usize,
    delimiter: Option<(Option<char>, char)>,
    style: PerlInterpolation,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let limit = limit.min(chars.len());
    let mut literal_start = literal_start;
    let mut j = content_start.min(limit);
    let mut depth = 1usize;
    while j < limit {
        let c = chars[j];
        if c == '\\' {
            j = (j + 2).min(limit);
            continue;
        }
        if let Some((open_nest, close)) = delimiter {
            if c == close {
                depth = depth.saturating_sub(1);
                j += 1;
                if depth == 0 {
                    if j > literal_start {
                        tokens.push(Token::new(literal_start, j, style.literal_kind));
                    }
                    return (j, true);
                }
                continue;
            }
            if open_nest == Some(c) {
                depth = depth.saturating_add(1);
                j += 1;
                continue;
            }
        }
        let closing = delimiter.map(|(_, close)| close).filter(|_| depth == 1);
        if (c == '$' || c == '@')
            && let Some(end) =
                scan_perl_interpolated_variable(chars, j, limit, style.is_pattern, closing)
        {
            if j > literal_start {
                tokens.push(Token::new(literal_start, j, style.literal_kind));
            }
            tokens.push(Token::new(j, end, style.var_kind));
            j = end;
            literal_start = j;
            continue;
        }
        j += 1;
    }
    if limit > literal_start {
        tokens.push(Token::new(literal_start, limit, style.literal_kind));
    }
    (limit, false)
}

/// Emit tokens for a Perl `/regex/flags` literal, refining a single
/// `literal_kind` span into interpolated variable tokens where needed.
pub(in crate::lexer) fn emit_perl_regex_tokens(
    chars: &[char],
    start: usize,
    end: usize,
    var_kind: TokenKind,
    literal_kind: TokenKind,
    tokens: &mut Vec<Token>,
) {
    let limit = end.min(chars.len());
    let mut literal_start = start;
    let mut j = start + 1;
    let mut in_class = false;
    while j < limit {
        let c = chars[j];
        if c == '\\' {
            j = (j + 2).min(limit);
            continue;
        }
        if c == '[' {
            in_class = true;
            j += 1;
            continue;
        }
        if c == ']' {
            in_class = false;
            j += 1;
            continue;
        }
        if c == '/' && !in_class {
            break;
        }
        if (c == '$' || c == '@')
            && let Some(vend) = scan_perl_interpolated_variable(chars, j, limit, true, Some('/'))
        {
            if j > literal_start {
                tokens.push(Token::new(literal_start, j, literal_kind));
            }
            tokens.push(Token::new(j, vend, var_kind));
            j = vend;
            literal_start = j;
            continue;
        }
        j += 1;
    }
    if limit > literal_start {
        tokens.push(Token::new(literal_start, limit, literal_kind));
    }
}

/// Merge adjacent tokens with the same kind and embedding starting at
/// `from`. Used after emitting the two halves of a Perl `s///` literal so a
/// variable-free substitution stays a single token.
pub(in crate::lexer) fn merge_adjacent_same_tokens(tokens: &mut Vec<Token>, from: usize) {
    let start = from.min(tokens.len());
    let mut merged: Vec<Token> = Vec::new();
    for token in tokens.drain(start..) {
        match merged.last_mut() {
            Some(last)
                if last.kind == token.kind
                    && last.end == token.start
                    && last.embedded == token.embedded =>
            {
                last.end = token.end;
            }
            _ => merged.push(token),
        }
    }
    tokens.extend(merged);
}

/// Whether `chars` begins with `word` followed by end-of-line or whitespace.
pub(in crate::lexer) fn starts_with_word(chars: &[char], at: usize, word: &str) -> bool {
    if !starts_with(chars, at, word) {
        return false;
    }
    match chars.get(at + word.chars().count()) {
        None => true,
        Some(c) => c.is_whitespace(),
    }
}

/// Whether `chars` is the line `marker` followed only by whitespace.
pub(in crate::lexer) fn is_marker_line(chars: &[char], marker: &str) -> bool {
    starts_with(chars, 0, marker)
        && chars[marker.chars().count()..]
            .iter()
            .all(|c| c.is_whitespace())
}

/// Whether the line opens a Perl POD block (`=` + letter at column 0).
pub(in crate::lexer) fn is_pod_start(chars: &[char]) -> bool {
    chars.first() == Some(&'=') && chars.get(1).is_some_and(|c| c.is_ascii_alphabetic())
}

/// Whether a line begins with a Perl data-section marker (`__DATA__` or
/// `__END__`) as its first token. Returns the marker's starting column.
/// Leading whitespace is ignored; a word character directly after the marker
/// keeps it an ordinary identifier.
pub(in crate::lexer) fn perl_data_section_marker(chars: &[char]) -> Option<usize> {
    let start = chars.iter().position(|c| !c.is_whitespace())?;
    ["__DATA__", "__END__"].into_iter().find_map(|marker| {
        let end = start + marker.chars().count();
        (starts_with(chars, start, marker) && chars.get(end).is_none_or(|c| !is_ident_continue(*c)))
            .then_some(start)
    })
}
