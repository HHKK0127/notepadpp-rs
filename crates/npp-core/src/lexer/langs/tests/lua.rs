use super::*;

#[test]
fn lua_long_strings() {
    let lexer = lexer("lua");
    let kinds = tokens_of(&lexer, "local s = [[a ]]");
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::LiteralString && s == "[[a ]]"),
        "{kinds:?}"
    );
    // `[==[` opens a level-3 long string that carries across lines.
    let (_, state) = lexer.tokenize_line("local t = [==[open", LexState::default());
    assert_eq!(state.in_long_bracket, 3);
    let (tokens, state) = lexer.tokenize_line("body ]==] done", state);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::LiteralString),
        "{tokens:?}"
    );
    assert_eq!(state.in_long_bracket, 0);
}

#[test]
fn lua_comments_and_long_brackets() {
    let lua = lexer("lua");
    assert_eq!(lexer_kind(Language::from_name("lua")), Some(LexerKind::Lua));
    assert_eq!(
        tokens_of(&lua, "-- note"),
        vec![(TokenKind::CommentLine, "-- note".to_string())]
    );
    assert_eq!(
        tokens_of(&lua, "#!/usr/bin/env lua"),
        vec![(TokenKind::CommentLine, "#!/usr/bin/env lua".to_string())]
    );
    // `---` starts a doc comment run that continues across blank lines
    // until code is seen.
    let (tokens, state) = lua.tokenize_line("--- doc", LexState::default());
    assert_eq!(
        token_texts("--- doc", &tokens),
        vec![(TokenKind::CommentDoc, "--- doc".to_string())]
    );
    assert!(state.lua_doc_comment);
    let (tokens, state) = lua.tokenize_line("-- still doc", state);
    assert_eq!(
        token_texts("-- still doc", &tokens),
        vec![(TokenKind::CommentDoc, "-- still doc".to_string())]
    );
    assert!(state.lua_doc_comment);
    let (tokens, state) = lua.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert!(state.lua_doc_comment);
    let (tokens, state) = lua.tokenize_line("2 -- code breaks doc", state);
    assert_eq!(
        token_texts("2 -- code breaks doc", &tokens),
        vec![
            (TokenKind::Number, "2".to_string()),
            (TokenKind::CommentLine, "-- code breaks doc".to_string()),
        ]
    );
    assert!(!state.lua_doc_comment);

    // Block comments with level-1 and level-2 long brackets.
    let (tokens, state) = lua.tokenize_line("--[[ block", LexState::default());
    assert_eq!(
        token_texts("--[[ block", &tokens),
        vec![(TokenKind::Comment, "--[[ block".to_string())]
    );
    assert_eq!(state.in_long_bracket, 1);
    assert!(state.in_block_comment);
    let (tokens, state) = lua.tokenize_line("body", state);
    assert_eq!(
        token_texts("body", &tokens),
        vec![(TokenKind::Comment, "body".to_string())]
    );
    assert!(state.in_block_comment);
    let (tokens, state) = lua.tokenize_line("]] tail", state);
    assert_eq!(
        token_texts("]] tail", &tokens),
        vec![
            (TokenKind::Comment, "]]".to_string()),
            (TokenKind::Identifier, "tail".to_string()),
        ]
    );
    assert_eq!(state.in_long_bracket, 0);
    assert!(!state.in_block_comment);

    let (tokens, state) = lua.tokenize_line("--[=[ a ]] b ]=] tail", LexState::default());
    assert_eq!(
        token_texts("--[=[ a ]] b ]=] tail", &tokens),
        vec![
            (TokenKind::Comment, "--[=[ a ]] b ]=]".to_string()),
            (TokenKind::Identifier, "tail".to_string()),
        ]
    );
    assert_eq!(state.in_long_bracket, 0);
    let (tokens, state) = lua.tokenize_line("--[==[ a ]=] b ]==] tail", LexState::default());
    assert_eq!(
        token_texts("--[==[ a ]=] b ]==] tail", &tokens),
        vec![
            (TokenKind::Comment, "--[==[ a ]=] b ]==]".to_string()),
            (TokenKind::Identifier, "tail".to_string()),
        ]
    );
    assert_eq!(state.in_long_bracket, 0);
    assert_eq!(
        tokens_of(&lua, "--[ not block"),
        vec![(TokenKind::CommentLine, "--[ not block".to_string())]
    );

    // `$` at column 0 is the obsolete preprocessor style.
    assert_eq!(
        tokens_of(&lua, "$if"),
        vec![(TokenKind::Preprocessor, "$if".to_string())]
    );
    assert_eq!(
        tokens_of(&lua, "  $if"),
        vec![(TokenKind::Keyword, "if".to_string())]
    );
}

