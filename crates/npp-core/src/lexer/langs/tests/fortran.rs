use super::*;

#[test]
fn fortran_comments_strings_and_preprocessor() {
    let fortran = lexer("fortran");
    assert_eq!(
        lexer_kind(Language::from_name("fortran")),
        Some(LexerKind::Fortran)
    );
    assert_eq!(
        tokens_of(&fortran, "! note"),
        vec![(TokenKind::Comment, "! note".to_string())]
    );
    assert_eq!(
        tokens_of(&fortran, "x = 1 ! trailing"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Comment, "! trailing".to_string()),
        ]
    );
    // Doubled quotes escape a quote inside either string style.
    assert_eq!(
        tokens_of(&fortran, "x = 'it''s' ! c"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "'it''s'".to_string()),
            (TokenKind::Comment, "! c".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&fortran, r#"x = "a""b""#),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String2, r#""a""b""#.to_string()),
        ]
    );
    // A leading `#` and compiler directives (`!dir$`, `!$omp`) are
    // preprocessor lines.
    assert_eq!(
        tokens_of(&fortran, "  #include <x>"),
        vec![(TokenKind::Preprocessor, "#include <x>".to_string())]
    );
    assert_eq!(
        tokens_of(&fortran, "!dir$ vector"),
        vec![(TokenKind::Preprocessor, "!dir$ vector".to_string())]
    );
    assert_eq!(
        tokens_of(&fortran, "!$omp parallel"),
        vec![(TokenKind::Preprocessor, "!$omp parallel".to_string())]
    );
    let line = "x = 'oops";
    let (tokens, state) = fortran.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::StringEol, "'oops".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn fortran_keywords_numbers_operators_and_labels() {
    let fortran = lexer("fortran");
    assert_eq!(
        tokens_of(&fortran, "program hello"),
        vec![
            (TokenKind::Keyword, "program".to_string()),
            (TokenKind::Identifier, "hello".to_string()),
        ]
    );
    // Keywords match case-insensitively against instre1/instre2/type1.
    assert_eq!(
        tokens_of(&fortran, "PROGRAM Hello"),
        vec![
            (TokenKind::Keyword, "PROGRAM".to_string()),
            (TokenKind::Identifier, "Hello".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&fortran, "x = sin(y) + doublecomplex(z)"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Keyword2, "sin".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Identifier, "y".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Type, "doublecomplex".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Identifier, "z".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    for number in ["42", "3.14", ".5", "b'1010'", "1.0d0"] {
        let line = format!("x = {number}");
        let kinds = tokens_of(&fortran, &line);
        assert!(
            kinds.contains(&(TokenKind::Number, number.to_string())),
            "{number}: {kinds:?}"
        );
    }
    // Dot operators are OPERATOR2, and labels are only recognised at the
    // start of a free-form line.
    let kinds = tokens_of(&fortran, "if (a .and. b .eq. c) then");
    assert!(kinds.contains(&(TokenKind::Keyword, "if".to_string())));
    assert!(kinds.contains(&(TokenKind::Operator2, ".and.".to_string())));
    assert!(kinds.contains(&(TokenKind::Operator2, ".eq.".to_string())));
    assert!(kinds.contains(&(TokenKind::Keyword, "then".to_string())));
    assert_eq!(
        tokens_of(&fortran, "100 continue"),
        vec![
            (TokenKind::Label, "100".to_string()),
            (TokenKind::Keyword, "continue".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&fortran, "  10x = 5"),
        vec![
            (TokenKind::Label, "10".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "5".to_string()),
        ]
    );
    // `%` terminates an identifier and becomes an operator.
    assert_eq!(
        tokens_of(&fortran, "a%b"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "%".to_string()),
            (TokenKind::Identifier, "b".to_string()),
        ]
    );
}

#[test]
fn fortran_continuation_and_string_continuation() {
    let fortran = lexer("fortran");
    let line = "x = 1 + &";
    let (tokens, state) = fortran.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Continuation, "&".to_string()),
        ]
    );
    assert!(state.fortran_continued_line);
    assert_eq!(state.fortran_string, None);

    let line = "& 2";
    let (tokens, state) = fortran.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Continuation, "&".to_string()),
            (TokenKind::Number, "2".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    // `&` followed by a comment is a continuation marker plus comment.
    assert_eq!(
        tokens_of(&fortran, "x = 1 & ! note"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Continuation, "&".to_string()),
            (TokenKind::Comment, "! note".to_string()),
        ]
    );

    // A string can be continued across lines with trailing/leading `&`.
    let line = "s = 'abc&";
    let (tokens, state) = fortran.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "'abc".to_string()),
            (TokenKind::Continuation, "&".to_string()),
        ]
    );
    assert_eq!(state.fortran_string, Some('\''));
    assert!(state.fortran_continued_line);

    let line = "&def'";
    let (tokens, state) = fortran.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Continuation, "&".to_string()),
            (TokenKind::String, "def'".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    // `&` followed by a comment is still a continuation: the next line
    // starts with an expression, not a statement label.
    let line = "x = 1 + & ! comment";
    let (tokens, state) = fortran.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Continuation, "&".to_string()),
            (TokenKind::Comment, "! comment".to_string()),
        ]
    );
    assert!(state.fortran_continued_line);
    let line = "2 + 3";
    let (tokens, state) = fortran.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Number, "2".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Number, "3".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    // Blank and comment lines may sit between continuation lines.
    let (_, state) = fortran.tokenize_line("x = 1 + &", LexState::default());
    assert!(state.fortran_continued_line);
    let (tokens, state) = fortran.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert!(state.fortran_continued_line);
    let line = "! note";
    let (tokens, state) = fortran.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Comment, "! note".to_string())]
    );
    assert!(state.fortran_continued_line);
    let line = "& 2";
    let (tokens, state) = fortran.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Continuation, "&".to_string()),
            (TokenKind::Number, "2".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    // A `!` inside a string literal is literal text, not a comment, so
    // `& !` inside a closed string does not continue onto the next line.
    assert_eq!(
        tokens_of(&fortran, "s = 'rock & ! roll'"),
        vec![
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "'rock & ! roll'".to_string()),
        ]
    );
    let line = "s = 'abc& ! note";
    let (tokens, state) = fortran.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::StringEol, "'abc& ! note".to_string()),
        ]
    );
    assert_eq!(state.fortran_string, None);
    assert!(!state.fortran_continued_line);
}

