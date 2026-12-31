//! Shared code tokenizer and script/string scanning helpers.

use super::bash::*;
use super::perl::*;
use super::php::*;
use crate::lexer::*;

/// Scan a numeric literal starting at `i` (decimal / hex / binary / octal,
/// exponent, and common numeric suffixes like `f32` / `u64` / `L`).
/// Whether `chars[j]` is a `'` digit separator (C++14 / C# 7) sitting between
/// alphanumeric characters, as in `1'000'000`.
pub(in crate::lexer) fn is_digit_sep(chars: &[char], j: usize) -> bool {
    chars[j] == '\'' && chars.get(j + 1).is_some_and(|c| c.is_ascii_alphanumeric())
}

/// Whether `chars[j]` continues the integer/fraction part of a number.
pub(in crate::lexer) fn is_num_digit(chars: &[char], j: usize) -> bool {
    chars[j].is_ascii_digit() || is_digit_sep(chars, j)
}

pub(in crate::lexer) fn token_matches(
    chars: &[char],
    pos: usize,
    token: &str,
    ignore_case: bool,
) -> bool {
    if token.is_empty() {
        return false;
    }
    for (index, expected) in (pos..).zip(token.chars()) {
        let Some(&actual) = chars.get(index) else {
            return false;
        };
        if ignore_case {
            if !actual.eq_ignore_ascii_case(&expected) {
                return false;
            }
        } else if actual != expected {
            return false;
        }
    }
    true
}

pub(in crate::lexer) fn is_udl_whitespace(ch: char) -> bool {
    let code = ch as u32;
    code > 0 && code < 0x21
}

pub(in crate::lexer) fn match_udl_multipart_keyword(
    chars: &[char],
    start: usize,
    rules: &UdlLexerRules,
    ignore_case: bool,
    keyword_mask: u32,
) -> Option<(usize, TokenKind)> {
    let n = chars.len();
    let mut best: Option<(usize, TokenKind)> = None;
    for keyword in &rules.multipart_keywords {
        if keyword_mask & super::udl_keyword_mask(keyword.keyword_index) == 0 {
            continue;
        }
        let Some(first) = keyword.parts.first() else {
            continue;
        };
        if !token_matches(chars, start, first, ignore_case) {
            continue;
        }
        let mut pos = start + first.chars().count();
        let mut matched = true;
        for (index, separator) in keyword.separators.iter().enumerate() {
            let before = pos;
            match separator {
                crate::udl::UdlKeywordSeparator::Whitespace => {
                    while pos < n && is_udl_whitespace(chars[pos]) {
                        pos += 1;
                    }
                }
                crate::udl::UdlKeywordSeparator::Horizontal => {
                    while pos < n && matches!(chars[pos], ' ' | '\t') {
                        pos += 1;
                    }
                }
            }
            if pos == before {
                matched = false;
                break;
            }
            let Some(part) = keyword.parts.get(index + 1) else {
                matched = false;
                break;
            };
            if !token_matches(chars, pos, part, ignore_case) {
                matched = false;
                break;
            }
            pos += part.chars().count();
        }
        if !matched {
            continue;
        }
        if pos < n && is_ident_continue(chars[pos]) {
            continue;
        }
        let mut end = pos;
        if rules
            .keyword_prefix
            .get(keyword.keyword_index)
            .copied()
            .unwrap_or(false)
        {
            let mut next = pos;
            while next < n && is_udl_whitespace(chars[next]) {
                next += 1;
            }
            if next > pos && next < n {
                let word_start = next;
                while next < n && !is_udl_whitespace(chars[next]) {
                    next += 1;
                }
                if next > word_start {
                    end = next;
                }
            }
        }
        if best.is_none_or(|(best_end, _)| end > best_end) {
            best = Some((end, keyword.kind));
        }
    }
    best
}

pub(in crate::lexer) fn match_udl_token(
    tokens: &[String],
    chars: &[char],
    pos: usize,
    ignore_case: bool,
) -> Option<usize> {
    let mut best: Option<usize> = None;
    for token in tokens {
        if token.is_empty() {
            continue;
        }
        let len = token.chars().count();
        if best.is_some_and(|current| len <= current) {
            continue;
        }
        if token_matches(chars, pos, token, ignore_case) {
            best = Some(len);
        }
    }
    best
}

pub(in crate::lexer) fn match_udl_delimiter_open(
    chars: &[char],
    pos: usize,
    delimiters: &[UdlDelimiterRule; 8],
    ignore_case: bool,
) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for (index, rule) in delimiters.iter().enumerate() {
        if rule.is_empty() {
            continue;
        }
        if let Some(len) = match_udl_token(&rule.open, chars, pos, ignore_case)
            && best.is_none_or(|(_, best_len)| len > best_len)
        {
            best = Some((index, len));
        }
    }
    best
}

pub(in crate::lexer) fn scan_udl_delimiter_rest(
    chars: &[char],
    start: usize,
    rule: &UdlDelimiterRule,
    ignore_case: bool,
) -> (usize, bool) {
    let n = chars.len();
    let mut pos = start;
    while pos < n {
        if let Some(len) = match_udl_token(&rule.escape, chars, pos, ignore_case) {
            pos = (pos + len + 1).min(n);
            continue;
        }
        if let Some(len) = match_udl_token(&rule.close, chars, pos, ignore_case) {
            return (pos + len, true);
        }
        pos += 1;
    }
    (n, rule.close_at_eol)
}

pub(in crate::lexer) fn match_udl_prefix_token(
    tokens: &[String],
    chars: &[char],
    pos: usize,
    ignore_case: bool,
) -> Option<usize> {
    if let Some(len) = match_udl_token(tokens, chars, pos, ignore_case) {
        return Some(len);
    }
    if chars.get(pos) == Some(&'-')
        && let Some(len) = match_udl_token(tokens, chars, pos + 1, ignore_case)
    {
        return Some(len + 1);
    }
    None
}

pub(in crate::lexer) fn scan_udl_number(
    chars: &[char],
    start: usize,
    rules: &UdlNumberRules,
    ignore_case: bool,
) -> Option<usize> {
    let n = chars.len();
    if start >= n {
        return None;
    }
    let sep_allows = |c: char| match rules.decimal_separator {
        1 => c == ',',
        2 => c == '.' || c == ',',
        _ => c == '.',
    };
    let mut pos = start;
    let mut has_digit = false;
    let mut has_prefix = false;
    let mut has_extras2 = false;
    let mut has_dot = false;
    let mut has_exp = false;
    let mut has_range = false;
    let mut payload = false;

    let first = chars[start];
    let decimal_leading =
        sep_allows(first) && chars.get(start + 1).is_some_and(|c| c.is_ascii_digit());
    if decimal_leading {
        pos = start + 1;
        has_dot = true;
    } else if let Some(len) = match_udl_prefix_token(&rules.prefix2, chars, start, ignore_case) {
        let after = start + len;
        let starts_extras = match_udl_token(&rules.extras1, chars, after, ignore_case).is_some();
        if after < n && (chars[after].is_ascii_digit() || starts_extras) {
            pos = after;
            has_prefix = true;
        }
    } else if let Some(len) = match_udl_prefix_token(&rules.prefix1, chars, start, ignore_case) {
        let after = start + len;
        let starts_extras = match_udl_token(&rules.extras1, chars, after, ignore_case).is_some();
        if after < n && (chars[after].is_ascii_digit() || starts_extras) {
            pos = after;
            has_prefix = true;
        }
    } else if let Some(len) = match_udl_token(&rules.extras2, chars, start, ignore_case) {
        let after = start + len;
        if after < n && chars[after].is_ascii_digit() {
            pos = after;
            has_extras2 = true;
        }
    }

    if pos == start {
        if first.is_ascii_digit() {
            // Consumed by the loop.
        } else if matches!(first, '+' | '-')
            && chars.get(start + 1).is_some_and(|c| c.is_ascii_digit())
            && !(start > 0 && chars[start - 1].is_ascii_digit())
        {
            pos = start + 1;
        } else {
            return None;
        }
    }

    let mut has_suffix1 = false;
    let mut has_suffix2 = false;
    let mut just_after_range = false;
    loop {
        if pos >= n {
            break;
        }
        let c = chars[pos];
        if c.is_whitespace() {
            break;
        }
        if just_after_range {
            just_after_range = false;
            if !has_prefix
                && let Some(len) = match_udl_prefix_token(&rules.prefix2, chars, pos, ignore_case)
            {
                pos += len;
                has_prefix = true;
                continue;
            }
            if !has_prefix
                && let Some(len) = match_udl_prefix_token(&rules.prefix1, chars, pos, ignore_case)
            {
                pos += len;
                has_prefix = true;
                continue;
            }
        }
        if c.is_ascii_digit() {
            pos += 1;
            has_digit = true;
            payload = true;
            continue;
        }
        if !has_dot
            && sep_allows(c)
            && pos > start
            && chars[pos - 1].is_ascii_digit()
            && chars.get(pos + 1).is_some_and(|next| next.is_ascii_digit())
        {
            pos += 1;
            has_dot = true;
            continue;
        }
        if !has_range && let Some(len) = match_udl_token(&rules.range, chars, pos, ignore_case) {
            pos += len;
            has_range = true;
            has_dot = false;
            has_exp = false;
            has_prefix = false;
            has_extras2 = false;
            has_digit = false;
            has_suffix1 = false;
            has_suffix2 = false;
            payload = false;
            just_after_range = true;
            continue;
        }
        if has_prefix && let Some(len) = match_udl_token(&rules.extras1, chars, pos, ignore_case) {
            pos += len;
            payload = true;
            continue;
        }
        if !has_suffix2 && let Some(len) = match_udl_token(&rules.suffix2, chars, pos, ignore_case)
        {
            pos += len;
            has_suffix2 = true;
            continue;
        }
        if !has_suffix1 && let Some(len) = match_udl_token(&rules.suffix1, chars, pos, ignore_case)
        {
            pos += len;
            has_suffix1 = true;
            continue;
        }
        if (has_digit || has_prefix || has_range || has_extras2)
            && let Some(len) = match_udl_token(&rules.extras2, chars, pos, ignore_case)
        {
            pos += len;
            continue;
        }
        if !has_exp && matches!(c, 'e' | 'E') && has_digit {
            let mut next = pos + 1;
            if chars.get(next).is_some_and(|c| matches!(c, '+' | '-')) {
                next += 1;
            }
            if chars.get(next).is_some_and(|c| c.is_ascii_digit()) {
                pos = next;
                has_exp = true;
                continue;
            }
        }
        break;
    }
    if payload && pos > start && (has_digit || has_prefix) {
        Some(pos)
    } else {
        None
    }
}

