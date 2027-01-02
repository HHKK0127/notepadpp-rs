use super::*;

/// Serialize Haskell tests that read the process-wide `haskell_*` options so
/// they cannot observe another test's setting. Any test that lexes Haskell
/// while an option setter may run (including tests in other modules) has to
/// take this lock as well.
fn haskell_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static HASKELL_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    HASKELL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
fn haskell_kind_and_basic_tokens() {
    let _lock = haskell_test_lock();
    let haskell = lexer("haskell");
    assert_eq!(
        lexer_kind(Language::from_name("haskell")),
        Some(LexerKind::Haskell)
    );
    assert_eq!(
        tokens_of(&haskell, "x = 1"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
}

#[test]
fn haskell_comments_and_nested_blocks() {
    let _lock = haskell_test_lock();
    let haskell = lexer("haskell");
    assert_eq!(
        tokens_of(&haskell, "-- note"),
        vec![(TokenKind::CommentLine, "-- note".to_string())]
    );
    assert_eq!(
        tokens_of(&haskell, "x = 1 -- trailing"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::CommentLine, "-- trailing".to_string()),
        ]
    );
    // LexHaskell treats dashes followed by a symbol as one operator.
    for line in ["-->", "--|", "--->", "x ---> y"] {
        let tokens = tokens_of(&haskell, line);
        match line {
            "x ---> y" => {
                assert_eq!(
                    tokens,
                    vec![
                        (TokenKind::Identifier, "x".to_string()),
                        (TokenKind::Operator, "--->".to_string()),
                        (TokenKind::Identifier, "y".to_string()),
                    ]
                );
            }
            _ => assert_eq!(
                tokens,
                vec![(TokenKind::Operator, line.to_string())],
                "{line}"
            ),
        }
    }
    assert_eq!(
        tokens_of(&haskell, "--- note"),
        vec![(TokenKind::CommentLine, "--- note".to_string())]
    );
    assert_eq!(
        tokens_of(&haskell, "--nope"),
        vec![(TokenKind::CommentLine, "--nope".to_string())]
    );

    assert_eq!(
        tokens_of(&haskell, "{- a {- b {- c -} d -} e -}"),
        vec![
            (TokenKind::CommentBlock, "{- a ".to_string()),
            (TokenKind::CommentBlock2, "{- b ".to_string()),
            (TokenKind::CommentBlock3, "{- c -}".to_string()),
            (TokenKind::CommentBlock2, " d -}".to_string()),
            (TokenKind::CommentBlock, " e -}".to_string()),
        ]
    );
    // The comment block style cycles every three nesting levels.
    assert_eq!(
        tokens_of(&haskell, "{- {- {- {- x -} -} -} -}"),
        vec![
            (TokenKind::CommentBlock, "{- ".to_string()),
            (TokenKind::CommentBlock2, "{- ".to_string()),
            (TokenKind::CommentBlock3, "{- ".to_string()),
            (TokenKind::CommentBlock, "{- x -}".to_string()),
            (TokenKind::CommentBlock3, " -}".to_string()),
            (TokenKind::CommentBlock2, " -}".to_string()),
            (TokenKind::CommentBlock, " -}".to_string()),
        ]
    );
}

#[test]
fn haskell_pragmas() {
    let _lock = haskell_test_lock();
    let haskell = lexer("haskell");
    assert_eq!(
        tokens_of(&haskell, "{-# LANGUAGE OverloadedStrings #-}"),
        vec![(
            TokenKind::Pragma,
            "{-# LANGUAGE OverloadedStrings #-}".to_string()
        )]
    );
    assert_eq!(
        tokens_of(&haskell, "{-# LANGUAGE Foo #-} x = 1"),
        vec![
            (TokenKind::Pragma, "{-# LANGUAGE Foo #-}".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    // A pragma carries across lines until `#-}`.
    let (tokens, state) = haskell.tokenize_line("{-# LANGUAGE Foo", LexState::default());
    assert_eq!(
        token_texts("{-# LANGUAGE Foo", &tokens),
        vec![(TokenKind::Pragma, "{-# LANGUAGE Foo".to_string())]
    );
    assert!(state.haskell_state.pragma);
    let line = "  #-} x = 1";
    let (tokens, state) = haskell.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![
            (TokenKind::Pragma, "  #-}".to_string()),
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
    assert!(!state.haskell_state.pragma);

    // A line comment inside a pragma keeps the pragma open for the next line.
    let (tokens, state) = haskell.tokenize_line("{-# foo -- note", LexState::default());
    assert_eq!(
        token_texts("{-# foo -- note", &tokens),
        vec![
            (TokenKind::Pragma, "{-# foo ".to_string()),
            (TokenKind::CommentLine, "-- note".to_string()),
        ]
    );
    assert!(state.haskell_state.pragma);

    // A nested block comment inside a pragma returns to the pragma style.
    assert_eq!(
        tokens_of(&haskell, "{-# {- c -} #-}"),
        vec![
            (TokenKind::Pragma, "{-# ".to_string()),
            (TokenKind::CommentBlock, "{- c -}".to_string()),
            (TokenKind::Pragma, " #-}".to_string()),
        ]
    );
}

#[test]
fn haskell_strings_characters_and_continuations() {
    let _lock = haskell_test_lock();
    let haskell = lexer("haskell");
    for line in [r#""hello""#, r#""a\"b""#, r##""x"#"##] {
        assert_eq!(
            tokens_of(&haskell, line),
            vec![(TokenKind::String, line.to_string())],
            "{line}"
        );
    }
    let (tokens, state) = haskell.tokenize_line(r#""unclosed"#, LexState::default());
    assert_eq!(
        token_texts(r#""unclosed"#, &tokens),
        vec![(TokenKind::StringEol, r#""unclosed"#.to_string())]
    );
    assert_eq!(state, LexState::default());

    for line in ["x = 'a'", "x = '\\n'", "x = '\\''"] {
        let tokens = tokens_of(&haskell, line);
        assert_eq!(tokens.first().unwrap().0, TokenKind::Identifier, "{line}");
        assert_eq!(tokens.last().unwrap().0, TokenKind::Char, "{line}");
    }
    assert_eq!(
        tokens_of(&haskell, r#"'\''"#),
        vec![(TokenKind::Char, r#"'\''"#.to_string())]
    );
    // Template Haskell quotations and promoted constructors are enabled by
    // default (`lexer.haskell.allow.quotes`).
    assert_eq!(
        tokens_of(&haskell, "'Foo 'foo ''T"),
        vec![
            (TokenKind::Capital, "'Foo".to_string()),
            (TokenKind::Identifier, "'foo".to_string()),
            (TokenKind::Capital, "''T".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&haskell, "':~>"),
        vec![(TokenKind::Capital, "':~>".to_string())]
    );
    assert_eq!(
        tokens_of(&haskell, "'[Int]"),
        vec![
            (TokenKind::Operator, "'[".to_string()),
            (TokenKind::Capital, "Int".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );

    // A trailing backslash continues a string onto the next line.
    let line = r#""abc\"#;
    let (tokens, state) = haskell.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, r#""abc\"#.to_string())]
    );
    assert!(state.haskell_state.string_continued);
    assert_eq!(state.in_string, Some('"'));
    let line = r#"def""#;
    let (tokens, state) = haskell.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::String, r#"def""#.to_string())]
    );
    assert!(!state.haskell_state.string_continued);
    assert_eq!(state.in_string, None);
}

#[test]
fn haskell_numbers() {
    let _lock = haskell_test_lock();
    let haskell = lexer("haskell");
    for line in [
        "42", "0", "12345", "0x1F", "0Xff", "0o755", "0O10", "0b101", "0B11", "3.14", "1.0e-3",
        "1E+5", "1e3", "42##", "0xFF#",
    ] {
        assert_eq!(
            tokens_of(&haskell, line),
            vec![(TokenKind::Number, line.to_string())],
            "{line}"
        );
    }
    assert_eq!(
        tokens_of(&haskell, "1e+"),
        vec![(TokenKind::Number, "1e+".to_string())]
    );
    assert_eq!(
        tokens_of(&haskell, "0xFF###"),
        vec![
            (TokenKind::Number, "0xFF##".to_string()),
            (TokenKind::Operator, "#".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&haskell, "1.2.3"),
        vec![
            (TokenKind::Number, "1.2".to_string()),
            (TokenKind::Operator, ".".to_string()),
            (TokenKind::Number, "3".to_string()),
        ]
    );
}

#[test]
fn haskell_keywords_identifiers_and_operators() {
    let _lock = haskell_test_lock();
    let haskell = lexer("haskell");
    assert_eq!(
        tokens_of(
            &haskell,
            "as case class data default deriving do else hiding if import in infix infixl infixr instance let module newtype of proc qualified rec then type where _"
        )
        .into_iter()
        .map(|(kind, _)| kind)
        .collect::<Vec<_>>(),
        vec![TokenKind::Keyword; 27]
    );
    assert_eq!(
        tokens_of(&haskell, "x X Data.List Data.foo Data.++"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Capital, "X".to_string()),
            (TokenKind::Capital, "Data.List".to_string()),
            (TokenKind::Identifier, "Data.foo".to_string()),
            (TokenKind::Operator, "Data.++".to_string()),
        ]
    );
    // A lone `:` is the constructor operator style (CAPITAL); `::` is an
    // ordinary operator.
    assert_eq!(
        tokens_of(&haskell, ": :: :+ :::"),
        vec![
            (TokenKind::Capital, ":".to_string()),
            (TokenKind::Operator, "::".to_string()),
            (TokenKind::Capital, ":+".to_string()),
            (TokenKind::Capital, ":::".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&haskell, "f (a, b); {a} [b]"),
        vec![
            (TokenKind::Identifier, "f".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, ")".to_string()),
            (TokenKind::Operator, ";".to_string()),
            (TokenKind::Operator, "{".to_string()),
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::Operator, "}".to_string()),
            (TokenKind::Operator, "[".to_string()),
            (TokenKind::Identifier, "b".to_string()),
            (TokenKind::Operator, "]".to_string()),
        ]
    );
}

#[test]
fn haskell_module_import_and_context_styles() {
    let _lock = haskell_test_lock();
    let haskell = lexer("haskell");
    assert_eq!(
        tokens_of(&haskell, "module Main where"),
        vec![
            (TokenKind::Keyword, "module".to_string()),
            (TokenKind::ModuleName, "Main".to_string()),
            (TokenKind::Keyword, "where".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&haskell, "import Data.List"),
        vec![
            (TokenKind::Keyword, "import".to_string()),
            (TokenKind::ModuleName, "Data.List".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&haskell, "import safe Data.List"),
        vec![
            (TokenKind::Keyword, "import".to_string()),
            (TokenKind::Keyword, "safe".to_string()),
            (TokenKind::ModuleName, "Data.List".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&haskell, "type family F"),
        vec![
            (TokenKind::Keyword, "type".to_string()),
            (TokenKind::Keyword, "family".to_string()),
            (TokenKind::Capital, "F".to_string()),
        ]
    );
    // Context mode carries across lines after `module`.
    let (tokens, state) = haskell.tokenize_line("module", LexState::default());
    assert_eq!(
        token_texts("module", &tokens),
        vec![(TokenKind::Keyword, "module".to_string())]
    );
    assert_eq!(state.haskell_state.mode, HaskellKeywordMode::Module);
    let (tokens, state) = haskell.tokenize_line("Main", state);
    assert_eq!(
        token_texts("Main", &tokens),
        vec![(TokenKind::ModuleName, "Main".to_string())]
    );
    assert_eq!(state.haskell_state.mode, HaskellKeywordMode::Default);
}

#[test]
fn haskell_cpp_preprocessor_lines() {
    let _lock = haskell_test_lock();
    let haskell = lexer("haskell");
    assert_eq!(
        tokens_of(&haskell, "#define FOO 1"),
        vec![(TokenKind::HaskellPreprocessor, "#define FOO 1".to_string())]
    );
    assert_eq!(
        tokens_of(&haskell, r#"#include "x.h""#),
        vec![(
            TokenKind::HaskellPreprocessor,
            r#"#include "x.h""#.to_string()
        )]
    );
    // Only a `#` in column 0 starts a preprocessor line.
    assert_eq!(
        tokens_of(&haskell, "  #define FOO"),
        vec![
            (TokenKind::Operator, "#".to_string()),
            (TokenKind::Identifier, "define".to_string()),
            (TokenKind::Capital, "FOO".to_string()),
        ]
    );
    // A trailing backslash continues the preprocessor line.
    let line = r"#define FOO \";
    let (tokens, state) = haskell.tokenize_line(line, LexState::default());
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::HaskellPreprocessor, line.to_string())]
    );
    assert!(state.haskell_state.preprocessor_continued);
    let line = "  bar";
    let (tokens, state) = haskell.tokenize_line(line, state);
    assert_eq!(
        token_texts(line, &tokens),
        vec![(TokenKind::HaskellPreprocessor, line.to_string())]
    );
    assert!(!state.haskell_state.preprocessor_continued);
}

#[test]
fn haskell_state_resets_for_embedded_markup() {
    let _lock = haskell_test_lock();
    let mut state = LexState {
        haskell_state: HaskellLineState {
            nest_level: 2,
            pragma: true,
            mode: HaskellKeywordMode::Import1,
            string_continued: true,
            preprocessor_continued: true,
        },
        in_block_comment: true,
        comment_depth: 2,
        in_string: Some('"'),
        ..LexState::default()
    };
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
}

#[test]
fn haskell_ffi_and_reserved_operator_word_lists() {
    let _lock = haskell_test_lock();
    let mut ffi = lexer("haskell");
    ffi.keywords2.insert("ccall".to_string());
    assert_eq!(
        tokens_of(&ffi, "foreign ccall"),
        vec![
            (TokenKind::Identifier, "foreign".to_string()),
            (TokenKind::Keyword, "ccall".to_string()),
        ]
    );

    let mut reserved = lexer("haskell");
    reserved.types.insert(":+:".to_string());
    assert_eq!(
        tokens_of(&reserved, "a :+: b"),
        vec![
            (TokenKind::Identifier, "a".to_string()),
            (TokenKind::ReservedOperator, ":+:".to_string()),
            (TokenKind::Identifier, "b".to_string()),
        ]
    );
}

#[test]
fn haskell_styles_resolve() {
    let _lock = haskell_test_lock();
    let table = crate::style::StyleTable::embedded();
    let haskell = table.lexer("haskell").expect("haskell styles");
    for (kind, name, color) in [
        (TokenKind::Default, "DEFAULT", 0x000000),
        (TokenKind::Identifier, "IDENTIFIER", 0x000000),
        (TokenKind::Keyword, "KEYWORD", 0x0000FF),
        (TokenKind::Number, "NUMBER", 0x800080),
        (TokenKind::String, "STRING", 0xCA6500),
        (TokenKind::Char, "CHARACTER", 0xCA6500),
        (TokenKind::Capital, "CAPITAL", 0x000000),
        (TokenKind::ModuleName, "MODULE", 0x000000),
        (TokenKind::Operator, "OPERATOR", 0x000080),
        (TokenKind::CommentLine, "COMMENT LINE", 0x008000),
        (TokenKind::CommentBlock, "COMMENT BLOCK", 0x008000),
        (TokenKind::CommentBlock2, "COMMENT BLOCK2", 0x008000),
        (TokenKind::CommentBlock3, "COMMENT BLOCK3", 0x008000),
        // The bundled style table lacks PRAGMA/PREPROCESSOR/RESERVED OPERATOR
        // styles, so these fall back to available WordsStyle entries.
        (TokenKind::Pragma, "COMMENT BLOCK3", 0x008000),
        (TokenKind::HaskellPreprocessor, "COMMENT LINE", 0x008000),
        (TokenKind::ReservedOperator, "OPERATOR", 0x000080),
    ] {
        let resolved = haskell
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn haskell_allow_hash_option_controls_magic_hash() {
    let _lock = haskell_test_lock();
    let mut haskell = lexer("haskell");
    assert_eq!(
        tokens_of(&haskell, "x# 42##"),
        vec![
            (TokenKind::Identifier, "x#".to_string()),
            (TokenKind::Number, "42##".to_string()),
        ]
    );
    haskell.haskell_allow_hash = false;
    assert_eq!(
        tokens_of(&haskell, "x# 42##"),
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "#".to_string()),
            (TokenKind::Number, "42".to_string()),
            (TokenKind::Operator, "##".to_string()),
        ]
    );

    // Strings and character literals take at most one magic hash, and with the
    // option off the hash becomes an operator instead of being absorbed.
    let mut on = lexer("haskell");
    on.haskell_allow_hash = true;
    assert_eq!(
        tokens_of(&on, "\"x\"# 'y'#"),
        vec![
            (TokenKind::String, "\"x\"#".to_string()),
            (TokenKind::Char, "'y'#".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&haskell, "\"x\"# 'y'#"),
        vec![
            (TokenKind::String, "\"x\"".to_string()),
            (TokenKind::Operator, "#".to_string()),
            (TokenKind::Char, "'y'".to_string()),
            (TokenKind::Operator, "#".to_string()),
        ]
    );
}

#[test]
fn haskell_allow_quotes_option_controls_quotations() {
    let _lock = haskell_test_lock();
    let mut haskell = lexer("haskell");
    assert_eq!(
        tokens_of(&haskell, "'foo"),
        vec![(TokenKind::Identifier, "'foo".to_string())]
    );
    haskell.haskell_allow_quotes = false;
    assert_eq!(
        tokens_of(&haskell, "'foo"),
        vec![(TokenKind::StringEol, "'foo".to_string())]
    );
}

#[test]
fn haskell_allow_questionmark_option_controls_implicit_params() {
    let _lock = haskell_test_lock();
    let mut haskell = lexer("haskell");
    assert_eq!(
        tokens_of(&haskell, "?x"),
        vec![
            (TokenKind::Operator, "?".to_string()),
            (TokenKind::Identifier, "x".to_string()),
        ]
    );
    haskell.haskell_allow_questionmark = true;
    assert_eq!(
        tokens_of(&haskell, "?x"),
        vec![(TokenKind::Identifier, "?x".to_string())]
    );
    // An uppercase word after `?` is not an implicit parameter.
    assert_eq!(
        tokens_of(&haskell, "?X"),
        vec![
            (TokenKind::Operator, "?".to_string()),
            (TokenKind::Capital, "X".to_string()),
        ]
    );
    // A keyword after `?` stays part of the same token: upstream styles the
    // whole `?if` run as an identifier because the keyword lookup sees the
    // `?` prefix.
    assert_eq!(
        tokens_of(&haskell, "?if"),
        vec![(TokenKind::Identifier, "?if".to_string())]
    );
}

#[test]
fn haskell_import_safe_option_controls_import_safe() {
    let _lock = haskell_test_lock();
    let mut haskell = lexer("haskell");
    assert_eq!(
        tokens_of(&haskell, "import safe Data.List"),
        vec![
            (TokenKind::Keyword, "import".to_string()),
            (TokenKind::Keyword, "safe".to_string()),
            (TokenKind::ModuleName, "Data.List".to_string()),
        ]
    );
    haskell.haskell_import_safe = false;
    assert_eq!(
        tokens_of(&haskell, "import safe Data.List"),
        vec![
            (TokenKind::Keyword, "import".to_string()),
            (TokenKind::Identifier, "safe".to_string()),
            (TokenKind::Capital, "Data.List".to_string()),
        ]
    );
}

#[test]
fn haskell_cpp_option_controls_preprocessor_lines() {
    let _lock = haskell_test_lock();
    let mut haskell = lexer("haskell");
    assert_eq!(
        tokens_of(&haskell, "#define FOO 1"),
        vec![(TokenKind::HaskellPreprocessor, "#define FOO 1".to_string())]
    );
    haskell.haskell_cpp = false;
    assert_eq!(
        tokens_of(&haskell, "#define FOO 1"),
        vec![
            (TokenKind::Operator, "#".to_string()),
            (TokenKind::Identifier, "define".to_string()),
            (TokenKind::Capital, "FOO".to_string()),
            (TokenKind::Number, "1".to_string()),
        ]
    );
}

#[test]
fn haskell_option_setters_configure_new_lexers() {
    let _lock = haskell_test_lock();

    set_haskell_allow_hash(false);
    let off = lexer("haskell");
    set_haskell_allow_hash(true);
    assert!(!off.haskell_allow_hash);
    assert!(lexer("haskell").haskell_allow_hash);

    set_haskell_allow_quotes(false);
    let off = lexer("haskell");
    set_haskell_allow_quotes(true);
    assert!(!off.haskell_allow_quotes);
    assert!(lexer("haskell").haskell_allow_quotes);

    set_haskell_allow_questionmark(true);
    let on = lexer("haskell");
    set_haskell_allow_questionmark(false);
    assert!(on.haskell_allow_questionmark);
    assert!(!lexer("haskell").haskell_allow_questionmark);

    set_haskell_import_safe(false);
    let off = lexer("haskell");
    set_haskell_import_safe(true);
    assert!(!off.haskell_import_safe);
    assert!(lexer("haskell").haskell_import_safe);

    set_haskell_cpp(false);
    let off = lexer("haskell");
    set_haskell_cpp(true);
    assert!(!off.haskell_cpp);
    assert!(lexer("haskell").haskell_cpp);
}
