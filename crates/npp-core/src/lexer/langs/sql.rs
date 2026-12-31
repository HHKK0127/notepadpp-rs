//! sql language tokenizer.

use crate::lexer::*;

/// Built-in PLDoc/Doxygen keywords for SQL doc comments (`type1` words are
/// accepted in addition). The bundled `langs.model.xml` leaves the upstream
/// PLDoc word list empty, so these defaults keep `@param` / `@return` from
/// being reported as errors.
pub(in crate::lexer) const SQL_PLDOC_DEFAULT_WORDS: &[&str] = &[
    "addtogroup",
    "attention",
    "author",
    "brief",
    "bug",
    "category",
    "class",
    "code",
    "copydoc",
    "date",
    "def",
    "defgroup",
    "deprecated",
    "details",
    "dot",
    "endcode",
    "enddot",
    "endverbatim",
    "enum",
    "example",
    "exception",
    "field",
    "file",
    "fn",
    "history",
    "htmlonly",
    "image",
    "implements",
    "ingroup",
    "interface",
    "internal",
    "invariant",
    "latexonly",
    "memberof",
    "name",
    "namespace",
    "nosubgrouping",
    "note",
    "overload",
    "overview",
    "package",
    "page",
    "paragraph",
    "param",
    "post",
    "pre",
    "private",
    "property",
    "protected",
    "protocol",
    "public",
    "ref",
    "remark",
    "result",
    "return",
    "returns",
    "retval",
    "sa",
    "section",
    "see",
    "since",
    "spec",
    "status",
    "struct",
    "subsection",
    "test",
    "throws",
    "todo",
    "typedef",
    "usage",
    "var",
    "verbatim",
    "version",
    "warning",
    "xmlonly",
];

/// Built-in SQL*Plus command vocabulary (upstream Lexilla test uses
/// `a~ppend`, `pro~mpt`, `rem~ark`; `~` marks an abbreviation point). The
/// bundled `langs.model.xml` leaves the upstream SQL*Plus word list empty, so
/// these defaults enable SQL*Plus colouring without a configurable word list.
pub(in crate::lexer) const SQLPLUS_DEFAULT_WORDS: &[&str] = &[
    "a~ccept",
    "a~ppend",
    "b~reak",
    "b~title",
    "c~hange",
    "cl~ear",
    "co~lumn",
    "co~mpute",
    "con~nect",
    "cop~y",
    "def~ine",
    "des~cribe",
    "disc~onnect",
    "ed~it",
    "ex~ecute",
    "ex~it",
    "ho~st",
    "l~ist",
    "p~rint",
    "pass~word",
    "paus~e",
    "pro~mpt",
    "qui~t",
    "rec~over",
    "rem~ark",
    "rep~footer",
    "rep~header",
    "run",
    "s~ave",
    "sh~ow",
    "shut~down",
    "spo~ol",
    "sta~rt",
    "ti~ming",
    "tt~title",
    "und~efine",
    "var~iable",
    "when~ever",
];

/// Whether `ch` starts an SQL word (upstream `IsAWordStart`: ASCII letter or
/// `_`).
pub(in crate::lexer) fn is_sql_word_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_'
}

/// Whether `ch` continues an SQL word (upstream `IsAWordChar` with
/// `lexer.sql.allow.dotted.word` enabled by this port, so `.` is included).
pub(in crate::lexer) fn is_sql_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '.'
}

/// Whether `ch` is a character accepted in a Doxygen doc-comment keyword
/// (upstream `IsADoxygenChar`: lowercase ASCII letters and `$@\&<>#{}[]`).
pub(in crate::lexer) fn is_sql_doxygen_char(ch: char) -> bool {
    ch.is_ascii_lowercase()
        || matches!(
            ch,
            '$' | '@' | '\\' | '&' | '<' | '>' | '#' | '{' | '}' | '[' | ']'
        )
}

/// Whether `ch` is whitespace as tested by upstream `IsASpace`.
pub(in crate::lexer) fn is_sql_space(ch: char) -> bool {
    ch.is_ascii_whitespace()
}

