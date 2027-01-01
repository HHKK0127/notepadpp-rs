use super::*;

#[test]
fn verilog_comments_strings_and_escapes() {
    let verilog = lexer("verilog");
    assert_eq!(
        lexer_kind(Language::from_name("verilog")),
        Some(LexerKind::Verilog)
    );
    assert_eq!(
        tokens_of(&verilog, "// note"),
        vec![(TokenKind::CommentLine, "// note".to_string())]
    );
    assert_eq!(
        tokens_of(&verilog, "//! doc"),
        vec![(TokenKind::CommentLineBang, "//! doc".to_string())]
    );
    assert_eq!(
        tokens_of(&verilog, "a /* c */ b"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Comment, "/* c */".to_string()),
            (TokenKind::Identifier, "b".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&verilog, r#""hi""#),
        vec![(TokenKind::String, r#""hi""#.to_string())]
    );
    for string in [r#""a\"b""#, r#""a\'b""#, r#""a\\b""#] {
        assert_eq!(
            tokens_of(&verilog, string),
            vec![(TokenKind::String, string.to_string())],
            "{string}"
        );
    }
    // Unterminated strings use STRING EOL and do not carry across lines.
    let (tokens, state) = verilog.tokenize_line("x = \"open", LexState::default());
    assert_eq!(
        token_texts("x = \"open", &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::StringEol, "\"open".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn verilog_multiline_block_comment() {
    let verilog = lexer("verilog");
    let (tokens, state) = verilog.tokenize_line("/* open", LexState::default());
    assert_eq!(
        token_texts("/* open", &tokens),
        vec![(TokenKind::Comment, "/* open".to_string())]
    );
    assert!(state.in_block_comment);

    let line = "still comment";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Comment, line.to_string())]
    );
    assert!(state.in_block_comment);

    let line = "close */ x = 1";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Comment, "close */".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    assert!(!state.in_block_comment);
    assert_eq!(state, LexState::default());
}

#[test]
fn verilog_numbers_based_decimal_and_exponent() {
    let verilog = lexer("verilog");
    for (line, text) in [
        ("42", "42"),
        ("1_000", "1_000"),
        (".5", ".5"),
        ("1e3", "1e3"),
        ("8'hFF", "8'hFF"),
        ("4'b1010", "4'b1010"),
        ("'d10", "'d10"),
        ("32'sh_FF", "32'sh_FF"),
        ("4'b10x?", "4'b10x?"),
    ] {
        assert_eq!(
            tokens_of(&verilog, line),
            vec![(TokenKind::Number, text.to_string())],
            "{line}"
        );
    }
    // Upstream `SCE_V_NUMBER` stops when Verilog `IsAWordChar` (alnum, `_`,
    // `'`, `$`) or `?` ends. A `.` followed by a digit therefore ends the
    // first NUMBER and immediately starts a leading-dot NUMBER, without an
    // OPERATOR token.
    for (line, tokens) in [
        (
            "3.14",
            vec![
                (TokenKind::Number, "3".to_string()),
                (TokenKind::Number, ".14".to_string()),
            ],
        ),
        (
            "1.5",
            vec![
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Number, ".5".to_string()),
            ],
        ),
        (
            "3.14e+2",
            vec![
                (TokenKind::Number, "3".to_string()),
                (TokenKind::Number, ".14e".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Number, "2".to_string()),
            ],
        ),
        (
            "1.5e-3",
            vec![
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Number, ".5e".to_string()),
                (TokenKind::Operator, "-".to_string()),
                (TokenKind::Number, "3".to_string()),
            ],
        ),
        (
            "1.5E+2",
            vec![
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Number, ".5E".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Number, "2".to_string()),
            ],
        ),
    ] {
        assert_eq!(tokens_of(&verilog, line), tokens, "{line}");
    }
    // `e`/`E` stays inside the NUMBER, while the sign of a signed exponent
    // ends it and becomes a separate OPERATOR token.
    for (line, number, sign, exponent) in [
        ("1e-3", "1e", "-", "3"),
        ("1e+5", "1e", "+", "5"),
        ("1E-34", "1E", "-", "34"),
    ] {
        assert_eq!(
            tokens_of(&verilog, line),
            vec![
                (TokenKind::Number, number.to_string()),
                (TokenKind::Operator, sign.to_string()),
                (TokenKind::Number, exponent.to_string()),
            ],
            "{line}"
        );
    }
    assert_eq!(
        tokens_of(&verilog, "assign x = 8'hFF;"),
        vec![
            (TokenKind::Keyword, "assign".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "8'hFF".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    // Unary signs stay operators, as upstream.
    assert_eq!(
        tokens_of(&verilog, "-3"),
        vec![
            (TokenKind::Operator, "-".to_string()),
            (TokenKind::Number, "3".to_string()),
        ]
    );
}

#[test]
fn verilog_keywords_system_tasks_and_identifiers() {
    let verilog = lexer("verilog");
    assert_eq!(
        tokens_of(&verilog, "wire [7:0] data;"),
        vec![
            (TokenKind::Keyword, "wire".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Number, "7".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "0".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Identifier, "data".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&verilog, "$display(\"hi\");"),
        vec![
            (TokenKind::Keyword2, "$display".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::String, "\"hi\"".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&verilog, "$async$and$array"),
        vec![(TokenKind::Keyword2, "$async$and$array".to_string())]
    );
    assert_eq!(
        tokens_of(&verilog, "$unknown"),
        vec![(TokenKind::Identifier, "$unknown".to_string())]
    );
    // Dots split identifiers and suppress keyword lookup for the segment
    // after the dot (upstream `kwDot` line state).
    assert_eq!(
        tokens_of(&verilog, "foo.end"),
        vec![
            (TokenKind::Identifier, "foo".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Identifier, "end".to_string()),
        ]
    );
    let (tokens, state) = verilog.tokenize_line("foo.", LexState::default());
    assert_eq!(
        token_texts("foo.", &tokens),
        vec![
            (TokenKind::Identifier, "foo".to_string()),
            (TokenKind::Operator, ".".to_string()),
        ]
    );
    assert!(state.verilog_after_dot);
    let (tokens, state) = verilog.tokenize_line("end", state);
    assert_eq!(
        token_texts("end", &tokens),
        vec![(TokenKind::Identifier, "end".to_string())]
    );
    assert_eq!(state, LexState::default());

    let mut custom = lexer("verilog");
    custom.types.insert("mytype".to_string());
    custom.types2.insert("mytype2".to_string());
    assert_eq!(
        tokens_of(&custom, "mytype mytype2"),
        vec![
            (TokenKind::Type, "mytype".to_string()),
            (TokenKind::Type2, "mytype2".to_string()),
        ]
    );
}

#[test]
fn verilog_directives_attributes_and_operators() {
    let verilog = lexer("verilog");
    assert_eq!(
        tokens_of(&verilog, "`define WIDTH 8"),
        vec![
            (TokenKind::Preprocessor, "`define".to_string()),
            (TokenKind::Identifier, "WIDTH".to_string()),
            (TokenKind::Number, "8".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&verilog, "`ifdef SIM"),
        vec![
            (TokenKind::Preprocessor, "`ifdef".to_string()),
            (TokenKind::Identifier, "SIM".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&verilog, "` define X"),
        vec![
            (TokenKind::Preprocessor, "` define".to_string()),
            (TokenKind::Identifier, "X".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&verilog, "(* keep = \"true\" *)"),
        vec![(TokenKind::Attribute, "(* keep = \"true\" *)".to_string())]
    );
    // A `*)` inside an attribute string does not end the attribute.
    assert_eq!(
        tokens_of(&verilog, "(* note = \"a*)b\" *)"),
        vec![(TokenKind::Attribute, "(* note = \"a*)b\" *)".to_string())]
    );
    // `always @(*)` is a sensitivity list, not an empty attribute.
    let line = "always @(*) begin";
    let (tokens, state) = verilog.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Keyword, "always".to_string()),
            (TokenKind::Operator, "@".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Operator, "*".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Keyword, "begin".to_string()),
        ]
    );
    assert!(!state.verilog_attribute);
    assert_eq!(
        tokens_of(&verilog, "always @ (*) wire x;"),
        vec![
            (TokenKind::Keyword, "always".to_string()),
            (TokenKind::Operator, "@".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Operator, "*".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Keyword, "wire".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&verilog, "a <= b && c @ d # f;"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "<".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "&".to_string()),
            (TokenKind::Operator, "&".to_string()),
            (TokenKind::Identifier, "c".to_string()),
            (TokenKind::Operator, "@".to_string()),
            (TokenKind::Identifier, "d".to_string()),
            (TokenKind::Operator, "#".to_string()),
            (TokenKind::Identifier, "f".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    // Escaped identifiers run up to whitespace.
    assert_eq!(
        tokens_of(&verilog, "\\foo.bar x"),
        vec![
            (TokenKind::Identifier, "\\foo.bar".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
}

#[test]
fn verilog_multiline_attributes_and_protected_regions() {
    let verilog = lexer("verilog");
    let line = "(* keep";
    let (tokens, state) = verilog.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Attribute, "(* keep".to_string())]
    );
    assert!(state.verilog_attribute);
    let line = "*) wire x;";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Attribute, "*)".to_string()),
            (TokenKind::Keyword, "wire".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    let line = "`protected secret // hidden";
    let (tokens, state) = verilog.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Preprocessor, "`protected".to_string())]
    );
    assert!(state.verilog_protected);
    let line = "`endprotected wire x;";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Preprocessor, "`endprotected".to_string()),
            (TokenKind::Keyword, "wire".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn verilog_styles_resolve() {
    let table = crate::style::StyleTable::embedded();
    let verilog = table.lexer("verilog").expect("verilog styles");
    for (kind, name, color) in [
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::CommentLine, "COMMENT LINE", 0x008000),
        (TokenKind::CommentLineBang, "COMMENT LINE BANG", 0x008080),
        (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
        (TokenKind::Keyword2, "KEYWORD", 0x8000FF),
        (TokenKind::Type, "KEYWORD", 0x8000FF),
        (TokenKind::Number, "NUMBER", 0xFF8000),
        (TokenKind::String, "STRING", 0x808080),
        (TokenKind::Preprocessor, "PREPROCESSOR", 0x804000),
        (TokenKind::Operator, "OPERATOR", 0x000080),
        (TokenKind::Identifier, "IDENTIFIER", 0x000000),
    ] {
        let resolved = verilog
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
    // Keywords3 (`type1`) resolves to KEYWORD through its keywordClass,
    // keywords4 / allupper (`type2` -> upstream USER) and comment
    // keywords (`keywords5` -> COMMENT WORD) fall back to existing styles.
    assert_eq!(
        verilog.style_for_kind(TokenKind::Type2).unwrap().name,
        "USER"
    );
    assert_eq!(
        verilog
            .style_for_kind(TokenKind::CommentDocKeyword)
            .unwrap()
            .name,
        "COMMENT"
    );
    // The bundled table has no INPUT / OUTPUT / INOUT / PORT CONNECT
    // styles; port styling falls back to INSTRUCTION WORD / IDENTIFIER.
    assert_eq!(
        verilog.style_for_kind(TokenKind::PortInput).unwrap().name,
        "INSTRUCTION WORD"
    );
    assert_eq!(
        verilog.style_for_kind(TokenKind::PortOutput).unwrap().name,
        "INSTRUCTION WORD"
    );
    assert_eq!(
        verilog.style_for_kind(TokenKind::PortInout).unwrap().name,
        "INSTRUCTION WORD"
    );
    assert_eq!(
        verilog.style_for_kind(TokenKind::PortConnect).unwrap().name,
        "IDENTIFIER"
    );
    // The bundled verilog table has no STRING EOL, ATTRIBUTE or INACTIVE
    // style.
    assert!(verilog.style_for_kind(TokenKind::StringEol).is_none());
    assert!(verilog.style_for_kind(TokenKind::Attribute).is_none());
    assert!(verilog.style_for_kind(TokenKind::Inactive).is_none());
}

#[test]
fn verilog_keywords3_to_5_and_allupper_docs() {
    let mut verilog = lexer("verilog");
    assert!(verilog.verilog_track_preprocessor);
    assert!(verilog.verilog_update_preprocessor);
    assert!(!verilog.verilog_port_styling);
    assert!(!verilog.verilog_allupper_keywords);

    // `type1` -> keywords3 (`SCE_V_WORD3`), `type2` -> keywords4
    // (`SCE_V_USER`), `type3` -> keywords5 (comment words only).
    verilog.types.insert("MYWORD3".to_string());
    verilog.types2.insert("MYWORD4".to_string());
    verilog.types3.insert("TODO".to_string());
    assert_eq!(
        tokens_of(&verilog, "MYWORD3 MYWORD4 TODO"),
        vec![
            (TokenKind::Type, "MYWORD3".to_string()),
            (TokenKind::Type2, "MYWORD4".to_string()),
            (TokenKind::Identifier, "TODO".to_string()),
        ]
    );
    // keywords5 is matched only inside comments; unmatched comment text
    // stays one comment token.
    assert_eq!(
        tokens_of(&verilog, "// TODO done"),
        vec![
            (TokenKind::CommentLine, "// ".to_string()),
            (TokenKind::CommentDocKeyword, "TODO".to_string()),
            (TokenKind::CommentLine, " done".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&verilog, "/* TODO */"),
        vec![
            (TokenKind::Comment, "/* ".to_string()),
            (TokenKind::CommentDocKeyword, "TODO".to_string()),
            (TokenKind::Comment, " */".to_string()),
        ]
    );
    let (tokens, state) = verilog.tokenize_line("/* TODO", LexState::default());
    assert_eq!(
        token_texts("/* TODO", &tokens),
        vec![
            (TokenKind::Comment, "/* ".to_string()),
            (TokenKind::CommentDocKeyword, "TODO".to_string()),
        ]
    );
    assert!(state.in_block_comment);
    let (tokens, state) = verilog.tokenize_line("TODO done */", state);
    assert_eq!(
        token_texts("TODO done */", &tokens),
        vec![
            (TokenKind::CommentDocKeyword, "TODO".to_string()),
            (TokenKind::Comment, " done */".to_string()),
        ]
    );
    assert!(!state.in_block_comment);
    assert_eq!(
        tokens_of(&verilog, "// nothing"),
        vec![(TokenKind::CommentLine, "// nothing".to_string())]
    );

    let mut allupper = lexer("verilog");
    allupper.verilog_allupper_keywords = true;
    assert_eq!(
        tokens_of(&allupper, "ABC wire Abc $FOO"),
        vec![
            (TokenKind::Type2, "ABC".to_string()),
            (TokenKind::Keyword, "wire".to_string()),
            (TokenKind::Identifier, "Abc".to_string()),
            (TokenKind::Type2, "$FOO".to_string()),
        ]
    );
}

#[test]
fn verilog_port_styling_switch() {
    let default = lexer("verilog");
    assert_eq!(
        tokens_of(&default, "input wire a;"),
        vec![
            (TokenKind::Keyword, "input".to_string()),
            (TokenKind::Keyword, "wire".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&default, "top.u"),
        vec![
            (TokenKind::Identifier, "top".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Identifier, "u".to_string()),
        ]
    );

    let mut styled = lexer("verilog");
    styled.verilog_port_styling = true;
    assert_eq!(
        tokens_of(&styled, "input wire a;"),
        vec![
            (TokenKind::PortInput, "input".to_string()),
            (TokenKind::PortInput, "wire".to_string()),
            (TokenKind::PortInput, "a".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&styled, "output b;"),
        vec![
            (TokenKind::PortOutput, "output".to_string()),
            (TokenKind::PortOutput, "b".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&styled, "inout c;"),
        vec![
            (TokenKind::PortInout, "inout".to_string()),
            (TokenKind::PortInout, "c".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&styled, "top.u"),
        vec![
            (TokenKind::Identifier, "top".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::PortConnect, "u".to_string()),
        ]
    );

    // The active port declaration persists across lines until `;` or `.`.
    let (_, state) = styled.tokenize_line("input", LexState::default());
    assert_eq!(state.verilog_port_style, VerilogPortStyle::Input);
    let (tokens, state) = styled.tokenize_line("wire a", state);
    assert_eq!(
        token_texts("wire a", &tokens),
        vec![
            (TokenKind::PortInput, "wire".to_string()),
            (TokenKind::PortInput, "a".to_string()),
        ]
    );
    assert_eq!(state.verilog_port_style, VerilogPortStyle::Input);
    let (tokens, state) = styled.tokenize_line("; x", state);
    assert_eq!(
        token_texts("; x", &tokens),
        vec![
            (TokenKind::Operator, ";".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    assert_eq!(state.verilog_port_style, VerilogPortStyle::Other);

    let (tokens, state) = styled.tokenize_line("top.", LexState::default());
    assert!(state.verilog_after_dot);
    assert_eq!(
        token_texts("top.", &tokens),
        vec![
            (TokenKind::Identifier, "top".to_string()),
            (TokenKind::Operator, ".".to_string()),
        ]
    );
    let (_, mut state) = styled.tokenize_line("input", LexState::default());
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
}

#[test]
fn verilog_preprocessor_property_switches_and_initial_definitions() {
    let mut untracked = lexer("verilog");
    untracked.verilog_track_preprocessor = false;
    let line = "`ifdef MISSING";
    let (tokens, state) = untracked.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Preprocessor, "`ifdef".to_string()),
            (TokenKind::Identifier, "MISSING".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
    let (tokens, _) = untracked.tokenize_line("wire x;", state);
    assert_eq!(
        token_texts("wire x;", &tokens),
        vec![
            (TokenKind::Keyword, "wire".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    let (_, state) = untracked.tokenize_line("`define FOO 1", LexState::default());
    assert_eq!(state, LexState::default());

    let mut no_update = lexer("verilog");
    no_update.verilog_update_preprocessor = false;
    let (_, state) = no_update.tokenize_line("`define FOO 1", LexState::default());
    assert!(!state.verilog_pp_state.is_macro_defined("FOO"));
    let (_, state) = no_update.tokenize_line("`ifdef FOO", state);
    assert!(state.verilog_pp_state.is_inactive());
    let (_, state) = no_update.tokenize_line("`undef FOO", state);
    assert!(state.verilog_pp_state.is_inactive());
    let (_, _) = no_update.tokenize_line("`endif", state);

    // Wordlist 5 (`type4`) supplies initial definitions even when updates
    // are disabled (`lexer.verilog.update.preprocessor = 0`).
    let mut predef = lexer("verilog");
    predef.verilog_update_preprocessor = false;
    predef.types4.insert("PREDEF".to_string());
    predef.types4.insert("VAL=3".to_string());
    predef.types4.insert("MAX(a,b)=1".to_string());
    let (_, state) = predef.tokenize_line("`ifdef PREDEF", LexState::default());
    assert!(!state.verilog_pp_state.is_inactive());
    assert_eq!(
        state
            .verilog_pp_state
            .macro_definition("PREDEF")
            .expect("PREDEF")
            .value,
        "1"
    );
    assert_eq!(
        state
            .verilog_pp_state
            .macro_definition("VAL")
            .expect("VAL")
            .value,
        "3"
    );
    let max = state.verilog_pp_state.macro_definition("MAX").expect("MAX");
    assert_eq!(max.arguments.as_deref(), Some("a,b"));
    assert_eq!(max.value, "1");
    let (_, state) = predef.tokenize_line("`endif", state);
    assert_eq!(state.verilog_pp_state.nesting_depth(), 0);
    let (_, state) = predef.tokenize_line("`undef PREDEF", state);
    let (_, state) = predef.tokenize_line("`ifdef PREDEF", state);
    assert!(!state.verilog_pp_state.is_inactive());
    let (_, state) = predef.tokenize_line("`endif", state);
    let (_, state) = predef.tokenize_line("`ifdef VAL", state);
    assert!(!state.verilog_pp_state.is_inactive());
    let (_, _) = predef.tokenize_line("`endif", state);

    // With updates enabled, `undef` removes an initial definition.
    let mut predef_update = lexer("verilog");
    predef_update.types4.insert("PREDEF".to_string());
    let (_, state) = predef_update.tokenize_line("`undef PREDEF", LexState::default());
    let (_, state) = predef_update.tokenize_line("`ifdef PREDEF", state);
    assert!(state.verilog_pp_state.is_inactive());
    let (_, state) = predef_update.tokenize_line("`endif", state);
    assert_eq!(state.verilog_pp_state.nesting_depth(), 0);
}

#[test]
fn verilog_state_resets_for_embedded_markup() {
    let verilog = lexer("verilog");
    for (line, check) in [
        ("/* open", 0),
        ("(* attr", 1),
        ("`protected", 2),
        ("foo.", 3),
        ("`ifdef MISSING", 4),
        ("`define CONT \\", 5),
    ] {
        let (_, mut state) = verilog.tokenize_line(line, LexState::default());
        match check {
            0 => assert!(state.in_block_comment),
            1 => assert!(state.verilog_attribute),
            2 => assert!(state.verilog_protected),
            3 => assert!(state.verilog_after_dot),
            4 => assert!(state.verilog_pp_state.is_inactive()),
            _ => {
                assert!(state.verilog_pp_continuation);
                assert!(state.verilog_pp_state.is_macro_defined("CONT"));
            }
        }
        state.reset_embedded_code_state();
        assert_eq!(state, LexState::default());
    }
}

#[test]
fn verilog_preprocessor_tracks_conditionals() {
    let verilog = lexer("verilog");
    let line = "`define SIM 1";
    let (tokens, state) = verilog.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Preprocessor, "`define".to_string()),
            (TokenKind::Identifier, "SIM".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    assert!(state.verilog_pp_state.is_macro_defined("SIM"));
    let definition = state
        .verilog_pp_state
        .macro_definition("SIM")
        .expect("SIM definition");
    assert_eq!(definition.value, "1");
    assert_eq!(definition.arguments, None);
    assert!(!state.verilog_pp_state.is_inactive());

    let line = "`ifdef SIM";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Preprocessor, "`ifdef".to_string()),
            (TokenKind::Identifier, "SIM".to_string()),
        ]
    );
    assert!(!state.verilog_pp_state.is_inactive());
    assert_eq!(state.verilog_pp_state.nesting_depth(), 1);

    let line = "wire active;";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Keyword, "wire".to_string()),
            (TokenKind::Identifier, "active".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );

    let line = "`else";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Preprocessor, "`else".to_string())]
    );
    assert!(state.verilog_pp_state.is_inactive());

    let line = "wire inactive; // note";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Inactive, "wire".to_string()),
            (TokenKind::Inactive, "inactive".to_string()),
            (TokenKind::Inactive, ";".to_string()),
            (TokenKind::Inactive, "// note".to_string()),
        ]
    );

    let line = "`endif";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Preprocessor, "`endif".to_string())]
    );
    assert!(!state.verilog_pp_state.is_inactive());
    assert_eq!(state.verilog_pp_state.nesting_depth(), 0);

    let line = "wire after;";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Keyword, "wire".to_string()),
            (TokenKind::Identifier, "after".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert!(state.verilog_pp_state.is_macro_defined("SIM"));
    assert_eq!(state.verilog_pp_state.nesting_depth(), 0);
}

#[test]
fn verilog_preprocessor_handles_undefined_and_elsif() {
    let verilog = lexer("verilog");
    let line = "`ifdef MISSING";
    let (tokens, state) = verilog.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Preprocessor, "`ifdef".to_string()),
            (TokenKind::Identifier, "MISSING".to_string()),
        ]
    );
    assert!(state.verilog_pp_state.is_inactive());

    let line = "wire x;";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Inactive, "wire".to_string()),
            (TokenKind::Inactive, "x".to_string()),
            (TokenKind::Inactive, ";".to_string()),
        ]
    );

    // `else flips an untaken branch active and highlights its directive.
    let line = "`else";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Preprocessor, "`else".to_string())]
    );
    assert!(!state.verilog_pp_state.is_inactive());
    let line = "wire y;";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Keyword, "wire".to_string()),
            (TokenKind::Identifier, "y".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    let (_, state) = verilog.tokenize_line("`endif", state);
    assert_eq!(state, LexState::default());

    // `ifndef selects the branch when the macro is undefined.
    let (_, state) = verilog.tokenize_line("`ifndef MISSING", LexState::default());
    assert!(!state.verilog_pp_state.is_inactive());
    let (_, state) = verilog.tokenize_line("`endif", state);
    assert_eq!(state, LexState::default());

    // `elsif selects a later defined branch and leaves the rest inactive.
    let (_, state) = verilog.tokenize_line("`define B 1", LexState::default());
    let (_, state) = verilog.tokenize_line("`ifdef MISSING", state);
    assert!(state.verilog_pp_state.is_inactive());
    let line = "`elsif B";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Preprocessor, "`elsif".to_string()),
            (TokenKind::Identifier, "B".to_string()),
        ]
    );
    assert!(!state.verilog_pp_state.is_inactive());
    let line = "wire b;";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Keyword, "wire".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    let (_, state) = verilog.tokenize_line("`elsif MISSING", state);
    assert!(state.verilog_pp_state.is_inactive());
    let (_, state) = verilog.tokenize_line("`else", state);
    assert!(state.verilog_pp_state.is_inactive());
    let (_, state) = verilog.tokenize_line("`endif", state);
    assert!(!state.verilog_pp_state.is_inactive());
    assert_eq!(state.verilog_pp_state.nesting_depth(), 0);

    // Unmatched directives are ignored without corrupting the stack.
    let (_, state) = verilog.tokenize_line("`endif", LexState::default());
    assert_eq!(state, LexState::default());
    let (_, state) = verilog.tokenize_line("`else", LexState::default());
    assert_eq!(state, LexState::default());
}

