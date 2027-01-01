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
    let line = "foo foobar bar barbaz << += -> ** + - 0x1..0x2 0xFFu $FF 12";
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
    for number in ["0x1..0x2", "$FF", "12"] {
        assert!(
            tokens.contains(&(TokenKind::Number, number.to_string())),
            "number {number:?} missing in {tokens:?}"
        );
    }
    // Upstream `IsNumber` rejects prefix1 followed by extras/suffix (`0xFFu`)
    // instead of treating the whole token as a number.
    assert!(
        !tokens
            .iter()
            .any(|(kind, text)| *kind == TokenKind::Number && text == "0xFFu"),
        "{tokens:?}"
    );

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
    // A dot is not the active decimal separator, so upstream `IsNumber`
    // rejects `3.5` as a whole instead of returning `3` (or `5`).
    assert!(
        !tokens.iter().any(|(kind, text)| *kind == TokenKind::Number
            && (text == "3" || text == "3.5" || text == "5")),
        "{tokens:?}"
    );
    assert!(tokens.contains(&(TokenKind::Operator, ":=".to_string())));
    assert!(tokens.contains(&(TokenKind::Operator, "+".to_string())));
    // `*` is not listed in Operators1 for this UDL.
    assert!(!tokens.contains(&(TokenKind::Operator, "*".to_string())));
    let tokens = tokens_of(&lexer, "3.5");
    assert!(
        !tokens.iter().any(|(kind, _)| *kind == TokenKind::Number),
        "{tokens:?}"
    );
    // Recognition resumes after an operator boundary.
    let tokens = tokens_of(&lexer, "3.5+1");
    assert!(
        !tokens
            .iter()
            .any(|(kind, text)| *kind == TokenKind::Number && text == "3"),
        "{tokens:?}"
    );
    assert!(
        tokens.contains(&(TokenKind::Number, "1".to_string())),
        "{tokens:?}"
    );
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
                <Keywords name="Operators1">!</Keywords>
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

#[test]
fn udl_nested_delimiters_follow_style_nesting_masks() {
    let xml = r#"<NotepadPlus><UserLang name="Nest" ext="nst">
            <Settings><Global caseIgnored="no" /></Settings>
            <KeywordLists>
                <Keywords name="Delimiters">00[ 01\ 02] 03( 04\ 05)</Keywords>
            </KeywordLists>
            <Styles>
                <WordsStyle name="DELIMITERS1" nesting="3" />
                <WordsStyle name="DELIMITERS2" nesting="0" />
            </Styles>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);
    let line = "[a (b [c] d) e]";
    let (tokens, state) = lexer.tokenize_line(line, LexState::default());
    let texts = |kind: TokenKind| -> String {
        tokens
            .iter()
            .filter(|token| token.kind == kind)
            .map(|token| line[token.start..token.end].to_string())
            .collect()
    };
    assert_eq!(texts(TokenKind::Delimiter(1)), "[a  e]");
    // Group 2 has nesting=0, so `(b [c] d)` is one delimiter body.
    assert_eq!(texts(TokenKind::Delimiter(2)), "(b [c] d)");
    assert_eq!(state.udl_delimiter, None);

    // Nested delimiters carry across lines and unwind one frame at a time.
    let (_, state) = lexer.tokenize_line("[a (b", LexState::default());
    assert_eq!(state.udl_delimiter, Some(2));
    assert_eq!(state.udl_frames.len(), 2);
    let line2 = "c) d] tail";
    let (tokens, state) = lexer.tokenize_line(line2, state);
    assert_eq!(state.udl_delimiter, None);
    assert!(state.udl_frames.is_empty());
    assert!(tokens.iter().any(|token| {
        token.kind == TokenKind::Delimiter(2) && &line2[token.start..token.end] == "c)"
    }));
    assert!(tokens.iter().any(|token| {
        token.kind == TokenKind::Delimiter(1) && &line2[token.start..token.end] == " d]"
    }));
}

#[test]
fn udl_nested_keywords_operators_numbers_and_comments() {
    // Keywords1 (0x400) + Operators1 (0x1000000) + Numbers (0x4000000).
    let mask = 0x5000400u32;
    let xml = format!(
        r#"<NotepadPlus><UserLang name="NestedTokens" ext="ntk">
            <Settings><Global caseIgnored="no" /></Settings>
            <KeywordLists>
                <Keywords name="Comments">00// 01 02/* 03*/</Keywords>
                <Keywords name="Operators1">++ -&gt;</Keywords>
                <Keywords name="Delimiters">00[ 01\ 02]</Keywords>
                <Keywords name="Keywords1">foo alpha</Keywords>
                <Keywords name="Keywords2">bar</Keywords>
            </KeywordLists>
            <Styles>
                <WordsStyle name="COMMENTS" nesting="{mask}" />
                <WordsStyle name="LINE COMMENTS" nesting="{mask}" />
                <WordsStyle name="DELIMITERS1" nesting="{mask}" />
            </Styles>
        </UserLang></NotepadPlus>"#
    );
    let def = crate::udl::UdlDef::parse_strict(&xml).unwrap().remove(0);
    assert_eq!(def.style_nesting_mask("DELIMITERS1"), mask);
    assert_eq!(def.style_nesting_mask("COMMENTS"), mask);
    let lexer = Lexer::for_udl(&def);

    let line = "x [alpha 42 ++ foo] y";
    let tokens = tokens_of(&lexer, line);
    assert!(
        tokens.contains(&(TokenKind::Keyword, "alpha".to_string())),
        "{tokens:?}"
    );
    assert!(
        tokens.contains(&(TokenKind::Keyword, "foo".to_string())),
        "{tokens:?}"
    );
    // Upstream LexUser keeps operators/numbers in the enclosing delimiter
    // style even when their nesting bits are enabled.
    assert!(!tokens.iter().any(|(kind, _)| *kind == TokenKind::Number));
    assert!(!tokens.iter().any(|(kind, _)| *kind == TokenKind::Operator));

    // Keywords outside the enabled class mask are not promoted.
    let line = "x [bar] y";
    let tokens = tokens_of(&lexer, line);
    assert!(
        !tokens.contains(&(TokenKind::Keyword2, "bar".to_string())),
        "{tokens:?}"
    );

    // Block comment content also honors its nesting mask.
    let line = "/* alpha 42 ++ */ beta";
    let tokens = tokens_of(&lexer, line);
    assert!(
        tokens.contains(&(TokenKind::Keyword, "alpha".to_string())),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|(kind, text)| *kind == TokenKind::Comment && text.contains("42 ++")),
        "{tokens:?}"
    );

    // Line comment content honors its nesting mask too.
    let tokens = tokens_of(&lexer, "// alpha 42 ++");
    assert!(
        tokens.contains(&(TokenKind::CommentLine, "// ".to_string())),
        "{tokens:?}"
    );
    assert!(
        tokens.contains(&(TokenKind::Keyword, "alpha".to_string())),
        "{tokens:?}"
    );
}

