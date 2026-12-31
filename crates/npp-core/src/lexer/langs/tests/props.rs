use super::*;

#[test]
fn props_key_assignment_and_value_lines() {
    let props = lexer("props");
    assert_eq!(
        tokens_of(&props, "key=value"),
        vec![
            (TokenKind::Key, "key".to_string()),
            (TokenKind::Assignment, "=".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&props, "key: value"),
        vec![
            (TokenKind::Key, "key".to_string()),
            (TokenKind::Assignment, ":".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&props, "  indented = value"),
        vec![
            (TokenKind::Key, "indented".to_string()),
            (TokenKind::Assignment, "=".to_string()),
        ]
    );
    // Only the first assignment character splits the line; later `=`/`:`
    // remain in the unhighlighted value.
    assert_eq!(
        tokens_of(&props, "url = https://example.com/?a=1"),
        vec![
            (TokenKind::Key, "url".to_string()),
            (TokenKind::Assignment, "=".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&props, "a:b=c"),
        vec![
            (TokenKind::Key, "a".to_string()),
            (TokenKind::Assignment, ":".to_string()),
        ]
    );
    // No assignment character: whole line stays default (no tokens).
    assert!(tokens_of(&props, "just a plain line").is_empty());
    assert!(tokens_of(&props, "").is_empty());
    assert!(tokens_of(&props, "   \t  ").is_empty());
    // An empty key (`=value`) only marks the assignment operator.
    assert_eq!(
        tokens_of(&props, "=value"),
        vec![(TokenKind::Assignment, "=".to_string())]
    );
}

#[test]
fn props_sections_comments_and_defval() {
    let props = lexer("props");
    let ini = lexer("ini");
    for lex in [&props, &ini] {
        assert_eq!(
            tokens_of(lex, "[section]"),
            vec![(TokenKind::Section, "[section]".to_string())]
        );
        assert_eq!(
            tokens_of(lex, "  [with trailing text]"),
            vec![(TokenKind::Section, "[with trailing text]".to_string())]
        );
        for marker in ['#', '!', ';'] {
            let line = format!("{marker} comment line");
            assert_eq!(
                tokens_of(lex, &line),
                vec![(TokenKind::Comment, line.clone())],
                "{line:?}"
            );
            let indented = format!("  {marker} indented");
            assert_eq!(
                tokens_of(lex, &indented),
                vec![(TokenKind::Comment, indented.trim_start().to_string())],
                "{indented:?}"
            );
        }
        // Comments are recognised only at the start of a line.
        assert_eq!(
            tokens_of(lex, "key = value ; not a comment"),
            vec![
                (TokenKind::Key, "key".to_string()),
                (TokenKind::Assignment, "=".to_string()),
            ]
        );
        // `@` is styled as DEFVAL while the rest stays default.
        assert_eq!(
            tokens_of(lex, "@deff=1"),
            vec![(TokenKind::DefVal, "@".to_string())]
        );
        assert_eq!(
            tokens_of(lex, "  @deff"),
            vec![(TokenKind::DefVal, "@".to_string())]
        );
    }
    // Both languages route through LexerKind::Props.
    assert_eq!(
        lexer_kind(Language::from_name("props")),
        Some(LexerKind::Props)
    );
    assert_eq!(
        lexer_kind(Language::from_name("ini")),
        Some(LexerKind::Props)
    );
}

#[test]
fn props_is_line_based_without_continuation_state() {
    let props = lexer("props");
    let (tokens, state) = props.tokenize_line("key = value\\", LexState::default());
    assert_eq!(
        token_texts("key = value\\", &tokens),
        vec![
            (TokenKind::Key, "key".to_string()),
            (TokenKind::Assignment, "=".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
    let (tokens, _) = props.tokenize_line("continued value", state);
    assert!(tokens.is_empty());

    // CRLF line endings are not part of tokens.
    let (tokens, _) = props.tokenize_line("key=value\r", LexState::default());
    assert_eq!(
        token_texts("key=value\r", &tokens),
        vec![
            (TokenKind::Key, "key".to_string()),
            (TokenKind::Assignment, "=".to_string()),
        ]
    );
    let (tokens, _) = props.tokenize_line("# comment\r", LexState::default());
    assert_eq!(
        token_texts("# comment\r", &tokens),
        vec![(TokenKind::Comment, "# comment".to_string())]
    );
}

#[test]
fn props_styles_resolve() {
    let table = crate::style::StyleTable::embedded();
    for language in ["props", "ini"] {
        let styles = table.lexer(language).expect("props/ini style table");
        for (kind, name, color) in [
            (TokenKind::Comment, "COMMENT", 0x008000),
            (TokenKind::Section, "SECTION", 0x8000FF),
            (TokenKind::Assignment, "ASSIGNMENT", 0xFF0000),
            (TokenKind::DefVal, "DEFVAL", 0xFF0000),
            (TokenKind::Key, "KEY", 0x0000FF),
        ] {
            let resolved = styles
                .first_of(kind.style_names())
                .unwrap_or_else(|| panic!("{language}: style for {kind:?}"));
            assert_eq!(resolved.name, name, "{language}: {kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{language}: {kind:?}");
        }
    }
}
