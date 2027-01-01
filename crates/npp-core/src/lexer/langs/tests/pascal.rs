use super::*;

/// Serialize Pascal tests that read the process-wide `pascal_smart_highlighting`
/// option so they cannot observe another test's setting.
fn pascal_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static PASCAL_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    PASCAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
fn pascal_comments_and_directives() {
    let _lock = pascal_test_lock();
    let pascal = lexer("pascal");
    assert_eq!(
        lexer_kind(Language::from_name("pascal")),
        Some(LexerKind::Pascal)
    );
    assert_eq!(
        tokens_of(&pascal, "x := 1 { note } y"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Comment, "{ note }".to_string()),
            (TokenKind::Identifier, "y".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&pascal, "(* comment text *)"),
        vec![(TokenKind::Comment, "(* comment text *)".to_string())]
    );
    assert_eq!(
        tokens_of(&pascal, "// example line"),
        vec![(TokenKind::CommentLine, "// example line".to_string())]
    );
    assert_eq!(
        tokens_of(&pascal, "x := 1 // tail"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::CommentLine, "// tail".to_string()),
        ]
    );
    // Block comments do not nest; the first closer ends them.
    assert_eq!(
        tokens_of(&pascal, "{ a { b } c"),
        vec![
            (TokenKind::Comment, "{ a { b }".to_string()),
            (TokenKind::Identifier, "c".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&pascal, "(* a (* b *) c"),
        vec![
            (TokenKind::Comment, "(* a (* b *)".to_string()),
            (TokenKind::Identifier, "c".to_string()),
        ]
    );
    // `(*)` has no separate closing `*)`.
    assert_eq!(
        tokens_of(&pascal, "(*) x"),
        vec![(TokenKind::Comment, "(*) x".to_string())]
    );
    // Preprocessor directives `{$...}` and `(*$...*)`.
    assert_eq!(
        tokens_of(&pascal, "{$IFDEF xyz} code"),
        vec![
            (TokenKind::Preprocessor, "{$IFDEF xyz}".to_string()),
            (TokenKind::Identifier, "code".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&pascal, "(*$DEFINE xyz*) code"),
        vec![
            (TokenKind::Preprocessor2, "(*$DEFINE xyz*)".to_string()),
            (TokenKind::Identifier, "code".to_string()),
        ]
    );
}

#[test]
fn pascal_multiline_comments_and_directives() {
    let _lock = pascal_test_lock();
    let pascal = lexer("pascal");

    let line = "x := 1 { open";
    let (tokens, state) = pascal.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Comment, "{ open".to_string()),
        ]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::Comment);

    let (tokens, state) = pascal.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert_eq!(state.pascal_line_state, PascalLineState::Comment);

    let line = "still { inside";
    let (tokens, state) = pascal.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Comment, "still { inside".to_string())]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::Comment);

    let line = "close } y";
    let (tokens, state) = pascal.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Comment, "close }".to_string()),
            (TokenKind::Identifier, "y".to_string()),
        ]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::Default);

    let (tokens, state) = pascal.tokenize_line("(* open", LexState::default());
    assert_eq!(
        token_texts("(* open", &tokens),
        vec![(TokenKind::Comment, "(* open".to_string())]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::Comment2);
    let line = "close *) x";
    let (tokens, state) = pascal.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Comment, "close *)".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::Default);

    let (tokens, state) = pascal.tokenize_line("{$IFDEF X", LexState::default());
    assert_eq!(
        token_texts("{$IFDEF X", &tokens),
        vec![(TokenKind::Preprocessor, "{$IFDEF X".to_string())]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::Preprocessor);
    let line = "} code";
    let (tokens, state) = pascal.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Preprocessor, "}".to_string()),
            (TokenKind::Identifier, "code".to_string()),
        ]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::Default);

    let (_, state) = pascal.tokenize_line("(*$DEFINE x", LexState::default());
    assert_eq!(state.pascal_line_state, PascalLineState::Preprocessor2);
    let line = "*) code";
    let (tokens, state) = pascal.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Preprocessor2, "*)".to_string()),
            (TokenKind::Identifier, "code".to_string()),
        ]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::Default);
}

