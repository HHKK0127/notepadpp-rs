use super::*;

#[test]
fn yaml_keys_comments_and_scalars() {
    let yaml = lexer("yaml");
    assert_eq!(
        tokens_of(&yaml, "name: value # note"),
        vec![
            (TokenKind::Identifier, "name".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value".to_string()),
            (TokenKind::Comment, "# note".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "  # full line"),
        vec![(TokenKind::Comment, "# full line".to_string())]
    );
    // `#` without preceding whitespace stays part of a plain scalar.
    assert_eq!(
        tokens_of(&yaml, "url: a#b"),
        vec![
            (TokenKind::Identifier, "url".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "a#b".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "key: value#not-comment"),
        vec![
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value#not-comment".to_string()),
        ]
    );
}

#[test]
fn yaml_quoted_strings() {
    let yaml = lexer("yaml");
    assert_eq!(
        tokens_of(&yaml, "desc: \"a # b\" # c"),
        vec![
            (TokenKind::Identifier, "desc".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "\"a # b\"".to_string()),
            (TokenKind::Comment, "# c".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "msg: 'it''s # ok'"),
        vec![
            (TokenKind::Identifier, "msg".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "'it''s # ok'".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "esc: \"a \\\"quoted\\\" # b\""),
        vec![
            (TokenKind::Identifier, "esc".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "\"a \\\"quoted\\\" # b\"".to_string()),
        ]
    );

    // Multi-line double-quoted string continuation.
    let (tokens, state) = yaml.tokenize_line("desc: \"first line", LexState::default());
    assert_eq!(
        token_texts("desc: \"first line", &tokens),
        vec![
            (TokenKind::Identifier, "desc".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "\"first line".to_string()),
        ]
    );
    let (tokens, state) = yaml.tokenize_line("  second # not comment\" # done", state);
    assert_eq!(
        token_texts("  second # not comment\" # done", &tokens),
        vec![
            (TokenKind::String, "  second # not comment\"".to_string()),
            (TokenKind::Comment, "# done".to_string()),
        ]
    );
    assert_eq!(state.in_string, None);

    // Multi-line single-quoted string continuation.
    let (_, state) = yaml.tokenize_line("msg: 'first", LexState::default());
    let (tokens, state) = yaml.tokenize_line("  second'", state);
    assert_eq!(
        token_texts("  second'", &tokens),
        vec![(TokenKind::String, "  second'".to_string())]
    );
    assert_eq!(state.in_string, None);
}

#[test]
fn yaml_keywords_numbers_and_references() {
    let yaml = lexer("yaml");
    assert_eq!(
        tokens_of(&yaml, "enabled: true"),
        vec![
            (TokenKind::Identifier, "enabled".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Keyword, "true".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "nothing: null"),
        vec![
            (TokenKind::Identifier, "nothing".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Keyword, "null".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "count: -42"),
        vec![
            (TokenKind::Identifier, "count".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "-42".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "ratio: 3.14"),
        vec![
            (TokenKind::Identifier, "ratio".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "3.14".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "hex: 0x1F"),
        vec![
            (TokenKind::Identifier, "hex".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "0x1F".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "base: &anchor"),
        vec![
            (TokenKind::Identifier, "base".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Reference, "&anchor".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "ref: *anchor # note"),
        vec![
            (TokenKind::Identifier, "ref".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Reference, "*anchor".to_string()),
            (TokenKind::Comment, "# note".to_string()),
        ]
    );
}

#[test]
fn yaml_document_markers() {
    let yaml = lexer("yaml");
    assert_eq!(
        tokens_of(&yaml, "---"),
        vec![(TokenKind::Document, "---".to_string())]
    );
    assert_eq!(
        tokens_of(&yaml, "..."),
        vec![(TokenKind::Document, "...".to_string())]
    );
    assert_eq!(
        tokens_of(&yaml, "--- # start"),
        vec![(TokenKind::Document, "--- # start".to_string())]
    );
    let kinds = tokens_of(&yaml, "---foo");
    assert!(
        !kinds.iter().any(|(kind, _)| *kind == TokenKind::Document),
        "{kinds:?}"
    );
}

#[test]
fn yaml_sequence_block_scalars_and_anchors() {
    let yaml = lexer("yaml");
    let (tokens, state) = yaml.tokenize_line("- key: |", LexState::default());
    assert_eq!(state.yaml_block_indent, Some(2), "{tokens:?}");
    assert!(
        token_texts("- key: |", &tokens).contains(&(TokenKind::Text, "|".into())),
        "{tokens:?}"
    );
    let (tokens, state) = yaml.tokenize_line("    body", state);
    assert_eq!(
        token_texts("    body", &tokens),
        vec![(TokenKind::Text, "    body".to_string())]
    );
    let (tokens, state) = yaml.tokenize_line("  other: 1", state);
    let texts = token_texts("  other: 1", &tokens);
    assert!(
        texts.contains(&(TokenKind::Identifier, "other".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::Number, "1".into())),
        "{texts:?}"
    );
    assert_eq!(state.yaml_block_indent, None);

    let (tokens, state) = yaml.tokenize_line("val: &a |", LexState::default());
    let texts = token_texts("val: &a |", &tokens);
    assert!(
        texts.contains(&(TokenKind::Reference, "&a".into())),
        "{texts:?}"
    );
    assert!(texts.contains(&(TokenKind::Text, "|".into())), "{texts:?}");
    assert_eq!(state.yaml_block_indent, Some(0));
    let (tokens, state) = yaml.tokenize_line("  # literal", state);
    assert_eq!(
        token_texts("  # literal", &tokens),
        vec![(TokenKind::Text, "  # literal".to_string())]
    );
    assert_eq!(state.yaml_block_indent, Some(0));
}

#[test]
fn yaml_block_scalars_span_lines() {
    let yaml = lexer("yaml");
    for indicator in ["|", "|-", "|+", ">", ">2", "|2-", ">-2"] {
        let line = format!("script: {indicator}");
        let (tokens, state) = yaml.tokenize_line(&line, LexState::default());
        assert_eq!(
            token_texts(&line, &tokens),
            vec![
                (TokenKind::Identifier, "script".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Text, indicator.to_string()),
            ],
            "indicator {indicator}"
        );
        let (tokens, state) = yaml.tokenize_line("  echo hi", state);
        assert_eq!(
            token_texts("  echo hi", &tokens),
            vec![(TokenKind::Text, "  echo hi".to_string())],
            "body for {indicator}"
        );
        let (tokens, state) = yaml.tokenize_line("  echo # literal", state);
        assert_eq!(
            token_texts("  echo # literal", &tokens),
            vec![(TokenKind::Text, "  echo # literal".to_string())],
            "comment in body for {indicator}"
        );
        // Blank lines keep the block scalar active.
        let (tokens, state) = yaml.tokenize_line("", state);
        assert!(tokens.is_empty());
        let (tokens, state) = yaml.tokenize_line("next: value", state);
        assert_eq!(
            token_texts("next: value", &tokens),
            vec![
                (TokenKind::Identifier, "next".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value".to_string()),
            ],
            "dedent after {indicator}"
        );
        let (tokens, _) = yaml.tokenize_line("  still: text", state);
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Identifier));
    }

    // Nested block scalar ends at the parent indentation.
    let (tokens, state) = yaml.tokenize_line("  run: >", LexState::default());
    assert_eq!(
        token_texts("  run: >", &tokens),
        vec![
            (TokenKind::Identifier, "run".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Text, ">".to_string()),
        ]
    );
    let (_, state) = yaml.tokenize_line("    line one", state);
    let (tokens, state) = yaml.tokenize_line("  after: 1", state);
    assert_eq!(
        token_texts("  after: 1", &tokens),
        vec![
            (TokenKind::Identifier, "after".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    let (tokens, _) = yaml.tokenize_line("    - 2", state);
    assert_eq!(
        token_texts("    - 2", &tokens),
        vec![
            (TokenKind::Operator, "-".to_string()),
            (TokenKind::Number, "2".to_string()),
        ]
    );

    // Comment after the indicator is still a comment; invalid text and
    // tab indentation are errors.
    let (tokens, state) = yaml.tokenize_line("key: | # note", LexState::default());
    assert_eq!(
        token_texts("key: | # note", &tokens),
        vec![
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Text, "|".to_string()),
            (TokenKind::Comment, "# note".to_string()),
        ]
    );
    let (_, state) = yaml.tokenize_line("  body", state);
    assert!(state.yaml_block_indent.is_some());
    assert_eq!(
        tokens_of(&yaml, "key: |bad"),
        vec![
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Error, "|bad".to_string()),
        ]
    );
    for line in ["key: | oops", "key: |2 oops", "key: >2- oops"] {
        let (tokens, state) = yaml.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Error, line[5..].to_string()),
            ],
            "{line}"
        );
        assert_eq!(state.yaml_block_indent, None, "{line}");
        let (tokens, _) = yaml.tokenize_line("  next", state);
        assert_eq!(
            token_texts("  next", &tokens),
            vec![(TokenKind::String, "next".to_string())],
            "{line}"
        );
    }
    assert_eq!(
        tokens_of(&yaml, "\tkey: value"),
        vec![(TokenKind::Error, "\tkey: value".to_string())]
    );
}

#[test]
fn yaml_nested_collections_and_crlf() {
    let yaml = lexer("yaml");
    assert_eq!(
        tokens_of(&yaml, "server:"),
        vec![
            (TokenKind::Identifier, "server".to_string()),
            (TokenKind::Operator, ":".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "  ports:"),
        vec![
            (TokenKind::Identifier, "ports".to_string()),
            (TokenKind::Operator, ":".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "    - 80"),
        vec![
            (TokenKind::Operator, "-".to_string()),
            (TokenKind::Number, "80".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "- name: foo # item"),
        vec![
            (TokenKind::Operator, "-".to_string()),
            (TokenKind::Identifier, "name".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "foo".to_string()),
            (TokenKind::Comment, "# item".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "list: [1, true, \"x\"]"),
        vec![
            (TokenKind::Identifier, "list".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Keyword, "true".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::String, "\"x\"".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );
    // CRLF line endings do not leak `\r` into the value or comment token.
    let (tokens, state) = yaml.tokenize_line("key: value\r", LexState::default());
    assert_eq!(
        token_texts("key: value\r", &tokens),
        vec![
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );
    assert_eq!(state.yaml_block_indent, None);
    let (tokens, _) = yaml.tokenize_line("# note\r", LexState::default());
    assert_eq!(
        token_texts("# note\r", &tokens),
        vec![(TokenKind::Comment, "# note".to_string())]
    );
    let (_, state) = yaml.tokenize_line("key: |\r", LexState::default());
    let (tokens, _) = yaml.tokenize_line("  body\r", state);
    assert_eq!(
        token_texts("  body\r", &tokens),
        vec![(TokenKind::Text, "  body".to_string())]
    );
}

#[test]
fn yaml_flow_mapping_keys_and_sequences() {
    let yaml = lexer("yaml");
    assert_eq!(
        tokens_of(&yaml, "obj: {a: 1, b: [x, y]}"),
        vec![
            (TokenKind::Identifier, "obj".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::String, "x".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::String, "y".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
    // Nested flow mappings and sequences keep independent key positions.
    assert_eq!(
        tokens_of(&yaml, "outer: {a: {b: 2}, c: [d, {e: 3}]}"),
        vec![
            (TokenKind::Identifier, "outer".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "2".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Identifier, "c".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::String, "d".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Identifier, "e".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "3".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
    // Quoted keys inside flow mappings use the key style.
    assert_eq!(
        tokens_of(&yaml, "m: {\"a\": 1, 'b': 2}"),
        vec![
            (TokenKind::Identifier, "m".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Identifier, "\"a\"".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Identifier, "'b'".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "2".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
    // Flow sequence entries are values, not keys; a mapping inside a block
    // sequence still identifies its keys.
    assert_eq!(
        tokens_of(&yaml, "seq: [alpha, beta]"),
        vec![
            (TokenKind::Identifier, "seq".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::String, "alpha".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::String, "beta".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "- {a: 1}"),
        vec![
            (TokenKind::Operator, "-".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
}

#[test]
fn yaml_multiline_flow_mapping_state() {
    let yaml = lexer("yaml");
    let (tokens, state) = yaml.tokenize_line("obj: {a: 1,", LexState::default());
    assert_eq!(
        state.yaml_flow_stack,
        vec![YamlFlowContext::Mapping { expect_key: true }]
    );
    assert!(token_texts("obj: {a: 1,", &tokens).contains(&(TokenKind::Identifier, "a".into())));

    let (tokens, state) = yaml.tokenize_line("  b: [x,", state);
    assert_eq!(
        token_texts("  b: [x,", &tokens),
        vec![
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::String, "x".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    assert_eq!(
        state.yaml_flow_stack,
        vec![
            YamlFlowContext::Mapping { expect_key: false },
            YamlFlowContext::Sequence,
        ]
    );

    let (tokens, state) = yaml.tokenize_line("    y]", state);
    assert_eq!(
        token_texts("    y]", &tokens),
        vec![
            (TokenKind::String, "y".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );
    assert_eq!(
        state.yaml_flow_stack,
        vec![YamlFlowContext::Mapping { expect_key: false }]
    );

    let (tokens, state) = yaml.tokenize_line("}", state);
    assert_eq!(
        token_texts("}", &tokens),
        vec![(TokenKind::Operator, "}".to_string())]
    );
    assert!(state.yaml_flow_stack.is_empty());

    // After the flow collection closes, block mapping handling resumes.
    let (tokens, _) = yaml.tokenize_line("next: value", state);
    assert_eq!(
        token_texts("next: value", &tokens),
        vec![
            (TokenKind::Identifier, "next".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );
}

#[test]
fn yaml_tags_use_reference_style() {
    let yaml = lexer("yaml");
    assert_eq!(
        tokens_of(&yaml, "key: !!str 123"),
        vec![
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Reference, "!!str".to_string()),
            (TokenKind::Number, "123".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "key: !!int value"),
        vec![
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Reference, "!!int".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "key: !custom value"),
        vec![
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Reference, "!custom".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "key: !<tag:yaml.org,2002:str> value"),
        vec![
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Reference, "!<tag:yaml.org,2002:str>".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "list: [!!str x, !custom y]"),
        vec![
            (TokenKind::Identifier, "list".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Reference, "!!str".to_string()),
            (TokenKind::String, "x".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Reference, "!custom".to_string()),
            (TokenKind::String, "y".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "!!str key: value"),
        vec![
            (TokenKind::Reference, "!!str".to_string()),
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );
}

#[test]
fn yaml_block_plain_scalars_and_tags_before_block_scalars() {
    let yaml = lexer("yaml");
    // Brackets/braces inside block plain scalars do not open flow state.
    for line in ["key: a[b", "key: a{b", "key: a,b]"] {
        let (tokens, state) = yaml.tokenize_line(line, LexState::default());
        assert!(
            state.yaml_flow_stack.is_empty(),
            "{line}: {:?}",
            state.yaml_flow_stack
        );
        let texts = token_texts(line, &tokens);
        assert_eq!(texts[0], (TokenKind::Identifier, "key".to_string()));
        assert_eq!(texts[1], (TokenKind::Operator, ":".to_string()));
        assert_eq!(texts.len(), 3, "{line}: {texts:?}");
    }
    let (tokens, state) = yaml.tokenize_line("key: a[b", LexState::default());
    assert_eq!(token_texts("key: a[b", &tokens)[2].1, "a[b");
    let (tokens, _) = yaml.tokenize_line("next: value", state);
    assert_eq!(
        token_texts("next: value", &tokens),
        vec![
            (TokenKind::Identifier, "next".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );

    // Tags may precede a block scalar indicator.
    let (tokens, state) = yaml.tokenize_line("key: !!str |", LexState::default());
    assert_eq!(
        token_texts("key: !!str |", &tokens),
        vec![
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Reference, "!!str".to_string()),
            (TokenKind::Text, "|".to_string()),
        ]
    );
    assert_eq!(state.yaml_block_indent, Some(0));
    let (tokens, _) = yaml.tokenize_line("  body line", state);
    assert_eq!(
        token_texts("  body line", &tokens),
        vec![(TokenKind::Text, "  body line".to_string())]
    );
    let (tokens, state) = yaml.tokenize_line("key: !tag >", LexState::default());
    assert_eq!(
        token_texts("key: !tag >", &tokens),
        vec![
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Reference, "!tag".to_string()),
            (TokenKind::Text, ">".to_string()),
        ]
    );
    assert_eq!(state.yaml_block_indent, Some(0));
}

#[test]
fn yaml_explicit_keys() {
    let yaml = lexer("yaml");
    assert_eq!(
        tokens_of(&yaml, "? key"),
        vec![
            (TokenKind::Operator, "?".to_string()),
            (TokenKind::Identifier, "key".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "? key # note"),
        vec![
            (TokenKind::Operator, "?".to_string()),
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Comment, "# note".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "? \"quoted key\""),
        vec![
            (TokenKind::Operator, "?".to_string()),
            (TokenKind::Identifier, "\"quoted key\"".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "? key: value"),
        vec![
            (TokenKind::Operator, "?".to_string()),
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "? [a, b]"),
        vec![
            (TokenKind::Operator, "?".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );
    let (tokens, state) = yaml.tokenize_line("? [a, b]", LexState::default());
    assert!(state.yaml_flow_stack.is_empty());
    assert_eq!(
        token_texts("? [a, b]", &tokens)
            .into_iter()
            .filter(|(kind, _)| *kind == TokenKind::Identifier)
            .map(|(_, text)| text)
            .collect::<Vec<_>>(),
        vec!["a".to_string(), "b".to_string()]
    );
    let (tokens, _) = yaml.tokenize_line(": value", state);
    assert_eq!(
        token_texts(": value", &tokens),
        vec![
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );
    // A `?` that is not followed by whitespace remains part of a plain key.
    assert_eq!(
        tokens_of(&yaml, "?foo: bar"),
        vec![
            (TokenKind::Identifier, "?foo".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "bar".to_string()),
        ]
    );
    // Explicit key indicator inside a flow mapping.
    assert_eq!(
        tokens_of(&yaml, "flow: {? key: value}"),
        vec![
            (TokenKind::Identifier, "flow".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Operator, "?".to_string()),
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
}

#[test]
fn yaml_flow_compound_keys() {
    let yaml = lexer("yaml");
    assert_eq!(
        tokens_of(&yaml, "m: {[a]: b}"),
        vec![
            (TokenKind::Identifier, "m".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "b".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "flow: {? [a, b]: c}"),
        vec![
            (TokenKind::Identifier, "flow".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Operator, "?".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "c".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
    // A flow mapping used as a key keeps its own key/value classification.
    assert_eq!(
        tokens_of(&yaml, "m: { {a: 1}: b }"),
        vec![
            (TokenKind::Identifier, "m".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "b".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
    // Block-level single-line flow collection keys are parsed as flow too.
    assert_eq!(
        tokens_of(&yaml, "[a]: b"),
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "b".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&yaml, "{a: 1}: b"),
        vec![
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "b".to_string()),
        ]
    );

    // Multiline compound key keeps its KeySequence context and closes it.
    let (tokens, state) = yaml.tokenize_line("obj: {[a,", LexState::default());
    assert_eq!(
        token_texts("obj: {[a,", &tokens),
        vec![
            (TokenKind::Identifier, "obj".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    assert_eq!(
        state.yaml_flow_stack,
        vec![
            YamlFlowContext::Mapping { expect_key: true },
            YamlFlowContext::KeySequence,
        ]
    );
    let (tokens, state) = yaml.tokenize_line("  b]: c}", state);
    assert_eq!(
        token_texts("  b]: c}", &tokens),
        vec![
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "c".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
    assert!(state.yaml_flow_stack.is_empty());
}

#[test]
fn yaml_multiline_block_flow_keys() {
    let yaml = lexer("yaml");

    // Block-level multi-line flow sequence key promotes direct entries to
    // key tokens and closes both the collection and the block key.
    let (tokens, state) = yaml.tokenize_line("[a,", LexState::default());
    assert_eq!(
        token_texts("[a,", &tokens),
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    assert_eq!(state.yaml_flow_stack, vec![YamlFlowContext::KeySequence]);
    let (tokens, state) = yaml.tokenize_line(" b]: c", state);
    assert_eq!(
        token_texts(" b]: c", &tokens),
        vec![
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "c".to_string()),
        ]
    );
    assert!(state.yaml_flow_stack.is_empty());

    // Quoted entries and nested sequences stay in key mode, while a
    // mapping value after the closing `]:` returns to normal flow/value
    // classification.
    let (tokens, state) = yaml.tokenize_line("[\"a\",", LexState::default());
    assert_eq!(
        token_texts("[\"a\",", &tokens),
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "\"a\"".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    let (tokens, state) = yaml.tokenize_line(" [b,", state);
    assert_eq!(
        token_texts(" [b,", &tokens),
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    assert_eq!(
        state.yaml_flow_stack,
        vec![YamlFlowContext::KeySequence, YamlFlowContext::KeySequence]
    );
    let (tokens, state) = yaml.tokenize_line("  c]]: [d, e]", state);
    assert_eq!(
        token_texts("  c]]: [d, e]", &tokens),
        vec![
            (TokenKind::Identifier, "c".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::String, "d".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::String, "e".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );
    assert!(state.yaml_flow_stack.is_empty());

    // Multi-line flow mapping key keeps mapping key/value mode and closes.
    let (tokens, state) = yaml.tokenize_line("{", LexState::default());
    assert_eq!(
        token_texts("{", &tokens),
        vec![(TokenKind::Operator, "{".to_string())]
    );
    assert_eq!(
        state.yaml_flow_stack,
        vec![YamlFlowContext::Mapping { expect_key: true }]
    );
    let (tokens, state) = yaml.tokenize_line(" a: 1", state);
    assert_eq!(
        token_texts(" a: 1", &tokens),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    let (tokens, state) = yaml.tokenize_line("}: c", state);
    assert_eq!(
        token_texts("}: c", &tokens),
        vec![
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "c".to_string()),
        ]
    );
    assert!(state.yaml_flow_stack.is_empty());

    // A block sequence item may itself be a mapping key collection.
    let (tokens, state) = yaml.tokenize_line("- [a,", LexState::default());
    assert_eq!(
        token_texts("- [a,", &tokens),
        vec![
            (TokenKind::Operator, "-".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    let (tokens, state) = yaml.tokenize_line("   b]: c", state);
    assert_eq!(
        token_texts("   b]: c", &tokens),
        vec![
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "c".to_string()),
        ]
    );
    assert!(state.yaml_flow_stack.is_empty());

    // A single-line standalone flow sequence is not a key.
    assert_eq!(
        tokens_of(&yaml, "[a, b]"),
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::String, "a".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::String, "b".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );
}

#[test]
fn yaml_explicit_key_multiline_block_nodes() {
    let yaml = lexer("yaml");

    // Indented block mapping key body.
    let (tokens, state) = yaml.tokenize_line("?", LexState::default());
    assert_eq!(
        token_texts("?", &tokens),
        vec![(TokenKind::Operator, "?".to_string())]
    );
    assert_eq!(
        state.yaml_explicit_key,
        Some(YamlExplicitKey {
            indent: 0,
            has_key: false,
            value_continuation_indent: None,
            pending_value_indent: None,
        })
    );
    let (tokens, state) = yaml.tokenize_line("  a: 1", state);
    assert_eq!(
        token_texts("  a: 1", &tokens),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    let (tokens, state) = yaml.tokenize_line("  b: two", state);
    assert_eq!(
        token_texts("  b: two", &tokens),
        vec![
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "two".to_string()),
        ]
    );
    assert_eq!(
        state.yaml_explicit_key,
        Some(YamlExplicitKey {
            indent: 0,
            has_key: true,
            value_continuation_indent: Some(2),
            pending_value_indent: None,
        })
    );
    let (tokens, state) = yaml.tokenize_line(": value", state);
    assert_eq!(
        token_texts(": value", &tokens),
        vec![
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );
    assert_eq!(state.yaml_explicit_key, None);

    // Indented block sequence key body, including mapping entries.
    let (_, state) = yaml.tokenize_line("?", LexState::default());
    let (tokens, state) = yaml.tokenize_line("  - a", state);
    assert_eq!(
        token_texts("  - a", &tokens),
        vec![
            (TokenKind::Operator, "-".to_string()),
            (TokenKind::Identifier, "a".to_string()),
        ]
    );
    let (tokens, state) = yaml.tokenize_line("  - k: 1", state);
    assert_eq!(
        token_texts("  - k: 1", &tokens),
        vec![
            (TokenKind::Operator, "-".to_string()),
            (TokenKind::Identifier, "k".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    assert_eq!(
        state.yaml_explicit_key,
        Some(YamlExplicitKey {
            indent: 0,
            has_key: true,
            value_continuation_indent: Some(4),
            pending_value_indent: None,
        })
    );
    let (_, state) = yaml.tokenize_line(": value", state);
    assert_eq!(state.yaml_explicit_key, None);

    // Block scalar header on the `?` line and its indented text body.
    let (tokens, state) = yaml.tokenize_line("? |", LexState::default());
    assert_eq!(
        token_texts("? |", &tokens),
        vec![
            (TokenKind::Operator, "?".to_string()),
            (TokenKind::Text, "|".to_string()),
        ]
    );
    assert_eq!(state.yaml_block_indent, Some(0));
    assert_eq!(
        state.yaml_explicit_key,
        Some(YamlExplicitKey {
            indent: 0,
            has_key: true,
            value_continuation_indent: None,
            pending_value_indent: None,
        })
    );
    let (tokens, state) = yaml.tokenize_line("  key text", state);
    assert_eq!(
        token_texts("  key text", &tokens),
        vec![(TokenKind::Text, "  key text".to_string())]
    );
    assert_eq!(
        state.yaml_explicit_key,
        Some(YamlExplicitKey {
            indent: 0,
            has_key: true,
            value_continuation_indent: None,
            pending_value_indent: None,
        })
    );
    let (tokens, state) = yaml.tokenize_line(": value", state);
    assert_eq!(
        token_texts(": value", &tokens),
        vec![
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );
    assert_eq!(state.yaml_block_indent, None);
    assert_eq!(state.yaml_explicit_key, None);

    // Block scalar header on a separate indented key body line.
    let (_, state) = yaml.tokenize_line("?", LexState::default());
    let (tokens, state) = yaml.tokenize_line("  >", state);
    assert_eq!(
        token_texts("  >", &tokens),
        vec![(TokenKind::Text, ">".to_string())]
    );
    assert_eq!(state.yaml_block_indent, Some(2));
    let (tokens, state) = yaml.tokenize_line("    body", state);
    assert_eq!(
        token_texts("    body", &tokens),
        vec![(TokenKind::Text, "    body".to_string())]
    );
    let (_, state) = yaml.tokenize_line(": value", state);
    assert_eq!(state.yaml_explicit_key, None);
}

#[test]
fn yaml_multiline_explicit_keys() {
    let yaml = lexer("yaml");
    let (tokens, state) = yaml.tokenize_line("? key", LexState::default());
    assert_eq!(
        token_texts("? key", &tokens),
        vec![
            (TokenKind::Operator, "?".to_string()),
            (TokenKind::Identifier, "key".to_string()),
        ]
    );
    assert_eq!(
        state.yaml_explicit_key,
        Some(YamlExplicitKey {
            indent: 0,
            has_key: true,
            value_continuation_indent: None,
            pending_value_indent: None,
        })
    );
    let (tokens, state) = yaml.tokenize_line(": value", state);
    assert_eq!(
        token_texts(": value", &tokens),
        vec![
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );
    assert_eq!(state.yaml_explicit_key, None);

    // Bare `?` with the key on the next indented line.
    let (tokens, state) = yaml.tokenize_line("?", LexState::default());
    assert_eq!(
        token_texts("?", &tokens),
        vec![(TokenKind::Operator, "?".to_string())]
    );
    assert_eq!(
        state.yaml_explicit_key,
        Some(YamlExplicitKey {
            indent: 0,
            has_key: false,
            value_continuation_indent: None,
            pending_value_indent: None,
        })
    );
    let (tokens, state) = yaml.tokenize_line("  key", state);
    assert_eq!(
        token_texts("  key", &tokens),
        vec![(TokenKind::Identifier, "key".to_string())]
    );
    assert_eq!(
        state.yaml_explicit_key,
        Some(YamlExplicitKey {
            indent: 0,
            has_key: true,
            value_continuation_indent: None,
            pending_value_indent: None,
        })
    );
    let (tokens, state) = yaml.tokenize_line(": value", state);
    assert_eq!(
        token_texts(": value", &tokens),
        vec![
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );
    assert_eq!(state.yaml_explicit_key, None);

    // Continuation line of a multi-line key stays a key token.
    let (_, state) = yaml.tokenize_line("? multi", LexState::default());
    let (tokens, state) = yaml.tokenize_line("  line key", state);
    assert_eq!(
        token_texts("  line key", &tokens),
        vec![(TokenKind::Identifier, "line key".to_string())]
    );
    assert_eq!(
        state.yaml_explicit_key,
        Some(YamlExplicitKey {
            indent: 0,
            has_key: true,
            value_continuation_indent: None,
            pending_value_indent: None,
        })
    );

    // A lone `:` separator followed by an indented value line.
    let (tokens, state) = yaml.tokenize_line(":", state);
    assert_eq!(
        token_texts(":", &tokens),
        vec![(TokenKind::Operator, ":".to_string())]
    );
    assert_eq!(state.yaml_explicit_key, None);
    let (tokens, state) = yaml.tokenize_line("  value", state);
    assert_eq!(
        token_texts("  value", &tokens),
        vec![(TokenKind::String, "value".to_string())]
    );
    assert_eq!(state.yaml_explicit_key, None);

    // A dedented ordinary mapping line ends the pending explicit entry.
    let (_, state) = yaml.tokenize_line("? key", LexState::default());
    let (tokens, state) = yaml.tokenize_line("next: value", state);
    assert_eq!(
        token_texts("next: value", &tokens),
        vec![
            (TokenKind::Identifier, "next".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );
    assert_eq!(state.yaml_explicit_key, None);
}

#[test]
fn yaml_explicit_key_value_plain_continuation() {
    let yaml = lexer("yaml");
    let (_, state) = yaml.tokenize_line("?", LexState::default());
    let (tokens, state) = yaml.tokenize_line("  a: first", state);
    assert_eq!(
        token_texts("  a: first", &tokens),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "first".to_string()),
        ]
    );
    assert_eq!(
        state.yaml_explicit_key,
        Some(YamlExplicitKey {
            indent: 0,
            has_key: true,
            value_continuation_indent: Some(2),
            pending_value_indent: None,
        })
    );
    let (tokens, state) = yaml.tokenize_line("    second line # note", state);
    assert_eq!(
        token_texts("    second line # note", &tokens),
        vec![
            (TokenKind::String, "second line".to_string()),
            (TokenKind::Comment, "# note".to_string()),
        ]
    );
    // A sibling key at the mapping key indent ends the continuation.
    let (tokens, state) = yaml.tokenize_line("  b: true", state);
    assert_eq!(
        token_texts("  b: true", &tokens),
        vec![
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Keyword, "true".to_string()),
        ]
    );
    // An empty mapping value starts a nested value node on deeper lines.
    let (tokens, state) = yaml.tokenize_line("  c:", state);
    assert_eq!(
        token_texts("  c:", &tokens),
        vec![
            (TokenKind::Identifier, "c".to_string()),
            (TokenKind::Operator, ":".to_string()),
        ]
    );
    assert_eq!(
        state
            .yaml_explicit_key
            .as_ref()
            .and_then(|explicit| explicit.pending_value_indent),
        Some(2)
    );
    let (tokens, state) = yaml.tokenize_line("    plain value", state);
    assert_eq!(
        token_texts("    plain value", &tokens),
        vec![(TokenKind::String, "plain value".to_string())]
    );
    // A nested mapping key regains key classification; its value continues.
    let (tokens, state) = yaml.tokenize_line("    d: 5", state);
    assert_eq!(
        token_texts("    d: 5", &tokens),
        vec![
            (TokenKind::Identifier, "d".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "5".to_string()),
        ]
    );
    let (tokens, state) = yaml.tokenize_line("      more", state);
    assert_eq!(
        token_texts("      more", &tokens),
        vec![(TokenKind::String, "more".to_string())]
    );
    // Mapping entries inside a sequence item track their key column.
    let (tokens, state) = yaml.tokenize_line("  - k: v", state);
    assert_eq!(
        token_texts("  - k: v", &tokens),
        vec![
            (TokenKind::Operator, "-".to_string()),
            (TokenKind::Identifier, "k".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "v".to_string()),
        ]
    );
    let (tokens, state) = yaml.tokenize_line("      cont", state);
    assert_eq!(
        token_texts("      cont", &tokens),
        vec![(TokenKind::String, "cont".to_string())]
    );
    let (tokens, state) = yaml.tokenize_line(": result", state);
    assert_eq!(
        token_texts(": result", &tokens),
        vec![
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "result".to_string()),
        ]
    );
    assert_eq!(state.yaml_explicit_key, None);
}

#[test]
fn yaml_explicit_key_value_flow_sequence() {
    let yaml = lexer("yaml");
    let (_, state) = yaml.tokenize_line("?", LexState::default());
    let (_, state) = yaml.tokenize_line("  key:", state);
    let (tokens, state) = yaml.tokenize_line("    [a,", state);
    assert_eq!(
        token_texts("    [a,", &tokens),
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::String, "a".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    assert_eq!(state.yaml_flow_stack, vec![YamlFlowContext::Sequence]);
    let (tokens, state) = yaml.tokenize_line("     b] # note", state);
    assert_eq!(
        token_texts("     b] # note", &tokens),
        vec![
            (TokenKind::String, "b".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Comment, "# note".to_string()),
        ]
    );
    assert!(state.yaml_flow_stack.is_empty());
    assert!(state.yaml_explicit_key.is_some());
    let (tokens, _) = yaml.tokenize_line(": result", state);
    assert_eq!(
        token_texts(": result", &tokens),
        vec![
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "result".to_string()),
        ]
    );
}

#[test]
fn yaml_explicit_key_nested_value_quoted_multiline() {
    let yaml = lexer("yaml");

    // Quoted value of a nested mapping inside the explicit key body keeps
    // STRING classification across continuation lines.
    let (_, state) = yaml.tokenize_line("?", LexState::default());
    let (tokens, state) = yaml.tokenize_line("  a: \"first line", state);
    assert_eq!(
        token_texts("  a: \"first line", &tokens),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "\"first line".to_string()),
        ]
    );
    assert_eq!(state.in_string, Some('"'));
    assert!(state.yaml_string_is_value);
    let (tokens, state) = yaml.tokenize_line("     second # not comment\" # done", state);
    assert_eq!(
        token_texts("     second # not comment\" # done", &tokens),
        vec![
            (TokenKind::String, "     second # not comment\"".to_string()),
            (TokenKind::Comment, "# done".to_string()),
        ]
    );
    assert_eq!(state.in_string, None);
    assert!(!state.yaml_string_is_value);
    let (tokens, state) = yaml.tokenize_line(": result", state);
    assert_eq!(
        token_texts(": result", &tokens),
        vec![
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "result".to_string()),
        ]
    );
    assert_eq!(state.yaml_explicit_key, None);

    // Quoted value below an empty nested mapping key (`value_node`).
    let (_, state) = yaml.tokenize_line("?", LexState::default());
    let (_, state) = yaml.tokenize_line("  key:", state);
    let (tokens, state) = yaml.tokenize_line("    \"first line", state);
    assert_eq!(
        token_texts("    \"first line", &tokens),
        vec![(TokenKind::String, "\"first line".to_string())]
    );
    assert!(state.yaml_string_is_value);
    let (tokens, state) = yaml.tokenize_line("     second line\"", state);
    assert_eq!(
        token_texts("     second line\"", &tokens),
        vec![(TokenKind::String, "     second line\"".to_string())]
    );
    assert_eq!(state.in_string, None);
    assert!(!state.yaml_string_is_value);

    // A multi-line quoted key at the top of the explicit key body stays
    // IDENTIFIER.
    let (tokens, state) = yaml.tokenize_line("? \"multi", LexState::default());
    assert_eq!(
        token_texts("? \"multi", &tokens),
        vec![
            (TokenKind::Operator, "?".to_string()),
            (TokenKind::Identifier, "\"multi".to_string()),
        ]
    );
    assert!(!state.yaml_string_is_value);
    let (tokens, state) = yaml.tokenize_line("  key\"", state);
    assert_eq!(
        token_texts("  key\"", &tokens),
        vec![(TokenKind::Identifier, "  key\"".to_string())]
    );
    assert_eq!(state.in_string, None);
    assert!(!state.yaml_string_is_value);
}

#[test]
fn yaml_block_flow_sequence_value_lookahead() {
    let yaml = lexer("yaml");
    let lex_lines = |lines: &[&str]| -> Vec<(Vec<(TokenKind, String)>, LexState)> {
        let mut state = LexState::default();
        let mut out = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            let (tokens, next) = yaml.tokenize_line_with_lookahead(line, state, |offset| {
                lines.get(index + 1 + offset).map(|s| (*s).to_string())
            });
            out.push((token_texts(line, &tokens), next.clone()));
            state = next;
        }
        out
    };

    // Standalone block-leading multi-line flow sequence value: lookahead
    // resolves the start line as a value sequence, so entries on the start
    // and intermediate lines are STRING rather than IDENTIFIER.
    let result = lex_lines(&["[a,", " b,", " c] # note"]);
    assert_eq!(
        result[0].0,
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::String, "a".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    assert_eq!(result[0].1.yaml_flow_stack, vec![YamlFlowContext::Sequence]);
    assert!(!result[0].1.yaml_tentative_flow_key);
    assert_eq!(result[0].1.yaml_lookahead_span, 2);
    assert_eq!(
        result[1].0,
        vec![
            (TokenKind::String, "b".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    assert_eq!(result[1].1.yaml_lookahead_span, 0);
    assert_eq!(
        result[2].0,
        vec![
            (TokenKind::String, "c".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Comment, "# note".to_string()),
        ]
    );
    assert!(result[2].1.yaml_flow_stack.is_empty());

    // A block-level multi-line flow sequence key keeps key classification
    // when the closing line is followed by `:`.
    let result = lex_lines(&["[a,", " b,", " c]: value"]);
    assert_eq!(
        result[0].0,
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    assert_eq!(
        result[0].1.yaml_flow_stack,
        vec![YamlFlowContext::KeySequence]
    );
    assert_eq!(result[0].1.yaml_lookahead_span, 2);
    assert_eq!(
        result[1].0,
        vec![
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    assert_eq!(
        result[2].0,
        vec![
            (TokenKind::Identifier, "c".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "value".to_string()),
        ]
    );
    assert!(result[2].1.yaml_flow_stack.is_empty());
    assert!(!result[2].1.yaml_tentative_flow_key);

    // Sequence-item flow value and bracket-like text inside quotes/comments.
    let result = lex_lines(&["- [\"a]\", # ]", "  b]"]);
    assert_eq!(
        result[0].0,
        vec![
            (TokenKind::Operator, "-".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::String, "\"a]\"".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Comment, "# ]".to_string()),
        ]
    );
    assert_eq!(result[0].1.yaml_flow_stack, vec![YamlFlowContext::Sequence]);
    assert_eq!(result[0].1.yaml_lookahead_span, 1);
    assert_eq!(
        result[1].0,
        vec![
            (TokenKind::String, "b".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );

    // EOF before the root closes: no decision, fall back to the tentative
    // key heuristic and report the inspected span.
    let result = lex_lines(&["[a,", " b"]);
    assert_eq!(
        result[0].0,
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    assert!(result[0].1.yaml_tentative_flow_key);
    assert_eq!(result[0].1.yaml_lookahead_span, 2);
    assert_eq!(result[1].0, vec![(TokenKind::Identifier, "b".to_string())]);
}

#[test]
fn yaml_block_flow_value_vs_key_heuristic() {
    let yaml = lexer("yaml");
    // A mapping key with an empty inline value makes the following
    // indented flow collection a value, not a compound key.
    let (_, state) = yaml.tokenize_line("items:", LexState::default());
    assert_eq!(state.yaml_pending_value_indent, Some(0));
    let (tokens, state) = yaml.tokenize_line("  [a,", state);
    assert_eq!(
        token_texts("  [a,", &tokens),
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::String, "a".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    assert_eq!(state.yaml_flow_stack, vec![YamlFlowContext::Sequence]);
    let (tokens, state) = yaml.tokenize_line("   b]", state);
    assert_eq!(
        token_texts("   b]", &tokens),
        vec![
            (TokenKind::String, "b".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );
    assert!(state.yaml_flow_stack.is_empty());
    assert!(!state.yaml_tentative_flow_key);

    // Flow mapping values keep inner keys as mapping keys.
    let (_, state) = yaml.tokenize_line("conf:", LexState::default());
    let (tokens, state) = yaml.tokenize_line("  {", state);
    assert_eq!(
        token_texts("  {", &tokens),
        vec![(TokenKind::Operator, "{".to_string())]
    );
    assert_eq!(
        state.yaml_flow_stack,
        vec![YamlFlowContext::Mapping { expect_key: true }]
    );
    let (tokens, state) = yaml.tokenize_line("    a: 1", state);
    assert_eq!(
        token_texts("    a: 1", &tokens),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    let (tokens, state) = yaml.tokenize_line("  }", state);
    assert_eq!(
        token_texts("  }", &tokens),
        vec![(TokenKind::Operator, "}".to_string())]
    );
    assert!(state.yaml_flow_stack.is_empty());

    // A sequence indicator with no inline content expects its item value
    // on a deeper line.
    let (_, state) = yaml.tokenize_line("list:", LexState::default());
    let (tokens, state) = yaml.tokenize_line("  -", state);
    assert_eq!(
        token_texts("  -", &tokens),
        vec![(TokenKind::Operator, "-".to_string())]
    );
    assert_eq!(state.yaml_pending_value_indent, Some(2));
    let (tokens, state) = yaml.tokenize_line("    [x,", state);
    assert_eq!(
        token_texts("    [x,", &tokens),
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::String, "x".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    assert_eq!(state.yaml_flow_stack, vec![YamlFlowContext::Sequence]);
    let (tokens, _) = yaml.tokenize_line("     y]", state);
    assert_eq!(
        token_texts("     y]", &tokens),
        vec![
            (TokenKind::String, "y".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );

    // Genuine block-level multi-line flow key stays in key mode.
    let (tokens, state) = yaml.tokenize_line("[a,", LexState::default());
    assert_eq!(
        token_texts("[a,", &tokens),
        vec![
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ",".to_string()),
        ]
    );
    assert!(state.yaml_tentative_flow_key);
    let (tokens, state) = yaml.tokenize_line(" b]: c", state);
    assert_eq!(
        token_texts(" b]: c", &tokens),
        vec![
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::String, "c".to_string()),
        ]
    );
    assert!(!state.yaml_tentative_flow_key);
    assert!(state.yaml_flow_stack.is_empty());

    // A tentative block flow key that closes without `:` on its closing
    // line falls back to value classification for that line.
    let (_, state) = yaml.tokenize_line("[a,", LexState::default());
    let (tokens, state) = yaml.tokenize_line(" b] # note", state);
    assert_eq!(
        token_texts(" b] # note", &tokens),
        vec![
            (TokenKind::String, "b".to_string()),
            (TokenKind::Operator, "]".to_string()),
            (TokenKind::Comment, "# note".to_string()),
        ]
    );
    assert!(!state.yaml_tentative_flow_key);
    assert!(state.yaml_flow_stack.is_empty());
}

#[test]
fn yaml_block_scalar_indent_indicator_validation() {
    let yaml = lexer("yaml");
    for indicator in ["|1", "|9", "|2-", "|-2", "|2+", "|+2", ">+2", ">2-"] {
        let line = format!("key: {indicator}");
        let (tokens, state) = yaml.tokenize_line(&line, LexState::default());
        assert_eq!(
            token_texts(&line, &tokens),
            vec![
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Text, indicator.to_string()),
            ],
            "valid indicator {indicator}"
        );
        assert_eq!(state.yaml_block_indent, Some(0), "{indicator}");
    }
    let (tokens, state) = yaml.tokenize_line("key: |2- # note", LexState::default());
    assert_eq!(
        token_texts("key: |2- # note", &tokens),
        vec![
            (TokenKind::Identifier, "key".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Text, "|2-".to_string()),
            (TokenKind::Comment, "# note".to_string()),
        ]
    );
    assert_eq!(state.yaml_block_indent, Some(0));

    for indicator in [
        "|0", ">0", "|10", "|12", "|11", "|22", "|2+3", "|1-2", "|+-", "|-+", "|2--", "|1++",
        ">+2+", "|0-",
    ] {
        let line = format!("key: {indicator}");
        let (tokens, state) = yaml.tokenize_line(&line, LexState::default());
        assert_eq!(
            token_texts(&line, &tokens),
            vec![
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Error, indicator.to_string()),
            ],
            "invalid indicator {indicator}"
        );
        assert_eq!(state.yaml_block_indent, None, "{indicator}");
    }
}

#[test]
fn yaml_styles_resolve() {
    let table = crate::style::StyleTable::embedded();
    let yaml = table.lexer("yaml").expect("yaml styles");
    for (kind, style, color) in [
        (TokenKind::Identifier, "IDENTIFIER", 0x000080),
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
        (TokenKind::Number, "NUMBER", 0xFF8040),
        (TokenKind::Reference, "REFERENCE", 0x804000),
        (TokenKind::Document, "DOCUMENT", 0x0000FF),
        (TokenKind::Text, "TEXT", 0x808080),
        (TokenKind::Error, "ERROR", 0xFF0000),
    ] {
        let resolved = yaml
            .style_for_kind(kind)
            .expect("style for yaml token kind");
        assert_eq!(resolved.name, style, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn yaml_state_resets_for_embedded_markup() {
    let mut state = LexState {
        in_string: Some('"'),
        yaml_block_indent: Some(2),
        yaml_flow_stack: vec![YamlFlowContext::Mapping { expect_key: false }],
        yaml_explicit_key: Some(YamlExplicitKey {
            indent: 0,
            has_key: true,
            value_continuation_indent: None,
            pending_value_indent: None,
        }),
        yaml_pending_value_indent: Some(2),
        yaml_tentative_flow_key: true,
        yaml_string_is_value: true,
        yaml_lookahead_span: 3,
        ..LexState::default()
    };
    state.reset_embedded_code_state();
    assert_eq!(state.in_string, None);
    assert_eq!(state.yaml_block_indent, None);
    assert!(state.yaml_flow_stack.is_empty());
    assert_eq!(state.yaml_explicit_key, None);
    assert_eq!(state.yaml_pending_value_indent, None);
    assert!(!state.yaml_tentative_flow_key);
    assert!(!state.yaml_string_is_value);
    assert_eq!(state.yaml_lookahead_span, 0);
}
