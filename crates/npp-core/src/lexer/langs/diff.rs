//! diff language tokenizer.

use crate::lexer::*;

/// Classify one diff line like Lexilla's `StyleForLine`.
pub(in crate::lexer) fn diff_line_kind(line: &str) -> TokenKind {
    let chars: Vec<char> = line.chars().collect();
    let at = |index: usize| chars.get(index).copied();
    if line.starts_with("diff ") || line.starts_with("Index: ") {
        return TokenKind::Command;
    }
    if line.starts_with("---") && at(3) != Some('-') {
        // In a context diff, `---` appears in both headers and position
        // markers. A bare `---` line matches upstream's newline case.
        return match at(3) {
            Some(' ') => {
                if diff_atoi_nonzero(&chars[4..]) && !line.contains('/') {
                    TokenKind::Position
                } else {
                    TokenKind::Header
                }
            }
            None | Some('\r') | Some('\n') => TokenKind::Position,
            _ => TokenKind::Deleted,
        };
    }
    if line.starts_with("+++ ") {
        // Upstream applies the same numeric/no-slash test as `--- ` lines.
        return if diff_atoi_nonzero(&chars[4..]) && !line.contains('/') {
            TokenKind::Position
        } else {
            TokenKind::Header
        };
    }
    if line.starts_with("====") {
        return TokenKind::Header;
    }
    if line.starts_with("***") {
        return match at(3) {
            Some(' ') if diff_atoi_nonzero(&chars[4..]) && !line.contains('/') => {
                TokenKind::Position
            }
            Some('*') => TokenKind::Position,
            _ => TokenKind::Header,
        };
    }
    if line.starts_with("? ") {
        return TokenKind::Header;
    }
    let first = at(0).unwrap_or('\0');
    if first == '@' || first.is_ascii_digit() {
        return TokenKind::Position;
    }
    if line.starts_with("++") || line.starts_with("+-") {
        // Upstream styles `++` as PATCH_ADD and `+-` as PATCH_DELETE; the
        // bundled diff styler table has no styles 7..11, so both fall back
        // to the outer line marker (`ADDED`).
        return TokenKind::Added;
    }
    if line.starts_with("-+") || line.starts_with("--") {
        // REMOVED_PATCH_ADD / REMOVED_PATCH_DELETE fall back to DELETED.
        return TokenKind::Deleted;
    }
    match first {
        '-' | '<' => TokenKind::Deleted,
        '+' | '>' => TokenKind::Added,
        '!' => TokenKind::Command,
        ' ' => TokenKind::Default,
        _ => TokenKind::Comment,
    }
}

/// Whether C `atoi`-style numeric text at the start is non-zero.
pub(in crate::lexer) fn diff_atoi_nonzero(chars: &[char]) -> bool {
    let mut index = 0;
    while index < chars.len() && chars[index].is_ascii_whitespace() {
        index += 1;
    }
    if index < chars.len() && matches!(chars[index], '+' | '-') {
        index += 1;
    }
    let mut value: u64 = 0;
    while index < chars.len() {
        let Some(digit) = chars[index].to_digit(10) else {
            break;
        };
        value = value.saturating_mul(10).saturating_add(u64::from(digit));
        index += 1;
    }
    value != 0
}

impl Lexer {
    /// Tokenize one line of a diff / patch file following Lexilla's
    /// `LexDiff` (`StyleForLine`).
    ///
    /// Like upstream, each line receives a single style covering the whole
    /// line and no state is carried across lines. `diff ` / `Index: ` lines
    /// are `COMMAND`, `---` / `+++` / `***` / `====` / `? ` file markers are
    /// `HEADER`, hunk positions (`@@ ... @@`, context-diff position markers,
    /// `@...`, and lines starting with a digit) are `POSITION`, `-` / `<`
    /// lines are `DELETED`, `+` / `>` lines are `ADDED`, `!` lines (upstream
    /// `CHANGED`) are `COMMAND`, and other non-space-prefixed lines (such as
    /// `Only in ...` or `Binary files ... differ`) are `COMMENT`. Context
    /// lines starting with a space stay in the default style.
    pub(in crate::lexer) fn tokenize_diff(
        &self,
        line: &str,
        state: LexState,
    ) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.chars().collect();
        let end = chars
            .iter()
            .rposition(|ch| !matches!(ch, '\r' | '\n'))
            .map_or(0, |pos| pos + 1);
        let mut tokens = Vec::new();
        if end == 0 {
            return (tokens, state);
        }
        let text: String = chars[..end].iter().collect();
        let kind = diff_line_kind(&text);
        if kind != TokenKind::Default {
            tokens.push(Token::new(0, end, kind));
        }
        (tokens, state)
    }
}
