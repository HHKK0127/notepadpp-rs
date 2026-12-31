use super::*;

#[test]
fn udl_lexer_decodes_pua_keywords_and_comments() {
    let pua = "\u{E000}";
    let xml = format!(
        "<NotepadPlus><UserLang name=\"Pua\" ext=\"pua\"><KeywordLists><Keywords name=\"Comments\">00{pua} 01 02/* 03*/</Keywords><Keywords name=\"Keywords1\">{pua}word plain</Keywords></KeywordLists></UserLang></NotepadPlus>"
    );
    let def = crate::udl::UdlDef::parse_strict(&xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);
    assert!(lexer.keywords.contains(&format!("{pua}word")));
    assert_eq!(lexer.comment_line.as_deref(), Some(pua));
    let line = format!("{pua} marker");
    let (tokens, _) = lexer.tokenize_line(&line, LexState::default());
    assert!(
        tokens
            .iter()
            .any(|token| token.kind == TokenKind::CommentLine),
        "{tokens:?}"
    );
}

#[test]
fn udl_lexer_uses_custom_keywords_and_comments() {
    let xml = r#"<NotepadPlus><UserLang name="Mini" ext="mn">
            <KeywordLists>
                <Keywords name="Comments">00// 01 02/* 03*/</Keywords>
                <Keywords name="Keywords1">alpha beta</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let defs = crate::udl::UdlDef::parse(xml);
    let lexer = Lexer::for_udl(&defs[0]);
    let (tokens, _) = lexer.tokenize_line("alpha beta // note", LexState::default());
    assert!(tokens.iter().any(|t| t.kind == TokenKind::Keyword));
    assert!(tokens.iter().any(|t| t.kind == TokenKind::CommentLine));
    // Block comments from the UDL are honoured.
    let (tokens, state) = lexer.tokenize_line("code /* open", LexState::default());
    assert!(tokens.iter().any(|t| t.kind == TokenKind::Comment));
    assert!(state.in_block_comment);
}

#[test]
fn udl_lexer_applies_operators_numbers_delimiters_and_prefix() {
    let xml = r#"<NotepadPlus><UserLang name="Rich" ext="rch">
            <Settings>
                <Global caseIgnored="no" decimalSeparator="0" />
                <Prefix Keywords1="yes" Keywords2="no" />
            </Settings>
            <KeywordLists>
                <Keywords name="Comments">00// 01 02/* 03*/</Keywords>
                <Keywords name="Operators1">&lt;&lt; += -&gt; + -</Keywords>
                <Keywords name="Operators2">**</Keywords>
                <Keywords name="Numbers, prefix1">0x</Keywords>
                <Keywords name="Numbers, prefix2">$</Keywords>
                <Keywords name="Numbers, extras1">0123456789abcdefABCDEF_</Keywords>
                <Keywords name="Numbers, suffix1">u</Keywords>
                <Keywords name="Numbers, range">..</Keywords>
                <Keywords name="Delimiters">00[ 01\ 02] 03` 04\ 05` 06~~~ 07\ 08((EOL))</Keywords>
                <Keywords name="Keywords1">foo</Keywords>
                <Keywords name="Keywords2">bar</Keywords>
            </KeywordLists>
            <Styles>
                <WordsStyle name="DEFAULT" fgColor="000000" fontStyle="0" />
                <WordsStyle name="NUMBERS" fgColor="FF8000" fontStyle="0" />
                <WordsStyle name="OPERATORS" fgColor="8080FF" fontStyle="1" />
                <WordsStyle name="DELIMITERS1" fgColor="8000FF" fontStyle="2" />
                <WordsStyle name="DELIMITERS2" fgColor="008000" fontStyle="0" />
                <WordsStyle name="DELIMITERS3" fgColor="000080" fontStyle="3" />
                <WordsStyle name="KEYWORDS1" fgColor="0000FF" fontStyle="1" />
                <WordsStyle name="KEYWORDS2" fgColor="FF0000" fontStyle="0" />
            </Styles>
        </UserLang></NotepadPlus>"#;
    let defs = crate::udl::UdlDef::parse(xml);
    let def = &defs[0];
    let lexer = Lexer::for_udl(def);
    let line = "foo foobar bar barbaz << += -> ** + - 0xFFu 0x1A..0x1F $FF 12";
    let tokens = tokens_of(&lexer, line);
    assert!(tokens.contains(&(TokenKind::Keyword, "foo".to_string())));
    assert!(tokens.contains(&(TokenKind::Keyword, "foobar".to_string())));
    assert!(tokens.contains(&(TokenKind::Keyword2, "bar".to_string())));
    assert!(!tokens.iter().any(|(_, text)| text == "barbaz"));
    for op in ["<<", "+=", "->", "**", "+", "-"] {
        assert!(
            tokens.contains(&(TokenKind::Operator, op.to_string())),
            "operator {op:?} missing in {tokens:?}"
        );
    }
    for number in ["0xFFu", "0x1A..0x1F", "$FF", "12"] {
        assert!(
            tokens.contains(&(TokenKind::Number, number.to_string())),
            "number {number:?} missing in {tokens:?}"
        );
    }

    // Delimiters: escapes, quote pairs and EOL-closed groups.
    let delim_line = "x [a\\]b] y `code` ~~~raw";
    let (dtokens, dstate) = lexer.tokenize_line(delim_line, LexState::default());
    assert_eq!(dstate.udl_delimiter, None);
    let delim_texts = |kind: TokenKind| -> String {
        dtokens
            .iter()
            .filter(|token| token.kind == kind)
            .map(|token| {
                delim_line
                    .chars()
                    .skip(token.start)
                    .take(token.end - token.start)
                    .collect::<String>()
            })
            .collect()
    };
    assert_eq!(delim_texts(TokenKind::Delimiter(1)), "[a\\]b]");
    assert_eq!(delim_texts(TokenKind::Delimiter(2)), "`code`");
    assert_eq!(delim_texts(TokenKind::Delimiter(3)), "~~~raw");

    // A delimiter left open carries across lines and resets on close.
    let (first, state) = lexer.tokenize_line("x [a", LexState::default());
    assert_eq!(state.udl_delimiter, Some(1));
    assert!(
        first
            .iter()
            .any(|token| token.kind == TokenKind::Delimiter(1))
    );
    let (second, state) = lexer.tokenize_line("b] y", state);
    assert_eq!(state.udl_delimiter, None);
    assert!(second.iter().any(|token| {
        token.kind == TokenKind::Delimiter(1) && token.start == 0 && token.end == 2
    }));
    let (_, mut leaked) = lexer.tokenize_line("[open", LexState::default());
    assert_eq!(leaked.udl_delimiter, Some(1));
    leaked.reset_embedded_code_state();
    assert_eq!(leaked.udl_delimiter, None);

    // Style resolution picks the matching UDL WordsStyle entries.
    let style = crate::style::LexerStyle::from_udl(def);
    for (kind, name) in [
        (TokenKind::Keyword, "KEYWORDS1"),
        (TokenKind::Keyword2, "KEYWORDS2"),
        (TokenKind::Number, "NUMBERS"),
        (TokenKind::Operator, "OPERATORS"),
        (TokenKind::Delimiter(1), "DELIMITERS1"),
        (TokenKind::Delimiter(2), "DELIMITERS2"),
        (TokenKind::Delimiter(3), "DELIMITERS3"),
    ] {
        assert_eq!(
            style.style_for_kind(kind).map(|s| s.name.as_str()),
            Some(name),
            "{kind:?}"
        );
    }
}