#[test]
fn lua_strings_and_escapes() {
    let lua = lexer("lua");
    assert_eq!(
        tokens_of(&lua, r#"x = "a\"b""#),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, r#""a\"b""#.to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&lua, r"x = 'it\'s'"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Char, r"'it\'s'".to_string()),
        ]
    );
    let (tokens, state) = lua.tokenize_line(r#""oops"#, LexState::default());
    assert_eq!(
        token_texts(r#""oops"#, &tokens),
        vec![(TokenKind::StringEol, r#""oops"#.to_string())]
    );
    assert_eq!(state.in_string, None);
    assert!(!state.lua_string_ws);

    // Backslash-newline continues a quoted string on the next line.
    let line = "\"open\\";
    let (tokens, state) = lua.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, line.to_string())]
    );
    assert_eq!(state.in_string, Some('"'));
    assert!(!state.lua_string_ws);
    let line = r#"close" tail"#;
    let (tokens, state) = lua.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::String, r#"close""#.to_string()),
            (TokenKind::Identifier, "tail".to_string()),
        ]
    );
    assert_eq!(state.in_string, None);

    let line = "'a\\";
    let (tokens, state) = lua.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Char, line.to_string())]
    );
    assert_eq!(state.in_string, Some('\''));
    let line = "b'";
    let (tokens, state) = lua.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Char, "b'".to_string())]
    );
    assert_eq!(state.in_string, None);

    // `\z` skips whitespace including newlines until a non-space char.
    let line = r#""a\z  "#;
    let (tokens, state) = lua.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, line.to_string())]
    );
    assert_eq!(state.in_string, Some('"'));
    assert!(state.lua_string_ws);
    let line = r#"  b""#;
    let (tokens, state) = lua.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, line.to_string())]
    );
    assert_eq!(state.in_string, None);
    assert!(!state.lua_string_ws);
    let line = r#""a\z b"#;
    let (tokens, state) = lua.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::StringEol, line.to_string())]
    );
    assert_eq!(state.in_string, None);
}

#[test]
fn lua_long_strings_levels_and_multiline() {
    let lua = lexer("lua");
    assert_eq!(
        tokens_of(&lua, "local s = [[a ]]"),
        vec![
            (TokenKind::Keyword, "local".to_string()),
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::LiteralString, "[[a ]]".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&lua, "x = [=[a ]=]"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::LiteralString, "[=[a ]=]".to_string()),
        ]
    );
    // A mismatched close delimiter does not end the long string.
    assert_eq!(
        tokens_of(&lua, "[[a ]=] b]]"),
        vec![(TokenKind::LiteralString, "[[a ]=] b]]".to_string())]
    );
    // `[==[` carries level 3 across lines; the closing level must match.
    let line = "local t = [==[open";
    let (tokens, state) = lua.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Keyword, "local".to_string()),
            (TokenKind::Identifier, "t".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::LiteralString, "[==[open".to_string()),
        ]
    );
    assert_eq!(state.in_long_bracket, 3);
    assert!(!state.in_block_comment);
    let line = "body ]==] done";
    let (tokens, state) = lua.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::LiteralString, "body ]==]".to_string()),
            (TokenKind::Identifier, "done".to_string()),
        ]
    );
    assert_eq!(state.in_long_bracket, 0);
    assert_eq!(
        tokens_of(&lua, "[x]"),
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&lua, "[=x"),
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
}