#[test]
fn udl_nested_block_comments_and_compound_groups() {
    // Comments style nesting bit 0x100 enables nested block comments.
    let xml = r#"<NotepadPlus><UserLang name="NestComment" ext="ncm">
            <KeywordLists>
                <Keywords name="Comments">00// 01 02/* 03*/</Keywords>
                <Keywords name="Keywords1">after inner</Keywords>
                <Keywords name="Delimiters">03` 04\ 05((EOL `))</Keywords>
            </KeywordLists>
            <Styles>
                <WordsStyle name="COMMENTS" nesting="256" />
            </Styles>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);

    // `/* outer /* inner */ tail` leaves the outer comment open.
    let (tokens, state) = lexer.tokenize_line("/* outer /* inner */ tail", LexState::default());
    assert!(state.in_block_comment, "{tokens:?}");
    assert!(!tokens.iter().any(|token| token.kind == TokenKind::Keyword));
    let (tokens, state) = lexer.tokenize_line("*/ after", state);
    assert!(!state.in_block_comment);
    assert!(
        tokens.iter().any(|token| token.kind == TokenKind::Keyword),
        "{tokens:?}"
    );
    let line2 = "*/ after";
    assert!(tokens.iter().any(|token| {
        token.kind == TokenKind::Keyword && &line2[token.start..token.end] == "after"
    }));

    // Compound SubGroup `((EOL `))` closes on the backtick or at EOL.
    let line = "x `code` y";
    let (tokens, state) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(state.udl_delimiter, None);
    assert!(
        tokens
            .iter()
            .any(|token| token.kind == TokenKind::Delimiter(2)
                && &line[token.start..token.end] == "`code`"),
        "{tokens:?}"
    );
    let (tokens, state) = lexer.tokenize_line("x `open", LexState::default());
    assert_eq!(state.udl_delimiter, None);
    assert!(
        tokens
            .iter()
            .any(|token| token.kind == TokenKind::Delimiter(2)
                && token.start == 2
                && token.end == 7),
        "{tokens:?}"
    );
    let tokens = tokens_of(&lexer, "plain");
    assert!(tokens.is_empty(), "{tokens:?}");
}

#[test]
fn udl_numbers_reject_inactive_decimal_separator_whole_candidate() {
    let comma_xml = r#"<NotepadPlus><UserLang name="CommaNums" ext="cmn">
            <Settings><Global caseIgnored="no" decimalSeparator="1" /></Settings>
            <KeywordLists>
                <Keywords name="Operators1">+</Keywords>
                <Keywords name="Numbers, prefix1">0x</Keywords>
                <Keywords name="Numbers, extras1">0123456789abcdefABCDEF_</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let comma_def = crate::udl::UdlDef::parse_strict(comma_xml)
        .unwrap()
        .remove(0);
    let comma_lexer = Lexer::for_udl(&comma_def);
    for number in ["1,5", ",5", "0x1"] {
        let tokens = tokens_of(&comma_lexer, number);
        assert!(
            tokens.contains(&(TokenKind::Number, number.to_string())),
            "{number:?} -> {tokens:?}"
        );
    }
    for rejected in [".5", "3.5", "3.5e2", "0x1A"] {
        let tokens = tokens_of(&comma_lexer, rejected);
        assert!(
            !tokens.iter().any(|(kind, _)| *kind == TokenKind::Number),
            "{rejected:?} -> {tokens:?}"
        );
    }
    let tokens = tokens_of(&comma_lexer, "3.5+1");
    assert!(
        tokens.contains(&(TokenKind::Operator, "+".to_string())),
        "{tokens:?}"
    );
    assert!(
        tokens.contains(&(TokenKind::Number, "1".to_string())),
        "{tokens:?}"
    );

    let dot_xml = r#"<NotepadPlus><UserLang name="DotNums" ext="dtn">
            <Settings><Global caseIgnored="no" decimalSeparator="0" /></Settings>
            <KeywordLists>
                <Keywords name="Operators1">+</Keywords>
                <Keywords name="Numbers, range">..</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let dot_def = crate::udl::UdlDef::parse_strict(dot_xml).unwrap().remove(0);
    let dot_lexer = Lexer::for_udl(&dot_def);
    for number in [".5", "3.5", "1e5", "1e+5"] {
        let tokens = tokens_of(&dot_lexer, number);
        assert!(
            tokens.contains(&(TokenKind::Number, number.to_string())),
            "{number:?} -> {tokens:?}"
        );
    }
    for rejected in [",5", "3,5", "3,5e2"] {
        let tokens = tokens_of(&dot_lexer, rejected);
        assert!(
            !tokens.iter().any(|(kind, _)| *kind == TokenKind::Number),
            "{rejected:?} -> {tokens:?}"
        );
    }
}

