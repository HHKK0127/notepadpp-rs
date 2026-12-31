use super::*;

#[test]
fn matlab_comments_strings_and_commands() {
    let matlab = lexer("matlab");
    assert_eq!(
        lexer_kind(Language::from_name("matlab")),
        Some(LexerKind::Matlab)
    );
    assert_eq!(
        tokens_of(&matlab, "% comment"),
        vec![(TokenKind::Comment, "% comment".to_string())]
    );
    assert_eq!(
        tokens_of(&matlab, "x = 1 % note"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Comment, "% note".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&matlab, "!ls -la % still command"),
        vec![(TokenKind::Command, "!ls -la % still command".to_string())]
    );

    // Single-quoted strings use '' escapes; an unterminated string is
    // styled to the end of the line and does not carry over.
    assert_eq!(
        tokens_of(&matlab, "s = 'hello'"),
        vec![
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "'hello'".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&matlab, "s = 'it''s'"),
        vec![
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "'it''s'".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&matlab, "s = '%{';"),
        vec![
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "'%{'".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    let (tokens, state) = matlab.tokenize_line("x = 'oops", LexState::default());
    assert_eq!(
        token_texts("x = 'oops", &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "'oops".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    // Double-quoted strings use their own style and do not join across
    // adjacent quote pairs, matching LexMatlab.
    assert_eq!(
        tokens_of(&matlab, "s = \"hello\""),
        vec![
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::DoubleQuoteString, "\"hello\"".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&matlab, "s = \"a\"\"b\""),
        vec![
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::DoubleQuoteString, "\"a\"".to_string()),
            (TokenKind::DoubleQuoteString, "\"b\"".to_string()),
        ]
    );
    let (tokens, state) = matlab.tokenize_line("x = \"oops", LexState::default());
    assert_eq!(
        token_texts("x = \"oops", &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::DoubleQuoteString, "\"oops".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn matlab_transpose_numbers_and_operators() {
    let matlab = lexer("matlab");
    // `'` is transpose after identifiers, numbers and closing brackets.
    assert_eq!(
        tokens_of(&matlab, "a'"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "'".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&matlab, "a.'"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ".'".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&matlab, "y = [1 2]';"),
        vec![
            (TokenKind::Identifier, "y".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Number, "2".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Operator, "'".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&matlab, "a = (b + c)'"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Identifier, "c".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Operator, "'".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&matlab, "x = 2'"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "2".to_string()),
            (TokenKind::Operator, "'".to_string()),
        ]
    );
    // Keywords reset transpose, so `'` after `if` starts a string.
    assert_eq!(
        tokens_of(&matlab, "if 'x'"),
        vec![
            (TokenKind::Keyword, "if".to_string()),
            (TokenKind::String, "'x'".to_string()),
        ]
    );

    for number in [
        "42", "3.14", ".5", "1e+5", "1E-2", "0xFF", "0x1F", "1i", "2j", "1_000", "3s", "4u",
    ] {
        assert_eq!(
            tokens_of(&matlab, number),
            vec![(TokenKind::Number, number.to_string())],
            "{number}"
        );
    }
    assert_eq!(
        tokens_of(&matlab, "for i = 1:10"),
        vec![
            (TokenKind::Keyword, "for".to_string()),
            (TokenKind::Identifier, "i".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "10".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&matlab, "a != b"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "!".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "b".to_string()),
        ]
    );
    for line in ["x .* y", "x ./ y", "x .\\ y", "x .^ y"] {
        assert_eq!(
            tokens_of(&matlab, line),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, line[2..4].to_string()),
                (TokenKind::Identifier, "y".to_string()),
            ],
            "{line}"
        );
    }
    assert_eq!(
        tokens_of(&matlab, "@(x) x + 1"),
        vec![
            (TokenKind::Operator, "@".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&matlab, "a = b \\ 2"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "\\".to_string()),
            (TokenKind::Number, "2".to_string()),
        ]
    );
    // `...` continuation: LexMatlab styles the first dot as OPERATOR
    // and the remainder of the line as COMMENT.
    let (tokens, state) = matlab.tokenize_line("x = 1 + ... comment", LexState::default());
    assert_eq!(
        token_texts("x = 1 + ... comment", &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, "+".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Comment, ".. comment".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
    assert_eq!(
        tokens_of(&matlab, "2"),
        vec![(TokenKind::Number, "2".to_string())]
    );
}

#[test]
fn matlab_block_comments_and_scope_keywords() {
    let matlab = lexer("matlab");
    // Block comments require the marker to be the first non-space text
    // with only trailing whitespace, and nest.
    let (tokens, state) = matlab.tokenize_line("%{", LexState::default());
    assert_eq!(
        token_texts("%{", &tokens),
        vec![(TokenKind::Comment, "%{".to_string())]
    );
    assert_eq!(state.matlab_comment_depth, 1);
    let (tokens, state) = matlab.tokenize_line("inside % not marker", state);
    assert_eq!(
        token_texts("inside % not marker", &tokens),
        vec![(TokenKind::Comment, "inside % not marker".to_string())]
    );
    assert_eq!(state.matlab_comment_depth, 1);
    let (tokens, state) = matlab.tokenize_line("%{", state);
    assert_eq!(
        token_texts("%{", &tokens),
        vec![(TokenKind::Comment, "%{".to_string())]
    );
    assert_eq!(state.matlab_comment_depth, 2);
    let (tokens, state) = matlab.tokenize_line("%}", state);
    assert_eq!(
        token_texts("%}", &tokens),
        vec![(TokenKind::Comment, "%}".to_string())]
    );
    assert_eq!(state.matlab_comment_depth, 1);
    let (tokens, state) = matlab.tokenize_line("  %}   ", state);
    assert_eq!(
        token_texts("  %}   ", &tokens),
        vec![(TokenKind::Comment, "  %}".to_string())]
    );
    assert_eq!(state.matlab_comment_depth, 0);
    assert_eq!(
        tokens_of(&matlab, "x = 1"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );

    // A `%{` with trailing text is an ordinary line comment.
    let (tokens, state) = matlab.tokenize_line("%{ not a block", LexState::default());
    assert_eq!(
        token_texts("%{ not a block", &tokens),
        vec![(TokenKind::Comment, "%{ not a block".to_string())]
    );
    assert_eq!(state.matlab_comment_depth, 0);
    let (tokens, state) = matlab.tokenize_line("%}", LexState::default());
    assert_eq!(
        token_texts("%}", &tokens),
        vec![(TokenKind::Comment, "%}".to_string())]
    );
    assert_eq!(state.matlab_comment_depth, 0);

    // Indented block marker: leading spaces stay DEFAULT (not emitted).
    let (tokens, state) = matlab.tokenize_line("  %{  ", LexState::default());
    assert_eq!(
        token_texts("  %{  ", &tokens),
        vec![(TokenKind::Comment, "%{  ".to_string())]
    );
    assert_eq!(state.matlab_comment_depth, 1);

    // `end` inside brackets is NUMBER; bracket depth carries across lines.
    let (tokens, state) = matlab.tokenize_line("a = [", LexState::default());
    assert_eq!(
        token_texts("a = [", &tokens),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Operator, "[".to_string()),
        ]
    );
    assert_eq!(state.matlab_allow_end_op, 1);
    let (tokens, state) = matlab.tokenize_line("1 2 end", state);
    assert_eq!(
        token_texts("1 2 end", &tokens),
        vec![
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Number, "2".to_string()),
            (TokenKind::Number, "end".to_string()),
        ]
    );
    let (tokens, state) = matlab.tokenize_line("]", state);
    assert_eq!(
        token_texts("]", &tokens),
        vec![(TokenKind::Operator, "]".to_string())]
    );
    assert_eq!(state, LexState::default());
    assert_eq!(
        tokens_of(&matlab, "a(end)"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Number, "end".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&matlab, "end"),
        vec![(TokenKind::Keyword, "end".to_string())]
    );

    // classdef member keywords and the `arguments` block are recognised
    // through keyword fold/scope state.
    let (tokens, state) = matlab.tokenize_line("classdef MyClass", LexState::default());
    assert_eq!(
        token_texts("classdef MyClass", &tokens),
        vec![
            (TokenKind::Keyword, "classdef".to_string()),
            (TokenKind::Identifier, "MyClass".to_string()),
        ]
    );
    assert!(state.matlab_in_class_scope);
    assert_eq!(state.matlab_fold_level, 1);
    let (tokens, state) = matlab.tokenize_line("    properties", state);
    assert_eq!(
        token_texts("    properties", &tokens),
        vec![(TokenKind::Keyword, "properties".to_string())]
    );
    assert_eq!(state.matlab_fold_level, 2);
    let (tokens, state) = matlab.tokenize_line("        x", state);
    assert_eq!(
        token_texts("        x", &tokens),
        vec![(TokenKind::Identifier, "x".to_string())]
    );
    let (tokens, state) = matlab.tokenize_line("    end", state);
    assert_eq!(
        token_texts("    end", &tokens),
        vec![(TokenKind::Keyword, "end".to_string())]
    );
    assert_eq!(state.matlab_fold_level, 1);
    let (tokens, state) = matlab.tokenize_line("    methods", state);
    assert_eq!(
        token_texts("    methods", &tokens),
        vec![(TokenKind::Keyword, "methods".to_string())]
    );
    assert_eq!(state.matlab_fold_level, 2);
    let (tokens, state) = matlab.tokenize_line("        function f", state);
    assert_eq!(
        token_texts("        function f", &tokens),
        vec![
            (TokenKind::Keyword, "function".to_string()),
            (TokenKind::Identifier, "f".to_string()),
        ]
    );
    assert_eq!(state.matlab_fold_level, 3);
    // Nested inside a method at fold level > 2, `properties` is an
    // ordinary identifier.
    let (tokens, _) = matlab.tokenize_line("        properties", state);
    assert_eq!(
        token_texts("        properties", &tokens),
        vec![(TokenKind::Identifier, "properties".to_string())]
    );
    assert_eq!(
        tokens_of(&matlab, "properties"),
        vec![(TokenKind::Identifier, "properties".to_string())]
    );
    assert_eq!(
        tokens_of(&matlab, "arguments = 1"),
        vec![
            (TokenKind::Identifier, "arguments".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );

    let (tokens, state) = matlab.tokenize_line("function f(x)", LexState::default());
    assert_eq!(
        token_texts("function f(x)", &tokens),
        vec![
            (TokenKind::Keyword, "function".to_string()),
            (TokenKind::Identifier, "f".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    assert!(state.matlab_expecting_arguments_block);
    assert_eq!(state.matlab_fold_level, 1);
    let (tokens, state) = matlab.tokenize_line("    arguments", state);
    assert_eq!(
        token_texts("    arguments", &tokens),
        vec![(TokenKind::Keyword, "arguments".to_string())]
    );
    assert!(state.matlab_in_arguments_scope);
    assert_eq!(state.matlab_fold_level, 2);
    let (tokens, state) = matlab.tokenize_line("        x double", state);
    assert_eq!(
        token_texts("        x double", &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Identifier, "double".to_string()),
        ]
    );
    let (tokens, state) = matlab.tokenize_line("    end", state);
    assert_eq!(
        token_texts("    end", &tokens),
        vec![(TokenKind::Keyword, "end".to_string())]
    );
    assert!(!state.matlab_in_arguments_scope);
    assert_eq!(state.matlab_fold_level, 1);
    let (tokens, state) = matlab.tokenize_line("end", state);
    assert_eq!(
        token_texts("end", &tokens),
        vec![(TokenKind::Keyword, "end".to_string())]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn matlab_styles_resolve() {
    let table = crate::style::StyleTable::embedded();
    let matlab = table.lexer("matlab").expect("matlab styles");
    for (kind, name, color) in [
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::Command, "COMMAND", 0x8000FF),
        (TokenKind::Number, "NUMBER", 0xFF8000),
        (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
        (TokenKind::String, "STRING", 0x808080),
        (TokenKind::Operator, "OPERATOR", 0x000080),
        (TokenKind::Identifier, "IDENTIFIER", 0x000000),
        (
            TokenKind::DoubleQuoteString,
            "DOUBLE QUOTE STRING",
            0x808080,
        ),
    ] {
        let resolved = matlab
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
    assert_eq!(
        lexer_kind(Language::from_name("matlab")),
        Some(LexerKind::Matlab)
    );
}

#[test]
fn matlab_state_resets_for_embedded_markup() {
    let mut state = LexState {
        matlab_comment_depth: 3,
        matlab_allow_end_op: 2,
        matlab_fold_level: 4,
        matlab_expecting_arguments_block: true,
        matlab_in_arguments_scope: true,
        matlab_in_class_scope: true,
        matlab_octave_string_continued: true,
        ..LexState::default()
    };
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
}

#[test]
fn matlab_octave_comments_commands_and_blocks() {
    let matlab = lexer("matlab");
    let mut octave = lexer("matlab");
    octave.matlab_octave = true;

    // `#` starts line comments only in Octave.
    assert_eq!(
        tokens_of(&octave, "# note"),
        vec![(TokenKind::Comment, "# note".to_string())]
    );
    assert_eq!(
        tokens_of(&octave, "x = 1 # note"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Comment, "# note".to_string()),
        ]
    );
    assert!(
        !tokens_of(&matlab, "# note")
            .iter()
            .any(|(kind, _)| *kind == TokenKind::Comment)
    );

    // Octave block comments accept `#{` / `#}` as well as `%{` / `%}`;
    // upstream checks the comment character independently on each marker,
    // so mixed markers are valid too.
    let (tokens, state) = octave.tokenize_line("#{", LexState::default());
    assert_eq!(
        token_texts("#{", &tokens),
        vec![(TokenKind::Comment, "#{".to_string())]
    );
    assert_eq!(state.matlab_comment_depth, 1);
    let (tokens, state) = octave.tokenize_line("  #}   ", state);
    assert_eq!(
        token_texts("  #}   ", &tokens),
        vec![(TokenKind::Comment, "  #}".to_string())]
    );
    assert_eq!(state.matlab_comment_depth, 0);
    let (_, state) = octave.tokenize_line("#{ not a block", LexState::default());
    assert_eq!(state.matlab_comment_depth, 0);
    let (tokens, state) = octave.tokenize_line("x = #{", LexState::default());
    assert_eq!(
        token_texts("x = #{", &tokens),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Comment, "#{".to_string()),
        ]
    );
    assert_eq!(state.matlab_comment_depth, 0);
    let (_, state) = octave.tokenize_line("%{", LexState::default());
    assert_eq!(state.matlab_comment_depth, 1);
    let (_, state) = octave.tokenize_line("#}", state);
    assert_eq!(state.matlab_comment_depth, 0);
    let (_, state) = matlab.tokenize_line("#{", LexState::default());
    assert_eq!(state.matlab_comment_depth, 0);

    // `!` is an operator in Octave, not a command prefix.
    assert_eq!(
        tokens_of(&octave, "!x"),
        vec![
            (TokenKind::Operator, "!".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&octave, "!rmdir old"),
        vec![
            (TokenKind::Operator, "!".to_string()),
            (TokenKind::Identifier, "rmdir".to_string()),
            (TokenKind::Identifier, "old".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&octave, "a != b"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "!".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "b".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&matlab, "!ls"),
        vec![(TokenKind::Command, "!ls".to_string())]
    );
}

#[test]
fn matlab_octave_strings_and_arguments_scope() {
    let matlab = lexer("matlab");
    let mut octave = lexer("matlab");
    octave.matlab_octave = true;

    // Octave backslash escapes the quote in double-quoted strings.
    let line = r#"i = "\" "; % " %"#;
    assert_eq!(
        tokens_of(&octave, line),
        vec![
            (TokenKind::Identifier, "i".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::DoubleQuoteString, r#""\" ""#.to_string()),
            (TokenKind::Operator, ";".to_string()),
            (TokenKind::Comment, r#"% " %"#.to_string()),
        ]
    );
    // Default MATLAB mode keeps closing at the first quote.
    assert_eq!(
        tokens_of(&matlab, line),
        vec![
            (TokenKind::Identifier, "i".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::DoubleQuoteString, r#""\""#.to_string()),
            (TokenKind::DoubleQuoteString, r#""; % ""#.to_string()),
            (TokenKind::Comment, "%".to_string()),
        ]
    );

    // A trailing unescaped backslash continues the Octave string on the
    // next line.
    let first = r#"b = "multi\"#;
    let (tokens, state) = octave.tokenize_line(first, LexState::default());
    assert_eq!(
        token_texts(first, &tokens),
        vec![
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::DoubleQuoteString, r#""multi\"#.to_string()),
        ]
    );
    assert!(state.matlab_octave_string_continued);
    let (tokens, state) = octave.tokenize_line("line\"; x", state);
    assert_eq!(
        token_texts("line\"; x", &tokens),
        vec![
            (TokenKind::DoubleQuoteString, "line\"".to_string()),
            (TokenKind::Operator, ";".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    assert!(!state.matlab_octave_string_continued);

    // Two backslashes escape each other, so the string ends at EOL.
    let escaped_slash = r#"c = "a\\"#;
    let (tokens, state) = octave.tokenize_line(escaped_slash, LexState::default());
    assert_eq!(
        token_texts(escaped_slash, &tokens),
        vec![
            (TokenKind::Identifier, "c".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::DoubleQuoteString, r#""a\\"#.to_string()),
        ]
    );
    assert!(!state.matlab_octave_string_continued);

    // No escape: an unterminated string ends at line end and does not
    // carry over.
    let (tokens, state) = octave.tokenize_line(r#"c = "multi"#, LexState::default());
    assert_eq!(
        token_texts(r#"c = "multi"#, &tokens),
        vec![
            (TokenKind::Identifier, "c".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::DoubleQuoteString, r#""multi"#.to_string()),
        ]
    );
    assert!(!state.matlab_octave_string_continued);
    let (tokens, _) = octave.tokenize_line("line\"", state);
    assert_eq!(
        token_texts("line\"", &tokens),
        vec![
            (TokenKind::Identifier, "line".to_string()),
            (TokenKind::DoubleQuoteString, "\"".to_string()),
        ]
    );

    // A blank line breaks a continued string.
    let (_, state) = octave.tokenize_line(r#"x = "\"#, LexState::default());
    assert!(state.matlab_octave_string_continued);
    let (tokens, state) = octave.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert!(!state.matlab_octave_string_continued);

    // Default MATLAB ignores a stale Octave continuation state.
    let stale = LexState {
        matlab_octave_string_continued: true,
        ..LexState::default()
    };
    let (tokens, state) = matlab.tokenize_line("line\"", stale);
    assert_eq!(
        token_texts("line\"", &tokens),
        vec![
            (TokenKind::Identifier, "line".to_string()),
            (TokenKind::DoubleQuoteString, "\"".to_string()),
        ]
    );
    assert!(!state.matlab_octave_string_continued);

    // Octave disables the `arguments` block waiting state; `arguments`
    // is an ordinary identifier unless it is in the keyword list.
    let (_, state) = octave.tokenize_line("function f(x)", LexState::default());
    assert!(!state.matlab_expecting_arguments_block);
    assert_eq!(state.matlab_fold_level, 1);
    let (tokens, state) = octave.tokenize_line("    arguments", state);
    assert_eq!(
        token_texts("    arguments", &tokens),
        vec![(TokenKind::Identifier, "arguments".to_string())]
    );
    assert!(!state.matlab_in_arguments_scope);
    assert_eq!(state.matlab_fold_level, 1);

    let incoming = LexState {
        matlab_expecting_arguments_block: true,
        matlab_in_arguments_scope: true,
        ..LexState::default()
    };
    let (tokens, state) = octave.tokenize_line("arguments", incoming);
    assert_eq!(
        token_texts("arguments", &tokens),
        vec![(TokenKind::Identifier, "arguments".to_string())]
    );
    assert!(!state.matlab_expecting_arguments_block);
    assert!(!state.matlab_in_arguments_scope);

    // Class scope handling is unchanged in Octave mode.
    let (_, state) = octave.tokenize_line("classdef C", LexState::default());
    assert!(state.matlab_in_class_scope);
    let (tokens, _) = octave.tokenize_line("    properties", state);
    assert_eq!(
        token_texts("    properties", &tokens),
        vec![(TokenKind::Keyword, "properties".to_string())]
    );
}
