use super::*;

/// The dedicated `rust` lexer replaces the generic CLike tokenizer, so the
/// language must resolve to [`LexerKind::Rust`] and classify word lists by
/// keyword class.
#[test]
fn rust_kind_and_keyword_classes() {
    let rust = lexer("rust");
    assert_eq!(
        lexer_kind(Language::from_name("rust")),
        Some(LexerKind::Rust)
    );
    assert_eq!(
        tokens_of(&rust, "fn main() { let x = 1; }"),
        vec![
            (TokenKind::Keyword, "fn".to_string()),
            (TokenKind::Identifier, "main".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Keyword, "let".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, ";".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
    // instre2 holds the built-in primitive types.
    for word in ["bool", "char", "u32", "i64", "usize", "str", "f64"] {
        assert_eq!(
            tokens_of(&rust, word),
            vec![(TokenKind::Keyword2, word.to_string())],
            "{word}"
        );
    }
    // `type1` (`instre1` is checked first, so `Self` must not be shadowed).
    assert_eq!(
        tokens_of(&rust, "Self"),
        vec![(TokenKind::Type, "Self".to_string())]
    );
    // Unknown words are plain identifiers.
    assert_eq!(
        tokens_of(&rust, "my_function"),
        vec![(TokenKind::Identifier, "my_function".to_string())]
    );
}

#[test]
fn rust_line_and_doc_comments() {
    let rust = lexer("rust");
    assert_eq!(
        tokens_of(&rust, "// note"),
        vec![(TokenKind::CommentLine, "// note".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "/// outer doc"),
        vec![(TokenKind::CommentLineDoc, "/// outer doc".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "//! inner doc"),
        vec![(TokenKind::CommentLineDoc, "//! inner doc".to_string())]
    );
    // `////` is not a doc comment (only `///N`/`//!` are).
    assert_eq!(
        tokens_of(&rust, "//// four"),
        vec![(TokenKind::CommentLine, "//// four".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "let x = 1; // trailing"),
        vec![
            (TokenKind::Keyword, "let".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, ";".to_string()),
            (TokenKind::CommentLine, "// trailing".to_string()),
        ]
    );
    // `/*` / `/**` / `/*!` block comments.
    assert_eq!(
        tokens_of(&rust, "/* block */"),
        vec![(TokenKind::Comment, "/* block */".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "/** doc */"),
        vec![(TokenKind::CommentDoc, "/** doc */".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "/*! doc */"),
        vec![(TokenKind::CommentDoc, "/*! doc */".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "/*** not doc */"),
        vec![(TokenKind::Comment, "/*** not doc */".to_string())]
    );
}

#[test]
fn rust_nested_block_comments() {
    let rust = lexer("rust");
    // Nested `/* */` pairs collapse into one comment token when they close on
    // the same line.
    assert_eq!(
        tokens_of(&rust, "/* a /* b */ c */"),
        vec![(TokenKind::Comment, "/* a /* b */ c */".to_string())]
    );

    // A nested comment open across the line break keeps the depth in state.
    let line1 = "/* outer /* inner";
    let (tokens, state) = rust.tokenize_line(line1, LexState::default());
    assert_eq!(
        token_texts(line1, &tokens),
        vec![(TokenKind::Comment, "/* outer /* inner".to_string())]
    );
    assert_eq!(state.rust_block_comment_depth, 2);
    assert!(!state.rust_block_comment_doc);

    let line2 = "inner */ still outer";
    let (tokens, state) = rust.tokenize_line(line2, state);
    assert_eq!(
        token_texts(line2, &tokens),
        vec![(TokenKind::Comment, "inner */ still outer".to_string())]
    );
    assert_eq!(state.rust_block_comment_depth, 1);

    let line3 = "close */";
    let (tokens, state) = rust.tokenize_line(line3, state);
    assert_eq!(
        token_texts(line3, &tokens),
        vec![(TokenKind::Comment, "close */".to_string())]
    );
    assert_eq!(state, LexState::default());

    // A block-doc comment keeps its doc style while it spans lines.
    let line1 = "/** doc open";
    let (tokens, state) = rust.tokenize_line(line1, LexState::default());
    assert_eq!(
        token_texts(line1, &tokens),
        vec![(TokenKind::CommentDoc, "/** doc open".to_string())]
    );
    assert_eq!(state.rust_block_comment_depth, 1);
    assert!(state.rust_block_comment_doc);

    let line2 = "still doc */";
    let (tokens, state) = rust.tokenize_line(line2, state);
    assert_eq!(
        token_texts(line2, &tokens),
        vec![(TokenKind::CommentDoc, "still doc */".to_string())]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn rust_string_families() {
    let rust = lexer("rust");
    assert_eq!(
        tokens_of(&rust, "\"hello\""),
        vec![(TokenKind::RustString, "\"hello\"".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "\"escaped \\\" quote\""),
        vec![(TokenKind::RustString, "\"escaped \\\" quote\"".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "b\"bytes\""),
        vec![(TokenKind::RustByteString, "b\"bytes\"".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "c\"cstr\""),
        vec![(TokenKind::RustCString, "c\"cstr\"".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "r\"raw\""),
        vec![(TokenKind::RustRawString, "r\"raw\"".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "r#\"raw # here\"#"),
        vec![(TokenKind::RustRawString, "r#\"raw # here\"#".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "r##\"a # b\" \" c\"##"),
        vec![(
            TokenKind::RustRawString,
            "r##\"a # b\" \" c\"##".to_string()
        )]
    );
    assert_eq!(
        tokens_of(&rust, "br#\"raw bytes\"#"),
        vec![(
            TokenKind::RustRawByteString,
            "br#\"raw bytes\"#".to_string()
        )]
    );
    assert_eq!(
        tokens_of(&rust, "br\"raw bytes\""),
        vec![(TokenKind::RustRawByteString, "br\"raw bytes\"".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "cr#\"raw c\"#"),
        vec![(TokenKind::RustRawCString, "cr#\"raw c\"#".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "cr\"raw c\""),
        vec![(TokenKind::RustRawCString, "cr\"raw c\"".to_string())]
    );

    // A string family mixed with code keeps the neighbouring tokens.
    assert_eq!(
        tokens_of(&rust, "let s = r#\"x\"#;"),
        vec![
            (TokenKind::Keyword, "let".to_string()),
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::RustRawString, "r#\"x\"#".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
}

#[test]
fn rust_multiline_string_state() {
    let rust = lexer("rust");

    // A regular string left open resumes on the next line.
    let line1 = "let s = \"unterminated";
    let (tokens, state) = rust.tokenize_line(line1, LexState::default());
    assert_eq!(
        token_texts(line1, &tokens),
        vec![
            (TokenKind::Keyword, "let".to_string()),
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::RustString, "\"unterminated".to_string()),
        ]
    );
    assert_eq!(
        state.rust_string,
        Some(RustStringState::Quoted(RustStringType::String))
    );

    let line2 = "still string\";";
    let (tokens, state) = rust.tokenize_line(line2, state);
    assert_eq!(
        token_texts(line2, &tokens),
        vec![
            (TokenKind::RustString, "still string\"".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    // A raw string carries its open hash count across lines.
    let line1 = "let s = r#\"open";
    let (tokens, state) = rust.tokenize_line(line1, LexState::default());
    assert_eq!(
        token_texts(line1, &tokens),
        vec![
            (TokenKind::Keyword, "let".to_string()),
            (TokenKind::Identifier, "s".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::RustRawString, "r#\"open".to_string()),
        ]
    );
    assert_eq!(
        state.rust_string,
        Some(RustStringState::Raw {
            hashes: 1,
            kind: RustStringType::RawString
        })
    );

    let line2 = "still \" # in raw";
    let (tokens, state) = rust.tokenize_line(line2, state);
    assert_eq!(
        token_texts(line2, &tokens),
        vec![(TokenKind::RustRawString, "still \" # in raw".to_string())]
    );
    assert_eq!(
        state.rust_string,
        Some(RustStringState::Raw {
            hashes: 1,
            kind: RustStringType::RawString
        })
    );

    let line3 = "close\"#;";
    let (tokens, state) = rust.tokenize_line(line3, state);
    assert_eq!(
        token_texts(line3, &tokens),
        vec![
            (TokenKind::RustRawString, "close\"#".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    // A C string resumes with the escape-aware scanner (upstream's initial
    // full lex). A preceding backslash escapes the quote so the string stays
    // open and the following line is not swallowed by a leaked state.
    let line1 = "c\"cstr";
    let (tokens, state) = rust.tokenize_line(line1, LexState::default());
    assert_eq!(
        token_texts(line1, &tokens),
        vec![(TokenKind::RustCString, "c\"cstr".to_string())]
    );
    assert_eq!(
        state.rust_string,
        Some(RustStringState::Quoted(RustStringType::CString))
    );

    let line2 = "more\";";
    let (tokens, state) = rust.tokenize_line(line2, state);
    assert_eq!(
        token_texts(line2, &tokens),
        vec![
            (TokenKind::RustCString, "more\"".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    let line1 = "c\"a\\";
    let (tokens, state) = rust.tokenize_line(line1, LexState::default());
    assert_eq!(
        token_texts(line1, &tokens),
        vec![(TokenKind::RustCString, "c\"a\\".to_string())]
    );
    assert_eq!(
        state.rust_string,
        Some(RustStringState::Quoted(RustStringType::CString))
    );
    let line2 = "\\\"b\"";
    let (tokens, state) = rust.tokenize_line(line2, state);
    assert_eq!(
        token_texts(line2, &tokens),
        vec![(TokenKind::RustCString, "\\\"b\"".to_string())]
    );
    assert_eq!(state, LexState::default());
    let line3 = "code();";
    let (tokens, state) = rust.tokenize_line(line3, state);
    assert_eq!(
        token_texts(line3, &tokens),
        vec![
            (TokenKind::Identifier, "code".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    // A byte string resumes as a byte string.
    let line1 = "b\"bytes";
    let (tokens, state) = rust.tokenize_line(line1, LexState::default());
    assert_eq!(
        token_texts(line1, &tokens),
        vec![(TokenKind::RustByteString, "b\"bytes".to_string())]
    );
    assert_eq!(
        state.rust_string,
        Some(RustStringState::Quoted(RustStringType::ByteString))
    );

    let line2 = "more\"";
    let (tokens, state) = rust.tokenize_line(line2, state);
    assert_eq!(
        token_texts(line2, &tokens),
        vec![(TokenKind::RustByteString, "more\"".to_string())]
    );
    assert_eq!(state, LexState::default());
}

#[test]
fn rust_lifetimes_and_characters() {
    let rust = lexer("rust");
    for lifetime in ["'a", "'static", "'_"] {
        assert_eq!(
            tokens_of(&rust, lifetime),
            vec![(TokenKind::Lifetime, lifetime.to_string())],
            "{lifetime}"
        );
    }
    assert_eq!(
        tokens_of(&rust, "'\\n'"),
        vec![(TokenKind::Char, "'\\n'".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "'a'"),
        vec![(TokenKind::Char, "'a'".to_string())]
    );
    // The byte prefix is part of the byte-character token.
    assert_eq!(
        tokens_of(&rust, "b'a'"),
        vec![(TokenKind::RustByteCharacter, "b'a'".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "b'\\n'"),
        vec![(TokenKind::RustByteCharacter, "b'\\n'".to_string())]
    );

    // Lifetimes inside a declaration.
    assert_eq!(
        tokens_of(&rust, "fn f<'a>(x: &'a str) {}"),
        vec![
            (TokenKind::Keyword, "fn".to_string()),
            (TokenKind::Identifier, "f".to_string()),
            (TokenKind::Operator, "<".to_string()),
            (TokenKind::Lifetime, "'a".to_string()),
            (TokenKind::Operator, ">".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Operator, "&".to_string()),
            (TokenKind::Lifetime, "'a".to_string()),
            (TokenKind::Keyword2, "str".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Operator, "}".to_string()),
        ]
    );
}

#[test]
fn rust_macros_and_raw_identifiers() {
    let rust = lexer("rust");
    for macro_name in ["println!", "vec!", "macro_rules!"] {
        assert_eq!(
            tokens_of(&rust, macro_name),
            vec![(TokenKind::Macro, macro_name.to_string())],
            "{macro_name}"
        );
    }
    // `!=` is a two-character operator once the identifier is separated.
    assert_eq!(
        tokens_of(&rust, "a != b"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "!=".to_string()),
            (TokenKind::Identifier, "b".to_string()),
        ]
    );
    // Upstream `ScanIdentifier` munches the `!` even before `=`, so `a!=b`
    // yields the macro `a!`.
    assert_eq!(
        tokens_of(&rust, "a!=b"),
        vec![
            (TokenKind::Macro, "a!".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "b".to_string()),
        ]
    );

    // Raw identifiers are single identifier tokens (`r#` prefix included).
    assert_eq!(
        tokens_of(&rust, "r#foo"),
        vec![(TokenKind::Identifier, "r#foo".to_string())]
    );
    // Restricted raw identifiers are lexical errors.
    for restricted in ["r#crate", "r#self", "r#super", "r#Self"] {
        assert_eq!(
            tokens_of(&rust, restricted),
            vec![(TokenKind::RustLexError, restricted.to_string())],
            "{restricted}"
        );
    }
}

#[test]
fn rust_numbers() {
    let rust = lexer("rust");
    for number in [
        "42",
        "0xFF",
        "0b1010",
        "0o777",
        "1_000_000",
        "3.14",
        "5.",
        "1e10",
        "1E-5",
        "1.5e3",
        "10u32",
        "1i64",
        "1i128",
        "1usize",
        "2f64",
        "1.0f32",
    ] {
        assert_eq!(
            tokens_of(&rust, number),
            vec![(TokenKind::Number, number.to_string())],
            "{number}"
        );
    }
    // Ranges and method calls keep the dot out of the number.
    assert_eq!(
        tokens_of(&rust, "1..2"),
        vec![
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, "..".to_string()),
            (TokenKind::Number, "2".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&rust, "1.foo()"),
        vec![
            (TokenKind::Number, "1".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Identifier, "foo".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
}

#[test]
fn rust_lexical_errors() {
    let rust = lexer("rust");
    // A stray backtick is not a Rust token.
    assert_eq!(
        tokens_of(&rust, "`"),
        vec![(TokenKind::RustLexError, "`".to_string())]
    );
    // Malformed numbers.
    assert_eq!(
        tokens_of(&rust, "0x"),
        vec![(TokenKind::RustLexError, "0x".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "1f"),
        vec![(TokenKind::RustLexError, "1f".to_string())]
    );
    assert_eq!(
        tokens_of(&rust, "1e"),
        vec![(TokenKind::RustLexError, "1e".to_string())]
    );
    // A raw-string prefix without a quote is an error.
    assert_eq!(
        tokens_of(&rust, "r#!"),
        vec![
            (TokenKind::RustLexError, "r#".to_string()),
            (TokenKind::Operator, "!".to_string()),
        ]
    );
}

#[test]
fn rust_operators_and_shebang() {
    let rust = lexer("rust");
    for operator in [
        "->", "=>", "::", "<<=", ">>=", "..", "&&", "||", "==", "!=", "<=", ">=", "+=", "-=", "*=",
        "/=", "%=", "^=", "&=", "|=", "<<", ">>",
    ] {
        assert_eq!(
            tokens_of(&rust, operator),
            vec![(TokenKind::Operator, operator.to_string())],
            "{operator}"
        );
    }
    for operator in [
        ";", ",", "(", ")", "{", "}", "[", "]", "@", "#", "~", "+", "*", "/", "^", "%", ".", ":",
        "!", "<", ">", "=", "-", "&", "|", "$", "?",
    ] {
        assert_eq!(
            tokens_of(&rust, operator),
            vec![(TokenKind::Operator, operator.to_string())],
            "{operator}"
        );
    }
    // A `#!` shebang line at the start of a line is a line comment.
    assert_eq!(
        tokens_of(&rust, "#!/usr/bin/env rust"),
        vec![(TokenKind::CommentLine, "#!/usr/bin/env rust".to_string())]
    );
    // `#![...]` is an inner attribute, not a shebang.
    assert_eq!(
        tokens_of(&rust, "#![no_std]"),
        vec![
            (TokenKind::Operator, "#".to_string()),
            (TokenKind::Operator, "!".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "no_std".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );
}

/// Each Rust token kind resolves to the matching `<WordsStyle>` in the bundled
/// `rust` style table (either by `keywordClass` or by style name).
#[test]
fn rust_style_names_resolve() {
    let table = crate::style::StyleTable::embedded();
    let rust = table.lexer("rust").expect("rust styles");
    let cases = [
        (TokenKind::Keyword, "KEYWORDS 1"),
        (TokenKind::Keyword2, "KEYWORDS 2"),
        (TokenKind::Type, "KEYWORDS 3"),
        (TokenKind::Type2, "KEYWORDS 4"),
        (TokenKind::Type3, "KEYWORDS 5"),
        (TokenKind::Type4, "KEYWORDS 6"),
        (TokenKind::Type5, "KEYWORDS 7"),
        (TokenKind::Number, "NUMBER"),
        (TokenKind::Comment, "BLOCK COMMENT"),
        (TokenKind::CommentLine, "LINE COMMENT"),
        (TokenKind::CommentDoc, "BLOCK DOC COMMENT"),
        (TokenKind::CommentLineDoc, "LINE DOC COMMENT"),
        (TokenKind::RustString, "REGULAR STRING"),
        (TokenKind::RustRawString, "RAW STRING"),
        (TokenKind::Char, "CHARACTER"),
        (TokenKind::Operator, "OPERATOR"),
        (TokenKind::Identifier, "IDENTIFIER"),
        (TokenKind::Lifetime, "LIFETIME"),
        (TokenKind::Macro, "MACRO"),
        (TokenKind::RustLexError, "LEXICAL ERROR"),
        (TokenKind::RustByteString, "BYTE STRING"),
        (TokenKind::RustRawByteString, "RAW BYTE STRING"),
        (TokenKind::RustByteCharacter, "BYTE CHARACTER"),
        (TokenKind::RustCString, "C STRING"),
        (TokenKind::RustRawCString, "RAW C STRING"),
    ];
    for (kind, expected) in cases {
        assert_eq!(
            rust.style_for_kind(kind).map(|style| style.name.as_str()),
            Some(expected),
            "{kind:?}"
        );
    }
}

#[test]
fn rust_string_and_character_escapes() {
    let rust = lexer("rust");
    for line in [
        r#""\x41""#,
        r#""\u{41}""#,
        r#""\u{1F600}""#,
        r#""\n""#,
        r#""\\""#,
    ] {
        assert_eq!(
            tokens_of(&rust, line),
            vec![(TokenKind::RustString, line.to_string())],
            "{line}"
        );
    }
    for line in [r#"'\x41'"#, r#"'\u{41}'"#, r#"'\n'"#] {
        assert_eq!(
            tokens_of(&rust, line),
            vec![(TokenKind::Char, line.to_string())],
            "{line}"
        );
    }
    assert_eq!(
        tokens_of(&rust, r#"b'\x41'"#),
        vec![(TokenKind::RustByteCharacter, r#"b'\x41'"#.to_string())]
    );
    // `\u` is not a byte-string escape: upstream ends the byte string at the
    // backslash and tokenizes the rest of the line normally.
    assert_eq!(
        tokens_of(&rust, r#"b"\u{41}""#),
        vec![
            (TokenKind::RustByteString, r#"b"\"#.to_string()),
            (TokenKind::Identifier, "u".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Number, "41".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::RustString, "\"".to_string()),
        ]
    );
    // A malformed `\x` escape ends the string at the offending character; the
    // trailing quote opens (and immediately fails) a second string token.
    assert_eq!(
        tokens_of(&rust, r#""\x4""#),
        vec![
            (TokenKind::RustString, r#""\x4"#.to_string()),
            (TokenKind::RustString, "\"".to_string()),
        ]
    );
}

#[test]
fn rust_non_ascii_byte_literals_and_resumed_raw_strings() {
    let rust = lexer("rust");
    // A non-ASCII byte ends a byte string; the rest of the line is normal.
    assert_eq!(
        tokens_of(&rust, "b\"あ\""),
        vec![
            (TokenKind::RustByteString, "b\"".to_string()),
            (TokenKind::Identifier, "あ".to_string()),
            (TokenKind::RustString, "\"".to_string()),
        ]
    );

    // A raw byte string that meets a non-ASCII byte on the same line ends
    // early without carrying a line state, so the rest of the line (and the
    // next line) is tokenized normally instead of being swallowed.
    let line1 = "br#\"aaαα";
    let (tokens, state) = rust.tokenize_line(line1, LexState::default());
    assert_eq!(
        token_texts(line1, &tokens),
        vec![
            (TokenKind::RustRawByteString, "br#\"aa".to_string()),
            (TokenKind::Identifier, "αα".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());
    let line2 = "ああ";
    let (tokens, state) = rust.tokenize_line(line2, state);
    assert_eq!(
        token_texts(line2, &tokens),
        vec![(TokenKind::Identifier, "ああ".to_string())]
    );
    assert_eq!(state, LexState::default());

    // An ASCII raw byte string does resume across lines.
    let line1 = "br#\"aa";
    let (tokens, state) = rust.tokenize_line(line1, LexState::default());
    assert_eq!(
        token_texts(line1, &tokens),
        vec![(TokenKind::RustRawByteString, "br#\"aa".to_string())]
    );
    assert_eq!(
        state.rust_string,
        Some(RustStringState::Raw {
            hashes: 1,
            kind: RustStringType::RawByteString,
        })
    );
    let line2 = "bb\"#;";
    let (tokens, state) = rust.tokenize_line(line2, state);
    assert_eq!(
        token_texts(line2, &tokens),
        vec![
            (TokenKind::RustRawByteString, "bb\"#".to_string()),
            (TokenKind::Operator, ";".to_string()),
        ]
    );
    assert_eq!(state, LexState::default());

    // A raw C string resumes the same way.
    let line1 = "cr#\"aa";
    let (tokens, state) = rust.tokenize_line(line1, LexState::default());
    assert_eq!(
        token_texts(line1, &tokens),
        vec![(TokenKind::RustRawCString, "cr#\"aa".to_string())]
    );
    assert_eq!(
        state.rust_string,
        Some(RustStringState::Raw {
            hashes: 1,
            kind: RustStringType::RawCString,
        })
    );
    let line2 = "bb\"#";
    let (tokens, state) = rust.tokenize_line(line2, state);
    assert_eq!(
        token_texts(line2, &tokens),
        vec![(TokenKind::RustRawCString, "bb\"#".to_string())]
    );
    assert_eq!(state, LexState::default());

    // The shebang rule is a per-line decision here (the line tokenizer has no
    // document offset), so `#!` is a comment on every line, not just the first.
    let line1 = "let x = 1;";
    let (_, state) = rust.tokenize_line(line1, LexState::default());
    let line2 = "#!/bin/sh";
    let (tokens, state) = rust.tokenize_line(line2, state);
    assert_eq!(
        token_texts(line2, &tokens),
        vec![(TokenKind::CommentLine, "#!/bin/sh".to_string())]
    );
    assert_eq!(state, LexState::default());
}