#[test]
fn udl_numbers_follow_lexuser_rules() {
    let xml = r#"<NotepadPlus><UserLang name="NumbersCompat" ext="num">
            <Settings><Global caseIgnored="no" decimalSeparator="0" /></Settings>
            <KeywordLists>
                <Keywords name="Operators1">+ -&gt; *</Keywords>
                <Keywords name="Numbers, prefix1">0x</Keywords>
                <Keywords name="Numbers, prefix2">$</Keywords>
                <Keywords name="Numbers, extras1">0123456789abcdefABCDEF_</Keywords>
                <Keywords name="Numbers, extras2">k</Keywords>
                <Keywords name="Numbers, suffix1">u s</Keywords>
                <Keywords name="Numbers, suffix2">l</Keywords>
                <Keywords name="Numbers, range">..</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);

    for number in [
        "0x1", "-0x1", "0x1..0x2", "$FF", "-$FF", "-12", "12+34", "1..0x2", "1ks", "1l",
    ] {
        let tokens = tokens_of(&lexer, number);
        assert!(
            tokens.iter().any(|(kind, _)| *kind == TokenKind::Number),
            "{number:?} -> {tokens:?}"
        );
    }
    // Upstream `IsNumber` requires a decimal digit directly after prefix1 and
    // forbids extras1/suffix1 after it.
    for rejected in ["0xFFu", "0xFF", "-0x1F", "0x1A..0x1F", "0x1u", "0x1_2"] {
        let tokens = tokens_of(&lexer, rejected);
        assert!(
            !tokens.iter().any(|(kind, _)| *kind == TokenKind::Number),
            "{rejected:?} -> {tokens:?}"
        );
    }
    // `12abc` is not a number: upstream IsNumber rejects trailing text that
    // is neither a boundary (whitespace/operator/comment/delimiter) nor part
    // of the configured number grammar.
    let tokens = tokens_of(&lexer, "12abc");
    assert!(
        !tokens.iter().any(|(kind, _)| *kind == TokenKind::Number),
        "{tokens:?}"
    );
    // extras2 without suffix1 is rejected at the boundary.
    let tokens = tokens_of(&lexer, "1k");
    assert!(
        !tokens.iter().any(|(kind, _)| *kind == TokenKind::Number),
        "{tokens:?}"
    );
    // Anything after suffix2 other than a range boundary rejects the number.
    let tokens = tokens_of(&lexer, "1l2");
    assert!(
        !tokens
            .iter()
            .any(|(kind, text)| *kind == TokenKind::Number && text.starts_with('1')),
        "{tokens:?}"
    );
}

#[test]
fn udl_signed_numbers_do_not_swallow_operators_after_identifiers() {
    let xml = r#"<NotepadPlus><UserLang name="SignedBoundary" ext="sgb">
            <Settings><Global caseIgnored="no" decimalSeparator="0" /></Settings>
            <KeywordLists>
                <Keywords name="Operators1">+ - ( )</Keywords>
                <Keywords name="Numbers, prefix1">0x</Keywords>
                <Keywords name="Numbers, extras1">0123456789abcdefABCDEF_</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);

    for (line, op) in [("x+1", "+"), ("a-1", "-"), ("foo(a-1)", "-")] {
        let tokens = tokens_of(&lexer, line);
        assert!(
            tokens.contains(&(TokenKind::Operator, op.to_string())),
            "{line:?} -> {tokens:?}"
        );
        assert!(
            tokens.contains(&(TokenKind::Number, "1".to_string())),
            "{line:?} -> {tokens:?}"
        );
        assert!(
            !tokens.iter().any(|(kind, text)| {
                *kind == TokenKind::Number && (text.starts_with('+') || text.starts_with('-'))
            }),
            "{line:?} -> {tokens:?}"
        );
    }

    // A leading sign is still part of the number.
    let tokens = tokens_of(&lexer, "-1 + +2");
    assert!(
        tokens.contains(&(TokenKind::Number, "-1".to_string())),
        "{tokens:?}"
    );
    assert!(
        tokens.contains(&(TokenKind::Number, "+2".to_string())),
        "{tokens:?}"
    );
}

#[test]
fn udl_unconfigured_numbers_operators_and_quotes_use_generic_fallback() {
    let xml = r#"<NotepadPlus><UserLang name="LegacyFallback" ext="lgf">
            <Settings><Global caseIgnored="no" /></Settings>
            <KeywordLists>
                <Keywords name="Comments">00// 01 02/* 03*/</Keywords>
                <Keywords name="Keywords1">let keep</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);

    let tokens = tokens_of(&lexer, "let x = 0xFF + 0b101 - 1_000;");
    assert!(
        tokens.contains(&(TokenKind::Keyword, "let".to_string())),
        "{tokens:?}"
    );
    for number in ["0xFF", "0b101", "1_000"] {
        assert!(
            tokens.contains(&(TokenKind::Number, number.to_string())),
            "number {number:?} missing in {tokens:?}"
        );
    }
    for op in ["=", "+", "-", ";"] {
        assert!(
            tokens.contains(&(TokenKind::Operator, op.to_string())),
            "operator {op:?} missing in {tokens:?}"
        );
    }

    let tokens = tokens_of(&lexer, "x += -12");
    assert!(
        tokens.contains(&(TokenKind::Operator, "+=".to_string())),
        "{tokens:?}"
    );
    assert!(
        tokens.contains(&(TokenKind::Operator, "-".to_string())),
        "{tokens:?}"
    );
    assert!(
        tokens.contains(&(TokenKind::Number, "12".to_string())),
        "{tokens:?}"
    );

    let tokens = tokens_of(&lexer, "\"hi\" 'c' // tail");
    assert!(
        tokens.contains(&(TokenKind::String, "\"hi\"".to_string())),
        "{tokens:?}"
    );
    assert!(
        tokens.contains(&(TokenKind::Char, "'c'".to_string())),
        "{tokens:?}"
    );
    assert!(
        tokens.contains(&(TokenKind::CommentLine, "// tail".to_string())),
        "{tokens:?}"
    );

    // An unclosed quote continues on the following line.
    let (tokens, state) = lexer.tokenize_line("let s = \"open", LexState::default());
    assert_eq!(state.in_string, Some('"'));
    assert!(
        tokens.iter().any(|token| token.kind == TokenKind::String),
        "{tokens:?}"
    );
    let (tokens, state) = lexer.tokenize_line("close\" keep", state);
    assert_eq!(state.in_string, None);
    let texts = token_texts("close\" keep", &tokens);
    assert!(
        texts.contains(&(TokenKind::String, "close\"".to_string())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::Keyword, "keep".to_string())),
        "{texts:?}"
    );
}