#[test]
fn pascal_strings_characters_and_multiline_strings() {
    let _lock = pascal_test_lock();
    let pascal = lexer("pascal");
    for line in ["'string'", "'it''s'", "'''hello'''", "''"] {
        assert_eq!(
            tokens_of(&pascal, line),
            vec![(TokenKind::String, line.to_string())],
            "{line}"
        );
    }
    assert_eq!(
        tokens_of(&pascal, "'unterminated"),
        vec![(TokenKind::StringEol, "'unterminated".to_string())]
    );
    let (_, state) = pascal.tokenize_line("'unterminated", LexState::default());
    assert_eq!(state, LexState::default());

    // Character literals (`#65`, `#$41`) end at the first non-hex character.
    assert_eq!(
        tokens_of(&pascal, "#65 #$41"),
        vec![
            (TokenKind::Char, "#65".to_string()),
            (TokenKind::Char, "#$41".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&pascal, "#13#10"),
        vec![
            (TokenKind::Char, "#13".to_string()),
            (TokenKind::Char, "#10".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&pascal, "#G"),
        vec![
            (TokenKind::Char, "#".to_string()),
            (TokenKind::Identifier, "G".to_string()),
        ]
    );

    // Triple quotes ending the line open a multiline string carried across
    // lines (and an even quote run is a normal string).
    let (tokens, state) = pascal.tokenize_line("'''", LexState::default());
    assert_eq!(
        token_texts("'''", &tokens),
        vec![(TokenKind::MultiLineString, "'''".to_string())]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::MultiLineString(3));

    let line = "triple-quoted ' text";
    let (tokens, state) = pascal.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::MultiLineString, line.to_string())]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::MultiLineString(3));

    let line = "  '''; x";
    let (tokens, state) = pascal.tokenize_line(line, state);
    // LexPascal skips the single character immediately after the closing
    // quote run, so the semicolon stays unstyled.
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::MultiLineString, "  '''".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::Default);

    // 5-quote variant requires at least 5 quotes at line start to close,
    // and allows triple quotes inside the body.
    let (tokens, state) = pascal.tokenize_line("'''''", LexState::default());
    assert_eq!(
        token_texts("'''''", &tokens),
        vec![(TokenKind::MultiLineString, "'''''".to_string())]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::MultiLineString(5));
    let line = "''' triple quotes allowed";
    let (tokens, state) = pascal.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::MultiLineString, line.to_string())]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::MultiLineString(5));
    let line = "''''';";
    let (tokens, state) = pascal.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::MultiLineString, "'''''".to_string())]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::Default);

    assert_eq!(
        tokens_of(&pascal, "''''"),
        vec![(TokenKind::String, "''''".to_string())]
    );

    // A closing quote run longer than the opening count consumes only the
    // opening count, leaves the next quote unstyled (skipped), and resumes
    // normal tokenization after it.
    let (_, state) = pascal.tokenize_line("'''", LexState::default());
    let line = "''''; x";
    let (tokens, state) = pascal.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::MultiLineString, "'''".to_string()),
            (TokenKind::Operator, ";".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    assert_eq!(state.pascal_line_state, PascalLineState::Default);
}

