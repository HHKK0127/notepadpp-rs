use super::*;

#[test]
fn caml_kind_keywords_tags_and_identifiers() {
    assert_eq!(
        lexer_kind(Language::from_name("caml")),
        Some(LexerKind::Caml)
    );
    let caml = lexer("caml");
    assert_eq!(
        tokens_of(&caml, "let x = 1 in"),
        vec![
            (TokenKind::Keyword, "let".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Keyword, "in".to_string()),
        ]
    );
    // instre1, instre2 (option/Some/...) and type1 resolve to their classes;
    // matching is case-sensitive like LexCaml's WordList::InList.
    assert_eq!(
        tokens_of(&caml, "Some option array int string bool"),
        vec![
            (TokenKind::Keyword2, "Some".to_string()),
            (TokenKind::Keyword2, "option".to_string()),
            (TokenKind::Type, "array".to_string()),
            (TokenKind::Type, "int".to_string()),
            (TokenKind::Type, "string".to_string()),
            (TokenKind::Type, "bool".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&caml, "Let SOME Array"),
        vec![
            (TokenKind::Identifier, "Let".to_string()),
            (TokenKind::Identifier, "SOME".to_string()),
            (TokenKind::Identifier, "Array".to_string()),
        ]
    );
    // A lone `_` is a keyword; primes continue identifiers.
    assert_eq!(
        tokens_of(&caml, "_ x' foo'bar letx"),
        vec![
            (TokenKind::Keyword, "_".to_string()),
            (TokenKind::Identifier, "x'".to_string()),
            (TokenKind::Identifier, "foo'bar".to_string()),
            (TokenKind::Identifier, "letx".to_string()),
        ]
    );
    // OCaml polymorphic variant tags start with a backtick followed by an
    // identifier start char and continue through digits/apostrophes.
    assert_eq!(
        tokens_of(&caml, "`Tag `A1'"),
        vec![
            (TokenKind::TagName, "`Tag".to_string()),
            (TokenKind::TagName, "`A1'".to_string()),
        ]
    );
    // A backtick before a digit is ignored, leaving the number.
    assert_eq!(
        tokens_of(&caml, "`1"),
        vec![(TokenKind::Number, "1".to_string())]
    );
    // OCaml line-number directives (`#` + digits) are LINENUM; `#` alone is
    // an operator.
    assert_eq!(
        tokens_of(&caml, "#12 # 34"),
        vec![
            (TokenKind::LineNum, "#12".to_string()),
            (TokenKind::Operator, "#".to_string()),
            (TokenKind::Number, "34".to_string()),
        ]
    );
}

#[test]
fn caml_operators_and_no_line_comments() {
    let caml = lexer("caml");
    assert_eq!(
        tokens_of(&caml, "f x -> y"),
        vec![
            (TokenKind::Identifier, "f".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "->".to_string()),
            (TokenKind::Identifier, "y".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&caml, "a::b"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "::".to_string()),
            (TokenKind::Identifier, "b".to_string()),
        ]
    );
    // `()` and `[]` are promoted to keyword tokens; spaced brackets and `(+)`
    // remain operators.
    assert_eq!(
        tokens_of(&caml, "()"),
        vec![(TokenKind::Keyword, "()".to_string())]
    );
    assert_eq!(
        tokens_of(&caml, "[]"),
        vec![(TokenKind::Keyword, "[]".to_string())]
    );
    assert_eq!(
        tokens_of(&caml, "( )"),
        vec![
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&caml, "(+)"),
        vec![(TokenKind::Operator, "(+)".to_string())]
    );
    // `)`/`]`/`}`/`;`/`,` terminate an operator inclusively.
    assert_eq!(
        tokens_of(&caml, "x);y"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, ");".to_string()),
            (TokenKind::Identifier, "y".to_string()),
        ]
    );
    // LexCaml has no line-comment syntax; `//` and `--` are operators.
    assert_eq!(
        tokens_of(&caml, "// note"),
        vec![
            (TokenKind::Operator, "//".to_string()),
            (TokenKind::Identifier, "note".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&caml, "-- note"),
        vec![
            (TokenKind::Operator, "--".to_string()),
            (TokenKind::Identifier, "note".to_string()),
        ]
    );
    // A leading `.` is an operator (numbers only start at a digit).
    assert_eq!(
        tokens_of(&caml, ".5"),
        vec![
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Number, "5".to_string()),
        ]
    );
}