#[test]
fn udl_decimal_separator_comma_and_operators_fallback() {
    let xml = r#"<NotepadPlus><UserLang name="Comma" ext="cma">
            <Settings><Global caseIgnored="no" decimalSeparator="1" /></Settings>
            <KeywordLists>
                <Keywords name="Operators1">:= +</Keywords>
                <Keywords name="Numbers, prefix1"></Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let defs = crate::udl::UdlDef::parse(xml);
    let lexer = Lexer::for_udl(&defs[0]);
    let tokens = tokens_of(&lexer, "x := 1,25 + 3.5 * y");
    assert!(tokens.contains(&(TokenKind::Number, "1,25".to_string())));
    assert!(tokens.contains(&(TokenKind::Number, "3".to_string())));
    assert!(tokens.contains(&(TokenKind::Operator, ":=".to_string())));
    assert!(tokens.contains(&(TokenKind::Operator, "+".to_string())));
    // `*` is not listed in Operators1 for this UDL.
    assert!(!tokens.contains(&(TokenKind::Operator, "*".to_string())));
}

#[test]
fn udl_multipart_keywords_match_longest_with_boundaries_and_classes() {
    let xml = r#"<NotepadPlus><UserLang name="Multi" ext="mul">
            <Settings><Global caseIgnored="yes" /></Settings>
            <KeywordLists>
                <Keywords name="Comments">00//</Keywords>
                <Keywords name="Keywords1">"else if" plain</Keywords>
                <Keywords name="Keywords2">'begin end' begin end</Keywords>
                <Keywords name="Keywords3">alpha\vbeta gamma\bdelta</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse(xml).remove(0);
    let lexer = Lexer::for_udl(&def);
    let token_text = |line: &str, tokens: &[Token], kind: TokenKind| -> Vec<String> {
        tokens
            .iter()
            .filter(|token| token.kind == kind)
            .map(|token| line[token.start..token.end].to_string())
            .collect()
    };

    // Case-insensitive match spans the separator whitespace run.
    let line = "ELSE   IF x";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(
        token_text(line, &tokens, TokenKind::Keyword),
        vec!["ELSE   IF"]
    );
    // A partial prefix of the second part must not match, and the
    // first part alone is not a separate keyword.
    let line = "else iffy";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert!(
        !tokens.iter().any(|token| token.kind == TokenKind::Keyword),
        "{tokens:?}"
    );

    // Single-quoted phrases use horizontal separators.
    let line = "BEGIN\tend";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(
        token_text(line, &tokens, TokenKind::Keyword2),
        vec!["BEGIN\tend"]
    );

    // `\v` / `\b` escape syntax in Keywords3 maps to Type.
    let line = "alpha   beta gamma\tdelta";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(
        token_text(line, &tokens, TokenKind::Type),
        vec!["alpha   beta", "gamma\tdelta"]
    );

    // Other keyword classes still work normally.
    let line = "plain begin";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(token_text(line, &tokens, TokenKind::Keyword), vec!["plain"]);
    assert_eq!(
        token_text(line, &tokens, TokenKind::Keyword2),
        vec!["begin"]
    );

    // Prefix keywords extend a matched multi-part keyword through the
    // following word, while single prefix words keep working.
    let xml = r#"<NotepadPlus><UserLang name="PrefixMulti" ext="pm">
            <Settings><Global caseIgnored="no" /><Prefix Keywords1="yes" /></Settings>
            <KeywordLists>
                <Keywords name="Keywords1">"else if" pref</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);
    let line = "else if next word";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(
        token_text(line, &tokens, TokenKind::Keyword),
        vec!["else if next"]
    );
    let line = "prefix";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(
        token_text(line, &tokens, TokenKind::Keyword),
        vec!["prefix"]
    );
}