#[test]
fn lua_keywords_numbers_operators_and_labels() {
    let lua = lexer("lua");
    for number in ["42", "3.14", ".5", "0xFF", "1e-3", "1.5E+2", "0x1.8p-1"] {
        assert_eq!(
            tokens_of(&lua, number),
            vec![(TokenKind::Number, number.to_string())],
            "{number}"
        );
    }
    assert_eq!(
        tokens_of(&lua, "and"),
        vec![(TokenKind::Keyword, "and".to_string())]
    );
    assert_eq!(
        tokens_of(&lua, "print"),
        vec![(TokenKind::Keyword2, "print".to_string())]
    );
    // Dotted library names match the longest keyword-list entry.
    assert_eq!(
        tokens_of(&lua, "string.byte"),
        vec![(TokenKind::Type, "string.byte".to_string())]
    );
    assert_eq!(
        tokens_of(&lua, "coroutine.create"),
        vec![(TokenKind::Type2, "coroutine.create".to_string())]
    );
    assert_eq!(
        tokens_of(&lua, "math.ab"),
        vec![
            (TokenKind::Keyword2, "math".to_string()),
            (TokenKind::Identifier, ".ab".to_string()),
        ]
    );
    // Colon chains that do not match any keyword list are one identifier.
    assert_eq!(
        tokens_of(&lua, "foo.bar"),
        vec![(TokenKind::Identifier, "foo.bar".to_string())]
    );
    // A later keyword segment cannot be mixed into an identifier.
    assert_eq!(
        tokens_of(&lua, "foo.if"),
        vec![
            (TokenKind::Identifier, "foo".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Keyword, "if".to_string()),
        ]
    );

    let mut custom = lexer("lua");
    custom.types3.insert("u3".to_string());
    custom.types4.insert("u4".to_string());
    for (index, word) in ["s1", "s2", "s3", "s4"].into_iter().enumerate() {
        custom.substyles[index].insert(word.to_string());
    }
    assert_eq!(
        tokens_of(&custom, "u3"),
        vec![(TokenKind::Type3, "u3".to_string())]
    );
    assert_eq!(
        tokens_of(&custom, "u4"),
        vec![(TokenKind::Type4, "u4".to_string())]
    );
    for (index, word) in ["s1", "s2", "s3", "s4"].into_iter().enumerate() {
        assert_eq!(
            tokens_of(&custom, word),
            vec![(TokenKind::Substyle(index as u8 + 1), word.to_string())],
            "{word}"
        );
    }

    assert_eq!(
        tokens_of(&lua, "x = a + b * c"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "*".to_string()),
            (TokenKind::Identifier, "c".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&lua, "#t"),
        vec![
            (TokenKind::Operator, "#".to_string()),
            (TokenKind::Identifier, "t".to_string()),
        ]
    );

    assert_eq!(
        tokens_of(&lua, "::label::"),
        vec![(TokenKind::Label, "::label::".to_string())]
    );
    assert_eq!(
        tokens_of(&lua, ":: label ::"),
        vec![
            (TokenKind::Label, "::".to_string()),
            (TokenKind::Label, "label".to_string()),
            (TokenKind::Label, "::".to_string()),
        ]
    );
    let keyword_label = tokens_of(&lua, "::if::");
    assert!(
        !keyword_label
            .iter()
            .any(|(kind, _)| *kind == TokenKind::Label),
        "{keyword_label:?}"
    );
    assert!(
        keyword_label.contains(&(TokenKind::Keyword, "if".to_string())),
        "{keyword_label:?}"
    );
    assert_eq!(
        tokens_of(&lua, "goto label"),
        vec![
            (TokenKind::Keyword, "goto".to_string()),
            (TokenKind::Label, "label".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&lua, "goto end"),
        vec![
            (TokenKind::Keyword, "goto".to_string()),
            (TokenKind::Keyword, "end".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&lua, "goto"),
        vec![(TokenKind::Keyword, "goto".to_string())]
    );
    assert_eq!(
        tokens_of(&lua, "::label"),
        vec![
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Identifier, "label".to_string()),
        ]
    );
}

#[test]
fn lua_styles_resolve() {
    let table = crate::style::StyleTable::embedded();
    let lua = table.lexer("lua").expect("lua styles");
    for (kind, name, color) in [
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::CommentLine, "COMMENT LINE", 0x008000),
        (TokenKind::CommentDoc, "COMMENT DOC", 0x008080),
        (TokenKind::LiteralString, "LITERAL STRING", 0x95004A),
        (TokenKind::Preprocessor, "PREPROCESSOR", 0x804000),
        (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
        (TokenKind::Number, "NUMBER", 0xFF8000),
        (TokenKind::String, "STRING", 0x808080),
        (TokenKind::Char, "CHARACTER", 0x808080),
        (TokenKind::Operator, "OPERATOR", 0x000080),
        (TokenKind::Keyword2, "FUNC1", 0x0080C0),
        (TokenKind::Type, "FUNC2", 0x8000FF),
        (TokenKind::Type2, "FUNC3", 0x0000A0),
        (TokenKind::Type3, "USER KEYWORDS 1", 0x0000A0),
        (TokenKind::Type4, "USER KEYWORDS 2", 0x0000A0),
        (TokenKind::Type5, "USER KEYWORDS 3", 0x0000A0),
        (TokenKind::Type6, "USER KEYWORDS 4", 0x0000A0),
        (TokenKind::Substyle(1), "USER KEYWORDS 5", 0x000000),
        (TokenKind::Substyle(2), "USER KEYWORDS 6", 0x000000),
        (TokenKind::Substyle(3), "USER KEYWORDS 7", 0x000000),
        (TokenKind::Substyle(4), "USER KEYWORDS 8", 0x000000),
        (TokenKind::Identifier, "IDENTIFIER", 0x000000),
        (TokenKind::Label, "LABEL", 0x808000),
    ] {
        let resolved = lua
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
    // The bundled lua table has no STRING EOL WordsStyle.
    assert!(lua.style_for_kind(TokenKind::StringEol).is_none());
}

#[test]
fn lua_state_resets_for_embedded_markup() {
    let lua = lexer("lua");
    let (_, mut state) = lua.tokenize_line("--[[ open", LexState::default());
    assert!(state.in_block_comment);
    assert_eq!(state.in_long_bracket, 1);
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());

    let (_, mut state) = lua.tokenize_line("--- doc", LexState::default());
    assert!(state.lua_doc_comment);
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());

    let line = "\"open\\";
    let (_, mut state) = lua.tokenize_line(line, LexState::default());
    assert_eq!(state.in_string, Some('"'));
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());

    let line = r#""a\z "#;
    let (_, mut state) = lua.tokenize_line(line, LexState::default());
    assert!(state.lua_string_ws);
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
}
