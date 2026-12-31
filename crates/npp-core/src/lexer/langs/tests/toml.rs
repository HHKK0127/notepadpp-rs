use super::*;

#[test]
fn toml_tables_keys_and_operators() {
    let toml = lexer("toml");
    assert_eq!(
        tokens_of(&toml, "[table-1]"),
        vec![(TokenKind::Table, "[table-1]".to_string())]
    );
    assert_eq!(
        tokens_of(&toml, "  [[products]]  # empty"),
        vec![
            (TokenKind::Table, "[[products]]".to_string()),
            (TokenKind::CommentLine, "# empty".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, "[ dog.\"tater.man\" ]"),
        vec![(TokenKind::Table, "[ dog.\"tater.man\" ]".to_string())]
    );
    assert_eq!(
        tokens_of(&toml, "\"127.0.0.1\" = \"value\""),
        vec![
            (TokenKind::Key, "\"127.0.0.1\"".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "\"value\"".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, "'key2' = \"value\""),
        vec![
            (TokenKind::Key, "'key2'".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "\"value\"".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, "site.\"google.com\" = true"),
        vec![
            (TokenKind::Key, "site".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Key, "\"google.com\"".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Keyword, "true".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, "fruit . color = \"yellow\"  # c"),
        vec![
            (TokenKind::Key, "fruit".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Key, "color".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "\"yellow\"".to_string()),
            (TokenKind::CommentLine, "# c".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, "1234 = \"value\""),
        vec![
            (TokenKind::Key, "1234".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "\"value\"".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, "bare-key_1 = 1"),
        vec![
            (TokenKind::Key, "bare-key_1".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, "invalid"),
        vec![(TokenKind::Key, "invalid".to_string())]
    );
    assert_eq!(
        tokens_of(&toml, "true = false"),
        vec![
            (TokenKind::Key, "true".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Keyword, "false".to_string()),
        ]
    );
}

#[test]
fn toml_strings_and_escapes() {
    let toml = lexer("toml");
    assert_eq!(
        tokens_of(&toml, r#"str = "a\nb\"c""#),
        vec![
            (TokenKind::Key, "str".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "\"a".to_string()),
            (TokenKind::EscapeChar, "\\n".to_string()),
            (TokenKind::String, "b".to_string()),
            (TokenKind::EscapeChar, "\\\"".to_string()),
            (TokenKind::String, "c\"".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, r#"esc = "\x41\u00E9\U0001F600""#),
        vec![
            (TokenKind::Key, "esc".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "\"".to_string()),
            (TokenKind::EscapeChar, "\\x41".to_string()),
            (TokenKind::EscapeChar, "\\u00E9".to_string()),
            (TokenKind::EscapeChar, "\\U0001F600".to_string()),
            (TokenKind::String, "\"".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, r#"winpath = 'C:\Users\nodejs'"#),
        vec![
            (TokenKind::Key, "winpath".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Char, r#"'C:\Users\nodejs'"#.to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, r#"s = """are the same""""#),
        vec![
            (TokenKind::Key, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::TripleDouble, r#""""are the same""""#.to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, "s = '''type'''"),
        vec![
            (TokenKind::Key, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::TripleSingle, "'''type'''".to_string()),
        ]
    );
    // Unterminated single-line strings are STRING EOL and reset next line.
    let (tokens, state) = toml.tokenize_line("key = \"unterminated", LexState::default());
    assert_eq!(
        token_texts("key = \"unterminated", &tokens),
        vec![
            (TokenKind::Key, "key".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::StringEol, "\"unterminated".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
    let (tokens, state) = toml.tokenize_line("key = 'other", LexState::default());
    assert_eq!(
        token_texts("key = 'other", &tokens),
        vec![
            (TokenKind::Key, "key".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::StringEol, "'other".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn toml_invalid_escapes_are_errors() {
    let toml = lexer("toml");
    for line in [
        r#"s = "\q""#,
        r#"s = "\x4""#,
        r#"s = "\u12""#,
        r#"s = "\U1234""#,
    ] {
        let kinds = tokens_of(&toml, line);
        assert!(
            kinds.iter().any(|(kind, _)| *kind == TokenKind::Error),
            "{line}: {kinds:?}"
        );
        assert!(
            !kinds.iter().any(|(kind, _)| *kind == TokenKind::EscapeChar),
            "{line}: {kinds:?}"
        );
    }
}

#[test]
fn toml_multiline_continuation_trims_leading_whitespace() {
    let toml = lexer("toml");
    let first = "s = \"\"\"line1\\";
    let (_, state) = toml.tokenize_line(first, LexState::default());
    assert!(state.in_triple);
    assert!(state.toml_trim_indent);
    let second = "    line2";
    let (tokens, state) = toml.tokenize_line(second, state);
    assert_eq!(
        token_texts(second, &tokens),
        vec![(TokenKind::TripleDouble, "line2".to_string())]
    );
    assert!(state.in_triple);
}

#[test]
fn toml_multiline_strings() {
    let toml = lexer("toml");
    let first = "s = \"\"\"line1\\";
    let (tokens, state) = toml.tokenize_line(first, LexState::default());
    assert_eq!(
        token_texts(first, &tokens),
        vec![
            (TokenKind::Key, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::TripleDouble, "\"\"\"line1\\".to_string()),
        ]
    );
    assert_eq!(state.in_string, Some('"'));
    assert!(state.in_triple);

    let second = "line2\\nline3";
    let (tokens, state) = toml.tokenize_line(second, state);
    assert_eq!(
        token_texts(second, &tokens),
        vec![
            (TokenKind::TripleDouble, "line2".to_string()),
            (TokenKind::EscapeChar, "\\n".to_string()),
            (TokenKind::TripleDouble, "line3".to_string()),
        ]
    );
    assert!(state.in_triple);

    let third = "last\"\"\" # done";
    let (tokens, state) = toml.tokenize_line(third, state);
    assert_eq!(
        token_texts(third, &tokens),
        vec![
            (TokenKind::TripleDouble, "last\"\"\"".to_string()),
            (TokenKind::CommentLine, "# done".to_string()),
        ]
    );
    assert_eq!(state.in_string, None);
    assert!(!state.in_triple);

    let (tokens, state) = toml.tokenize_line("raw = '''line", LexState::default());
    assert_eq!(
        token_texts("raw = '''line", &tokens),
        vec![
            (TokenKind::Key, "raw".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::TripleSingle, "'''line".to_string()),
        ]
    );
    assert_eq!(state.in_string, Some('\''));
    assert!(state.in_triple);
    let second = "it's '' ok";
    let (tokens, state) = toml.tokenize_line(second, state);
    assert_eq!(
        token_texts(second, &tokens),
        vec![(TokenKind::TripleSingle, "it's '' ok".to_string())]
    );
    assert!(state.in_triple);
    let third = "end'''";
    let (tokens, state) = toml.tokenize_line(third, state);
    assert_eq!(
        token_texts(third, &tokens),
        vec![(TokenKind::TripleSingle, "end'''".to_string())]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn toml_numbers_datetimes_keywords_and_identifiers() {
    let toml = lexer("toml");
    for (line, text) in [
        ("int = 42", "42"),
        ("hex = 0xDEAD_BEEF", "0xDEAD_BEEF"),
        ("oct = 0o755", "0o755"),
        ("bin = 0b1101", "0b1101"),
        ("flt = 3.1415", "3.1415"),
        ("exp = 6.626e-34", "6.626e-34"),
        ("sep = 1_000_000", "1_000_000"),
    ] {
        let kinds = tokens_of(&toml, line);
        assert!(
            kinds.contains(&(TokenKind::Number, text.to_string())),
            "{line}: {kinds:?}"
        );
    }
    assert_eq!(
        tokens_of(&toml, "neg = -17"),
        vec![
            (TokenKind::Key, "neg".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Operator, "-".to_string()),
            (TokenKind::Number, "17".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, "pos = +99"),
        vec![
            (TokenKind::Key, "pos".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Number, "99".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, "sf = +inf"),
        vec![
            (TokenKind::Key, "sf".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Keyword, "inf".to_string()),
        ]
    );
    for (line, word) in [
        ("bool1 = true", "true"),
        ("bool2 = false", "false"),
        ("n = nan", "nan"),
        ("i = inf", "inf"),
    ] {
        let kinds = tokens_of(&toml, line);
        assert!(
            kinds.contains(&(TokenKind::Keyword, word.to_string())),
            "{line}: {kinds:?}"
        );
    }
    assert_eq!(
        tokens_of(&toml, "key = identifier"),
        vec![
            (TokenKind::Key, "key".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "identifier".to_string()),
        ]
    );
    for (line, text) in [
        ("odt = 1979-05-27T07:32:00Z", "1979-05-27T07:32:00Z"),
        (
            "odt = 1979-05-27 00:32:00-07:00",
            "1979-05-27 00:32:00-07:00",
        ),
        (
            "ldt = 1979-05-27T00:32:00.999999",
            "1979-05-27T00:32:00.999999",
        ),
        ("ld = 1979-05-27", "1979-05-27"),
        ("lt = 07:32:00", "07:32:00"),
        ("lt = 00:32:00.999999", "00:32:00.999999"),
    ] {
        let kinds = tokens_of(&toml, line);
        assert!(
            kinds.contains(&(TokenKind::Datetime, text.to_string())),
            "{line}: {kinds:?}"
        );
    }
    assert_eq!(
        tokens_of(&toml, "ld = 1979-05-27 # date"),
        vec![
            (TokenKind::Key, "ld".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Datetime, "1979-05-27".to_string()),
            (TokenKind::CommentLine, "# date".to_string()),
        ]
    );
}

#[test]
fn toml_arrays_inline_tables_and_crlf() {
    let toml = lexer("toml");
    assert_eq!(
        tokens_of(
            &toml,
            "arr = [ 1, 2, { name = \"x\", nested = { a = true } } ]"
        ),
        vec![
            (TokenKind::Key, "arr".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Number, "2".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Key, "name".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "\"x\"".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Key, "nested".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Key, "a".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Keyword, "true".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, "cfg = { a.b = 1, \"c.d\" = 2, 'e' = 3 }"),
        vec![
            (TokenKind::Key, "cfg".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Key, "a".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Key, "b".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Key, "\"c.d\"".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "2".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Key, "'e'".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "3".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );

    let line1 = "points = [ { x = 1, y = 2 },\r";
    let (tokens, state) = toml.tokenize_line(line1, LexState::default());
    let kinds = token_texts(line1, &tokens);
    for expected in [
        (TokenKind::Key, "points".to_string()),
        (TokenKind::Key, "x".to_string()),
        (TokenKind::Key, "y".to_string()),
        (TokenKind::Number, "1".to_string()),
    ] {
        assert!(kinds.contains(&expected), "{kinds:?}");
    }
    assert!(
        !kinds.iter().any(|(_, text)| text.contains('\r')),
        "{kinds:?}"
    );
    assert_eq!(state.toml_brace_depth, 1);

    let line2 = "           { x = 7, y = 8 } ]\r";
    let (tokens, state) = toml.tokenize_line(line2, state);
    let kinds = token_texts(line2, &tokens);
    for expected in [
        (TokenKind::Key, "x".to_string()),
        (TokenKind::Key, "y".to_string()),
        (TokenKind::Number, "7".to_string()),
        (TokenKind::Number, "8".to_string()),
    ] {
        assert!(kinds.contains(&expected), "{kinds:?}");
    }
    assert!(!kinds.iter().any(|(_, text)| text.contains('\r')));
    assert_eq!(state, LexState::default());

    let (tokens, state) = toml.tokenize_line("key = \"value\"\r", LexState::default());
    assert_eq!(
        token_texts("key = \"value\"\r", &tokens),
        vec![
            (TokenKind::Key, "key".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "\"value\"".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
    let (tokens, _) = toml.tokenize_line("[t]\r", LexState::default());
    assert_eq!(
        token_texts("[t]\r", &tokens),
        vec![(TokenKind::Table, "[t]".to_string())]
    );
    let (tokens, _) = toml.tokenize_line("# note\r", LexState::default());
    assert_eq!(
        token_texts("# note\r", &tokens),
        vec![(TokenKind::CommentLine, "# note".to_string())]
    );
}

#[test]
fn toml_invalid_input_and_state_reset() {
    let toml = lexer("toml");
    assert_eq!(
        tokens_of(&toml, "~~~~ = true # invalid"),
        vec![
            (TokenKind::Error, "~~~~ = true".to_string()),
            (TokenKind::CommentLine, "# invalid".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, "key = ~~~"),
        vec![
            (TokenKind::Key, "key".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Error, "~~~".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&toml, "[unclosed"),
        vec![(TokenKind::Table, "[unclosed".to_string())]
    );

    let mut state = LexState {
        in_string: Some('"'),
        in_triple: true,
        toml_brace_depth: 2,
        ..LexState::default()
    };
    state.reset_embedded_code_state();
    assert_eq!(state.in_string, None);
    assert!(!state.in_triple);
    assert_eq!(state.toml_brace_depth, 0);
    assert_eq!(LexState::default().toml_brace_depth, 0);
}

#[test]
fn toml_styles_resolve() {
    let table = crate::style::StyleTable::embedded();
    let toml = table.lexer("toml").expect("toml styles");
    for (kind, style, color) in [
        (TokenKind::CommentLine, "COMMENT", 0x008000),
        (TokenKind::Identifier, "IDENTIFIER", 0x000000),
        (TokenKind::Keyword, "KEYWORD", 0x8000FF),
        (TokenKind::Number, "NUMBER", 0xFF0000),
        (TokenKind::Table, "TABLE", 0x804000),
        (TokenKind::Key, "KEY", 0x0000FF),
        (TokenKind::Error, "ERROR", 0xFFFF80),
        (TokenKind::Operator, "OPERATOR", 0x808000),
        (TokenKind::Char, "STRING SQ", 0x808080),
        (TokenKind::String, "STRING DQ", 0x808080),
        (TokenKind::TripleSingle, "TRIPLE STRING SQ", 0x808080),
        (TokenKind::TripleDouble, "TRIPLE STRING DQ", 0x808080),
        (TokenKind::EscapeChar, "ESCAPE CHAR", 0x8080FF),
        (TokenKind::Datetime, "DATETIME", 0xFF8040),
    ] {
        let resolved = toml
            .style_for_kind(kind)
            .expect("style for toml token kind");
        assert_eq!(resolved.name, style, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn toml_override_leaves_other_languages_alone() {
    assert_eq!(langs::explicit_kind("ini"), Some(LexerKind::Props));
    let ini = lexer("ini");
    let (tokens, _) = ini.tokenize_line("[section]", LexState::default());
    assert!(tokens.iter().all(|token| token.kind != TokenKind::Table));
    assert_eq!(tokens, vec![Token::new(0, 9, TokenKind::Section)]);
    let sh = lexer("bash");
    assert_eq!(
        tokens_of(&sh, "# note"),
        vec![(TokenKind::CommentLine, "# note".to_string())]
    );
}
