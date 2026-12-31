//! makefile language tokenizer.

use crate::lexer::*;

/// GNU make directives highlighted as `PREPROCESSOR`.
pub(in crate::lexer) const MAKE_DIRECTIVES: &[&str] = &[
    "include", "sinclude", "ifeq", "ifneq", "ifdef", "ifndef", "else", "endif", "define", "endef",
    "export", "unexport", "override", "vpath", "private", "undefine",
];

/// Assignment operators recognized in makefiles, longest match first.
pub(in crate::lexer) const MAKE_ASSIGN_OPS: &[&str] = &[":::=", "::=", ":=", "+=", "?=", "="];

/// Left-hand side and operator found at the first top-level `:` or assignment.
pub(in crate::lexer) struct MakeLhsDelimiter {
    lhs_start: usize,
    lhs_end: usize,
    pos: usize,
    op_end: usize,
    target: bool,
}

/// Number of consecutive backslashes immediately before `i`.
pub(in crate::lexer) fn make_preceding_backslashes(chars: &[char], i: usize) -> usize {
    let mut count = 0;
    let mut j = i;
    while j > 0 && chars[j - 1] == '\\' {
        count += 1;
        j -= 1;
    }
    count
}

/// Whether the `#` at `i` is escaped by an odd number of backslashes.
pub(in crate::lexer) fn make_hash_is_escaped(chars: &[char], i: usize) -> bool {
    make_preceding_backslashes(chars, i) % 2 == 1
}

/// Whether a line ending at `end` has an odd number of trailing backslashes
/// (a make line continuation).
pub(in crate::lexer) fn make_line_continues(chars: &[char], end: usize) -> bool {
    make_preceding_backslashes(chars, end) % 2 == 1
}

/// Recognize a `define` / `endef` directive in a `define` body, allowing an
/// `override` / `export` prefix on `define`. Pushes `PREPROCESSOR` tokens for
/// each directive word and returns `(after, word)`.
pub(in crate::lexer) fn scan_make_define_keyword(
    chars: &[char],
    start: usize,
    end: usize,
    tokens: &mut Vec<Token>,
) -> Option<(usize, &'static str)> {
    let (first_end, first) = make_directive_at(chars, start, end)?;
    if matches!(first, "override" | "export") {
        let mut next = first_end;
        while next < end && chars[next].is_whitespace() {
            next += 1;
        }
        let (next_end, next_word) = make_directive_at(chars, next, end)?;
        if next_word != "define" {
            return None;
        }
        tokens.push(Token::new(start, first_end, TokenKind::Preprocessor));
        tokens.push(Token::new(next, next_end, TokenKind::Preprocessor));
        return Some((next_end, "define"));
    }
    if matches!(first, "define" | "endef") {
        tokens.push(Token::new(start, first_end, TokenKind::Preprocessor));
        return Some((first_end, first));
    }
    None
}

/// Append one physical line to a `define` block body. A line following a
/// trailing-backslash continuation is joined like GNU make (the backslash
/// and surrounding whitespace collapse to a single space); otherwise lines
/// are separated by a newline.
pub(in crate::lexer) fn append_make_define_body(
    frame: &mut MakeDefineFrame,
    text: &str,
    was_continued: bool,
) {
    let body = Arc::make_mut(&mut frame.body);
    if was_continued {
        if body.ends_with('\\') {
            body.pop();
        }
        while body.ends_with(' ') || body.ends_with('\t') {
            body.pop();
        }
        body.push(' ');
        body.push_str(text.trim_start_matches([' ', '\t']));
    } else {
        if !body.is_empty() {
            body.push('\n');
        }
        body.push_str(text);
    }
}

/// Parse the variable name following a `define` directive.
pub(in crate::lexer) fn make_define_name(chars: &[char], start: usize, end: usize) -> String {
    let mut i = start;
    while i < end && chars[i].is_whitespace() {
        i += 1;
    }
    let name_start = i;
    while i < end
        && !chars[i].is_whitespace()
        && !matches!(chars[i], '=' | ':' | '+' | '?' | '!' | '#')
    {
        i += 1;
    }
    chars[name_start..i].iter().collect()
}