pub(in crate::lexer) fn scan_number(chars: &[char], i: usize) -> usize {
    let n = chars.len();
    let mut j = i;
    let radix = |c: char| matches!(c, 'x' | 'X' | 'b' | 'B' | 'o' | 'O');
    if chars[j] == '0' && j + 1 < n && radix(chars[j + 1]) {
        j += 2;
        while j < n
            && (chars[j].is_ascii_alphanumeric() || chars[j] == '_' || is_digit_sep(chars, j))
        {
            j += 1;
        }
        return scan_udl_suffix(chars, j);
    }
    while j < n && is_num_digit(chars, j) {
        j += 1;
    }
    // Underscore digit separators (`1_000`). Stop if followed by a letter
    // (potential UDL suffix like `42_km`).
    while j < n && chars[j] == '_' && chars.get(j + 1).is_some_and(|c| c.is_ascii_digit()) {
        j += 1;
        while j < n && is_num_digit(chars, j) {
            j += 1;
        }
    }
    if j < n && chars[j] == '.' && !(j + 1 < n && chars[j + 1] == '.') {
        j += 1;
        while j < n && is_num_digit(chars, j) {
            j += 1;
        }
        // Underscore after decimal fraction.
        while j < n && chars[j] == '_' && chars.get(j + 1).is_some_and(|c| c.is_ascii_digit()) {
            j += 1;
            while j < n && is_num_digit(chars, j) {
                j += 1;
            }
        }
    }
    if j < n && (chars[j] == 'e' || chars[j] == 'E') {
        let mut k = j + 1;
        if k < n && (chars[k] == '+' || chars[k] == '-') {
            k += 1;
        }
        if k < n && chars[k].is_ascii_digit() {
            j = k;
            while j < n && is_num_digit(chars, j) {
                j += 1;
            }
        }
    }
    while j < n
        && matches!(
            chars[j],
            'f' | 'F' | 'l' | 'L' | 'u' | 'U' | 'd' | 'D' | 'i' | 'I' | 'z' | 'Z' | '0'..='9'
        )
    {
        j += 1;
    }
    scan_udl_suffix(chars, j)
}

/// Extend `j` over a C++ user-defined literal suffix (`_km`, `_s`, …) if one
/// starts there.
pub(in crate::lexer) fn scan_udl_suffix(chars: &[char], j: usize) -> usize {
    let n = chars.len();
    if chars.get(j) != Some(&'_') || !chars.get(j + 1).is_some_and(|c| is_ident_continue(*c)) {
        return j;
    }
    let mut k = j + 1;
    while k < n && is_ident_continue(chars[k]) {
        k += 1;
    }
    k
}

/// Scan a `/…/flags` regular-expression literal. Returns the end index, or
/// `None` when the line ends before the closing `/`.
pub(in crate::lexer) fn scan_regex(chars: &[char], i: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = i + 1;
    let mut in_class = false;
    let mut escaped = false;
    while j < n {
        let c = chars[j];
        if escaped {
            escaped = false;
            j += 1;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '[' => in_class = true,
            ']' => in_class = false,
            '/' if !in_class => {
                j += 1;
                while j < n && chars[j].is_ascii_alphabetic() {
                    j += 1;
                }
                return Some(j);
            }
            '\n' | '\r' => return None,
            _ => {}
        }
        j += 1;
    }
    None
}

/// Keywords that are themselves values (`true`, `null`, …); other keywords are
/// followed by an expression, so a `/` after them is not division.
pub(in crate::lexer) fn is_value_keyword(word: &str) -> bool {
    matches!(
        word,
        "true" | "false" | "null" | "undefined" | "this" | "super" | "NaN" | "Infinity"
    )
}

/// Python string prefixes (`r`, `u`, `b`, `f` and the valid two-letter
/// combinations, case-insensitive).
pub(in crate::lexer) fn python_string_kind(quote: char, triple: bool, f_prefix: bool) -> TokenKind {
    let double = quote == '"';
    match (triple, f_prefix, double) {
        (true, true, true) => TokenKind::FTripleDouble,
        (true, true, false) => TokenKind::FTripleSingle,
        (true, false, true) => TokenKind::TripleDouble,
        (true, false, false) => TokenKind::TripleSingle,
        (false, true, true) => TokenKind::FStringDouble,
        (false, true, false) => TokenKind::FStringSingle,
        (false, false, true) => TokenKind::String,
        (false, false, false) => TokenKind::Char,
    }
}

pub(in crate::lexer) fn is_py_string_prefix(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "r" | "u" | "b" | "f" | "rb" | "br" | "fr" | "rf"
    )
}

/// Whether `c` can begin a PEP 614 decorator expression.
pub(in crate::lexer) fn is_decorator_expression_start(c: char) -> bool {
    is_ident_start(c)
        || c.is_ascii_digit()
        || matches!(
            c,
            '(' | '[' | '{' | '\'' | '"' | '.' | '-' | '+' | '~' | '*'
        )
}

/// Whether the `$` at `i` is escaped by an odd number of backslashes.
pub(in crate::lexer) fn preceded_by_odd_backslashes(chars: &[char], i: usize) -> bool {
    let mut count = 0usize;
    let mut k = i;
    while k > 0 && chars[k - 1] == '\\' {
        count += 1;
        k -= 1;
    }
    count % 2 == 1
}

/// Scan a nested block comment body from `start` with `depth` open levels.
/// Returns `(end_after_close, remaining_depth)`; `end_after_close` is `None`
/// when the comment is still open at the end of the line.
pub(in crate::lexer) fn scan_nested_comment(
    chars: &[char],
    start: usize,
    open: &str,
    close: &str,
    mut depth: u8,
) -> (Option<usize>, u8) {
    let n = chars.len();
    let mut k = start;
    while k < n {
        if starts_with(chars, k, open) {
            depth = depth.saturating_add(1);
            k += open.chars().count();
        } else if starts_with(chars, k, close) {
            depth -= 1;
            k += close.chars().count();
            if depth == 0 {
                return (Some(k), 0);
            }
        } else {
            k += 1;
        }
    }
    (None, depth)
}

