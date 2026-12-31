use super::*;

#[test]
fn perl_pod_comments() {
    let lexer = lexer("perl");
    let (tokens, state) = lexer.tokenize_line("=pod", LexState::default());
    assert_eq!(tokens[0].kind, TokenKind::Comment);
    assert!(state.in_doc_comment);
    let (tokens, state) = lexer.tokenize_line("=head1 NAME", state);
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::Comment);
    assert!(state.in_doc_comment);
    let (tokens, state) = lexer.tokenize_line("=cut", state);
    assert_eq!(tokens[0].kind, TokenKind::Comment);
    assert!(!state.in_doc_comment);
    let (tokens, _) = lexer.tokenize_line("my $x = 1;", state);
    assert!(tokens.iter().any(|t| t.kind == TokenKind::Keyword));
    // `=` in the middle of a line does not open POD.
    let (_, state) = lexer.tokenize_line("my $x = 1;", LexState::default());
    assert!(!state.in_doc_comment);
}

#[test]
fn perl_data_section_after_marker_is_data() {
    let perl = lexer("perl");
    let (tokens, state) = perl.tokenize_line("my $x = 1;", LexState::default());
    assert!(!state.perl_data_section);
    assert!(tokens.iter().any(|t| t.kind == TokenKind::PerlScalar));

    let (tokens, state) = perl.tokenize_line("__DATA__", state);
    assert_eq!(
        token_texts("__DATA__", &tokens),
        vec![(TokenKind::PerlDataSection, "__DATA__".to_string())]
    );
    assert!(state.perl_data_section);

    let line = "my $y = 2; $z # not code";
    let (tokens, state) = perl.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::PerlDataSection, line.to_string())]
    );
    assert!(state.perl_data_section);

    // Blank lines keep the data-section state; non-ASCII data too.
    let (tokens, state) = perl.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert!(state.perl_data_section);
    let line = "pod =cut 日本語";
    let (tokens, state) = perl.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::PerlDataSection, line.to_string())]
    );
    assert!(state.perl_data_section);
}

#[test]
fn perl_end_marker_and_leading_or_trailing_text() {
    let perl = lexer("perl");
    let (tokens, state) = perl.tokenize_line("  __END__  ", LexState::default());
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::PerlDataSection);
    assert_eq!(tokens[0].start, 2);
    assert_eq!(tokens[0].end, 11);
    assert!(state.perl_data_section);
    let (tokens, _) = perl.tokenize_line("tail", state);
    assert_eq!(
        token_texts("tail", &tokens),
        vec![(TokenKind::PerlDataSection, "tail".to_string())]
    );

    // Trailing content on the marker line is data too.
    let line = "__DATA__ my $x = 1;";
    let (tokens, state) = perl.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::PerlDataSection, line.to_string())]
    );
    assert!(state.perl_data_section);
}

#[test]
fn perl_data_section_marker_requires_line_start_and_token_boundary() {
    let perl = lexer("perl");
    for line in [
        "my $x = __DATA__;",
        "my $x = __END__;",
        "1; __DATA__",
        "__DATA__foo",
        "__END__bar",
        "foo__DATA__",
        "Foo::__DATA__",
    ] {
        let (_, state) = perl.tokenize_line(line, LexState::default());
        assert!(!state.perl_data_section, "{line}");
    }
}

#[test]
fn perl_data_section_marker_ignored_in_strings_comments_heredocs_pod_and_quotes() {
    let perl = lexer("perl");

    // Multi-line double-quoted string.
    let (_, state) = perl.tokenize_line(r#"my $s = "open"#, LexState::default());
    assert_eq!(state.in_string, Some('"'));
    let (tokens, state) = perl.tokenize_line("__DATA__", state);
    assert!(!state.perl_data_section);
    assert_eq!(state.in_string, Some('"'));
    assert!(tokens.iter().all(|t| t.kind == TokenKind::String));

    // Comment line.
    let (tokens, state) = perl.tokenize_line("# __DATA__", LexState::default());
    assert!(!state.perl_data_section);
    assert_eq!(tokens[0].kind, TokenKind::CommentLine);

    // Heredoc body.
    let (_, state) = perl.tokenize_line("my $x = <<'EOF';", LexState::default());
    assert!(state.heredoc.is_active());
    let (tokens, state) = perl.tokenize_line("__DATA__", state);
    assert!(!state.perl_data_section);
    assert!(state.heredoc.is_active());
    assert!(tokens.iter().all(|t| t.kind == TokenKind::String));

    // POD block.
    let (_, state) = perl.tokenize_line("=pod", LexState::default());
    assert!(state.in_doc_comment);
    let (tokens, state) = perl.tokenize_line("__DATA__", state);
    assert!(!state.perl_data_section);
    assert!(state.in_doc_comment);
    assert_eq!(tokens[0].kind, TokenKind::Comment);

    // Multi-line quote-like literal.
    let (_, state) = perl.tokenize_line("my $q = q{open", LexState::default());
    assert!(state.perl_quote.is_some());
    let (tokens, state) = perl.tokenize_line("__DATA__", state);
    assert!(!state.perl_data_section);
    assert!(state.perl_quote.is_some());
    assert!(tokens.iter().all(|t| t.kind == TokenKind::String));
}

#[test]
fn perl_data_section_control_chars_start_data() {
    let perl = lexer("perl");

    // `^D` / `^Z` anywhere in normal code switches the rest of the line
    // and all following lines to the data section (upstream LexPerl).
    for marker in ['\u{04}', '\u{1a}'] {
        let line = format!("{marker}raw data");
        let (tokens, state) = perl.tokenize_line(&line, LexState::default());
        assert_eq!(tokens.len(), 1, "{marker:?}: {tokens:?}");
        assert_eq!(tokens[0].kind, TokenKind::PerlDataSection);
        assert_eq!(tokens[0].start, 0);
        assert_eq!(tokens[0].end, line.chars().count());
        assert!(state.perl_data_section, "{marker:?}");

        let (tokens, state) = perl.tokenize_line("my $y = 2;", state);
        assert_eq!(
            token_texts("my $y = 2;", &tokens),
            vec![(TokenKind::PerlDataSection, "my $y = 2;".to_string())]
        );
        assert!(state.perl_data_section, "{marker:?}");
    }

    // Code before the control character is tokenized normally; the
    // control character and trailing text become one data token.
    for marker in ['\u{04}', '\u{1a}'] {
        let line = format!("my $x = 1; {marker} tail =cut");
        let (tokens, state) = perl.tokenize_line(&line, LexState::default());
        assert!(state.perl_data_section, "{marker:?}");
        let data = tokens.last().expect("data token");
        assert_eq!(data.kind, TokenKind::PerlDataSection);
        assert_eq!(data.start, line.find(marker).unwrap());
        assert_eq!(data.end, line.chars().count());
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::PerlScalar && &line[t.start..t.end] == "$x"),
            "{marker:?}: {tokens:?}"
        );
    }

    // Reset clears the data section and code is highlighted again.
    let (_, mut state) = perl.tokenize_line("\u{04}", LexState::default());
    assert!(state.perl_data_section);
    state.reset_embedded_code_state();
    assert!(!state.perl_data_section);
    assert_eq!(state, LexState::default());
    let line = "my $x = 1;";
    let (tokens, state) = perl.tokenize_line(line, state);
    assert!(!state.perl_data_section);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::PerlScalar && &line[t.start..t.end] == "$x"),
        "{tokens:?}"
    );
}

