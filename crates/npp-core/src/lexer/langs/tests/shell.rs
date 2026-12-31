use super::*;

#[test]
fn shell_heredoc_styles_delimiter_and_body() {
    let lexer = lexer("bash");
    let (tokens, state) = lexer.tokenize_line("cat <<EOF", LexState::default());
    let texts = token_texts("cat <<EOF", &tokens);
    assert!(
        texts.contains(&(TokenKind::HereDelim, "<<EOF".into())),
        "{texts:?}"
    );
    assert!(state.heredoc.is_active(), "heredoc should be active");
    let body = "hello $world";
    let (tokens, state) = lexer.tokenize_line(body, state);
    assert_eq!(
        token_texts(body, &tokens),
        vec![
            (TokenKind::HereQ, "hello ".into()),
            (TokenKind::Scalar, "$world".into())
        ]
    );
    assert!(state.heredoc.is_active());
    let (tokens, state) = lexer.tokenize_line("EOF", state);
    assert_eq!(tokens[0].kind, TokenKind::HereDelim);
    assert!(!state.heredoc.is_active(), "terminator ends the heredoc");
}

#[test]
fn shell_heredoc_delimiters_use_here_delim() {
    let lexer = lexer("bash");
    for (line, expected, interpolates) in [
        ("cat <<EOF", "<<EOF", true),
        ("cat <<-EOF", "<<-EOF", true),
        ("cat <<'EOF'", "<<'EOF'", false),
        ("cat <<\"EOF\"", "<<\"EOF\"", false),
        ("cat <<\\EOF", "<<\\EOF", false),
        ("cat << EOF", "<< EOF", true),
    ] {
        let (tokens, state) = lexer.tokenize_line(line, LexState::default());
        let texts = token_texts(line, &tokens);
        assert!(
            texts.contains(&(TokenKind::HereDelim, expected.into())),
            "{line}: {texts:?}"
        );
        assert!(state.heredoc.is_active(), "{line}");
        // Bash heredoc bodies stay HERE Q; unquoted delimiters also split
        // shell expansions, quoted/escaped delimiters do not.
        let body = "hello $world";
        let (tokens, state) = lexer.tokenize_line(body, state);
        let expected_body = if interpolates {
            vec![
                (TokenKind::HereQ, "hello ".into()),
                (TokenKind::Scalar, "$world".into()),
            ]
        } else {
            vec![(TokenKind::HereQ, "hello $world".into())]
        };
        assert_eq!(token_texts(body, &tokens), expected_body, "{line}");
        let (tokens, state) = lexer.tokenize_line("EOF", state);
        assert_eq!(tokens[0].kind, TokenKind::HereDelim, "{line}");
        assert!(!state.heredoc.is_active(), "{line}");
    }
}

#[test]
fn bash_double_quoted_string_interpolation() {
    let bash = lexer("bash");

    // All shell expansion forms inside a double-quoted string are split
    // out of the surrounding String tokens.
    let line = r#""hello $name ${foo:-bar} $1 $? $@ $* $# $$ $! $- $_ $(date) `date`""#;
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert_eq!(state, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::String, "\"hello ".into()),
            (TokenKind::Scalar, "$name".into()),
            (TokenKind::String, " ".into()),
            (TokenKind::Param, "${foo:-bar}".into()),
            (TokenKind::String, " ".into()),
            (TokenKind::Scalar, "$1".into()),
            (TokenKind::String, " ".into()),
            (TokenKind::Scalar, "$?".into()),
            (TokenKind::String, " ".into()),
            (TokenKind::Scalar, "$@".into()),
            (TokenKind::String, " ".into()),
            (TokenKind::Scalar, "$*".into()),
            (TokenKind::String, " ".into()),
            (TokenKind::Scalar, "$#".into()),
            (TokenKind::String, " ".into()),
            (TokenKind::Scalar, "$$".into()),
            (TokenKind::String, " ".into()),
            (TokenKind::Scalar, "$!".into()),
            (TokenKind::String, " ".into()),
            (TokenKind::Scalar, "$-".into()),
            (TokenKind::String, " ".into()),
            (TokenKind::Scalar, "$_".into()),
            (TokenKind::String, " ".into()),
            (TokenKind::Backtick, "$(date)".into()),
            (TokenKind::String, " ".into()),
            (TokenKind::Backtick, "`date`".into()),
            (TokenKind::String, "\"".into()),
        ]
    );

    // Escaped quotes, dollar signs, command substitutions, and escaped
    // backticks stay literal; `\\` before `$var` leaves it expandable.
    let line = r#""a \"b\" \$var \${x} \$(date) \`date\` \\$var""#;
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert_eq!(state, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (
                TokenKind::String,
                r#""a \"b\" \$var \${x} \$(date) \`date\` \\"#.into()
            ),
            (TokenKind::Scalar, "$var".into()),
            (TokenKind::String, "\"".into()),
        ]
    );

    // Single-quoted and ANSI-C `$'...'` strings never interpolate.
    for line in [
        r#"'$var ${x} $(date) `date`'"#,
        r#"$'$var ${x} $(date) `date`'"#,
    ] {
        let kinds = tokens_of(&bash, line);
        assert!(
            !kinds.iter().any(|(kind, _)| matches!(
                kind,
                TokenKind::Scalar | TokenKind::Param | TokenKind::Backtick
            )),
            "{line}: {kinds:?}"
        );
        assert!(
            kinds.iter().any(|(kind, _)| *kind == TokenKind::String),
            "{line}: {kinds:?}"
        );
    }
}