impl Lexer {
    pub(in crate::lexer) fn tokenize_code(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        if self.udl_rules.is_some() {
            return self.tokenize_udl(line, state);
        }
        let chars: Vec<char> = line.chars().collect();
        let n = chars.len();
        let initial_in_string = state.in_string;
        let initial_expansion_frames = state.bash_expansion.frames.clone();
        // When this line continues a bash expansion, arithmetic depth checks
        // start only after the expansion closes on this line.
        let bash_arith_from = if initial_expansion_frames.is_empty() {
            0
        } else {
            let mut frames = initial_expansion_frames.clone();
            let scan = scan_bash_expansion(&chars, 0, &mut frames);
            if scan.closed { scan.end } else { n }
        };
        let mut tokens = Vec::new();
        let mut i = 0;
        // Whether the previous significant token ends a value (so `/` is
        // division, not a regex literal).
        let mut prev_value = false;
        // The next Python identifier after `class` / `def`.
        let mut pending_python_name = state.python_pending_name.take();
        // The next Ruby identifier after `class` / `module` / `def`.
        let mut pending_ruby_name = state.ruby_pending_name.take();
        let python_continued_line =
            self.kind == LexerKind::Python && state.python_backslash_continuation;
        state.python_backslash_continuation = false;
        let mut python_line_comment = false;
        // Whether a heredoc carried over from the previous line still needs
        // its body/terminator line. Set false after an opener on this line so
        // same-line trailing code (`cat <<EOF > out`) is tokenized normally.
        let mut heredoc_at_line_start = state.heredoc.is_active();

        // Every line after a Perl data-section marker is opaque data.
        if self.perl_mode && state.perl_data_section {
            if n > 0 {
                tokens.push(Token::new(0, n, TokenKind::PerlDataSection));
            }
            return (tokens, state);
        }

        // Continue a Ruby `=begin … =end` / Perl POD (`=pod … =cut`) block:
        // every line is a comment until the terminator line.
        if state.in_doc_comment {
            let ends = if self.ruby_doc {
                is_marker_line(&chars, "=end")
            } else {
                is_marker_line(&chars, "=cut")
            };
            if n > 0 {
                tokens.push(Token::new(0, n, TokenKind::Comment));
            }
            if ends {
                state.in_doc_comment = false;
            }
            return (tokens, state);
        }
        // Ruby `=begin` / Perl POD opener at the start of a line.
        if i == 0
            && ((self.ruby_doc && starts_with_word(&chars, 0, "=begin"))
                || (self.perl_pod && is_pod_start(&chars)))
        {
            if n > 0 {
                tokens.push(Token::new(0, n, TokenKind::Comment));
            }
            state.in_doc_comment = true;
            return (tokens, state);
        }
        // Shebang line (`#!/usr/bin/env python`) at the very first line.
        if i == 0 && n >= 2 && chars[0] == '#' && chars[1] == '!' {
            tokens.push(Token::new(0, n, TokenKind::CommentLine));
            return (tokens, state);
        }

        // Perl data section (`__DATA__` / `__END__`) as the first token on a
        // line. Continuation states (string, heredoc, quote-like literal)
        // take precedence so markers inside them are not treated as data.
        if self.perl_mode
            && state.in_string.is_none()
            && !state.heredoc.is_active()
            && state.perl_quote.is_none()
            && let Some(start) = perl_data_section_marker(&chars)
        {
            tokens.push(Token::new(start, n, TokenKind::PerlDataSection));
            state.perl_data_section = true;
            return (tokens, state);
        }

        if let Some(rules) = self.udl_rules.as_deref()
            && n == 0
            && let Some(group) = state.udl_delimiter
        {
            let index = (group as usize).saturating_sub(1);
            if rules
                .delimiters
                .get(index)
                .is_some_and(|rule| rule.close_at_eol)
            {
                state.udl_delimiter = None;
            }
        }

        while i < n {
            if let Some(rules) = self.udl_rules.as_deref() {
                // Continue an active UDL delimiter (may span lines).
                if let Some(group) = state.udl_delimiter {
                    let index = (group as usize).saturating_sub(1);
                    if let Some(rule) = rules.delimiters.get(index) {
                        let (end, closed) =
                            scan_udl_delimiter_rest(&chars, i, rule, self.case_ignored);
                        let end = end.max(i + 1).min(n);
                        tokens.push(Token::new(i, end, TokenKind::Delimiter(group)));
                        i = end;
                        if closed {
                            state.udl_delimiter = None;
                        }
                        continue;
                    }
                    state.udl_delimiter = None;
                }
                // Start a UDL delimiter.
                if let Some((index, len)) =
                    match_udl_delimiter_open(&chars, i, &rules.delimiters, self.case_ignored)
                {
                    let end = (i + len).min(n);
                    tokens.push(Token::new(i, end, TokenKind::Delimiter((index + 1) as u8)));
                    state.udl_delimiter = Some((index + 1) as u8);
                    if end >= n && rules.delimiters[index].close_at_eol {
                        state.udl_delimiter = None;
                    }
                    i = end.max(i + 1);
                    continue;
                }
            }
            // Continue a Lua long string (`[[…]]` / `[==[…]==]`).
            if state.in_long_bracket > 0 {
                let level = state.in_long_bracket;
                match find_long_bracket_close(&chars, i, level) {
                    Some(e) => {
                        tokens.push(Token::new(i, e, TokenKind::String));
                        i = e;
                        state.in_long_bracket = 0;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::String));
                        i = n;
                    }
                }
                continue;
            }
            // Continue a heredoc from a previous line: the whole line is a
            // string until the terminator line. PHP flexible heredocs may
            // continue with code after the terminator on the same line.
            if state.heredoc.is_active() && heredoc_at_line_start {
                if let Some(end) = state.heredoc.terminator_end(&chars) {
                    if end > 0 {
                        let kind = if self.bash_mode {
                            TokenKind::HereDelim
                        } else {
                            TokenKind::String
                        };
                        tokens.push(Token::new(0, end, kind));
                    }
                    if self.bash_mode {
                        if state.bash_expansion.outer == BashExpansionOuter::Heredoc {
                            state.bash_expansion.clear();
                        }
                        if state.bash_backtick_outer == BashBacktickOuter::Heredoc {
                            state.bash_backtick_outer = BashBacktickOuter::None;
                        }
                    }
                    state.heredoc = if self.bash_mode {
                        state.bash_heredoc_queue.pop_next().unwrap_or_default()
                    } else if self.perl_mode {
                        state.perl_heredoc_queue.pop_next().unwrap_or_default()
                    } else {
                        HeredocState::default()
                    };
                    state.php_complex_depth = 0;
                    state.php_complex_quote = None;
                    heredoc_at_line_start = false;
                    i = end;
                    continue;
                }
                if self.bash_mode {
                    if state.heredoc.interpolates() {
                        scan_bash_interpolated(
                            &chars,
                            0,
                            0,
                            n,
                            TokenKind::HereQ,
                            None,
                            BashInterpolatedContext::Heredoc,
                            &mut state,
                            &mut tokens,
                        );
                    } else if n > 0 {
                        tokens.push(Token::new(0, n, TokenKind::HereQ));
                    }
                    return (tokens, state);
                }
                if n > 0 {
                    if self.php_mode && state.heredoc.interpolates() {
                        scan_php_interpolated(&chars, 0, n, None, false, &mut state, &mut tokens);
                    } else if self.perl_mode && state.heredoc.interpolates() {
                        let var_kind = state
                            .heredoc
                            .perl_var_kind()
                            .unwrap_or(TokenKind::PerlVarInHeredocDoubleQuote);
                        emit_perl_interpolated_region(
                            &chars,
                            0,
                            0,
                            n,
                            None,
                            PerlInterpolation {
                                var_kind,
                                literal_kind: TokenKind::String,
                                is_pattern: false,
                            },
                            &mut tokens,
                        );
                    } else {
                        tokens.push(Token::new(0, n, TokenKind::String));
                    }
                }
                return (tokens, state);
            }
            // Continue a multi-line Perl quote-like literal (`q{...}`,
            // `s/.../.../`) from a previous line.
            if self.perl_quote
                && let Some(mut quote) = state.perl_quote.take()
            {
                let base = tokens.len();
                let (end, finished) = emit_perl_quote_like(&chars, 0, 0, &mut quote, &mut tokens);
                if !matches!(quote.operator, PerlQuoteOperator::Single) {
                    merge_adjacent_same_tokens(&mut tokens, base);
                }
                if !finished {
                    state.perl_quote = Some(quote);
                }
                i = end;
                prev_value = true;
                continue;
            }
            // Continue a bash `$(...)` / `${...}` expansion from a previous
            // line. The continuation stays one token of the outer type until
            // the matching delimiter closes or a `#` comment starts; then
            // normal tokenization resumes on the rest of the line.
            if self.bash_mode
                && !state.bash_expansion.is_empty()
                && let Some(kind) = state.bash_expansion.token_kind()
            {
                let (end, closed) = push_bash_expansion_tokens(
                    &chars,
                    i,
                    i,
                    kind,
                    &mut state.bash_expansion.frames,
                    &mut tokens,
                );
                if closed {
                    state.bash_expansion.clear();
                }
                i = end;
                prev_value = true;
                continue;
            }
            // Continue an R backtick-quoted identifier.
            if self.r_mode && state.r_backtick {
                let mut j = 0;
                let mut closed = false;
                while j < n {
                    if chars[j] == '\\' {
                        j = (j + 2).min(n);
                        continue;
                    }
                    if chars[j] == '`' {
                        j += 1;
                        closed = true;
                        break;
                    }
                    j += 1;
                }
                if j > 0 {
                    tokens.push(Token::new(0, j, TokenKind::Backtick));
                }
                if closed {
                    state.r_backtick = false;
                }
                i = j;
                prev_value = true;
                continue;
            }
            // Continue an R raw string.
            if let Some((quote, close, dashes)) = state.r_raw {
                let kind = if quote == '"' {
                    TokenKind::RawStringDouble
                } else {
                    TokenKind::RawStringSingle
                };
                match find_r_raw_close(&chars, 0, quote, close, dashes) {
                    Some(end) => {
                        if end > 0 {
                            tokens.push(Token::new(0, end, kind));
                        }
                        state.r_raw = None;
                        i = end;
                        prev_value = true;
                    }
                    None => {
                        if n > 0 {
                            tokens.push(Token::new(0, n, kind));
                        }
                        i = n;
                    }
                }
                continue;
            }
            // Continue a block comment from a previous line.
            if state.in_block_comment {
                if state.comment_depth > 0 {
                    // Nested block comment (`{- -}` / `/+ +/`).
                    let (open, close) = if self.haskell_comment {
                        ("{-", "-}")
                    } else {
                        ("/+", "+/")
                    };
                    let (closed_at, depth) =
                        scan_nested_comment(&chars, i, open, close, state.comment_depth);
                    match closed_at {
                        Some(e) => {
                            tokens.push(Token::new(i, e, TokenKind::Comment));
                            i = e;
                            state.in_block_comment = false;
                            state.comment_depth = 0;
                        }
                        None => {
                            tokens.push(Token::new(i, n, TokenKind::Comment));
                            i = n;
                            state.comment_depth = depth;
                        }
                    }
                } else {
                    match self
                        .comment_end
                        .as_deref()
                        .and_then(|end| find_seq(&chars, i, end))
                    {
                        Some(pos) => {
                            let e = pos + self.comment_end.as_ref().unwrap().chars().count();
                            tokens.push(Token::new(i, e, TokenKind::Comment));
                            i = e;
                            state.in_block_comment = false;
                        }
                        None => {
                            tokens.push(Token::new(i, n, TokenKind::Comment));
                            i = n;
                        }
                    }
                }
                continue;
            }
            // Continue a multi-line raw string (Rust `r#"…"#` / Swift `#"…"#`).
            if let Some(hashes) = state.raw_hashes {
                match find_raw_close(&chars, 0, hashes, state.raw_triple) {
                    Some(e) => {
                        tokens.push(Token::new(0, e, TokenKind::String));
                        i = e;
                        state.raw_hashes = None;
                        state.raw_triple = false;
                    }
                    None => {
                        tokens.push(Token::new(0, n, TokenKind::String));
                        i = n;
                    }
                }
                continue;
            }
            // Continue a multi-line C# verbatim string.
            if state.in_verbatim {
                let (end, closed) = scan_verbatim_body(&chars, 0);
                tokens.push(Token::new(0, end, TokenKind::String));
                i = end;
                prev_value = true;
                if closed {
                    state.in_verbatim = false;
                }
                continue;
            }
            // Continue a multi-line string.
            if let Some(quote) = state.in_string {
                if self.php_mode && quote == '"' && !state.in_triple {
                    let (end, closed) = scan_php_interpolated(
                        &chars,
                        i,
                        n,
                        Some('"'),
                        false,
                        &mut state,
                        &mut tokens,
                    );
                    i = end;
                    prev_value = true;
                    if closed {
                        state.in_string = None;
                        state.in_triple = false;
                        state.in_f_string = false;
                        state.php_complex_depth = 0;
                        state.php_complex_quote = None;
                    }
                    continue;
                }
                if self.perl_mode && !state.in_triple && matches!(quote, '"' | '`') {
                    let var_kind = if quote == '"' {
                        TokenKind::PerlVarInString
                    } else {
                        TokenKind::PerlVarInBackticks
                    };
                    let (end, closed) = emit_perl_interpolated_region(
                        &chars,
                        0,
                        0,
                        n,
                        Some((None, quote)),
                        PerlInterpolation {
                            var_kind,
                            literal_kind: TokenKind::String,
                            is_pattern: false,
                        },
                        &mut tokens,
                    );
                    i = end;
                    prev_value = true;
                    if closed {
                        state.in_string = None;
                        state.in_triple = false;
                        state.in_f_string = false;
                    }
                    continue;
                }
                if self.bash_mode && quote == '"' && !state.in_triple {
                    let (end, closed) = scan_bash_interpolated(
                        &chars,
                        i,
                        i,
                        n,
                        TokenKind::String,
                        Some('"'),
                        BashInterpolatedContext::DoubleQuotedString,
                        &mut state,
                        &mut tokens,
                    );
                    i = end;
                    prev_value = true;
                    if closed {
                        state.in_string = None;
                        state.in_triple = false;
                        state.in_f_string = false;
                    }
                    continue;
                }
                if self.bash_mode && quote == '`' && !state.in_triple {
                    let scan = scan_bash_backtick(
                        &chars,
                        i,
                        n,
                        &mut state.bash_backtick_quote,
                        &mut state.bash_backtick_ansi_quote,
                    );
                    if let Some(comment_start) = scan.comment_start {
                        push_bash_token(&mut tokens, i, comment_start, TokenKind::Backtick);
                        push_bash_token(&mut tokens, comment_start, n, TokenKind::CommentLine);
                        i = n;
                    } else {
                        push_bash_token(&mut tokens, i, scan.end, TokenKind::Backtick);
                        if scan.closed {
                            state.in_string = None;
                            state.in_triple = false;
                            state.in_f_string = false;
                        }
                        i = scan.end;
                    }
                    prev_value = true;
                    continue;
                }
                let (end, closed) = self.scan_string_body(&chars, i, quote, state.in_triple);
                let kind = if self.kind == LexerKind::Python {
                    python_string_kind(quote, state.in_triple, state.in_f_string)
                } else if quote == '`' && (self.ruby_mode || self.bash_mode) {
                    TokenKind::Backtick
                } else if quote == '\'' && self.ruby_mode {
                    TokenKind::Char
                } else if quote == '`' && self.template_literal {
                    TokenKind::TemplateString
                } else {
                    TokenKind::String
                };
                tokens.push(Token::new(i, end, kind));
                i = end;
                prev_value = true;
                if closed {
                    state.in_string = None;
                    state.in_triple = false;
                    state.in_f_string = false;
                }
                continue;
            }