#[test]
fn verilog_preprocessor_tracks_nested_conditions_and_inactive_defines() {
    let verilog = lexer("verilog");
    let mut state = LexState::default();
    for line in ["`define A", "`define B", "`ifdef A", "`ifdef B"] {
        let (_, next) = verilog.tokenize_line(line, state);
        state = next;
    }
    assert!(!state.verilog_pp_state.is_inactive());
    assert_eq!(state.verilog_pp_state.nesting_depth(), 2);
    let line = "wire both;";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Keyword, "wire".to_string()),
            (TokenKind::Identifier, "both".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );

    let (_, state) = verilog.tokenize_line("`ifdef MISSING", state);
    assert!(state.verilog_pp_state.is_inactive());
    let line = "wire deep;";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert!(
        token_texts(line, &tokens)
            .iter()
            .all(|(kind, _)| *kind == TokenKind::Inactive)
    );
    // A define in an inactive branch is ignored.
    let (_, state) = verilog.tokenize_line("`define HIDDEN 1", state);
    assert!(!state.verilog_pp_state.is_macro_defined("HIDDEN"));

    // `else at the inner level activates the inner branch again.
    let line = "`else";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Preprocessor, "`else".to_string())]
    );
    assert!(!state.verilog_pp_state.is_inactive());
    let (_, state) = verilog.tokenize_line("`endif", state);
    assert!(!state.verilog_pp_state.is_inactive());
    let (_, state) = verilog.tokenize_line("`endif", state);
    assert!(!state.verilog_pp_state.is_inactive());
    let (_, state) = verilog.tokenize_line("`endif", state);
    assert_eq!(state.verilog_pp_state.nesting_depth(), 0);

    let (_, state) = verilog.tokenize_line("`ifdef HIDDEN", state);
    assert!(state.verilog_pp_state.is_inactive());
    let (_, state) = verilog.tokenize_line("`endif", state);
    assert_eq!(state.verilog_pp_state.nesting_depth(), 0);
}