#[test]
fn udl_delimiter_per_open_entry_close_and_eol_slots() {
    let xml = r#"<NotepadPlus><UserLang name="EntryClose" ext="ecs">
            <KeywordLists>
                <Keywords name="Delimiters">00[ 00{ 01\ 02] 02}</Keywords>
                <Keywords name="Keywords1">tail</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);

    // Each open entry uses its own close: `[` closes only on `]`, `{` only on `}`.
    let (tokens, state) = lexer.tokenize_line("[a}", LexState::default());
    assert_eq!(state.udl_delimiter, Some(1), "{tokens:?}");
    assert!(
        tokens
            .iter()
            .any(|token| token.kind == TokenKind::Delimiter(1) && token.end == 3),
        "{tokens:?}"
    );
    let (tokens, state) = lexer.tokenize_line("b]", state);
    assert_eq!(state.udl_delimiter, None);
    assert!(
        tokens
            .iter()
            .any(|token| token.kind == TokenKind::Delimiter(1))
    );
    let (_, state) = lexer.tokenize_line("{a}", LexState::default());
    assert_eq!(state.udl_delimiter, None);
    // Missing per-entry escape falls back to the first escape entry.
    let (_, state) = lexer.tokenize_line("{a\\}b}", LexState::default());
    assert_eq!(state.udl_delimiter, None);

    // `((EOL <))` in the open slot opens the delimiter at line end.
    let xml = r#"<NotepadPlus><UserLang name="EolOpen" ext="eol">
            <KeywordLists>
                <Keywords name="Delimiters">03((EOL &lt;)) 05&gt;</Keywords>
                <Keywords name="Keywords1">tail</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);
    let (tokens, state) = lexer.tokenize_line("plain", LexState::default());
    assert_eq!(state.udl_delimiter, Some(2));
    assert!(!tokens.iter().any(|t| t.kind == TokenKind::Delimiter(2)));
    let (tokens, state) = lexer.tokenize_line("body>tail", state);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Delimiter(2) && t.end == 5),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && t.start == 5),
        "{tokens:?}"
    );
    // The EOL alternative also matches at the end of a line that ended in code.
    assert_eq!(state.udl_delimiter, Some(2));

    // `((EOL \))` in the escape slot skips the first character of the next line.
    let xml = r#"<NotepadPlus><UserLang name="EolEscape" ext="eoe">
            <KeywordLists>
                <Keywords name="Delimiters">00[ 01((EOL \)) 02]</Keywords>
                <Keywords name="Keywords1">tail</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);
    let (_, state) = lexer.tokenize_line("[keep", LexState::default());
    assert_eq!(state.udl_delimiter, Some(1));
    assert!(state.udl_skip_next_char);
    let (tokens, state) = lexer.tokenize_line("]tail", state);
    assert_eq!(state.udl_delimiter, Some(1));
    assert!(
        tokens.iter().all(|t| t.kind == TokenKind::Delimiter(1)),
        "{tokens:?}"
    );
    assert!(!tokens.iter().any(|t| t.kind == TokenKind::Keyword));
    let (_, state) = lexer.tokenize_line("z]", state);
    assert_eq!(state.udl_delimiter, None);
}

#[test]
fn udl_upstream_comments_continue_and_close_early() {
    let xml = r#"<NotepadPlus><UserLang name="UpComments" ext="upc">
            <KeywordLists>
                <Keywords name="Comments">00# 01\ 02! 03&lt;!-- 04--&gt;</Keywords>
                <Keywords name="Keywords1">code tail</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    assert_eq!(def.comment_line_continue().as_deref(), Some("\\"));
    assert_eq!(def.comment_line_close().as_deref(), Some("!"));
    let lexer = Lexer::for_udl(&def);

    // Upstream `03`/`04` block comments work.
    let line = "<!-- block --> tail";
    let (tokens, state) = lexer.tokenize_line(line, LexState::default());
    assert!(!state.in_block_comment);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Comment && t.start == 0 && t.end == 14),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && &line[t.start..t.end] == "tail"),
        "{tokens:?}"
    );

    // `01` continues a line comment to the next line.
    let line = "x # note \\";
    let (tokens, state) = lexer.tokenize_line(line, LexState::default());
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::CommentLine && t.start == 2),
        "{tokens:?}"
    );
    let line = "next comment ! tail";
    let (tokens, state) = lexer.tokenize_line(line, state);
    assert_eq!(
        tokens
            .iter()
            .filter(|t| t.kind == TokenKind::CommentLine)
            .map(|t| &line[t.start..t.end])
            .collect::<Vec<_>>(),
        vec!["next comment !"]
    );
    assert!(
        tokens
            .iter()
            .any(|t| { t.kind == TokenKind::Keyword && &line[t.start..t.end] == "tail" }),
        "{tokens:?}"
    );
    assert!(
        !state
            .udl_frames
            .iter()
            .any(|f| matches!(f, UdlNestedFrame::LineComment))
    );

    // `02` closes a line comment early within the same line.
    let line = "#note! tail";
    let (tokens, state) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(state.udl_frames.len(), 0);
    assert_eq!(
        tokens
            .iter()
            .filter(|t| t.kind == TokenKind::CommentLine)
            .map(|t| &line[t.start..t.end])
            .collect::<Vec<_>>(),
        vec!["#note!"]
    );
    assert!(
        tokens
            .iter()
            .any(|t| { t.kind == TokenKind::Keyword && &line[t.start..t.end] == "tail" }),
        "{tokens:?}"
    );
}

#[test]
fn udl_multiple_comment_continue_and_close_markers_apply() {
    let xml = r#"<NotepadPlus><UserLang name="MultiComments" ext="mcm">
            <KeywordLists>
                <Keywords name="Comments">00# 01\ 01^ 02! 02? 03&lt;!-- 04--&gt;</Keywords>
                <Keywords name="Keywords1">tail</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    assert_eq!(def.comment_line_continues(), vec!["\\", "^"]);
    assert_eq!(def.comment_line_closes(), vec!["!", "?"]);
    let lexer = Lexer::for_udl(&def);

    // The second `01` continuation marker continues the line comment.
    let line = "x # note ^";
    let (tokens, state) = lexer.tokenize_line(line, LexState::default());
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::CommentLine && t.start == 2),
        "{tokens:?}"
    );
    let line = "next comment ? tail";
    let (tokens, state) = lexer.tokenize_line(line, state);
    assert_eq!(
        tokens
            .iter()
            .filter(|t| t.kind == TokenKind::CommentLine)
            .map(|t| &line[t.start..t.end])
            .collect::<Vec<_>>(),
        vec!["next comment ?"]
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && &line[t.start..t.end] == "tail"),
        "{tokens:?}"
    );
    assert!(
        !state
            .udl_frames
            .iter()
            .any(|f| matches!(f, UdlNestedFrame::LineComment))
    );

    // The second `02` early-close marker also closes a line comment.
    let line = "#note? tail";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(
        tokens
            .iter()
            .filter(|t| t.kind == TokenKind::CommentLine)
            .map(|t| &line[t.start..t.end])
            .collect::<Vec<_>>(),
        vec!["#note?"]
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && &line[t.start..t.end] == "tail"),
        "{tokens:?}"
    );
}

