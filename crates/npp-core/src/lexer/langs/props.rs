//! props language tokenizer.

use crate::lexer::*;

impl Lexer {
    /// Tokenize one line of a Properties / INI file following Lexilla's
    /// `LexProps`.
    ///
    /// The tokenizer is stateless across lines: after skipping leading
    /// whitespace, `#`/`!`/`;` start a comment line, `[` starts a section
    /// line, `@` marks a default-value marker, and the first `=` or `:`
    /// separates a key from its value. Lines without an assignment marker
    /// stay in the default style. Line continuation with `\` is not handled,
    /// matching upstream.
    pub(in crate::lexer) fn tokenize_props(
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
        let mut i = 0;
        while i < end && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= end {
            return (tokens, state);
        }
        match chars[i] {
            '#' | '!' | ';' => tokens.push(Token::new(i, end, TokenKind::Comment)),
            '[' => tokens.push(Token::new(i, end, TokenKind::Section)),
            // LexProps colours through the `@` as DEFVAL and leaves the rest
            // of the line in the default style.
            '@' => tokens.push(Token::new(i, i + 1, TokenKind::DefVal)),
            _ => {
                if let Some(pos) = (i..end).find(|&pos| matches!(chars[pos], '=' | ':')) {
                    let mut key_end = pos;
                    while key_end > i && chars[key_end - 1].is_whitespace() {
                        key_end -= 1;
                    }
                    if key_end > i {
                        tokens.push(Token::new(i, key_end, TokenKind::Key));
                    }
                    tokens.push(Token::new(pos, pos + 1, TokenKind::Assignment));
                }
            }
        }
        (tokens, state)
    }
}
