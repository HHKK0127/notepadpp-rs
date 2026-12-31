use super::*;

#[test]
fn vhdl_comments() {
    let vhdl = lexer("vhdl");
    assert_eq!(
        lexer_kind(Language::from_name("vhdl")),
        Some(LexerKind::Vhdl)
    );
    assert_eq!(
        tokens_of(&vhdl, "-- note"),
        vec![(TokenKind::Comment, "-- note".to_string())]
    );
    assert_eq!(
        tokens_of(&vhdl, "  --! bang"),
        vec![(TokenKind::CommentLineBang, "--! bang".to_string())]
    );
    assert_eq!(
        tokens_of(&vhdl, "signal -- trailing"),
        vec![
            (TokenKind::Keyword, "signal".to_string()),
            (TokenKind::Comment, "-- trailing".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&vhdl, "a /* block */ b"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::CommentBlock, "/* block */".to_string()),
            (TokenKind::Identifier, "b".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&vhdl, "/**/x"),
        vec![
            (TokenKind::CommentBlock, "/**/".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
}

#[test]
fn vhdl_strings_characters_and_identifiers() {
    let vhdl = lexer("vhdl");
    for line in [r#""hello""#, r#""a""b""#, r#""""#] {
        assert_eq!(
            tokens_of(&vhdl, line),
            vec![(TokenKind::String, line.to_string())],
            "{line}"
        );
    }
    assert_eq!(
        tokens_of(&vhdl, r#""a" "b""#),
        vec![
            (TokenKind::String, r#""a""#.to_string()),
            (TokenKind::String, r#""b""#.to_string()),
        ]
    );
    for line in ["'x'", "'0'", "'('"] {
        assert_eq!(
            tokens_of(&vhdl, line),
            vec![(TokenKind::String, line.to_string())],
            "{line}"
        );
    }
    assert_eq!(
        tokens_of(&vhdl, "\"unterminated"),
        vec![(TokenKind::StringEol, "\"unterminated".to_string())]
    );
    // An attribute tick is left unstyled and the attribute word comes
    // from `type1`.
    assert_eq!(
        tokens_of(&vhdl, "sig'event"),
        vec![
            (TokenKind::Identifier, "sig".to_string()),
            (TokenKind::Type, "event".to_string()),
        ]
    );
    // Ambiguous `'('x')`: the first tick stays a tick and `'x'` is a
    // character literal.
    assert_eq!(
        tokens_of(&vhdl, "foo'('x')"),
        vec![
            (TokenKind::Identifier, "foo".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::String, "'x'".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    // Extended identifiers keep everything up to `\` or line end.
    assert_eq!(
        tokens_of(&vhdl, r"\my id\"),
        vec![(TokenKind::Identifier, r"\my id\".to_string())]
    );
    assert_eq!(
        tokens_of(&vhdl, r"\open"),
        vec![(TokenKind::Identifier, r"\open".to_string())]
    );
    assert_eq!(
        tokens_of(&vhdl, "my_sig_1"),
        vec![(TokenKind::Identifier, "my_sig_1".to_string())]
    );
}

#[test]
fn vhdl_numbers() {
    let vhdl = lexer("vhdl");
    for line in [
        "42", "3.14", ".5", "16#FF#", "16#ff#", "2#1010#", "1.0e3", "1e3", "1e34",
    ] {
        assert_eq!(
            tokens_of(&vhdl, line),
            vec![(TokenKind::Number, line.to_string())],
            "{line}"
        );
    }
    // Upstream's NUMBER state stops at `+`/`-` (IsAWordChar or `#` only),
    // so a signed exponent splits into NUMBER, OPERATOR and NUMBER.
    for (line, number, sign, exponent) in [
        ("1.0e-3", "1.0e", "-", "3"),
        ("1.0e+3", "1.0e", "+", "3"),
        ("1e-3", "1e", "-", "3"),
        ("1e+3", "1e", "+", "3"),
        ("1e-34", "1e", "-", "34"),
        ("1E+5", "1E", "+", "5"),
        ("16#FE+1", "16#FE", "+", "1"),
    ] {
        assert_eq!(
            tokens_of(&vhdl, line),
            vec![
                (TokenKind::Number, number.to_string()),
                (TokenKind::Operator, sign.to_string()),
                (TokenKind::Number, exponent.to_string()),
            ],
            "{line}"
        );
    }
    assert_eq!(
        tokens_of(&vhdl, "1+2"),
        vec![
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Number, "2".to_string()),
        ]
    );
}

#[test]
fn vhdl_keywords_operators_and_external_names() {
    let vhdl = lexer("vhdl");
    assert_eq!(
        tokens_of(&vhdl, "signal SIGNAL and AND"),
        vec![
            (TokenKind::Keyword, "signal".to_string()),
            (TokenKind::Keyword, "SIGNAL".to_string()),
            (TokenKind::Keyword2, "and".to_string()),
            (TokenKind::Keyword2, "AND".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&vhdl, "event rising_edge ieee std_logic boolean"),
        vec![
            (TokenKind::Type, "event".to_string()),
            (TokenKind::Type2, "rising_edge".to_string()),
            (TokenKind::Type3, "ieee".to_string()),
            (TokenKind::Type4, "std_logic".to_string()),
            (TokenKind::Type4, "boolean".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&vhdl, "a <= b;"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "<".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    // Upstream styles `?` and `<<...>>` as operator characters.
    assert_eq!(
        tokens_of(&vhdl, "? <<signal .x>>"),
        vec![
            (TokenKind::Operator, "?".to_string()),
            (TokenKind::Operator, "<".to_string()),
            (TokenKind::Operator, "<".to_string()),
            (TokenKind::Keyword, "signal".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, ">".to_string()),
            (TokenKind::Operator, ">".to_string()),
        ]
    );
    assert_eq!(tokens_of(&vhdl, "$ @ # `"), Vec::new());
}

#[test]
fn vhdl_multiline_block_comments_and_unterminated_input() {
    let vhdl = lexer("vhdl");
    let (tokens, state) = vhdl.tokenize_line("x /* open", LexState::default());
    assert_eq!(
        token_texts("x /* open", &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::CommentBlock, "/* open".to_string()),
        ]
    );
    assert!(state.vhdl_block_comment);

    let (tokens, state) = vhdl.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert!(state.vhdl_block_comment);

    let (tokens, state) = vhdl.tokenize_line("still comment", state);
    assert_eq!(
        token_texts("still comment", &tokens),
        vec![(TokenKind::CommentBlock, "still comment".to_string())]
    );
    assert!(state.vhdl_block_comment);

    let (tokens, state) = vhdl.tokenize_line("close */ signal", state);
    assert_eq!(
        token_texts("close */ signal", &tokens),
        vec![
            (TokenKind::CommentBlock, "close */".to_string()),
            (TokenKind::Keyword, "signal".to_string()),
        ]
    );
    assert!(!state.vhdl_block_comment);

    // Strings do not carry across lines; an unterminated string ends as
    // `STRING EOL` and resets the state.
    let (tokens, state) = vhdl.tokenize_line("x \"open", LexState::default());
    assert_eq!(
        token_texts("x \"open", &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::StringEol, "\"open".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    let (tokens, state) = vhdl.tokenize_line("/* open", LexState::default());
    assert_eq!(
        token_texts("/* open", &tokens),
        vec![(TokenKind::CommentBlock, "/* open".to_string())]
    );
    assert!(state.vhdl_block_comment);
}

#[test]
fn vhdl_styles_resolve() {
    let table = crate::style::StyleTable::embedded();
    let vhdl = table.lexer("vhdl").expect("vhdl styles");
    for (kind, name, color) in [
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::CommentLineBang, "COMMENT LINE BANG", 0x008080),
        (TokenKind::CommentBlock, "COMMENT BLOCK", 0x008000),
        (TokenKind::Number, "NUMBER", 0xFF8000),
        (TokenKind::String, "STRING", 0x808080),
        (TokenKind::StringEol, "STRING EOL", 0x808080),
        (TokenKind::Operator, "OPERATOR", 0x000080),
        (TokenKind::Identifier, "IDENTIFIER", 0x000000),
        (TokenKind::Keyword, "INSTRUCTION", 0x0000FF),
        (TokenKind::Keyword2, "STD OPERATOR", 0x0080C0),
        (TokenKind::Type, "ATTRIBUTE", 0x8080FF),
        (TokenKind::Type2, "STD FUNCTION", 0x0080FF),
        (TokenKind::Type3, "STD PACKAGE", 0x800000),
        (TokenKind::Type4, "STD TYPE", 0x8000FF),
        (TokenKind::Type5, "USER DEFINE", 0xB5E71F),
    ] {
        let resolved = vhdl
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn vhdl_state_resets_for_embedded_markup() {
    let mut state = LexState {
        vhdl_block_comment: true,
        ..LexState::default()
    };
    state.reset_embedded_code_state();
    assert!(!state.vhdl_block_comment);
    assert_eq!(state, LexState::default());
}
