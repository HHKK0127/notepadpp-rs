//! CoffeeScript language tokenizer (Lexilla `LexCoffeeScript`).

use crate::lexer::*;

/// Maximum nesting depth of `#{ ... }` interpolations (`INNER_STRINGS_MAX_COUNT`).
const COFFEE_INNER_STRINGS_MAX_COUNT: usize = 5;

/// Characters that allow a following `/` to start a regular expression
/// (`setOKBeforeRE`).
const COFFEE_OK_BEFORE_RE: &str = "([{=,:;!%^&*|?~+-";

/// Whether `ch` is whitespace for Scintilla's `IsASpace` (space or
/// `\t`..`\r`).
fn is_coffee_space(ch: char) -> bool {
    ch == ' ' || ('\t'..='\r').contains(&ch)
}

/// Whether `ch` starts a CoffeeScript identifier (`setWordStart`: ASCII
/// letters, `_`, `$`, `@` and all non-ASCII characters).
fn is_coffee_word_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || matches!(ch, '_' | '$' | '@') || !ch.is_ascii()
}

/// Whether `ch` continues a CoffeeScript number (`setWord`: ASCII
/// alphanumerics, `.`, `_`, `$` and all non-ASCII characters).
fn is_coffee_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '$') || !ch.is_ascii()
}

/// Whether `ch` continues an identifier after its first character. Upstream
/// terminates on `.` and `$` even though `setWord` contains them.
fn is_coffee_identifier_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || !ch.is_ascii()
}

/// Whether `ch` is an upstream Scintilla `isoperator` character.
fn is_coffee_operator(ch: char) -> bool {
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
    )
}

/// Whether `chars[start..]` starts with `s`.
fn matches_at(chars: &[char], start: usize, s: &[char]) -> bool {
    chars.get(start..start + s.len()) == Some(s)
}

/// Scan a number starting at `start` (a digit or `.` followed by a digit).
/// Upstream keeps the `NUMBER` state while `setWord` contains the character
/// unless `.` starts a `..` operator.
fn scan_coffee_number(chars: &[char], start: usize) -> usize {
    let n = chars.len();
    let mut j = start + 1;
    while j < n {
        let ch = chars[j];
        if !is_coffee_word_char(ch) || (ch == '.' && chars.get(j + 1) == Some(&'.')) {
            break;
        }
        j += 1;
    }
    j
}

/// Scan an identifier starting at `start` (`setWordStart`), stopping on `.`
/// or `$` like upstream `SCE_COFFEESCRIPT_IDENTIFIER` termination.
fn scan_coffee_identifier(chars: &[char], start: usize) -> usize {
    let n = chars.len();
    let mut j = start + 1;
    while j < n && is_coffee_identifier_char(chars[j]) {
        j += 1;
    }
    j
}

/// Outcome of scanning a double- or single-quoted segment.
enum QuotedOutcome {
    /// The closing quote ended the literal.
    Closed,
    /// `#{` opened an interpolation and moved the lexer into code.
    Interpolation,
    /// The line ended while the literal is still open.
    Eof,
}

/// Per-line CoffeeScript scanner state matching the upstream
/// `StyleContext` state plus the carried interpolation state.
struct CoffeeScriptScanner<'a> {
    chars: &'a [char],
    styles: Vec<Option<TokenKind>>,
    inner_string_count: usize,
    inner_brace_counts: [i32; COFFEE_INNER_STRINGS_MAX_COUNT],
    brace_counts: i32,
    prev_non_white: char,
    prev_before: char,
}

impl<'a> CoffeeScriptScanner<'a> {
    fn new(chars: &'a [char], state: &CoffeeScriptState) -> Self {
        Self {
            chars,
            styles: vec![None; chars.len()],
            inner_string_count: usize::from(state.inner_string_count),
            inner_brace_counts: state.inner_brace_counts,
            brace_counts: state.brace_counts,
            prev_non_white: state.prev_non_white,
            prev_before: state.prev_before,
        }
    }

    fn assign(&mut self, start: usize, end: usize, kind: TokenKind) {
        for slot in &mut self.styles[start..end] {
            *slot = Some(kind);
        }
    }