#[test]
fn bash_multiline_string_and_heredoc_interpolation() {
    let bash = lexer("bash");

    // A double-quoted string that continues onto the next line keeps its
    // interpolations on both lines.
    let line1 = r#"echo "hello $name"#;
    let (tokens, state) = bash.tokenize_line(line1, LexState::default());
    assert_eq!(state.in_string, Some('"'));
    assert!(state.bash_expansion.is_empty());
    let texts = token_texts(line1, &tokens);
    assert!(
        texts.contains(&(TokenKind::String, "\"hello ".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::Scalar, "$name".into())),
        "{texts:?}"
    );
    let line2 = r#"and ${x} $(date)" tail"#;
    let (tokens, state) = bash.tokenize_line(line2, state);
    assert_eq!(state, LexState::default());
    let texts = token_texts(line2, &tokens);
    assert_eq!(texts[0], (TokenKind::String, "and ".into()));
    assert!(
        texts.contains(&(TokenKind::Param, "${x}".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::Backtick, "$(date)".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::String, "\"".into())),
        "{texts:?}"
    );

    // An expansion opened inside a string can span lines and return to
    // string tokenization on the closing line.
    let line1 = r#"echo "a $(echo"#;
    let (_, state) = bash.tokenize_line(line1, LexState::default());
    assert_eq!(state.in_string, Some('"'));
    assert!(!state.bash_expansion.is_empty());
    let line2 = r#"b) c $x" end"#;
    let (tokens, state) = bash.tokenize_line(line2, state);
    assert_eq!(state, LexState::default());
    let texts = token_texts(line2, &tokens);
    assert_eq!(texts[0], (TokenKind::Backtick, "b)".into()));
    assert!(
        texts.contains(&(TokenKind::String, " c ".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::Scalar, "$x".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::String, "\"".into())),
        "{texts:?}"
    );

    // A backtick substitution opened inside a string also spans lines.
    let line1 = r#"echo "a `date"#;
    let (tokens, state) = bash.tokenize_line(line1, LexState::default());
    assert_eq!(state.in_string, Some('"'));
    let texts = token_texts(line1, &tokens);
    assert!(
        texts.contains(&(TokenKind::String, "\"a ".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::Backtick, "`date".into())),
        "{texts:?}"
    );
    let line2 = r#"+%H` b $x" tail"#;
    let (tokens, state) = bash.tokenize_line(line2, state);
    assert_eq!(state.in_string, None);
    let texts = token_texts(line2, &tokens);
    assert_eq!(texts[0], (TokenKind::Backtick, "+%H`".into()));
    assert!(
        texts.contains(&(TokenKind::String, " b ".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::Scalar, "$x".into())),
        "{texts:?}"
    );

    // Interpolating heredoc bodies split expansions, keep escapes, and
    // carry unclosed expansions across lines.
    let (_, state) = bash.tokenize_line("cat <<EOF", LexState::default());
    assert!(state.heredoc.is_active());
    let body = r#"hello $name ${foo:-bar} $1 $(date) `date`"#;
    let (tokens, state) = bash.tokenize_line(body, state);
    assert!(state.heredoc.is_active());
    assert_eq!(
        token_texts(body, &tokens),
        vec![
            (TokenKind::HereQ, "hello ".into()),
            (TokenKind::Scalar, "$name".into()),
            (TokenKind::HereQ, " ".into()),
            (TokenKind::Param, "${foo:-bar}".into()),
            (TokenKind::HereQ, " ".into()),
            (TokenKind::Scalar, "$1".into()),
            (TokenKind::HereQ, " ".into()),
            (TokenKind::Backtick, "$(date)".into()),
            (TokenKind::HereQ, " ".into()),
            (TokenKind::Backtick, "`date`".into()),
        ]
    );
    let (_, state) = bash.tokenize_line("EOF", state);
    assert!(!state.heredoc.is_active());
    assert_eq!(state, LexState::default());

    let (_, state) = bash.tokenize_line("cat <<-EOF", LexState::default());
    let escaped = "val \\$x \\\\$y $z";
    let (tokens, state) = bash.tokenize_line(escaped, state);
    assert_eq!(
        token_texts(escaped, &tokens),
        vec![
            (TokenKind::HereQ, "val \\$x \\\\".into()),
            (TokenKind::Scalar, "$y".into()),
            (TokenKind::HereQ, " ".into()),
            (TokenKind::Scalar, "$z".into()),
        ]
    );
    let line1 = r#"start ${foo"#;
    let (tokens, state) = bash.tokenize_line(line1, state);
    assert_eq!(
        token_texts(line1, &tokens),
        vec![
            (TokenKind::HereQ, "start ".into()),
            (TokenKind::Param, "${foo".into()),
        ]
    );
    assert!(!state.bash_expansion.is_empty());
    let line2 = r#"bar} end $x"#;
    let (tokens, state) = bash.tokenize_line(line2, state);
    assert_eq!(
        token_texts(line2, &tokens),
        vec![
            (TokenKind::Param, "bar}".into()),
            (TokenKind::HereQ, " end ".into()),
            (TokenKind::Scalar, "$x".into()),
        ]
    );
    assert!(state.bash_expansion.is_empty());
    let (_, state) = bash.tokenize_line("EOF", state);
    assert!(!state.heredoc.is_active());
    assert_eq!(state, LexState::default());
}

#[test]
fn shell_here_string_is_not_a_heredoc() {
    let lexer = lexer("bash");
    let (tokens, state) = lexer.tokenize_line("cat <<<EOF", LexState::default());
    assert!(!state.heredoc.is_active(), "{tokens:?}");
    let texts = token_texts("cat <<<EOF", &tokens);
    assert!(
        texts.contains(&(TokenKind::Operator, "<<<".into())),
        "{texts:?}"
    );
}

#[test]
fn shell_heredoc_handles_long_terminator() {
    let lexer = lexer("bash");
    let term = "VERY_LONG_HEREDOC_TERMINATOR_1234567890";
    let (_, state) = lexer.tokenize_line(&format!("cat <<{term}"), LexState::default());
    assert!(state.heredoc.is_active());
    let (_, state) = lexer.tokenize_line("body", state);
    assert!(state.heredoc.is_active());
    let (_, state) = lexer.tokenize_line(term, state);
    assert!(!state.heredoc.is_active());
}

#[test]
fn shell_heredoc_dash_strips_tabs() {
    let lexer = lexer("bash");
    let (_, state) = lexer.tokenize_line("cat <<-'EOF'", LexState::default());
    assert!(state.heredoc.is_active());
    let (_, state) = lexer.tokenize_line("body", state);
    assert!(state.heredoc.is_active());
    let (_, state) = lexer.tokenize_line("\tEOF", state);
    assert!(!state.heredoc.is_active());
}

#[test]
fn bash_multiple_heredocs_process_in_opener_order() {
    let bash = lexer("bash");
    let line = "cat <<A <<B";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    let texts = token_texts(line, &tokens);
    assert!(
        texts.contains(&(TokenKind::HereDelim, "<<A".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::HereDelim, "<<B".into())),
        "{texts:?}"
    );
    assert!(state.heredoc.is_active());
    assert!(!state.bash_heredoc_queue.is_empty());

    // `B` is still body text while `A` is the active terminator.
    let (tokens, state) = bash.tokenize_line("B", state);
    assert_eq!(
        token_texts("B", &tokens),
        vec![(TokenKind::HereQ, "B".into())]
    );
    assert!(state.heredoc.is_active());
    assert!(!state.bash_heredoc_queue.is_empty());

    // Finishing `A` promotes `B` to the active heredoc.
    let (tokens, state) = bash.tokenize_line("A", state);
    assert_eq!(
        token_texts("A", &tokens),
        vec![(TokenKind::HereDelim, "A".into())]
    );
    assert!(state.heredoc.is_active());
    assert!(state.bash_heredoc_queue.is_empty());

    let (tokens, state) = bash.tokenize_line("body b", state);
    assert_eq!(
        token_texts("body b", &tokens),
        vec![(TokenKind::HereQ, "body b".into())]
    );
    assert!(state.heredoc.is_active());

    let (tokens, state) = bash.tokenize_line("B", state);
    assert_eq!(
        token_texts("B", &tokens),
        vec![(TokenKind::HereDelim, "B".into())]
    );
    assert!(!state.heredoc.is_active());
    assert!(state.bash_heredoc_queue.is_empty());
    assert_eq!(state, LexState::default());
}

#[test]
fn bash_multiple_heredocs_support_dash_quotes_and_whitespace() {
    let bash = lexer("bash");
    let line = "cat <<-A << 'B' <<\"C D\"";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    let texts = token_texts(line, &tokens);
    for expected in ["<<-A", "<< 'B'", "<<\"C D\""] {
        assert!(
            texts.contains(&(TokenKind::HereDelim, expected.into())),
            "{expected}: {texts:?}"
        );
    }
    assert!(state.heredoc.is_active());

    let (tokens, state) = bash.tokenize_line("a body", state);
    assert_eq!(
        token_texts("a body", &tokens),
        vec![(TokenKind::HereQ, "a body".into())]
    );
    let (tokens, state) = bash.tokenize_line("\tA", state);
    assert_eq!(
        token_texts("\tA", &tokens),
        vec![(TokenKind::HereDelim, "\tA".into())]
    );
    assert!(state.heredoc.is_active());

    let (tokens, state) = bash.tokenize_line("b body", state);
    assert_eq!(
        token_texts("b body", &tokens),
        vec![(TokenKind::HereQ, "b body".into())]
    );
    let (tokens, state) = bash.tokenize_line("B", state);
    assert_eq!(
        token_texts("B", &tokens),
        vec![(TokenKind::HereDelim, "B".into())]
    );
    assert!(state.heredoc.is_active());

    let (tokens, state) = bash.tokenize_line("c body", state);
    assert_eq!(
        token_texts("c body", &tokens),
        vec![(TokenKind::HereQ, "c body".into())]
    );
    let (tokens, state) = bash.tokenize_line("C D", state);
    assert_eq!(
        token_texts("C D", &tokens),
        vec![(TokenKind::HereDelim, "C D".into())]
    );
    assert!(!state.heredoc.is_active());
    assert!(state.bash_heredoc_queue.is_empty());
    assert_eq!(state, LexState::default());

    // Whitespace between the operator and each delimiter is also accepted.
    let line = "cat << A << B";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    let texts = token_texts(line, &tokens);
    assert!(
        texts.contains(&(TokenKind::HereDelim, "<< A".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::HereDelim, "<< B".into())),
        "{texts:?}"
    );
    assert!(state.heredoc.is_active());
    assert!(!state.bash_heredoc_queue.is_empty());
    let (_, state) = bash.tokenize_line("A", state);
    assert!(state.heredoc.is_active());
    let (_, state) = bash.tokenize_line("B", state);
    assert!(!state.heredoc.is_active());
    assert!(state.bash_heredoc_queue.is_empty());
}

