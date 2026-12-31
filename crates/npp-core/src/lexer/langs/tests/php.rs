use super::*;

#[test]
fn php_heredoc() {
    let lexer = lexer("php");
    let (_, state) = lexer.tokenize_line("<?php $s = <<<EOT", LexState::default());
    assert_eq!(state.embedded, Embedded::Php);
    assert!(state.heredoc.is_active(), "php heredoc should be active");
    let (tokens, state) = lexer.tokenize_line("  hello $name", state);
    assert_eq!(tokens[0].kind, TokenKind::String);
    let (_, state) = lexer.tokenize_line("EOT;", state);
    assert!(!state.heredoc.is_active(), "terminator with ; ends it");
}

#[test]
fn php_string_variable_interpolation() {
    let php = Lexer::for_php_code().expect("php code lexer");
    let kinds = tokens_of(&php, r#"echo "hello $name!";"#);
    assert!(
        kinds.contains(&(TokenKind::String, "\"hello ".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::StringVariable, "$name".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::String, "!\"".into())),
        "{kinds:?}"
    );

    // Identifier continuation characters and `$$var` are part of the
    // interpolated variable token.
    let kinds = tokens_of(&php, r#"echo "$name_suffix $$var";"#);
    assert!(
        kinds.contains(&(TokenKind::StringVariable, "$name_suffix".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::StringVariable, "$$var".into())),
        "{kinds:?}"
    );

    // A string without interpolation stays a single String token, and
    // single-quoted strings never interpolate.
    let kinds = tokens_of(&php, r#"$s = "plain $ text";"#);
    let strings: Vec<_> = kinds
        .iter()
        .filter(|(kind, _)| *kind == TokenKind::String)
        .collect();
    assert_eq!(strings.len(), 1, "{kinds:?}");
    assert_eq!(strings[0].1, "\"plain $ text\"");
    let kinds = tokens_of(&php, r#"$s = 'hi $name';"#);
    assert!(
        !kinds
            .iter()
            .any(|(kind, _)| *kind == TokenKind::StringVariable),
        "{kinds:?}"
    );

    // Escaped `\$` and `\{` do not start interpolation.
    let kinds = tokens_of(&php, r#"echo "\$name \{";"#);
    assert_eq!(
        kinds,
        vec![
            (TokenKind::Keyword, "echo".into()),
            (TokenKind::String, "\"\\$name \\{\"".into()),
            (TokenKind::Operator, ";".into()),
        ],
        "{kinds:?}"
    );
    let kinds = tokens_of(&php, r#"echo "\{$obj->name}";"#);
    assert!(
        !kinds
            .iter()
            .any(|(kind, _)| *kind == TokenKind::ComplexVariable),
        "{kinds:?}"
    );
    // Escaping only the `{` suppresses the complex interpolation; the
    // following `$obj->name` is still simple interpolated shorthand.
    assert!(
        kinds.contains(&(TokenKind::StringVariable, "$obj->name".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&php, r#"echo "\\{$name}";"#);
    assert!(
        kinds.contains(&(TokenKind::ComplexVariable, "{$name}".into())),
        "{kinds:?}"
    );

    // Complex interpolation `{$expr}` and `${name}`.
    let kinds = tokens_of(&php, r#"echo "{$obj->name} ${name} ${$var}";"#);
    for name in ["{$obj->name}", "${name}", "${$var}"] {
        assert!(
            kinds.contains(&(TokenKind::ComplexVariable, name.into())),
            "{name}: {kinds:?}"
        );
    }
    let kinds = tokens_of(&php, r#"echo "{$arr['key']}";"#);
    assert!(
        kinds.contains(&(TokenKind::ComplexVariable, "{$arr['key']}".into())),
        "{kinds:?}"
    );

    // Simple interpolation shorthand: array access and property access are
    // part of the StringVariable token.
    let kinds = tokens_of(&php, r#"echo "$arr[0] $obj->prop $arr['key']->name";"#);
    for name in ["$arr[0]", "$obj->prop", "$arr['key']->name"] {
        assert!(
            kinds.contains(&(TokenKind::StringVariable, name.into())),
            "{name}: {kinds:?}"
        );
    }
    // Incomplete shorthand does not swallow the closing quote.
    let kinds = tokens_of(&php, r#"echo "$arr[0";"#);
    assert!(
        kinds.contains(&(TokenKind::StringVariable, "$arr".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::String, "[0\"".into())),
        "{kinds:?}"
    );
    for (line, literal) in [
        (r#"echo "$obj->";"#, "->\""),
        (r#"echo "$obj-> prop";"#, "-> prop\""),
    ] {
        let kinds = tokens_of(&php, line);
        assert!(
            kinds.contains(&(TokenKind::StringVariable, "$obj".into())),
            "{line}: {kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::String, literal.into())),
            "{line}: {kinds:?}"
        );
    }

    // Complex interpolation may span multiple lines inside a string.
    let first = r#"$s = "x {$obj"#;
    let (tokens, state) = php.tokenize_line(first, LexState::default());
    let texts = token_texts(first, &tokens);
    assert!(
        texts.contains(&(TokenKind::ComplexVariable, "{$obj".into())),
        "{texts:?}"
    );
    assert_eq!(state.in_string, Some('"'));
    assert!(state.php_complex_depth > 0);
    let second = r#"->method('a')} y";"#;
    let (tokens, state) = php.tokenize_line(second, state);
    let texts = token_texts(second, &tokens);
    assert!(
        texts.contains(&(TokenKind::ComplexVariable, "->method('a')}".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::String, " y\"".into())),
        "{texts:?}"
    );
    assert_eq!(state.in_string, None);
    assert_eq!(state.php_complex_depth, 0);

    // `${...}` complex interpolation also carries across lines.
    let first = r#"$s = "x ${name"#;
    let (tokens, state) = php.tokenize_line(first, LexState::default());
    let texts = token_texts(first, &tokens);
    assert!(
        texts.contains(&(TokenKind::ComplexVariable, "${name".into())),
        "{texts:?}"
    );
    assert!(state.php_complex_depth > 0);
    let second = r#"} y";"#;
    let (tokens, state) = php.tokenize_line(second, state);
    let texts = token_texts(second, &tokens);
    assert!(
        texts.contains(&(TokenKind::ComplexVariable, "}".into())),
        "{texts:?}"
    );
    assert_eq!(state.in_string, None);
    assert_eq!(state.php_complex_depth, 0);

    // Quoted strings inside complex interpolation may span lines.
    let first = r#"$s = "x {$arr['a"#;
    let (tokens, state) = php.tokenize_line(first, LexState::default());
    let texts = token_texts(first, &tokens);
    assert!(
        texts.contains(&(TokenKind::ComplexVariable, "{$arr['a".into())),
        "{texts:?}"
    );
    assert_eq!(state.php_complex_quote, Some('\''));
    let second = r#"} b']} tail";"#;
    let (tokens, state) = php.tokenize_line(second, state);
    let texts = token_texts(second, &tokens);
    assert!(
        texts.contains(&(TokenKind::ComplexVariable, "} b']}".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::String, " tail\"".into())),
        "{texts:?}"
    );
    assert_eq!(state.php_complex_depth, 0);
    assert_eq!(state.php_complex_quote, None);
    assert_eq!(state.in_string, None);

    // Multi-line double-quoted strings keep interpolating per line.
    let first = r#"$s = "hello $name"#;
    let (tokens, state) = php.tokenize_line(first, LexState::default());
    let texts = token_texts(first, &tokens);
    assert!(
        texts.contains(&(TokenKind::String, "\"hello ".into())),
        "{texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|(kind, text)| *kind == TokenKind::StringVariable && text == "$name"),
        "{texts:?}"
    );
    assert_eq!(state.in_string, Some('"'));
    let continuation = "and {$obj->x} tail\"";
    let (tokens, state) = php.tokenize_line(continuation, state);
    let texts = token_texts(continuation, &tokens);
    assert!(
        texts
            .iter()
            .any(|(kind, text)| *kind == TokenKind::ComplexVariable && text == "{$obj->x}"),
        "{texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|(kind, text)| *kind == TokenKind::String && text == " tail\""),
        "{texts:?}"
    );
    assert_eq!(state.in_string, None);

    // Closing quote at column 0 of a continuation line.
    let (_, state) = php.tokenize_line(r#"$s = "open"#, LexState::default());
    assert_eq!(state.in_string, Some('"'));
    let close_line = r#""; $x = 1;"#;
    let (tokens, state) = php.tokenize_line(close_line, state);
    let texts = token_texts(close_line, &tokens);
    assert_eq!(state.in_string, None);
    assert!(
        texts
            .iter()
            .any(|(kind, text)| *kind == TokenKind::String && text == "\""),
        "{texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|(kind, text)| *kind == TokenKind::Variable && text == "$x"),
        "{texts:?}"
    );
}

#[test]
fn php_heredoc_interpolation_and_nowdoc() {
    let php = Lexer::for_php_code().expect("php code lexer");
    let (tokens, state) = php.tokenize_line("$s = <<<EOT", LexState::default());
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::Operator),
        "{tokens:?}"
    );
    assert!(state.heredoc.is_active());
    assert!(state.heredoc.interpolates());
    let body = "  hello $name and {$obj->x}!";
    let (tokens, state) = php.tokenize_line(body, state);
    let texts = token_texts(body, &tokens);
    assert_eq!(
        texts,
        vec![
            (TokenKind::String, "  hello ".into()),
            (TokenKind::StringVariable, "$name".into()),
            (TokenKind::String, " and ".into()),
            (TokenKind::ComplexVariable, "{$obj->x}".into()),
            (TokenKind::String, "!".into()),
        ],
        "{texts:?}"
    );
    // Indented terminator followed by more code on the same line.
    let end_line = "  EOT; $after = 1;";
    let (tokens, state) = php.tokenize_line(end_line, state);
    assert!(!state.heredoc.is_active());
    let texts = token_texts(end_line, &tokens);
    assert!(
        texts.contains(&(TokenKind::String, "  EOT".into())),
        "{texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|(kind, text)| *kind == TokenKind::Variable && text == "$after"),
        "{texts:?}"
    );

    // Double-quoted heredoc interpolates just like an unquoted one.
    let (_, state) = php.tokenize_line("$s = <<<\"EOT\"", LexState::default());
    assert!(state.heredoc.is_active());
    assert!(state.heredoc.interpolates());
    let body = "hi $name";
    let (tokens, _) = php.tokenize_line(body, state);
    let texts = token_texts(body, &tokens);
    assert!(
        texts.contains(&(TokenKind::StringVariable, "$name".into())),
        "{texts:?}"
    );

    // Complex interpolation may span heredoc body lines.
    let (_, mut state) = php.tokenize_line("$s = <<<EOT", LexState::default());
    let body = "{$obj";
    let (tokens, next) = php.tokenize_line(body, state);
    let texts = token_texts(body, &tokens);
    assert!(
        texts.contains(&(TokenKind::ComplexVariable, "{$obj".into())),
        "{texts:?}"
    );
    assert!(next.php_complex_depth > 0);
    state = next;
    let body = "->prop} tail";
    let (tokens, state_after) = php.tokenize_line(body, state);
    let texts = token_texts(body, &tokens);
    assert!(
        texts.contains(&(TokenKind::ComplexVariable, "->prop}".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::String, " tail".into())),
        "{texts:?}"
    );
    assert_eq!(state_after.php_complex_depth, 0);
    assert!(state_after.heredoc.is_active());
    let (_, state) = php.tokenize_line("EOT;", state_after);
    assert!(!state.heredoc.is_active());

    // Nowdoc (`<<<'EOT'`) is not interpolated.
    let (_, state) = php.tokenize_line("$s = <<<'EOT'", LexState::default());
    assert!(state.heredoc.is_active());
    assert!(!state.heredoc.interpolates());
    let body = "hi $name {$obj->x}";
    let (tokens, state) = php.tokenize_line(body, state);
    let texts = token_texts(body, &tokens);
    assert_eq!(texts, vec![(TokenKind::String, body.into())], "{texts:?}");
    let (_, state) = php.tokenize_line("EOT;", state);
    assert!(!state.heredoc.is_active());
}

#[test]
fn php_interpolation_in_embedded_and_standalone_php() {
    let html = lexer("html");
    let line = r#"<p><?php echo "hi $name {$obj->x}"; ?></p>"#;
    let (tokens, state) = html.tokenize_line(line, LexState::default());
    assert_eq!(state.embedded, Embedded::None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::StringVariable && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::ComplexVariable && t.embedded == Embedded::Php),
        "{tokens:?}"
    );

    // Multi-line complex interpolation in embedded PHP, followed by `?>`
    // and HTML recovery.
    let first = r#"<p><?php echo "x {$obj"#;
    let (_, state) = html.tokenize_line(first, LexState::default());
    assert_eq!(state.embedded, Embedded::Php);
    assert_eq!(state.in_string, Some('"'));
    assert!(state.php_complex_depth > 0);
    let second = r#"->method('a')} y"; ?></p>"#;
    let (tokens, state) = html.tokenize_line(second, state);
    assert_eq!(state.embedded, Embedded::None);
    assert_eq!(state.in_string, None);
    assert_eq!(state.php_complex_depth, 0);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::ComplexVariable && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::QuestionMark && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
        "{tokens:?}"
    );

    // A `?>` inside a quoted string within a multi-line complex
    // interpolation does not terminate PHP.
    let first = r#"<p><?php echo "{$arr["a?>"#;
    let (_, state) = html.tokenize_line(first, LexState::default());
    assert_eq!(state.embedded, Embedded::Php);
    assert_eq!(state.php_complex_quote, Some('"'));
    let second = r#"b"]} tail"; ?></p>"#;
    let (tokens, state) = html.tokenize_line(second, state);
    assert_eq!(state.embedded, Embedded::None);
    assert_eq!(state.php_complex_depth, 0);
    assert_eq!(state.php_complex_quote, None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::ComplexVariable && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::QuestionMark && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
        "{tokens:?}"
    );

    // Unclosed complex interpolation in a heredoc does not prevent the
    // terminator line's `?>` from closing the PHP block.
    let (_, state) = html.tokenize_line("<?php $h = <<<EOT", LexState::default());
    assert!(state.heredoc.is_active());
    let (_, state) = html.tokenize_line("{$obj", state);
    assert!(state.heredoc.is_active());
    assert!(state.php_complex_depth > 0);
    let (tokens, state) = html.tokenize_line("EOT; ?></p>", state);
    assert!(!state.heredoc.is_active());
    assert_eq!(state.embedded, Embedded::None);
    assert_eq!(state.php_complex_depth, 0);
    assert_eq!(state.php_complex_quote, None);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::QuestionMark
            && t.embedded == Embedded::Php
            && t.start == 5
            && t.end == 7),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
        "{tokens:?}"
    );

    let php = lexer("php");
    let line = r#"<?php echo "hi $name"; ?>"#;
    let (tokens, state) = php.tokenize_line(line, LexState::default());
    assert_eq!(state.embedded, Embedded::None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::StringVariable && t.embedded == Embedded::Php),
        "{tokens:?}"
    );

    // Interpolating heredoc inside embedded PHP.
    let (_, state) = html.tokenize_line("<?php $h = <<<EOT", LexState::default());
    assert!(state.heredoc.is_active());
    let body = "hello $name";
    let (tokens, state) = html.tokenize_line(body, state);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::StringVariable && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    let (_, state) = html.tokenize_line("EOT;", state);
    assert!(!state.heredoc.is_active());
}