#[test]
fn verilog_preprocessor_updates_define_and_undef() {
    let verilog = lexer("verilog");
    let (_, state) = verilog.tokenize_line("`define FOO 1 // note", LexState::default());
    let definition = state
        .verilog_pp_state
        .macro_definition("FOO")
        .expect("FOO definition");
    assert_eq!(definition.value.trim(), "1");

    let (_, state) = verilog.tokenize_line("`undef FOO // done", state);
    assert!(!state.verilog_pp_state.is_macro_defined("FOO"));
    let (_, state) = verilog.tokenize_line("`ifdef FOO", state);
    assert!(state.verilog_pp_state.is_inactive());
    let (_, state) = verilog.tokenize_line("`endif", state);
    assert_eq!(state.verilog_pp_state.nesting_depth(), 0);

    let line = "`define MAX(a, b) ((a) > (b) ? (a) : (b))";
    let (_, state) = verilog.tokenize_line(line, LexState::default());
    let definition = state
        .verilog_pp_state
        .macro_definition("MAX")
        .expect("MAX definition");
    assert_eq!(definition.arguments.as_deref(), Some("a, b"));
    assert_eq!(definition.value, "((a) > (b) ? (a) : (b))");

    let (_, state) = verilog.tokenize_line("`define A", state);
    let (_, state) = verilog.tokenize_line("`define B", state);
    let (_, state) = verilog.tokenize_line("`undefineall", state);
    assert!(!state.verilog_pp_state.is_macro_defined("MAX"));
    assert!(!state.verilog_pp_state.is_macro_defined("A"));
    assert!(!state.verilog_pp_state.is_macro_defined("B"));
}

