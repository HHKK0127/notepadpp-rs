use super::*;

#[test]
fn erlang_comments_and_documentation() {
    let erlang = lexer("erlang");
    assert_eq!(
        lexer_kind(Language::from_name("erlang")),
        Some(LexerKind::Erlang)
    );
    assert_eq!(
        tokens_of(&erlang, "% note"),
        vec![(TokenKind::Comment, "% note".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "%% function"),
        vec![(TokenKind::CommentFunction, "%% function".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "%%% module"),
        vec![(TokenKind::CommentModule, "%%% module".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "%%%% module"),
        vec![(TokenKind::CommentModule, "%%%% module".to_string())]
    );
    // `type3` documentation helpers appear in `%%` / `%%%` comments.
    assert_eq!(
        tokens_of(&erlang, "%% @author name"),
        vec![
            (TokenKind::CommentFunction, "%% ".to_string()),
            (TokenKind::Type3, "@author".to_string()),
            (TokenKind::CommentFunction, " name".to_string()),
        ]
    );
    // `{@macro ...}` spans the argument up to `}`, using `type4`.
    assert_eq!(
        tokens_of(&erlang, "%%% {@link foo}"),
        vec![
            (TokenKind::CommentModule, "%%% {".to_string()),
            (TokenKind::Type4, "@link foo".to_string()),
            (TokenKind::CommentModule, "}".to_string()),
        ]
    );
    // Single-% comments and unknown words stay in the plain comment style.
    assert_eq!(
        tokens_of(&erlang, "% @author"),
        vec![(TokenKind::Comment, "% @author".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "%% @bogus"),
        vec![(TokenKind::CommentFunction, "%% @bogus".to_string())]
    );
    // Upstream skips the character right after the `%%` / `%%%` prefix
    // when looking ahead for `@`, so `%%@author` is not a doc keyword.
    assert_eq!(
        tokens_of(&erlang, "%%@author name"),
        vec![(TokenKind::CommentFunction, "%%@author name".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "%%% @author"),
        vec![
            (TokenKind::CommentModule, "%%% ".to_string()),
            (TokenKind::Type3, "@author".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "%%%{@link foo}"),
        vec![
            (TokenKind::CommentModule, "%%%{".to_string()),
            (TokenKind::Type4, "@link foo".to_string()),
            (TokenKind::CommentModule, "}".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "%%%%@author"),
        vec![
            (TokenKind::CommentModule, "%%%%".to_string()),
            (TokenKind::Type3, "@author".to_string()),
        ]
    );
    // A doc word's terminating non-alphanumeric character is not
    // reconsidered as the trigger for the next doc word.
    assert_eq!(
        tokens_of(&erlang, "%% @author @see"),
        vec![
            (TokenKind::CommentFunction, "%% ".to_string()),
            (TokenKind::Type3, "@author".to_string()),
            (TokenKind::CommentFunction, " @see".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "%% @author  @see"),
        vec![
            (TokenKind::CommentFunction, "%% ".to_string()),
            (TokenKind::Type3, "@author".to_string()),
            (TokenKind::CommentFunction, "  ".to_string()),
            (TokenKind::Type3, "@see".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "%% @bogus @author"),
        vec![(TokenKind::CommentFunction, "%% @bogus @author".to_string())]
    );
    // In a `{@...}` macro context only `type4` spans to `}`; a `type3`
    // word is still styled as a documentation helper word.
    assert_eq!(
        tokens_of(&erlang, "%% {@author foo}"),
        vec![
            (TokenKind::CommentFunction, "%% {".to_string()),
            (TokenKind::Type3, "@author".to_string()),
            (TokenKind::CommentFunction, " foo}".to_string()),
        ]
    );
    // An unclosed `{@link ...}` macro extends to the end of the line.
    assert_eq!(
        tokens_of(&erlang, "%%% {@link foo"),
        vec![
            (TokenKind::CommentModule, "%%% {".to_string()),
            (TokenKind::Type4, "@link foo".to_string()),
        ]
    );
}

#[test]
fn erlang_strings_characters_and_quoted_names() {
    let erlang = lexer("erlang");
    assert_eq!(
        tokens_of(&erlang, r#""hello""#),
        vec![(TokenKind::String, r#""hello""#.to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, r#""a\"b""#),
        vec![(TokenKind::String, r#""a\"b""#.to_string())]
    );
    // A doubled backslash before the closing quote is an escaped
    // backslash, not an escaped quote.
    let closed = r#""C:\\""#;
    let (tokens, state) = erlang.tokenize_line(closed, LexState::default());
    assert_eq!(
        token_texts(closed, &tokens),
        vec![(TokenKind::String, closed.to_string())]
    );
    assert_eq!(state.erlang_quote, None);
    assert_eq!(
        tokens_of(&erlang, r#"'C:\\'"#),
        vec![(TokenKind::AtomQuoted, r#"'C:\\'"#.to_string())]
    );
    // `$c`, `$\n` and `$\\` include the escaped character.
    assert_eq!(
        tokens_of(&erlang, "$a"),
        vec![(TokenKind::Char, "$a".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, r"$\n"),
        vec![(TokenKind::Char, r"$\n".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, r"$\\"),
        vec![(TokenKind::Char, r"$\\".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "$"),
        vec![(TokenKind::Char, "$".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "'quoted atom'"),
        vec![(TokenKind::AtomQuoted, "'quoted atom'".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, r"'it\'s'"),
        vec![(TokenKind::AtomQuoted, r"'it\'s'".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "node@host"),
        vec![(TokenKind::NodeName, "node@host".to_string())]
    );
    // A quoted atom containing `@` switches to NODE NAME QUOTED upstream.
    assert_eq!(
        tokens_of(&erlang, "'node@host'"),
        vec![(TokenKind::NodeNameQuoted, "'node@host'".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "'@foo'"),
        vec![(TokenKind::NodeNameQuoted, "'@foo'".to_string())]
    );
}

#[test]
fn erlang_numbers_with_radix_float_and_exponent() {
    let erlang = lexer("erlang");
    for (line, text) in [
        ("42", "42"),
        ("3.14", "3.14"),
        ("16#FF", "16#FF"),
        ("16#ff", "16#ff"),
        ("2#1010", "2#1010"),
        ("36#Z", "36#Z"),
        ("-42", "-42"),
        ("+7", "+7"),
        ("-16#FF", "-16#FF"),
        ("1E3", "1E3"),
        ("1e-34", "1e-34"),
        ("1.0e-30", "1.0e-30"),
        ("1e3-4", "1e3-4"),
    ] {
        assert_eq!(
            tokens_of(&erlang, line),
            vec![(TokenKind::Number, text.to_string())],
            "{line}"
        );
    }
    // An invalid digit ends the number and restarts normal lexing.
    assert_eq!(
        tokens_of(&erlang, "16#FG"),
        vec![
            (TokenKind::Error, "16#F".to_string()),
            (TokenKind::Variable, "G".to_string()),
        ]
    );
    // Invalid bases and incomplete exponents produce error spans.
    assert_eq!(
        tokens_of(&erlang, "1#"),
        vec![
            (TokenKind::Error, "1".to_string()),
            (TokenKind::Error, "#".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "2#"),
        vec![(TokenKind::Error, "2#".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "16#"),
        vec![(TokenKind::Error, "16#".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "1e"),
        vec![(TokenKind::Error, "1e".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "1.2e"),
        vec![(TokenKind::Error, "1.2e".to_string())]
    );
    // Upstream's exponent sign handling skips the sign and the following
    // digit without counting it, so a single signed exponent digit stays
    // UNKNOWN: ERROR while two or more digits become NUMBER.
    for line in ["1e-3", "1.0e-3", "1e+3", "3.14e+2"] {
        assert_eq!(
            tokens_of(&erlang, line),
            vec![(TokenKind::Error, line.to_string())],
            "{line}"
        );
    }
    assert_eq!(
        tokens_of(&erlang, "1e-"),
        vec![(TokenKind::Error, "1e".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "1e-3x"),
        vec![
            (TokenKind::Error, "1e-3".to_string()),
            (TokenKind::Atom, "x".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "1e-3.5"),
        vec![
            (TokenKind::Error, "1e-3".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Number, "5".to_string()),
        ]
    );
    // A numeric prefix stops before an atom.
    assert_eq!(
        tokens_of(&erlang, "123abc"),
        vec![
            (TokenKind::Number, "123".to_string()),
            (TokenKind::Atom, "abc".to_string()),
        ]
    );
}

#[test]
fn erlang_atoms_variables_keywords_and_function_names() {
    let erlang = lexer("erlang");
    assert_eq!(
        tokens_of(&erlang, "foo"),
        vec![(TokenKind::Atom, "foo".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "fooBar"),
        vec![(TokenKind::Atom, "fooBar".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "Foo"),
        vec![(TokenKind::Variable, "Foo".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "_"),
        vec![(TokenKind::Variable, "_".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "_foo"),
        vec![(TokenKind::Variable, "_foo".to_string())]
    );
    // Reserved words are lowercase; uppercase starts a variable.
    assert_eq!(
        tokens_of(&erlang, "case"),
        vec![(TokenKind::Keyword, "case".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "fun end"),
        vec![
            (TokenKind::Keyword, "fun".to_string()),
            (TokenKind::Keyword, "end".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "CASE"),
        vec![(TokenKind::Variable, "CASE".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "length(X)"),
        vec![
            (TokenKind::Keyword2, "length".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Variable, "X".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "lists:map(X, Y)"),
        vec![
            (TokenKind::ModuleName, "lists:".to_string()),
            (TokenKind::FunctionName, "map".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Variable, "X".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Variable, "Y".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "erlang:abs(X)"),
        vec![
            (TokenKind::ModuleName, "erlang:".to_string()),
            (TokenKind::Keyword2, "abs".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Variable, "X".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "foo/1"),
        vec![
            (TokenKind::FunctionName, "foo".to_string()),
            (TokenKind::Operator, "/".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "foo()"),
        vec![
            (TokenKind::FunctionName, "foo".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
}

#[test]
fn erlang_macros_records_and_errors() {
    let erlang = lexer("erlang");
    assert_eq!(
        tokens_of(&erlang, "?MACRO"),
        vec![(TokenKind::Macro, "?MACRO".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "?macro_1"),
        vec![(TokenKind::Macro, "?macro_1".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "?'quoted macro'"),
        vec![(TokenKind::MacroQuoted, "?'quoted macro'".to_string())]
    );
    // The first `?` is UNKNOWN/ERROR, the second starts the macro.
    assert_eq!(
        tokens_of(&erlang, "??ARG"),
        vec![
            (TokenKind::Error, "?".to_string()),
            (TokenKind::Macro, "?ARG".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "?1"),
        vec![
            (TokenKind::Error, "?".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "#rec"),
        vec![(TokenKind::Record, "#rec".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "#'rec name'"),
        vec![(TokenKind::RecordQuoted, "#'rec name'".to_string())]
    );
    // `#` only starts a record before a lowercase letter or quote.
    assert_eq!(
        tokens_of(&erlang, "#1"),
        vec![
            (TokenKind::Error, "#".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "#Name"),
        vec![
            (TokenKind::Error, "#".to_string()),
            (TokenKind::Variable, "Name".to_string()),
        ]
    );
}

#[test]
fn erlang_directives_and_operators() {
    let erlang = lexer("erlang");
    assert_eq!(
        tokens_of(&erlang, "-module(foo)."),
        vec![
            (TokenKind::Type2, "-module".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Atom, "foo".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Operator, ".".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "-define(X, 1)."),
        vec![
            (TokenKind::Type, "-define".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Variable, "X".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Operator, ".".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "-export([foo/1])."),
        vec![
            (TokenKind::Type2, "-export".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::FunctionName, "foo".to_string()),
            (TokenKind::Operator, "/".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Operator, ".".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "-ifdef(DEBUG)."),
        vec![
            (TokenKind::Type, "-ifdef".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Variable, "DEBUG".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Operator, ".".to_string()),
        ]
    );
    // A standalone `+` / `-` is DEFAULT upstream, not an operator; a
    // digit immediately after the sign starts a signed number.
    assert_eq!(
        tokens_of(&erlang, "X = Y + 1."),
        vec![
            (TokenKind::Variable, "X".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Variable, "Y".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, ".".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "a + b"),
        vec![
            (TokenKind::Atom, "a".to_string()),
            (TokenKind::Atom, "b".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "a - b"),
        vec![
            (TokenKind::Atom, "a".to_string()),
            (TokenKind::Atom, "b".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "a - -1"),
        vec![
            (TokenKind::Atom, "a".to_string()),
            (TokenKind::Number, "-1".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "++1"),
        vec![(TokenKind::Number, "+1".to_string())]
    );
    // `-` also introduces a preprocessor candidate; unmatched candidates
    // stay in DEFAULT rather than splitting into operator plus atom.
    assert!(tokens_of(&erlang, "-foo").is_empty());
    assert_eq!(
        tokens_of(&erlang, "- 1"),
        vec![(TokenKind::Number, "1".to_string())]
    );
    // A leading `.` joins `*`, `/`, `\`, `^` and `'` into one operator.
    assert_eq!(
        tokens_of(&erlang, "a .* b"),
        vec![
            (TokenKind::Atom, "a".to_string()),
            (TokenKind::Operator, ".*".to_string()),
            (TokenKind::Atom, "b".to_string()),
        ]
    );
}

#[test]
fn erlang_upstream_atom_and_node_edge_cases() {
    let erlang = lexer("erlang");
    // A second `@` ends a quoted node name early in LexErlang: the part up
    // to the `@` is UNKNOWN, the `@` is default, and normal lexing resumes.
    assert_eq!(
        tokens_of(&erlang, "'a@b@c'"),
        vec![
            (TokenKind::Error, "'a@b".to_string()),
            (TokenKind::Atom, "c".to_string()),
            (TokenKind::Error, "'".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "'a@b@c@d'"),
        vec![
            (TokenKind::Error, "'a@b".to_string()),
            (TokenKind::NodeName, "c@d".to_string()),
            (TokenKind::Error, "'".to_string()),
        ]
    );
    // Quoted macros and records do not treat `@` specially.
    assert_eq!(
        tokens_of(&erlang, "?'a@b@c'"),
        vec![(TokenKind::MacroQuoted, "?'a@b@c'".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "#'a@b@c'"),
        vec![(TokenKind::RecordQuoted, "#'a@b@c'".to_string())]
    );
    for (line, expected) in [
        (
            "a@b@c",
            vec![
                (TokenKind::Error, "a@b".to_string()),
                (TokenKind::Atom, "c".to_string()),
            ],
        ),
        (
            "a@b@c@d",
            vec![
                (TokenKind::Error, "a@b".to_string()),
                (TokenKind::NodeName, "c@d".to_string()),
            ],
        ),
        (
            "a@@b",
            vec![
                (TokenKind::Error, "a@".to_string()),
                (TokenKind::Atom, "b".to_string()),
            ],
        ),
    ] {
        assert_eq!(tokens_of(&erlang, line), expected, "{line}");
    }
    // `atom: ` leaves upstream's parser in UNKNOWN for the rest of the line.
    assert_eq!(
        tokens_of(&erlang, "foo: bar"),
        vec![(TokenKind::Error, "foo: bar".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "X = foo: bar % note"),
        vec![
            (TokenKind::Variable, "X".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Error, "foo: bar % note".to_string()),
        ]
    );
    // Module prefixes keep upstream's skipped character and atom state.
    assert_eq!(
        tokens_of(&erlang, "foo:bar"),
        vec![
            (TokenKind::ModuleName, "foo:".to_string()),
            (TokenKind::Atom, "bar".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "foo:1"),
        vec![
            (TokenKind::ModuleName, "foo:".to_string()),
            (TokenKind::Atom, "1".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "foo:bar@baz"),
        vec![
            (TokenKind::ModuleName, "foo:".to_string()),
            (TokenKind::NodeName, "bar@baz".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "foo:bar@baz@qux"),
        vec![
            (TokenKind::ModuleName, "foo:".to_string()),
            (TokenKind::ModuleName, "bar@baz".to_string()),
            (TokenKind::Atom, "qux".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "foo:'a@b@c'"),
        vec![
            (TokenKind::ModuleName, "foo:".to_string()),
            (TokenKind::ModuleName, "'a@b".to_string()),
            (TokenKind::Atom, "c".to_string()),
            (TokenKind::Error, "'".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&erlang, "foo:"),
        vec![(TokenKind::Atom, "foo:".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "foo:@bar"),
        vec![(TokenKind::Atom, "foo:@bar".to_string())]
    );
    assert_eq!(
        tokens_of(&erlang, "foo:(bar)"),
        vec![
            (TokenKind::Atom, "foo:(bar".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
}

#[test]
fn erlang_multiline_state_and_unterminated_literals() {
    let erlang = lexer("erlang");
    let (tokens, state) = erlang.tokenize_line("\"line1", LexState::default());
    assert_eq!(
        token_texts("\"line1", &tokens),
        vec![(TokenKind::String, "\"line1".to_string())]
    );
    assert_eq!(state.erlang_quote, Some(ErlangQuoteState::String));

    // Blank lines keep the open string state.
    let (tokens, state) = erlang.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert_eq!(state.erlang_quote, Some(ErlangQuoteState::String));

    let (tokens, state) = erlang.tokenize_line("line2\" x", state);
    assert_eq!(
        token_texts("line2\" x", &tokens),
        vec![
            (TokenKind::String, "line2\"".to_string()),
            (TokenKind::Atom, "x".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    // Quoted atoms, macros and records carry across lines too. Upstream keeps
    // single-quoted literals in UNKNOWN until the closing quote appears.
    let (tokens, state) = erlang.tokenize_line("'open", LexState::default());
    assert_eq!(
        token_texts("'open", &tokens),
        vec![(TokenKind::Error, "'open".to_string())]
    );
    assert_eq!(state.erlang_quote, Some(ErlangQuoteState::Atom));
    assert!(!state.erlang_unknown_carry);
    let (tokens, state) = erlang.tokenize_line("close' ok", state);
    assert_eq!(
        token_texts("close' ok", &tokens),
        vec![
            (TokenKind::AtomQuoted, "close'".to_string()),
            (TokenKind::Atom, "ok".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    let (tokens, state) = erlang.tokenize_line("?'open", LexState::default());
    assert_eq!(
        token_texts("?'open", &tokens),
        vec![(TokenKind::Error, "?'open".to_string())]
    );
    assert_eq!(state.erlang_quote, Some(ErlangQuoteState::Macro));
    let (tokens, state) = erlang.tokenize_line("close' x", state);
    assert_eq!(
        token_texts("close' x", &tokens),
        vec![
            (TokenKind::MacroQuoted, "close'".to_string()),
            (TokenKind::Atom, "x".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    let (tokens, state) = erlang.tokenize_line("#'open", LexState::default());
    assert_eq!(
        token_texts("#'open", &tokens),
        vec![(TokenKind::Error, "#'open".to_string())]
    );
    assert_eq!(state.erlang_quote, Some(ErlangQuoteState::Record));
    let (tokens, state) = erlang.tokenize_line("close' x", state);
    assert_eq!(
        token_texts("close' x", &tokens),
        vec![
            (TokenKind::RecordQuoted, "close'".to_string()),
            (TokenKind::Atom, "x".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn erlang_unknown_carry_follows_lines() {
    let erlang = lexer("erlang");
    let (tokens, state) = erlang.tokenize_line("X = foo: bar % note", LexState::default());
    assert_eq!(
        token_texts("X = foo: bar % note", &tokens),
        vec![
            (TokenKind::Variable, "X".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Error, "foo: bar % note".to_string()),
        ]
    );
    assert!(state.erlang_unknown_carry);
    assert_eq!(state.erlang_quote, None);

    // Blank lines keep the carried UNKNOWN state without emitting tokens.
    let (tokens, state) = erlang.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert!(state.erlang_unknown_carry);

    // Following lines stay UNKNOWN up to the line end, including comments.
    for line in ["case X of", "  % comment", "   "] {
        let (tokens, next) = erlang.tokenize_line(line, state.clone());
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::Error, line.to_string())],
            "{line}"
        );
        assert_eq!(next, state, "{line}");
    }

    // A reset for embedded-language boundaries clears the carry.
    let mut reset = state;
    reset.reset_embedded_code_state();
    assert_eq!(reset, LexState::default());
    let (tokens, next) = erlang.tokenize_line("ok", reset);
    assert_eq!(
        token_texts("ok", &tokens),
        vec![(TokenKind::Atom, "ok".to_string())]
    );
    assert_eq!(next, LexState::default());
}

#[test]
fn erlang_unclosed_quoted_literals_and_reset() {
    let erlang = lexer("erlang");
    let cases = [
        ("'open", ErlangQuoteState::Atom, "close'"),
        ("'node@host", ErlangQuoteState::NodeName, "close'"),
        ("?'open", ErlangQuoteState::Macro, "close'"),
        ("#'open", ErlangQuoteState::Record, "close'"),
    ];
    for (open_line, quote_state, close_text) in cases {
        let (tokens, state) = erlang.tokenize_line(open_line, LexState::default());
        assert_eq!(
            token_texts(open_line, &tokens),
            vec![(TokenKind::Error, open_line.to_string())],
            "{open_line}"
        );
        assert_eq!(state.erlang_quote, Some(quote_state), "{open_line}");
        assert!(!state.erlang_unknown_carry);

        // Blank lines preserve the open quote without tokens.
        let (tokens, state) = erlang.tokenize_line("", state);
        assert!(tokens.is_empty());
        assert_eq!(state.erlang_quote, Some(quote_state));

        // A later line that does not close the literal stays Error too.
        let (tokens, state) = erlang.tokenize_line("still open", state);
        assert_eq!(
            token_texts("still open", &tokens),
            vec![(TokenKind::Error, "still open".to_string())]
        );
        assert_eq!(state.erlang_quote, Some(quote_state));

        // Closing on a following line emits the final lexical style.
        let (tokens, state) = erlang.tokenize_line(close_text, state);
        let closed_kind = match quote_state {
            ErlangQuoteState::String => TokenKind::String,
            ErlangQuoteState::Atom => TokenKind::AtomQuoted,
            ErlangQuoteState::NodeName => TokenKind::NodeNameQuoted,
            ErlangQuoteState::Macro => TokenKind::MacroQuoted,
            ErlangQuoteState::Record => TokenKind::RecordQuoted,
        };
        assert_eq!(
            token_texts(close_text, &tokens),
            vec![(closed_kind, close_text.to_string())],
            "{close_text} after {open_line}"
        );
        assert_eq!(state, LexState::default());
    }

    // Unclosed to the end of the input keeps carrying the quote state.
    let (tokens, state) = erlang.tokenize_line("'never closed", LexState::default());
    assert_eq!(
        token_texts("'never closed", &tokens),
        vec![(TokenKind::Error, "'never closed".to_string())]
    );
    let (tokens, state_after) = erlang.tokenize_line("second", state);
    assert_eq!(
        token_texts("second", &tokens),
        vec![(TokenKind::Error, "second".to_string())]
    );
    assert_eq!(state_after.erlang_quote, Some(ErlangQuoteState::Atom));

    // The trailing `'` left after a second `@` split is an unclosed atom.
    let (tokens, state) = erlang.tokenize_line("'a@b@c'", LexState::default());
    assert_eq!(
        token_texts("'a@b@c'", &tokens),
        vec![
            (TokenKind::Error, "'a@b".to_string()),
            (TokenKind::Atom, "c".to_string()),
            (TokenKind::Error, "'".to_string()),
        ]
    );
    assert_eq!(state.erlang_quote, Some(ErlangQuoteState::Atom));
    let (tokens, state) = erlang.tokenize_line("next' ok", state);
    assert_eq!(
        token_texts("next' ok", &tokens),
        vec![
            (TokenKind::AtomQuoted, "next'".to_string()),
            (TokenKind::Atom, "ok".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    // Module-prefixed quoted atoms leak MODULES upstream while unclosed.
    let (tokens, state) = erlang.tokenize_line("foo:'open", LexState::default());
    assert_eq!(
        token_texts("foo:'open", &tokens),
        vec![
            (TokenKind::ModuleName, "foo:".to_string()),
            (TokenKind::ModuleName, "'open".to_string()),
        ]
    );
    assert_eq!(state.erlang_quote, Some(ErlangQuoteState::Atom));
    let (tokens, state) = erlang.tokenize_line("close'", state);
    assert_eq!(
        token_texts("close'", &tokens),
        vec![(TokenKind::AtomQuoted, "close'".to_string())]
    );
    assert_eq!(state, LexState::default());

    // Double-quoted strings stay STRING upstream while unclosed.
    let (tokens, state) = erlang.tokenize_line("\"open", LexState::default());
    assert_eq!(
        token_texts("\"open", &tokens),
        vec![(TokenKind::String, "\"open".to_string())]
    );
    assert_eq!(state.erlang_quote, Some(ErlangQuoteState::String));
    let (tokens, state) = erlang.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert_eq!(state.erlang_quote, Some(ErlangQuoteState::String));
    let (tokens, state) = erlang.tokenize_line("close\"", state);
    assert_eq!(
        token_texts("close\"", &tokens),
        vec![(TokenKind::String, "close\"".to_string())]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn erlang_styles_resolve() {
    let table = crate::style::StyleTable::embedded();
    let erlang = table.lexer("erlang").expect("erlang styles");
    for (kind, name, color) in [
        (TokenKind::Comment, "DEFAULT COMMENT", 0xD00000),
        (TokenKind::CommentFunction, "FUNCTION COMMENT", 0x3F5FBF),
        (TokenKind::CommentModule, "MODULE COMMENT", 0x3F5FBF),
        (
            TokenKind::Type3,
            "DOCUMENTATION HELPER IN COMMENT",
            0x3F5FBF,
        ),
        (TokenKind::Type4, "DOCUMENTATION MACRO IN COMMENT", 0x3F5FBF),
        (TokenKind::Variable, "VARIABLE", 0x7F0000),
        (TokenKind::Number, "NUMBER", 0x007F00),
        (TokenKind::String, "STRING", 0xFF901E),
        (TokenKind::Char, "CHARACTER", 0x007F00),
        (TokenKind::Macro, "MACRO", 0x7F007F),
        (TokenKind::MacroQuoted, "MACRO QUOTED", 0x7F007F),
        (TokenKind::Record, "RECORD", 0x7F7F00),
        (TokenKind::RecordQuoted, "RECORD QUOTED", 0x7F7F00),
        (TokenKind::Atom, "ATOM", 0x7F7F00),
        (TokenKind::AtomQuoted, "ATOM QUOTED", 0x7F7F00),
        (TokenKind::NodeName, "NODE NAME", 0x007F7F),
        (TokenKind::NodeNameQuoted, "NODE NAME QUOTED", 0x007F7F),
        (TokenKind::Keyword, "RESERVED WORDS", 0x00007F),
        (TokenKind::Keyword2, "BUILT-IN FUNCTIONS", 0x0000FF),
        (TokenKind::FunctionName, "FUNCTION NAME", 0x00007F),
        (TokenKind::ModuleName, "MODULE NAME", 0x00CCCC),
        (TokenKind::Type, "PREPROCESSOR", 0x007F7F),
        (TokenKind::Type2, "MODULE ATTRIBUTES", 0x007F7F),
        (TokenKind::Operator, "OPERATORS", 0x000000),
        (TokenKind::Error, "UNKNOWN: ERROR", 0x000000),
    ] {
        let resolved = erlang
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn erlang_state_resets_for_embedded_markup() {
    let mut state = LexState {
        erlang_quote: Some(ErlangQuoteState::Record),
        erlang_unknown_carry: true,
        ..LexState::default()
    };
    state.reset_embedded_code_state();
    assert_eq!(state.erlang_quote, None);
    assert!(!state.erlang_unknown_carry);
    assert_eq!(state, LexState::default());
}