    /// Update `chPrevNonWhite` for the character at `index`, recording the
    /// raw character immediately before it (`FollowsPostfixOperator`).
    fn update_prev(&mut self, index: usize) {
        let ch = self.chars[index];
        if is_coffee_space(ch) {
            return;
        }
        self.prev_before = if index == 0 {
            '\n'
        } else {
            self.chars[index - 1]
        };
        self.prev_non_white = ch;
    }

    /// Upstream `followsKeyword`: the previous non-space/tab character on
    /// this line has the `WORD` style (`TokenKind::Keyword`).
    fn follows_keyword(&self, slash: usize) -> bool {
        if slash == 0 {
            return false;
        }
        let mut pos = slash;
        while pos > 0 {
            pos -= 1;
            let ch = self.chars[pos];
            if ch != ' ' && ch != '\t' {
                break;
            }
        }
        self.styles.get(pos).copied().flatten() == Some(TokenKind::Keyword)
    }

    /// Scan inside a quoted literal from `start` (the character after the
    /// opening quote, or the line start when continuing a literal).
    fn scan_quoted(
        &mut self,
        start: usize,
        quote: char,
        kind: TokenKind,
        allow_interpolation: bool,
    ) -> (usize, QuotedOutcome) {
        let n = self.chars.len();
        let mut j = start;
        while j < n {
            let ch = self.chars[j];
            if ch == '\\' {
                if j + 1 < n && matches!(self.chars[j + 1], '"' | '\'' | '\\') {
                    self.assign(j, j + 2, kind);
                    let escaped = self.chars[j + 1];
                    if !is_coffee_space(escaped) {
                        self.prev_before = self.chars[j];
                        self.prev_non_white = escaped;
                    }
                    j += 2;
                    continue;
                }
                self.assign(j, j + 1, kind);
                self.update_prev(j);
                j += 1;
                continue;
            }
            if ch == quote {
                self.assign(j, j + 1, kind);
                return (j + 1, QuotedOutcome::Closed);
            }
            if allow_interpolation
                && ch == '#'
                && self.chars.get(j + 1) == Some(&'{')
                && self.inner_string_count < COFFEE_INNER_STRINGS_MAX_COUNT
            {
                self.assign(j, j + 2, TokenKind::Operator);
                self.inner_brace_counts[self.inner_string_count] = self.brace_counts;
                self.inner_string_count += 1;
                // `#{` resets the brace count, then its `{` increments it.
                self.brace_counts = 1;
                self.prev_before = self.chars[j];
                self.prev_non_white = self.chars[j + 1];
                return (j + 2, QuotedOutcome::Interpolation);
            }
            self.assign(j, j + 1, kind);
            self.update_prev(j);
            j += 1;
        }
        (n, QuotedOutcome::Eof)
    }

    /// Scan a `### ... ###` block comment from `start`. Returns the next
    /// index and whether the closing `###` was found on this line.
    fn scan_block_comment(&mut self, start: usize) -> (usize, bool) {
        let n = self.chars.len();
        let mut j = start;
        while j < n {
            if self.chars[j] == '\\' {
                let end = if j + 1 < n { j + 2 } else { j + 1 };
                self.assign(j, end, TokenKind::CommentBlock);
                j = end;
                continue;
            }
            if matches_at(self.chars, j, &['#', '#', '#']) {
                self.assign(j, j + 3, TokenKind::CommentBlock);
                return (j + 3, true);
            }
            self.assign(j, j + 1, TokenKind::CommentBlock);
            j += 1;
        }
        (n, false)
    }

    /// Scan a `/// ... ///` verbose regex from `start`. Returns the next
    /// index and whether the closing `///` was found on this line. A `#`
    /// comment consumes the rest of the line as `VERBOSE REGEX COMMENT`.
    fn scan_verbose_regex(&mut self, start: usize) -> (usize, bool) {
        let n = self.chars.len();
        let mut j = start;
        while j < n {
            if matches_at(self.chars, j, &['/', '/', '/']) {
                self.assign(j, j + 3, TokenKind::VerboseRegex);
                return (j + 3, true);
            }
            if self.chars[j] == '#' {
                self.assign(j, n, TokenKind::VerboseRegexComment);
                return (n, false);
            }
            if self.chars[j] == '\\' {
                let end = if j + 1 < n { j + 2 } else { j + 1 };
                self.assign(j, end, TokenKind::VerboseRegex);
                j = end;
                continue;
            }
            self.assign(j, j + 1, TokenKind::VerboseRegex);
            j += 1;
        }
        (n, false)
    }

