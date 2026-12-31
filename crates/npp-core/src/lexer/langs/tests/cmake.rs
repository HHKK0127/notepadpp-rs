use super::*;

#[test]
fn cmake_commands_parameters_and_control_words() {
    let cmake = lexer("cmake");
    assert_eq!(
        tokens_of(&cmake, "cmake_minimum_required(VERSION 3)"),
        vec![
            (TokenKind::Command, "cmake_minimum_required".to_string()),
            (TokenKind::UserDefined, "VERSION".to_string()),
            (TokenKind::Number, "3".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&cmake, "SET(OUTPUT 42)"),
        vec![
            (TokenKind::Command, "SET".to_string()),
            (TokenKind::UserDefined, "OUTPUT".to_string()),
            (TokenKind::Number, "42".to_string()),
        ]
    );
    for (line, word, kind) in [
        ("if(FOO)", "if", TokenKind::IfDef),
        ("elseif(BAR)", "elseif", TokenKind::IfDef),
        ("else()", "else", TokenKind::IfDef),
        ("endif()", "endif", TokenKind::IfDef),
        ("while(X)", "while", TokenKind::WhileDef),
        ("endwhile()", "endwhile", TokenKind::WhileDef),
        ("foreach(x IN L)", "foreach", TokenKind::ForeachDef),
        ("endforeach()", "endforeach", TokenKind::ForeachDef),
        ("macro(foo)", "macro", TokenKind::MacroDef),
        ("endmacro()", "endmacro", TokenKind::MacroDef),
    ] {
        let tokens = tokens_of(&cmake, line);
        assert!(
            tokens.contains(&(kind, word.to_string())),
            "{line}: {tokens:?}"
        );
    }
    // `function` is an instre1 command, not one of LexCmake's control
    // words.
    assert!(
        tokens_of(&cmake, "function(foo)").contains(&(TokenKind::Command, "function".to_string()))
    );
    // Parameter words come from instre2 (empty in the stock model).
    let mut custom = lexer("cmake");
    custom.keywords2.insert("ARGS".to_string());
    assert_eq!(
        tokens_of(&custom, "ARGS"),
        vec![(TokenKind::Parameter, "ARGS".to_string())]
    );
    // `${...}`, `$ENV{...}` and generator expressions are variables.
    for (line, variable) in [
        ("set(X ${PROJECT_NAME})", "${PROJECT_NAME}"),
        ("set(X $ENV{HOME})", "$ENV{HOME}"),
        ("set(X $<TARGET_FILE:app>)", "$<TARGET_FILE:app>"),
    ] {
        let tokens = tokens_of(&cmake, line);
        assert!(
            tokens.contains(&(TokenKind::Variable, variable.to_string())),
            "{line}: {tokens:?}"
        );
    }
    // Unclosed variables and empty `${}` stay unclassified (the inner
    // words are not classified separately).
    for line in [
        "set(X ${STATUS)",
        "set(X $<TARGET",
        "set(X ${})",
        "set(X $ENV{})",
    ] {
        assert_eq!(
            tokens_of(&cmake, line),
            vec![(TokenKind::Command, "set".to_string())],
            "{line}"
        );
    }
}

#[test]
fn cmake_comments_and_bracket_comments() {
    let cmake = lexer("cmake");
    assert_eq!(
        tokens_of(&cmake, "set(X) # note"),
        vec![
            (TokenKind::Command, "set".to_string()),
            (TokenKind::Comment, "# note".to_string()),
        ]
    );

    // A trailing backslash continues a `#` comment onto the next line;
    // like LexCmake, the backslash itself stays DEFAULT.
    let (tokens, state) = cmake.tokenize_line("# continued \\", LexState::default());
    assert_eq!(
        token_texts("# continued \\", &tokens),
        vec![(TokenKind::Comment, "# continued ".to_string())]
    );
    assert!(state.cmake_comment_continue);
    let (tokens, state) = cmake.tokenize_line("still comment \\", state);
    assert_eq!(
        token_texts("still comment \\", &tokens),
        vec![(TokenKind::Comment, "still comment ".to_string())]
    );
    assert!(state.cmake_comment_continue);
    let (tokens, state) = cmake.tokenize_line("still comment", state);
    assert_eq!(
        token_texts("still comment", &tokens),
        vec![(TokenKind::Comment, "still comment".to_string())]
    );
    assert!(!state.cmake_comment_continue);

    // Bracket comments span lines until the matching `]...]`.
    let (tokens, state) = cmake.tokenize_line("set(X) #[[ multi", LexState::default());
    assert_eq!(
        token_texts("set(X) #[[ multi", &tokens),
        vec![
            (TokenKind::Command, "set".to_string()),
            (TokenKind::Comment, "#[[ multi".to_string()),
        ]
    );
    assert_eq!(state.cmake_bracket_comment, Some(0));
    let (tokens, state) = cmake.tokenize_line("still comment]] set(Y)", state);
    assert_eq!(
        token_texts("still comment]] set(Y)", &tokens),
        vec![
            (TokenKind::Comment, "still comment]]".to_string()),
            (TokenKind::Command, "set".to_string()),
        ]
    );
    assert_eq!(state.cmake_bracket_comment, None);
    assert_eq!(
        tokens_of(&cmake, "#[=[ note ]=]"),
        vec![(TokenKind::Comment, "#[=[ note ]=]".to_string())]
    );
}

#[test]
fn cmake_bracket_comment_levels_and_nesting() {
    let cmake = lexer("cmake");

    // A closing delimiter with a different `=` count is content until the
    // matching level closes the comment; code after it is parsed again.
    assert_eq!(
        tokens_of(&cmake, "#[[ a ]=] b ]] set(X)"),
        vec![
            (TokenKind::Comment, "#[[ a ]=] b ]]".to_string()),
            (TokenKind::Command, "set".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&cmake, "#[=[ a ]] b ]=] set(X)"),
        vec![
            (TokenKind::Comment, "#[=[ a ]] b ]=]".to_string()),
            (TokenKind::Command, "set".to_string()),
        ]
    );

    // CMake brackets do not nest: a nested opener is just content and the
    // first matching closing delimiter ends the outer comment, even when
    // it looks like the nested opener's closer.
    assert_eq!(
        tokens_of(&cmake, "#[[ outer #[[ inner ]] set(X)"),
        vec![
            (TokenKind::Comment, "#[[ outer #[[ inner ]]".to_string()),
            (TokenKind::Command, "set".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&cmake, "#[=[ outer #[=[ inner ]=] set(X)"),
        vec![
            (TokenKind::Comment, "#[=[ outer #[=[ inner ]=]".to_string()),
            (TokenKind::Command, "set".to_string()),
        ]
    );
    // Nested openers of a different level do not change the outer level,
    // and closers of other levels inside them stay content.
    assert_eq!(
        tokens_of(&cmake, "#[=[ outer #[[ inner ]] still ]=] set(X)"),
        vec![
            (
                TokenKind::Comment,
                "#[=[ outer #[[ inner ]] still ]=]".to_string()
            ),
            (TokenKind::Command, "set".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&cmake, "#[[ outer #[=[ inner ]=] still ]] set(X)"),
        vec![
            (
                TokenKind::Comment,
                "#[[ outer #[=[ inner ]=] still ]]".to_string()
            ),
            (TokenKind::Command, "set".to_string()),
        ]
    );

    // A multi-line comment keeps its level across lines, ignores closers
    // of other levels, and resumes normal tokenization after the match.
    let (tokens, state) = cmake.tokenize_line("set(X) #[=[ open", LexState::default());
    assert_eq!(
        token_texts("set(X) #[=[ open", &tokens),
        vec![
            (TokenKind::Command, "set".to_string()),
            (TokenKind::Comment, "#[=[ open".to_string()),
        ]
    );
    assert_eq!(state.cmake_bracket_comment, Some(1));
    let (tokens, state) = cmake.tokenize_line("]] and ]==] stay", state);
    assert_eq!(
        token_texts("]] and ]==] stay", &tokens),
        vec![(TokenKind::Comment, "]] and ]==] stay".to_string())]
    );
    assert_eq!(state.cmake_bracket_comment, Some(1));
    let (tokens, state) = cmake.tokenize_line("close ]=] set(Y)", state);
    assert_eq!(
        token_texts("close ]=] set(Y)", &tokens),
        vec![
            (TokenKind::Comment, "close ]=]".to_string()),
            (TokenKind::Command, "set".to_string()),
        ]
    );
    assert_eq!(state.cmake_bracket_comment, None);

    // An unmatched comment keeps consuming lines until a matching closer
    // appears; the state never leaks once it closes.
    let (tokens, state) = cmake.tokenize_line("#[[ open", LexState::default());
    assert_eq!(
        token_texts("#[[ open", &tokens),
        vec![(TokenKind::Comment, "#[[ open".to_string())]
    );
    assert_eq!(state.cmake_bracket_comment, Some(0));
    let mut state = state;
    for line in ["not closed ]=]", "still open"] {
        let (tokens, next_state) = cmake.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::Comment, line.to_string())]
        );
        assert_eq!(next_state.cmake_bracket_comment, Some(0));
        state = next_state;
    }
    let (tokens, state) = cmake.tokenize_line("finally ]] set(Z)", state);
    assert_eq!(
        token_texts("finally ]] set(Z)", &tokens),
        vec![
            (TokenKind::Comment, "finally ]]".to_string()),
            (TokenKind::Command, "set".to_string()),
        ]
    );
    assert_eq!(state.cmake_bracket_comment, None);

    // Arbitrary delimiter levels are supported, not capped at `u8`.
    let equals = "=".repeat(300);
    let line = format!("#[{equals}[ note ]{equals}] set(X)");
    let comment = format!("#[{equals}[ note ]{equals}]");
    assert_eq!(
        tokens_of(&cmake, &line),
        vec![
            (TokenKind::Comment, comment),
            (TokenKind::Command, "set".to_string()),
        ]
    );

    // A `#` that is not followed by a bracket opener stays a line comment,
    // even when its text contains brackets; bracket openers inside quoted
    // strings are not comments.
    assert_eq!(
        tokens_of(&cmake, "# note [[ not bracket ]]"),
        vec![(TokenKind::Comment, "# note [[ not bracket ]]".to_string())]
    );
    assert_eq!(
        tokens_of(&cmake, r##"set(X "#[[ not comment ]]")"##),
        vec![
            (TokenKind::Command, "set".to_string()),
            (TokenKind::StringD, "\"#[[ not comment ]]\"".to_string()),
        ]
    );
}

#[test]
fn cmake_strings_and_interpolation() {
    let cmake = lexer("cmake");
    assert_eq!(
        tokens_of(&cmake, r#"set(X "hello")"#),
        vec![
            (TokenKind::Command, "set".to_string()),
            (TokenKind::StringD, "\"hello\"".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&cmake, "set(X 'hello')"),
        vec![
            (TokenKind::Command, "set".to_string()),
            (TokenKind::StringR, "'hello'".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&cmake, "set(X `hello`)"),
        vec![
            (TokenKind::Command, "set".to_string()),
            (TokenKind::StringL, "`hello`".to_string()),
        ]
    );
    // A backslash escapes the closing quote.
    assert_eq!(
        tokens_of(&cmake, r#"set(X "a\"b")"#),
        vec![
            (TokenKind::Command, "set".to_string()),
            (TokenKind::StringD, r#""a\"b""#.to_string()),
        ]
    );
    // Variables inside a string are split out as STRING VARIABLE.
    assert_eq!(
        tokens_of(&cmake, r#"set(X "hi ${NAME} $ENV{HOME} $<UPPER_CASE:x>")"#),
        vec![
            (TokenKind::Command, "set".to_string()),
            (TokenKind::StringD, "\"hi ".to_string()),
            (TokenKind::StringVariable, "${NAME}".to_string()),
            (TokenKind::StringD, " ".to_string()),
            (TokenKind::StringVariable, "$ENV{HOME}".to_string()),
            (TokenKind::StringD, " ".to_string()),
            (TokenKind::StringVariable, "$<UPPER_CASE:x>".to_string()),
            (TokenKind::StringD, "\"".to_string()),
        ]
    );

    // A trailing backslash continues a quoted string onto the next line.
    let line1 = "set(X \"line1\\";
    let (tokens, state) = cmake.tokenize_line(line1, LexState::default());
    assert_eq!(
        token_texts(line1, &tokens),
        vec![
            (TokenKind::Command, "set".to_string()),
            (TokenKind::StringD, "\"line1\\".to_string()),
        ]
    );
    assert_eq!(state.in_string, Some('"'));
    let line2 = "line2\")";
    let (tokens, state) = cmake.tokenize_line(line2, state);
    assert_eq!(
        token_texts(line2, &tokens),
        vec![(TokenKind::StringD, "line2\"".to_string())]
    );
    assert_eq!(state.in_string, None);

    // An unclosed string without a continuation resets at end of line.
    let line = "set(X \"unterminated";
    let (tokens, state) = cmake.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Command, "set".to_string()),
            (TokenKind::StringD, "\"unterminated".to_string()),
        ]
    );
    assert_eq!(state.in_string, None);
}

#[test]
fn cmake_styles_resolve() {
    let styles = crate::style::StyleTable::embedded();
    let cmake = styles.lexer("cmake").expect("cmake style table");
    for (kind, name, color) in [
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::StringD, "STRING D", 0x808080),
        (TokenKind::StringL, "STRING L", 0x808080),
        (TokenKind::StringR, "STRING R", 0x808080),
        (TokenKind::Command, "COMMAND", 0x0000FF),
        (TokenKind::Parameter, "PARAMETER", 0x8000FF),
        (TokenKind::Variable, "VARIABLE", 0xFF8040),
        (TokenKind::UserDefined, "USER DEFINED", 0x000080),
        (TokenKind::WhileDef, "WHILEDEF", 0x0080FF),
        (TokenKind::ForeachDef, "FOREACHDEF", 0x008080),
        (TokenKind::IfDef, "IFDEF", 0x8000FF),
        (TokenKind::MacroDef, "MACRODEF", 0xFF0000),
        (TokenKind::StringVariable, "STRING VARIABLE", 0x808080),
        (TokenKind::Number, "NUMBER", 0x804040),
    ] {
        let resolved = cmake
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn cmake_state_resets_for_embedded_markup() {
    let mut state = LexState {
        in_string: Some('"'),
        cmake_bracket_comment: Some(1),
        cmake_comment_continue: true,
        ..LexState::default()
    };
    state.reset_embedded_code_state();
    assert_eq!(state.in_string, None);
    assert_eq!(state.cmake_bracket_comment, None);
    assert!(!state.cmake_comment_continue);
}