#[test]
fn caml_numbers() {
    let caml = lexer("caml");
    for number in [
        "42", "3.14", "1_000", "0xFF", "0XfF", "0o755", "0O17", "0b1010", "0B10", "1l", "1L", "1n",
        "1e+5", "1.2e-3", "1.e3", "0x",
    ] {
        assert_eq!(
            tokens_of(&caml, number),
            vec![(TokenKind::Number, number.to_string())],
            "{number}"
        );
    }
    assert_eq!(
        tokens_of(&caml, "0b"),
        vec![(TokenKind::Number, "0b".to_string())]
    );
    // A number ends before an identifier start char.
    assert_eq!(
        tokens_of(&caml, "0xG"),
        vec![
            (TokenKind::Number, "0x".to_string()),
            (TokenKind::Identifier, "G".to_string()),
        ]
    );
}

#[test]
fn caml_strings_chars_and_type_variables() {
    let caml = lexer("caml");
    for string in [r#""hello""#, r#""a\"b""#, r#""a\\""#] {
        assert_eq!(
            tokens_of(&caml, string),
            vec![(TokenKind::String, string.to_string())],
            "{string}"
        );
    }
    // Comment openers inside strings are not comments.
    assert_eq!(
        tokens_of(&caml, r#""(* not comment *)""#),
        vec![(TokenKind::String, r#""(* not comment *)""#.to_string())]
    );
    for char_lit in ["'a'", r#"'\n'"#, r#"'\\'"#] {
        assert_eq!(
            tokens_of(&caml, char_lit),
            vec![(TokenKind::Char, char_lit.to_string())],
            "{char_lit}"
        );
    }
    // OCaml type variables and unclosed/longer quoted words become
    // identifiers through LexCaml's SCE_CAML_CHAR fallback.
    assert_eq!(
        tokens_of(&caml, "'a)"),
        vec![
            (TokenKind::Identifier, "'a".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&caml, "'ab'"),
        vec![(TokenKind::Identifier, "'ab'".to_string())]
    );
    assert_eq!(
        tokens_of(&caml, "'"),
        vec![(TokenKind::Identifier, "'".to_string())]
    );
    // OCaml has no SML-style `#"..."` character literal.
    assert_eq!(
        tokens_of(&caml, r##"#"a""##),
        vec![
            (TokenKind::Operator, "#".to_string()),
            (TokenKind::String, r#""a""#.to_string()),
        ]
    );
}

#[test]
fn caml_ocaml_multiline_strings_and_reset() {
    let caml = lexer("caml");
    let line = r#"let s = "open"#;
    let (tokens, state) = caml.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Keyword, "let".to_string()),
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "\"open".to_string()),
        ]
    );
    assert!(state.caml_in_string);

    let line = "continued";
    let (tokens, state) = caml.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, "continued".to_string())]
    );
    assert!(state.caml_in_string);

    // Empty lines keep the string open.
    let (tokens, state) = caml.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert!(state.caml_in_string);

    let line = r#"close" rest"#;
    let (tokens, state) = caml.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::String, "close\"".to_string()),
            (TokenKind::Identifier, "rest".to_string()),
        ]
    );
    assert!(!state.caml_in_string);
    assert_eq!(state, LexState::default());

    // Closing the string at the start of a continuation line and then opening
    // another unterminated string keeps the carried state.
    let (_, state) = caml.tokenize_line(r#"x = "one"#, LexState::default());
    assert!(state.caml_in_string);
    let line = r#"end" y = "two"#;
    let (tokens, state) = caml.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::String, "end\"".to_string()),
            (TokenKind::Identifier, "y".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "\"two".to_string()),
        ]
    );
    assert!(state.caml_in_string);

    let mut reset = state.clone();
    reset.reset_embedded_code_state();
    assert_eq!(reset, LexState::default());
}

