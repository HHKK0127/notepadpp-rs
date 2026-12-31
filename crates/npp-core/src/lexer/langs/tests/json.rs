use super::*;

#[test]
fn json_property_names_strings_and_escapes() {
    let json = lexer("json");
    let kinds = tokens_of(&json, r#"{"key": "value"}"#);
    assert_eq!(
        kinds,
        vec![
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::PropertyName, "\"key\"".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "\"value\"".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ],
        "{kinds:?}"
    );

    let line = r#""a\"b\\c\nd\u0041e""#;
    let kinds = tokens_of(&json, line);
    assert_eq!(
        kinds,
        vec![
            (TokenKind::String, "\"a".to_string()),
            (TokenKind::EscapeSequence, "\\\"".to_string()),
            (TokenKind::String, "b".to_string()),
            (TokenKind::EscapeSequence, "\\\\".to_string()),
            (TokenKind::String, "c".to_string()),
            (TokenKind::EscapeSequence, "\\n".to_string()),
            (TokenKind::String, "d".to_string()),
            (TokenKind::EscapeSequence, "\\u0041".to_string()),
            (TokenKind::String, "e\"".to_string()),
        ],
        "{kinds:?}"
    );

    // Escapes inside a property name stay separate from the name itself.
    let kinds = tokens_of(&json, r#""a\"b": 1"#);
    assert_eq!(
        kinds,
        vec![
            (TokenKind::PropertyName, "\"a".to_string()),
            (TokenKind::EscapeSequence, "\\\"".to_string()),
            (TokenKind::PropertyName, "b\"".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "1".to_string()),
        ],
        "{kinds:?}"
    );

    // An invalid escape is ERROR to end of line, as in LexJSON.
    let kinds = tokens_of(&json, r#""a\q""#);
    assert_eq!(
        kinds,
        vec![
            (TokenKind::String, "\"a".to_string()),
            (TokenKind::Error, "\\q\"".to_string()),
        ],
        "{kinds:?}"
    );
}

#[test]
fn json_keywords_numbers_and_operators() {
    let json = lexer("json");
    let kinds = tokens_of(&json, "[true, false, null, 0, -1, +2, 1.5, -2.5e+10, 3E-2]");
    assert_eq!(
        kinds,
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Keyword, "true".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Keyword, "false".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Keyword, "null".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Number, "0".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Number, "-1".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Number, "+2".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Number, "1.5".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Number, "-2.5e+10".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Number, "3E-2".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ],
        "{kinds:?}"
    );

    // LexJSON has no hex literals: `0` is a number and `x1F` is an error.
    let kinds = tokens_of(&json, "0x1F");
    assert_eq!(
        kinds,
        vec![
            (TokenKind::Number, "0".to_string()),
            (TokenKind::Error, "x1F".to_string()),
        ],
        "{kinds:?}"
    );

    // JSON-LD keywords (`instre2`) inside strings map to Keyword2.
    let kinds = tokens_of(&json, r#"{"@context": "@id"}"#);
    assert!(
        kinds.contains(&(TokenKind::Keyword2, "@context".to_string())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Keyword2, "@id".to_string())),
        "{kinds:?}"
    );
}

#[test]
fn json_comments_follow_language_configuration() {
    // Plain JSON has no comment syntax in langs.model.xml, matching
    // LexJSON's default allow.comments=0.
    let json = lexer("json");
    let kinds = tokens_of(&json, r#"{"a": 1} // note"#);
    assert!(
        !kinds
            .iter()
            .any(|(kind, _)| matches!(kind, TokenKind::Comment | TokenKind::CommentLine)),
        "{kinds:?}"
    );
    assert!(
        kinds.iter().any(|(kind, _)| *kind == TokenKind::Error),
        "{kinds:?}"
    );

    let json5 = lexer("json5");
    let kinds = tokens_of(&json5, "// line note");
    assert_eq!(
        kinds,
        vec![(TokenKind::CommentLine, "// line note".to_string())]
    );

    // JSON5 extensions (unquoted keys and single-quoted strings) still
    // tokenize alongside comments.
    let kinds = tokens_of(&json5, "{a: 'b'} // c");
    assert_eq!(
        kinds,
        vec![
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Char, "'b'".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::CommentLine, "// c".to_string()),
        ],
        "{kinds:?}"
    );

    let kinds = tokens_of(&json5, r#"{"a": 1} /* inline */"#);
    assert!(
        kinds.contains(&(TokenKind::Comment, "/* inline */".to_string())),
        "{kinds:?}"
    );

    // Multi-line block comments carry state across lines.
    let (tokens, state) = json5.tokenize_line("/* block start", LexState::default());
    assert_eq!(
        token_texts("/* block start", &tokens),
        vec![(TokenKind::Comment, "/* block start".to_string())]
    );
    assert!(state.in_block_comment);
    let (tokens, state) = json5.tokenize_line("still comment", state);
    assert_eq!(
        token_texts("still comment", &tokens),
        vec![(TokenKind::Comment, "still comment".to_string())]
    );
    assert!(state.in_block_comment);
    let (tokens, state) = json5.tokenize_line("end */", state);
    assert_eq!(
        token_texts("end */", &tokens),
        vec![(TokenKind::Comment, "end */".to_string())]
    );
    assert!(!state.in_block_comment);
}

#[test]
fn json5_keywords_and_unicode_identifiers() {
    let json5 = lexer("json5");
    let kinds = tokens_of(&json5, "true");
    assert!(
        kinds.contains(&(TokenKind::Keyword, "true".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&json5, "{foo1: null}");
    assert!(
        kinds.contains(&(TokenKind::Keyword, "null".into())),
        "{kinds:?}"
    );
    assert!(
        !kinds.iter().any(|(kind, _)| *kind == TokenKind::Error),
        "{kinds:?}"
    );
    let kinds = tokens_of(&json5, "日本語: true");
    assert!(
        kinds.contains(&(TokenKind::Keyword, "true".into())),
        "{kinds:?}"
    );
    assert!(
        !kinds.iter().any(|(kind, _)| *kind == TokenKind::Error),
        "{kinds:?}"
    );
    let kinds = tokens_of(&json5, r#""@id": 1"#);
    assert!(
        kinds
            .iter()
            .any(|(kind, text)| *kind == TokenKind::Keyword2 && text == "@id"),
        "{kinds:?}"
    );
}

#[test]
fn json_unterminated_string_is_string_eol_and_resets() {
    let json = lexer("json");
    let (tokens, state) = json.tokenize_line(r#"{"a": "oops"#, LexState::default());
    assert_eq!(
        token_texts(r#"{"a": "oops"#, &tokens),
        vec![
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::PropertyName, "\"a\"".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::StringEol, "\"oops".to_string()),
        ],
        "{tokens:?}"
    );
    assert_eq!(state, LexState::default());

    // A trailing escaped quote does not close the string.
    let line = r#""abc\""#;
    let kinds = tokens_of(&json, line);
    assert_eq!(
        kinds,
        vec![(TokenKind::StringEol, line.to_string())],
        "{kinds:?}"
    );

    // The next line is tokenized normally rather than continuing a string.
    let (tokens, state) = json.tokenize_line(r#"{"b": 1}"#, state);
    assert_eq!(
        token_texts(r#"{"b": 1}"#, &tokens),
        vec![
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::PropertyName, "\"b\"".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ],
        "{tokens:?}"
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn json_uri_compact_iri_and_nested_crlf_input() {
    let json = lexer("json");
    let kinds = tokens_of(&json, r#"{"u": "https://example.com/a?b=c#d"}"#);
    assert!(
        kinds.contains(&(TokenKind::Uri, "https://example.com/a?b=c#d".to_string())),
        "{kinds:?}"
    );

    let kinds = tokens_of(&json, "\"schema:name\"");
    assert_eq!(
        kinds,
        vec![(TokenKind::CompactIri, "\"schema:name\"".to_string())],
        "{kinds:?}"
    );
    let kinds = tokens_of(&json, "\"a:1\"");
    assert!(
        !kinds.iter().any(|(kind, _)| *kind == TokenKind::CompactIri),
        "{kinds:?}"
    );
    let kinds = tokens_of(&json, "\"http://x\"");
    assert!(
        kinds.contains(&(TokenKind::Uri, "http://x".to_string())),
        "{kinds:?}"
    );
    assert!(
        !kinds.iter().any(|(kind, _)| *kind == TokenKind::CompactIri),
        "{kinds:?}"
    );

    // Nested objects/arrays across lines, whitespace and CRLF.
    let (tokens, state) = json.tokenize_line("{\r", LexState::default());
    assert_eq!(
        token_texts("{\r", &tokens),
        vec![(TokenKind::Operator, "{".to_string())]
    );
    let line2 = "  \"a\": [1, {\"b\": \"c\"}],\r";
    let (tokens, state) = json.tokenize_line(line2, state);
    let kinds = token_texts(line2, &tokens);
    for expected in [
        (TokenKind::PropertyName, "\"a\"".to_string()),
        (TokenKind::Number, "1".to_string()),
        (TokenKind::PropertyName, "\"b\"".to_string()),
        (TokenKind::String, "\"c\"".to_string()),
    ] {
        assert!(kinds.contains(&expected), "{kinds:?}");
    }
    let line3 = "}\r";
    let (tokens, state) = json.tokenize_line(line3, state);
    assert_eq!(
        token_texts(line3, &tokens),
        vec![(TokenKind::Operator, "}".to_string())]
    );
    assert_eq!(state, LexState::default());

    let (tokens, _) = json.tokenize_line(" \t\r", LexState::default());
    assert!(tokens.is_empty(), "{tokens:?}");
}

#[test]
fn json_token_kinds_resolve_to_lexjson_styles() {
    use crate::style::StyleTable;
    let table = StyleTable::embedded();
    let json = table.lexer("json").expect("json styles");
    for (kind, name) in [
        (TokenKind::Keyword, "KEYWORD"),
        (TokenKind::Keyword2, "LD KEYWORD"),
        (TokenKind::Number, "NUMBER"),
        (TokenKind::String, "STRING"),
        (TokenKind::StringEol, "STRING EOL"),
        (TokenKind::PropertyName, "PROPERTY NAME"),
        (TokenKind::EscapeSequence, "ESCAPE SEQUENCE"),
        (TokenKind::Comment, "BLOCK COMMENT"),
        (TokenKind::CommentLine, "LINE COMMENT"),
        (TokenKind::Operator, "OPERATOR"),
        (TokenKind::Uri, "URI"),
        (TokenKind::CompactIri, "COMPACT IRI"),
        (TokenKind::Error, "ERROR"),
    ] {
        assert_eq!(
            json.style_for_kind(kind).map(|style| style.name.as_str()),
            Some(name),
            "{kind:?}"
        );
    }
}
