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

    /// Resolve `kind` to a style and the lexer table it came from, using the
    /// embedded language's style table when the token belongs to an embedded
    /// script or style block.
    fn resolve(&self, kind: TokenKind, embedded: Embedded) -> Option<(&StyleDef, &LexerStyle)> {
        let table = StyleTable::embedded();
        let embedded_lexer = match embedded {
            Embedded::Style => self.css.as_ref().or_else(|| table.lexer("css")),
            Embedded::Script => self
                .javascript
                .as_ref()
                .or_else(|| table.lexer("javascript")),
            Embedded::Php => self.php.as_ref().or_else(|| table.lexer("php")),
            Embedded::None => None,
        };
        if let Some(lexer) = embedded_lexer
            && let Some(style) = lexer.style_for_kind(kind)
        {
            return Some((style, lexer));
        }
        self.base
            .and_then(|lexer| lexer.style_for_kind(kind).map(|style| (style, lexer)))
    }

    /// Resolve `kind` to a style, using the embedded language's style table
    /// when the token belongs to an embedded script or style block.
    pub fn style(&self, kind: TokenKind, embedded: Embedded) -> Option<&StyleDef> {
        self.resolve(kind, embedded).map(|(style, _)| style)
    }

    /// Bold and italic font flags for `kind`, used by width measurement so
    /// styled runs match the runs passed to GPUI shaping.
    pub fn emphasis(&self, kind: TokenKind, embedded: Embedded) -> (bool, bool) {
        self.style(kind, embedded)
            .map(|style| (style.is_bold(), style.is_italic()))
            .unwrap_or((false, false))
    }

    /// Resolve `kind` once to both its style and explicit background colour.
    pub fn style_and_background(
        &self,
        kind: TokenKind,
        embedded: Embedded,
    ) -> Option<(&StyleDef, Option<u32>)> {
        let (style, lexer) = self.resolve(kind, embedded)?;
        let background = explicit_background(style, lexer);
        Some((style, background))
    }

    /// Explicit background colour for `kind`, when its style's `bgColor`
    /// differs from its own lexer's `DEFAULT` background.
    ///
    /// `stylers.model.xml` repeats the normal page background (usually white)
    /// on nearly every style; treating those as painted backgrounds would hide
    /// the editor background and break dark mode. Styles with a distinct
    /// `bgColor` are painted generically (e.g. HTML/XML `ENTITY` and `VALUE`,
    /// `SGML COMMAND`, CSS `UNKNOWN PSEUDOCLASS`, Ruby `DEF NAME`, bash
    /// `PARAM` / `HERE Q`).
    pub fn background_color(&self, kind: TokenKind, embedded: Embedded) -> Option<u32> {
        let (style, lexer) = self.resolve(kind, embedded)?;
        explicit_background(style, lexer)
    }
}

fn explicit_background(style: &StyleDef, lexer: &LexerStyle) -> Option<u32> {
    let background = style.bg_color?;
    let default_bg = lexer
        .default_style()
        .and_then(|style| style.bg_color)
        .unwrap_or(0xFFFFFF);
    (background != default_bg).then_some(background)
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
    fn entity_styles_expose_explicit_background_only() {
        let html = StyleTable::embedded().lexer("html").expect("html style");
        let styles = SyntaxStyles::new(Some(html), None);
        assert_eq!(
            styles.background_color(TokenKind::Entity, Embedded::None),
            Some(0xFEFDE0)
        );
        for kind in [
            TokenKind::Default,
            TokenKind::Tag,
            TokenKind::Attribute,
            TokenKind::String,
        ] {
            assert_eq!(
                styles.background_color(kind, Embedded::None),
                None,
                "{kind:?} should use the default background"
            );
        }
        // Embedded tables use their own DEFAULT background for comparison.
        assert_eq!(
            styles.background_color(TokenKind::Class, Embedded::Style),
            None
        );
        // PHP falls back to the HTML table, so its ENTITY keeps the tint.
        assert_eq!(
            styles.background_color(TokenKind::Entity, Embedded::Php),
            Some(0xFEFDE0)
        );

        let xml = StyleTable::embedded().lexer("xml").expect("xml style");
        let xml_styles = SyntaxStyles::new(Some(xml), None);
        assert_eq!(
            xml_styles.background_color(TokenKind::Entity, Embedded::None),
            Some(0xFEFDE0)
        );
        assert_eq!(
            xml_styles.background_color(TokenKind::Tag, Embedded::None),
            None
        );

        // Explicit non-default backgrounds are painted generically.
        assert_eq!(
            styles.background_color(TokenKind::Value, Embedded::None),
            Some(0xFEFDE0)
        );
        assert_eq!(
            styles.background_color(TokenKind::Directive, Embedded::None),
            Some(0xCFE2F7)
        );
        let css = StyleTable::embedded().lexer("css").expect("css style");
        let css_styles = SyntaxStyles::new(Some(css), None);
        assert_eq!(
            css_styles.background_color(TokenKind::UnknownPseudo, Embedded::None),
            Some(0xFFA448)
        );
        let ruby = StyleTable::embedded().lexer("ruby").expect("ruby style");
        let ruby_styles = SyntaxStyles::new(Some(ruby), None);
        assert_eq!(
            ruby_styles.background_color(TokenKind::DefName, Embedded::None),
            Some(0xFFFFCC)
        );
        let bash = StyleTable::embedded().lexer("bash").expect("bash style");
        let bash_styles = SyntaxStyles::new(Some(bash), None);
        assert_eq!(
            bash_styles.background_color(TokenKind::Param, Embedded::None),
            Some(0x00FFFF)
        );
        assert_eq!(
            bash_styles.background_color(TokenKind::HereQ, Embedded::None),
            Some(0xFFFF80)
        );
    }

    #[test]
    fn background_overrides_follow_default_comparison() {
        let mut overrides = UserStyles::new();
        overrides.insert(
            "html".to_string(),
            std::collections::HashMap::from([
                (
                    "ENTITY".to_string(),
                    StyleOverride {
                        bg_color: Some(0x112233),
                        ..StyleOverride::default()
                    },
                ),
                (
                    "TAG".to_string(),
                    StyleOverride {
                        bg_color: Some(0xFEFDE0),
                        ..StyleOverride::default()
                    },
                ),
            ]),
        );
        let html = StyleTable::embedded().lexer("html").expect("html style");
        let mut styled = html.clone();
        styled.apply_overrides(overrides.get("html").unwrap());
        let styles = SyntaxStyles::new(Some(&styled), None);
        assert_eq!(
            styles.background_color(TokenKind::Entity, Embedded::None),
            Some(0x112233)
        );
        assert_eq!(
            styles.background_color(TokenKind::Tag, Embedded::None),
            Some(0xFEFDE0)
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
