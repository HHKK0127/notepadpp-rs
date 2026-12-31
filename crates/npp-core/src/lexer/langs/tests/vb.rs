use super::*;

#[test]
fn vb_comments_rem_strings_and_dates() {
    let _lock = vb_test_lock();
    let vb = lexer("vb");
    assert_eq!(
        tokens_of(&vb, "x = 1 ' note"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Comment, "' note".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&vb, "' comment"),
        vec![(TokenKind::Comment, "' comment".to_string())]
    );
    assert_eq!(
        tokens_of(&vb, "REM comment"),
        vec![(TokenKind::Comment, "REM comment".to_string())]
    );
    assert_eq!(
        tokens_of(&vb, "  rem note"),
        vec![(TokenKind::Comment, "rem note".to_string())]
    );
    assert_eq!(
        tokens_of(&vb, "x = 1 : Rem tail"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Comment, "Rem tail".to_string()),
        ]
    );
    // `Rem` only matches as a whole identifier, not inside a word.
    assert_eq!(
        tokens_of(&vb, "remove"),
        vec![(TokenKind::Identifier, "remove".to_string())]
    );
    // Doubled quotes are escapes and a trailing `c` stays in the string.
    assert_eq!(
        tokens_of(&vb, r#"s = "a""b""#),
        vec![
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, r#""a""b""#.to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&vb, r#"x = "hi"c"#),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, r#""hi"c"#.to_string()),
        ]
    );
    // An unterminated string becomes STRING EOL and does not carry over.
    let line = r#"x = "oops"#;
    let (tokens, state) = vb.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::StringEol, "\"oops".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    // Date literals and file numbers.
    assert_eq!(
        tokens_of(&vb, "d = #1/1/2020#"),
        vec![
            (TokenKind::Identifier, "d".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Date, "#1/1/2020#".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&vb, "d = #January 1, 1993#"),
        vec![
            (TokenKind::Identifier, "d".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Date, "#January 1, 1993#".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&vb, "d = #1234#"),
        vec![
            (TokenKind::Identifier, "d".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Date, "#1234#".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&vb, "d = #1/1/2020"),
        vec![
            (TokenKind::Identifier, "d".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::StringEol, "#1/1/2020".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&vb, "Put #1, x"),
        vec![
            (TokenKind::Identifier, "Put".to_string()),
            (TokenKind::Number, "#1".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&vb, "Close #1"),
        vec![
            (TokenKind::Identifier, "Close".to_string()),
            (TokenKind::Number, "#1".to_string()),
        ]
    );
}

#[test]
fn vb_keywords_numbers_operators_and_preprocessor() {
    let _lock = vb_test_lock();
    let vb = lexer("vb");
    assert_eq!(
        tokens_of(&vb, "Dim x As Integer"),
        vec![
            (TokenKind::Keyword, "Dim".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Keyword, "As".to_string()),
            (TokenKind::Keyword, "Integer".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&vb, "dIM x aS iNTEGER"),
        vec![
            (TokenKind::Keyword, "dIM".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Keyword, "aS".to_string()),
            (TokenKind::Keyword, "iNTEGER".to_string()),
        ]
    );
    // `.` is a word character, so member access is a single identifier.
    assert_eq!(
        tokens_of(&vb, "Console.WriteLine"),
        vec![(TokenKind::Identifier, "Console.WriteLine".to_string())]
    );
    // Type-declaration suffixes stay in the identifier and are excluded
    // from the keyword lookup.
    assert_eq!(
        tokens_of(&vb, "Dim x% As String$"),
        vec![
            (TokenKind::Keyword, "Dim".to_string()),
            (TokenKind::Identifier, "x%".to_string()),
            (TokenKind::Keyword, "As".to_string()),
            (TokenKind::Keyword, "String$".to_string()),
        ]
    );
    // Bracketed identifiers are one token.
    assert_eq!(
        tokens_of(&vb, "Dim [My] As Long"),
        vec![
            (TokenKind::Keyword, "Dim".to_string()),
            (TokenKind::Identifier, "[My]".to_string()),
            (TokenKind::Keyword, "As".to_string()),
            (TokenKind::Keyword, "Long".to_string()),
        ]
    );
    for number in [
        "42", "3.14", ".5", "&HFF", "&o17", "&B1010", "1e+5", "1_000",
    ] {
        assert_eq!(
            tokens_of(&vb, number),
            vec![(TokenKind::Number, number.to_string())],
            "{number}"
        );
    }
    assert_eq!(
        tokens_of(&vb, "a = b \\ 2 + 1"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "\\".to_string()),
            (TokenKind::Number, "2".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    // A leading `#` (after optional whitespace) styles the whole line as
    // preprocessor; after code it is a file number/date.
    assert_eq!(
        tokens_of(&vb, "#If DEBUG Then"),
        vec![(TokenKind::Preprocessor, "#If DEBUG Then".to_string())]
    );
    assert_eq!(
        tokens_of(&vb, "  #Const X = 1"),
        vec![(TokenKind::Preprocessor, "#Const X = 1".to_string())]
    );
    assert_eq!(
        tokens_of(&vb, "x #1"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Number, "#1".to_string()),
        ]
    );
    // Trailing CR/LF is not part of the token range.
    assert_eq!(
        token_texts(
            "x = 1\r\n",
            &vb.tokenize_line("x = 1\r\n", LexState::default()).0
        ),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
}

#[test]
fn vb_keyword_classes_keywords2_to_4() {
    let _lock = vb_test_lock();
    let vb = lexer("vb");
    // The bundled vb langs model only defines instre1; words in the
    // other classes remain identifiers by default.
    assert_eq!(
        tokens_of(&vb, "UserOne UserTwo UserThree"),
        vec![
            (TokenKind::Identifier, "UserOne".to_string()),
            (TokenKind::Identifier, "UserTwo".to_string()),
            (TokenKind::Identifier, "UserThree".to_string()),
        ]
    );

    // Injected vocabulary (as Language::keywords would supply from
    // instre2 / type1 / type2) classifies each LexVB keyword list.
    let mut custom = lexer("vb");
    custom.keywords2.insert("userone".to_string());
    custom.types.insert("usertwo".to_string());
    custom.types2.insert("userthree".to_string());
    assert_eq!(
        tokens_of(&custom, "UserOne USERtwo uSeRtHrEe"),
        vec![
            (TokenKind::Keyword2, "UserOne".to_string()),
            (TokenKind::Type, "USERtwo".to_string()),
            (TokenKind::Type2, "uSeRtHrEe".to_string()),
        ]
    );
    // instre1 still classifies as Keyword, and the token boundary keeps
    // VB type-declaration suffixes while excluding them from matching.
    assert_eq!(
        tokens_of(&custom, "Dim x As UserOne$"),
        vec![
            (TokenKind::Keyword, "Dim".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Keyword, "As".to_string()),
            (TokenKind::Keyword2, "UserOne$".to_string()),
        ]
    );
    // Type words resolve only in the injected class; the remaining words
    // stay identifiers and `rem` still starts a comment.
    assert_eq!(
        tokens_of(&custom, "CustomWord UserTwo ' note"),
        vec![
            (TokenKind::Identifier, "CustomWord".to_string()),
            (TokenKind::Type, "UserTwo".to_string()),
            (TokenKind::Comment, "' note".to_string()),
        ]
    );
    let mut rem = lexer("vb");
    rem.keywords2.insert("rem".to_string());
    assert_eq!(
        tokens_of(&rem, "Rem comment"),
        vec![(TokenKind::Comment, "Rem comment".to_string())]
    );

    // Upstream CheckIdentifier checks keywords, keywords2, keywords3,
    // keywords4 in order.
    let mut overlap_later = lexer("vb");
    overlap_later.keywords2.insert("zzword".to_string());
    overlap_later.types.insert("zzword".to_string());
    overlap_later.types2.insert("zzword".to_string());
    assert_eq!(
        tokens_of(&overlap_later, "zzword"),
        vec![(TokenKind::Keyword2, "zzword".to_string())]
    );
    let mut overlap_types = lexer("vb");
    overlap_types.types.insert("zzword".to_string());
    overlap_types.types2.insert("zzword".to_string());
    assert_eq!(
        tokens_of(&overlap_types, "zzword"),
        vec![(TokenKind::Type, "zzword".to_string())]
    );
    let mut overlap_keywords = lexer("vb");
    overlap_keywords.keywords.insert("zzword".to_string());
    overlap_keywords.keywords2.insert("zzword".to_string());
    assert_eq!(
        tokens_of(&overlap_keywords, "zzword"),
        vec![(TokenKind::Keyword, "zzword".to_string())]
    );

    // Keyword classification does not leave multi-line state behind,
    // and resetting embedded-code state clears a carried VB string.
    let (_, state) = custom.tokenize_line("UserOne", LexState::default());
    assert_eq!(state, LexState::default());
    let mut carried = LexState {
        vb_multiline_string: true,
        ..LexState::default()
    };
    carried.reset_embedded_code_state();
    assert_eq!(carried, LexState::default());
}

#[test]
fn vb_keyword_class_styles_resolve() {
    let _lock = vb_test_lock();
    let table = crate::style::StyleTable::embedded();
    let vb = table.lexer("vb").expect("vb styles");
    // The bundled vb table has no KEYWORDS2/3/4 WordsStyle; all three
    // keyword classes fall back to its WORD style.
    for kind in [TokenKind::Keyword2, TokenKind::Type, TokenKind::Type2] {
        let resolved = vb
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, "WORD", "{kind:?}");
        assert_eq!(resolved.fg_color, Some(0x0000FF), "{kind:?}");
    }
    assert!(TokenKind::Keyword2.style_names().contains(&"KEYWORDS2"));
    assert!(TokenKind::Type.style_names().contains(&"KEYWORDS3"));
    assert!(TokenKind::Type2.style_names().contains(&"KEYWORDS4"));

    // A table defining the LexVB keyword styles resolves them through
    // keywordClass (instre2 / type1 / type2).
    let custom = crate::style::StyleTable::parse(
        r#"<NotepadPlus><LexerStyles><LexerType name="vb" desc="VB" ext="">
                <WordsStyle name="WORD" styleID="3" fgColor="0000FF" keywordClass="instre1" />
                <WordsStyle name="KEYWORDS2" styleID="10" fgColor="112233" keywordClass="instre2" />
                <WordsStyle name="KEYWORDS3" styleID="11" fgColor="445566" keywordClass="type1" />
                <WordsStyle name="KEYWORDS4" styleID="12" fgColor="778899" keywordClass="type2" />
            </LexerType></LexerStyles></NotepadPlus>"#,
    );
    let vb = custom.lexer("vb").expect("custom vb styles");
    for (kind, name, color) in [
        (TokenKind::Keyword2, "KEYWORDS2", 0x112233),
        (TokenKind::Type, "KEYWORDS3", 0x445566),
        (TokenKind::Type2, "KEYWORDS4", 0x778899),
    ] {
        let resolved = vb
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("custom style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }

    // Without keywordClass, the style_names fallback candidates still
    // find KEYWORDS2/3/4 (and WORD for older tables).
    let names_only = crate::style::StyleTable::parse(
        r#"<NotepadPlus><LexerStyles><LexerType name="vb" desc="VB" ext="">
                <WordsStyle name="KEYWORDS2" styleID="10" fgColor="112233" />
                <WordsStyle name="KEYWORDS3" styleID="11" fgColor="445566" />
                <WordsStyle name="KEYWORDS4" styleID="12" fgColor="778899" />
            </LexerType></LexerStyles></NotepadPlus>"#,
    );
    let vb = names_only.lexer("vb").expect("names-only vb styles");
    for (kind, name, color) in [
        (TokenKind::Keyword2, "KEYWORDS2", 0x112233),
        (TokenKind::Type, "KEYWORDS3", 0x445566),
        (TokenKind::Type2, "KEYWORDS4", 0x778899),
    ] {
        let resolved = vb
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("fallback style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn vb_styles_resolve() {
    let _lock = vb_test_lock();
    let table = crate::style::StyleTable::embedded();
    let vb = table.lexer("vb").expect("vb styles");
    for (kind, name, color) in [
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::Number, "NUMBER", 0xFF0000),
        (TokenKind::Keyword, "WORD", 0x0000FF),
        (TokenKind::String, "STRING", 0x808080),
        (TokenKind::Preprocessor, "PREPROCESSOR", 0xFF0000),
        (TokenKind::Operator, "OPERATOR", 0x000000),
        (TokenKind::Date, "DATE", 0x00FF00),
        (TokenKind::Identifier, "DEFAULT", 0x000000),
    ] {
        let resolved = vb
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
    // The bundled vb table has no STRING EOL WordsStyle.
    assert!(vb.style_for_kind(TokenKind::StringEol).is_none());
    assert_eq!(lexer_kind(Language::from_name("vb")), Some(LexerKind::Vb));

    // The shared DEFAULT fallback for Identifier must not change tables
    // that define an explicit IDENTIFIER style.
    let table = crate::style::StyleTable::embedded();
    for name in ["css", "yaml", "toml", "makefile", "powershell"] {
        let lexer = table.lexer(name).unwrap_or_else(|| panic!("{name} styles"));
        assert_eq!(
            lexer
                .style_for_kind(TokenKind::Identifier)
                .map(|style| style.name.as_str()),
            Some("IDENTIFIER"),
            "{name}"
        );
    }
}

#[test]
fn vb_multiline_strings_option_controls_continuation() {
    let _lock = vb_test_lock();
    // Default is off, matching Lexilla's lexer.vb.strings.multiline=false.
    set_vb_multiline_strings(false);
    let off = lexer("vb");
    assert!(!off.vb_multiline_strings);
    let line = r#"x = "open"#;
    let (tokens, state) = off.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Identifier, "x".into()),
            (TokenKind::Operator, "=".into()),
            (TokenKind::StringEol, "\"open".into()),
        ]
    );
    assert_eq!(state, LexState::default());

    // The global setter is picked up when a lexer is built.
    set_vb_multiline_strings(true);
    let on = lexer("vb");
    set_vb_multiline_strings(false);
    assert!(on.vb_multiline_strings);

    // An unclosed string stays STRING and carries over the line end.
    let line = r#"x = "line1"#;
    let (tokens, state) = on.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Identifier, "x".into()),
            (TokenKind::Operator, "=".into()),
            (TokenKind::String, "\"line1".into()),
        ]
    );
    assert!(state.vb_multiline_string);

    // Continuation lines stay STRING; quotes and comment markers inside
    // them do not open strings or comments until the closing quote.
    let line = "mid \"\"still' string";
    let (tokens, state) = on.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, "mid \"\"still' string".into())]
    );
    assert!(state.vb_multiline_string);

    // Empty lines keep the string open.
    let (tokens, state) = on.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert!(state.vb_multiline_string);

    // A closing quote with a `c` suffix ends the string and normal
    // tokenization resumes on the same line.
    let line = r#"end"c ' tail"#;
    let (tokens, state) = on.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::String, r#"end"c"#.into()),
            (TokenKind::Comment, "' tail".into()),
        ]
    );
    assert!(!state.vb_multiline_string);

    // Doubled quotes on a continuation line remain embedded quotes.
    let (_, state) = on.tokenize_line("\"start", LexState::default());
    let line = r#"a""b" rest"#;
    let (tokens, state) = on.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::String, r#"a""b""#.into()),
            (TokenKind::Identifier, "rest".into()),
        ]
    );
    assert!(!state.vb_multiline_string);

    // Closing one string and opening another on the same line leaves the
    // state open for the next line.
    let line = r#"x = "one" & "two"#;
    let (tokens, state) = on.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Identifier, "x".into()),
            (TokenKind::Operator, "=".into()),
            (TokenKind::String, "\"one\"".into()),
            (TokenKind::Operator, "&".into()),
            (TokenKind::String, "\"two".into()),
        ]
    );
    assert!(state.vb_multiline_string);

    // Unterminated strings never become STRING EOL in multiline mode.
    let line = r#""never closes"#;
    let (tokens, state) = on.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, "\"never closes".into())]
    );
    assert!(state.vb_multiline_string);
    let line = "still";
    let (tokens, state) = on.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, "still".into())]
    );
    assert!(state.vb_multiline_string);

    // Turning the option off ignores carried state and keeps the legacy
    // StringEol behavior.
    let stale = LexState {
        vb_multiline_string: true,
        ..LexState::default()
    };
    let line = r#""tail"#;
    let (tokens, state) = off.tokenize_line(line, stale);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::StringEol, "\"tail".into())]
    );
    assert!(!state.vb_multiline_string);

    // Resetting the embedded-code state closes an open multiline string.
    let (_, mut state) = on.tokenize_line(r#""open"#, LexState::default());
    assert!(state.vb_multiline_string);
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
    let line = "x = 1";
    let (tokens, state) = on.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Identifier, "x".into()),
            (TokenKind::Operator, "=".into()),
            (TokenKind::Number, "1".into()),
        ]
    );
    assert!(!state.vb_multiline_string);
}
