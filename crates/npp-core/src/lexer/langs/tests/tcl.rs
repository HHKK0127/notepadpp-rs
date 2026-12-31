use super::*;

#[test]
fn tcl_comments_and_line_state() {
    let tcl = lexer("tcl");
    assert_eq!(lexer_kind(Language::from_name("tcl")), Some(LexerKind::Tcl));
    assert_eq!(
        tokens_of(&tcl, "# tcl tests"),
        vec![(TokenKind::CommentLine, "# tcl tests".to_string())]
    );
    assert_eq!(
        tokens_of(&tcl, "## box"),
        vec![(TokenKind::CommentBox, "## box".to_string())]
    );
    assert_eq!(
        tokens_of(&tcl, "#- box"),
        vec![(TokenKind::CommentBox, "#- box".to_string())]
    );
    assert_eq!(
        tokens_of(&tcl, "#~ block"),
        vec![(TokenKind::CommentBlock, "#~ block".to_string())]
    );
    assert_eq!(
        tokens_of(&tcl, "  # indented"),
        vec![(TokenKind::CommentLine, "# indented".to_string())]
    );
    assert_eq!(
        tokens_of(&tcl, "set x 1 ;# note"),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Comment, "# note".to_string()),
        ]
    );

    // A trailing odd backslash continues a comment line as COMMENT LINE.
    let (tokens, state) = tcl.tokenize_line("# open \\", LexState::default());
    assert_eq!(
        token_texts("# open \\", &tokens),
        vec![(TokenKind::CommentLine, "# open \\".to_string())]
    );
    assert_eq!(state.tcl_line_state, TclLineState::OpenComment);
    let (tokens, state) = tcl.tokenize_line("more \\", state);
    assert_eq!(
        token_texts("more \\", &tokens),
        vec![(TokenKind::CommentLine, "more \\".to_string())]
    );
    assert_eq!(state.tcl_line_state, TclLineState::OpenComment);
    let (tokens, state) = tcl.tokenize_line("end", state);
    assert_eq!(
        token_texts("end", &tokens),
        vec![(TokenKind::CommentLine, "end".to_string())]
    );
    assert_eq!(state.tcl_line_state, TclLineState::Default);

    // An even run of trailing backslashes does not continue.
    let (_, state) = tcl.tokenize_line("# even \\\\", LexState::default());
    assert_eq!(state.tcl_line_state, TclLineState::Default);

    // Comment boxes continue on `#` / ` #` lines only.
    let (tokens, state) = tcl.tokenize_line("## box", LexState::default());
    assert_eq!(
        token_texts("## box", &tokens),
        vec![(TokenKind::CommentBox, "## box".to_string())]
    );
    assert_eq!(state.tcl_line_state, TclLineState::CommentBox);
    let (tokens, state) = tcl.tokenize_line("# more", state);
    assert_eq!(
        token_texts("# more", &tokens),
        vec![(TokenKind::CommentBox, "# more".to_string())]
    );
    assert_eq!(state.tcl_line_state, TclLineState::CommentBox);
    let (tokens, state) = tcl.tokenize_line(" # still", state);
    assert_eq!(
        token_texts(" # still", &tokens),
        vec![(TokenKind::CommentBox, " # still".to_string())]
    );
    assert_eq!(state.tcl_line_state, TclLineState::CommentBox);
    let (tokens, state) = tcl.tokenize_line("x", state);
    assert_eq!(
        token_texts("x", &tokens),
        vec![(TokenKind::Identifier, "x".to_string())]
    );
    assert_eq!(state.tcl_line_state, TclLineState::Default);
}