#[test]
fn pascal_numbers_and_operators() {
    let _lock = pascal_test_lock();
    let pascal = lexer("pascal");
    for line in ["123", "1.23", "1.23e2", "1.23E-2", "1.2e+3", "%1010"] {
        assert_eq!(
            tokens_of(&pascal, line),
            vec![(TokenKind::Number, line.to_string())],
            "{line}"
        );
    }
    for line in ["$123", "$ABCdef"] {
        assert_eq!(
            tokens_of(&pascal, line),
            vec![(TokenKind::HexNumber, line.to_string())],
            "{line}"
        );
    }
    assert_eq!(
        tokens_of(&pascal, "$123 $"),
        vec![
            (TokenKind::HexNumber, "$123".to_string()),
            (TokenKind::HexNumber, "$".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&pascal, "-123"),
        vec![
            (TokenKind::Operator, "-".to_string()),
            (TokenKind::Number, "123".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&pascal, "1..2"),
        vec![
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Number, "2".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&pascal, "123abc"),
        vec![
            (TokenKind::Number, "123".to_string()),
            (TokenKind::Identifier, "abc".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&pascal, "a := b + c;"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Identifier, "c".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
}

#[test]
fn pascal_keywords_and_smart_highlighting() {
    let _lock = pascal_test_lock();
    let pascal = lexer("pascal");
    assert!(pascal.pascal_smart_highlighting);
    assert_eq!(
        tokens_of(&pascal, "begin BEGIN Begin end END"),
        vec![
            (TokenKind::Keyword, "begin".to_string()),
            (TokenKind::Keyword, "BEGIN".to_string()),
            (TokenKind::Keyword, "Begin".to_string()),
            (TokenKind::Keyword, "end".to_string()),
            (TokenKind::Keyword, "END".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&pascal, "Foo.Bar foo_bar1"),
        vec![
            (TokenKind::Identifier, "Foo".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Identifier, "Bar".to_string()),
            (TokenKind::Identifier, "foo_bar1".to_string()),
        ]
    );

    // `read`, `write`, `default`, `stored` and `index` are only keywords in
    // their property/export contexts; otherwise they stay identifiers.
    assert_eq!(
        tokens_of(&pascal, "read write default stored index"),
        vec![
            (TokenKind::Identifier, "read".to_string()),
            (TokenKind::Identifier, "write".to_string()),
            (TokenKind::Identifier, "default".to_string()),
            (TokenKind::Identifier, "stored".to_string()),
            (TokenKind::Identifier, "index".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(
            &pascal,
            "property P: Integer index 1 read F default 0 write G;"
        ),
        vec![
            (TokenKind::Keyword, "property".to_string()),
            (TokenKind::Identifier, "P".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Identifier, "Integer".to_string()),
            (TokenKind::Keyword, "index".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Keyword, "read".to_string()),
            (TokenKind::Identifier, "F".to_string()),
            (TokenKind::Keyword, "default".to_string()),
            (TokenKind::Number, "0".to_string()),
            (TokenKind::Keyword, "write".to_string()),
            (TokenKind::Identifier, "G".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&pascal, "read index"),
        vec![
            (TokenKind::Identifier, "read".to_string()),
            (TokenKind::Identifier, "index".to_string()),
        ]
    );

    // Property state carries over lines until the terminating `;`.
    let (tokens, state) = pascal.tokenize_line("property Foo: Integer", LexState::default());
    assert_eq!(
        token_texts("property Foo: Integer", &tokens),
        vec![
            (TokenKind::Keyword, "property".to_string()),
            (TokenKind::Identifier, "Foo".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Identifier, "Integer".to_string()),
        ]
    );
    assert!(state.pascal_in_property);
    let line = "read F;";
    let (tokens, state) = pascal.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Keyword, "read".to_string()),
            (TokenKind::Identifier, "F".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert!(!state.pascal_in_property);

    // `name` (when configured as a keyword) is only highlighted in `exports`.
    let mut custom = lexer("pascal");
    custom.keywords.insert("name".to_string());
    assert_eq!(
        tokens_of(&custom, "name"),
        vec![(TokenKind::Identifier, "name".to_string())]
    );
    assert_eq!(
        tokens_of(&custom, "exports Foo name Bar; name"),
        vec![
            (TokenKind::Keyword, "exports".to_string()),
            (TokenKind::Identifier, "Foo".to_string()),
            (TokenKind::Keyword, "name".to_string()),
            (TokenKind::Identifier, "Bar".to_string()),
            (TokenKind::Operator, ";".to_string()),
            (TokenKind::Identifier, "name".to_string()),
        ]
    );

    // The process-wide option defaults on and can disable smart highlighting.
    set_pascal_smart_highlighting(false);
    let off = lexer("pascal");
    set_pascal_smart_highlighting(true);
    assert!(!off.pascal_smart_highlighting);
    assert_eq!(
        tokens_of(&off, "read index default"),
        vec![
            (TokenKind::Keyword, "read".to_string()),
            (TokenKind::Keyword, "index".to_string()),
            (TokenKind::Keyword, "default".to_string()),
        ]
    );
    let (_, state) = off.tokenize_line("property Foo", LexState::default());
    assert!(!state.pascal_in_property);
    assert_eq!(
        tokens_of(&lexer("pascal"), "read"),
        vec![(TokenKind::Identifier, "read".to_string())]
    );
}

#[test]
fn pascal_asm_styles_and_state() {
    let _lock = pascal_test_lock();
    let pascal = lexer("pascal");
    let line = "asm mov eax, 1 end";
    let (tokens, state) = pascal.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Keyword, "asm".to_string()),
            (TokenKind::Asm, "mov".to_string()),
            (TokenKind::Asm, "eax".to_string()),
            (TokenKind::Asm, ",".to_string()),
            (TokenKind::Asm, "1".to_string()),
            (TokenKind::Keyword, "end".to_string()),
        ]
    );
    assert!(!state.pascal_in_asm);

    // The block carries over lines; comments and directives inside still use
    // their own styles.
    let (tokens, state) = pascal.tokenize_line("asm", LexState::default());
    assert_eq!(
        token_texts("asm", &tokens),
        vec![(TokenKind::Keyword, "asm".to_string())]
    );
    assert!(state.pascal_in_asm);
    let line = "  mov eax, 1 { note } // tail";
    let (tokens, state) = pascal.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Asm, "mov".to_string()),
            (TokenKind::Asm, "eax".to_string()),
            (TokenKind::Asm, ",".to_string()),
            (TokenKind::Asm, "1".to_string()),
            (TokenKind::Comment, "{ note }".to_string()),
            (TokenKind::CommentLine, "// tail".to_string()),
        ]
    );
    assert!(state.pascal_in_asm);

    // `@end` does not leave inline assembly mode; a plain `end` does.
    let line = "mov @end";
    let (tokens, state) = pascal.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Asm, "mov".to_string()),
            (TokenKind::Asm, "@".to_string()),
            (TokenKind::Asm, "end".to_string()),
        ]
    );
    assert!(state.pascal_in_asm);
    let line = "end;";
    let (tokens, state) = pascal.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Keyword, "end".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert!(!state.pascal_in_asm);
}