/// Extract the trimmed value of a make assignment, stopping at an unescaped
/// `#` comment outside variable references.
pub(in crate::lexer) fn make_assignment_raw_value(
    chars: &[char],
    start: usize,
    end: usize,
) -> String {
    let mut value_end = end;
    let mut j = start;
    while j < end {
        if chars[j] == '$' && j + 1 < end && matches!(chars[j + 1], '(' | '{') {
            let (ref_end, closed) = scan_make_reference(chars, j, end);
            if !closed {
                break;
            }
            j = ref_end;
            continue;
        }
        if chars[j] == '#' && !make_hash_is_escaped(chars, j) {
            value_end = j;
            break;
        }
        j += 1;
    }
    let mut value_start = start;
    while value_start < value_end && chars[value_start].is_whitespace() {
        value_start += 1;
    }
    let mut trimmed_end = value_end;
    while trimmed_end > value_start && chars[trimmed_end - 1].is_whitespace() {
        trimmed_end -= 1;
    }
    chars[value_start..trimmed_end].iter().collect()
}

/// Whether `name` can be tracked as a plain make variable assignment.
pub(in crate::lexer) fn is_make_simple_variable_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|ch| {
            !ch.is_whitespace() && !matches!(ch, '$' | '#' | ':' | '=' | '+' | '?' | '!' | '\\')
        })
}

/// Maximum nesting depth of one make variable expansion.
pub(in crate::lexer) const MAKE_EXPAND_MAX_DEPTH: usize = 8;

/// Maximum number of recursive expansion calls for one variable expansion.
pub(in crate::lexer) const MAKE_EXPAND_MAX_CALLS: usize = 256;

/// Maximum number of bytes emitted across one variable expansion.
pub(in crate::lexer) const MAKE_EXPAND_MAX_BYTES: usize = 64 * 1024;

/// Bounded state shared by all recursive calls of one make variable
/// expansion. It caps recursion depth, total calls and emitted bytes, and
/// tracks the variables currently being expanded to stop cycles.
pub(in crate::lexer) struct MakeExpandContext<'a> {
    variables: &'a BTreeMap<String, String>,
    active: Vec<String>,
    calls: usize,
    bytes: usize,
}

pub(in crate::lexer) fn push_make_expanded_char(
    out: &mut String,
    ch: char,
    ctx: &mut MakeExpandContext<'_>,
) -> bool {
    if ctx.bytes >= MAKE_EXPAND_MAX_BYTES {
        return false;
    }
    ctx.bytes += ch.len_utf8();
    out.push(ch);
    true
}

pub(in crate::lexer) fn push_make_expanded_str(
    out: &mut String,
    text: &str,
    ctx: &mut MakeExpandContext<'_>,
) -> bool {
    for ch in text.chars() {
        if !push_make_expanded_char(out, ch, ctx) {
            return false;
        }
    }
    true
}

/// Expand simple `$(VAR)` / `${VAR}` references using tracked make variable
/// values (including recursively defined variables). Expansion is bounded by
/// [`MAKE_EXPAND_MAX_DEPTH`], [`MAKE_EXPAND_MAX_CALLS`] and
/// [`MAKE_EXPAND_MAX_BYTES`], and active-set cycle detection stops
/// self/mutual references.
pub(in crate::lexer) fn expand_make_value(
    value: &str,
    variables: &BTreeMap<String, String>,
) -> String {
    let mut ctx = MakeExpandContext {
        variables,
        active: Vec::new(),
        calls: 0,
        bytes: 0,
    };
    expand_make_value_inner(value, &mut ctx, 0)
}