            let c = chars[i];
            if c == '\n' || c == '\r' {
                i += 1;
                continue;
            }
            let trailing_backslash = c == '\\' && i + 1 == n;
            if pending_python_name.is_some()
                && !c.is_whitespace()
                && !trailing_backslash
                && !is_ident_start(c)
            {
                pending_python_name = None;
            }
            if pending_ruby_name.is_some()
                && !c.is_whitespace()
                && !trailing_backslash
                && !is_ident_start(c)
            {
                pending_ruby_name = None;
            }
            if self.kind == LexerKind::Python
                && c == '@'
                && state.python_paren_depth == 0
                && !python_continued_line
                && chars[..i].iter().all(|ch| ch.is_whitespace())
            {
                let mut start = i + 1;
                while start < n && chars[start].is_whitespace() {
                    start += 1;
                }
                if start < n && is_ident_start(chars[start]) {
                    let mut j = start;
                    let mut valid = true;
                    loop {
                        j += 1;
                        while j < n && is_ident_continue(chars[j]) {
                            j += 1;
                        }
                        if j < n && chars[j] == '.' {
                            j += 1;
                            if j >= n || !is_ident_start(chars[j]) {
                                valid = false;
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                    if valid {
                        tokens.push(Token::new(i, j, TokenKind::Decorator));
                        i = j;
                        prev_value = false;
                        continue;
                    }
                } else if start < n && is_decorator_expression_start(chars[start]) {
                    // PEP 614: decorators may be arbitrary expressions such
                    // as `@(factory())` or `@items[0]`; mark the `@` itself.
                    tokens.push(Token::new(i, i + 1, TokenKind::Decorator));
                    i += 1;
                    prev_value = false;
                    continue;
                }
            }

            // Nested block comments (Haskell `{- -}` / D `/+ +/`).
            let nested_opener = if self.haskell_comment && starts_with(&chars, i, "{-") {
                Some(("{-", "-}"))
            } else if self.d_nested_comment && starts_with(&chars, i, "/+") {
                Some(("/+", "+/"))
            } else {
                None
            };
            if let Some((open, close)) = nested_opener {
                let e = i + open.chars().count();
                let (closed_at, depth) = scan_nested_comment(&chars, e, open, close, 1);
                match closed_at {
                    Some(ee) => {
                        tokens.push(Token::new(i, ee, TokenKind::Comment));
                        i = ee;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::Comment));
                        i = n;
                        state.in_block_comment = true;
                        state.comment_depth = depth;
                    }
                }
                continue;
            }

            // Documentation comment (line form: `///` / `//!` / `##` / `###`).
            if let Some(cl) = &self.comment_line
                && !cl.is_empty()
            {
                let doc_marker = cl.clone() + &cl.chars().last().unwrap().to_string();
                if self.udl_line_comment_allowed(&chars, i) && starts_with(&chars, i, &doc_marker) {
                    tokens.push(Token::new(i, n, TokenKind::CommentDoc));
                    if self.kind == LexerKind::Python {
                        python_line_comment = true;
                    }
                    i = n;
                    continue;
                }
            }
            // Documentation comment (block form: `/** */`).
            if let Some(cs) = &self.comment_start
                && let Some(ce) = &self.comment_end
                && cs == "/*"
                && ce == "*/"
                && starts_with(&chars, i, "/**")
            {
                let e = i + 3;
                match find_seq(&chars, e, "*/") {
                    Some(pos) => {
                        let ee = pos + 2;
                        tokens.push(Token::new(i, ee, TokenKind::CommentDoc));
                        i = ee;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::CommentDoc));
                        i = n;
                    }
                }
                continue;
            }

            // Block comment start (checked before the line comment so a
            // longer opener like Lua's `--[[` wins over `--`).
            if let Some(cs) = &self.comment_start
                && !cs.is_empty()
                && starts_with(&chars, i, cs)
            {
                let e = i + cs.chars().count();
                match self
                    .comment_end
                    .as_deref()
                    .and_then(|end| find_seq(&chars, e, end))
                {
                    Some(pos) => {
                        let ee = pos + self.comment_end.as_ref().unwrap().chars().count();
                        tokens.push(Token::new(i, ee, TokenKind::Comment));
                        i = ee;
                    }
                    None => {
                        tokens.push(Token::new(i, e, TokenKind::Comment));
                        state.in_block_comment = true;
                        i = e;
                    }
                }
                continue;
            }
            // Line comment.
            if let Some(cl) = &self.comment_line
                && !cl.is_empty()
                && self.udl_line_comment_allowed(&chars, i)
                && starts_with(&chars, i, cl)
            {
                tokens.push(Token::new(i, n, TokenKind::CommentLine));
                if self.kind == LexerKind::Python {
                    python_line_comment = true;
                }
                i = n;
                continue;
            }

            // C# verbatim / interpolated strings (`@"…"`, `$"…"`, `$@"…"`).
            if self.csharp_strings && (c == '@' || c == '$') {
                let mut k = i;
                while k < n && (chars[k] == '@' || chars[k] == '$') {
                    k += 1;
                }
                if k < n && chars[k] == '"' {
                    // C# raw string (`"""…"""`), optionally interpolated
                    // (`$"""…"""`): the delimiter is three quotes and it may
                    // span lines.
                    if starts_with(&chars, k, "\"\"\"") {
                        let (end, closed) = self.scan_triple(&chars, k + 3, '"');
                        tokens.push(Token::new(i, end, TokenKind::String));
                        i = end;
                        prev_value = true;
                        if !closed {
                            state.in_string = Some('"');
                            state.in_triple = true;
                            state.in_f_string = false;
                        }
                        continue;
                    }
                    let (end, closed) = scan_verbatim_body(&chars, k + 1);
                    tokens.push(Token::new(i, end, TokenKind::String));
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.in_verbatim = true;
                    }
                    continue;
                }
            }

            // SQL dollar-quoted string (`$$…$$` / `$tag$…$tag$`).
            if self.sql_dollar
                && c == '$'
                && let Some(end) = scan_dollar_quote(&chars, i)
            {
                tokens.push(Token::new(i, end, TokenKind::String));
                i = end;
                prev_value = true;
                continue;
            }

            // Rust lifetime (`'a`, `'static`): a quote followed by an
            // identifier that is not closed by another quote.
            if self.rust_lifetime
                && c == '\''
                && chars.get(i + 1).copied().is_some_and(is_ident_start)
                && chars.get(i + 2) != Some(&'\'')
            {
                let mut j = i + 1;
                while j < n && is_ident_continue(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Lifetime));
                i = j;
                prev_value = true;
                continue;
            }

            // Ruby `%`-literal (`%w[…]`, `%q(…)`, `%r{…}`, `%i[…]`).
            if self.ruby_percent
                && c == '%'
                && i + 2 < n
                && matches!(
                    chars[i + 1],
                    'q' | 'Q' | 'w' | 'W' | 'i' | 'I' | 'r' | 's' | 'x'
                )
                && !chars[i + 2].is_alphanumeric()
                && !chars[i + 2].is_whitespace()
                && let Some(end) = scan_delimited(&chars, i + 3, chars[i + 2])
            {
                let kind = if chars[i + 1] == 'r' {
                    TokenKind::Regex
                } else {
                    TokenKind::String
                };
                tokens.push(Token::new(i, end, kind));
                i = end;
                prev_value = true;
                continue;
            }

            // R numeric literal starting with `.5`.
            if self.r_mode && c == '.' && chars.get(i + 1).is_some_and(|ch| ch.is_ascii_digit()) {
                let j = scan_number(&chars, i);
                tokens.push(Token::new(i, j, TokenKind::Number));
                i = j;
                prev_value = true;
                continue;
            }
            // R backtick-quoted identifiers.
            if self.r_mode && c == '`' {
                let mut j = i + 1;
                let mut closed = false;
                while j < n {
                    if chars[j] == '\\' {
                        j = (j + 2).min(n);
                        continue;
                    }
                    if chars[j] == '`' {
                        j += 1;
                        closed = true;
                        break;
                    }
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Backtick));
                if !closed {
                    state.r_backtick = true;
                }
                i = j;
                prev_value = true;
                continue;
            }

            // Ruby globals, instance/class variables, and symbols.
            if self.ruby_mode {
                if c == '@' {
                    let double = chars.get(i + 1) == Some(&'@');
                    let start = i + if double { 2 } else { 1 };
                    if chars.get(start).is_some_and(|ch| is_ident_start(*ch)) {
                        let mut j = start + 1;
                        while j < n && is_ident_continue(chars[j]) {
                            j += 1;
                        }
                        let kind = if double {
                            TokenKind::ClassVar
                        } else {
                            TokenKind::InstanceVar
                        };
                        tokens.push(Token::new(i, j, kind));
                        i = j;
                        prev_value = true;
                        continue;
                    }
                }
                if c == '$' {
                    let next = chars.get(i + 1).copied();
                    if next.is_some_and(|ch| is_ident_start(ch) || ch.is_ascii_digit()) {
                        let mut j = i + 2;
                        while j < n && is_ident_continue(chars[j]) {
                            j += 1;
                        }
                        tokens.push(Token::new(i, j, TokenKind::Global));
                        i = j;
                        prev_value = true;
                        continue;
                    }
                    if let Some(ch) = next {
                        if ch == '-' && chars.get(i + 2).is_some_and(|ch| is_ident_continue(*ch)) {
                            tokens.push(Token::new(i, i + 3, TokenKind::Global));
                            i += 3;
                            prev_value = true;
                            continue;
                        }
                        if matches!(
                            ch,
                            '~' | '*'
                                | '$'
                                | '?'
                                | '!'
                                | '@'
                                | '/'
                                | '\\'
                                | ';'
                                | ','
                                | '.'
                                | '='
                                | ':'
                                | '<'
                                | '>'
                                | '"'
                                | '&'
                                | '`'
                                | '\''
                                | '+'
                                | '_'
                        ) {
                            tokens.push(Token::new(i, i + 2, TokenKind::Global));
                            i += 2;
                            prev_value = true;
                            continue;
                        }
                    }
                }
                if c == ':' && chars.get(i + 1) != Some(&':') {
                    let next = chars.get(i + 1).copied();
                    if let Some(ch) = next {
                        if is_ident_start(ch) {
                            let mut j = i + 2;
                            while j < n && is_ident_continue(chars[j]) {
                                j += 1;
                            }
                            if matches!(chars.get(j), Some('?') | Some('!')) {
                                j += 1;
                            }
                            tokens.push(Token::new(i, j, TokenKind::Symbol));
                            i = j;
                            prev_value = true;
                            continue;
                        }
                        if matches!(ch, '@' | '$') {
                            let mut start = i + 2;
                            if ch == '@' && chars.get(start) == Some(&'@') {
                                start += 1;
                            }
                            if chars.get(start).is_some_and(|ch| is_ident_start(*ch)) {
                                let mut j = start + 1;
                                while j < n && is_ident_continue(chars[j]) {
                                    j += 1;
                                }
                                tokens.push(Token::new(i, j, TokenKind::Symbol));
                                i = j;
                                prev_value = true;
                                continue;
                            }
                        }
                    }
                }
            }

            // Perl sigil variables (`$scalar`, `@array`, `%hash`, `*glob`).
            if self.perl_mode
                && let Some((end, kind)) = scan_perl_variable(&chars, i, prev_value)
            {
                tokens.push(Token::new(i, end, kind));
                i = end;
                prev_value = true;
                continue;
            }

            // Strings / chars / template literals.
            let is_template =
                c == '`' && (self.slash_regex || self.backtick_raw || self.kind == LexerKind::Hash);
            if c == '"' || c == '\'' || is_template {
                if self.perl_mode && matches!(c, '"' | '`') {
                    let var_kind = if c == '"' {
                        TokenKind::PerlVarInString
                    } else {
                        TokenKind::PerlVarInBackticks
                    };
                    let (end, closed) = emit_perl_interpolated_region(
                        &chars,
                        i,
                        i + 1,
                        n,
                        Some((None, c)),
                        PerlInterpolation {
                            var_kind,
                            literal_kind: TokenKind::String,
                            is_pattern: false,
                        },
                        &mut tokens,
                    );
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.in_string = Some(c);
                        state.in_triple = false;
                        state.in_f_string = false;
                    }
                    continue;
                }
                if self.php_mode && c == '"' {
                    let (end, closed) = scan_php_interpolated(
                        &chars,
                        i,
                        n,
                        Some('"'),
                        true,
                        &mut state,
                        &mut tokens,
                    );
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.in_string = Some('"');
                        state.in_triple = false;
                        state.in_f_string = false;
                    } else {
                        state.php_complex_depth = 0;
                        state.php_complex_quote = None;
                    }
                    continue;
                }
                if self.bash_mode && c == '"' {
                    let (end, closed) = scan_bash_interpolated(
                        &chars,
                        i,
                        i + 1,
                        n,
                        TokenKind::String,
                        Some('"'),
                        BashInterpolatedContext::DoubleQuotedString,
                        &mut state,
                        &mut tokens,
                    );
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.in_string = Some('"');
                        state.in_triple = false;
                        state.in_f_string = false;
                    }
                    continue;
                }
                if self.bash_mode && c == '`' {
                    let scan = scan_bash_backtick(
                        &chars,
                        i + 1,
                        n,
                        &mut state.bash_backtick_quote,
                        &mut state.bash_backtick_ansi_quote,
                    );
                    if let Some(comment_start) = scan.comment_start {
                        push_bash_token(&mut tokens, i, comment_start, TokenKind::Backtick);
                        push_bash_token(&mut tokens, comment_start, n, TokenKind::CommentLine);
                        state.in_string = Some('`');
                        state.in_triple = false;
                        state.in_f_string = false;
                        i = n;
                    } else {
                        tokens.push(Token::new(i, scan.end, TokenKind::Backtick));
                        i = scan.end;
                        if !scan.closed {
                            state.in_string = Some('`');
                            state.in_triple = false;
                            state.in_f_string = false;
                        }
                    }
                    prev_value = true;
                    continue;
                }
                if self.triple_quote && starts_with(&chars, i, &c.to_string().repeat(3)) {
                    let e = i + 3;
                    let (end, closed) = self.scan_triple(&chars, e, c);
                    let kind = if self.kind == LexerKind::Python {
                        python_string_kind(c, true, false)
                    } else {
                        TokenKind::String
                    };
                    tokens.push(Token::new(i, end, kind));
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.in_string = Some(c);
                        state.in_triple = true;
                        state.in_f_string = false;
                    }
                    continue;
                }
                let (end, closed) = self.scan_string(&chars, i, c, false);
                let kind = if c == '`' && (self.ruby_mode || self.bash_mode) {
                    TokenKind::Backtick
                } else if is_template && self.template_literal {
                    TokenKind::TemplateString
                } else if c == '\'' && self.ruby_mode {
                    TokenKind::Char
                } else if self.kind == LexerKind::Python {
                    if c == '\'' {
                        TokenKind::Char
                    } else {
                        TokenKind::String
                    }
                } else if c == '\'' && self.kind == LexerKind::CLike {
                    TokenKind::Char
                } else {
                    TokenKind::String
                };
                // C++ user-defined literal suffix (`"hello"_s`).
                let end = if kind == TokenKind::String && self.kind == LexerKind::CLike && closed {
                    scan_udl_suffix(&chars, end)
                } else {
                    end
                };
                tokens.push(Token::new(i, end, kind));
                i = end;
                prev_value = true;
                if !closed {
                    state.in_string = Some(c);
                    state.in_triple = false;
                    state.in_f_string = false;
                }
                continue;
            }

            // Numbers (decimal / hex / binary / octal, exponents, suffixes).
            if let Some(rules) = self.udl_rules.as_deref()
                && rules.numbers.is_configured()
                && let Some(j) = scan_udl_number(&chars, i, &rules.numbers, self.case_ignored)
            {
                tokens.push(Token::new(i, j, TokenKind::Number));
                i = j;
                prev_value = true;
                continue;
            }
            if c.is_ascii_digit() {
                let j = scan_number(&chars, i);
                tokens.push(Token::new(i, j, TokenKind::Number));
                i = j;
                prev_value = true;
                continue;
            }

            // Identifiers and keywords.
            let dot_ident_start = self.r_mode
                && c == '.'
                && chars
                    .get(i + 1)
                    .is_some_and(|ch| is_ident_start(*ch) || *ch == '.');
            if is_ident_start(c) || dot_ident_start {
                if let Some(rules) = self.udl_rules.as_deref()
                    && !rules.multipart_keywords.is_empty()
                    && let Some((end, kind)) = match_udl_multipart_keyword(
                        &chars,
                        i,
                        rules,
                        self.case_ignored,
                        super::UDL_ALL_KEYWORDS_MASK,
                    )
                {
                    tokens.push(Token::new(i, end, kind));
                    prev_value = false;
                    i = end;
                    continue;
                }
                // A Perl quote-like operator followed directly by a delimiter
                // must stop before the legacy `'` package separator (e.g.
                // `q'foo'` is the q operator, not package `q::foo`).
                let perl_quote_operator_end = if self.perl_quote {
                    ["qq", "qw", "qr", "qx", "tr", "q", "m", "s", "y"]
                        .iter()
                        .find_map(|op| {
                            let end = i + op.len();
                            if end < n
                                && chars[i..end].iter().copied().eq(op.chars())
                                && !chars[end].is_alphanumeric()
                                && !chars[end].is_whitespace()
                            {
                                Some(end)
                            } else {
                                None
                            }
                        })
                } else {
                    None
                };
                let mut j = if let Some(end) = perl_quote_operator_end {
                    end
                } else if self.perl_mode {
                    scan_perl_qualified_identifier(&chars, i).unwrap_or(i + 1)
                } else {
                    let mut j = i + 1;
                    while j < n && (is_ident_continue(chars[j]) || (self.r_mode && chars[j] == '.'))
                    {
                        j += 1;
                    }
                    j
                };
                let mut word: String = chars[i..j].iter().collect();
                // Rust raw identifier (`r#foo`): consume as one identifier so
                // the `#` is not misread as a preprocessor directive.
                let mut rust_raw_ident = false;
                if self.rust_macro
                    && word == "r"
                    && chars.get(j) == Some(&'#')
                    && chars.get(j + 1).is_some_and(|ch| is_ident_start(*ch))
                {
                    let mut k = j + 2;
                    while k < n && is_ident_continue(chars[k]) {
                        k += 1;
                    }
                    j = k;
                    word = chars[i..j].iter().collect();
                    rust_raw_ident = true;
                }
                // R raw string literal (`r"(...)"`, `R'--[...]--'`).
                if self.r_mode
                    && matches!(word.as_str(), "r" | "R")
                    && j < n
                    && matches!(chars[j], '"' | '\'')
                    && let Some((close, dashes, content_start)) = scan_r_raw_opener(&chars, j)
                {
                    let quote = chars[j];
                    let kind = if quote == '"' {
                        TokenKind::RawStringDouble
                    } else {
                        TokenKind::RawStringSingle
                    };
                    match find_r_raw_close(&chars, content_start, quote, close, dashes) {
                        Some(end) => {
                            tokens.push(Token::new(i, end, kind));
                            i = end;
                            prev_value = true;
                        }
                        None => {
                            tokens.push(Token::new(i, n, kind));
                            state.r_raw = Some((quote, close, dashes));
                            i = n;
                            prev_value = true;
                        }
                    }
                    continue;
                }
                // C++ raw string literal `R"delim(… )delim"`.
                if self.cpp_raw_string
                    && word == "R"
                    && j < n
                    && chars[j] == '"'
                    && let Some(end) = scan_cpp_raw(&chars, j)
                {
                    tokens.push(Token::new(i, end, TokenKind::String));
                    i = end;
                    prev_value = true;
                    continue;
                }
                // Perl quote-like literals (`q{…}`, `qq{…}`, `qw{…}`,
                // `qr{…}`, `qx{…}`, `m{…}`, and two-part `s///`, `tr///`,
                // `y///`). Literals left open at end of line carry state to
                // the next line.
                if self.perl_quote
                    && matches!(
                        word.as_str(),
                        "q" | "qq" | "qw" | "qr" | "qx" | "m" | "s" | "tr" | "y"
                    )
                    && j < n
                    && !chars[j].is_alphanumeric()
                    && !chars[j].is_whitespace()
                {
                    let operator = match word.as_str() {
                        "s" => PerlQuoteOperator::Substitution,
                        "tr" | "y" => PerlQuoteOperator::Transliteration,
                        _ => PerlQuoteOperator::Single,
                    };
                    let open = chars[j];
                    let literal_kind = if matches!(word.as_str(), "qr" | "m") {
                        TokenKind::Regex
                    } else {
                        TokenKind::String
                    };
                    let (var_kind, is_pattern) = match word.as_str() {
                        "s" => (
                            (open != '\'').then_some(TokenKind::PerlVarInRegexSubstitution),
                            true,
                        ),
                        "tr" | "y" => (None, false),
                        "qq" => (Some(TokenKind::PerlVarInStringQq), false),
                        "qx" if open != '\'' => (Some(TokenKind::PerlVarInStringQx), false),
                        "qr" if open != '\'' => (Some(TokenKind::PerlVarInStringQr), true),
                        "m" if open != '\'' => (Some(TokenKind::PerlVarInRegex), true),
                        _ => (None, false),
                    };
                    let (open_nest, close) = perl_delimiter_pair(open);
                    let mut quote = PerlQuoteState {
                        operator,
                        phase: PerlQuotePhase::Body,
                        part: PerlQuotePart::First,
                        open,
                        open_nest,
                        close,
                        depth: 1,
                        literal_kind,
                        var_kind,
                        is_pattern,
                    };
                    let base = tokens.len();
                    let (end, finished) =
                        emit_perl_quote_like(&chars, i, j + 1, &mut quote, &mut tokens);
                    if !matches!(operator, PerlQuoteOperator::Single) {
                        merge_adjacent_same_tokens(&mut tokens, base);
                    }
                    if !finished {
                        state.perl_quote = Some(quote);
                    }
                    i = end;
                    prev_value = true;
                    continue;
                }
                // Rust raw strings (`r"…"`, `r#"…"#`, `br#"…"#`).
                if self.rust_raw_string
                    && matches!(word.as_str(), "r" | "br")
                    && let Some((end, closed, hashes)) = scan_rust_raw(&chars, j)
                {
                    tokens.push(Token::new(i, end, TokenKind::String));
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.raw_hashes = Some(hashes);
                        state.raw_triple = false;
                    }
                    continue;
                }
                // D token strings (`q"(…)"`, `q"[…]")`).
                if self.d_token_string
                    && word == "q"
                    && chars.get(j) == Some(&'"')
                    && let Some(end) = scan_d_token_string(&chars, j + 1)
                {
                    tokens.push(Token::new(i, end, TokenKind::String));
                    i = end;
                    prev_value = true;
                    continue;
                }
                // Rust macro names (`println!`, `vec!`, `macro_rules!`):
                // matching LexRust, an identifier immediately followed by
                // `!` is a macro (including the `!`). `!=` is an operator.
                if self.rust_macro
                    && !rust_raw_ident
                    && chars.get(j) == Some(&'!')
                    && chars.get(j + 1) != Some(&'=')
                {
                    let end = j + 1;
                    tokens.push(Token::new(i, end, TokenKind::Macro));
                    prev_value = true;
                    i = end;
                    continue;
                }
                // Python string prefixes (`f"…"`, `r'…'`, `b"…"`, `rb"…"`).
                if self.kind == LexerKind::Python
                    && j < n
                    && (chars[j] == '"' || chars[j] == '\'')
                    && is_py_string_prefix(&word)
                {
                    let q = chars[j];
                    let triple = starts_with(&chars, j, &q.to_string().repeat(3));
                    let is_f = word.to_ascii_lowercase().contains('f');
                    let (end, closed) = self.scan_string(&chars, j, q, triple);
                    tokens.push(Token::new(i, end, python_string_kind(q, triple, is_f)));
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.in_string = Some(q);
                        state.in_triple = triple;
                        state.in_f_string = is_f;
                    }
                    continue;
                }
                let ruby_after_dot = self.ruby_mode && ruby_follows_dot(&chars, i);
                let pending = if self.kind == LexerKind::Python {
                    pending_python_name.take()
                } else if self.ruby_mode {
                    // `def self.foo` / `def obj.foo`: the receiver is not the
                    // method name being defined.
                    if pending_ruby_name == Some(TokenKind::DefName)
                        && (chars.get(j) == Some(&'.')
                            || (chars.get(j) == Some(&':') && chars.get(j + 1) == Some(&':')))
                    {
                        pending_ruby_name = None;
                        None
                    } else {
                        pending_ruby_name.take()
                    }
                } else {
                    None
                };
                let kind = if let Some(kind) = pending {
                    kind
                } else if ruby_after_dot {
                    TokenKind::Default
                } else {
                    let lookup = if self.case_ignored {
                        word.to_ascii_lowercase()
                    } else {
                        word.clone()
                    };
                    if self.keywords.contains(&lookup) {
                        TokenKind::Keyword
                    } else if self.keywords2.contains(&lookup) {
                        TokenKind::Keyword2
                    } else if self.types.contains(&lookup) {
                        TokenKind::Type
                    } else if self.types2.contains(&lookup) {
                        TokenKind::Type2
                    } else if self.types3.contains(&lookup) {
                        TokenKind::Type3
                    } else if self.types4.contains(&lookup) {
                        TokenKind::Type4
                    } else if self.types5.contains(&lookup) {
                        TokenKind::Type5
                    } else if self.types6.contains(&lookup) {
                        TokenKind::Type6
                    } else if self.types7.contains(&lookup) {
                        TokenKind::Type7
                    } else if self.types8.contains(&lookup) {
                        TokenKind::Type8
                    } else if let Some(index) =
                        self.substyles.iter().position(|set| set.contains(&lookup))
                    {
                        TokenKind::Substyle(index as u8 + 1)
                    } else if self.r_mode && is_r_dot_identifier(&word) {
                        TokenKind::Keyword
                    } else if word.starts_with('#') || self.preprocessor.contains(&word) {
                        TokenKind::Preprocessor
                    } else {
                        TokenKind::Default
                    }
                };
                let kind = if kind == TokenKind::Default {
                    self.udl_prefix_keyword_kind(&word).unwrap_or(kind)
                } else {
                    kind
                };
                if self.kind == LexerKind::Python && kind == TokenKind::Keyword {
                    pending_python_name = match word.as_str() {
                        "class" => Some(TokenKind::ClassName),
                        "def" => Some(TokenKind::DefName),
                        _ => pending_python_name,
                    };
                }
                if self.ruby_mode && kind == TokenKind::Keyword {
                    pending_ruby_name = match word.as_str() {
                        "class" => Some(TokenKind::ClassName),
                        "module" => Some(TokenKind::ModuleName),
                        "def" => Some(TokenKind::DefName),
                        _ => pending_ruby_name,
                    };
                }
                prev_value = match kind {
                    TokenKind::Keyword | TokenKind::Keyword2 => is_value_keyword(&word),
                    TokenKind::Preprocessor => false,
                    _ => true,
                };
                if kind != TokenKind::Default {
                    tokens.push(Token::new(i, j, kind));
                }
                i = j;
                continue;
            }

            // Swift raw strings (`#"…"#`, `#"""…"""#`).
            if self.swift_raw
                && c == '#'
                && let Some((end, closed, hashes, triple)) = scan_swift_raw(&chars, i)
            {
                tokens.push(Token::new(i, end, TokenKind::String));
                i = end;
                prev_value = true;
                if !closed {
                    state.raw_hashes = Some(hashes);
                    state.raw_triple = triple;
                }
                continue;
            }

            // Preprocessor directives (`#include`, …) for C-like languages.
            if c == '#' && self.kind == LexerKind::CLike {
                if self.php_mode {
                    // PHP 8 attributes use `#[...]`; other `#` starts a line
                    // comment.
                    if chars.get(i + 1) == Some(&'[') {
                        tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                        prev_value = false;
                        i += 1;
                        continue;
                    }
                    tokens.push(Token::new(i, n, TokenKind::CommentLine));
                    i = n;
                    continue;
                }
                let mut j = i + 1;
                while j < n && chars[j].is_alphabetic() {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Preprocessor));
                let directive: String = chars[i + 1..j].iter().collect();
                prev_value = false;
                i = j;
                // Header name in `#include <…>` / `#include "…"`.
                if directive == "include" || directive == "include_next" {
                    let mut k = j;
                    while k < n && chars[k] == ' ' {
                        k += 1;
                    }
                    if k < n && chars[k] == '<' {
                        let mut e = k + 1;
                        while e < n && chars[e] != '>' {
                            e += 1;
                        }
                        if e < n {
                            e += 1;
                        }
                        tokens.push(Token::new(k, e, TokenKind::Preprocessor));
                        i = e;
                    } else if k < n && chars[k] == '"' {
                        let (e, _) = self.scan_string(&chars, k, '"', false);
                        tokens.push(Token::new(k, e, TokenKind::Preprocessor));
                        i = e;
                    }
                }
                continue;
            }

            // Regular-expression literal (`/…/flags`) for JavaScript / TypeScript.
            if self.slash_regex
                && c == '/'
                && !prev_value
                && let Some(end) = scan_regex(&chars, i)
            {
                if self.perl_mode {
                    emit_perl_regex_tokens(
                        &chars,
                        i,
                        end,
                        TokenKind::PerlVarInRegex,
                        TokenKind::Regex,
                        &mut tokens,
                    );
                } else {
                    tokens.push(Token::new(i, end, TokenKind::Regex));
                }
                i = end;
                prev_value = true;
                continue;
            }

            // Lua long string / long bracket (`[[…]]`, `[==[…]==]`).
            if self.lua_long
                && c == '['
                && let Some((level, body_start)) = scan_long_bracket_open(&chars, i)
            {
                match find_long_bracket_close(&chars, body_start, level) {
                    Some(e) => {
                        tokens.push(Token::new(i, e, TokenKind::String));
                        i = e;
                        prev_value = true;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::String));
                        state.in_long_bracket = level;
                        i = n;
                    }
                }
                continue;
            }

            // Heredoc opener (`<<EOF`, `<<-EOF`, `<<'EOF'`, PHP `<<<EOT`).
            // Bash `<<<` is a here-string and `<<` inside `$((...))` / `((...))`
            // is a shift operator, not a heredoc opener.
            let heredoc_ok = (self.heredoc
                && chars.get(i + 1) == Some(&'<')
                && !(self.bash_mode
                    && (chars.get(i + 2) == Some(&'<')
                        || bash_arithmetic_depth_after_offset(
                            state.bash_arith_depth,
                            initial_in_string,
                            &chars,
                            bash_arith_from,
                            i,
                        ) > 0)))
                || (self.php_heredoc && starts_with(&chars, i, "<<<"));
            if heredoc_ok
                && c == '<'
                && let Some((term, dash, end, quote, quoted)) =
                    scan_heredoc(&chars, i, self.bash_mode)
                && let Some(heredoc) = HeredocState::new(
                    &term,
                    dash,
                    self.php_heredoc,
                    if self.bash_mode {
                        !quoted
                    } else if self.perl_mode {
                        quote != Some('\'')
                    } else {
                        self.php_heredoc && quote != Some('\'')
                    },
                )
            {
                let heredoc = if self.perl_mode && heredoc.interpolates() {
                    let var_kind = if quote == Some('`') {
                        TokenKind::PerlVarInHeredocBacktick
                    } else {
                        TokenKind::PerlVarInHeredocDoubleQuote
                    };
                    heredoc.with_perl_var_kind(var_kind)
                } else {
                    heredoc
                };
                // Upstream LexBash styles the whole opener (including quoted
                // delimiters such as `<<'EOF'` / `<<"EOF"`) as HERE DELIM.
                let kind = if self.bash_mode {
                    TokenKind::HereDelim
                } else {
                    TokenKind::Operator
                };
                tokens.push(Token::new(i, end, kind));
                if self.bash_mode && state.heredoc.is_active() {
                    state.bash_heredoc_queue.push(heredoc);
                } else if self.perl_mode && state.heredoc.is_active() {
                    state.perl_heredoc_queue.push(heredoc);
                } else {
                    state.heredoc = heredoc;
                }
                prev_value = false;
                i = end;
                continue;
            }

            // In bash, handle a backslash separately so `\$` / `\\$`
            // parity is preserved instead of consuming `$` into an operator
            // run.
            if self.bash_mode && c == '\\' {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                prev_value = false;
                continue;
            }

            // Bash parameter expansions and `$`-prefixed constructs.
            if self.bash_mode && c == '$' {
                if preceded_by_odd_backslashes(&chars, i) {
                    tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    i += 1;
                    prev_value = false;
                    continue;
                }
                let next = chars.get(i + 1).copied();
                if next == Some('{') {
                    let mut frames = vec![BashExpansionFrame {
                        kind: BashExpansionKind::BraceParameter,
                        depth: 1,
                        quote: None,
                        ansi_quote: false,
                        backtick_quote: None,
                    }];
                    let (end, closed) = push_bash_expansion_tokens(
                        &chars,
                        i,
                        i + 2,
                        TokenKind::Param,
                        &mut frames,
                        &mut tokens,
                    );
                    if closed {
                        state.bash_expansion.clear();
                    } else {
                        state.bash_expansion.frames = frames;
                        state.bash_expansion.outer = BashExpansionOuter::TopLevel;
                    }
                    i = end;
                    prev_value = true;
                    continue;
                }
                // `$((...))` is arithmetic; `$(...)` is command substitution
                // (styled as BACKTICKS by upstream LexBash).
                if next == Some('(') && chars.get(i + 2) != Some(&'(') {
                    let mut frames = vec![BashExpansionFrame {
                        kind: BashExpansionKind::CommandSubstitution,
                        depth: 1,
                        quote: None,
                        ansi_quote: false,
                        backtick_quote: None,
                    }];
                    let (end, closed) = push_bash_expansion_tokens(
                        &chars,
                        i,
                        i + 2,
                        TokenKind::Backtick,
                        &mut frames,
                        &mut tokens,
                    );
                    if closed {
                        state.bash_expansion.clear();
                    } else {
                        state.bash_expansion.frames = frames;
                        state.bash_expansion.outer = BashExpansionOuter::TopLevel;
                    }
                    i = end;
                    prev_value = true;
                    continue;
                }
                if matches!(next, Some('\'') | Some('"')) {
                    let quote = next.unwrap();
                    let (end, closed) = self.scan_string(&chars, i + 1, quote, false);
                    tokens.push(Token::new(i, end, TokenKind::String));
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.in_string = Some(quote);
                        state.in_triple = false;
                        state.in_f_string = false;
                    }
                    continue;
                }
                if let Some(j) = bash_scalar_end(&chars, i) {
                    tokens.push(Token::new(i, j, TokenKind::Scalar));
                    i = j;
                    prev_value = true;
                    continue;
                }
                // A standalone `$` is not a parameter expansion.
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                prev_value = false;
                continue;
            }

            // PHP variables (`$name`, `$$name`).
            if self.php_mode && c == '$' {
                let mut ident = i;
                while ident < n && chars[ident] == '$' {
                    ident += 1;
                }
                if ident > i && ident < n && is_ident_start(chars[ident]) {
                    let mut j = ident + 1;
                    while j < n && is_ident_continue(chars[j]) {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Variable));
                    prev_value = true;
                    i = j;
                    continue;
                }
            }

            // R infix operators (`%in%`, `%>%`, ...).
            if self.r_mode && c == '%' {
                if let Some(rel) = chars[i + 1..n].iter().position(|ch| *ch == '%') {
                    let end = i + 1 + rel + 1;
                    tokens.push(Token::new(i, end, TokenKind::Infix));
                    i = end;
                    prev_value = true;
                } else {
                    tokens.push(Token::new(i, n, TokenKind::InfixEol));
                    i = n;
                    prev_value = false;
                }
                continue;
            }

            // Perl: `^D` (0x04) and `^Z` (0x1A) in normal code start the data
            // section (upstream `LexPerl`: `sc.ch == 4 || sc.ch == 26` ->
            // `SCE_PL_DATASECTION`). The control character itself and the rest
            // of the line are data, and the state persists on following lines.
            if self.perl_mode && matches!(c, '\u{04}' | '\u{1a}') {
                tokens.push(Token::new(i, n, TokenKind::PerlDataSection));
                state.perl_data_section = true;
                return (tokens, state);
            }

            // Operators / delimiters.
            if let Some(rules) = self.udl_rules.as_deref()
                && rules.has_operators()
            {
                if let Some(len) = match_udl_token(&rules.operators, &chars, i, self.case_ignored) {
                    let end = (i + len).min(n);
                    tokens.push(Token::new(i, end, TokenKind::Operator));
                    prev_value = matches!(chars[end - 1], ')' | ']');
                    i = end;
                    continue;
                }
                // Operators not listed in Operators1/Operators2 stay default.
                if is_operator(c) {
                    i += 1;
                    prev_value = false;
                    continue;
                }
            }
            if is_operator(c) {
                let mut j = i + 1;
                while j < n && is_operator(chars[j]) {
                    if self.perl_mode && scan_perl_variable(&chars, j, false).is_some() {
                        break;
                    }
                    // Keep a Perl heredoc opener (`(<<A`, `,<<B`) separate from
                    // a preceding operator run so it starts its own token.
                    if self.perl_mode && chars[j] == '<' && chars.get(j + 1) == Some(&'<') {
                        break;
                    }
                    if self.bash_mode && bash_dollar_token_starts_at(&chars, j) {
                        break;
                    }
                    j += 1;
                }
                let last = chars[j - 1];
                if self.kind == LexerKind::Python {
                    for ch in &chars[i..j] {
                        match ch {
                            '(' | '[' | '{' => {
                                state.python_paren_depth =
                                    state.python_paren_depth.saturating_add(1);
                            }
                            ')' | ']' | '}' => {
                                state.python_paren_depth =
                                    state.python_paren_depth.saturating_sub(1);
                            }
                            _ => {}
                        }
                    }
                }
                tokens.push(Token::new(i, j, TokenKind::Operator));
                prev_value = last == ')' || last == ']' || (self.perl_mode && last == '}');
                i = j;
                continue;
            }

            i += 1;
        }
        if pending_python_name.is_some() && chars.last() == Some(&'\\') {
            state.python_pending_name = pending_python_name;
        }
        if pending_ruby_name.is_some() && chars.last() == Some(&'\\') {
            state.ruby_pending_name = pending_ruby_name;
        }
        if self.kind == LexerKind::Python
            && chars.last() == Some(&'\\')
            && state.in_string.is_none()
            && !state.in_block_comment
            && !python_line_comment
        {
            state.python_backslash_continuation = true;
        }
        if self.bash_mode {
            state.bash_arith_depth = bash_arithmetic_depth_after_offset(
                state.bash_arith_depth,
                initial_in_string,
                &chars,
                bash_arith_from,
                n,
            );
        }

        (tokens, state)
    }

    /// Continue a multi-line string on a new line starting at `start`
    /// (without skipping an opening quote). Returns `(end, closed)`.
    pub(in crate::lexer) fn scan_string_body(
        &self,
        chars: &[char],
        start: usize,
        quote: char,
        triple: bool,
    ) -> (usize, bool) {
        if triple {
            return self.scan_triple(chars, start, quote);
        }
        let n = chars.len();
        let mut j = start;
        let sql_mode = self.sql_dollar;
        while j < n {
            if chars[j] == '\\' && (!sql_mode || self.sql_backslash_escape) {
                j += 2;
                continue;
            }
            if chars[j] == quote {
                return (j + 1, true);
            }
            j += 1;
        }
        (n, false)
    }

    /// Scan a single-line string starting at `start` (which holds the opening
    /// quote). Returns `(end, closed)`.
    pub(in crate::lexer) fn scan_string(
        &self,
        chars: &[char],
        start: usize,
        quote: char,
        triple: bool,
    ) -> (usize, bool) {
        if triple {
            return self.scan_triple(chars, start + 3, quote);
        }
        let n = chars.len();
        let mut j = start + 1;
        let sql_mode = self.sql_dollar;
        while j < n {
            if chars[j] == '\\' && (!sql_mode || self.sql_backslash_escape) {
                j += 2;
                continue;
            }
            if chars[j] == quote {
                return (j + 1, true);
            }
            j += 1;
        }
        (n, false)
    }

    /// Scan to the closing triple quote (Python).
    pub(in crate::lexer) fn scan_triple(
        &self,
        chars: &[char],
        start: usize,
        quote: char,
    ) -> (usize, bool) {
        let n = chars.len();
        let mut j = start;
        while j + 2 < n {
            if chars[j] == quote && chars[j + 1] == quote && chars[j + 2] == quote {
                return (j + 3, true);
            }
            if chars[j] == '\\' {
                j += 2;
                continue;
            }
            j += 1;
        }
        // Check the final triple at the very end.
        if n >= 3 && chars[n - 3] == quote && chars[n - 2] == quote && chars[n - 1] == quote {
            return (n, true);
        }
        (n, false)
    }
}