#[test]
fn pascal_styles_resolve() {
    let _lock = pascal_test_lock();
    let table = crate::style::StyleTable::embedded();
    let pascal = table.lexer("pascal").expect("pascal styles");
    for (kind, name, color) in [
        (TokenKind::Default, "DEFAULT", 0x808080),
        (TokenKind::Identifier, "IDENTIFIER", 0x000000),
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::CommentLine, "COMMENT LINE", 0x008000),
        (TokenKind::Preprocessor, "PREPROCESSOR", 0x804000),
        (TokenKind::Preprocessor2, "PREPROCESSOR2", 0x804000),
        (TokenKind::Number, "NUMBER", 0xFF8000),
        (TokenKind::HexNumber, "HEX NUMBER", 0xFF8000),
        (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
        (TokenKind::String, "STRING", 0x808080),
        (TokenKind::Char, "CHARACTER", 0x808080),
        (TokenKind::Operator, "OPERATOR", 0x000080),
        (TokenKind::Asm, "ASM", 0x000000),
        (TokenKind::MultiLineString, "MULTILINESTRING", 0x808080),
    ] {
        let resolved = pascal
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
    // The bundled pascal table has no STRING EOL WordsStyle.
    assert!(pascal.style_for_kind(TokenKind::StringEol).is_none());
    assert_eq!(
        lexer_kind(Language::from_name("pascal")),
        Some(LexerKind::Pascal)
    );
}

#[test]
fn pascal_state_resets_for_embedded_markup() {
    let _lock = pascal_test_lock();
    let pascal = lexer("pascal");
    let (_, mut state) = pascal.tokenize_line("asm { open", LexState::default());
    assert!(state.pascal_in_asm);
    assert_eq!(state.pascal_line_state, PascalLineState::Comment);
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());

    let (_, mut state) = pascal.tokenize_line("property Foo", LexState::default());
    assert!(state.pascal_in_property);
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());

    let (_, mut state) = pascal.tokenize_line("'''", LexState::default());
    assert_eq!(state.pascal_line_state, PascalLineState::MultiLineString(3));
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());

    let line = "x := 1";
    let (tokens, state) = pascal.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
}