    /// Scan a `/.../flags` regular expression starting at the opening slash
    /// `start`. Returns the index just past the literal (or line end).
    fn scan_regex(&mut self, start: usize) -> usize {
        let n = self.chars.len();
        let mut j = start + 1;
        while j < n {
            let ch = self.chars[j];
            if ch == '/' {
                let mut end = j + 1;
                while end < n && self.chars[end].is_ascii_lowercase() {
                    end += 1;
                }
                self.assign(start, end, TokenKind::Regex);
                return end;
            }
            if ch == '\\' && j + 1 < n && matches!(self.chars[j + 1], '\\' | '/') {
                j += 2;
                continue;
            }
            j += 1;
        }
        self.assign(start, n, TokenKind::Regex);
        n
    }

    /// Whether a `/` at `slash` starts a regex rather than division.
    fn regex_allowed(&self, slash: usize) -> bool {
        let prev = self.prev_non_white;
        let ok_before = COFFEE_OK_BEFORE_RE.contains(prev);
        let follows_keyword = self.follows_keyword(slash);
        let could_be_post_op = matches!(prev, '+' | '-');
        let follows_postfix = could_be_post_op && self.prev_before == prev;
        (ok_before || follows_keyword) && (!could_be_post_op || !follows_postfix)
    }
}