pub(in crate::lexer) fn expand_make_value_inner(
    value: &str,
    ctx: &mut MakeExpandContext<'_>,
    depth: usize,
) -> String {
    if depth >= MAKE_EXPAND_MAX_DEPTH || ctx.calls >= MAKE_EXPAND_MAX_CALLS {
        return String::new();
    }
    ctx.calls += 1;
    let chars: Vec<char> = value.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' && i + 1 < chars.len() && matches!(chars[i + 1], '(' | '{') {
            let (ref_end, closed) = scan_make_reference(&chars, i, chars.len());
            if !closed {
                for &ch in &chars[i..] {
                    if !push_make_expanded_char(&mut out, ch, ctx) {
                        return out;
                    }
                }
                break;
            }
            let inner: String = chars[i + 2..ref_end - 1].iter().collect();
            let expanded_name = expand_make_value_inner(inner.trim(), ctx, depth + 1);
            let name = expanded_name.trim();
            if !name.is_empty()
                && !ctx.active.iter().any(|active| active == name)
                && let Some(replacement) = ctx.variables.get(name)
            {
                ctx.active.push(name.to_string());
                let expanded = expand_make_value_inner(replacement, ctx, depth + 1);
                ctx.active.pop();
                if !push_make_expanded_str(&mut out, &expanded, ctx) {
                    return out;
                }
            }
            i = ref_end;
            continue;
        }
        if !push_make_expanded_char(&mut out, chars[i], ctx) {
            return out;
        }
        i += 1;
    }
    out
}

/// Apply a tracked simple variable assignment and update `.RECIPEPREFIX`
/// when that variable is assigned.
pub(in crate::lexer) fn apply_make_assignment(
    state: &mut LexState,
    name: &str,
    op: &str,
    raw_value: String,
) {
    match op {
        "?=" => {
            // Check before copy-on-write so an existing variable does not
            // clone a shared table only to discard the clone.
            if state.make_variables.contains_key(name) {
                return;
            }
            Arc::make_mut(&mut state.make_variables).insert(name.to_string(), raw_value);
        }
        "+=" => {
            let entry = Arc::make_mut(&mut state.make_variables)
                .entry(name.to_string())
                .or_default();
            if !entry.is_empty() && !raw_value.is_empty() {
                entry.push(' ');
            }
            entry.push_str(&raw_value);
        }
        ":=" | "::=" | ":::=" => {
            let expanded = expand_make_value(&raw_value, &state.make_variables);
            Arc::make_mut(&mut state.make_variables).insert(name.to_string(), expanded);
        }
        "=" => {
            Arc::make_mut(&mut state.make_variables).insert(name.to_string(), raw_value);
        }
        _ => return,
    }
    if name == ".RECIPEPREFIX" {
        let prefix = {
            let variables = &state.make_variables;
            variables
                .get(name)
                .map(|value| expand_make_value(value, variables))
                .and_then(|value| value.chars().next())
        };
        state.make_recipe_prefix = prefix;
    }
}

/// Remove variables named by an `undefine` directive; undefining
/// `.RECIPEPREFIX` resets the recipe prefix to the default tab.
pub(in crate::lexer) fn make_undefine_variables(
    chars: &[char],
    start: usize,
    end: usize,
    state: &mut LexState,
) {
    let mut stop = end;
    let mut k = start;
    while k < end {
        if chars[k] == '#' && !make_hash_is_escaped(chars, k) {
            stop = k;
            break;
        }
        k += 1;
    }
    let mut j = start;
    while j < stop {
        while j < stop && chars[j].is_whitespace() {
            j += 1;
        }
        let name_start = j;
        while j < stop && !chars[j].is_whitespace() && !matches!(chars[j], '=' | ':') {
            j += 1;
        }
        if j > name_start {
            let name: String = chars[name_start..j].iter().collect();
            // Check before copy-on-write so undefining a missing variable does
            // not clone a shared table only to discard the clone.
            if state.make_variables.contains_key(&name) {
                Arc::make_mut(&mut state.make_variables).remove(&name);
            }
            if name == ".RECIPEPREFIX" {
                state.make_recipe_prefix = None;
            }
        } else {
            j += 1;
        }
    }
}

