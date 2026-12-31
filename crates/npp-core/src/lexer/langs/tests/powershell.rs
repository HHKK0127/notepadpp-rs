use super::*;

#[test]
fn powershell_comments_and_doc_keywords() {
    let ps = lexer("powershell");
    assert_eq!(
        tokens_of(&ps, "# note"),
        vec![(TokenKind::Comment, "# note".to_string())]
    );
    assert_eq!(
        tokens_of(&ps, "  # indented"),
        vec![(TokenKind::Comment, "# indented".to_string())]
    );
    assert_eq!(
        tokens_of(&ps, "x = 1 # tail"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Comment, "# tail".to_string()),
        ]
    );
    // Upstream only checks `#region` / `#endregion` in its fold pass; the
    // colorizer treats them like any other `#` line comment.
    assert_eq!(
        tokens_of(&ps, "#region Setup"),
        vec![(TokenKind::Comment, "#region Setup".to_string())]
    );
    assert_eq!(
        tokens_of(&ps, "  #endregion"),
        vec![(TokenKind::Comment, "#endregion".to_string())]
    );
    assert_eq!(
        tokens_of(&ps, "<# stream #>"),
        vec![(TokenKind::CommentStream, "<# stream #>".to_string())]
    );
    // `<#>` closes on the opener's `#`, matching LexPowerShell.
    assert_eq!(
        tokens_of(&ps, "<#>"),
        vec![(TokenKind::CommentStream, "<#>".to_string())]
    );
    // Doc keywords are only recognised at the start of a continued line.
    assert_eq!(
        tokens_of(&ps, "<# .SYNOPSIS #>"),
        vec![(TokenKind::CommentStream, "<# .SYNOPSIS #>".to_string())]
    );

    let (tokens, state) = ps.tokenize_line("<#", LexState::default());
    assert_eq!(
        token_texts("<#", &tokens),
        vec![(TokenKind::CommentStream, "<#".to_string())]
    );
    assert!(state.in_block_comment);

    let (tokens, state) = ps.tokenize_line("  .SYNOPSIS", state);
    assert_eq!(
        token_texts("  .SYNOPSIS", &tokens),
        vec![
            (TokenKind::CommentStream, "  ".to_string()),
            (TokenKind::CommentDocKeyword, ".SYNOPSIS".to_string()),
        ]
    );
    assert!(state.in_block_comment);

    let (tokens, state) = ps.tokenize_line(".NOPE", state);
    assert_eq!(
        token_texts(".NOPE", &tokens),
        vec![(TokenKind::CommentStream, ".NOPE".to_string())]
    );
    assert!(state.in_block_comment);

    let (tokens, state) = ps.tokenize_line("#> Get-Item", state);
    assert_eq!(
        token_texts("#> Get-Item", &tokens),
        vec![
            (TokenKind::CommentStream, "#>".to_string()),
            (TokenKind::Keyword2, "Get-Item".to_string()),
        ]
    );
    assert!(!state.in_block_comment);

    // A known doc keyword followed by the closing delimiter.
    let (_, state) = ps.tokenize_line("<#", LexState::default());
    let (tokens, state) = ps.tokenize_line(".LINK #>", state);
    assert_eq!(
        token_texts(".LINK #>", &tokens),
        vec![
            (TokenKind::CommentDocKeyword, ".LINK".to_string()),
            (TokenKind::CommentStream, " #>".to_string()),
        ]
    );
    assert!(!state.in_block_comment);

    // CRLF input ignores the trailing carriage return.
    let (tokens, _) = ps.tokenize_line("# note\r", LexState::default());
    assert_eq!(
        token_texts("# note\r", &tokens),
        vec![(TokenKind::Comment, "# note".to_string())]
    );
}

