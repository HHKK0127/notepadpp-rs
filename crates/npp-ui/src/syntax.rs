//! Shared syntax style resolution for the editor, printing and Markdown code
//! fences, including dedicated style tables for embedded CSS, JavaScript and
//! PHP.

use npp_core::{Embedded, LexerStyle, StyleDef, StyleTable, TokenKind, UserStyles};

/// Resolves token colours against the document style table and, for tokens
/// inside embedded languages, against that language's own style table.
pub struct SyntaxStyles<'a> {
    base: Option<&'a LexerStyle>,
    css: Option<LexerStyle>,
    javascript: Option<LexerStyle>,
    php: Option<LexerStyle>,
}

impl<'a> SyntaxStyles<'a> {
    /// Build a resolver for the document's `base` style plus user overrides.
    ///
    /// `base` must already have the document language's user overrides applied
    /// by the caller; `user_styles` is used for the embedded CSS, JavaScript
    /// and PHP tables.
    pub fn new(base: Option<&'a LexerStyle>, user_styles: Option<&UserStyles>) -> Self {
        Self {
            base,
            css: overridden_lexer_style("css", user_styles),
            javascript: overridden_lexer_style("javascript", user_styles),
            php: overridden_lexer_style("php", user_styles),
        }
    }

    /// Whether the document itself has a style table (used by Markdown
    /// fences to decide whether built-in fallback colours apply).
    pub fn has_base(&self) -> bool {
        self.base.is_some()
    }

    /// Resolve `kind` to a style, using the embedded language's style table
    /// when the token belongs to an embedded script or style block.
    pub fn style(&self, kind: TokenKind, embedded: Embedded) -> Option<&StyleDef> {
        let table = StyleTable::embedded();
        let embedded_style = match embedded {
            Embedded::Style => self.css.as_ref().or_else(|| table.lexer("css")),
            Embedded::Script => self
                .javascript
                .as_ref()
                .or_else(|| table.lexer("javascript")),
            Embedded::Php => self.php.as_ref().or_else(|| table.lexer("php")),
            Embedded::None => None,
        };
        embedded_style
            .and_then(|style| style.style_for_kind(kind))
            .or_else(|| self.base.and_then(|style| style.style_for_kind(kind)))
    }
}

fn overridden_lexer_style(name: &str, user_styles: Option<&UserStyles>) -> Option<LexerStyle> {
    let overrides = user_styles.and_then(|all| all.get(name))?;
    let mut style = StyleTable::embedded().lexer(name)?.clone();
    style.apply_overrides(overrides);
    Some(style)
}

#[cfg(test)]
mod tests {
    use super::*;
    use npp_core::{StyleOverride, StyleTable};

    #[test]
    fn embedded_tokens_use_their_language_styles() {
        let html = StyleTable::embedded().lexer("html").expect("html style");
        let styles = SyntaxStyles::new(Some(html), None);
        assert_eq!(
            styles
                .style(TokenKind::Tag, Embedded::None)
                .map(|s| s.name.as_str()),
            Some("TAG")
        );
        assert_eq!(
            styles
                .style(TokenKind::Class, Embedded::Style)
                .map(|s| s.name.as_str()),
            Some("CLASS")
        );
        assert_eq!(
            styles
                .style(TokenKind::Identifier, Embedded::Style)
                .map(|s| s.name.as_str()),
            Some("IDENTIFIER")
        );
        assert_eq!(
            styles
                .style(TokenKind::Keyword, Embedded::Script)
                .map(|s| s.name.as_str()),
            Some("KEYWORD")
        );
        assert_eq!(
            styles
                .style(TokenKind::TemplateString, Embedded::Script)
                .map(|s| s.name.as_str()),
            Some("TEMPLATE LIT. (CLIENT)")
        );
        assert_eq!(
            styles
                .style(TokenKind::Operator, Embedded::Script)
                .map(|s| s.name.as_str()),
            Some("SYMBOLS")
        );
        // Kinds missing from the embedded table fall back to the document
        // style table (HTML has CDATA, CSS does not).
        assert_eq!(
            styles
                .style(TokenKind::CData, Embedded::Style)
                .map(|s| s.name.as_str()),
            Some("CDATA")
        );
        // PHP uses its own table, then falls back to the document table for
        // kinds the PHP table does not define (HTML ENTITY here).
        assert_eq!(
            styles
                .style(TokenKind::Keyword, Embedded::Php)
                .map(|s| s.name.as_str()),
            Some("KEYWORDS")
        );
        assert_eq!(
            styles
                .style(TokenKind::Variable, Embedded::Php)
                .map(|s| s.name.as_str()),
            Some("VARIABLE")
        );
        assert_eq!(
            styles
                .style(TokenKind::QuestionMark, Embedded::Php)
                .map(|s| s.name.as_str()),
            Some("QUESTION MARK")
        );
        assert_eq!(
            styles
                .style(TokenKind::Substyle(7), Embedded::Php)
                .map(|s| s.name.as_str()),
            Some("FUNCS AND METHODS 1")
        );
        assert_eq!(
            styles
                .style(TokenKind::Entity, Embedded::Php)
                .map(|s| s.name.as_str()),
            Some("ENTITY")
        );
    }

    #[test]
    fn keyword_classes_resolve_against_document_styles() {
        let rust = StyleTable::embedded().lexer("rust").expect("rust style");
        let styles = SyntaxStyles::new(Some(rust), None);
        assert_eq!(
            styles
                .style(TokenKind::Keyword, Embedded::None)
                .map(|s| s.name.as_str()),
            Some("KEYWORDS 1")
        );
        assert_eq!(
            styles
                .style(TokenKind::Keyword2, Embedded::None)
                .map(|s| s.name.as_str()),
            Some("KEYWORDS 2")
        );
        assert_eq!(
            styles
                .style(TokenKind::Type5, Embedded::None)
                .map(|s| s.name.as_str()),
            Some("KEYWORDS 7")
        );
    }

    #[test]
    fn embedded_styles_honour_user_overrides() {
        let mut overrides = UserStyles::new();
        overrides.insert(
            "css".to_string(),
            std::collections::HashMap::from([(
                "CLASS".to_string(),
                StyleOverride {
                    fg_color: Some(0x123456),
                    ..StyleOverride::default()
                },
            )]),
        );
        let html = StyleTable::embedded().lexer("html").expect("html style");
        let styles = SyntaxStyles::new(Some(html), Some(&overrides));
        assert_eq!(
            styles
                .style(TokenKind::Class, Embedded::Style)
                .and_then(|s| s.fg_color),
            Some(0x123456)
        );
        overrides.insert(
            "javascript".to_string(),
            std::collections::HashMap::from([(
                "KEYWORD".to_string(),
                StyleOverride {
                    fg_color: Some(0x654321),
                    ..StyleOverride::default()
                },
            )]),
        );
        let styles = SyntaxStyles::new(Some(html), Some(&overrides));
        assert_eq!(
            styles
                .style(TokenKind::Keyword, Embedded::Script)
                .and_then(|s| s.fg_color),
            Some(0x654321)
        );
        overrides.insert(
            "php".to_string(),
            std::collections::HashMap::from([(
                "VARIABLE".to_string(),
                StyleOverride {
                    fg_color: Some(0x111222),
                    ..StyleOverride::default()
                },
            )]),
        );
        let styles = SyntaxStyles::new(Some(html), Some(&overrides));
        assert_eq!(
            styles
                .style(TokenKind::Variable, Embedded::Php)
                .and_then(|s| s.fg_color),
            Some(0x111222)
        );
    }
}