/// Recognize a make directive starting at `i` (including `-include`).
pub(in crate::lexer) fn make_directive_at(
    chars: &[char],
    i: usize,
    end: usize,
) -> Option<(usize, &'static str)> {
    if i >= end {
        return None;
    }
    if starts_with(chars, i, "-include") {
        let word_end = i + "-include".chars().count();
        let boundary = word_end >= end || !is_ident_continue(chars[word_end]);
        if boundary && !make_followed_by_delimiter(chars, word_end, end) {
            return Some((word_end, "-include"));
        }
    }
    if !chars[i].is_ascii_alphabetic() {
        return None;
    }
    let mut j = i + 1;
    while j < end && chars[j].is_ascii_alphabetic() {
        j += 1;
    }
    if j < end && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
        return None;
    }
    let word: String = chars[i..j].iter().collect();
    let directive = MAKE_DIRECTIVES.iter().copied().find(|d| *d == word)?;
    if make_followed_by_delimiter(chars, j, end) {
        return None;
    }
    Some((j, directive))
}

/// Whether the word ending at `after` is followed by an assignment operator
/// or `:`, in which case it is a variable/target name rather than a directive.
pub(in crate::lexer) fn make_followed_by_delimiter(
    chars: &[char],
    after: usize,
    end: usize,
) -> bool {
    let mut k = after;
    while k < end && chars[k].is_whitespace() {
        k += 1;
    }
    if k >= end {
        return false;
    }
    chars[k] == ':' || MAKE_ASSIGN_OPS.iter().any(|op| starts_with(chars, k, op))
}

/// Find the first top-level `:` or assignment operator on a makefile line,
/// skipping variable references and ignoring text after an unescaped `#`.
pub(in crate::lexer) fn find_make_lhs_delimiter(
    chars: &[char],
    start: usize,
    end: usize,
) -> Option<MakeLhsDelimiter> {
    let mut j = start;
    let mut lhs_start: Option<usize> = None;
    let mut last_non_space_end = 0usize;
    while j < end {
        let c = chars[j];
        if c == '$' && j + 1 < end && matches!(chars[j + 1], '(' | '{') {
            if lhs_start.is_none() {
                lhs_start = Some(j);
            }
            let (ref_end, closed) = scan_make_reference(chars, j, end);
            if !closed {
                return None;
            }
            last_non_space_end = ref_end;
            j = ref_end;
            continue;
        }
        if c == '#' && !make_hash_is_escaped(chars, j) {
            return None;
        }
        if let Some(op_len) = make_assignment_op_len(chars, j, end) {
            return Some(MakeLhsDelimiter {
                lhs_start: lhs_start.unwrap_or(j),
                lhs_end: last_non_space_end,
                pos: j,
                op_end: j + op_len,
                target: false,
            });
        }
        if c == ':' {
            let op_len = if j + 1 < end && chars[j + 1] == ':' {
                2
            } else {
                1
            };
            return Some(MakeLhsDelimiter {
                lhs_start: lhs_start.unwrap_or(j),
                lhs_end: last_non_space_end,
                pos: j,
                op_end: j + op_len,
                target: true,
            });
        }
        if !c.is_whitespace() {
            if lhs_start.is_none() {
                lhs_start = Some(j);
            }
            last_non_space_end = j + 1;
        }
        j += 1;
    }
    None
}

/// Length of an assignment operator starting at `i`, if any.
pub(in crate::lexer) fn make_assignment_op_len(
    chars: &[char],
    i: usize,
    end: usize,
) -> Option<usize> {
    for op in MAKE_ASSIGN_OPS {
        let len = op.chars().count();
        if i + len <= end && starts_with(chars, i, op) {
            return Some(len);
        }
    }
    None
}