#[test]
fn powershell_strings_escapes_and_here_strings() {
    let ps = lexer("powershell");
    assert_eq!(
        tokens_of(&ps, "'single'"),
        vec![(TokenKind::Char, "'single'".to_string())]
    );
    assert_eq!(
        tokens_of(&ps, "\"double\""),
        vec![(TokenKind::String, "\"double\"".to_string())]
    );
    assert_eq!(
        tokens_of(&ps, r#""a `"b`" c # not comment""#),
        vec![(
            TokenKind::String,
            r#""a `"b`" c # not comment""#.to_string()
        )]
    );
    // Backtick escape in the default state skips the next character.
    assert_eq!(
        tokens_of(&ps, "`# not comment"),
        vec![
            (TokenKind::Identifier, "not".to_string()),
            (TokenKind::Identifier, "comment".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&ps, "`\"not string"),
        vec![
            (TokenKind::Identifier, "not".to_string()),
            (TokenKind::Identifier, "string".to_string()),
        ]
    );

    // Both quote styles carry across lines in LexPowerShell.
    let (tokens, state) = ps.tokenize_line("\"first", LexState::default());
    assert_eq!(
        token_texts("\"first", &tokens),
        vec![(TokenKind::String, "\"first".to_string())]
    );
    assert_eq!(state.in_string, Some('"'));
    let (tokens, state) = ps.tokenize_line("second\" after", state);
    assert_eq!(
        token_texts("second\" after", &tokens),
        vec![
            (TokenKind::String, "second\"".to_string()),
            (TokenKind::Identifier, "after".to_string()),
        ]
    );
    assert_eq!(state.in_string, None);

    let (tokens, state) = ps.tokenize_line("'first", LexState::default());
    assert_eq!(
        token_texts("'first", &tokens),
        vec![(TokenKind::Char, "'first".to_string())]
    );
    assert_eq!(state.in_string, Some('\''));
    let (tokens, state) = ps.tokenize_line("second' after", state);
    assert_eq!(
        token_texts("second' after", &tokens),
        vec![
            (TokenKind::Char, "second'".to_string()),
            (TokenKind::Identifier, "after".to_string()),
        ]
    );
    assert_eq!(state.in_string, None);

    // Double-quoted here-string spans lines and closes only at column 0.
    let opener = "$x = @\"";
    let (tokens, state) = ps.tokenize_line(opener, LexState::default());
    assert_eq!(
        token_texts(opener, &tokens),
        vec![
            (TokenKind::Variable, "$x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::HereString, "@\"".to_string()),
        ]
    );
    assert_eq!(state.powershell_here_quote, Some('"'));
    let body = "Get-Item # not code";
    let (tokens, state) = ps.tokenize_line(body, state);
    assert_eq!(
        token_texts(body, &tokens),
        vec![(TokenKind::HereString, body.to_string())]
    );
    assert_eq!(state.powershell_here_quote, Some('"'));
    let (tokens, state) = ps.tokenize_line("  \"@", state);
    assert_eq!(
        token_texts("  \"@", &tokens),
        vec![(TokenKind::HereString, "  \"@".to_string())]
    );
    assert_eq!(state.powershell_here_quote, Some('"'));
    let closer = "\"@ | Out-File";
    let (tokens, state) = ps.tokenize_line(closer, state);
    assert_eq!(
        token_texts(closer, &tokens),
        vec![
            (TokenKind::HereString, "\"@".to_string()),
            (TokenKind::Operator, "|".to_string()),
            (TokenKind::Keyword2, "Out-File".to_string()),
        ]
    );
    assert_eq!(state.powershell_here_quote, None);

    // Single-quoted here-string keeps `$var` literal.
    let opener = "$t = @'";
    let (tokens, state) = ps.tokenize_line(opener, LexState::default());
    assert_eq!(
        token_texts(opener, &tokens),
        vec![
            (TokenKind::Variable, "$t".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::HereCharacter, "@'".to_string()),
        ]
    );
    assert_eq!(state.powershell_here_quote, Some('\''));
    let body = "literal $x 'quoted'";
    let (tokens, state) = ps.tokenize_line(body, state);
    assert_eq!(
        token_texts(body, &tokens),
        vec![(TokenKind::HereCharacter, body.to_string())]
    );
    let (tokens, state) = ps.tokenize_line("'@", state);
    assert_eq!(
        token_texts("'@", &tokens),
        vec![(TokenKind::HereCharacter, "'@".to_string())]
    );
    assert_eq!(state.powershell_here_quote, None);
}

#[test]
fn powershell_variables_keywords_and_numbers() {
    let ps = lexer("powershell");
    assert_eq!(
        tokens_of(&ps, "$name = 1"),
        vec![
            (TokenKind::Variable, "$name".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&ps, "$env:PATH"),
        vec![(TokenKind::Variable, "$env:PATH".to_string())]
    );
    assert_eq!(
        tokens_of(&ps, "$global:count += 2"),
        vec![
            (TokenKind::Variable, "$global:count".to_string()),
            (TokenKind::Operator, "+=".to_string()),
            (TokenKind::Number, "2".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&ps, "Get-Item"),
        vec![(TokenKind::Keyword2, "Get-Item".to_string())]
    );
    assert_eq!(
        tokens_of(&ps, "GET-ITEM"),
        vec![(TokenKind::Keyword2, "GET-ITEM".to_string())]
    );
    assert_eq!(
        tokens_of(&ps, "gci"),
        vec![(TokenKind::Type, "gci".to_string())]
    );
    assert_eq!(
        tokens_of(&ps, "ADD-MPPREFERENCE"),
        vec![(TokenKind::Function, "ADD-MPPREFERENCE".to_string())]
    );
    assert_eq!(
        tokens_of(&ps, "foreach"),
        vec![(TokenKind::Keyword, "foreach".to_string())]
    );
    assert_eq!(
        tokens_of(&ps, "function Get-Thing { return 1 }"),
        vec![
            (TokenKind::Keyword, "function".to_string()),
            (TokenKind::Identifier, "Get-Thing".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Keyword, "return".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&ps, "if ($x -eq 1) { $y += 2 }"),
        vec![
            (TokenKind::Keyword, "if".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Variable, "$x".to_string()),
            (TokenKind::Operator, "-".to_string()),
            (TokenKind::Identifier, "eq".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Variable, "$y".to_string()),
            (TokenKind::Operator, "+=".to_string()),
            (TokenKind::Number, "2".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );

    for line in ["42", "0xFF", "3.14", ".5", "1e+5", "10L", "1abc"] {
        assert_eq!(
            tokens_of(&ps, line),
            vec![(TokenKind::Number, line.to_string())],
            "{line}"
        );
    }
    // A numeric prefix followed by non-numeric word chars becomes an
    // identifier, as in LexPowerShell's NUMBER -> IDENTIFIER fallback.
    assert_eq!(
        tokens_of(&ps, "1xyz"),
        vec![(TokenKind::Identifier, "1xyz".to_string())]
    );
    assert_eq!(
        tokens_of(&ps, "1..2"),
        vec![
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, "..".to_string()),
            (TokenKind::Number, "2".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&ps, "foo.5"),
        vec![
            (TokenKind::Identifier, "foo".to_string()),
            (TokenKind::Number, ".5".to_string()),
        ]
    );
}

#[test]
fn powershell_styles_resolve() {
    let table = crate::style::StyleTable::embedded();
    let ps = table.lexer("powershell").expect("powershell styles");
    for (kind, name, color) in [
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::CommentStream, "COMMENT STREAM", 0x008080),
        (
            TokenKind::CommentDocKeyword,
            "COMMENT DOC KEYWORD",
            0x008080,
        ),
        (TokenKind::String, "STRING", 0x808080),
        (TokenKind::Char, "CHARACTER", 0x808080),
        (TokenKind::HereString, "HERE STRING", 0x808080),
        (TokenKind::HereCharacter, "HERE CHARACTER", 0x808080),
        (TokenKind::Variable, "VARIABLE", 0x000000),
        (TokenKind::Number, "NUMBER", 0xFF8000),
        (TokenKind::Operator, "OPERATOR", 0x000080),
        (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
        (TokenKind::Keyword2, "CMDLET", 0x8000FF),
        (TokenKind::Type, "ALIAS", 0x0080FF),
        (TokenKind::Function, "FUNCTION", 0xC40062),
        (TokenKind::Type3, "USER KEYWORDS", 0x800000),
        (TokenKind::Identifier, "IDENTIFIER", 0x000000),
    ] {
        let resolved = ps
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn powershell_state_resets_for_embedded_markup() {
    let mut state = LexState {
        in_block_comment: true,
        in_string: Some('"'),
        powershell_here_quote: Some('"'),
        ..LexState::default()
    };
    state.reset_embedded_code_state();
    assert!(!state.in_block_comment);
    assert_eq!(state.in_string, None);
    assert_eq!(state.powershell_here_quote, None);
}