#[test]
fn bash_multiple_heredocs_with_trailing_code_on_opener_line() {
    let bash = lexer("bash");
    let line = "cat <<A <<B > out";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    let texts = token_texts(line, &tokens);
    assert!(
        texts.contains(&(TokenKind::HereDelim, "<<A".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::HereDelim, "<<B".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::Operator, ">".into())),
        "{texts:?}"
    );
    assert!(
        !tokens.iter().any(|t| t.kind == TokenKind::HereQ),
        "{tokens:?}"
    );
    let line_len = line.chars().count();
    assert!(tokens.iter().all(|t| t.end <= line_len), "{tokens:?}");
    assert!(state.heredoc.is_active());

    let (tokens, state) = bash.tokenize_line("a body", state);
    assert_eq!(tokens[0].kind, TokenKind::HereQ);
    let (tokens, state) = bash.tokenize_line("A", state);
    assert_eq!(tokens[0].kind, TokenKind::HereDelim);
    assert!(state.heredoc.is_active());
    let (tokens, state) = bash.tokenize_line("b body", state);
    assert_eq!(tokens[0].kind, TokenKind::HereQ);
    let (tokens, state) = bash.tokenize_line("B", state);
    assert_eq!(tokens[0].kind, TokenKind::HereDelim);
    assert!(!state.heredoc.is_active());
    assert!(state.bash_heredoc_queue.is_empty());
}

#[test]
fn bash_heredoc_queue_regressions() {
    let bash = lexer("bash");

    // Here-strings are not heredoc openers.
    let (tokens, state) = bash.tokenize_line("cat <<<EOF", LexState::default());
    assert!(!state.heredoc.is_active());
    assert!(state.bash_heredoc_queue.is_empty());
    assert!(
        token_texts("cat <<<EOF", &tokens).contains(&(TokenKind::Operator, "<<<".into())),
        "{tokens:?}"
    );

    // `<<` inside arithmetic stays a shift operator.
    for line in ["echo $((1 << 2))", "(( x << 2 ))"] {
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert!(!state.heredoc.is_active(), "{line}: {tokens:?}");
        assert!(state.bash_heredoc_queue.is_empty(), "{line}");
        assert!(
            !tokens
                .iter()
                .any(|t| matches!(t.kind, TokenKind::HereDelim | TokenKind::HereQ)),
            "{line}: {tokens:?}"
        );
    }

    // A single bash heredoc keeps using the existing state with an empty
    // queue.
    let (_, state) = bash.tokenize_line("cat <<EOF", LexState::default());
    assert!(state.heredoc.is_active());
    assert!(state.bash_heredoc_queue.is_empty());
    let (tokens, state) = bash.tokenize_line("body", state);
    assert_eq!(
        token_texts("body", &tokens),
        vec![(TokenKind::HereQ, "body".into())]
    );
    let (tokens, state) = bash.tokenize_line("EOF", state);
    assert_eq!(
        token_texts("EOF", &tokens),
        vec![(TokenKind::HereDelim, "EOF".into())]
    );
    assert!(!state.heredoc.is_active());
    assert!(state.bash_heredoc_queue.is_empty());
    assert_eq!(state, LexState::default());

    // Non-bash heredocs remain String-styled and never use the bash queue.
    for (lang, opener) in [("ruby", "x = <<EOF"), ("perl", "my $x = <<'EOF';")] {
        let lexer = lexer(lang);
        let (_, state) = lexer.tokenize_line(opener, LexState::default());
        assert!(state.heredoc.is_active(), "{lang}");
        assert!(state.bash_heredoc_queue.is_empty(), "{lang}");
        let (tokens, state) = lexer.tokenize_line("body", state);
        assert_eq!(tokens[0].kind, TokenKind::String, "{lang}");
        let (tokens, state) = lexer.tokenize_line("EOF", state);
        assert_eq!(tokens[0].kind, TokenKind::String, "{lang}");
        assert!(!state.heredoc.is_active(), "{lang}");
        assert!(state.bash_heredoc_queue.is_empty(), "{lang}");
    }
    let php = lexer("php");
    let (_, state) = php.tokenize_line("<?php $s = <<<EOT", LexState::default());
    assert!(state.heredoc.is_active());
    assert!(state.bash_heredoc_queue.is_empty());
    let (tokens, state) = php.tokenize_line("body", state);
    assert_eq!(tokens[0].kind, TokenKind::String);
    let (tokens, state) = php.tokenize_line("EOT;", state);
    assert_eq!(tokens[0].kind, TokenKind::String);
    assert!(!state.heredoc.is_active());
}

#[test]
fn bash_heredoc_queue_reset_clears_pending_heredocs() {
    let bash = lexer("bash");
    assert!(LexState::default().bash_heredoc_queue.is_empty());

    let (_, state) = bash.tokenize_line("cat <<A <<B", LexState::default());
    assert!(state.heredoc.is_active());
    assert!(!state.bash_heredoc_queue.is_empty());
    let (_, mut state) = bash.tokenize_line("A body", state);
    assert!(state.heredoc.is_active());
    assert!(!state.bash_heredoc_queue.is_empty());

    state.reset_embedded_code_state();
    assert!(!state.heredoc.is_active());
    assert!(state.bash_heredoc_queue.is_empty());
    assert_eq!(state, LexState::default());
}