#[test]
fn caml_comments_nested_and_multiline() {
    let caml = lexer("caml");
    assert_eq!(
        tokens_of(&caml, "(* comment *)"),
        vec![(TokenKind::Comment, "(* comment *)".to_string())]
    );
    assert_eq!(
        tokens_of(&caml, "let x = 1 (* note *)"),
        vec![
            (TokenKind::Keyword, "let".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Comment, "(* note *)".to_string()),
        ]
    );
    // Nesting levels get the four LexCaml comment styles (COMMENT,
    // COMMENT LINE, COMMENT DOC, COMMENT LINE DOC).
    assert_eq!(
        tokens_of(&caml, "(* a (* b *) c *)"),
        vec![
            (TokenKind::Comment, "(* a ".to_string()),
            (TokenKind::CommentLine, "(* b *)".to_string()),
            (TokenKind::Comment, " c *)".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&caml, "(* a (* b (* c *) d *) e *)"),
        vec![
            (TokenKind::Comment, "(* a ".to_string()),
            (TokenKind::CommentLine, "(* b ".to_string()),
            (TokenKind::CommentDoc, "(* c *)".to_string()),
            (TokenKind::CommentLine, " d *)".to_string()),
            (TokenKind::Comment, " e *)".to_string()),
        ]
    );
    // Multiline nested comment state.
    let line1 = "(* outer (* inner";
    let (tokens, state) = caml.tokenize_line(line1, LexState::default());
    assert_eq!(
        token_texts(line1, &tokens),
        vec![
            (TokenKind::Comment, "(* outer ".to_string()),
            (TokenKind::CommentLine, "(* inner".to_string()),
        ]
    );
    assert_eq!(state.caml_comment_depth, 2);

    let (tokens, state) = caml.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert_eq!(state.caml_comment_depth, 2);

    let line2 = "still inner *) outer *)";
    let (tokens, state) = caml.tokenize_line(line2, state);
    assert_eq!(
        token_texts(line2, &tokens),
        vec![
            (TokenKind::CommentLine, "still inner *)".to_string()),
            (TokenKind::Comment, " outer *)".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    // `(*)` does not close: the opening `(*` consumes its star, matching
    // upstream's blanking of the second opener character.
    let line = "(*)";
    let (tokens, state) = caml.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Comment, "(*)".to_string())]
    );
    assert_eq!(state.caml_comment_depth, 1);

    let line = "*) tail";
    let (tokens, state) = caml.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Comment, "*)".to_string()),
            (TokenKind::Identifier, "tail".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn caml_sml_detection_and_rules() {
    let ocaml = lexer("caml");
    assert_eq!(
        tokens_of(&ocaml, "andalso"),
        vec![(TokenKind::Identifier, "andalso".to_string())]
    );
    let mut sml = lexer("caml");
    sml.keywords.insert("andalso".to_string());

    assert_eq!(
        tokens_of(&sml, "let x = 1 andalso y"),
        vec![
            (TokenKind::Keyword, "let".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Keyword, "andalso".to_string()),
            (TokenKind::Identifier, "y".to_string()),
        ]
    );
    // SML character literals use `#"..."`, while `` ` `` and `#` are
    // operators and `#123` is not a line-number directive.
    assert_eq!(
        tokens_of(&sml, r##"#"a""##),
        vec![(TokenKind::Char, r##"#"a""##.to_string())]
    );
    assert_eq!(
        tokens_of(&sml, "`Foo #123"),
        vec![
            (TokenKind::Operator, "`".to_string()),
            (TokenKind::Identifier, "Foo".to_string()),
            (TokenKind::Operator, "#".to_string()),
            (TokenKind::Number, "123".to_string()),
        ]
    );
    // SML numbers: `0w`, lowercase `0x`, `~` exponent sign, no underscores or
    // OCaml l/L/n suffixes.
    for number in ["0w123", "0wxFF", "0x1F", "1e~5"] {
        assert_eq!(
            tokens_of(&sml, number),
            vec![(TokenKind::Number, number.to_string())],
            "{number}"
        );
    }
    assert_eq!(
        tokens_of(&sml, "1e+5"),
        vec![
            (TokenKind::Number, "1e".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Number, "5".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&sml, "1_000"),
        vec![
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Identifier, "_000".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&sml, "1L"),
        vec![
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Identifier, "L".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&sml, "0X1F"),
        vec![
            (TokenKind::Number, "0".to_string()),
            (TokenKind::Identifier, "X1F".to_string()),
        ]
    );

    // SML strings end at line end instead of carrying across lines.
    let line = r#""open"#;
    let (tokens, state) = sml.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, "\"open".to_string())]
    );
    assert_eq!(state, LexState::default());

    let line = r##"#"ab""##;
    let (tokens, state) = sml.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Char, r##"#"ab""##.to_string())]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn caml_sml_whitespace_escapes() {
    let mut sml = lexer("caml");
    sml.keywords.insert("andalso".to_string());
    // `\  \` inside a string is the SCE_CAML_WHITE gap (no WordsStyle), so
    // the string is split around it.
    let line = r#""a\  \b""#;
    assert_eq!(
        tokens_of(&sml, line),
        vec![
            (TokenKind::String, "\"a".to_string()),
            (TokenKind::String, "\\b\"".to_string()),
        ]
    );

    // A whitespace escape ending at the line end carries to the next line.
    let line = r#""a\"#;
    let (tokens, state) = sml.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, "\"a".to_string())]
    );
    assert_eq!(state.caml_sml_white, Some(CamlWhiteOuter::String));

    let line = r#"  \b""#;
    let (tokens, state) = sml.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, "\\b\"".to_string())]
    );
    assert_eq!(state, LexState::default());

    // The closing backslash can be the last character on its own line.
    let line = r#""a\"#;
    let (_, state) = sml.tokenize_line(line, LexState::default());
    assert_eq!(state.caml_sml_white, Some(CamlWhiteOuter::String));
    let line = r#"\"#;
    let (tokens, state) = sml.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, "\\".to_string())]
    );
    assert_eq!(state, LexState::default());

    // A continuation line without a closing backslash keeps the escape open.
    let line = r#""a\"#;
    let (_, state) = sml.tokenize_line(line, LexState::default());
    let line = r#"  still"#;
    let (tokens, state) = sml.tokenize_line(line, state);
    assert!(tokens.is_empty());
    assert_eq!(state.caml_sml_white, Some(CamlWhiteOuter::String));
    let line = r#"  \b""#;
    let (tokens, state) = sml.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, "\\b\"".to_string())]
    );
    assert_eq!(state, LexState::default());

    // Whitespace escape inside an SML character literal.
    assert_eq!(
        tokens_of(&sml, r##"#"a\ \b""##),
        vec![
            (TokenKind::Char, r##"#"a"##.to_string()),
            (TokenKind::Char, r##"\b""##.to_string()),
        ]
    );
}

#[test]
fn caml_styles_resolve() {
    let table = crate::style::StyleTable::embedded();
    let caml = table.lexer("caml").expect("caml styles");
    for (kind, name, color) in [
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::CommentLine, "COMMENT LINE", 0x008000),
        (TokenKind::CommentDoc, "COMMENT DOC", 0x008080),
        (TokenKind::CommentLineDoc, "COMMENT LINE DOC", 0x008080),
        (TokenKind::Number, "NUMBER", 0xFF8000),
        (TokenKind::String, "STRING", 0x808080),
        (TokenKind::Char, "CHARACTER", 0x808080),
        (TokenKind::Operator, "OPERATOR", 0x000080),
        (TokenKind::Identifier, "IDENTIFIER", 0x000000),
        (TokenKind::TagName, "TAGNAME", 0x000000),
        (TokenKind::LineNum, "LINENUM", 0x000000),
        (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
        (TokenKind::Keyword2, "BUILIN FUNC & TYPE", 0x8000FF),
        (TokenKind::Type, "TYPE", 0x8000FF),
        (TokenKind::Default, "DEFAULT", 0x000000),
    ] {
        let resolved = caml
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
    assert!(
        TokenKind::Keyword2
            .style_names()
            .contains(&"BUILIN FUNC & TYPE")
    );
    assert!(TokenKind::TagName.style_names().contains(&"TAGNAME"));
    assert!(TokenKind::LineNum.style_names().contains(&"LINENUM"));
    assert!(
        TokenKind::CommentLineDoc
            .style_names()
            .contains(&"COMMENT LINE DOC")
    );

    // Style-name fallback still finds the caml style names when a table has
    // no keywordClass attributes.
    let names_only = crate::style::StyleTable::parse(
        r#"<NotepadPlus><LexerStyles><LexerType name="caml" desc="Caml" ext="">
                <WordsStyle name="INSTRUCTION WORD" styleID="3" fgColor="0000FF" />
                <WordsStyle name="BUILIN FUNC &amp; TYPE" styleID="4" fgColor="112233" />
                <WordsStyle name="TYPE" styleID="5" fgColor="445566" />
                <WordsStyle name="TAGNAME" styleID="2" fgColor="778899" />
                <WordsStyle name="LINENUM" styleID="6" fgColor="AABBCC" />
                <WordsStyle name="COMMENT LINE DOC" styleID="15" fgColor="008080" />
            </LexerType></LexerStyles></NotepadPlus>"#,
    );
    let caml = names_only.lexer("caml").expect("names-only caml styles");
    for (kind, name, color) in [
        (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
        (TokenKind::Keyword2, "BUILIN FUNC & TYPE", 0x112233),
        (TokenKind::Type, "TYPE", 0x445566),
        (TokenKind::TagName, "TAGNAME", 0x778899),
        (TokenKind::LineNum, "LINENUM", 0xAABBCC),
        (TokenKind::CommentLineDoc, "COMMENT LINE DOC", 0x008080),
    ] {
        let resolved = caml
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("fallback style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn caml_state_resets_for_embedded_markup() {
    let mut state = LexState {
        caml_comment_depth: 2,
        caml_in_string: true,
        caml_sml_white: Some(CamlWhiteOuter::Char),
        ..LexState::default()
    };
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());

    let caml = lexer("caml");
    let (_, mut state) = caml.tokenize_line("(* open", LexState::default());
    assert_eq!(state.caml_comment_depth, 1);
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
    let (tokens, state) = caml.tokenize_line("x = 1", state);
    assert_eq!(
        token_texts("x = 1", &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
}