#[test]
fn tcl_strings_braces_and_escapes() {
    let tcl = lexer("tcl");
    assert_eq!(
        tokens_of(&tcl, r#"set s "hello world""#),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::InQuote, r#""hello world""#.to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, r#"set s "a\"b""#),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::InQuote, r#""a\"b""#.to_string()),
        ]
    );
    // Substitution characters inside quotes are OPERATOR and split the
    // quote run.
    assert_eq!(
        tokens_of(&tcl, r#""a$b[c]d""#),
        vec![
            (TokenKind::InQuote, "\"a".to_string()),
            (TokenKind::Operator, "$".to_string()),
            (TokenKind::InQuote, "b".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::InQuote, "c".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::InQuote, "d\"".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, "proc Echo_Server {port} {"),
        vec![
            (TokenKind::Keyword, "proc".to_string()),
            (TokenKind::Identifier, "Echo_Server".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Identifier, "port".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Operator, "{".to_string()),
        ]
    );
    // Backslash escapes the next character outside strings.
    assert_eq!(
        tokens_of(&tcl, r"set a\ b"),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Identifier, "b".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, r"foo\\bar"),
        vec![
            (TokenKind::Identifier, "foo".to_string()),
            (TokenKind::Identifier, "bar".to_string()),
        ]
    );

    // `${...}` carries across lines until the closing brace.
    assert_eq!(
        tokens_of(&tcl, "set x ${foo}"),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "$".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::SubBrace, "foo".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
    let (tokens, state) = tcl.tokenize_line("set x ${foo", LexState::default());
    assert_eq!(
        token_texts("set x ${foo", &tokens),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "$".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::SubBrace, "foo".to_string()),
        ]
    );
    assert!(state.tcl_sub_brace);
    assert_eq!(state.tcl_line_state, TclLineState::Default);
    let (tokens, state) = tcl.tokenize_line("bar} next", state);
    assert_eq!(
        token_texts("bar} next", &tokens),
        vec![
            (TokenKind::SubBrace, "bar".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Identifier, "next".to_string()),
        ]
    );
    assert!(!state.tcl_sub_brace);

    // Plain braces are not a multi-line state in LexTCL.
    let (_, state) = tcl.tokenize_line("set x {", LexState::default());
    assert!(!state.tcl_sub_brace);
    assert_eq!(state.tcl_line_state, TclLineState::Default);
    assert!(state.tcl_command_expected);
}