#[test]
fn bash_control_chars_are_not_data_section() {
    // Upstream LexBash has no data-section state and does not special-case
    // `^D` / `^Z`; they stay ordinary default bytes in shell.
    let bash = lexer("bash");
    let line = "echo hi\u{04}\u{1a}";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert!(!state.perl_data_section);
    assert!(
        !tokens.iter().any(|t| t.kind == TokenKind::PerlDataSection),
        "{tokens:?}"
    );
    assert!(
        !tokens
            .iter()
            .any(|t| line[t.start..t.end].contains(['\u{04}', '\u{1a}'])),
        "{tokens:?}"
    );
    let (tokens, state) = bash.tokenize_line("echo after", state);
    assert!(!state.perl_data_section);
    assert!(
        !tokens.iter().any(|t| t.kind == TokenKind::PerlDataSection),
        "{tokens:?}"
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn bash_parameter_expansions() {
    let bash = lexer("bash");
    let line = "echo $var ${name} $1 $? $@ $* $# $$ $! $- $_";
    let kinds = tokens_of(&bash, line);
    for text in ["$var", "$1", "$?", "$@", "$*", "$#", "$$", "$!", "$-", "$_"] {
        assert!(
            kinds.contains(&(TokenKind::Scalar, text.into())),
            "{text}: {kinds:?}"
        );
    }
    assert!(
        kinds.contains(&(TokenKind::Param, "${name}".into())),
        "{kinds:?}"
    );
    let styles = crate::style::StyleTable::embedded();
    let bash_styles = styles.lexer("bash").expect("bash styles");
    assert_eq!(
        bash_styles
            .style_for_kind(TokenKind::Scalar)
            .map(|s| s.name.as_str()),
        Some("SCALAR")
    );
    assert_eq!(
        bash_styles
            .style_for_kind(TokenKind::Param)
            .map(|s| s.name.as_str()),
        Some("PARAM")
    );

    // A bare `$`, escaped `\$var`, and `$` followed by punctuation stay
    // operators instead of becoming parameter expansions.
    let kinds = tokens_of(&bash, "echo $");
    assert!(
        kinds.contains(&(TokenKind::Operator, "$".into())),
        "{kinds:?}"
    );
    assert!(!kinds.iter().any(|(kind, _)| *kind == TokenKind::Param));
    let kinds = tokens_of(&bash, "echo $%");
    assert!(
        kinds.contains(&(TokenKind::Operator, "$".into())),
        "{kinds:?}"
    );
    assert!(!kinds.iter().any(|(kind, _)| *kind == TokenKind::Param));
    for text in [r"echo \$var", r"echo \${var}", r"echo \\\$var"] {
        let kinds = tokens_of(&bash, text);
        assert!(
            !kinds
                .iter()
                .any(|(kind, _)| matches!(kind, TokenKind::Param | TokenKind::Scalar)),
            "{text}: {kinds:?}"
        );
    }
    // An even number of backslashes leaves `$var` expandable.
    let kinds = tokens_of(&bash, r"echo \\$var");
    assert!(
        kinds.contains(&(TokenKind::Scalar, "$var".into())),
        "{kinds:?}"
    );

    // Command substitution uses BACKTICKS; arithmetic stays operators.
    let kinds = tokens_of(&bash, "echo $(date) $((1+2))");
    assert!(
        kinds.contains(&(TokenKind::Backtick, "$(date)".into())),
        "{kinds:?}"
    );
    assert!(
        !kinds.iter().any(|(kind, _)| *kind == TokenKind::Param),
        "{kinds:?}"
    );
    let kinds = tokens_of(&bash, r#"echo $(nested $(pwd)) $(echo "a)b")"#);
    assert!(
        kinds.contains(&(TokenKind::Backtick, "$(nested $(pwd))".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Backtick, r#"$(echo "a)b")"#.into())),
        "{kinds:?}"
    );

    // `$'...'` / `$"..."` remain string literals as in upstream LexBash.
    let kinds = tokens_of(&bash, r#"echo $'x\ty' $"."#);
    assert!(
        kinds.contains(&(TokenKind::String, r#"$'x\ty'"#.into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::String, r#"$"."#.into())),
        "{kinds:?}"
    );

    // Other Hash-family languages do not treat `$name` as PARAM.
    let ruby = lexer("ruby");
    let kinds = tokens_of(&ruby, "$global");
    assert!(
        kinds.contains(&(TokenKind::Global, "$global".into())),
        "{kinds:?}"
    );
    assert!(!kinds.iter().any(|(kind, _)| *kind == TokenKind::Param));
    let php = lexer("php");
    let line = "<?php $x = 1; ?>";
    let kinds = tokens_of(&php, line);
    assert!(
        kinds.contains(&(TokenKind::Variable, "$x".into())),
        "{kinds:?}"
    );
    assert!(!kinds.iter().any(|(kind, _)| *kind == TokenKind::Param));
    let perl = lexer("perl");
    let kinds = tokens_of(&perl, "my $x = 1;");
    assert!(!kinds.iter().any(|(kind, _)| *kind == TokenKind::Param));

    // Heredoc styles stay unchanged for non-bash languages.
    let ruby = lexer("ruby");
    let (tokens, state) = ruby.tokenize_line("x = <<EOF", LexState::default());
    assert!(state.heredoc.is_active());
    assert!(
        token_texts("x = <<EOF", &tokens).contains(&(TokenKind::Operator, "<<EOF".into())),
        "{tokens:?}"
    );
    let (tokens, state) = ruby.tokenize_line("body", state);
    assert_eq!(tokens[0].kind, TokenKind::String);
    let (tokens, _) = ruby.tokenize_line("EOF", state);
    assert_eq!(tokens[0].kind, TokenKind::String);
}

#[test]
fn bash_backticks_span_lines() {
    let bash = lexer("bash");
    let (tokens, state) = bash.tokenize_line("echo `date", LexState::default());
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::Backtick),
        "{tokens:?}"
    );
    assert_eq!(state.in_string, Some('`'));
    let (tokens, state) = bash.tokenize_line("+%H`", state);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Backtick && t.start == 0 && t.end == 4),
        "{tokens:?}"
    );
    assert_eq!(state.in_string, None);
}

#[test]
fn bash_heredoc_edges_and_arithmetic_shift() {
    let bash = lexer("bash");

    // `<<` inside arithmetic is a shift operator, not a heredoc.
    for line in ["echo $((1 << 2))", "(( x << 2 ))"] {
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert!(!state.heredoc.is_active(), "{line}: {tokens:?}");
        assert!(
            !tokens
                .iter()
                .any(|t| matches!(t.kind, TokenKind::HereDelim | TokenKind::HereQ)),
            "{line}: {tokens:?}"
        );
        assert!(
            token_texts(line, &tokens).contains(&(TokenKind::Operator, "<<".into())),
            "{line}: {tokens:?}"
        );
    }

    // Multi-line arithmetic carries its depth to the next line.
    let (_, state) = bash.tokenize_line("x=$((1 +", LexState::default());
    assert_eq!(state.bash_arith_depth, 2);
    let (tokens, state) = bash.tokenize_line("  2 << 3))", state);
    assert!(!state.heredoc.is_active(), "{tokens:?}");
    assert!(
        !tokens
            .iter()
            .any(|t| matches!(t.kind, TokenKind::HereDelim | TokenKind::HereQ)),
        "{tokens:?}"
    );
    assert_eq!(state.bash_arith_depth, 0);
    let (_, state) = bash.tokenize_line("(( x = 1 +", LexState::default());
    assert_eq!(state.bash_arith_depth, 2);
    let (tokens, state) = bash.tokenize_line("  y << 2 ))", state);
    assert!(!state.heredoc.is_active(), "{tokens:?}");
    assert!(
        !tokens
            .iter()
            .any(|t| matches!(t.kind, TokenKind::HereDelim | TokenKind::HereQ)),
        "{tokens:?}"
    );
    assert_eq!(state.bash_arith_depth, 0);

    // Comments and multi-line strings must not leak arithmetic depth.
    let (_, state) = bash.tokenize_line("# ((", LexState::default());
    assert_eq!(state.bash_arith_depth, 0);
    let (tokens, state) = bash.tokenize_line("cat <<EOF", state);
    assert!(state.heredoc.is_active(), "{tokens:?}");
    assert!(
        token_texts("cat <<EOF", &tokens).contains(&(TokenKind::HereDelim, "<<EOF".into())),
        "{tokens:?}"
    );
    let (_, state) = bash.tokenize_line("echo \"hello", LexState::default());
    assert_eq!(state.in_string, Some('"'));
    let (_, state) = bash.tokenize_line("(( world\"", state);
    assert_eq!(state.in_string, None);
    assert_eq!(state.bash_arith_depth, 0);
    let (tokens, state) = bash.tokenize_line("cat <<EOF", state);
    assert!(state.heredoc.is_active(), "{tokens:?}");
    assert!(
        token_texts("cat <<EOF", &tokens).contains(&(TokenKind::HereDelim, "<<EOF".into())),
        "{tokens:?}"
    );

    // Trailing code on the opener line is tokenized normally and does not
    // emit a HereQ token overlapping it.
    let line = "cat <<EOF > out";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert!(state.heredoc.is_active(), "{tokens:?}");
    let texts = token_texts(line, &tokens);
    assert!(
        texts.contains(&(TokenKind::HereDelim, "<<EOF".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::Operator, ">".into())),
        "{texts:?}"
    );
    assert!(
        !tokens.iter().any(|t| t.kind == TokenKind::HereQ),
        "{tokens:?}"
    );
    let line_len = line.chars().count();
    assert!(tokens.iter().all(|t| t.end <= line_len), "{tokens:?}");
    let (tokens, state) = bash.tokenize_line("body", state);
    assert_eq!(tokens[0].kind, TokenKind::HereQ);
    assert!(state.heredoc.is_active());

    // `#` comments inside `$(...)` split into CommentLine and hide `)` on
    // the line, so the substitution stays open to the next line. `${...}`
    // skips `$()`.
    let line = "echo $(echo a # ) b)";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    let texts = token_texts(line, &tokens);
    assert!(
        texts.contains(&(TokenKind::Backtick, "$(echo a ".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::CommentLine, "# ) b)".into())),
        "{texts:?}"
    );
    assert!(!state.bash_expansion.is_empty(), "{state:?}");
    let (tokens, state) = bash.tokenize_line(")", state);
    assert_eq!(
        token_texts(")", &tokens),
        vec![(TokenKind::Backtick, ")".into())]
    );
    assert_eq!(state, LexState::default());
    let kinds = tokens_of(&bash, "echo ${var:-$(echo })}");
    assert!(
        kinds.contains(&(TokenKind::Param, "${var:-$(echo })}".into())),
        "{kinds:?}"
    );

    // Unclosed `${` falls back to the end of the line.
    let kinds = tokens_of(&bash, "echo ${var");
    assert!(
        kinds.contains(&(TokenKind::Param, "${var".into())),
        "{kinds:?}"
    );
}

#[test]
fn bash_multiline_command_substitution_and_brace_param() {
    let bash = lexer("bash");

    // Command substitution: both lines stay Backtick, then state clears.
    let line = "echo $(echo a";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    let texts = token_texts(line, &tokens);
    assert_eq!(
        texts.last().map(|(kind, text)| (*kind, text.as_str())),
        Some((TokenKind::Backtick, "$(echo a"))
    );
    assert!(!state.bash_expansion.is_empty());
    let (tokens, state) = bash.tokenize_line("b)", state);
    assert_eq!(
        token_texts("b)", &tokens),
        vec![(TokenKind::Backtick, "b)".into())]
    );
    assert_eq!(state, LexState::default());

    // Nested parens, quotes, and `#` comments survive line breaks, and
    // tokens after the closing `)` are tokenized normally.
    let (_, state) = bash.tokenize_line("echo $(echo \"a)b\" $(pwd", LexState::default());
    assert!(!state.bash_expansion.is_empty());
    let (tokens, state) = bash.tokenize_line("# ) comment", state);
    assert_eq!(
        token_texts("# ) comment", &tokens),
        vec![(TokenKind::CommentLine, "# ) comment".into())]
    );
    assert!(!state.bash_expansion.is_empty());
    let line = ")) echo done";
    let (tokens, state) = bash.tokenize_line(line, state);
    let texts = token_texts(line, &tokens);
    assert_eq!(texts[0], (TokenKind::Backtick, "))".into()));
    assert!(texts.iter().any(|(_, text)| text == "done"), "{texts:?}");
    assert_eq!(state, LexState::default());

    // Quotes and backslash escapes that span lines keep the expansion open.
    let (_, state) = bash.tokenize_line("echo $(echo \"a)b", LexState::default());
    assert!(!state.bash_expansion.is_empty());
    let line = "c)\" d)";
    let (tokens, state) = bash.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Backtick, line.into())]
    );
    assert_eq!(state, LexState::default());
    let (_, state) = bash.tokenize_line("echo $(echo a \\)", LexState::default());
    assert!(!state.bash_expansion.is_empty());

    // Brace parameter expansion: both lines stay Param, then state clears.
    let line = "echo ${foo:-";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    let texts = token_texts(line, &tokens);
    assert_eq!(
        texts.last().map(|(kind, text)| (*kind, text.as_str())),
        Some((TokenKind::Param, "${foo:-"))
    );
    assert!(!state.bash_expansion.is_empty());
    let (tokens, state) = bash.tokenize_line("bar}", state);
    assert_eq!(
        token_texts("bar}", &tokens),
        vec![(TokenKind::Param, "bar}".into())]
    );
    assert_eq!(state, LexState::default());

    // A `}` inside a nested `$(...)` does not close the outer `${...}`.
    let line = "echo ${var:-$(echo }";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert!(
        token_texts(line, &tokens).contains(&(TokenKind::Param, "${var:-$(echo }".into())),
        "{tokens:?}"
    );
    assert!(!state.bash_expansion.is_empty());
    let (tokens, state) = bash.tokenize_line(")}", state);
    assert_eq!(
        token_texts(")}", &tokens),
        vec![(TokenKind::Param, ")}".into())]
    );
    assert_eq!(state, LexState::default());

    // Unclosed expansions keep carrying across more than one line.
    let (_, state) = bash.tokenize_line("echo $(a", LexState::default());
    assert!(!state.bash_expansion.is_empty());
    let (tokens, state) = bash.tokenize_line("b", state);
    assert_eq!(
        token_texts("b", &tokens),
        vec![(TokenKind::Backtick, "b".into())]
    );
    assert!(!state.bash_expansion.is_empty());
    let (tokens, state) = bash.tokenize_line("c)", state);
    assert_eq!(
        token_texts("c)", &tokens),
        vec![(TokenKind::Backtick, "c)".into())]
    );
    assert_eq!(state, LexState::default());

    // Plain `$var`, arithmetic, plain heredoc bodies, single-quoted
    // strings, and comments do not enter the multi-line expansion state.
    let kinds = tokens_of(&bash, "echo $var");
    assert!(kinds.contains(&(TokenKind::Scalar, "$var".into())));
    let kinds = tokens_of(&bash, "echo $((1 << 2))");
    assert!(!kinds.iter().any(|(kind, _)| *kind == TokenKind::Backtick));
    let (tokens, state) = bash.tokenize_line("cat <<EOF", LexState::default());
    assert!(token_texts("cat <<EOF", &tokens).contains(&(TokenKind::HereDelim, "<<EOF".into())));
    assert!(state.heredoc.is_active());
    let (tokens, state) = bash.tokenize_line("plain body", state);
    assert_eq!(tokens[0].kind, TokenKind::HereQ);
    assert!(!tokens.iter().any(|t| t.kind == TokenKind::Backtick));
    assert!(state.bash_expansion.is_empty());
    assert!(state.heredoc.is_active());
    // Double-quoted strings do expand `$(...)` across lines.
    let (tokens, state) = bash.tokenize_line("echo \"$(foo", LexState::default());
    assert!(!state.bash_expansion.is_empty());
    assert!(tokens.iter().any(|t| t.kind == TokenKind::Backtick));
    assert_eq!(state.in_string, Some('"'));
    let kinds = tokens_of(&bash, "echo '$(foo'");
    assert!(
        !kinds.iter().any(|(kind, _)| matches!(
            kind,
            TokenKind::Backtick | TokenKind::Param | TokenKind::Scalar
        )),
        "{kinds:?}"
    );
    let kinds = tokens_of(&bash, "# $(foo");
    assert!(
        kinds.contains(&(TokenKind::CommentLine, "# $(foo".into())),
        "{kinds:?}"
    );

    // Assignment operators do not swallow the following expansion.
    let kinds = tokens_of(&bash, "x=$(date)");
    assert!(
        kinds.contains(&(TokenKind::Operator, "=".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Backtick, "$(date)".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&bash, "x=${var}");
    assert!(
        kinds.contains(&(TokenKind::Param, "${var}".into())),
        "{kinds:?}"
    );
    let (_, state) = bash.tokenize_line("x=$(echo a", LexState::default());
    assert!(!state.bash_expansion.is_empty());
    let (tokens, state) = bash.tokenize_line("b)", state);
    assert_eq!(
        token_texts("b)", &tokens),
        vec![(TokenKind::Backtick, "b)".into())]
    );
    assert!(state.bash_expansion.is_empty());

    // `((` inside an expansion continuation does not leak arithmetic depth.
    let (_, state) = bash.tokenize_line("echo $(echo \"hello", LexState::default());
    assert!(!state.bash_expansion.is_empty());
    let (tokens, state) = bash.tokenize_line("(( world\")", state);
    assert!(state.bash_expansion.is_empty(), "{tokens:?}");
    assert_eq!(state.bash_arith_depth, 0);
    let (tokens, state) = bash.tokenize_line("cat <<EOF", state);
    assert!(state.heredoc.is_active(), "{tokens:?}");
    assert!(
        token_texts("cat <<EOF", &tokens).contains(&(TokenKind::HereDelim, "<<EOF".into())),
        "{tokens:?}"
    );
    let (_, state) = bash.tokenize_line("echo ${x:- ((}", LexState::default());
    assert_eq!(state.bash_arith_depth, 0);
    let (tokens, state) = bash.tokenize_line("cat <<EOF", state);
    assert!(state.heredoc.is_active(), "{tokens:?}");
    assert!(
        token_texts("cat <<EOF", &tokens).contains(&(TokenKind::HereDelim, "<<EOF".into())),
        "{tokens:?}"
    );

    // ANSI-C quotes and nested backticks inside command substitutions.
    let kinds = tokens_of(&bash, r"echo $(printf $'a\')b')");
    assert!(
        kinds.contains(&(TokenKind::Backtick, r"$(printf $'a\')b')".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&bash, "echo $(echo `echo )`) tail");
    assert!(
        kinds.contains(&(TokenKind::Backtick, "$(echo `echo )`)".into())),
        "{kinds:?}"
    );
    assert!(kinds.iter().any(|(_, text)| text == "tail"), "{kinds:?}");

    // Scalar parameters after assignment/operators are still expanded.
    let kinds = tokens_of(&bash, "x=$var");
    assert!(
        kinds.contains(&(TokenKind::Operator, "=".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Scalar, "$var".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&bash, "x=$1");
    assert!(
        kinds.contains(&(TokenKind::Scalar, "$1".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&bash, "PATH=$PATH:/usr/bin");
    assert!(
        kinds.contains(&(TokenKind::Scalar, "$PATH".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&bash, "echo a=$var");
    assert!(
        kinds.contains(&(TokenKind::Scalar, "$var".into())),
        "{kinds:?}"
    );

    // Arithmetic that starts after a continued expansion closes on the
    // same line still records its depth.
    let (_, state) = bash.tokenize_line("echo $(a", LexState::default());
    assert!(!state.bash_expansion.is_empty());
    let (tokens, state) = bash.tokenize_line(") x=$((1 +", state);
    assert!(state.bash_expansion.is_empty(), "{tokens:?}");
    assert_eq!(state.bash_arith_depth, 2);
    let (tokens, state) = bash.tokenize_line("2 << 3))", state);
    assert!(!state.heredoc.is_active(), "{tokens:?}");
    assert!(
        !tokens
            .iter()
            .any(|t| matches!(t.kind, TokenKind::HereDelim | TokenKind::HereQ)),
        "{tokens:?}"
    );
    assert_eq!(state.bash_arith_depth, 0);
    let (tokens, state) = bash.tokenize_line("cat <<EOF", state);
    assert!(state.heredoc.is_active(), "{tokens:?}");
    assert!(
        token_texts("cat <<EOF", &tokens).contains(&(TokenKind::HereDelim, "<<EOF".into())),
        "{tokens:?}"
    );

    // A heredoc later on the same line that closes a continued expansion
    // ignores `((` inside the expansion's quoted text.
    let (_, state) = bash.tokenize_line("echo $(echo \"hello", LexState::default());
    assert!(!state.bash_expansion.is_empty());
    let line = "(( world\") cat <<EOF";
    let (tokens, state) = bash.tokenize_line(line, state);
    assert!(state.heredoc.is_active(), "{tokens:?}");
    assert!(
        token_texts(line, &tokens).contains(&(TokenKind::HereDelim, "<<EOF".into())),
        "{tokens:?}"
    );
    assert_eq!(state.bash_arith_depth, 0);

    // Embedded-language resets clear pending bash expansion state.
    let (_, mut state) = bash.tokenize_line("echo $(foo", LexState::default());
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
}

#[test]
fn bash_expansion_comments_split_into_comment_line() {
    let bash = lexer("bash");

    // A `#` at the start of or after whitespace in `$()` is a CommentLine
    // token, and the comment hides the closing `)` on the same line.
    let line = "$(echo a # comment)";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Backtick, "$(echo a ".into()),
            (TokenKind::CommentLine, "# comment)".into())
        ]
    );
    assert!(!state.bash_expansion.is_empty());
    let (tokens, state) = bash.tokenize_line(")", state);
    assert_eq!(
        token_texts(")", &tokens),
        vec![(TokenKind::Backtick, ")".into())]
    );
    assert_eq!(state, LexState::default());

    // `#` after `;`, `&`, `|`, and `(` starts a comment too.
    for (line, prefix, comment) in [
        ("$(echo a;# c)", "$(echo a;", "# c)"),
        ("$(echo a & # c)", "$(echo a & ", "# c)"),
        ("$(echo a | # c)", "$(echo a | ", "# c)"),
        ("$(echo (# c)", "$(echo (", "# c)"),
        ("$(echo a <# c)", "$(echo a <", "# c)"),
        ("$(echo a ># c)", "$(echo a >", "# c)"),
    ] {
        let (tokens, _) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Backtick, prefix.into()),
                (TokenKind::CommentLine, comment.into())
            ],
            "{line}"
        );
    }

    // `#` inside quotes is literal text, not a comment.
    let kinds = tokens_of(&bash, r##"$(echo "# not # comment")"##);
    assert_eq!(
        kinds,
        vec![(TokenKind::Backtick, r##"$(echo "# not # comment")"##.into())]
    );

    // `${#var}` / `${var#pattern}` / `${var:-a # b}` keep `#` as part of
    // the Param token; `#` is not a shell comment inside `${...}`.
    for (line, expected) in [
        ("${#var}", TokenKind::Param),
        ("${var#pattern}", TokenKind::Param),
        ("${var##*/}", TokenKind::Param),
        ("${var:-a # b}", TokenKind::Param),
        ("$(echo ${#var} ${var#pattern})", TokenKind::Backtick),
    ] {
        let kinds = tokens_of(&bash, line);
        assert_eq!(kinds, vec![(expected, line.to_string())], "{line}");
    }

    // A nested command substitution inside `${...}` still splits its own
    // comment, and the last line carries the outermost Param token.
    let line = "${var:-$(echo a # comment";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Param, "${var:-$(echo a ".into()),
            (TokenKind::CommentLine, "# comment".into())
        ]
    );
    assert!(!state.bash_expansion.is_empty());
    let (tokens, state) = bash.tokenize_line(")}", state);
    assert_eq!(
        token_texts(")}", &tokens),
        vec![(TokenKind::Param, ")}".into())]
    );
    assert_eq!(state, LexState::default());

    // Comments in a multi-line nested `$()` preserve every open frame.
    let line = "$(echo $(echo a # inner";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Backtick, "$(echo $(echo a ".into()),
            (TokenKind::CommentLine, "# inner".into())
        ]
    );
    assert!(!state.bash_expansion.is_empty());
    let line = ")) echo done";
    let (tokens, state) = bash.tokenize_line(line, state);
    let texts = token_texts(line, &tokens);
    assert_eq!(texts[0], (TokenKind::Backtick, "))".into()));
    assert!(texts.iter().any(|(_, text)| text == "done"), "{texts:?}");
    assert_eq!(state, LexState::default());

    // A comment line inside a continued `$()` stays CommentLine and the
    // expansion remains open; tokens after the closing `)` resume normal
    // tokenization, including an outer comment.
    let (_, state) = bash.tokenize_line("$(echo a", LexState::default());
    let line = "# comment";
    let (tokens, state) = bash.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::CommentLine, "# comment".into())]
    );
    assert!(!state.bash_expansion.is_empty());
    let line = ") # outer";
    let (tokens, state) = bash.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Backtick, ")".into()),
            (TokenKind::CommentLine, "# outer".into())
        ]
    );
    assert_eq!(state, LexState::default());

    // A `#` glued to a word is not a comment even inside `$()`.
    let line = "$(echo a#b)";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Backtick, "$(echo a#b)".into())]
    );
    assert_eq!(state, LexState::default());

    // A comment that begins on the same line as an opener leaves the
    // prefix token and keeps the state open.
    let line = "$(# comment";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Backtick, "$(".into()),
            (TokenKind::CommentLine, "# comment".into())
        ]
    );
    assert!(!state.bash_expansion.is_empty());
    let (tokens, state) = bash.tokenize_line(")", state);
    assert_eq!(
        token_texts(")", &tokens),
        vec![(TokenKind::Backtick, ")".into())]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn bash_expansion_backtick_comments_split_into_comment_line() {
    let bash = lexer("bash");

    // A `#` at the start of backtick content inside `$()` is a comment
    // and hides the closing backtick and `)`.
    let line = "$(echo `# comment`)";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Backtick, "$(echo `".into()),
            (TokenKind::CommentLine, "# comment`)".into())
        ]
    );
    assert!(!state.bash_expansion.is_empty());
    let (tokens, state) = bash.tokenize_line("`)", state);
    assert_eq!(
        token_texts("`)", &tokens),
        vec![(TokenKind::Backtick, "`)".into())]
    );
    assert_eq!(state, LexState::default());

    // A `#` after whitespace or a shell metacharacter inside backticks
    // splits the Backtick token and the comment hides the stop of line.
    for (line, prefix, comment) in [
        ("$(echo `echo a # c`)", "$(echo `echo a ", "# c`)"),
        ("$(echo `echo a;# c`)", "$(echo `echo a;", "# c`)"),
        ("$(echo `echo a & # c`)", "$(echo `echo a & ", "# c`)"),
        ("$(echo `echo a | # c`)", "$(echo `echo a | ", "# c`)"),
        ("$(echo `echo a (# c`)", "$(echo `echo a (", "# c`)"),
        ("$(echo `echo a <# c`)", "$(echo `echo a <", "# c`)"),
        ("$(echo `echo a ># c`)", "$(echo `echo a >", "# c`)"),
    ] {
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Backtick, prefix.into()),
                (TokenKind::CommentLine, comment.into())
            ],
            "{line}"
        );
        assert!(!state.bash_expansion.is_empty(), "{line}");
    }

    // The comment hides both `)` and the closing backtick; the next line
    // continues inside the backtick and then closes the outer expansion.
    let line = "$(echo `date # hidden ) `";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Backtick, "$(echo `date ".into()),
            (TokenKind::CommentLine, "# hidden ) `".into())
        ]
    );
    assert!(!state.bash_expansion.is_empty());
    let line = "next` ) tail";
    let (tokens, state) = bash.tokenize_line(line, state);
    let texts = token_texts(line, &tokens);
    assert_eq!(texts[0], (TokenKind::Backtick, "next` )".into()));
    assert!(texts.iter().any(|(_, text)| text == "tail"), "{texts:?}");
    assert_eq!(state, LexState::default());

    // Backtick comments keep every nested expansion frame.
    let line = "${var:-$(echo `date # c `";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Param, "${var:-$(echo `date ".into()),
            (TokenKind::CommentLine, "# c `".into())
        ]
    );
    assert!(!state.bash_expansion.is_empty());
    let line = "` ) }";
    let (tokens, state) = bash.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Param, "` ) }".into())]
    );
    assert_eq!(state, LexState::default());

    // A `#` glued to a word, escaped, or inside quotes is not a comment.
    for line in [
        "$(echo `echo a#b`)",
        r"$(echo `echo \# not`)",
        r#"$(echo `echo "a # b"`)"#,
        "$(echo `echo ' # b'`)",
    ] {
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::Backtick, line.into())],
            "{line}"
        );
        assert_eq!(state, LexState::default(), "{line}");
    }

    // Escaped nested backticks and quotes inside expansions stay one
    // Backtick token, and a comment still starts only in command context.
    let line = r#"echo $(echo `echo \`date\``) tail"#;
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    let texts = token_texts(line, &tokens);
    assert_eq!(
        texts[1],
        (TokenKind::Backtick, r"$(echo `echo \`date\``)".into())
    );
    assert!(texts.iter().any(|(_, text)| text == "tail"), "{texts:?}");
    assert_eq!(state, LexState::default());

    // Reset clears a state that is open inside a backtick comment.
    let (_, mut state) = bash.tokenize_line("$(echo `date # c", LexState::default());
    assert!(!state.bash_expansion.is_empty());
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
}