/// Tokenize a target list LHS: whitespace-separated names become `Target`,
/// while `$(...)` / `${...}` elements become `Identifier` (or `Ideol` when
/// unclosed).
pub(in crate::lexer) fn scan_make_target_lhs(
    chars: &[char],
    start: usize,
    end: usize,
    tokens: &mut Vec<Token>,
) {
    let mut i = start;
    while i < end {
        if chars[i].is_whitespace() {
            i += 1;
            continue;
        }
        if chars[i] == '$' && i + 1 < end && matches!(chars[i + 1], '(' | '{') {
            let (ref_end, closed) = scan_make_reference(chars, i, end);
            let kind = if closed {
                TokenKind::Identifier
            } else {
                TokenKind::Ideol
            };
            tokens.push(Token::new(i, ref_end, kind));
            i = ref_end;
            if !closed {
                return;
            }
            continue;
        }
        let name_start = i;
        while i < end
            && !chars[i].is_whitespace()
            && !(chars[i] == '$' && i + 1 < end && matches!(chars[i + 1], '(' | '{'))
        {
            i += 1;
        }
        tokens.push(Token::new(name_start, i, TokenKind::Target));
    }
}

/// Scan a `$(...)` / `${...}` reference starting at `start` (which points at
/// `$`). Returns `(end, closed)` with `end` exclusive; unclosed references
/// extend to `end`.
pub(in crate::lexer) fn scan_make_reference(
    chars: &[char],
    start: usize,
    end: usize,
) -> (usize, bool) {
    let mut stack: Vec<(char, char)> = Vec::new();
    if start + 1 >= end {
        return (end, false);
    }
    stack.push(if chars[start + 1] == '(' {
        ('(', ')')
    } else {
        ('{', '}')
    });
    let mut j = start + 2;
    while j < end {
        if chars[j] == '$' && j + 1 < end {
            match chars[j + 1] {
                '(' => {
                    stack.push(('(', ')'));
                    j += 2;
                    continue;
                }
                '{' => {
                    stack.push(('{', '}'));
                    j += 2;
                    continue;
                }
                _ => {}
            }
        }
        if let Some(&(open, close)) = stack.last() {
            if chars[j] == open {
                stack.push((open, close));
                j += 1;
                continue;
            }
            if chars[j] == close {
                stack.pop();
                j += 1;
                if stack.is_empty() {
                    return (j, true);
                }
                continue;
            }
        }
        j += 1;
    }
    (end, false)
}

/// Scan token positions after a target/assignment or directive on a normal
/// makefile line.
pub(in crate::lexer) fn scan_make_rest(
    chars: &[char],
    mut i: usize,
    end: usize,
    tokens: &mut Vec<Token>,
) {
    while i < end {
        if chars[i] == '#' && !make_hash_is_escaped(chars, i) {
            tokens.push(Token::new(i, end, TokenKind::Comment));
            return;
        }
        if chars[i] == '$' && i + 1 < end && matches!(chars[i + 1], '(' | '{') {
            let (ref_end, closed) = scan_make_reference(chars, i, end);
            let kind = if closed {
                TokenKind::Identifier
            } else {
                TokenKind::Ideol
            };
            tokens.push(Token::new(i, ref_end, kind));
            i = ref_end;
            if !closed {
                return;
            }
            continue;
        }
        if is_make_delimiter(chars[i]) {
            tokens.push(Token::new(i, i + 1, TokenKind::Operator));
        }
        i += 1;
    }
}

/// Recipe and `define` block lines highlight variable references only.
pub(in crate::lexer) fn scan_make_references(
    chars: &[char],
    mut i: usize,
    end: usize,
    tokens: &mut Vec<Token>,
) {
    while i < end {
        if chars[i] == '$' && i + 1 < end && matches!(chars[i + 1], '(' | '{') {
            let (ref_end, closed) = scan_make_reference(chars, i, end);
            let kind = if closed {
                TokenKind::Identifier
            } else {
                TokenKind::Ideol
            };
            tokens.push(Token::new(i, ref_end, kind));
            i = ref_end;
            if !closed {
                return;
            }
            continue;
        }
        i += 1;
    }
}