#[test]
fn udl_delimiter_form_roundtrip_keeps_candidates() {
    let xml = r#"<NotepadPlus><UserLang name="EntryMeta" ext="emt">
            <KeywordLists>
                <Keywords name="Delimiters">00((A B)) 00C 01\ 02] 02}</Keywords>
                <Keywords name="Keywords1">tail</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let mut edited = def.clone();
    let form = crate::udl::UdlVocabularyForm::from_def(&edited);
    form.apply_to(&mut edited).unwrap();
    let reparsed = crate::udl::UdlDef::parse_strict(&edited.to_xml())
        .unwrap()
        .remove(0);
    let lexer = Lexer::for_udl(&reparsed);

    // Entries keep their own close token: A/B close on `]`, C closes on `}`.
    let (_, state) = lexer.tokenize_line("B body }", LexState::default());
    assert_eq!(state.udl_delimiter, Some(1));
    let (tokens, state) = lexer.tokenize_line("] tail", state);
    assert_eq!(state.udl_delimiter, None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && t.start == 2),
        "{tokens:?}"
    );
    let (_, state) = lexer.tokenize_line("C body }", LexState::default());
    assert_eq!(state.udl_delimiter, None);
}

#[test]
fn udl_delimiter_form_roundtrip_keeps_per_entry_eol() {
    let xml = r#"<NotepadPlus><UserLang name="EntryEol" ext="eel">
            <KeywordLists>
                <Keywords name="Delimiters">03((EOL &lt;)) 03{ 05((EOL &gt;)) 05}</Keywords>
                <Keywords name="Keywords1">tail</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let mut edited = def.clone();
    let form = crate::udl::UdlVocabularyForm::from_def(&edited);
    form.apply_to(&mut edited).unwrap();
    let reparsed = crate::udl::UdlDef::parse_strict(&edited.to_xml())
        .unwrap()
        .remove(0);
    let lexer = Lexer::for_udl(&reparsed);

    // Entry 0 opens at EOL and closes at EOL.
    let (_, state) = lexer.tokenize_line("plain", LexState::default());
    assert_eq!(state.udl_delimiter, Some(2));
    let (tokens, state) = lexer.tokenize_line("body tail", state);
    assert_eq!(state.udl_delimiter, None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Delimiter(2) && t.end == 9),
        "{tokens:?}"
    );
    // Entry 1 is an explicit `{ ... }` pair (its close has no EOL flag);
    // after `}` the following word is plain code again.
    let line = "{body}tail";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && t.start == 6 && t.end == 10),
        "{tokens:?}"
    );
    let (_, state) = lexer.tokenize_line("{body", LexState::default());
    assert_eq!(state.udl_delimiter, Some(2));
}

#[test]
fn udl_delimiter_close_parens_tokens_roundtrip_and_tokenize() {
    let xml = r#"<NotepadPlus><UserLang name="ParenDelim" ext="pdl">
            <KeywordLists>
                <Keywords name="Delimiters">00(("A))B" "((x)" "q""uote")) 01\ 02(("))" "x)"))</Keywords>
                <Keywords name="Keywords1">tail</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let mut edited = def.clone();
    let form = crate::udl::UdlVocabularyForm::from_def(&edited);
    form.apply_to(&mut edited).unwrap();
    let reparsed = crate::udl::UdlDef::parse_strict(&edited.to_xml())
        .unwrap()
        .remove(0);
    let lexer = Lexer::for_udl(&reparsed);

    // A candidate containing `))` opens the delimiter and is not split.
    let line = "A))B tail";
    let (tokens, state) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(state.udl_delimiter, Some(1));
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Delimiter(1) && t.start == 0 && t.end >= 4),
        "{tokens:?}"
    );

    // A candidate starting with `((` and ending with `)` also round-trips.
    let line = "((x) body";
    let (tokens, state) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(state.udl_delimiter, Some(1));
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Delimiter(1) && t.start == 0 && t.end >= 4),
        "{tokens:?}"
    );

    // A `))` close token closes the delimiter without consuming `tail`.
    let line = ")) tail";
    let (tokens, state) = lexer.tokenize_line(
        line,
        LexState {
            udl_delimiter: Some(1),
            ..LexState::default()
        },
    );
    assert_eq!(state.udl_delimiter, None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Delimiter(1) && t.start == 0 && t.end == 2),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && t.start == 3),
        "{tokens:?}"
    );
}