#[test]
fn perl_data_section_control_chars_ignored_in_strings_comments_heredocs_pod_and_quotes() {
    let perl = lexer("perl");

    // Single- and double-quoted strings, regex, comment, and quote-like
    // literals on one line keep the control bytes out of data-section
    // handling.
    for line in [
        "my $s = \"a\u{04}b\";",
        "my $s = 'a\u{1a}b';",
        "my $r = m/a\u{04}b/;",
        "my $q = q{a\u{1a}b};",
        "# comment \u{04} \u{1a}",
    ] {
        let (tokens, state) = perl.tokenize_line(line, LexState::default());
        assert!(!state.perl_data_section, "{line:?}: {tokens:?}");
        assert!(
            !tokens.iter().any(|t| t.kind == TokenKind::PerlDataSection),
            "{line:?}: {tokens:?}"
        );
    }

    // Multi-line double-quoted string.
    let (_, state) = perl.tokenize_line("my $s = \"open", LexState::default());
    assert_eq!(state.in_string, Some('"'));
    let (tokens, state) = perl.tokenize_line("\u{04} still string", state);
    assert!(!state.perl_data_section);
    assert_eq!(state.in_string, Some('"'));
    assert!(tokens.iter().all(|t| t.kind == TokenKind::String));

    // Heredoc body.
    let (_, state) = perl.tokenize_line("my $x = <<'EOF';", LexState::default());
    assert!(state.heredoc.is_active());
    let (tokens, state) = perl.tokenize_line("\u{1a} body", state);
    assert!(!state.perl_data_section);
    assert!(state.heredoc.is_active());
    assert!(tokens.iter().all(|t| t.kind == TokenKind::String));

    // POD block.
    let (_, state) = perl.tokenize_line("=pod", LexState::default());
    assert!(state.in_doc_comment);
    let (tokens, state) = perl.tokenize_line("\u{04} pod text", state);
    assert!(!state.perl_data_section);
    assert!(state.in_doc_comment);
    assert_eq!(tokens[0].kind, TokenKind::Comment);

    // Multi-line quote-like literal.
    let (_, state) = perl.tokenize_line("my $q = q{open", LexState::default());
    assert!(state.perl_quote.is_some());
    let (tokens, state) = perl.tokenize_line("\u{1a} still quote", state);
    assert!(!state.perl_data_section);
    assert!(state.perl_quote.is_some());
    assert!(tokens.iter().all(|t| t.kind == TokenKind::String));
}

#[test]
fn perl_data_section_state_resets_for_embedded_markup() {
    let perl = lexer("perl");
    let (_, mut state) = perl.tokenize_line("__DATA__", LexState::default());
    assert!(state.perl_data_section);
    state.reset_embedded_code_state();
    assert!(!state.perl_data_section);
    assert_eq!(state, LexState::default());

    let line = "my $x = 1;";
    let (tokens, state) = perl.tokenize_line(line, state);
    assert!(!state.perl_data_section);
    let texts = token_texts(line, &tokens);
    assert!(
        texts.iter().any(|(kind, _)| *kind == TokenKind::PerlScalar),
        "{texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|(kind, _)| *kind == TokenKind::PerlDataSection),
        "{texts:?}"
    );
}

#[test]
fn perl_data_section_style_matches_upstream_name() {
    let table = crate::style::StyleTable::embedded();
    let perl_styles = table.lexer("perl").expect("perl styles");
    let style = perl_styles
        .style_for_kind(TokenKind::PerlDataSection)
        .expect("perl data section style");
    assert_eq!(style.name, "DATA SECTION");
    assert_eq!(style.fg_color, Some(0x808080));
    assert_eq!(
        perl_styles
            .first_of(TokenKind::PerlDataSection.style_names())
            .map(|style| style.name.as_str()),
        Some("DATA SECTION")
    );
}

