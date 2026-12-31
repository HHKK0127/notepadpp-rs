use super::*;

#[test]
fn sql_dollar_quoted_strings() {
    let lexer = lexer("sql");
    let kinds = tokens_of(&lexer, "SELECT $$hello world$$;");
    assert!(
        kinds.contains(&(TokenKind::String, "$$hello world$$".to_string())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "SELECT $tag$body$tag$;");
    assert!(
        kinds.contains(&(TokenKind::String, "$tag$body$tag$".to_string())),
        "{kinds:?}"
    );
}

#[test]
fn sql_comments_strings_and_keywords() {
    let sql = lexer("sql");
    assert_eq!(lexer_kind(Language::from_name("sql")), Some(LexerKind::Sql));
    assert_eq!(
        tokens_of(&sql, "SELECT 1 -- note"),
        vec![
            (TokenKind::Keyword, "SELECT".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::CommentLine, "-- note".to_string()),
        ]
    );
    // Block comments do not nest; `/**` and `/*!` are doc comments.
    assert_eq!(
        tokens_of(&sql, "a /* b */ c"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Comment, "/* b */".to_string()),
            (TokenKind::Identifier, "c".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&sql, "/* a /* b */ c"),
        vec![
            (TokenKind::Comment, "/* a /* b */".to_string()),
            (TokenKind::Identifier, "c".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&sql, "/** doc */"),
        vec![(TokenKind::CommentDoc, "/** doc */".to_string())]
    );
    assert_eq!(
        tokens_of(&sql, "/*! doc */"),
        vec![(TokenKind::CommentDoc, "/*! doc */".to_string())]
    );

    // Single-quoted strings use STRING2 and accept '' and \' escapes.
    assert_eq!(
        tokens_of(&sql, "SELECT 'it''s'"),
        vec![
            (TokenKind::Keyword, "SELECT".to_string()),
            (TokenKind::String2, "'it''s'".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&sql, r"SELECT 'a\'b'"),
        vec![
            (TokenKind::Keyword, "SELECT".to_string()),
            (TokenKind::String2, r"'a\'b'".to_string()),
        ]
    );
    // Double-quoted strings use STRING with "" escapes (upstream
    // SCE_SQL_STRING, not a quoted identifier style).
    assert_eq!(
        tokens_of(&sql, r#""a""b""#),
        vec![(TokenKind::String, r#""a""b""#.to_string())]
    );
    // Backtick and bracket identifiers are quoted identifiers.
    assert_eq!(
        tokens_of(&sql, "`my``col`"),
        vec![(TokenKind::QuotedIdentifier, "`my``col`".to_string())]
    );
    assert_eq!(
        tokens_of(&sql, "[my]]col]"),
        vec![(TokenKind::QuotedIdentifier, "[my]]col]".to_string())]
    );
    // Oracle q'...' quote operator.
    assert_eq!(
        tokens_of(&sql, "SELECT q'[It's]'"),
        vec![
            (TokenKind::Keyword, "SELECT".to_string()),
            (TokenKind::QOperator, "q'[It's]'".to_string()),
        ]
    );

    // Numbers: integer, fraction, leading dot, exponent, signed, hex/bin.
    assert_eq!(
        tokens_of(&sql, "42 3.14 .5 1.5e-3 -42 0xFF 0b1010"),
        vec![
            (TokenKind::Number, "42".to_string()),
            (TokenKind::Number, "3.14".to_string()),
            (TokenKind::Number, ".5".to_string()),
            (TokenKind::Number, "1.5e-3".to_string()),
            (TokenKind::Number, "-42".to_string()),
            (TokenKind::Number, "0xFF".to_string()),
            (TokenKind::Number, "0b1010".to_string()),
        ]
    );

    // Keyword matching is case-insensitive; instre1 -> Keyword and
    // type3 -> Type3 (KEYWORD2 style). instre2 is empty in the shipped
    // table, so inject one word to verify Keyword2 classification.
    assert_eq!(
        tokens_of(&sql, "select SeLeCt VARCHAR"),
        vec![
            (TokenKind::Keyword, "select".to_string()),
            (TokenKind::Keyword, "SeLeCt".to_string()),
            (TokenKind::Type3, "VARCHAR".to_string()),
        ]
    );
    let mut custom = lexer("sql");
    custom.keywords2.insert("myfunc".to_string());
    assert_eq!(
        tokens_of(&custom, "MYFUNC"),
        vec![(TokenKind::Keyword2, "MYFUNC".to_string())]
    );

    // Operators are emitted one character at a time (upstream state
    // resets after every operator character).
    assert_eq!(
        tokens_of(&sql, "a<=b;"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "<".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );

    // Upstream LexSQL has no @var/:var variable styles: ':' is an
    // operator and @ is left unstyled. Dollar quotes are supported as
    // STRING; `$1` is not a quoted string.
    assert_eq!(
        tokens_of(&sql, ":param"),
        vec![
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Identifier, "param".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&sql, "@myvar"),
        vec![(TokenKind::Identifier, "myvar".to_string())]
    );
    assert_eq!(
        tokens_of(&sql, "$1"),
        vec![(TokenKind::Number, "1".to_string())]
    );
    assert_eq!(
        tokens_of(&sql, "$$body$$"),
        vec![(TokenKind::String, "$$body$$".to_string())]
    );
}

#[test]
fn sql_multiline_and_unterminated_state() {
    let sql = lexer("sql");

    // Block comment across lines (unterminated on first line).
    let (tokens, state) = sql.tokenize_line("a /* open", LexState::default());
    assert_eq!(tokens.last().unwrap().kind, TokenKind::Comment);
    assert_eq!(state.sql_line_state, SqlLineState::BlockComment);
    let (tokens, state) = sql.tokenize_line("still */ b", state);
    assert_eq!(
        token_texts("still */ b", &tokens),
        vec![
            (TokenKind::Comment, "still */".to_string()),
            (TokenKind::Identifier, "b".to_string()),
        ]
    );
    assert_eq!(state.sql_line_state, SqlLineState::Default);

    // Doc block comment continuation keeps COMMENT DOC.
    let (_, state) = sql.tokenize_line("/** open", LexState::default());
    assert_eq!(state.sql_line_state, SqlLineState::BlockCommentDoc);
    let (tokens, state) = sql.tokenize_line("line */", state);
    assert_eq!(
        token_texts("line */", &tokens),
        vec![(TokenKind::CommentDoc, "line */".to_string())]
    );
    assert_eq!(state.sql_line_state, SqlLineState::Default);

    // Single-quoted string spanning lines with an escaped quote.
    let (tokens, state) = sql.tokenize_line("SELECT 'open", LexState::default());
    assert_eq!(tokens.last().unwrap().kind, TokenKind::String2);
    assert_eq!(state.sql_line_state, SqlLineState::SingleQuote);
    let (tokens, state) = sql.tokenize_line("more'' text' FROM", state);
    assert_eq!(
        token_texts("more'' text' FROM", &tokens),
        vec![
            (TokenKind::String2, "more'' text'".to_string()),
            (TokenKind::Keyword, "FROM".to_string()),
        ]
    );
    assert_eq!(state.sql_line_state, SqlLineState::Default);

    // Double-quoted string continuation.
    let (_, state) = sql.tokenize_line("\"open", LexState::default());
    assert_eq!(state.sql_line_state, SqlLineState::DoubleQuote);
    let (tokens, state) = sql.tokenize_line("close\" x", state);
    assert_eq!(
        token_texts("close\" x", &tokens),
        vec![
            (TokenKind::String, "close\"".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    assert_eq!(state.sql_line_state, SqlLineState::Default);

    // Backtick and bracket quoted identifiers span lines.
    let (_, state) = sql.tokenize_line("`my", LexState::default());
    assert_eq!(state.sql_line_state, SqlLineState::Backtick);
    let (tokens, state) = sql.tokenize_line("col` x", state);
    assert_eq!(
        token_texts("col` x", &tokens),
        vec![
            (TokenKind::QuotedIdentifier, "col`".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    assert_eq!(state.sql_line_state, SqlLineState::Default);

    let (_, state) = sql.tokenize_line("[my", LexState::default());
    assert_eq!(state.sql_line_state, SqlLineState::Bracket);
    let (tokens, state) = sql.tokenize_line("col] x", state);
    assert_eq!(
        token_texts("col] x", &tokens),
        vec![
            (TokenKind::QuotedIdentifier, "col]".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    assert_eq!(state.sql_line_state, SqlLineState::Default);

    // Oracle q'...' operator spans lines until complement + quote.
    let (_, state) = sql.tokenize_line("q'[open", LexState::default());
    assert_eq!(state.sql_line_state, SqlLineState::QOperator(']'));
    let (tokens, state) = sql.tokenize_line("close]' x", state);
    assert_eq!(
        token_texts("close]' x", &tokens),
        vec![
            (TokenKind::QOperator, "close]'".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    assert_eq!(state.sql_line_state, SqlLineState::Default);

    // Dollar-quoted string spans lines.
    let (tokens, state) = sql.tokenize_line("SELECT $$line1", LexState::default());
    assert_eq!(tokens.last().unwrap().kind, TokenKind::String);
    assert_eq!(
        state.sql_line_state,
        SqlLineState::DollarQuote("$$".to_string())
    );
    let (tokens, state) = sql.tokenize_line("line2$$ x", state);
    assert_eq!(
        token_texts("line2$$ x", &tokens),
        vec![
            (TokenKind::String, "line2$$".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    assert_eq!(state.sql_line_state, SqlLineState::Default);

    // Unterminated block comment at end of input keeps its state.
    let (tokens, state) = sql.tokenize_line("/* forever", LexState::default());
    assert_eq!(
        token_texts("/* forever", &tokens),
        vec![(TokenKind::Comment, "/* forever".to_string())]
    );
    assert_eq!(state.sql_line_state, SqlLineState::BlockComment);
}

#[test]
fn sql_style_resolution() {
    let table = crate::style::StyleTable::embedded();
    let sql = table.lexer("sql").expect("sql styles");
    for (kind, name) in [
        (TokenKind::Keyword, "KEYWORD"),
        (TokenKind::Keyword2, "USER1"),
        (TokenKind::Type3, "KEYWORD2"),
        (TokenKind::Number, "NUMBER"),
        (TokenKind::String, "STRING"),
        (TokenKind::String2, "STRING2"),
        (TokenKind::Operator, "OPERATOR"),
        (TokenKind::Comment, "COMMENT"),
        (TokenKind::CommentLine, "COMMENT LINE"),
        (TokenKind::CommentDoc, "COMMENT DOC"),
        (TokenKind::QOperator, "Q OPERATOR"),
        // The bundled sql table has no dedicated SQLPLUS / COMMENT DOC
        // KEYWORD / COMMENT DOC KEYWORD ERROR / QUOTED IDENTIFIER styles,
        // so these fall back to the closest existing style.
        (TokenKind::SqlPlus, "KEYWORD"),
        (TokenKind::SqlPlusPrompt, "STRING"),
        (TokenKind::SqlPlusComment, "COMMENT LINE"),
        (TokenKind::CommentDocKeyword, "COMMENT DOC"),
        (TokenKind::CommentDocKeywordError, "COMMENT DOC"),
        (TokenKind::QuotedIdentifier, "STRING"),
    ] {
        assert_eq!(
            sql.style_for_kind(kind).map(|s| s.name.as_str()),
            Some(name),
            "{kind:?}"
        );
    }
}

#[test]
fn sql_sqlplus_keywords_and_prompt_comment() {
    let sql = lexer("sql");
    assert_eq!(
        tokens_of(&sql, "append"),
        vec![(TokenKind::SqlPlus, "append".to_string())]
    );
    assert_eq!(
        tokens_of(&sql, "prompt SQL+Prompt"),
        vec![
            (TokenKind::SqlPlus, "prompt".to_string()),
            (TokenKind::SqlPlusPrompt, " SQL+Prompt".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&sql, "REMARK sqlplus comment"),
        vec![
            (TokenKind::SqlPlus, "REMARK".to_string()),
            (TokenKind::SqlPlusComment, " sqlplus comment".to_string()),
        ]
    );
    // Upstream `InListAbbreviated`: `a~ppend` accepts `ap` but not the
    // single-letter word `a`.
    assert_eq!(
        tokens_of(&sql, "ap"),
        vec![(TokenKind::SqlPlus, "ap".to_string())]
    );
    assert_eq!(
        tokens_of(&sql, "a<=b;"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "<".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    // SQL keywords take precedence over SQL*Plus commands.
    assert_eq!(
        tokens_of(&sql, "select"),
        vec![(TokenKind::Keyword, "select".to_string())]
    );
    // `pro` matches `pro~mpt` and starts a prompt remainder.
    assert_eq!(
        tokens_of(&sql, "pro hi"),
        vec![
            (TokenKind::SqlPlus, "pro".to_string()),
            (TokenKind::SqlPlusPrompt, " hi".to_string()),
        ]
    );
    // A `type2` word list (`SQL*Plus` in LexSQL) is also honoured.
    let mut custom = lexer("sql");
    custom.types2.insert("foo~bar".to_string());
    assert_eq!(
        tokens_of(&custom, "foobar"),
        vec![(TokenKind::SqlPlus, "foobar".to_string())]
    );
    assert_eq!(
        tokens_of(&custom, "foo tail"),
        vec![
            (TokenKind::SqlPlus, "foo".to_string()),
            (TokenKind::Identifier, "tail".to_string()),
        ]
    );
}

#[test]
fn sql_doc_comment_keywords_and_errors() {
    let sql = lexer("sql");
    assert_eq!(
        tokens_of(&sql, "/** @param x */"),
        vec![
            (TokenKind::CommentDoc, "/** ".to_string()),
            (TokenKind::CommentDocKeyword, "@param".to_string()),
            (TokenKind::CommentDoc, " x */".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&sql, "/*! @return value */"),
        vec![
            (TokenKind::CommentDoc, "/*! ".to_string()),
            (TokenKind::CommentDocKeyword, "@return".to_string()),
            (TokenKind::CommentDoc, " value */".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&sql, "/** \\param name */"),
        vec![
            (TokenKind::CommentDoc, "/** ".to_string()),
            (TokenKind::CommentDocKeyword, "\\param".to_string()),
            (TokenKind::CommentDoc, " name */".to_string()),
        ]
    );
    // `*@see` is accepted because the previous character is `*`.
    assert_eq!(
        tokens_of(&sql, "/** *@see */"),
        vec![
            (TokenKind::CommentDoc, "/** *".to_string()),
            (TokenKind::CommentDocKeyword, "@see".to_string()),
            (TokenKind::CommentDoc, " */".to_string()),
        ]
    );
    // Unknown keywords and non-space terminators become errors.
    assert_eq!(
        tokens_of(&sql, "/** @error */"),
        vec![
            (TokenKind::CommentDoc, "/** ".to_string()),
            (TokenKind::CommentDocKeywordError, "@error".to_string()),
            (TokenKind::CommentDoc, " */".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&sql, "/** @param, x */"),
        vec![
            (TokenKind::CommentDoc, "/** ".to_string()),
            (TokenKind::CommentDocKeywordError, "@param".to_string()),
            (TokenKind::CommentDoc, ", x */".to_string()),
        ]
    );
    // A `@` not preceded by space/`*` stays plain comment text.
    assert_eq!(
        tokens_of(&sql, "/** foo@bar */"),
        vec![(TokenKind::CommentDoc, "/** foo@bar */".to_string())]
    );
    // A keyword running into the closing delimiter becomes an error
    // together with `*/`.
    let (tokens, state) = sql.tokenize_line("/** @param*/", LexState::default());
    assert_eq!(
        token_texts("/** @param*/", &tokens),
        vec![
            (TokenKind::CommentDoc, "/** ".to_string()),
            (TokenKind::CommentDocKeywordError, "@param*/".to_string()),
        ]
    );
    assert_eq!(state.sql_line_state, SqlLineState::Default);

    // Doc keywords work on continuation lines and an unclosed line keeps
    // the doc comment state.
    let (tokens, state) = sql.tokenize_line("/**", LexState::default());
    assert_eq!(
        token_texts("/**", &tokens),
        vec![(TokenKind::CommentDoc, "/**".to_string())]
    );
    assert_eq!(state.sql_line_state, SqlLineState::BlockCommentDoc);
    let (tokens, state) = sql.tokenize_line("* @param x", state);
    assert_eq!(
        token_texts("* @param x", &tokens),
        vec![
            (TokenKind::CommentDoc, "* ".to_string()),
            (TokenKind::CommentDocKeyword, "@param".to_string()),
            (TokenKind::CommentDoc, " x".to_string()),
        ]
    );
    assert_eq!(state.sql_line_state, SqlLineState::BlockCommentDoc);
    let (tokens, state) = sql.tokenize_line("*/", state);
    assert_eq!(
        token_texts("*/", &tokens),
        vec![(TokenKind::CommentDoc, "*/".to_string())]
    );
    assert_eq!(state.sql_line_state, SqlLineState::Default);

    let (tokens, state) = sql.tokenize_line("/** @param", LexState::default());
    assert_eq!(
        token_texts("/** @param", &tokens),
        vec![
            (TokenKind::CommentDoc, "/** ".to_string()),
            (TokenKind::CommentDocKeyword, "@param".to_string()),
        ]
    );
    assert_eq!(state.sql_line_state, SqlLineState::BlockCommentDoc);

    // A `type1` word list (PLDoc in LexSQL) extends the keyword set.
    let mut custom = lexer("sql");
    custom.types.insert("customtag".to_string());
    assert_eq!(
        tokens_of(&custom, "/** @customtag */"),
        vec![
            (TokenKind::CommentDoc, "/** ".to_string()),
            (TokenKind::CommentDocKeyword, "@customtag".to_string()),
            (TokenKind::CommentDoc, " */".to_string()),
        ]
    );
}

#[test]
fn sql_numbersign_comments_and_dotted_words() {
    let sql = lexer("sql");
    assert_eq!(
        tokens_of(&sql, "# hash comment"),
        vec![(TokenKind::CommentLine, "# hash comment".to_string())]
    );
    assert_eq!(
        tokens_of(&sql, "SELECT 1 # note"),
        vec![
            (TokenKind::Keyword, "SELECT".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::CommentLine, "# note".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&sql, "foo#bar"),
        vec![
            (TokenKind::Identifier, "foo".to_string()),
            (TokenKind::CommentLine, "#bar".to_string()),
        ]
    );
    // `#` comments have no cross-line state.
    let (_, state) = sql.tokenize_line("# comment", LexState::default());
    assert_eq!(state.sql_line_state, SqlLineState::Default);
    assert_eq!(
        tokens_of(&sql, "dbms_output.disable"),
        vec![(TokenKind::Identifier, "dbms_output.disable".to_string())]
    );
    assert_eq!(
        tokens_of(&sql, "SELECT t.col FROM t"),
        vec![
            (TokenKind::Keyword, "SELECT".to_string()),
            (TokenKind::Identifier, "t.col".to_string()),
            (TokenKind::Keyword, "FROM".to_string()),
            (TokenKind::Identifier, "t".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&sql, "a..b"),
        vec![(TokenKind::Identifier, "a..b".to_string())]
    );
    // Dotted words match keyword classes as a single token.
    let mut custom = lexer("sql");
    custom.types3.insert("dbms_output.disable".to_string());
    assert_eq!(
        tokens_of(&custom, "dbms_output.disable"),
        vec![(TokenKind::Type3, "dbms_output.disable".to_string())]
    );
}

#[test]
fn sql_state_resets_for_embedded_markup() {
    let sql = lexer("sql");
    for line in [
        "/* open", "/** open", "'open", "\"open", "`open", "[open", "q'[open", "$$open",
    ] {
        let (_, mut state) = sql.tokenize_line(line, LexState::default());
        assert_ne!(
            state.sql_line_state,
            SqlLineState::Default,
            "{line} should leave a multi-line state"
        );
        state.reset_embedded_code_state();
        assert_eq!(state, LexState::default(), "{line}");
    }
}

#[test]
fn sql_comments_and_pascal_block() {
    let sql = Lexer::for_language(Language::from_name("sql")).unwrap();
    let (tokens, _) = sql.tokenize_line("SELECT 1 -- note", LexState::default());
    assert!(tokens.iter().any(|t| t.kind == TokenKind::CommentLine));
    let (tokens, _) = sql.tokenize_line("a /* b */ c", LexState::default());
    assert!(tokens.iter().any(|t| t.kind == TokenKind::Comment));

    let pascal = Lexer::for_language(Language::from_name("pascal")).unwrap();
    let (tokens, _) = pascal.tokenize_line("x := 1 { note } y", LexState::default());
    assert!(tokens.iter().any(|t| t.kind == TokenKind::Comment));

    let tex = Lexer::for_language(Language::from_name("tex")).unwrap();
    let (tokens, _) = tex.tokenize_line("\\section{a} % note", LexState::default());
    assert!(tokens.iter().any(|t| t.kind == TokenKind::CommentLine));
}