#[test]
fn fortran_fixed_form_comments_labels_continuation_and_columns() {
    let fixed = lexer("fortran77");
    assert_eq!(
        lexer_kind(Language::from_name("fortran77")),
        Some(LexerKind::Fortran)
    );
    assert_eq!(Language::from_name("fortran77").lexer(), "fortran77");
    assert_eq!(
        tokens_of(&fixed, "C comment"),
        vec![(TokenKind::Comment, "C comment".to_string())]
    );
    assert_eq!(
        tokens_of(&fixed, "*star comment"),
        vec![(TokenKind::Comment, "*star comment".to_string())]
    );
    assert_eq!(
        tokens_of(&fixed, "      ! note"),
        vec![(TokenKind::Comment, "! note".to_string())]
    );
    assert_eq!(
        tokens_of(&fixed, "cdec$ vector"),
        vec![(TokenKind::Preprocessor, "cdec$ vector".to_string())]
    );
    // Digits in columns 1-5 are a label; columns 7+ are code.
    assert_eq!(
        tokens_of(&fixed, "  100 CONTINUE"),
        vec![
            (TokenKind::Label, "100".to_string()),
            (TokenKind::Keyword, "CONTINUE".to_string()),
        ]
    );
    // Any non-blank/non-zero column 6 character is a continuation marker.
    assert_eq!(
        tokens_of(&fixed, "     1x = 1"),
        vec![
            (TokenKind::Continuation, "1".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    // Columns 73+ are comments, except compiler directives.
    let line = format!("      x{}!tail", " ".repeat(65));
    assert_eq!(
        token_texts(&line, &fixed.tokenize_line(&line, LexState::default()).0),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Comment, "!tail".to_string()),
        ]
    );
    let line = format!("      x{}!dir$ vector", " ".repeat(65));
    assert_eq!(
        token_texts(&line, &fixed.tokenize_line(&line, LexState::default()).0),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Preprocessor, "!dir$ vector".to_string()),
        ]
    );
    // A fixed-form string carries over a column 6 continuation marker.
    let line = "      x = 'abc";
    let (tokens, state) = fixed.tokenize_line(line, LexState::default());
    assert_eq!(state.fortran_string, Some('\''));
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::StringEol && t.start == 10),
        "{tokens:?}"
    );
    let line = "     1def'";
    let (tokens, state) = fixed.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Continuation, "1".to_string()),
            (TokenKind::String, "def'".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn fortran_styles_resolve() {
    let table = crate::style::StyleTable::embedded();
    let fortran = table.lexer("fortran").expect("fortran styles");
    for (kind, name, color) in [
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::Number, "NUMBER", 0xFF8000),
        (TokenKind::String, "STRING", 0x808080),
        (TokenKind::String2, "STRING2", 0x808080),
        (TokenKind::Operator, "OPERATOR", 0x000080),
        (TokenKind::Operator2, "OPERATOR2", 0x808080),
        (TokenKind::Identifier, "IDENTIFIER", 0x000000),
        (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
        (TokenKind::Keyword2, "FUNCTION1", 0x8000FF),
        (TokenKind::Type, "FUNCTION2", 0x0080C0),
        (TokenKind::Preprocessor, "PREPROCESSOR", 0x800000),
        (TokenKind::Label, "LABEL", 0x000000),
        (TokenKind::Continuation, "CONTINUATION", 0x008000),
    ] {
        let resolved = fortran
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
    // The bundled fortran table has no STRING EOL WordsStyle.
    assert!(fortran.style_for_kind(TokenKind::StringEol).is_none());
    let fixed = table.lexer("fortran77").expect("fortran77 styles");
    assert_eq!(
        fixed
            .style_for_kind(TokenKind::Keyword2)
            .map(|style| style.name.as_str()),
        Some("FUNCTION1")
    );
}

#[test]
fn fortran_state_resets_for_embedded_markup() {
    let mut state = LexState {
        fortran_continued_line: true,
        fortran_string: Some('"'),
        ..LexState::default()
    };
    state.reset_embedded_code_state();
    assert!(!state.fortran_continued_line);
    assert_eq!(state.fortran_string, None);
    assert_eq!(LexState::default().fortran_string, None);
}