#[test]
fn verilog_preprocessor_joins_define_continuations() {
    let verilog = lexer("verilog");
    let line = "`define MACRO(a) \\";
    let (tokens, state) = verilog.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Preprocessor, "`define".to_string()),
            (TokenKind::Identifier, "MACRO".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    assert!(state.verilog_pp_continuation);
    let definition = state
        .verilog_pp_state
        .macro_definition("MACRO")
        .expect("MACRO definition");
    assert_eq!(definition.arguments.as_deref(), Some("a"));
    assert_eq!(definition.value, "");

    let line = "  ((a) > (b) ? (a) : (b))";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert!(!tokens.iter().any(|t| t.kind == TokenKind::Inactive));
    assert!(!state.verilog_pp_continuation);
    let definition = state
        .verilog_pp_state
        .macro_definition("MACRO")
        .expect("MACRO definition");
    assert_eq!(definition.value, line);
    let (_, state) = verilog.tokenize_line("`ifdef MACRO", state);
    assert!(!state.verilog_pp_state.is_inactive());
    let (_, state) = verilog.tokenize_line("`endif", state);
    assert_eq!(state.verilog_pp_state.nesting_depth(), 0);

    // Multiple continued lines join until a line without a trailing `\`.
    let (_, state) = verilog.tokenize_line("`define MULTI 1 \\", LexState::default());
    let (_, state) = verilog.tokenize_line("  2 \\", state);
    assert!(state.verilog_pp_continuation);
    let (_, state) = verilog.tokenize_line("  3", state);
    assert!(!state.verilog_pp_continuation);
    assert_eq!(
        state
            .verilog_pp_state
            .macro_definition("MULTI")
            .expect("MULTI definition")
            .value,
        "1   2   3"
    );

    // A directive-looking line inside a continued body is not tracked.
    let (_, state) = verilog.tokenize_line("`define BODY \\", LexState::default());
    assert!(state.verilog_pp_continuation);
    let line = "  `ifdef MISSING";
    let (tokens, state) = verilog.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Preprocessor, "`ifdef".to_string()),
            (TokenKind::Identifier, "MISSING".to_string()),
        ]
    );
    assert!(!state.verilog_pp_continuation);
    assert!(!state.verilog_pp_state.is_inactive());
    assert_eq!(state.verilog_pp_state.nesting_depth(), 0);

    // A backslash inside a comment does not continue the directive.
    let (_, state) = verilog.tokenize_line("`define X 1 // \\", LexState::default());
    assert!(!state.verilog_pp_continuation);
    assert!(state.verilog_pp_state.is_macro_defined("X"));
}