#[test]
fn tcl_substitutions() {
    let tcl = lexer("tcl");
    assert_eq!(
        tokens_of(&tcl, "$var"),
        vec![(TokenKind::Substitution, "$var".to_string())]
    );
    assert_eq!(
        tokens_of(&tcl, r#"$s($i,"n")"#),
        vec![
            (TokenKind::Substitution, "$s".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Substitution, "$i".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::InQuote, "\"n\"".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, r#"set n $showArray($i,"neighbor")"#),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "n".to_string()),
            (TokenKind::Substitution, "$showArray".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Substitution, "$i".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::InQuote, "\"neighbor\"".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, "$arr($i)"),
        vec![
            (TokenKind::Substitution, "$arr".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Substitution, "$i".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
}

#[test]
fn tcl_keywords_numbers_operators_and_proc() {
    let tcl = lexer("tcl");
    // Keywords only apply in command position.
    assert_eq!(
        tokens_of(&tcl, "set x set"),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Identifier, "set".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, "::set a"),
        vec![
            (TokenKind::Keyword, "::set".to_string()),
            (TokenKind::Identifier, "a".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, "proc foo {a b} {return $a}"),
        vec![
            (TokenKind::Keyword, "proc".to_string()),
            (TokenKind::Identifier, "foo".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Keyword, "return".to_string()),
            (TokenKind::Substitution, "$a".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, "button .b -text hi"),
        vec![
            (TokenKind::Keyword2, "button".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Modifier, "-text".to_string()),
            (TokenKind::Identifier, "hi".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, "class Foo"),
        vec![
            (TokenKind::Type, "class".to_string()),
            (TokenKind::Identifier, "Foo".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, "tk_messageBox -title x"),
        vec![
            (TokenKind::Type2, "tk_messageBox".to_string()),
            (TokenKind::Modifier, "-title".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, "{expand} list"),
        vec![
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Type3, "expand".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Keyword, "list".to_string()),
        ]
    );
    // `{expand}` is recognised after any `{` even when the word starts
    // with namespace-leading colons; a bare word is not a keyword.
    assert_eq!(
        tokens_of(&tcl, "{::expand} list"),
        vec![
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Type3, "::expand".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Keyword, "list".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, "set x {::expand}"),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Type3, "::expand".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, "set x {expand}"),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Type3, "expand".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, "set x expand"),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Identifier, "expand".to_string()),
        ]
    );

    let mut custom = lexer("tcl");
    custom.types4.insert("u4".to_string());
    custom.types5.insert("u5".to_string());
    custom.types6.insert("u6".to_string());
    custom.types7.insert("u7".to_string());
    for (word, kind) in [
        ("u4", TokenKind::Type4),
        ("u5", TokenKind::Type5),
        ("u6", TokenKind::Type6),
        ("u7", TokenKind::Type7),
    ] {
        assert_eq!(
            tokens_of(&custom, word),
            vec![(kind, word.to_string())],
            "{word}"
        );
    }

    for (line, text) in [
        ("42", "42"),
        ("3.14", "3.14"),
        ("1e-3", "1e-3"),
        ("-42", "-42"),
        ("set x #FF", "#FF"),
    ] {
        let kinds = tokens_of(&tcl, line);
        assert!(
            kinds.contains(&(TokenKind::Number, text.to_string())),
            "{line}: {kinds:?}"
        );
    }
    assert_eq!(
        tokens_of(&tcl, "-server"),
        vec![(TokenKind::Modifier, "-server".to_string())]
    );
    assert_eq!(
        tokens_of(&tcl, "set a; set b"),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "b".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, "set x [expr {$a + 1}]"),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Keyword, "expr".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Substitution, "$a".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );
}

#[test]
fn tcl_multiline_quote_state() {
    let tcl = lexer("tcl");
    let (tokens, state) = tcl.tokenize_line("set x \"open", LexState::default());
    assert_eq!(
        token_texts("set x \"open", &tokens),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::InQuote, "\"open".to_string()),
        ]
    );
    assert_eq!(state.tcl_line_state, TclLineState::OpenDoubleQuote);

    // Blank lines keep an open quote.
    let (tokens, state) = tcl.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert_eq!(state.tcl_line_state, TclLineState::OpenDoubleQuote);

    let (tokens, state) = tcl.tokenize_line("close\" rest", state);
    assert_eq!(
        token_texts("close\" rest", &tokens),
        vec![
            (TokenKind::InQuote, "close\"".to_string()),
            (TokenKind::Identifier, "rest".to_string()),
        ]
    );
    assert_eq!(state.tcl_line_state, TclLineState::Default);

    // A trailing backslash inside a quote does not escape the first
    // character of the next line.
    let (tokens, state) = tcl.tokenize_line("\"a\\", LexState::default());
    assert_eq!(
        token_texts("\"a\\", &tokens),
        vec![(TokenKind::InQuote, "\"a\\".to_string())]
    );
    assert_eq!(state.tcl_line_state, TclLineState::OpenDoubleQuote);
    let (tokens, state) = tcl.tokenize_line("\"", state);
    assert_eq!(
        token_texts("\"", &tokens),
        vec![(TokenKind::InQuote, "\"".to_string())]
    );
    assert_eq!(state.tcl_line_state, TclLineState::Default);
}

#[test]
fn tcl_word_in_quote_is_not_emitted() {
    let tcl = lexer("tcl");
    assert_eq!(
        tokens_of(&tcl, r#"set x "set proc socket""#),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::InQuote, r#""set proc socket""#.to_string()),
        ]
    );
    // LexTCL's keyword lookup in its quote branch requires state to be
    // IDENTIFIER/MODIFIER, so SCE_TCL_WORD_IN_QUOTE is unreachable and
    // keywords inside quotes stay IN_QUOTE, including across lines.
    let (tokens, state) = tcl.tokenize_line(r#"set x "proc"#, LexState::default());
    assert_eq!(
        token_texts(r#"set x "proc"#, &tokens),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::InQuote, r#""proc"#.to_string()),
        ]
    );
    assert_eq!(state.tcl_line_state, TclLineState::OpenDoubleQuote);
    let (tokens, state) = tcl.tokenize_line(r#"set" y"#, state);
    assert_eq!(
        token_texts(r#"set" y"#, &tokens),
        vec![
            (TokenKind::InQuote, r#"set""#.to_string()),
            (TokenKind::Identifier, "y".to_string()),
        ]
    );
    assert_eq!(state.tcl_line_state, TclLineState::Default);
}

#[test]
fn tcl_substitution_carries_paren_state_across_lines() {
    let tcl = lexer("tcl");
    let (tokens, state) = tcl.tokenize_line("$arr(", LexState::default());
    assert_eq!(
        token_texts("$arr(", &tokens),
        vec![
            (TokenKind::Substitution, "$arr".to_string()),
            (TokenKind::Operator, "(".to_string()),
        ]
    );
    assert!(state.tcl_in_substitution);
    assert!(state.tcl_sub_paren);
    assert_eq!(state.tcl_line_state, TclLineState::Default);

    // `(` forwards twice in LexTCL, so `subParen` carries into the next
    // line and a later comma keeps the following word in SUBSTITUTION.
    let (tokens, state) = tcl.tokenize_line("$i,j)", state);
    assert_eq!(
        token_texts("$i,j)", &tokens),
        vec![
            (TokenKind::Substitution, "$i".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Substitution, "j".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    assert!(!state.tcl_in_substitution);
    assert!(!state.tcl_sub_paren);

    // A non-word first character falls through to the normal line start.
    let (_, state) = tcl.tokenize_line("$arr(", LexState::default());
    let (tokens, state) = tcl.tokenize_line("#comment)", state);
    assert_eq!(
        token_texts("#comment)", &tokens),
        vec![(TokenKind::CommentLine, "#comment)".to_string())]
    );
    assert!(!state.tcl_in_substitution);
    assert!(!state.tcl_sub_paren);

    // Leading `,` and `)` use the carried substitution state before the
    // line-start reset.
    let (_, state) = tcl.tokenize_line("$arr(", LexState::default());
    let (tokens, state) = tcl.tokenize_line(",j)", state);
    assert_eq!(
        token_texts(",j)", &tokens),
        vec![
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Substitution, "j".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    assert!(!state.tcl_in_substitution);
    let (_, state) = tcl.tokenize_line("$arr(", LexState::default());
    let (tokens, state) = tcl.tokenize_line(")#c", state);
    assert_eq!(
        token_texts(")#c", &tokens),
        vec![
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Number, "#c".to_string()),
        ]
    );
    assert!(!state.tcl_in_substitution);

    // Another `(` at the end of the carried line keeps the state going.
    let (_, state) = tcl.tokenize_line("$arr(", LexState::default());
    let (tokens, state) = tcl.tokenize_line("(", state);
    assert_eq!(
        token_texts("(", &tokens),
        vec![(TokenKind::Operator, "(".to_string())]
    );
    assert!(state.tcl_in_substitution);
    assert!(state.tcl_sub_paren);
    let (tokens, state) = tcl.tokenize_line("j)", state);
    assert_eq!(
        token_texts("j)", &tokens),
        vec![
            (TokenKind::Identifier, "j".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    assert!(!state.tcl_in_substitution);
}

#[test]
fn tcl_substitution_paren_skip_and_empty_sub_brace() {
    let tcl = lexer("tcl");
    assert_eq!(
        tokens_of(&tcl, "$a(\"n\")"),
        vec![
            (TokenKind::Substitution, "$a".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Substitution, "\"n".to_string()),
            (TokenKind::InQuote, "\")".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&tcl, "$a(,$b)"),
        vec![
            (TokenKind::Substitution, "$a".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Substitution, ",$b".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    // LexTCL skips the character right after `${` before its subBrace
    // branch, so `${}` leaves the subBrace open and styles the `}` as
    // SUB BRACE.
    let (tokens, state) = tcl.tokenize_line("set x ${} y", LexState::default());
    assert_eq!(
        token_texts("set x ${} y", &tokens),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "$".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::SubBrace, "} y".to_string()),
        ]
    );
    assert!(state.tcl_sub_brace);
    let (tokens, state) = tcl.tokenize_line("z} rest", state);
    assert_eq!(
        token_texts("z} rest", &tokens),
        vec![
            (TokenKind::SubBrace, "z".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Identifier, "rest".to_string()),
        ]
    );
    assert!(!state.tcl_sub_brace);
}

#[test]
fn tcl_escaped_hash_number_quirks() {
    let tcl = lexer("tcl");
    assert_eq!(
        tokens_of(&tcl, r"\#FF"),
        vec![(TokenKind::Number, "FF".to_string())]
    );
    assert_eq!(
        tokens_of(&tcl, r#""a\#F b" c"#),
        vec![
            (TokenKind::InQuote, r#""a\#"#.to_string()),
            (TokenKind::Number, "F".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::InQuote, r#"" c"#.to_string()),
        ]
    );
}

#[test]
fn tcl_comment_prev_slash_number_switch() {
    let tcl = lexer("tcl");
    assert_eq!(
        tokens_of(&tcl, r"# note \#FF rest"),
        vec![
            (TokenKind::CommentLine, r"# note \#".to_string()),
            (TokenKind::Number, "FF".to_string()),
            (TokenKind::Identifier, "rest".to_string()),
        ]
    );
    // The switch leaves comment states and resumes normal lexing.
    assert_eq!(
        tokens_of(&tcl, r"## box \#1 x"),
        vec![
            (TokenKind::CommentBox, r"## box \#".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    // `\#` without a following number character stays in the comment.
    assert_eq!(
        tokens_of(&tcl, r"# note \#z"),
        vec![(TokenKind::CommentLine, r"# note \#z".to_string())]
    );

    // A continued comment line can switch as well and then stops
    // continuing.
    let (tokens, state) = tcl.tokenize_line(r"# open \", LexState::default());
    assert_eq!(
        token_texts(r"# open \", &tokens),
        vec![(TokenKind::CommentLine, r"# open \".to_string())]
    );
    assert_eq!(state.tcl_line_state, TclLineState::OpenComment);
    let (tokens, state) = tcl.tokenize_line(r"more \#2 y", state);
    assert_eq!(
        token_texts(r"more \#2 y", &tokens),
        vec![
            (TokenKind::CommentLine, r"more \#".to_string()),
            (TokenKind::Number, "2".to_string()),
            (TokenKind::Identifier, "y".to_string()),
        ]
    );
    assert_eq!(state.tcl_line_state, TclLineState::Default);

    // Comment boxes still carry COMMENT BOX without a switch, and the
    // continued box line follows the same prevSlash rule.
    let (tokens, state) = tcl.tokenize_line("## box", LexState::default());
    assert_eq!(
        token_texts("## box", &tokens),
        vec![(TokenKind::CommentBox, "## box".to_string())]
    );
    assert_eq!(state.tcl_line_state, TclLineState::CommentBox);
    let (tokens, state) = tcl.tokenize_line(r"# box \#A tail", state);
    assert_eq!(
        token_texts(r"# box \#A tail", &tokens),
        vec![
            (TokenKind::CommentBox, r"# box \#".to_string()),
            (TokenKind::Number, "A".to_string()),
            (TokenKind::Identifier, "tail".to_string()),
        ]
    );
    assert_eq!(state.tcl_line_state, TclLineState::Default);

    // Inline comments use the same prevSlash switch.
    assert_eq!(
        tokens_of(&tcl, r"set x ;# c \#3 y"),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Comment, r"# c \#".to_string()),
            (TokenKind::Number, "3".to_string()),
            (TokenKind::Identifier, "y".to_string()),
        ]
    );
}

#[test]
fn tcl_styles_resolve() {
    let table = crate::style::StyleTable::embedded();
    let tcl = table.lexer("tcl").expect("tcl styles");
    for (kind, name, color) in [
        (TokenKind::Keyword, "TCL KEYWORD", 0x0000FF),
        (TokenKind::Keyword2, "TK KEYWORD", 0x0000FF),
        (TokenKind::Type, "iTCL KEYWORD", 0x8000FF),
        (TokenKind::Type2, "TK COMMAND", 0x0000FF),
        (TokenKind::Type3, "EXPAND", 0x000000),
        (TokenKind::Type4, "USER1", 0x0000FF),
        (TokenKind::Type5, "USER2", 0x0000FF),
        (TokenKind::Type6, "USER3", 0x0000FF),
        (TokenKind::Type7, "USER4", 0x0000FF),
        (TokenKind::Number, "NUMBER", 0xFF8000),
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::CommentLine, "COMMENT LINE", 0x008000),
        (TokenKind::CommentBox, "COMMENT BOX", 0x008080),
        (TokenKind::CommentBlock, "BLOCK COMMENT", 0x008080),
        (TokenKind::InQuote, "IN QUOTE", 0x000000),
        (TokenKind::Identifier, "IDENTIFIER", 0x000000),
        (TokenKind::Operator, "OPERATOR", 0x000080),
        (TokenKind::Modifier, "MODIFIER", 0x804000),
        (TokenKind::Substitution, "SUBSTITUTION", 0x808080),
        (TokenKind::SubBrace, "SUB BRACE", 0x808080),
    ] {
        let resolved = tcl
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn tcl_state_resets_for_embedded_markup() {
    let tcl = lexer("tcl");
    let (_, mut state) = tcl.tokenize_line("\"open", LexState::default());
    assert_eq!(state.tcl_line_state, TclLineState::OpenDoubleQuote);
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());

    let (_, mut state) = tcl.tokenize_line("set x ${open", LexState::default());
    assert!(state.tcl_sub_brace);
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());

    let (_, mut state) = tcl.tokenize_line("# open \\", LexState::default());
    assert_eq!(state.tcl_line_state, TclLineState::OpenComment);
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());

    let (_, mut state) = tcl.tokenize_line("## box", LexState::default());
    assert_eq!(state.tcl_line_state, TclLineState::CommentBox);
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());

    let (_, mut state) = tcl.tokenize_line("$arr(", LexState::default());
    assert!(state.tcl_in_substitution);
    assert!(state.tcl_sub_paren);
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
}