#[test]
fn udl_multipart_keywords_continue_across_lines() {
    let xml = r#"<NotepadPlus><UserLang name="MultiLine" ext="mul">
            <Settings><Global caseIgnored="no" /></Settings>
            <KeywordLists>
                <Keywords name="Comments">00// 01 02/* 03*/</Keywords>
                <Keywords name="Keywords1">"else if" "if then else" plain</Keywords>
                <Keywords name="Keywords2">'begin end'</Keywords>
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

    // `"else if"` has a `\v` separator that includes the line break.
    let (tokens, state) = lexer.tokenize_line("else", LexState::default());
    assert_eq!(
        token_text("else", &tokens, TokenKind::Keyword),
        vec!["else"]
    );
    assert!(state.udl_multipart_pending.is_some());
    let (tokens, state) = lexer.tokenize_line("if x", state);
    assert_eq!(token_text("if x", &tokens, TokenKind::Keyword), vec!["if"]);
    assert!(state.udl_multipart_pending.is_none());

    // Whitespace around the line break belongs to the keyword span.
    let (tokens, state) = lexer.tokenize_line("else   ", LexState::default());
    assert_eq!(
        token_text("else   ", &tokens, TokenKind::Keyword),
        vec!["else   "]
    );
    let (tokens, state) = lexer.tokenize_line("  if", state);
    assert_eq!(
        token_text("  if", &tokens, TokenKind::Keyword),
        vec!["  if"]
    );
    assert!(state.udl_multipart_pending.is_none());

    // A three-part keyword carries its state through multiple lines and
    // across a blank line.
    let (tokens, state) = lexer.tokenize_line("if", LexState::default());
    assert_eq!(token_text("if", &tokens, TokenKind::Keyword), vec!["if"]);
    let (tokens, state) = lexer.tokenize_line("then", state);
    assert_eq!(
        token_text("then", &tokens, TokenKind::Keyword),
        vec!["then"]
    );
    let (tokens, state) = lexer.tokenize_line("else tail", state);
    assert_eq!(
        token_text("else tail", &tokens, TokenKind::Keyword),
        vec!["else"]
    );
    assert!(state.udl_multipart_pending.is_none());

    let (_, state) = lexer.tokenize_line("else", LexState::default());
    let (tokens, state) = lexer.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert!(state.udl_multipart_pending.is_some());
    let (tokens, state) = lexer.tokenize_line("if", state);
    assert_eq!(token_text("if", &tokens, TokenKind::Keyword), vec!["if"]);
    assert!(state.udl_multipart_pending.is_none());

    // `\b` (single-quoted phrase) excludes line breaks, so no pending state.
    let (tokens, state) = lexer.tokenize_line("begin", LexState::default());
    assert!(token_text("begin", &tokens, TokenKind::Keyword2).is_empty());
    assert!(state.udl_multipart_pending.is_none());
    let (tokens, _) = lexer.tokenize_line("end", state);
    assert!(token_text("end", &tokens, TokenKind::Keyword2).is_empty());

    // A failed continuation clears the pending state and lexes the line
    // normally.
    let (_, state) = lexer.tokenize_line("else", LexState::default());
    let (tokens, state) = lexer.tokenize_line("iffy", state);
    assert!(token_text("iffy", &tokens, TokenKind::Keyword).is_empty());
    assert!(state.udl_multipart_pending.is_none());

    // `reset_embedded_code_state` clears a carried multi-part keyword.
    let (_, mut state) = lexer.tokenize_line("else", LexState::default());
    assert!(state.udl_multipart_pending.is_some());
    state.reset_embedded_code_state();
    assert!(state.udl_multipart_pending.is_none());
}

#[test]
fn udl_multipart_keywords_preserve_frames_and_delimiters() {
    let mask = 0x400u32; // KEYWORDS1
    let xml = format!(
        r#"<NotepadPlus><UserLang name="MultiFrame" ext="mfr">
            <Settings><Global caseIgnored="no" /></Settings>
            <KeywordLists>
                <Keywords name="Comments">00// 01 02/* 03*/</Keywords>
                <Keywords name="Delimiters">00[ 01\ 02]</Keywords>
                <Keywords name="Keywords1">"else if"</Keywords>
            </KeywordLists>
            <Styles>
                <WordsStyle name="COMMENTS" nesting="{mask}" />
                <WordsStyle name="DELIMITERS1" nesting="{mask}" />
            </Styles>
        </UserLang></NotepadPlus>"#
    );
    let def = crate::udl::UdlDef::parse_strict(&xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);

    // Delimiter frame survives a multi-part keyword broken across lines, and
    // the delimiter close token counts as the upstream forward-vector boundary.
    let (tokens, state) = lexer.tokenize_line("x [else", LexState::default());
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && t.start == 3 && t.end == 7),
        "{tokens:?}"
    );
    assert_eq!(state.udl_delimiter, Some(1));
    assert_eq!(state.udl_frames.len(), 1);
    assert!(state.udl_multipart_pending.is_some());
    let (tokens, state) = lexer.tokenize_line("if] tail", state);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && t.start == 0 && t.end == 2),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Delimiter(1) && t.start == 2 && t.end == 3),
        "{tokens:?}"
    );
    assert_eq!(state.udl_delimiter, None);
    assert!(state.udl_frames.is_empty());
    assert!(state.udl_multipart_pending.is_none());

    // Block comment frame likewise survives the continuation.
    let (tokens, state) = lexer.tokenize_line("/*else", LexState::default());
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && t.start == 2 && t.end == 6),
        "{tokens:?}"
    );
    assert!(state.in_block_comment);
    assert!(state.udl_multipart_pending.is_some());
    let (tokens, state) = lexer.tokenize_line("if*/ tail", state);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && t.start == 0 && t.end == 2),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Comment && t.start == 2 && t.end == 4),
        "{tokens:?}"
    );
    assert!(!state.in_block_comment);
    assert!(state.udl_frames.is_empty());
    assert!(state.udl_multipart_pending.is_none());
}

#[test]
fn udl_multipart_pending_clears_on_eol_frame_transition() {
    let xml = r#"<NotepadPlus><UserLang name="EolPending" ext="eop">
            <KeywordLists>
                <Keywords name="Delimiters">03((EOL &lt;)) 05&gt;</Keywords>
                <Keywords name="Keywords1">"else if"</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);

    let (_, state) = lexer.tokenize_line("else", LexState::default());
    assert_eq!(state.udl_delimiter, Some(2));
    assert!(state.udl_multipart_pending.is_none());
    let (tokens, _) = lexer.tokenize_line("if", state);
    assert!(
        !tokens.iter().any(|t| t.kind == TokenKind::Keyword),
        "{tokens:?}"
    );
}

#[test]
fn udl_multipart_pending_clears_when_line_comment_ends() {
    let xml = r#"<NotepadPlus><UserLang name="LineCommentMulti" ext="lcm">
            <KeywordLists>
                <Keywords name="Comments">00# 01\ 02!</Keywords>
                <Keywords name="Keywords1">"else if"</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);

    // A line comment that ends at EOL clears the pending multi-part keyword.
    let (_, state) = lexer.tokenize_line("else", LexState::default());
    assert!(state.udl_multipart_pending.is_some());
    let (_, state) = lexer.tokenize_line("#note", state);
    assert!(state.udl_multipart_pending.is_none());
    assert!(
        !state
            .udl_frames
            .iter()
            .any(|f| matches!(f, UdlNestedFrame::LineComment))
    );
}