/// Makefile delimiter characters styled as `OPERATOR` outside targets and
/// variable references.
pub(in crate::lexer) fn is_make_delimiter(c: char) -> bool {
    matches!(c, ':' | '=' | ';' | ',' | '(' | ')' | '$' | '{' | '}' | '|')
}

impl Lexer {
    /// Tokenize one makefile line following Lexilla's `LexMake` token classes.
    /// Targets use `TARGET`, assignments and variable references use
    /// `IDENTIFIER`, directives use `PREPROCESSOR`, delimiters use `OPERATOR`,
    /// and unclosed variable references become `IDEOL`.
    pub(in crate::lexer) fn tokenize_make(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.chars().collect();
        let end = chars
            .iter()
            .rposition(|ch| !matches!(ch, '\r' | '\n'))
            .map_or(0, |pos| pos + 1);
        let mut tokens = Vec::new();
        if end == 0 {
            state.make_recipe_continue = false;
            if state.in_make_define {
                let was_continued = state.make_define_continue;
                if let Some(frame) = state.make_define_stack.last_mut() {
                    append_make_define_body(frame, "", was_continued);
                }
            }
            state.make_define_continue = false;
            return (tokens, state);
        }

        // Keep the legacy boolean, the nesting counter and the define frame
        // stack in sync.
        if state.in_make_define && state.make_define_depth == 0 {
            state.make_define_depth = 1;
        }
        if state.make_define_depth > 0 {
            state.in_make_define = true;
        }
        if state.in_make_define {
            while state.make_define_stack.len() < state.make_define_depth as usize {
                state.make_define_stack.push(MakeDefineFrame::default());
            }
        } else {
            state.make_define_stack.clear();
            state.make_define_continue = false;
        }

        // Continue a `define ... endef` block; its body behaves like recipe
        // text (only variable references are highlighted). Nested `define`
        // directives increase the depth; `endef` closes one level. A body
        // line ending in an odd number of backslashes continues the same
        // logical line, so a following `endef` is body text, not a directive.
        if state.in_make_define {
            state.make_recipe_continue = false;
            let line_text: String = chars[..end].iter().collect();
            if state.make_define_continue {
                if let Some(frame) = state.make_define_stack.last_mut() {
                    append_make_define_body(frame, &line_text, true);
                }
                scan_make_references(&chars, 0, end, &mut tokens);
                state.make_define_continue = make_line_continues(&chars, end);
                return (tokens, state);
            }
            let mut i = 0;
            while i < end && chars[i].is_whitespace() {
                i += 1;
            }
            if let Some((word_end, word)) = scan_make_define_keyword(&chars, i, end, &mut tokens) {
                if word == "define" {
                    state.make_define_depth = state.make_define_depth.saturating_add(1);
                    state.in_make_define = true;
                    let name = make_define_name(&chars, word_end, end);
                    state.make_define_stack.push(MakeDefineFrame {
                        name,
                        body: Arc::new(String::new()),
                    });
                    scan_make_rest(&chars, word_end, end, &mut tokens);
                } else {
                    state.make_define_depth = state.make_define_depth.saturating_sub(1);
                    state.in_make_define = state.make_define_depth > 0;
                    let frame = state.make_define_stack.pop().unwrap_or_default();
                    if !frame.name.is_empty() {
                        let value = frame.body;
                        Arc::make_mut(&mut state.make_variables)
                            .insert(frame.name.clone(), value.as_str().to_string());
                        if frame.name == ".RECIPEPREFIX" {
                            let expanded = expand_make_value(&value, &state.make_variables);
                            state.make_recipe_prefix = expanded.chars().next();
                        }
                    }
                    if state.in_make_define {
                        scan_make_references(&chars, word_end, end, &mut tokens);
                    } else {
                        scan_make_rest(&chars, word_end, end, &mut tokens);
                    }
                }
                state.make_define_continue = false;
                return (tokens, state);
            }
            if let Some(frame) = state.make_define_stack.last_mut() {
                append_make_define_body(frame, &line_text, false);
            }
            scan_make_references(&chars, 0, end, &mut tokens);
            state.make_define_continue = make_line_continues(&chars, end);
            return (tokens, state);
        }

        // A line starting with the active recipe prefix is a recipe line in
        // make syntax; a line continuing a backslash-terminated recipe line
        // is treated the same way even without the prefix. `LexMake` leaves
        // recipe text unclassified except for variable references (and
        // `IDEOL` for an unclosed reference); `#` never starts a comment.
        let recipe_prefix = state.make_recipe_prefix.unwrap_or('\t');
        if state.make_recipe_continue || chars.first() == Some(&recipe_prefix) {
            scan_make_references(&chars, 0, end, &mut tokens);
            state.make_recipe_continue = make_line_continues(&chars, end);
            return (tokens, state);
        }
        state.make_recipe_continue = false;

        let mut i = 0;
        while i < end && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= end {
            return (tokens, state);
        }
        if chars[i] == '#' {
            tokens.push(Token::new(i, end, TokenKind::Comment));
            return (tokens, state);
        }
        if chars[i] == '!' {
            tokens.push(Token::new(i, end, TokenKind::Preprocessor));
            return (tokens, state);
        }

        let mut allow_lhs = true;
        let mut define_header = false;
        if let Some((word_end, word)) = make_directive_at(&chars, i, end) {
            tokens.push(Token::new(i, word_end, TokenKind::Preprocessor));
            i = word_end;
            let mut control_word = word;
            if matches!(word, "else" | "override" | "export") {
                let mut next = i;
                while next < end && chars[next].is_whitespace() {
                    next += 1;
                }
                if let Some((next_end, next_word)) = make_directive_at(&chars, next, end)
                    && match word {
                        "else" => matches!(next_word, "ifeq" | "ifneq" | "ifdef" | "ifndef"),
                        "override" => matches!(next_word, "define" | "undefine"),
                        "export" => next_word == "define",
                        _ => false,
                    }
                {
                    tokens.push(Token::new(next, next_end, TokenKind::Preprocessor));
                    i = next_end;
                    control_word = next_word;
                }
            }
            if control_word == "define" {
                state.make_define_depth = 1;
                state.in_make_define = true;
                state.make_define_continue = false;
                let name = make_define_name(&chars, i, end);
                state.make_define_stack.push(MakeDefineFrame {
                    name,
                    body: Arc::new(String::new()),
                });
                define_header = true;
            } else if control_word == "endef" {
                state.make_define_depth = state.make_define_depth.saturating_sub(1);
                state.in_make_define = state.make_define_depth > 0;
            } else if control_word == "undefine" {
                make_undefine_variables(&chars, i, end, &mut state);
            }
            allow_lhs = matches!(
                control_word,
                "export" | "override" | "unexport" | "private" | "define"
            );
        }

        if allow_lhs && let Some(delimiter) = find_make_lhs_delimiter(&chars, i, end) {
            if !delimiter.target && !define_header {
                let lhs_name: String = chars[delimiter.lhs_start..delimiter.lhs_end]
                    .iter()
                    .collect();
                if is_make_simple_variable_name(&lhs_name) {
                    let op: String = chars[delimiter.pos..delimiter.op_end].iter().collect();
                    let raw_value = make_assignment_raw_value(&chars, delimiter.op_end, end);
                    apply_make_assignment(&mut state, &lhs_name, &op, raw_value);
                }
            }
            if delimiter.lhs_end > delimiter.lhs_start {
                if delimiter.target {
                    scan_make_target_lhs(
                        &chars,
                        delimiter.lhs_start,
                        delimiter.lhs_end,
                        &mut tokens,
                    );
                } else {
                    tokens.push(Token::new(
                        delimiter.lhs_start,
                        delimiter.lhs_end,
                        TokenKind::Identifier,
                    ));
                }
            }
            tokens.push(Token::new(
                delimiter.pos,
                delimiter.op_end,
                TokenKind::Operator,
            ));
            i = delimiter.op_end;
        }

        scan_make_rest(&chars, i, end, &mut tokens);
        (tokens, state)
    }
}