#[test]
fn perl_two_part_literals() {
    let lexer = lexer("perl");
    let kinds = tokens_of(&lexer, "$x =~ s/foo/bar/g;");
    assert!(
        kinds.contains(&(TokenKind::String, "s/foo/bar/".to_string())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "tr/a-z/A-Z/;");
    assert!(
        kinds.contains(&(TokenKind::String, "tr/a-z/A-Z/".to_string())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "s{a}{b}");
    assert!(
        kinds.contains(&(TokenKind::String, "s{a}{b}".to_string())),
        "{kinds:?}"
    );
}

#[test]
fn perl_quote_like_single_quote_delimiters_win_over_legacy_package_separator() {
    let perl = lexer("perl");
    for (line, expected_kind, expected_text) in [
        ("my $q = q'foo';", TokenKind::String, "q'foo'"),
        ("my $q = qq'hello';", TokenKind::String, "qq'hello'"),
        ("my $q = qw'foo bar';", TokenKind::String, "qw'foo bar'"),
        ("my $q = qr'foo';", TokenKind::Regex, "qr'foo'"),
        ("my $q = qx'ls';", TokenKind::String, "qx'ls'"),
        ("my $q = m'foo';", TokenKind::Regex, "m'foo'"),
        ("my $q = s'foo'bar';", TokenKind::String, "s'foo'bar'"),
        ("my $q = tr'a-z'A-Z';", TokenKind::String, "tr'a-z'A-Z'"),
        ("my $q = y'a-z'A-Z';", TokenKind::String, "y'a-z'A-Z'"),
    ] {
        let (tokens, state) = perl.tokenize_line(line, LexState::default());
        assert_eq!(state.in_string, None, "{line}");
        let kinds = token_texts(line, &tokens);
        assert!(
            kinds
                .iter()
                .any(|(k, t)| *k == expected_kind && t == expected_text),
            "{line}: {kinds:?}"
        );
    }
    // Legacy package separators on plain identifiers still work.
    assert_eq!(
        token_texts(
            "package Foo'Bar;",
            &perl
                .tokenize_line("package Foo'Bar;", LexState::default())
                .0
        ),
        vec![
            (TokenKind::Keyword, "package".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(
        perl.tokenize_line("package Foo'Bar;", LexState::default())
            .1
            .in_string,
        None
    );
    // A multi-line q'...' literal keeps its state.
    let (tokens, state) = perl.tokenize_line("my $q = q'line1", LexState::default());
    assert_eq!(
        token_texts("my $q = q'line1", &tokens),
        vec![
            (TokenKind::Keyword, "my".to_string()),
            (TokenKind::PerlScalar, "$q".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::String, "q'line1".to_string()),
        ]
    );
    assert!(state.perl_quote.is_some());
    let (tokens, state) = perl.tokenize_line("line2';", state);
    assert_eq!(
        token_texts("line2';", &tokens),
        vec![
            (TokenKind::String, "line2'".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert!(state.perl_quote.is_none());
}

#[test]
fn perl_quote_like_literals() {
    let lexer = lexer("perl");
    let kinds = tokens_of(&lexer, "my $x = q{hello};");
    assert!(
        kinds.contains(&(TokenKind::String, "q{hello}".to_string())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "if ($s =~ m{foo}) { }");
    assert!(
        kinds.contains(&(TokenKind::Regex, "m{foo}".to_string())),
        "{kinds:?}"
    );
}

#[test]
fn perl_variables_use_dedicated_styles() {
    let perl = lexer("perl");
    let kinds = tokens_of(&perl, "my ($scalar, @array, %hash, *glob) = @_;");
    for (kind, text) in [
        (TokenKind::PerlScalar, "$scalar"),
        (TokenKind::PerlArray, "@array"),
        (TokenKind::PerlHash, "%hash"),
        (TokenKind::PerlSymbolTable, "*glob"),
        (TokenKind::PerlArray, "@_"),
    ] {
        assert!(
            kinds.contains(&(kind, text.to_string())),
            "{text}: {kinds:?}"
        );
    }

    // Special variables, array last-index syntax, and package-qualified
    // identifiers follow the upstream LexPerl classification.
    let kinds = tokens_of(
        &perl,
        "my @special = ($_, @_, %ENV, $1, $?, $@, $!, $$, $&, $#array, $Foo::Bar);",
    );
    for (kind, text) in [
        (TokenKind::PerlScalar, "$_"),
        (TokenKind::PerlArray, "@_"),
        (TokenKind::PerlHash, "%ENV"),
        (TokenKind::PerlScalar, "$1"),
        (TokenKind::PerlScalar, "$?"),
        (TokenKind::PerlScalar, "$@"),
        (TokenKind::PerlScalar, "$!"),
        (TokenKind::PerlScalar, "$$"),
        (TokenKind::PerlScalar, "$&"),
        (TokenKind::PerlScalar, "$#array"),
        (TokenKind::PerlScalar, "$Foo::Bar"),
    ] {
        assert!(
            kinds.contains(&(kind, text.to_string())),
            "{text}: {kinds:?}"
        );
    }
    let kinds = tokens_of(
        &perl,
        "my ($Foo::Bar, @Baz::Qux, %Main::Hash, *STDOUT::Handle) = @_;",
    );
    for (kind, text) in [
        (TokenKind::PerlScalar, "$Foo::Bar"),
        (TokenKind::PerlArray, "@Baz::Qux"),
        (TokenKind::PerlHash, "%Main::Hash"),
        (TokenKind::PerlSymbolTable, "*STDOUT::Handle"),
    ] {
        assert!(
            kinds.contains(&(kind, text.to_string())),
            "{text}: {kinds:?}"
        );
    }

    // Bare sigils and `%` / `*` operators are not variables.
    let kinds = tokens_of(&perl, "my $ = 10 % 3 * 2;");
    assert!(
        kinds.contains(&(TokenKind::Operator, "$".to_string())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Operator, "%".to_string())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Operator, "*".to_string())),
        "{kinds:?}"
    );
    assert!(
        !kinds.iter().any(|(kind, _)| matches!(
            kind,
            TokenKind::PerlScalar
                | TokenKind::PerlArray
                | TokenKind::PerlHash
                | TokenKind::PerlSymbolTable
        )),
        "{kinds:?}"
    );
    let kinds = tokens_of(&perl, "$a % $b");
    assert!(
        !kinds
            .iter()
            .any(|(kind, _)| matches!(kind, TokenKind::PerlHash | TokenKind::PerlSymbolTable)),
        "{kinds:?}"
    );
    // `%` / `*` immediately after a closing brace are operators.
    let kinds = tokens_of(&perl, "my $h = $x{$i}%$n;");
    assert!(
        kinds.contains(&(TokenKind::Operator, "%".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::PerlScalar, "$n".into())),
        "{kinds:?}"
    );
    assert!(
        !kinds
            .iter()
            .any(|(kind, text)| *kind == TokenKind::PerlHash && text == "%$n"),
        "{kinds:?}"
    );
    let kinds = tokens_of(&perl, "my $a = $h{k}*$n;");
    assert!(
        kinds.contains(&(TokenKind::Operator, "*".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::PerlScalar, "$n".into())),
        "{kinds:?}"
    );
    // Array dereference sigil is styled like `${...}` / `%{...}`.
    let kinds = tokens_of(&perl, "my @x = @{$ref};");
    assert!(
        kinds.contains(&(TokenKind::PerlArray, "@".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Operator, "{".into())),
        "{kinds:?}"
    );

    let table = crate::style::StyleTable::embedded();
    let perl_styles = table.lexer("perl").expect("perl styles");
    for (kind, name, color) in [
        (TokenKind::PerlScalar, "SCALAR", 0xFF8000),
        (TokenKind::PerlArray, "ARRAY", 0xCF34CF),
        (TokenKind::PerlHash, "HASH", 0x8080C0),
        (TokenKind::PerlSymbolTable, "SYMBOL TABLE", 0xFF0000),
    ] {
        let style = perl_styles.style_for_kind(kind).expect("perl style");
        assert_eq!(style.name, name, "{kind:?}");
        assert_eq!(style.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn perl_legacy_package_separator_variables() {
    let perl = lexer("perl");
    let kinds = tokens_of(
        &perl,
        "my ($Foo'Bar, @Foo'Bar, %Foo'Bar, *Foo'Bar, $Foo'Bar'Baz, $Foo::Bar'Baz) = @_;",
    );
    for (kind, text) in [
        (TokenKind::PerlScalar, "$Foo'Bar"),
        (TokenKind::PerlArray, "@Foo'Bar"),
        (TokenKind::PerlHash, "%Foo'Bar"),
        (TokenKind::PerlSymbolTable, "*Foo'Bar"),
        (TokenKind::PerlScalar, "$Foo'Bar'Baz"),
        (TokenKind::PerlScalar, "$Foo::Bar'Baz"),
    ] {
        assert!(
            kinds.contains(&(kind, text.to_string())),
            "{text}: {kinds:?}"
        );
    }

    // Combined with array last-index, dereference, and leading package
    // separator forms.
    let kinds = tokens_of(
        &perl,
        "my @x = ($#Foo'Bar, @$Foo'Bar, %$Foo::Bar'Baz, *$Main'Glob);",
    );
    for (kind, text) in [
        (TokenKind::PerlScalar, "$#Foo'Bar"),
        (TokenKind::PerlArray, "@$Foo'Bar"),
        (TokenKind::PerlHash, "%$Foo::Bar'Baz"),
        (TokenKind::PerlSymbolTable, "*$Main'Glob"),
    ] {
        assert!(
            kinds.contains(&(kind, text.to_string())),
            "{text}: {kinds:?}"
        );
    }

    // A standalone trailing quote is not part of the variable name.
    let kinds = tokens_of(&perl, "my $x' = 1;");
    assert!(
        kinds.contains(&(TokenKind::PerlScalar, "$x".to_string())),
        "{kinds:?}"
    );
    assert!(
        !kinds
            .iter()
            .any(|(kind, text)| *kind == TokenKind::PerlScalar && text == "$x'"),
        "{kinds:?}"
    );
    let kinds = tokens_of(&perl, "$x = 'str';");
    assert!(
        kinds.contains(&(TokenKind::PerlScalar, "$x".to_string())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::String, "'str'".to_string())),
        "{kinds:?}"
    );

    // Bare package names and qualified identifiers consume the legacy
    // separator too, so no unclosed string state leaks to the next line.
    for line in ["package Foo'Bar;", "use Foo'Bar;", "my $x = Foo'Bar;"] {
        let (tokens, state) = perl.tokenize_line(line, LexState::default());
        assert_eq!(state.in_string, None, "{line}");
        let kinds = token_texts(line, &tokens);
        assert!(
            !kinds
                .iter()
                .any(|(kind, text)| *kind == TokenKind::String && text.starts_with('\'')),
            "{line}: {kinds:?}"
        );
    }
    let (tokens, state) = perl.tokenize_line("my $x' = 1;", LexState::default());
    assert_eq!(
        state.in_string,
        Some('\''),
        "trailing quote still opens a string"
    );
    let kinds = token_texts("my $x' = 1;", &tokens);
    assert!(kinds.contains(&(TokenKind::PerlScalar, "$x".to_string())));

    // The special `$'` scalar remains a single two-character variable.
    let kinds = tokens_of(&perl, "my @s = ($', $x);");
    assert!(
        kinds.contains(&(TokenKind::PerlScalar, "$'".to_string())),
        "{kinds:?}"
    );
}

#[test]
fn perl_variables_not_highlighted_in_literals() {
    let perl = lexer("perl");
    let is_perl_var = |kind: TokenKind| {
        matches!(
            kind,
            TokenKind::PerlScalar
                | TokenKind::PerlArray
                | TokenKind::PerlHash
                | TokenKind::PerlSymbolTable
        )
    };
    let perl_vars = |line: &str| -> Vec<(TokenKind, String)> {
        tokens_of(&perl, line)
            .into_iter()
            .filter(|(kind, _)| is_perl_var(*kind))
            .collect()
    };

    // Comments, strings, quote-like literals, regexes, heredocs, and POD.
    assert!(perl_vars("# $notvar @notarray %nothash *notglob").is_empty());
    assert!(perl_vars("'$notvar @notarray'").is_empty());
    assert!(perl_vars("\"$notvar @notarray %nothash *notglob\"").is_empty());
    assert_eq!(
        perl_vars("my $q = q{$notvar @array};"),
        vec![(TokenKind::PerlScalar, "$q".to_string())]
    );
    assert_eq!(
        perl_vars("my $qq = qq{hello $notvar};"),
        vec![(TokenKind::PerlScalar, "$qq".to_string())]
    );
    assert_eq!(
        perl_vars("$x =~ s/foo/$bar/g;"),
        vec![(TokenKind::PerlScalar, "$x".to_string())]
    );
    assert_eq!(
        perl_vars("my $re = /$notvar\\d+/;"),
        vec![(TokenKind::PerlScalar, "$re".to_string())]
    );
    assert_eq!(
        perl_vars("my $m = m{$notvar};"),
        vec![(TokenKind::PerlScalar, "$m".to_string())]
    );

    let (tokens, state) = perl.tokenize_line("my $x = <<'EOF';", LexState::default());
    assert!(state.heredoc.is_active());
    let vars: Vec<String> = token_texts("my $x = <<'EOF';", &tokens)
        .into_iter()
        .filter(|(kind, _)| is_perl_var(*kind))
        .map(|(_, text)| text)
        .collect();
    assert_eq!(vars, vec!["$x".to_string()]);
    let body = "body $notvar @notarray %nothash";
    let (tokens, state) = perl.tokenize_line(body, state);
    assert!(
        tokens.iter().all(|token| !is_perl_var(token.kind)),
        "{tokens:?}"
    );
    assert_eq!(
        token_texts(body, &tokens),
        vec![(TokenKind::String, body.to_string())]
    );
    let (tokens, state) = perl.tokenize_line("EOF", state);
    assert!(
        tokens.iter().all(|token| !is_perl_var(token.kind)),
        "{tokens:?}"
    );
    assert!(!state.heredoc.is_active());

    let (tokens, state) = perl.tokenize_line("=pod", LexState::default());
    assert_eq!(tokens[0].kind, TokenKind::Comment);
    assert!(state.in_doc_comment);
    let (tokens, state) = perl.tokenize_line("my $notvar = @notarray;", state);
    assert!(
        tokens.iter().all(|token| !is_perl_var(token.kind)),
        "{tokens:?}"
    );
    let (tokens, state) = perl.tokenize_line("=cut", state);
    assert_eq!(tokens[0].kind, TokenKind::Comment);
    assert!(!state.in_doc_comment);
    let kinds = tokens_of(&perl, "my $y = 1;");
    assert!(kinds.contains(&(TokenKind::PerlScalar, "$y".to_string())));
}

#[test]
fn perl_interpolated_variables_in_strings_and_backticks() {
    let perl = lexer("perl");
    let is_interpolated = |kind: TokenKind| {
        matches!(
            kind,
            TokenKind::PerlVarInString
                | TokenKind::PerlVarInBackticks
                | TokenKind::PerlVarInHeredocDoubleQuote
                | TokenKind::PerlVarInHeredocBacktick
                | TokenKind::PerlVarInStringQq
                | TokenKind::PerlVarInStringQx
                | TokenKind::PerlVarInStringQr
                | TokenKind::PerlVarInRegex
                | TokenKind::PerlVarInRegexSubstitution
        )
    };
    let vars = |line: &str| -> Vec<(TokenKind, String)> {
        tokens_of(&perl, line)
            .into_iter()
            .filter(|(kind, _)| is_interpolated(*kind))
            .collect()
    };

    assert_eq!(
        vars(r#"my $s = "hello $name and @items and $1 $? $_ ${braced} $#array @$ref $^W";"#),
        vec![
            (TokenKind::PerlVarInString, "$name".to_string()),
            (TokenKind::PerlVarInString, "@items".to_string()),
            (TokenKind::PerlVarInString, "$1".to_string()),
            (TokenKind::PerlVarInString, "$?".to_string()),
            (TokenKind::PerlVarInString, "$_".to_string()),
            (TokenKind::PerlVarInString, "${braced}".to_string()),
            (TokenKind::PerlVarInString, "$#array".to_string()),
            (TokenKind::PerlVarInString, "@$ref".to_string()),
            (TokenKind::PerlVarInString, "$^W".to_string()),
        ]
    );
    // `%hash` and `*glob` are not interpolated in double-quoted strings.
    assert_eq!(
        vars(r#"my $s = "%nothash *notglob";"#),
        Vec::<(TokenKind, String)>::new()
    );
    // Escapes: `\$` is literal, `\\$` interpolates.
    assert_eq!(
        vars(r#"my $s = "cost \$notvar and $real";"#),
        vec![(TokenKind::PerlVarInString, "$real".to_string())]
    );
    assert_eq!(
        vars(r#"my $s = "\\$real";"#),
        vec![(TokenKind::PerlVarInString, "$real".to_string())]
    );
    // A trailing sigil before the closing quote is not a variable.
    assert_eq!(
        vars(r#"my $s = "trailing $";"#),
        Vec::<(TokenKind, String)>::new()
    );
    // Single-quoted strings are not interpolated.
    assert_eq!(
        vars(r#"my $s = 'single $notvar @nope';"#),
        Vec::<(TokenKind, String)>::new()
    );
    // Multiline double-quoted strings keep interpolating.
    let line1 = r#"my $s = "hello $name"#;
    let (tokens, state) = perl.tokenize_line(line1, LexState::default());
    assert_eq!(state.in_string, Some('"'));
    assert!(
        token_texts(line1, &tokens).contains(&(TokenKind::PerlVarInString, "$name".to_string()))
    );
    let line2 = r#"and @more";"#;
    let (tokens, state) = perl.tokenize_line(line2, state);
    assert_eq!(state.in_string, None);
    assert!(
        token_texts(line2, &tokens).contains(&(TokenKind::PerlVarInString, "@more".to_string()))
    );

    // Backticks use VAR IN BACKTICKS.
    assert_eq!(
        vars(r#"my $out = `echo $dir $1`;"#),
        vec![
            (TokenKind::PerlVarInBackticks, "$dir".to_string()),
            (TokenKind::PerlVarInBackticks, "$1".to_string()),
        ]
    );
    assert_eq!(
        vars(r#"my $out = `echo \$notvar`;"#),
        Vec::<(TokenKind, String)>::new()
    );
}

#[test]
fn perl_interpolated_variables_in_heredocs() {
    let perl = lexer("perl");
    let is_interpolated = |kind: TokenKind| {
        matches!(
            kind,
            TokenKind::PerlVarInString
                | TokenKind::PerlVarInBackticks
                | TokenKind::PerlVarInHeredocDoubleQuote
                | TokenKind::PerlVarInHeredocBacktick
                | TokenKind::PerlVarInStringQq
                | TokenKind::PerlVarInStringQx
                | TokenKind::PerlVarInStringQr
                | TokenKind::PerlVarInRegex
                | TokenKind::PerlVarInRegexSubstitution
        )
    };

    // Unquoted and double-quoted heredocs interpolate.
    for opener in [r#"my $x = <<EOF;"#, r#"my $x = <<"EOF";"#] {
        let (_, state) = perl.tokenize_line(opener, LexState::default());
        assert!(state.heredoc.is_active(), "{opener}");
        let body = r#"hello $name and @items and $1 and %nothash"#;
        let (tokens, state) = perl.tokenize_line(body, state);
        assert_eq!(
            token_texts(body, &tokens),
            vec![
                (TokenKind::String, "hello ".to_string()),
                (TokenKind::PerlVarInHeredocDoubleQuote, "$name".to_string()),
                (TokenKind::String, " and ".to_string()),
                (TokenKind::PerlVarInHeredocDoubleQuote, "@items".to_string()),
                (TokenKind::String, " and ".to_string()),
                (TokenKind::PerlVarInHeredocDoubleQuote, "$1".to_string()),
                (TokenKind::String, " and %nothash".to_string()),
            ],
            "{body}"
        );
        let (_, state) = perl.tokenize_line("EOF", state);
        assert!(!state.heredoc.is_active());
    }

    // Backtick heredocs use VAR IN HEREDOC BACKTICK.
    let (_, state) = perl.tokenize_line(r#"my $x = <<`EOF`;"#, LexState::default());
    assert!(state.heredoc.is_active());
    let body = r#"out $file"#;
    let (tokens, state) = perl.tokenize_line(body, state);
    assert_eq!(
        token_texts(body, &tokens),
        vec![
            (TokenKind::String, "out ".to_string()),
            (TokenKind::PerlVarInHeredocBacktick, "$file".to_string()),
        ]
    );
    let (_, state) = perl.tokenize_line("EOF", state);
    assert!(!state.heredoc.is_active());

    // Single-quoted heredocs are not interpolated.
    let (_, state) = perl.tokenize_line(r#"my $x = <<'EOF';"#, LexState::default());
    assert!(state.heredoc.is_active());
    let body = r#"body $notvar @notarray %nothash"#;
    let (tokens, state) = perl.tokenize_line(body, state);
    assert_eq!(
        token_texts(body, &tokens),
        vec![(TokenKind::String, body.to_string())]
    );
    assert!(
        tokens.iter().all(|token| !is_interpolated(token.kind)),
        "{tokens:?}"
    );
    let (_, state) = perl.tokenize_line("EOF", state);
    assert!(!state.heredoc.is_active());
}

#[test]
fn perl_quote_like_interpolated_variables() {
    let perl = lexer("perl");
    let is_interpolated = |kind: TokenKind| {
        matches!(
            kind,
            TokenKind::PerlVarInString
                | TokenKind::PerlVarInBackticks
                | TokenKind::PerlVarInHeredocDoubleQuote
                | TokenKind::PerlVarInHeredocBacktick
                | TokenKind::PerlVarInStringQq
                | TokenKind::PerlVarInStringQx
                | TokenKind::PerlVarInStringQr
                | TokenKind::PerlVarInRegex
                | TokenKind::PerlVarInRegexSubstitution
        )
    };
    let vars = |line: &str| -> Vec<(TokenKind, String)> {
        tokens_of(&perl, line)
            .into_iter()
            .filter(|(kind, _)| is_interpolated(*kind))
            .collect()
    };

    // Non-interpolating quote-like literals.
    assert_eq!(vars("my $q = q{hi $name};"), Vec::new());
    assert_eq!(vars("my $qw = qw($name @items);"), Vec::new());
    assert_eq!(vars("my $tr = tr/a-z/$foo/;"), Vec::new());
    // `qq` and `qx` interpolate.
    assert_eq!(
        vars("my $qq = qq{hi $name @vals};"),
        vec![
            (TokenKind::PerlVarInStringQq, "$name".to_string()),
            (TokenKind::PerlVarInStringQq, "@vals".to_string()),
        ]
    );
    assert_eq!(
        vars(r#"my $qq = qq{hi \$notvar $name};"#),
        vec![(TokenKind::PerlVarInStringQq, "$name".to_string())]
    );
    assert_eq!(
        vars("my $qx = qx{ls $dir $1};"),
        vec![
            (TokenKind::PerlVarInStringQx, "$dir".to_string()),
            (TokenKind::PerlVarInStringQx, "$1".to_string()),
        ]
    );
    assert_eq!(
        vars(r#"my $qr = qr/^$prefix\d+$/;"#),
        vec![(TokenKind::PerlVarInStringQr, "$prefix".to_string())]
    );
    assert_eq!(vars("my $qr = qr'^$notvar';"), Vec::new());
    // Regex match interpolation, including `$` at the end staying literal.
    assert_eq!(
        vars(r#"my $m = m{^$prefix\d+$};"#),
        vec![(TokenKind::PerlVarInRegex, "$prefix".to_string())]
    );
    assert_eq!(
        vars(r#"my $re = /^$prefix\d+$/;"#),
        vec![(TokenKind::PerlVarInRegex, "$prefix".to_string())]
    );
    assert_eq!(vars(r#"my $re = /foo$/;"#), Vec::new());
    // Substitution patterns and replacements interpolate.
    assert_eq!(
        vars(r#"$x =~ s/$pat/$rep/g;"#),
        vec![
            (TokenKind::PerlVarInRegexSubstitution, "$pat".to_string()),
            (TokenKind::PerlVarInRegexSubstitution, "$rep".to_string()),
        ]
    );
    assert_eq!(
        vars(r#"my $x = s{foo}{$bar};"#),
        vec![(TokenKind::PerlVarInRegexSubstitution, "$bar".to_string())]
    );
    // Variable-free substitutions stay one token.
    let kinds = tokens_of(&perl, "s{a}{b}");
    assert!(
        kinds.contains(&(TokenKind::String, "s{a}{b}".to_string())),
        "{kinds:?}"
    );
    // Escaped delimiters do not close a quote-like literal early.
    assert_eq!(
        vars(r#"my $qq = qq{a \} $name};"#),
        vec![(TokenKind::PerlVarInStringQq, "$name".to_string())]
    );
}

#[test]
fn perl_multiline_quote_like_literals_keep_state() {
    let perl = lexer("perl");
    for (word, kind) in [
        ("q", TokenKind::String),
        ("qq", TokenKind::String),
        ("qw", TokenKind::String),
        ("qr", TokenKind::Regex),
        ("qx", TokenKind::String),
        ("m", TokenKind::Regex),
    ] {
        let line1 = format!("my $x = {word}{{line1");
        let (tokens, state) = perl.tokenize_line(&line1, LexState::default());
        assert!(state.perl_quote.is_some(), "{word}: {state:?}");
        assert!(
            token_texts(&line1, &tokens).contains(&(kind, format!("{word}{{line1"))),
            "{word}: {tokens:?}"
        );
        let line2 = "line2};";
        let (tokens, state) = perl.tokenize_line(line2, state);
        assert!(state.perl_quote.is_none(), "{word}: {state:?}");
        let texts = token_texts(line2, &tokens);
        assert!(
            texts.contains(&(kind, "line2}".to_string())),
            "{word}: {texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::Operator, ";".to_string())),
            "{word}: {texts:?}"
        );
    }
}

#[test]
fn perl_multiline_quote_like_nesting_escapes_and_interpolation() {
    let perl = lexer("perl");
    // Bracket nesting spans lines; interpolation splits continuation lines.
    let (tokens, state) = perl.tokenize_line("my $s = qq{outer {", LexState::default());
    assert!(state.perl_quote.is_some());
    assert!(tokens.iter().any(|t| t.kind == TokenKind::String));
    let line2 = "inner $name }";
    let (tokens, state) = perl.tokenize_line(line2, state);
    assert!(
        state.perl_quote.is_some(),
        "nested open brace keeps literal open"
    );
    assert_eq!(
        token_texts(line2, &tokens),
        vec![
            (TokenKind::String, "inner ".to_string()),
            (TokenKind::PerlVarInStringQq, "$name".to_string()),
            (TokenKind::String, " }".to_string()),
        ]
    );
    let line3 = "end} tail;";
    let (tokens, state) = perl.tokenize_line(line3, state);
    assert!(state.perl_quote.is_none());
    let texts = token_texts(line3, &tokens);
    assert!(
        texts.contains(&(TokenKind::String, "end}".to_string())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::Operator, ";".to_string())),
        "{texts:?}"
    );

    // Escaped delimiters do not close or open nested delimiters.
    let (_, state) = perl.tokenize_line(r"my $s = qq{hello \}", LexState::default());
    assert!(state.perl_quote.is_some());
    let line = "world} tail;";
    let (tokens, state) = perl.tokenize_line(line, state);
    assert!(state.perl_quote.is_none());
    assert!(
        token_texts(line, &tokens).contains(&(TokenKind::String, "world}".to_string())),
        "{tokens:?}"
    );
    let (_, state) = perl.tokenize_line(r"my $s = q{a \{", LexState::default());
    assert!(state.perl_quote.is_some());
    let line = "b} tail;";
    let (tokens, state) = perl.tokenize_line(line, state);
    assert!(
        state.perl_quote.is_none(),
        "escaped open brace does not nest"
    );
    assert!(
        token_texts(line, &tokens).contains(&(TokenKind::String, "b}".to_string())),
        "{tokens:?}"
    );

    // Non-interpolating forms keep the text literal on continuation lines.
    let (_, state) = perl.tokenize_line("my $q = q{literal $x", LexState::default());
    assert!(state.perl_quote.is_some());
    let line = "still $y and @z};";
    let (tokens, state) = perl.tokenize_line(line, state);
    assert!(state.perl_quote.is_none());
    let texts = token_texts(line, &tokens);
    assert!(
        texts.contains(&(TokenKind::String, "still $y and @z}".to_string())),
        "{texts:?}"
    );
    assert!(
        texts.iter().all(|(kind, _)| !matches!(
            kind,
            TokenKind::PerlVarInString | TokenKind::PerlScalar | TokenKind::PerlArray
        )),
        "{texts:?}"
    );
}

#[test]
fn perl_multiline_two_part_quote_like_literals() {
    let perl = lexer("perl");
    // Same delimiter: the first part closes at end of line and the
    // replacement continues on the next line.
    let line1 = "$x =~ s/foo/";
    let (tokens, state) = perl.tokenize_line(line1, LexState::default());
    assert!(state.perl_quote.is_some());
    assert!(
        token_texts(line1, &tokens).contains(&(TokenKind::String, "s/foo/".to_string())),
        "{tokens:?}"
    );
    let line2 = "bar/g;";
    let (tokens, state) = perl.tokenize_line(line2, state);
    assert!(state.perl_quote.is_none());
    let texts = token_texts(line2, &tokens);
    assert!(
        texts.contains(&(TokenKind::String, "bar/".to_string())),
        "{texts:?}"
    );

    // Bracketed first part closed at end of line: the second delimiter
    // is taken from the next line.
    let line1 = "$x =~ s{foo}";
    let (tokens, state) = perl.tokenize_line(line1, LexState::default());
    assert!(state.perl_quote.is_some());
    assert!(
        token_texts(line1, &tokens).contains(&(TokenKind::String, "s{foo}".to_string())),
        "{tokens:?}"
    );
    let line2 = "{bar}g;";
    let (tokens, state) = perl.tokenize_line(line2, state);
    assert!(state.perl_quote.is_none());
    assert!(
        token_texts(line2, &tokens).contains(&(TokenKind::String, "{bar}".to_string())),
        "{tokens:?}"
    );

    // Both parts span multiple lines.
    let (_, state) = perl.tokenize_line("my $x = s{first", LexState::default());
    assert!(state.perl_quote.is_some());
    let line2 = "part}";
    let (tokens, state) = perl.tokenize_line(line2, state);
    assert!(state.perl_quote.is_some(), "awaiting second delimiter");
    assert!(
        token_texts(line2, &tokens).contains(&(TokenKind::String, "part}".to_string())),
        "{tokens:?}"
    );
    let line3 = "{second";
    let (tokens, state) = perl.tokenize_line(line3, state);
    assert!(state.perl_quote.is_some());
    assert!(
        token_texts(line3, &tokens).contains(&(TokenKind::String, "{second".to_string())),
        "{tokens:?}"
    );
    let line4 = "part};";
    let (tokens, state) = perl.tokenize_line(line4, state);
    assert!(state.perl_quote.is_none());
    let texts = token_texts(line4, &tokens);
    assert!(
        texts.contains(&(TokenKind::String, "part}".to_string())),
        "{texts:?}"
    );

    // Substitution patterns and replacements interpolate across lines.
    let sub_vars = |line: &str, tokens: &[Token]| -> Vec<(TokenKind, String)> {
        token_texts(line, tokens)
            .into_iter()
            .filter(|(kind, _)| *kind == TokenKind::PerlVarInRegexSubstitution)
            .collect()
    };
    let line1 = "$x =~ s/$pat/";
    let (tokens, state) = perl.tokenize_line(line1, LexState::default());
    assert!(state.perl_quote.is_some());
    assert_eq!(
        sub_vars(line1, &tokens),
        vec![(TokenKind::PerlVarInRegexSubstitution, "$pat".to_string())]
    );
    let line2 = "$rep/g;";
    let (tokens, state) = perl.tokenize_line(line2, state);
    assert!(state.perl_quote.is_none());
    assert_eq!(
        sub_vars(line2, &tokens),
        vec![(TokenKind::PerlVarInRegexSubstitution, "$rep".to_string())]
    );

    // tr / y do not interpolate and also continue across lines.
    for op in ["tr", "y"] {
        let line1 = format!("{op}/a-z/");
        let (tokens, state) = perl.tokenize_line(&line1, LexState::default());
        assert!(state.perl_quote.is_some(), "{op}: {state:?}");
        assert!(
            token_texts(&line1, &tokens).contains(&(TokenKind::String, format!("{op}/a-z/"))),
            "{op}: {tokens:?}"
        );
        let line2 = "A-Z/;";
        let (tokens, state) = perl.tokenize_line(line2, state);
        assert!(state.perl_quote.is_none(), "{op}: {state:?}");
        let texts = token_texts(line2, &tokens);
        assert!(
            texts.contains(&(TokenKind::String, "A-Z/".to_string())),
            "{op}: {texts:?}"
        );
        assert!(
            texts
                .iter()
                .all(|(kind, _)| *kind != TokenKind::PerlVarInRegexSubstitution),
            "{op}: {texts:?}"
        );
    }
}

#[test]
fn perl_two_part_literal_comments_between_delimiters() {
    let perl = lexer("perl");
    for op in ["s", "tr", "y"] {
        // Same-line comment after the first part; second part on next line.
        let line1 = format!("$x =~ {op}{{foo}} # note");
        let (tokens, state) = perl.tokenize_line(&line1, LexState::default());
        assert!(state.perl_quote.is_some(), "{op}: {state:?}");
        let texts = token_texts(&line1, &tokens);
        assert!(
            texts.contains(&(TokenKind::String, format!("{op}{{foo}}"))),
            "{op}: {texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::CommentLine, "# note".to_string())),
            "{op}: {texts:?}"
        );
        let line2 = "{bar};";
        let (tokens, state) = perl.tokenize_line(line2, state);
        assert!(state.perl_quote.is_none(), "{op}: {state:?}");
        let texts = token_texts(line2, &tokens);
        assert!(
            texts.contains(&(TokenKind::String, "{bar}".to_string())),
            "{op}: {texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::Operator, ";".to_string())),
            "{op}: {texts:?}"
        );

        // Comment-only and blank lines between the two parts stay in the
        // awaiting-second-delimiter state.
        let line1 = format!("{op}{{foo}}");
        let (_, state) = perl.tokenize_line(&line1, LexState::default());
        assert!(state.perl_quote.is_some(), "{op}: {state:?}");
        let comment1 = "# first comment";
        let (tokens, state) = perl.tokenize_line(comment1, state);
        assert_eq!(
            token_texts(comment1, &tokens),
            vec![(TokenKind::CommentLine, comment1.to_string())],
            "{op}"
        );
        assert!(state.perl_quote.is_some(), "{op}: {state:?}");
        let (tokens, state) = perl.tokenize_line("   ", state);
        assert!(tokens.is_empty(), "{op}: {tokens:?}");
        assert!(state.perl_quote.is_some(), "{op}: {state:?}");
        let comment2 = "  # second comment";
        let (tokens, state) = perl.tokenize_line(comment2, state);
        assert_eq!(
            token_texts(comment2, &tokens),
            vec![(TokenKind::CommentLine, "# second comment".to_string())],
            "{op}"
        );
        assert!(state.perl_quote.is_some(), "{op}: {state:?}");
        let line2 = "{bar}";
        let (tokens, state) = perl.tokenize_line(line2, state);
        assert!(state.perl_quote.is_none(), "{op}: {state:?}");
        assert_eq!(
            token_texts(line2, &tokens),
            vec![(TokenKind::String, "{bar}".to_string())],
            "{op}"
        );
    }

    // Comments between multiline parts preserve interpolation in the
    // second part.
    let line1 = "my $x = s{first";
    let (_, state) = perl.tokenize_line(line1, LexState::default());
    assert!(state.perl_quote.is_some());
    let line2 = "part} # comment";
    let (tokens, state) = perl.tokenize_line(line2, state);
    assert!(state.perl_quote.is_some());
    assert_eq!(
        token_texts(line2, &tokens),
        vec![
            (TokenKind::String, "part}".to_string()),
            (TokenKind::CommentLine, "# comment".to_string()),
        ]
    );
    let line3 = "{$replacement}";
    let (tokens, state) = perl.tokenize_line(line3, state);
    assert!(state.perl_quote.is_none());
    assert_eq!(
        token_texts(line3, &tokens),
        vec![
            (TokenKind::String, "{".to_string()),
            (
                TokenKind::PerlVarInRegexSubstitution,
                "$replacement".to_string()
            ),
            (TokenKind::String, "}".to_string()),
        ]
    );

    // `#` without preceding whitespace is the second delimiter, matching
    // Perl and upstream LexPerl (`s{foo}#bar#`).
    let line = "s{foo}#bar#";
    let (tokens, state) = perl.tokenize_line(line, LexState::default());
    assert!(state.perl_quote.is_none());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, "s{foo}#bar#".to_string())]
    );

    // With an unpaired delimiter, `#` after the first part is replacement
    // text, not a comment (`s/foo/ # note` continues as the replacement).
    let line1 = "s/foo/ # note";
    let (tokens, state) = perl.tokenize_line(line1, LexState::default());
    assert!(state.perl_quote.is_some());
    assert_eq!(
        token_texts(line1, &tokens),
        vec![(TokenKind::String, "s/foo/ # note".to_string())]
    );
    let line2 = "bar/;";
    let (tokens, state) = perl.tokenize_line(line2, state);
    assert!(state.perl_quote.is_none());
    assert!(
        token_texts(line2, &tokens).contains(&(TokenKind::String, "bar/".to_string())),
        "{tokens:?}"
    );
}

#[test]
fn perl_multiple_heredocs_on_same_line_process_in_order() {
    let perl = lexer("perl");
    let line = "my ($a, $b) = (<<A, <<B);";
    let (tokens, state) = perl.tokenize_line(line, LexState::default());
    let texts = token_texts(line, &tokens);
    for opener in ["<<A", "<<B"] {
        assert!(
            texts.contains(&(TokenKind::Operator, opener.to_string())),
            "{opener}: {texts:?}"
        );
    }
    assert!(state.heredoc.is_active());
    assert!(!state.perl_heredoc_queue.is_empty());
    assert!(state.bash_heredoc_queue.is_empty());

    let body_a = "first $x";
    let (tokens, state) = perl.tokenize_line(body_a, state);
    assert_eq!(
        token_texts(body_a, &tokens),
        vec![
            (TokenKind::String, "first ".to_string()),
            (TokenKind::PerlVarInHeredocDoubleQuote, "$x".to_string()),
        ]
    );
    assert!(state.heredoc.is_active());
    assert!(!state.perl_heredoc_queue.is_empty());

    let (tokens, state) = perl.tokenize_line("A", state);
    assert_eq!(
        token_texts("A", &tokens),
        vec![(TokenKind::String, "A".to_string())]
    );
    assert!(state.heredoc.is_active(), "B is promoted");
    assert!(state.perl_heredoc_queue.is_empty());

    let body_b = "second $y";
    let (tokens, state) = perl.tokenize_line(body_b, state);
    assert_eq!(
        token_texts(body_b, &tokens),
        vec![
            (TokenKind::String, "second ".to_string()),
            (TokenKind::PerlVarInHeredocDoubleQuote, "$y".to_string()),
        ]
    );
    let (tokens, state) = perl.tokenize_line("B", state);
    assert_eq!(
        token_texts("B", &tokens),
        vec![(TokenKind::String, "B".to_string())]
    );
    assert!(!state.heredoc.is_active());
    assert!(state.perl_heredoc_queue.is_empty());
    assert_eq!(state, LexState::default());

    // Quoted and backtick styles are preserved per queued heredoc.
    let line = r#"print <<A, <<'B', <<`C`;"#;
    let (_, state) = perl.tokenize_line(line, LexState::default());
    assert!(state.heredoc.is_active());
    assert!(!state.perl_heredoc_queue.is_empty());
    let body_a = "alpha $a";
    let (tokens, state) = perl.tokenize_line(body_a, state);
    assert_eq!(
        token_texts(body_a, &tokens),
        vec![
            (TokenKind::String, "alpha ".to_string()),
            (TokenKind::PerlVarInHeredocDoubleQuote, "$a".to_string()),
        ]
    );
    let (_, state) = perl.tokenize_line("A", state);
    assert!(state.heredoc.is_active(), "single-quoted B is promoted");
    assert!(!state.perl_heredoc_queue.is_empty());

    let body_b = "beta $b";
    let (tokens, state) = perl.tokenize_line(body_b, state);
    assert_eq!(
        token_texts(body_b, &tokens),
        vec![(TokenKind::String, body_b.to_string())]
    );
    assert!(
        tokens
            .iter()
            .all(|token| !matches!(token.kind, TokenKind::PerlVarInHeredocDoubleQuote)),
        "{tokens:?}"
    );
    let (_, state) = perl.tokenize_line("B", state);
    assert!(state.heredoc.is_active(), "backtick C is promoted");
    assert!(state.perl_heredoc_queue.is_empty());

    let body_c = "gamma $c";
    let (tokens, state) = perl.tokenize_line(body_c, state);
    assert_eq!(
        token_texts(body_c, &tokens),
        vec![
            (TokenKind::String, "gamma ".to_string()),
            (TokenKind::PerlVarInHeredocBacktick, "$c".to_string()),
        ]
    );
    let (tokens, state) = perl.tokenize_line("C", state);
    assert_eq!(
        token_texts("C", &tokens),
        vec![(TokenKind::String, "C".to_string())]
    );
    assert!(!state.heredoc.is_active());
    assert!(state.perl_heredoc_queue.is_empty());
    assert_eq!(state, LexState::default());

    // A single heredoc still uses the active state without queueing.
    let (_, state) = perl.tokenize_line("my $x = <<'EOF';", LexState::default());
    assert!(state.heredoc.is_active());
    assert!(state.perl_heredoc_queue.is_empty());
    let (_, state) = perl.tokenize_line("EOF", state);
    assert!(!state.heredoc.is_active());
    assert!(state.perl_heredoc_queue.is_empty());

    // Resetting embedded state clears any queued Perl heredocs.
    let (_, state) = perl.tokenize_line("print <<A, <<B;", LexState::default());
    assert!(state.heredoc.is_active());
    assert!(!state.perl_heredoc_queue.is_empty());
    let (_, mut state) = perl.tokenize_line("body A", state);
    assert!(!state.perl_heredoc_queue.is_empty());
    state.reset_embedded_code_state();
    assert!(!state.heredoc.is_active());
    assert!(state.perl_heredoc_queue.is_empty());
    assert_eq!(state, LexState::default());
}

#[test]
fn perl_multiline_quote_like_state_resets_for_embedded_markup() {
    let perl = lexer("perl");
    let (_, mut state) = perl.tokenize_line("my $x = q{open", LexState::default());
    assert!(state.perl_quote.is_some());
    state.reset_embedded_code_state();
    assert!(state.perl_quote.is_none());
    let line = "my $y = 1;";
    let (tokens, state) = perl.tokenize_line(line, state);
    assert!(state.perl_quote.is_none());
    let texts = token_texts(line, &tokens);
    assert!(
        texts.iter().any(|(kind, _)| *kind == TokenKind::PerlScalar),
        "{texts:?}"
    );
}

#[test]
fn perl_legacy_package_separator_interpolated_variables() {
    let perl = lexer("perl");
    let is_interpolated = |kind: TokenKind| {
        matches!(
            kind,
            TokenKind::PerlVarInString
                | TokenKind::PerlVarInBackticks
                | TokenKind::PerlVarInHeredocDoubleQuote
                | TokenKind::PerlVarInHeredocBacktick
                | TokenKind::PerlVarInStringQq
                | TokenKind::PerlVarInStringQx
                | TokenKind::PerlVarInStringQr
                | TokenKind::PerlVarInRegex
                | TokenKind::PerlVarInRegexSubstitution
        )
    };
    let vars = |line: &str| -> Vec<(TokenKind, String)> {
        tokens_of(&perl, line)
            .into_iter()
            .filter(|(kind, _)| is_interpolated(*kind))
            .collect()
    };

    assert_eq!(
        vars(r#"my $s = "hi $Foo'Bar and @Baz'Qux'Zed and $Foo::Bar";"#),
        vec![
            (TokenKind::PerlVarInString, "$Foo'Bar".to_string()),
            (TokenKind::PerlVarInString, "@Baz'Qux'Zed".to_string()),
            (TokenKind::PerlVarInString, "$Foo::Bar".to_string()),
        ]
    );
    // A trailing quote inside a double-quoted string stays literal.
    assert_eq!(
        vars(r#"my $s = "$x' tail";"#),
        vec![(TokenKind::PerlVarInString, "$x".to_string())]
    );
    assert_eq!(
        vars("my $qq = qq{$Foo'Bar'Baz};"),
        vec![(TokenKind::PerlVarInStringQq, "$Foo'Bar'Baz".to_string())]
    );
    assert_eq!(
        vars("my $qx = qx{ls $Foo'Bar};"),
        vec![(TokenKind::PerlVarInStringQx, "$Foo'Bar".to_string())]
    );
    assert_eq!(
        vars(r"my $qr = qr/^$Foo'Bar\d+$/;"),
        vec![(TokenKind::PerlVarInStringQr, "$Foo'Bar".to_string())]
    );
    assert_eq!(
        vars("my $m = m{^$Foo'Bar$};"),
        vec![(TokenKind::PerlVarInRegex, "$Foo'Bar".to_string())]
    );
    assert_eq!(
        vars("my $re = /^$Foo'Bar$/;"),
        vec![(TokenKind::PerlVarInRegex, "$Foo'Bar".to_string())]
    );
    assert_eq!(
        vars("$x =~ s/$Foo'Bar/$Baz'Qux/g;"),
        vec![
            (
                TokenKind::PerlVarInRegexSubstitution,
                "$Foo'Bar".to_string()
            ),
            (
                TokenKind::PerlVarInRegexSubstitution,
                "$Baz'Qux".to_string()
            ),
        ]
    );

    // Heredoc bodies interpolate the legacy package separator.
    let (_, state) = perl.tokenize_line(r#"my $x = <<EOF;"#, LexState::default());
    assert!(state.heredoc.is_active());
    let body = r#"hello $Foo'Bar and @Baz'Qux"#;
    let (tokens, state) = perl.tokenize_line(body, state);
    assert_eq!(
        token_texts(body, &tokens),
        vec![
            (TokenKind::String, "hello ".to_string()),
            (
                TokenKind::PerlVarInHeredocDoubleQuote,
                "$Foo'Bar".to_string()
            ),
            (TokenKind::String, " and ".to_string()),
            (
                TokenKind::PerlVarInHeredocDoubleQuote,
                "@Baz'Qux".to_string()
            ),
        ]
    );
    let (_, state) = perl.tokenize_line("EOF", state);
    assert!(!state.heredoc.is_active());

    // Non-interpolating forms keep the text literal.
    assert_eq!(vars("my $q = q{$Foo'Bar};"), Vec::new());
    assert_eq!(vars("my $qw = qw($Foo'Bar);"), Vec::new());
    let (_, state) = perl.tokenize_line(r#"my $x = <<'EOF';"#, LexState::default());
    let (tokens, _) = perl.tokenize_line("body $Foo'Bar", state);
    assert!(
        tokens.iter().all(|token| !is_interpolated(token.kind)),
        "{tokens:?}"
    );

    // When `'` is the active string delimiter it closes the literal rather
    // than extending the interpolated variable.
    assert_eq!(
        vars("my $s = qq'$Foo';"),
        vec![(TokenKind::PerlVarInStringQq, "$Foo".to_string())]
    );
}

#[test]
fn perl_interpolated_variable_styles_match_upstream_names() {
    let table = crate::style::StyleTable::embedded();
    let perl_styles = table.lexer("perl").expect("perl styles");
    for (kind, name, color) in [
        (TokenKind::PerlVarInString, "VAR IN STRING", 0x808080),
        (TokenKind::PerlVarInBackticks, "VAR IN BACKTICKS", 0xFFFF00),
        (
            TokenKind::PerlVarInHeredocDoubleQuote,
            "VAR IN HEREDOC DOUBLEQUOTE",
            0x7F007F,
        ),
        (
            TokenKind::PerlVarInHeredocBacktick,
            "VAR IN HEREDOC BACKTICK",
            0x8000FF,
        ),
        (TokenKind::PerlVarInStringQq, "VAR IN STRING QQ", 0x804080),
        (TokenKind::PerlVarInStringQx, "VAR IN STRING QX", 0x8000FF),
        (TokenKind::PerlVarInStringQr, "VAR IN STRING QR", 0x8080FF),
        (TokenKind::PerlVarInRegex, "VAR IN REGEX", 0x8080FF),
        (
            TokenKind::PerlVarInRegexSubstitution,
            "VAR IN REGEX SUBSTITUTION",
            0x8080C0,
        ),
    ] {
        let style = perl_styles.style_for_kind(kind).expect("perl style");
        assert_eq!(style.name, name, "{kind:?}");
        assert_eq!(style.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn perl_variables_do_not_change_other_languages() {
    let ruby = lexer("ruby");
    let kinds = tokens_of(&ruby, "$global = 1");
    assert!(kinds.contains(&(TokenKind::Global, "$global".to_string())));
    assert!(!kinds.iter().any(|(kind, _)| matches!(
        kind,
        TokenKind::PerlScalar
            | TokenKind::PerlArray
            | TokenKind::PerlHash
            | TokenKind::PerlSymbolTable
    )));

    let php = lexer("php");
    let kinds = tokens_of(&php, "<?php $var = 1; ?>");
    assert!(kinds.contains(&(TokenKind::Variable, "$var".to_string())));
    assert!(!kinds.iter().any(|(kind, _)| matches!(
        kind,
        TokenKind::PerlScalar
            | TokenKind::PerlArray
            | TokenKind::PerlHash
            | TokenKind::PerlSymbolTable
    )));

    let bash = lexer("bash");
    let kinds = tokens_of(&bash, "echo $var ${name}");
    assert!(kinds.contains(&(TokenKind::Scalar, "$var".to_string())));
    assert!(kinds.contains(&(TokenKind::Param, "${name}".to_string())));
    assert!(!kinds.iter().any(|(kind, _)| matches!(
        kind,
        TokenKind::PerlScalar
            | TokenKind::PerlArray
            | TokenKind::PerlHash
            | TokenKind::PerlSymbolTable
    )));

    let r = lexer("r");
    let kinds = tokens_of(&r, "x <- df$col");
    assert!(!kinds.iter().any(|(kind, _)| matches!(
        kind,
        TokenKind::PerlScalar
            | TokenKind::PerlArray
            | TokenKind::PerlHash
            | TokenKind::PerlSymbolTable
    )));
}