impl Lexer {
    /// Tokenize one line of CoffeeScript following Lexilla's
    /// `LexCoffeeScript`.
    ///
    /// `#` starts a `COMMENT LINE` comment and `### ... ###` a multi-line
    /// `COMMENT BLOCK`. Double-quoted strings (`STRING`) and single-quoted
    /// literals (`CHARACTER`) support backslash escapes for quotes and
    /// backslash and continue across lines; triple quotes behave like the
    /// upstream lexer (successive quote toggles). `#{ ... }` inside a
    /// double-quoted string switches to code (`OPERATOR`) and returns to the
    /// string at the matching `}`, nested up to five levels. `/.../flags`
    /// is `REGEX` when the preceding context allows it (`setOKBeforeRE`,
    /// a preceding keyword, or postfix `++`/`--` handling), otherwise a
    /// division operator; it does not continue past the line end. `///...///`
    /// is `VERBOSE REGEX` with `#` comments as `VERBOSE REGEX COMMENT`.
    /// Numbers follow upstream's wide `setWord` continuation. Words resolve
    /// `instre1` -> [`TokenKind::Keyword`] (`INSTRUCTION WORD`),
    /// `instre2` -> [`TokenKind::Keyword2`] (`TYPE WORD`), `type2` ->
    /// [`TokenKind::Type2`] (`PREDEFINED CONSTANT`), and `@name` becomes
    /// [`TokenKind::InstanceVar`] (`INSTANCE PROPERTY`).
    pub(in crate::lexer) fn tokenize_coffeescript(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        while chars.last().is_some_and(|ch| matches!(*ch, '\r' | '\n')) {
            chars.pop();
        }
        let n = chars.len();
        let mut scanner = CoffeeScriptScanner::new(&chars, &state.coffeescript);
        let mut line_state = state.coffeescript.line_state;
        let mut i = 0usize;

        while i < n {
            match line_state {
                CoffeeScriptLineState::Default => {
                    let ch = chars[i];
                    if ch.is_ascii_digit()
                        || (ch == '.' && chars.get(i + 1).is_some_and(|next| next.is_ascii_digit()))
                    {
                        let end = scan_coffee_number(&chars, i);
                        scanner.assign(i, end, TokenKind::Number);
                        scanner.update_prev(end - 1);
                        i = end;
                    } else if is_coffee_word_start(ch) {
                        let end = scan_coffee_identifier(&chars, i);
                        let word: String = chars[i..end].iter().collect();
                        let kind = if self.keywords.contains(&word) {
                            TokenKind::Keyword
                        } else if self.keywords2.contains(&word) {
                            TokenKind::Keyword2
                        } else if self.types2.contains(&word) {
                            TokenKind::Type2
                        } else if chars[i] == '@' {
                            TokenKind::InstanceVar
                        } else {
                            TokenKind::Identifier
                        };
                        scanner.assign(i, end, kind);
                        scanner.update_prev(end - 1);
                        i = end;
                    } else if matches_at(&chars, i, &['/', '/', '/']) {
                        scanner.assign(i, i + 3, TokenKind::VerboseRegex);
                        line_state = CoffeeScriptLineState::VerboseRegex;
                        i += 3;
                    } else if ch == '/' && scanner.regex_allowed(i) {
                        i = scanner.scan_regex(i);
                    } else if ch == '"' {
                        scanner.assign(i, i + 1, TokenKind::String);
                        scanner.update_prev(i);
                        line_state = CoffeeScriptLineState::String;
                        i += 1;
                    } else if ch == '\'' {
                        scanner.assign(i, i + 1, TokenKind::Char);
                        scanner.update_prev(i);
                        line_state = CoffeeScriptLineState::Character;
                        i += 1;
                    } else if ch == '#' {
                        if matches_at(&chars, i, &['#', '#', '#']) {
                            scanner.assign(i, i + 3, TokenKind::CommentBlock);
                            line_state = CoffeeScriptLineState::CommentBlock;
                            i += 3;
                        } else {
                            scanner.assign(i, n, TokenKind::CommentLine);
                            i = n;
                        }
                    } else if is_coffee_operator(ch) {
                        if ch == '.' {
                            let mut end = i + 1;
                            while end < n && end < i + 3 && chars[end] == '.' {
                                end += 1;
                            }
                            scanner.assign(i, end, TokenKind::Operator);
                            scanner.update_prev(end - 1);
                            i = end;
                        } else {
                            scanner.assign(i, i + 1, TokenKind::Operator);
                            if ch == '{' {
                                scanner.brace_counts += 1;
                                scanner.update_prev(i);
                            } else if ch == '}' {
                                scanner.brace_counts -= 1;
                                if scanner.brace_counts <= 0 && scanner.inner_string_count > 0 {
                                    scanner.inner_string_count -= 1;
                                    scanner.brace_counts =
                                        scanner.inner_brace_counts[scanner.inner_string_count];
                                    line_state = CoffeeScriptLineState::String;
                                } else {
                                    scanner.update_prev(i);
                                }
                            } else {
                                scanner.update_prev(i);
                            }
                            i += 1;
                        }
                    } else {
                        i += 1;
                    }
                }
                CoffeeScriptLineState::CommentBlock => {
                    let (next, closed) = scanner.scan_block_comment(i);
                    i = next;
                    if closed {
                        line_state = CoffeeScriptLineState::Default;
                    }
                }
                CoffeeScriptLineState::String => {
                    let (next, outcome) = scanner.scan_quoted(i, '"', TokenKind::String, true);
                    i = next;
                    if matches!(
                        outcome,
                        QuotedOutcome::Closed | QuotedOutcome::Interpolation
                    ) {
                        line_state = CoffeeScriptLineState::Default;
                    }
                }
                CoffeeScriptLineState::Character => {
                    let (next, outcome) = scanner.scan_quoted(i, '\'', TokenKind::Char, false);
                    i = next;
                    if matches!(outcome, QuotedOutcome::Closed) {
                        line_state = CoffeeScriptLineState::Default;
                    }
                }
                CoffeeScriptLineState::VerboseRegex => {
                    let (next, closed) = scanner.scan_verbose_regex(i);
                    i = next;
                    if closed {
                        line_state = CoffeeScriptLineState::Default;
                    }
                }
            }
        }

        state.coffeescript.line_state = line_state;
        state.coffeescript.inner_string_count = scanner.inner_string_count as u8;
        state.coffeescript.inner_brace_counts = scanner.inner_brace_counts;
        state.coffeescript.brace_counts = scanner.brace_counts;
        state.coffeescript.prev_non_white = scanner.prev_non_white;
        state.coffeescript.prev_before = scanner.prev_before;

        let mut tokens = Vec::new();
        let mut start = 0usize;
        while start < n {
            if let Some(kind) = scanner.styles[start] {
                let mut end = start + 1;
                while end < n && scanner.styles[end] == Some(kind) {
                    end += 1;
                }
                tokens.push(Token::new(start, end, kind));
                start = end;
            } else {
                start += 1;
            }
        }
        (tokens, state)
    }
}