/// Match `word` against a Lexilla `InListAbbreviated` entry using `marker`
/// (for example `pro~mpt` matches `pro`, `prom`, `promp` and `prompt`).
///
/// Mirrors `WordList::InListAbbreviated` in Lexilla's `WordList.cxx`, including
/// the `^` prefix marker and the special handling of a marker directly after
/// the first character (for example `a~ppend` does not match the single-letter
/// word `a`).
pub(in crate::lexer) fn sql_abbreviated_word_matches(
    entry: &str,
    word: &str,
    marker: char,
) -> bool {
    let ec: Vec<char> = entry.chars().collect();
    let sc: Vec<char> = word.chars().collect();
    if ec.is_empty() || sc.is_empty() {
        return false;
    }
    if ec[0] == '^' {
        return sc.starts_with(&ec[1..]);
    }
    if ec[0] != sc[0] {
        return false;
    }
    let mut is_subword = false;
    let mut start = 1usize;
    if ec.get(1) == Some(&marker) {
        is_subword = true;
        start += 1;
    }
    if sc.get(1) != ec.get(start) {
        return false;
    }
    let mut a = start;
    let mut b = 1usize;
    while a < ec.len() && b < sc.len() && ec[a] == sc[b] {
        a += 1;
        if a < ec.len() && ec[a] == marker {
            is_subword = true;
            a += 1;
        }
        b += 1;
    }
    (a >= ec.len() || is_subword) && b >= sc.len()
}

/// Whether `ch` is an SQL operator (Lexilla `isoperator`).
pub(in crate::lexer) fn is_sql_operator(ch: char) -> bool {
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

/// Whether an SQL number starts at `i` (upstream entry condition plus
/// `0x`/`0b` prefixed literals).
pub(in crate::lexer) fn is_sql_number_start(chars: &[char], i: usize) -> bool {
    let ch = chars[i];
    if ch.is_ascii_digit() {
        return true;
    }
    if ch == '.' && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
        return true;
    }
    if matches!(ch, '+' | '-') {
        let prev_is_digit = i > 0 && chars[i - 1].is_ascii_digit();
        return !prev_is_digit && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit());
    }
    false
}

/// Scan an SQL number starting at `start`. Supports decimal, fraction,
/// exponent (including signed exponent), `0x` hex and `0b` binary prefixes.
pub(in crate::lexer) fn scan_sql_number(chars: &[char], start: usize) -> usize {
    let n = chars.len();
    let mut j = start;
    if matches!(chars[j], '+' | '-') {
        j += 1;
    }
    if j >= n {
        return j;
    }
    if chars[j] == '0'
        && matches!(chars.get(j + 1).copied(), Some('x' | 'X'))
        && chars.get(j + 2).is_some_and(|c| c.is_ascii_hexdigit())
    {
        j += 2;
        while j < n && (chars[j].is_ascii_hexdigit() || chars[j] == '_') {
            j += 1;
        }
        return j;
    }
    if chars[j] == '0'
        && matches!(chars.get(j + 1).copied(), Some('b' | 'B'))
        && chars.get(j + 2).is_some_and(|c| matches!(*c, '0' | '1'))
    {
        j += 2;
        while j < n && matches!(chars[j], '0' | '1' | '_') {
            j += 1;
        }
        return j;
    }
    while j < n {
        let c = chars[j];
        let prev = if j == 0 { '\0' } else { chars[j - 1] };
        if c.is_ascii_digit()
            || c == '.'
            || matches!(c, 'e' | 'E')
            || (matches!(c, '+' | '-') && matches!(prev, 'e' | 'E'))
        {
            j += 1;
        } else {
            break;
        }
    }
    j
}

/// Scan a quoted SQL string body starting at `content_start`. A doubled quote
/// is an escaped quote; when `backslash_escape` is set `\` skips the next
/// character. Returns the end index (including the closing quote) and whether
/// the literal closed on this line.
pub(in crate::lexer) fn scan_sql_string(
    chars: &[char],
    content_start: usize,
    quote: char,
    backslash_escape: bool,
) -> (usize, bool) {
    let n = chars.len();
    let mut j = content_start;
    while j < n {
        let c = chars[j];
        if backslash_escape && c == '\\' {
            j = (j + 2).min(n);
            continue;
        }
        if c == quote {
            if chars.get(j + 1) == Some(&quote) {
                j += 2;
                continue;
            }
            return (j + 1, true);
        }
        j += 1;
    }
    (n, false)
}