#[test]
fn udl_multipart_keywords_longest_match_same_prefix_and_cross_class() {
    let xml = r#"<NotepadPlus><UserLang name="Overlap" ext="ovl">
            <Settings><Global caseIgnored="no" /></Settings>
            <KeywordLists>
                <Keywords name="Keywords1">"a b" "a b c"</Keywords>
                <Keywords name="Keywords2">"a b c d"</Keywords>
                <Keywords name="Keywords3">p\vq p\bq</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);
    let token_text = |line: &str, tokens: &[Token], kind: TokenKind| -> Vec<String> {
        tokens
            .iter()
            .filter(|token| token.kind == kind)
            .map(|token| line[token.start..token.end].to_string())
            .collect()
    };

    // Same first part: `a b c` wins over `a b` within one class.
    let line = "a b c!";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(token_text(line, &tokens, TokenKind::Keyword), vec!["a b c"]);

    // Cross-class competition: the longer `a b c d` (Keywords2) wins over
    // `a b` and `a b c` (Keywords1).
    let line = "a b c d";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(
        token_text(line, &tokens, TokenKind::Keyword2),
        vec!["a b c d"]
    );
    assert!(token_text(line, &tokens, TokenKind::Keyword).is_empty());

    // A partial identifier continuation rejects the longer keyword and
    // falls back to the shorter valid match.
    let line = "a b cx";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(token_text(line, &tokens, TokenKind::Keyword), vec!["a b"]);

    // `\v` accepts vertical whitespace separators; `\b` accepts only
    // horizontal whitespace.
    let line = "p\u{000B}q";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(
        token_text(line, &tokens, TokenKind::Type),
        vec!["p\u{000B}q"]
    );
    let line = "p q";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(token_text(line, &tokens, TokenKind::Type), vec!["p q"]);
    let line = "p\tq";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(token_text(line, &tokens, TokenKind::Type), vec!["p\tq"]);
}

#[test]
fn udl_force_pure_lc_controls_line_comment_position() {
    fn parse(value: Option<&str>) -> crate::udl::UdlDef {
        let attr = value
            .map(|value| format!(" forcePureLC=\"{value}\""))
            .unwrap_or_default();
        let xml = format!(
            r#"<NotepadPlus><UserLang name="Pure" ext="pur">
                <Settings><Global caseIgnored="no"{attr} /></Settings>
                <KeywordLists>
                    <Keywords name="Comments">00# 01 02/* 03*/</Keywords>
                    <Keywords name="Keywords1">code</Keywords>
                </KeywordLists>
            </UserLang></NotepadPlus>"#
        );
        crate::udl::UdlDef::parse(&xml).remove(0)
    }
    fn has_line_comment(lexer: &Lexer, line: &str) -> bool {
        let (tokens, _) = lexer.tokenize_line(line, LexState::default());
        tokens
            .iter()
            .any(|token| token.kind == TokenKind::CommentLine)
    }

    for def in [parse(None), parse(Some("0"))] {
        assert_eq!(def.force_pure_lc, 0);
        let lexer = Lexer::for_udl(&def);
        assert!(has_line_comment(&lexer, "# at start"));
        assert!(has_line_comment(&lexer, "  # indented"));
        assert!(has_line_comment(&lexer, "code # trailing"));
    }

    let def = parse(Some("1"));
    assert_eq!(def.force_pure_lc, 1);
    let lexer = Lexer::for_udl(&def);
    assert!(has_line_comment(&lexer, "# at start"));
    assert!(!has_line_comment(&lexer, "  # indented"));
    assert!(!has_line_comment(&lexer, "code # trailing"));

    let def = parse(Some("2"));
    assert_eq!(def.force_pure_lc, 2);
    let lexer = Lexer::for_udl(&def);
    assert!(has_line_comment(&lexer, "# at start"));
    assert!(has_line_comment(&lexer, "  \t# indented"));
    assert!(!has_line_comment(&lexer, "code # trailing"));
}