#[test]
fn udl_multipart_keyword_followup_boundary_matches_upstream() {
    let xml = r#"<NotepadPlus><UserLang name="Boundary" ext="bnd">
            <Settings><Global caseIgnored="no" /></Settings>
            <KeywordLists>
                <Keywords name="Comments">00// 01 02/* 03*/</Keywords>
                <Keywords name="Operators1">;</Keywords>
                <Keywords name="Delimiters">00[ 01\ 02]</Keywords>
                <Keywords name="Keywords1">"else if"</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);
    let has_keyword = |line: &str, tokens: &[Token]| {
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && &line[t.start..t.end] == "else if")
    };

    let (tokens, _) = lexer.tokenize_line("else if;", LexState::default());
    assert!(has_keyword("else if;", &tokens), "{tokens:?}");
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Operator && &"else if;"[t.start..t.end] == ";"),
        "{tokens:?}"
    );
    // Comment open/close and delimiter close tokens are forward boundaries.
    let (tokens, _) = lexer.tokenize_line("else if/*c*/", LexState::default());
    assert!(has_keyword("else if/*c*/", &tokens), "{tokens:?}");
    let (tokens, _) = lexer.tokenize_line("else if]", LexState::default());
    assert!(has_keyword("else if]", &tokens), "{tokens:?}");
    // Whitespace and end of line remain valid boundaries.
    let (tokens, _) = lexer.tokenize_line("else if x", LexState::default());
    assert!(has_keyword("else if x", &tokens), "{tokens:?}");
    let (tokens, _) = lexer.tokenize_line("else if", LexState::default());
    assert!(has_keyword("else if", &tokens), "{tokens:?}");
    // Unlisted punctuation is no longer accepted as a boundary.
    let (tokens, _) = lexer.tokenize_line("else if(", LexState::default());
    assert!(!has_keyword("else if(", &tokens), "{tokens:?}");

    let plain_xml = r#"<NotepadPlus><UserLang name="NoOp" ext="nop">
            <KeywordLists>
                <Keywords name="Keywords1">"else if"</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let plain_def = crate::udl::UdlDef::parse_strict(plain_xml)
        .unwrap()
        .remove(0);
    let plain = Lexer::for_udl(&plain_def);
    for line in ["else if;", "else if!", "else if("] {
        let (tokens, _) = plain.tokenize_line(line, LexState::default());
        assert!(
            !tokens.iter().any(|t| t.kind == TokenKind::Keyword),
            "{line:?} -> {tokens:?}"
        );
    }
}

#[test]
fn udl_multipart_prefix_boundary_and_cross_line_word() {
    let xml = r#"<NotepadPlus><UserLang name="PrefixBoundary" ext="prb">
            <Settings>
                <Global caseIgnored="no" />
                <Prefix Keywords1="yes" />
            </Settings>
            <KeywordLists>
                <Keywords name="Operators1">;</Keywords>
                <Keywords name="Keywords1">"else if" pref</Keywords>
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

    // The prefixed word stops at an upstream forward boundary token.
    let line = "else if next;";
    let (tokens, state) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(
        token_text(line, &tokens, TokenKind::Keyword),
        vec!["else if next"]
    );
    assert_eq!(token_text(line, &tokens, TokenKind::Operator), vec![";"]);
    assert!(state.udl_multipart_pending.is_none());

    // No word before a forward token: the keyword ends before the whitespace.
    let line = "else if ;";
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    assert_eq!(
        token_text(line, &tokens, TokenKind::Keyword),
        vec!["else if"]
    );
    assert_eq!(token_text(line, &tokens, TokenKind::Operator), vec![";"]);

    // With `<Prefix Keywords1="yes">`, a `\v` multi-part keyword at EOL can
    // take the first word on the next line.
    let (tokens, state) = lexer.tokenize_line("else if", LexState::default());
    assert_eq!(
        token_text("else if", &tokens, TokenKind::Keyword),
        vec!["else if"]
    );
    assert!(state.udl_multipart_pending.is_some());
    let line = "next tail";
    let (tokens, state) = lexer.tokenize_line(line, state);
    assert_eq!(token_text(line, &tokens, TokenKind::Keyword), vec!["next"]);
    assert!(state.udl_multipart_pending.is_none());

    // A single-part prefix keyword still matches from the word start.
    let (tokens, _) = lexer.tokenize_line("prefix", LexState::default());
    assert_eq!(
        token_text("prefix", &tokens, TokenKind::Keyword),
        vec!["prefix"]
    );
}

#[test]
fn udl_eol_escape_across_blank_and_single_char_lines() {
    let xml = r#"<NotepadPlus><UserLang name="EolEscapeBlank" ext="eeb">
            <KeywordLists>
                <Keywords name="Delimiters">00[ 01((EOL \)) 02]</Keywords>
                <Keywords name="Keywords1">tail</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);

    // One empty line consumes the pending skip as that empty line's newline,
    // so the following line's close marker is recognised again.
    let (_, state) = lexer.tokenize_line("[keep", LexState::default());
    assert!(state.udl_skip_next_char);
    let (tokens, state) = lexer.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert!(!state.udl_skip_next_char);
    assert_eq!(state.udl_delimiter, Some(1));
    let line = "]tail";
    let (tokens, state) = lexer.tokenize_line(line, state);
    assert_eq!(state.udl_delimiter, None, "{tokens:?}");
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && &line[t.start..t.end] == "tail"),
        "{tokens:?}"
    );

    // Two empty lines re-arm the EOL escape on the second empty line's
    // newline and skip the first character of the following line.
    let (_, state) = lexer.tokenize_line("[keep", LexState::default());
    let (_, state) = lexer.tokenize_line("", state);
    let (_, state) = lexer.tokenize_line("", state);
    assert!(state.udl_skip_next_char);
    let line = "]tail";
    let (tokens, state) = lexer.tokenize_line(line, state);
    assert_eq!(state.udl_delimiter, Some(1), "{tokens:?}");
    assert!(!tokens.iter().any(|t| t.kind == TokenKind::Keyword));
    assert!(
        tokens.iter().all(|t| t.kind == TokenKind::Delimiter(1)),
        "{tokens:?}"
    );

    // Three empty lines consume the re-armed skip again, so `]tail` closes.
    let (_, mut state) = lexer.tokenize_line("[keep", LexState::default());
    for _ in 0..3 {
        let (_, next) = lexer.tokenize_line("", state);
        state = next;
    }
    let line = "]tail";
    let (tokens, state) = lexer.tokenize_line(line, state);
    assert_eq!(state.udl_delimiter, None, "{tokens:?}");
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && &line[t.start..t.end] == "tail"),
        "{tokens:?}"
    );

    // A single-character line consumes the skip and its own EOL re-arms it,
    // so the close marker on the next line is skipped as well.
    let (_, state) = lexer.tokenize_line("[keep", LexState::default());
    let (tokens, state) = lexer.tokenize_line("x", state);
    assert!(
        tokens.iter().all(|t| t.kind == TokenKind::Delimiter(1)),
        "{tokens:?}"
    );
    assert!(state.udl_skip_next_char);
    let (tokens, state) = lexer.tokenize_line("]tail", state);
    assert_eq!(state.udl_delimiter, Some(1), "{tokens:?}");
    assert!(!tokens.iter().any(|t| t.kind == TokenKind::Keyword));

    // Escape and close-at-EOL on the same entry: escape still wins at the
    // previous EOL, the empty line consumes the skip, and the next line closes.
    let xml = r#"<NotepadPlus><UserLang name="EolEscapeClose" ext="eec">
            <KeywordLists>
                <Keywords name="Delimiters">00[ 01((EOL \)) 02((EOL ]))</Keywords>
                <Keywords name="Keywords1">tail</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);
    let (_, state) = lexer.tokenize_line("[keep", LexState::default());
    let (_, state) = lexer.tokenize_line("", state);
    let line = "]tail";
    let (tokens, state) = lexer.tokenize_line(line, state);
    assert_eq!(state.udl_delimiter, None, "{tokens:?}");
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && &line[t.start..t.end] == "tail"),
        "{tokens:?}"
    );
}