/// Scan a SQL quoted identifier body starting at `content_start` with closing
/// delimiter `close` (backtick or `]`). A doubled `close` is an escaped
/// delimiter. Returns the end index and whether it closed on this line.
pub(in crate::lexer) fn scan_sql_delimited_quote(
    chars: &[char],
    content_start: usize,
    close: char,
) -> (usize, bool) {
    let n = chars.len();
    let mut j = content_start;
    while j < n {
        if chars[j] == close {
            if chars.get(j + 1) == Some(&close) {
                j += 2;
                continue;
            }
            return (j + 1, true);
        }
        j += 1;
    }
    (n, false)
}

/// Parse a dollar-quote opening tag (`$$` or `$tag$`) at `start`, returning
/// the delimiter string including both `$` characters.
pub(in crate::lexer) fn scan_sql_dollar_open(chars: &[char], start: usize) -> Option<String> {
    if chars.get(start) != Some(&'$') {
        return None;
    }
    let n = chars.len();
    let mut j = start + 1;
    while j < n && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
        j += 1;
    }
    if j >= n || chars[j] != '$' {
        return None;
    }
    Some(chars[start..=j].iter().collect())
}

/// Find the first `first` + `second` pair at or after `from`, returning the
/// index just past it.
pub(in crate::lexer) fn find_sql_pair_close(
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

/// Oracle quote-operator closing delimiter for an opening delimiter char
/// (upstream `GetQuoteComplement`).
pub(in crate::lexer) fn sql_quote_complement(ch: char) -> char {
    match ch {
        '<' => '>',
        '(' => ')',
        '{' => '}',
        '[' => ']',
        c => c,
    }
}

/// Find the `complement` + `'` sequence closing an Oracle `q'...'` operator
/// starting at `from`, returning the index just past it.
pub(in crate::lexer) fn find_sql_q_operator_close(
    chars: &[char],
    from: usize,
    complement: char,
) -> Option<usize> {
    let n = chars.len();
    let mut j = from;
    while j + 1 < n {
        if chars[j] == complement && chars[j + 1] == '\'' {
            return Some(j + 2);
        }
        j += 1;
    }
    None
}

impl Lexer {
    /// Tokenize one line of SQL following Lexilla's `LexSQL`.
    ///
    /// Handles `--` / `#` line comments (`COMMENT LINE`), `/* ... */` block
    /// comments (`COMMENT`, not nested) and `/**` / `/*!` doc comments
    /// (`COMMENT DOC`, with Doxygen keywords/errors inside), single-quoted
    /// strings (`STRING2`, `''` escape, optional backslash escape,
    /// multi-line), double-quoted strings (`STRING`, `""` escape, multi-line),
    /// backtick/bracket quoted identifiers (`QUOTED IDENTIFIER`, doubled
    /// closing delimiter, multi-line), Oracle `q'...'` quote operators
    /// (`Q OPERATOR`, multi-line), dollar-quoted strings (`STRING`,
    /// multi-line), SQL*Plus commands (`SQLPLUS` / `SQLPLUS PROMPT` /
    /// `SQLPLUS COMMENT`), numbers (decimal/fraction/exponent plus `0x`/`0b`
    /// prefixes), case-insensitive keyword classes (`instre1` / `instre2` /
    /// `type3`), dotted identifiers (always-on `lexer.sql.allow.dotted.word`
    /// extension) and one-character operators.
    pub(in crate::lexer) fn tokenize_sql(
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
        let mut sql_state = state.sql_line_state.clone();

        while i < n {
            match sql_state.clone() {
                SqlLineState::Default => {}
                SqlLineState::BlockComment => {
                    match find_sql_pair_close(&chars, i, '*', '/') {
                        Some(end) => {
                            tokens.push(Token::new(i, end, TokenKind::Comment));
                            sql_state = SqlLineState::Default;
                            i = end;
                        }
                        None => {
                            tokens.push(Token::new(i, n, TokenKind::Comment));
                            i = n;
                        }
                    }
                    continue;
                }
                SqlLineState::BlockCommentDoc => {
                    let (end, closed) = self.scan_sql_doc_comment(&chars, i, None, &mut tokens);
                    i = end;
                    if closed {
                        sql_state = SqlLineState::Default;
                    }
                    continue;
                }
                SqlLineState::SingleQuote => {
                    let (end, closed) = scan_sql_string(&chars, i, '\'', self.sql_backslash_escape);
                    tokens.push(Token::new(i, end, TokenKind::String2));
                    i = end;
                    if closed {
                        sql_state = SqlLineState::Default;
                    }
                    continue;
                }
                SqlLineState::DoubleQuote => {
                    let (end, closed) = scan_sql_string(&chars, i, '"', self.sql_backslash_escape);
                    tokens.push(Token::new(i, end, TokenKind::String));
                    i = end;
                    if closed {
                        sql_state = SqlLineState::Default;
                    }
                    continue;
                }
                SqlLineState::Backtick => {
                    let (end, closed) = scan_sql_delimited_quote(&chars, i, '`');
                    tokens.push(Token::new(i, end, TokenKind::QuotedIdentifier));
                    i = end;
                    if closed {
                        sql_state = SqlLineState::Default;
                    }
                    continue;
                }
                SqlLineState::Bracket => {
                    let (end, closed) = scan_sql_delimited_quote(&chars, i, ']');
                    tokens.push(Token::new(i, end, TokenKind::QuotedIdentifier));
                    i = end;
                    if closed {
                        sql_state = SqlLineState::Default;
                    }
                    continue;
                }
                SqlLineState::QOperator(complement) => {
                    if let Some(end) = find_sql_q_operator_close(&chars, i, complement) {
                        tokens.push(Token::new(i, end, TokenKind::QOperator));
                        sql_state = SqlLineState::Default;
                        i = end;
                    } else {
                        tokens.push(Token::new(i, n, TokenKind::QOperator));
                        i = n;
                    }
                    continue;
                }
                SqlLineState::DollarQuote(tag) => {
                    if let Some(pos) = find_seq(&chars, i, &tag) {
                        let end = pos + tag.chars().count();
                        tokens.push(Token::new(i, end, TokenKind::String));
                        sql_state = SqlLineState::Default;
                        i = end;
                    } else {
                        tokens.push(Token::new(i, n, TokenKind::String));
                        i = n;
                    }
                    continue;
                }
            }

            let ch = chars[i];
            if ch.is_whitespace() {
                i += 1;
                continue;
            }
            // `--` line comment.
            if ch == '-' && chars.get(i + 1) == Some(&'-') {
                tokens.push(Token::new(i, n, TokenKind::CommentLine));
                i = n;
                continue;
            }
            // `#` line comment (always-on `lexer.sql.numbersign.comment`
            // extension; upstream uses `COMMENT LINE DOC`, absent from the
            // bundled sql table, so it resolves through `COMMENT LINE`).
            if ch == '#' {
                tokens.push(Token::new(i, n, TokenKind::CommentLine));
                i = n;
                continue;
            }
            // `/* ... */` block comment (`/**` / `/*!` are doc comments).
            if ch == '/' && chars.get(i + 1) == Some(&'*') {
                if matches!(chars.get(i + 2).copied(), Some('*' | '!')) {
                    let (end, closed) = self.scan_sql_doc_comment(&chars, i, None, &mut tokens);
                    if !closed {
                        sql_state = SqlLineState::BlockCommentDoc;
                    }
                    i = end;
                    continue;
                }
                match find_sql_pair_close(&chars, i + 2, '*', '/') {
                    Some(end) => {
                        tokens.push(Token::new(i, end, TokenKind::Comment));
                        i = end;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::Comment));
                        sql_state = SqlLineState::BlockComment;
                        i = n;
                    }
                }
                continue;
            }
            // Oracle quote operator `q'[...]'` / `Q'(...)'`.
            if matches!(ch, 'q' | 'Q')
                && chars.get(i + 1) == Some(&'\'')
                && let Some(delimiter) = chars.get(i + 2).copied()
            {
                let complement = sql_quote_complement(delimiter);
                if let Some(end) = find_sql_q_operator_close(&chars, i + 3, complement) {
                    tokens.push(Token::new(i, end, TokenKind::QOperator));
                    i = end;
                } else {
                    tokens.push(Token::new(i, n, TokenKind::QOperator));
                    sql_state = SqlLineState::QOperator(complement);
                    i = n;
                }
                continue;
            }
            // Single-quoted string (`STRING2`, `''` escape).
            if ch == '\'' {
                let (end, closed) = scan_sql_string(&chars, i + 1, '\'', self.sql_backslash_escape);
                tokens.push(Token::new(i, end, TokenKind::String2));
                if !closed {
                    sql_state = SqlLineState::SingleQuote;
                }
                i = end;
                continue;
            }
            // Double-quoted string (`STRING`, `""` escape).
            if ch == '"' {
                let (end, closed) = scan_sql_string(&chars, i + 1, '"', self.sql_backslash_escape);
                tokens.push(Token::new(i, end, TokenKind::String));
                if !closed {
                    sql_state = SqlLineState::DoubleQuote;
                }
                i = end;
                continue;
            }
            // Backtick-quoted identifier (` `` ` escape).
            if ch == '`' {
                let (end, closed) = scan_sql_delimited_quote(&chars, i + 1, '`');
                tokens.push(Token::new(i, end, TokenKind::QuotedIdentifier));
                if !closed {
                    sql_state = SqlLineState::Backtick;
                }
                i = end;
                continue;
            }
            // Bracket-quoted identifier (`]]` escape).
            if ch == '[' {
                let (end, closed) = scan_sql_delimited_quote(&chars, i + 1, ']');
                tokens.push(Token::new(i, end, TokenKind::QuotedIdentifier));
                if !closed {
                    sql_state = SqlLineState::Bracket;
                }
                i = end;
                continue;
            }
            // Dollar-quoted string (`$$...$$` / `$tag$...$tag$`).
            if ch == '$'
                && self.sql_dollar
                && let Some(tag) = scan_sql_dollar_open(&chars, i)
            {
                let tag_len = tag.chars().count();
                if let Some(pos) = find_seq(&chars, i + tag_len, &tag) {
                    let end = pos + tag_len;
                    tokens.push(Token::new(i, end, TokenKind::String));
                    i = end;
                } else {
                    tokens.push(Token::new(i, n, TokenKind::String));
                    sql_state = SqlLineState::DollarQuote(tag);
                    i = n;
                }
                continue;
            }
            if is_sql_number_start(&chars, i) {
                let end = scan_sql_number(&chars, i);
                tokens.push(Token::new(i, end, TokenKind::Number));
                i = end;
                continue;
            }
            if is_sql_word_start(ch) {
                let start = i;
                i += 1;
                while i < n && is_sql_word_char(chars[i]) {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                let kind = self.classify_sql_word(&word);
                tokens.push(Token::new(start, i, kind));
                if kind == TokenKind::SqlPlus {
                    let lower = word.to_ascii_lowercase();
                    if lower.starts_with("rem") {
                        if i < n {
                            tokens.push(Token::new(i, n, TokenKind::SqlPlusComment));
                        }
                        i = n;
                    } else if lower.starts_with("pro") {
                        if i < n {
                            tokens.push(Token::new(i, n, TokenKind::SqlPlusPrompt));
                        }
                        i = n;
                    }
                }
                continue;
            }
            if is_sql_operator(ch) {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            i += 1;
        }

        state.sql_line_state = sql_state;
        (tokens, state)
    }
}

impl Lexer {
    /// Classify an SQL word case-insensitively against the keyword classes.
    ///
    /// Upstream `LexSQL` word lists map to `instre1` (keywords), `instre2`
    /// (database objects), `type1` (PLDoc, used only inside doc comments),
    /// `type2` (SQL*Plus, abbreviated with `~`) and `type3`..`type6` (user
    /// keywords 1..4). The bundled model leaves `type1` / `type2` empty, so
    /// built-in default vocabularies are consulted for PLDoc and SQL*Plus.
    pub(in crate::lexer) fn classify_sql_word(&self, word: &str) -> TokenKind {
        let word = word.to_ascii_lowercase();
        if self.keywords.contains(&word) {
            TokenKind::Keyword
        } else if self.keywords2.contains(&word) {
            TokenKind::Keyword2
        } else if self.sqlplus_matches(&word) {
            TokenKind::SqlPlus
        } else if self.types3.contains(&word) {
            TokenKind::Type3
        } else if self.types4.contains(&word) {
            TokenKind::Type4
        } else if self.types5.contains(&word) {
            TokenKind::Type5
        } else if self.types6.contains(&word) {
            TokenKind::Type6
        } else if self.types7.contains(&word) {
            TokenKind::Type7
        } else if self.types8.contains(&word) {
            TokenKind::Type8
        } else {
            TokenKind::Identifier
        }
    }
}

impl Lexer {
    /// Whether `word` matches the SQL*Plus word list (`type2` plus the
    /// built-in default vocabulary, using Lexilla `~` abbreviations).
    pub(in crate::lexer) fn sqlplus_matches(&self, word: &str) -> bool {
        self.types2
            .iter()
            .any(|entry| sql_abbreviated_word_matches(entry, word, '~'))
            || SQLPLUS_DEFAULT_WORDS
                .iter()
                .any(|entry| sql_abbreviated_word_matches(entry, word, '~'))
    }
}

impl Lexer {
    /// Whether `word` is a PLDoc/Doxygen keyword (`type1` plus the built-in
    /// default vocabulary).
    pub(in crate::lexer) fn sql_pldoc_contains(&self, word: &str) -> bool {
        self.types.contains(word) || SQL_PLDOC_DEFAULT_WORDS.contains(&word)
    }
}

impl Lexer {
    /// Scan a doc-comment body (or the remainder of one) and emit
    /// `CommentDoc` spans split around Doxygen/PLDoc keywords and errors.
    /// Returns the index just past `*/` (or `chars.len()`) and whether the
    /// comment closed on this line.
    pub(in crate::lexer) fn scan_sql_doc_comment(
        &self,
        chars: &[char],
        start: usize,
        prev_before_start: Option<char>,
        tokens: &mut Vec<Token>,
    ) -> (usize, bool) {
        let n = chars.len();
        let mut i = start;
        let mut pending_start = start;
        let mut prev = prev_before_start;
        while i < n {
            if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                let end = i + 2;
                if end > pending_start {
                    tokens.push(Token::new(pending_start, end, TokenKind::CommentDoc));
                }
                return (end, true);
            }
            let ch = chars[i];
            if matches!(ch, '@' | '\\')
                && (prev.is_none_or(is_sql_space) || prev == Some('*'))
                && chars.get(i + 1).is_some_and(|next| !is_sql_space(*next))
            {
                let keyword_start = i;
                let mut j = i + 1;
                let mut closed_at = None;
                while j < n {
                    if chars[j] == '*' && chars.get(j + 1) == Some(&'/') {
                        closed_at = Some(j + 2);
                        break;
                    }
                    if is_sql_doxygen_char(chars[j]) {
                        j += 1;
                    } else {
                        break;
                    }
                }
                if let Some(end) = closed_at {
                    if keyword_start > pending_start {
                        tokens.push(Token::new(
                            pending_start,
                            keyword_start,
                            TokenKind::CommentDoc,
                        ));
                    }
                    tokens.push(Token::new(
                        keyword_start,
                        end,
                        TokenKind::CommentDocKeywordError,
                    ));
                    return (end, true);
                }
                let terminator_is_space = j >= n || is_sql_space(chars[j]);
                let word: String = chars[keyword_start + 1..j].iter().collect();
                let kind = if terminator_is_space && self.sql_pldoc_contains(&word) {
                    TokenKind::CommentDocKeyword
                } else {
                    TokenKind::CommentDocKeywordError
                };
                if keyword_start > pending_start {
                    tokens.push(Token::new(
                        pending_start,
                        keyword_start,
                        TokenKind::CommentDoc,
                    ));
                }
                tokens.push(Token::new(keyword_start, j, kind));
                pending_start = j;
                i = j;
                prev = if i > 0 {
                    chars.get(i - 1).copied()
                } else {
                    None
                };
                continue;
            }
            prev = Some(ch);
            i += 1;
        }
        if n > pending_start {
            tokens.push(Token::new(pending_start, n, TokenKind::CommentDoc));
        }
        (n, false)
    }
}