#[test]
fn bash_backtick_escaped_boundaries_and_multiline_quotes() {
    let bash = lexer("bash");
    // An escaped space before `#` keeps it in the same word (no comment).
    let line = "x=`echo a\\ #b`";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    let kinds = token_texts(line, &tokens);
    assert!(
        kinds
            .iter()
            .all(|(kind, _)| *kind != TokenKind::CommentLine),
        "{kinds:?}"
    );
    assert_eq!(state.in_string, None);
    assert!(
        kinds
            .iter()
            .any(|(kind, text)| *kind == TokenKind::Backtick && text.contains("a\\ #b`")),
        "{kinds:?}"
    );

    // The same escaped-boundary rule applies inside `$()`.
    let line = "x=$(echo a\\ #b)";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    let kinds = token_texts(line, &tokens);
    assert!(
        kinds
            .iter()
            .all(|(kind, _)| *kind != TokenKind::CommentLine),
        "{kinds:?}"
    );
    assert!(
        state.bash_expansion.is_empty(),
        "{:?}",
        state.bash_expansion
    );

    // A multi-line quoted string inside backticks carries its quote state
    // to the following lines, so `#` inside the string stays string text.
    let (_tokens, state) = bash.tokenize_line("x=`echo \"line1", LexState::default());
    assert_eq!(state.in_string, Some('`'));
    assert_eq!(state.bash_backtick_quote, Some('"'));
    let (tokens, state) = bash.tokenize_line("#not comment", state);
    let kinds = token_texts("#not comment", &tokens);
    assert!(
        kinds
            .iter()
            .all(|(kind, _)| *kind != TokenKind::CommentLine),
        "{kinds:?}"
    );
    assert_eq!(state.bash_backtick_quote, Some('"'));
    let (tokens, state) = bash.tokenize_line("\" # real comment", state);
    let kinds = token_texts("\" # real comment", &tokens);
    assert!(
        kinds
            .iter()
            .any(|(kind, text)| *kind == TokenKind::CommentLine && text == "# real comment"),
        "{kinds:?}"
    );
    assert_eq!(state.in_string, Some('`'));
    assert_eq!(state.bash_backtick_quote, None);
    let (tokens, state) = bash.tokenize_line("`", state);
    let kinds = token_texts("`", &tokens);
    assert!(
        kinds.iter().any(|(kind, _)| *kind == TokenKind::Backtick),
        "{kinds:?}"
    );
    assert_eq!(state.in_string, None);
    assert_eq!(state.bash_backtick_quote, None);
}