#[test]
fn udl_eol_open_close_overlap_keeps_closed_at_line_end() {
    // Open token at EOL with close-at-EOL: the delimiter opens and closes at
    // the same EOL, and no EOL open fires afterwards.
    let xml = r#"<NotepadPlus><UserLang name="EolOverlap" ext="eov">
            <KeywordLists>
                <Keywords name="Delimiters">00((EOL &lt;)) 02((EOL &gt;))</Keywords>
                <Keywords name="Keywords1">tail</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);
    let (tokens, state) = lexer.tokenize_line("x<", LexState::default());
    assert_eq!(state.udl_delimiter, None, "{tokens:?}");
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Delimiter(1) && t.start == 1 && t.end == 2),
        "{tokens:?}"
    );
    let (tokens, _) = lexer.tokenize_line("body", state);
    assert!(
        !tokens
            .iter()
            .any(|t| matches!(t.kind, TokenKind::Delimiter(_))),
        "{tokens:?}"
    );

    // Adjacent open and close ending the line also suppress the EOL open.
    let (tokens, state) = lexer.tokenize_line("x<>", LexState::default());
    assert_eq!(state.udl_delimiter, None, "{tokens:?}");
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Delimiter(1) && t.start == 1 && t.end == 3),
        "{tokens:?}"
    );
    let (tokens, _) = lexer.tokenize_line("next", state);
    assert!(
        !tokens
            .iter()
            .any(|t| matches!(t.kind, TokenKind::Delimiter(_))),
        "{tokens:?}"
    );

    // A regular close at the very end of a line suppresses another group's
    // EOL open at the same line end.
    let xml = r#"<NotepadPlus><UserLang name="CloseAtEol" ext="cae">
            <KeywordLists>
                <Keywords name="Delimiters">00[ 02] 03((EOL {)) 05}</Keywords>
                <Keywords name="Keywords1">tail</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);
    let (tokens, state) = lexer.tokenize_line("[a]", LexState::default());
    assert_eq!(state.udl_delimiter, None, "{tokens:?}");
    let (tokens, _) = lexer.tokenize_line("next", state);
    assert!(
        !tokens
            .iter()
            .any(|t| matches!(t.kind, TokenKind::Delimiter(_))),
        "{tokens:?}"
    );
    // Closing before trailing code does not collide with the EOL open.
    let (_, state) = lexer.tokenize_line("[a]tail", LexState::default());
    assert_eq!(state.udl_delimiter, Some(2));

    // Close-at-EOL inside a nested delimiter only closes the innermost frame;
    // the enclosing delimiter stays open for the next line.
    let xml = r#"<NotepadPlus><UserLang name="NestedEolClose" ext="nec">
            <KeywordLists>
                <Keywords name="Delimiters">00[ 02((EOL ])) 03{ 05((EOL }))</Keywords>
                <Keywords name="Keywords1">tail</Keywords>
            </KeywordLists>
            <Styles>
                <WordsStyle name="DELIMITERS1" nesting="2" />
            </Styles>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);
    let (tokens, state) = lexer.tokenize_line("[abc{", LexState::default());
    assert_eq!(state.udl_delimiter, Some(1), "{tokens:?}");
    let line = "]tail";
    let (tokens, state) = lexer.tokenize_line(line, state);
    assert_eq!(state.udl_delimiter, None, "{tokens:?}");
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && &line[t.start..t.end] == "tail"),
        "{tokens:?}"
    );

    // An enclosing delimiter allowed by its nesting mask can open a nested
    // delimiter through its EOL alternative at line end.
    let xml = r#"<NotepadPlus><UserLang name="NestedEolOpen" ext="neo">
            <KeywordLists>
                <Keywords name="Delimiters">00[ 02] 03((EOL {)) 05}</Keywords>
                <Keywords name="Keywords1">tail</Keywords>
            </KeywordLists>
            <Styles>
                <WordsStyle name="DELIMITERS1" nesting="2" />
            </Styles>
        </UserLang></NotepadPlus>"#;
    let def = crate::udl::UdlDef::parse_strict(xml).unwrap().remove(0);
    let lexer = Lexer::for_udl(&def);
    let (tokens, state) = lexer.tokenize_line("x[abc", LexState::default());
    assert_eq!(state.udl_delimiter, Some(2), "{tokens:?}");
    let line = "def}tail";
    let (tokens, state) = lexer.tokenize_line(line, state);
    // The enclosing delimiter opens the nested one again at this line end.
    assert_eq!(state.udl_delimiter, Some(2), "{tokens:?}");
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Delimiter(2) && &line[t.start..t.end] == "def}"),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Delimiter(1) && &line[t.start..t.end] == "tail"),
        "{tokens:?}"
    );
    let line = "}tail]";
    let (tokens, state) = lexer.tokenize_line(line, state);
    assert_eq!(state.udl_delimiter, None, "{tokens:?}");
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Delimiter(1) && t.start == 1 && t.end == 6),
        "{tokens:?}"
    );

    // An inner close at the very end of the line still lets the enclosing
    // delimiter apply its EOL open at that same line end.
    let (tokens, state) = lexer.tokenize_line("x[ab{}", LexState::default());
    assert_eq!(state.udl_delimiter, Some(2), "{tokens:?}");
}