#[test]
fn bash_inside_expansion_comment_split() {
    let bash = lexer("bash");

    // Top-level backtick: a `#` at the start of the substituted command is
    // a CommentLine and hides the closing backtick on the same line.
    let line = "`# comment`";
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Backtick, "`".into()),
            (TokenKind::CommentLine, "# comment`".into())
        ]
    );
    assert_eq!(state.in_string, Some('`'));
    let line = "tail` done";
    let (tokens, state) = bash.tokenize_line(line, state);
    let texts = token_texts(line, &tokens);
    assert_eq!(texts[0], (TokenKind::Backtick, "tail`".into()));
    assert!(texts.iter().any(|(_, text)| text == "done"), "{texts:?}");
    assert_eq!(state, LexState::default());

    // Top-level `#` after whitespace or a metacharacter splits the
    // Backtick token; a comment can hide the closing backtick and keep the
    // substitution open across the line break.
    for (line, prefix, comment) in [
        ("`echo a # c`", "`echo a ", "# c`"),
        ("`echo a;# c`", "`echo a;", "# c`"),
        ("`echo a & # c`", "`echo a & ", "# c`"),
        ("`echo a | # c`", "`echo a | ", "# c`"),
        ("`echo a (# c`", "`echo a (", "# c`"),
        ("`echo a <# c`", "`echo a <", "# c`"),
        ("`echo a ># c`", "`echo a >", "# c`"),
    ] {
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Backtick, prefix.into()),
                (TokenKind::CommentLine, comment.into())
            ],
            "{line}"
        );
        assert_eq!(state.in_string, Some('`'), "{line}");
    }

    // A line beginning with `#` while a top-level backtick continues is a
    // comment, and the next line resumes and closes the substitution.
    let (tokens, state) = bash.tokenize_line("`date", LexState::default());
    assert_eq!(
        token_texts("`date", &tokens),
        vec![(TokenKind::Backtick, "`date".into())]
    );
    let line = "# hidden `";
    let (tokens, state) = bash.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::CommentLine, "# hidden `".into())]
    );
    assert_eq!(state.in_string, Some('`'));
    let line = "next` done";
    let (tokens, state) = bash.tokenize_line(line, state);
    let texts = token_texts(line, &tokens);
    assert_eq!(texts[0], (TokenKind::Backtick, "next`".into()));
    assert!(texts.iter().any(|(_, text)| text == "done"), "{texts:?}");
    assert_eq!(state, LexState::default());

    // A `#` glued to a word, escaped, or inside quotes is not a comment.
    for line in [
        "`echo a#b`",
        r"`echo \# not`",
        r#"`echo "a # b"`"#,
        "`echo ' # b'`",
        r"`echo $'a \' # b'`",
    ] {
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::Backtick, line.into())],
            "{line}"
        );
        assert_eq!(state, LexState::default(), "{line}");
    }

    // Double-quoted string: backtick comments split into Backtick +
    // CommentLine and keep both the string and backtick open across lines.
    let line = r##""a `echo b # c"##;
    let (tokens, state) = bash.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::String, "\"a ".into()),
            (TokenKind::Backtick, "`echo b ".into()),
            (TokenKind::CommentLine, "# c".into())
        ]
    );
    assert_eq!(state.in_string, Some('"'));
    let line = r#"next` tail""#;
    let (tokens, state) = bash.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Backtick, "next`".into()),
            (TokenKind::String, " tail\"".into())
        ]
    );
    assert_eq!(state, LexState::default());

    // String backticks also keep `#` literal when glued, escaped, or
    // inside quotes.
    for line in [
        r##""a `echo a#b` b""##,
        r##""a `echo \# not` b""##,
        r##""a `echo "x # y"` b""##,
        r##""a `echo ' # y'` b""##,
    ] {
        let kinds = tokens_of(&bash, line);
        assert!(
            !kinds
                .iter()
                .any(|(kind, _)| *kind == TokenKind::CommentLine),
            "{line}: {kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(kind, text)| *kind == TokenKind::Backtick && text.starts_with('`')),
            "{line}: {kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(kind, text)| *kind == TokenKind::String && text.ends_with('"')),
            "{line}: {kinds:?}"
        );
    }

    // Interpolating heredoc body: backtick comments split HereQ/Backtick
    // tokens and keep the backtick and heredoc open across lines.
    let (_, state) = bash.tokenize_line("cat <<EOF", LexState::default());
    let line = "echo `echo a # c";
    let (tokens, state) = bash.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::HereQ, "echo ".into()),
            (TokenKind::Backtick, "`echo a ".into()),
            (TokenKind::CommentLine, "# c".into())
        ]
    );
    assert!(state.heredoc.is_active());
    let line = "next` more";
    let (tokens, state) = bash.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Backtick, "next`".into()),
            (TokenKind::HereQ, " more".into())
        ]
    );
    assert!(state.heredoc.is_active());
    let (tokens, state) = bash.tokenize_line("EOF", state);
    assert_eq!(
        token_texts("EOF", &tokens),
        vec![(TokenKind::HereDelim, "EOF".into())]
    );
    assert_eq!(state, LexState::default());

    // `<<-EOF` with a comment right after the opening backtick, and a
    // non-comment glued/escaped/quoted `#` in a heredoc backtick.
    let (_, state) = bash.tokenize_line("cat <<-EOF", LexState::default());
    let line = "`# head";
    let (tokens, state) = bash.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Backtick, "`".into()),
            (TokenKind::CommentLine, "# head".into())
        ]
    );
    assert!(state.heredoc.is_active());
    let line = "close`";
    let (tokens, state) = bash.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::Backtick, "close`".into())]
    );
    let (tokens, state) = bash.tokenize_line("EOF", state);
    assert_eq!(
        token_texts("EOF", &tokens),
        vec![(TokenKind::HereDelim, "EOF".into())]
    );
    assert_eq!(state, LexState::default());

    let (_, state) = bash.tokenize_line("cat <<EOF", LexState::default());
    let line = r#"echo `echo "a # b"` done"#;
    let (tokens, state) = bash.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::HereQ, "echo ".into()),
            (TokenKind::Backtick, r#"`echo "a # b"`"#.into()),
            (TokenKind::HereQ, " done".into())
        ]
    );
    assert!(state.heredoc.is_active());

    // Reset clears open top-level, string, and heredoc backtick state,
    // including a state hidden by a backtick comment.
    let (_, mut state) = bash.tokenize_line("echo `date # c", LexState::default());
    assert_eq!(state.in_string, Some('`'));
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());

    let (_, mut state) = bash.tokenize_line("\"`date # c", LexState::default());
    assert_eq!(state.in_string, Some('"'));
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());

    let (_, state) = bash.tokenize_line("cat <<EOF", LexState::default());
    let (_, mut state) = bash.tokenize_line("`date # c", state);
    assert!(state.heredoc.is_active());
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
}
