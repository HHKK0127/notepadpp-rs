use super::*;

#[test]
fn plain_text_has_no_lexer() {
    assert!(Lexer::for_language(Language::plain()).is_none());
}

#[test]
fn text_blocks_and_raw_strings() {
    // Java text block `"""…"""` (state carries across lines).
    let java = lexer("java");
    let (tokens, state) = java.tokenize_line("String s = \"\"\"line1", LexState::default());
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::String),
        "{tokens:?}"
    );
    assert_eq!(state.in_string, Some('"'));
    assert!(state.in_triple);

    // C++ raw string literal `R"(…)"`.
    let cpp = lexer("cpp");
    let kinds = tokens_of(&cpp, "auto s = R\"(a\\b)\";");
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::String && s.starts_with("R\"(")),
        "{kinds:?}"
    );
}

#[test]
fn template_literals() {
    let js = lexer("javascript");
    let kinds = tokens_of(&js, "const s = `hi ${name}!`;");
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::TemplateString && s.starts_with('`')),
        "{kinds:?}"
    );
    // Multi-line template literals keep the string state, including a
    // closing backtick at column 0.
    let (_, state) = js.tokenize_line("let t = `line1", LexState::default());
    assert_eq!(state.in_string, Some('`'));
    let (tokens, state) = js.tokenize_line("line2`", state);
    assert_eq!(tokens[0].kind, TokenKind::TemplateString);
    assert_eq!(state.in_string, None);
    let (_, state) = js.tokenize_line("const x = `a", LexState::default());
    assert_eq!(state.in_string, Some('`'));
    let (tokens, state) = js.tokenize_line("`;", state);
    assert_eq!(tokens[0].kind, TokenKind::TemplateString);
    assert_eq!((tokens[0].start, tokens[0].end), (0, 1));
    assert_eq!(state.in_string, None);

    // Shell command substitution uses backticks and the BACKTICKS style.
    let sh = lexer("bash");
    let kinds = tokens_of(&sh, "echo `date`");
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Backtick && s == "`date`"),
        "{kinds:?}"
    );
    // Ruby backticks use RUBY BACKTICKS; Perl backticks stay strings and
    // neither is a JS template literal.
    let ruby = lexer("ruby");
    let kinds = tokens_of(&ruby, "x = `echo hi`");
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Backtick && s == "`echo hi`"),
        "ruby: {kinds:?}"
    );
    let perl = lexer("perl");
    let kinds = tokens_of(&perl, "x = `echo hi`");
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::String && s == "`echo hi`"),
        "perl: {kinds:?}"
    );
}

#[test]
fn csharp_raw_string() {
    let lexer = lexer("cs");
    let (tokens, state) = lexer.tokenize_line("var s = \"\"\"line1", LexState::default());
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::String),
        "{tokens:?}"
    );
    assert!(state.in_triple);
}

#[test]
fn csharp_verbatim_and_interpolated_strings() {
    let lexer = lexer("cs");
    let kinds = tokens_of(&lexer, "var p = @\"C:\\dir\\file\";");
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::String && s.starts_with("@\"")),
        "{kinds:?}"
    );
    // `""` is an escaped quote inside a verbatim string.
    let kinds = tokens_of(&lexer, "var q = @\"a\"\"b\";");
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::String && s == "@\"a\"\"b\""),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "var r = $\"{x}\";");
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::String && s.starts_with("$\"")),
        "{kinds:?}"
    );
}

#[test]
fn python_string_prefixes() {
    let lexer = lexer("python");
    let kinds = tokens_of(&lexer, r#"x = f"{a} text" + r'\d' + b"bytes""#);
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::FStringDouble && s.starts_with("f\"")),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Char && s.starts_with("r'")),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::String && s.starts_with("b\"")),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "x = f'''triple''' + '''single'''");
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::FTripleSingle && s.starts_with("f'''")),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::TripleSingle && s.starts_with("'''")),
        "{kinds:?}"
    );
    let kinds = tokens_of(
        &lexer,
        "x = F'hi' + RB'raw' + u\"text\" + rf\"\"\"doc\"\"\" + Fr'''more'''",
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::FStringSingle && s.starts_with("F'")),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Char && s.starts_with("RB'")),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::String && s.starts_with("u\"")),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::FTripleDouble && s.starts_with("rf\"\"\"")),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::FTripleSingle && s.starts_with("Fr'''")),
        "{kinds:?}"
    );
}

#[test]
fn python_def_class_decorator_styles() {
    let lexer = lexer("python");
    let kinds = tokens_of(&lexer, "@app.route(\"/\")");
    assert!(
        kinds.contains(&(TokenKind::Decorator, "@app.route".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::String, "\"/\"".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "class Widget(Base):");
    assert!(
        kinds.contains(&(TokenKind::Keyword, "class".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::ClassName, "Widget".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "def build(x):");
    assert!(
        kinds.contains(&(TokenKind::DefName, "build".into())),
        "{kinds:?}"
    );
    // Builtin / soft-keyword names are still class/def names.
    for (line, name) in [
        ("def format(self):", "format"),
        ("def print(self):", "print"),
        ("def match(self):", "match"),
    ] {
        let kinds = tokens_of(&lexer, line);
        assert!(
            kinds.contains(&(TokenKind::DefName, name.into())),
            "{line}: {kinds:?}"
        );
    }
    let kinds = tokens_of(&lexer, "class Exception(Exception): x = 1");
    let class_names: Vec<&str> = kinds
        .iter()
        .filter(|(k, _)| *k == TokenKind::ClassName)
        .map(|(_, s)| s.as_str())
        .collect();
    assert_eq!(class_names, vec!["Exception"], "{kinds:?}");
    assert!(
        !kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::ClassName && s == "x"),
        "{kinds:?}"
    );
    // Invalid/incomplete `def` must not leak a pending name to later
    // identifiers.
    let kinds = tokens_of(&lexer, "def (x):");
    assert!(
        !kinds.iter().any(|(k, _)| *k == TokenKind::DefName),
        "{kinds:?}"
    );
    // Backslash line continuation carries the pending name.
    let (_, state) = lexer.tokenize_line("def \\", LexState::default());
    assert_eq!(state.python_pending_name, Some(TokenKind::DefName));
    let (tokens, _) = lexer.tokenize_line("  foo():", state);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::DefName),
        "{tokens:?}"
    );

    // `@` inside an expression remains an operator.
    let kinds = tokens_of(&lexer, "value = a @ b");
    assert!(
        kinds.contains(&(TokenKind::Operator, "@".into())),
        "{kinds:?}"
    );
    // Continued expression lines and invalid dotted decorators are not
    // Decorator tokens.
    let (_, state) = lexer.tokenize_line("result = (a", LexState::default());
    assert_eq!(state.python_paren_depth, 1);
    let (tokens, state) = lexer.tokenize_line("  @b)", state);
    assert_eq!(state.python_paren_depth, 0);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::Operator),
        "{tokens:?}"
    );
    assert!(
        !tokens.iter().any(|t| t.kind == TokenKind::Decorator),
        "{tokens:?}"
    );
    let (_, state) = lexer.tokenize_line("x = a \\", LexState::default());
    assert!(state.python_backslash_continuation);
    let (tokens, _) = lexer.tokenize_line("  @b", state);
    assert!(
        !tokens.iter().any(|t| t.kind == TokenKind::Decorator),
        "{tokens:?}"
    );
    assert!(
        !tokens_of(&lexer, "@foo.")
            .iter()
            .any(|(k, _)| *k == TokenKind::Decorator),
        "@foo. must not be a decorator"
    );
    assert!(
        !tokens_of(&lexer, "@foo..bar")
            .iter()
            .any(|(k, _)| *k == TokenKind::Decorator),
        "@foo..bar must not be a decorator"
    );
    let kinds = tokens_of(&lexer, "# @foo");
    assert!(
        !kinds.iter().any(|(k, _)| *k == TokenKind::Decorator),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "\"@foo\"");
    assert!(
        !kinds.iter().any(|(k, _)| *k == TokenKind::Decorator),
        "{kinds:?}"
    );

    // PEP 614 arbitrary decorator expressions.
    let kinds = tokens_of(&lexer, "@foo[0]");
    assert!(
        kinds.contains(&(TokenKind::Decorator, "@foo".into())),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Number && s == "0"),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "@buttons[0].clicked.connect");
    assert!(
        kinds.contains(&(TokenKind::Decorator, "@buttons".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "@factory().attr");
    assert!(
        kinds.contains(&(TokenKind::Decorator, "@factory".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "@(a + b)");
    assert!(
        kinds.contains(&(TokenKind::Decorator, "@".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Operator, "(".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "@ [f][0]");
    assert!(
        kinds.contains(&(TokenKind::Decorator, "@".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "@lambda x: x");
    assert!(
        kinds.contains(&(TokenKind::Decorator, "@lambda".into())),
        "{kinds:?}"
    );
    // Invalid trailing dots still stay operators.
    let kinds = tokens_of(&lexer, "@foo.");
    assert!(
        kinds.contains(&(TokenKind::Operator, "@".into())),
        "{kinds:?}"
    );
    // Other valid expression forms still mark the leading `@`.
    for line in ["@...", "@0", "@-x", "@'x'"] {
        let kinds = tokens_of(&lexer, line);
        assert!(
            kinds.contains(&(TokenKind::Decorator, "@".into())),
            "{line}: {kinds:?}"
        );
    }
}

#[test]
fn c_include_header_is_preprocessor() {
    let lexer = lexer("cpp");
    let kinds = tokens_of(&lexer, "#include <stdio.h>");
    assert_eq!(kinds[0], (TokenKind::Preprocessor, "#include".to_string()));
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Preprocessor && s == "<stdio.h>"),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "#include \"local.h\"");
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Preprocessor && s == "\"local.h\""),
        "{kinds:?}"
    );
}

#[test]
fn javascript_regex_literals() {
    let lexer = lexer("javascript");
    // A regex literal after `=` (a character class may contain `/`).
    let kinds = tokens_of(&lexer, "const re = /ab[/]c/gi;");
    assert!(
        kinds.contains(&(TokenKind::Regex, "/ab[/]c/gi".to_string())),
        "{kinds:?}"
    );
    // Division after a value is not a regex.
    let kinds = tokens_of(&lexer, "let x = a / b / c;");
    assert!(
        !kinds.iter().any(|(k, _)| *k == TokenKind::Regex),
        "{kinds:?}"
    );
    // A regex after `return` (keyword, not a value).
    let kinds = tokens_of(&lexer, "return /x/.test(s);");
    assert!(
        kinds.contains(&(TokenKind::Regex, "/x/".to_string())),
        "{kinds:?}"
    );
}

#[test]
fn doc_comments() {
    // Rust distinguishes line and block documentation comments (`LexRust`):
    // `///`/`//!` → CommentLineDoc, `/**`/`/*!` → CommentDoc.
    let l = lexer("rust");
    let kinds = tokens_of(&l, "/// foo");
    assert!(
        kinds.iter().any(|(k, _)| *k == TokenKind::CommentLineDoc),
        "{kinds:?}"
    );
    let kinds = tokens_of(&l, "/** foo */");
    assert!(
        kinds.iter().any(|(k, _)| *k == TokenKind::CommentDoc),
        "{kinds:?}"
    );
    // Python/Ruby `##` → CommentDoc
    let l2 = lexer("python");
    let kinds = tokens_of(&l2, "## bar");
    assert!(
        kinds.iter().any(|(k, _)| *k == TokenKind::CommentDoc),
        "{kinds:?}"
    );
    // C `/** */` → CommentDoc
    let l3 = lexer("cpp");
    let kinds = tokens_of(&l3, "/** doc */");
    assert!(
        kinds.iter().any(|(k, _)| *k == TokenKind::CommentDoc),
        "{kinds:?}"
    );
    // Regular `#` is still CommentLine.
    let kinds2 = tokens_of(&l2, "# not doc");
    assert!(
        kinds2.iter().any(|(k, _)| *k == TokenKind::CommentLine),
        "{kinds:?}"
    );
}

#[test]
fn shebang_line_as_comment() {
    let l = lexer("python");
    let kinds = tokens_of(&l, "#!/usr/bin/env python3");
    assert!(
        kinds.iter().any(|(k, _)| *k == TokenKind::CommentLine),
        "{kinds:?}"
    );
    let l2 = lexer("bash");
    let kinds = tokens_of(&l2, "#!/bin/bash");
    assert!(
        kinds.iter().any(|(k, _)| *k == TokenKind::CommentLine),
        "{kinds:?}"
    );
}

#[test]
fn number_digit_separators_and_udl() {
    let l = lexer("cpp");
    // C++14 digit separator
    let kinds = tokens_of(&l, "auto x = 1\'000\'000;");
    assert!(
        kinds.contains(&(TokenKind::Number, "1\'000\'000".to_string())),
        "{kinds:?}"
    );
    // UDL suffix on integer
    let kinds = tokens_of(&l, "auto y = 42_km;");
    assert!(
        kinds.contains(&(TokenKind::Number, "42_km".to_string())),
        "{kinds:?}"
    );
    // UDL suffix on string
    let kinds = tokens_of(&l, "auto s = \"hello\"_s;");
    assert!(
        kinds.contains(&(TokenKind::String, "\"hello\"_s".to_string())),
        "{kinds:?}"
    );
}

#[test]
fn d_token_strings() {
    let lexer = lexer("d");
    let kinds = tokens_of(&lexer, r#"auto s = q"(foo)";"#);
    assert!(
        kinds.contains(&(TokenKind::String, "q\"(foo)\"".to_string())),
        "{kinds:?}"
    );
    // Bracket delimiters nest.
    let kinds = tokens_of(&lexer, r#"auto t = q"[a[b]c]";"#);
    assert!(
        kinds.contains(&(TokenKind::String, "q\"[a[b]c]\"".to_string())),
        "{kinds:?}"
    );
    // A non-bracket delimiter closes at the next occurrence.
    let kinds = tokens_of(&lexer, r#"auto u = q"/foo/";"#);
    assert!(
        kinds.contains(&(TokenKind::String, "q\"/foo/\"".to_string())),
        "{kinds:?}"
    );
}

#[test]
fn ruby_embedded_doc_comments() {
    let lexer = lexer("ruby");
    let (tokens, state) = lexer.tokenize_line("=begin", LexState::default());
    assert_eq!(tokens[0].kind, TokenKind::Comment);
    assert!(state.in_doc_comment);
    let (tokens, state) = lexer.tokenize_line("puts 1", state);
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::Comment);
    assert!(state.in_doc_comment);
    let (tokens, state) = lexer.tokenize_line("=end", state);
    assert_eq!(tokens[0].kind, TokenKind::Comment);
    assert!(!state.in_doc_comment);
    // Code after `=end` is highlighted again.
    let (tokens, _) = lexer.tokenize_line("puts 2", state);
    assert!(!tokens.iter().all(|t| t.kind == TokenKind::Comment));
    // A word starting with `=begin` is not a block opener.
    let (_, state) = lexer.tokenize_line("=beginning", LexState::default());
    assert!(!state.in_doc_comment);
}

#[test]
fn haskell_nested_block_comments() {
    let lexer = lexer("haskell");
    let kinds = tokens_of(&lexer, "x = 1 {- a {- b -} c -} y");
    assert_eq!(
        kinds,
        vec![
            (TokenKind::Identifier, "x".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::CommentBlock, "{- a ".to_string()),
            (TokenKind::CommentBlock2, "{- b -}".to_string()),
            (TokenKind::CommentBlock, " c -}".to_string()),
            (TokenKind::Identifier, "y".to_string()),
        ]
    );
    // Nesting depth carries across lines.
    let (_, state) = lexer.tokenize_line("{- a {- b", LexState::default());
    assert!(state.in_block_comment);
    assert_eq!(state.comment_depth, 2);
    let (tokens, state) = lexer.tokenize_line("c -}", state);
    assert_eq!(tokens[0].kind, TokenKind::CommentBlock2);
    assert!(state.in_block_comment);
    assert_eq!(state.comment_depth, 1);
    let (tokens, state) = lexer.tokenize_line("d -}", state);
    assert_eq!(tokens[0].kind, TokenKind::CommentBlock);
    assert!(!state.in_block_comment);
    assert_eq!(state.comment_depth, 0);
}

#[test]
fn d_nested_block_comments() {
    let lexer = lexer("d");
    let kinds = tokens_of(&lexer, "int x; /+ a /+ b +/ c +/ int y;");
    assert!(
        kinds.contains(&(TokenKind::Comment, "/+ a /+ b +/ c +/".to_string())),
        "{kinds:?}"
    );
    // C-style `/* */` comments still close at the first `*/`.
    let kinds = tokens_of(&lexer, "/* a /* b */ int y;");
    assert!(
        kinds.contains(&(TokenKind::Comment, "/* a /* b */".to_string())),
        "{kinds:?}"
    );
}

#[test]
fn gdscript_and_nim_multiline_strings() {
    for name in ["gdscript", "nim"] {
        let lexer = lexer(name);
        let (_, state) = lexer.tokenize_line("var s = \"\"\"line1", LexState::default());
        assert!(state.in_triple, "{name}: triple string should carry over");
    }
}

#[test]
fn d_backtick_and_raku_quote_literals() {
    let d = lexer("d");
    let kinds = tokens_of(&d, "auto s = `raw \\n string`;");
    assert!(
        kinds.contains(&(TokenKind::String, "`raw \\n string`".to_string())),
        "{kinds:?}"
    );
    let raku = lexer("raku");
    let kinds = tokens_of(&raku, "my $x = q{hi};");
    assert!(
        kinds.contains(&(TokenKind::String, "q{hi}".to_string())),
        "{kinds:?}"
    );
}

#[test]
fn swift_multiline_and_raw_strings() {
    let lexer = lexer("swift");
    // A `"""` multi-line string carries over.
    let (_, state) = lexer.tokenize_line("let s = \"\"\"line1", LexState::default());
    assert!(state.in_triple);
    // A raw string may embed quotes: `#"a"b"#`.
    let kinds = tokens_of(&lexer, "let r = #\"a\"b\"#");
    assert!(
        kinds.contains(&(TokenKind::String, "#\"a\"b\"#".to_string())),
        "{kinds:?}"
    );
    // A multi-line raw string carries over.
    let (_, state) = lexer.tokenize_line("let t = #\"\"\"line1", LexState::default());
    assert_eq!(state.raw_hashes, Some(1));
    assert!(state.raw_triple);
    let (tokens, state) = lexer.tokenize_line("line2\"\"\"#", state);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::String),
        "{tokens:?}"
    );
    assert_eq!(state.raw_hashes, None);
}

#[test]
fn rust_raw_strings() {
    let lexer = lexer("rust");
    let kinds = tokens_of(&lexer, "let s = r\"\\d+\";");
    assert!(
        kinds.contains(&(TokenKind::RustRawString, "r\"\\d+\"".to_string())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "let s = r#\"a\"b\"#;");
    assert!(
        kinds.contains(&(TokenKind::RustRawString, "r#\"a\"b\"#".to_string())),
        "{kinds:?}"
    );
    // A raw string may span lines; the open hash count is carried in the
    // dedicated Rust string state.
    let (_, state) = lexer.tokenize_line("let s = r#\"line1", LexState::default());
    assert_eq!(
        state.rust_string,
        Some(RustStringState::Raw {
            hashes: 1,
            kind: RustStringType::RawString
        })
    );
    let (tokens, state) = lexer.tokenize_line("line2\"#;", state);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::RustRawString),
        "{tokens:?}"
    );
    assert_eq!(state.rust_string, None);
}

#[test]
fn go_backtick_raw_string() {
    let lexer = lexer("go");
    let kinds = tokens_of(&lexer, "s := `raw \\n string`");
    assert!(
        kinds.contains(&(TokenKind::String, "`raw \\n string`".to_string())),
        "{kinds:?}"
    );
}

#[test]
fn csharp_raw_interpolated_string() {
    let lexer = lexer("cs");
    let kinds = tokens_of(&lexer, "var s = $\"\"\"hello\"\"\";");
    assert!(
        kinds.contains(&(TokenKind::String, "$\"\"\"hello\"\"\"".to_string())),
        "{kinds:?}"
    );
    // A raw string may span lines.
    let (tokens, state) = lexer.tokenize_line("var t = $\"\"\"line1", LexState::default());
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::String),
        "{tokens:?}"
    );
    assert!(state.in_triple);
    let (tokens, state) = lexer.tokenize_line("line2\"\"\";", state);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::String),
        "{tokens:?}"
    );
    assert!(!state.in_triple);
}

#[test]
fn csharp_verbatim_multiline() {
    let lexer = lexer("cs");
    let (_, state) = lexer.tokenize_line("var s = @\"line1", LexState::default());
    assert!(state.in_verbatim, "verbatim string should carry over");
    let (tokens, state) = lexer.tokenize_line("line2\";", state);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::String),
        "{tokens:?}"
    );
    assert!(!state.in_verbatim, "closing quote ends the string");
}

#[test]
fn rust_lifetimes_are_not_strings() {
    let lexer = lexer("rust");
    let kinds = tokens_of(&lexer, "fn f<'a>(x: &'a str) {}");
    assert!(
        kinds.contains(&(TokenKind::Lifetime, "'a".to_string())),
        "{kinds:?}"
    );
    assert!(
        !kinds
            .iter()
            .any(|(k, _)| *k == TokenKind::String || *k == TokenKind::Char),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "fn f<'static>(x: &'static str) {}");
    assert!(
        kinds.contains(&(TokenKind::Lifetime, "'static".to_string())),
        "{kinds:?}"
    );
    // A real character literal is still a `Char`.
    let kinds = tokens_of(&lexer, "let c = 'x';");
    assert!(
        kinds.contains(&(TokenKind::Char, "'x'".to_string())),
        "{kinds:?}"
    );
}

#[test]
fn rust_macros_are_classified() {
    let lexer = lexer("rust");
    let kinds = tokens_of(&lexer, "println!(\"{}\", x);");
    assert!(
        kinds.contains(&(TokenKind::Macro, "println!".to_string())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "let v = vec![1, 2, 3];");
    assert!(
        kinds.contains(&(TokenKind::Macro, "vec!".to_string())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "macro_rules! m { () => {} }");
    assert!(
        kinds.contains(&(TokenKind::Macro, "macro_rules!".to_string())),
        "{kinds:?}"
    );
    // `!=` and a unary `!` are operators, not macros.
    let kinds = tokens_of(&lexer, "if a != b && !flag { x!(); }");
    assert!(
        !kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Macro && (s == "!" || s.contains("!="))),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Operator && s == "!="),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Operator && s == "!"),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Macro, "x!".to_string())),
        "{kinds:?}"
    );

    // `'_` is a lifetime, `'\n'` is a character literal.
    let kinds = tokens_of(&lexer, r"fn f<'a, '_>(x: &'a str) { let c = '\n'; }");
    assert!(
        kinds.contains(&(TokenKind::Lifetime, "'_".to_string())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Char, "'\\n'".to_string())),
        "{kinds:?}"
    );
    // Strings/comments containing `!` are not macros.
    let kinds = tokens_of(&lexer, "let s = \"x!\"; // y!");
    assert!(
        !kinds.iter().any(|(kind, _)| *kind == TokenKind::Macro),
        "{kinds:?}"
    );

    // Raw identifiers are one identifier (not a `#` preprocessor token).
    let kinds = tokens_of(&lexer, "let r#match = 1;");
    assert!(
        !kinds
            .iter()
            .any(|(kind, _)| kind == &TokenKind::Preprocessor),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "r#foo!();");
    assert!(
        !kinds
            .iter()
            .any(|(kind, _)| matches!(kind, TokenKind::Preprocessor | TokenKind::Macro)),
        "{kinds:?}"
    );
}

#[test]
fn ruby_percent_literals() {
    let lexer = lexer("ruby");
    let kinds = tokens_of(&lexer, "w = %w[a b c]");
    assert!(
        kinds.contains(&(TokenKind::String, "%w[a b c]".to_string())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "re = %r{ab}");
    assert!(
        kinds.contains(&(TokenKind::Regex, "%r{ab}".to_string())),
        "{kinds:?}"
    );
}

#[test]
fn ruby_perl_regex_literals() {
    let ruby = lexer("ruby");
    let kinds = tokens_of(&ruby, "re = /ab[/]c/i");
    assert!(
        kinds.contains(&(TokenKind::Regex, "/ab[/]c/i".to_string())),
        "{kinds:?}"
    );
    let perl = lexer("perl");
    let kinds = tokens_of(&perl, "my $re = /foo\\d+/;");
    assert!(
        kinds.contains(&(TokenKind::Regex, "/foo\\d+/".to_string())),
        "{kinds:?}"
    );
}

#[test]
fn number_literals() {
    let lexer = lexer("cpp");
    let kinds = tokens_of(&lexer, "x = 0xFF + 0b1010 + 1.5e-3f + 42u64 + 1_000;");
    let nums: Vec<String> = kinds
        .iter()
        .filter(|(k, _)| *k == TokenKind::Number)
        .map(|(_, s)| s.clone())
        .collect();
    for want in ["0xFF", "0b1010", "1.5e-3f", "42u64", "1_000"] {
        assert!(nums.contains(&want.to_string()), "{want} not in {nums:?}");
    }
}

#[test]
fn lexer_exposes_words_for_autocomplete() {
    let lexer = lexer("cpp");
    let words: Vec<&str> = lexer.words().collect();
    assert!(words.contains(&"int"));
    assert!(words.contains(&"return"));
}

#[test]
fn secondary_keyword_class_gets_distinct_kind() {
    // Python `instre2` lists builtin exception names.
    let lexer = lexer("python");
    let (tokens, _) = lexer.tokenize_line("ArithmeticError", LexState::default());
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::Keyword2),
        "instre2 word should map to Keyword2: {tokens:?}"
    );
    // `instre1` keywords stay Keyword.
    let (tokens, _) = lexer.tokenize_line("return", LexState::default());
    assert!(tokens.iter().any(|t| t.kind == TokenKind::Keyword));
}

#[test]
fn type_classes_map_to_distinct_kinds() {
    // asm uses type1 (registers), type2 (directives), type3 (operands).
    let lexer = lexer("asm");
    let (tokens, _) = lexer.tokenize_line("mov", LexState::default());
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::Keyword),
        "{tokens:?}"
    );
}

#[test]
fn keyword_classes_resolve_to_language_styles() {
    use crate::style::StyleTable;
    let table = StyleTable::embedded();
    let rust = table.lexer("rust").expect("rust styles");
    for (kind, name) in [
        (TokenKind::Keyword, "KEYWORDS 1"),
        (TokenKind::Keyword2, "KEYWORDS 2"),
        (TokenKind::Type, "KEYWORDS 3"),
        (TokenKind::Type2, "KEYWORDS 4"),
        (TokenKind::Type3, "KEYWORDS 5"),
        (TokenKind::Type4, "KEYWORDS 6"),
        (TokenKind::Type5, "KEYWORDS 7"),
        (TokenKind::Lifetime, "LIFETIME"),
        (TokenKind::Macro, "MACRO"),
    ] {
        assert_eq!(
            rust.style_for_kind(kind).map(|s| s.name.as_str()),
            Some(name),
            "{kind:?}"
        );
    }
    let rust_lexer = lexer("rust");
    let kinds = tokens_of(&rust_lexer, "fn main() { let x: i32 = 1; }");
    assert!(
        kinds.contains(&(TokenKind::Keyword, "fn".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Keyword2, "i32".into())),
        "{kinds:?}"
    );

    let go_lang = crate::language::Language::from_name("go");
    assert_eq!(go_lang.lexer(), "go");
    let go = table.lexer(go_lang.lexer()).expect("go styles");
    assert_eq!(
        go.style_for_kind(TokenKind::Keyword2)
            .map(|s| s.name.as_str()),
        Some("PREDECLARED IDENTIFIERS")
    );
    assert_eq!(
        go.style_for_kind(TokenKind::Type).map(|s| s.name.as_str()),
        Some("TYPE WORD")
    );
    let go_lexer = Lexer::for_language(go_lang).expect("go lexer");
    let kinds = tokens_of(&go_lexer, "append");
    assert!(
        kinds.contains(&(TokenKind::Keyword2, "append".into())),
        "{kinds:?}"
    );

    let lua = table.lexer("lua").expect("lua styles");
    for (kind, name) in [
        (TokenKind::Keyword, "INSTRUCTION WORD"),
        (TokenKind::Keyword2, "FUNC1"),
        (TokenKind::Type, "FUNC2"),
        (TokenKind::Type2, "FUNC3"),
        (TokenKind::Type3, "USER KEYWORDS 1"),
        (TokenKind::Type4, "USER KEYWORDS 2"),
        (TokenKind::Type5, "USER KEYWORDS 3"),
        (TokenKind::Type6, "USER KEYWORDS 4"),
        (TokenKind::Substyle(1), "USER KEYWORDS 5"),
    ] {
        assert_eq!(
            lua.style_for_kind(kind).map(|s| s.name.as_str()),
            Some(name),
            "{kind:?}"
        );
    }

    let sql = table.lexer("sql").expect("sql styles");
    assert_eq!(
        sql.style_for_kind(TokenKind::Keyword)
            .map(|s| s.name.as_str()),
        Some("KEYWORD")
    );
    assert_eq!(
        sql.style_for_kind(TokenKind::Keyword2)
            .map(|s| s.name.as_str()),
        Some("USER1")
    );
    assert_eq!(
        sql.style_for_kind(TokenKind::Type3)
            .map(|s| s.name.as_str()),
        Some("KEYWORD2")
    );

    let ruby = table.lexer("ruby").expect("ruby styles");
    assert_eq!(
        ruby.style_for_kind(TokenKind::Keyword)
            .map(|s| s.name.as_str()),
        Some("INSTRUCTION")
    );
    let python = table.lexer("python").expect("python styles");
    assert_eq!(
        python
            .style_for_kind(TokenKind::Keyword2)
            .map(|s| s.name.as_str()),
        Some("BUILTINS")
    );
    let json = table.lexer("json").expect("json styles");
    assert_eq!(
        json.style_for_kind(TokenKind::Keyword2)
            .map(|s| s.name.as_str()),
        Some("LD KEYWORD")
    );
}

#[test]
fn other_language_strings_do_not_split_escapes() {
    let cpp = lexer("cpp");
    let kinds = tokens_of(&cpp, r#"const char* s = "a\"b\nc";"#);
    assert!(
        kinds.contains(&(TokenKind::String, r#""a\"b\nc""#.to_string())),
        "{kinds:?}"
    );
    assert!(
        !kinds.iter().any(|(kind, _)| matches!(
            kind,
            TokenKind::EscapeSequence
                | TokenKind::PropertyName
                | TokenKind::CompactIri
                | TokenKind::Uri
                | TokenKind::StringEol
                | TokenKind::Error
        )),
        "{kinds:?}"
    );

    let js = lexer("javascript.js");
    let kinds = tokens_of(&js, r#"let o = {"k": "v"};"#);
    assert!(
        !kinds.iter().any(|(kind, _)| matches!(
            kind,
            TokenKind::EscapeSequence
                | TokenKind::PropertyName
                | TokenKind::CompactIri
                | TokenKind::Uri
        )),
        "{kinds:?}"
    );
}

#[test]
fn cpp_keywords_comments_and_strings() {
    let lexer = lexer("cpp");
    let kinds = tokens_of(&lexer, "int x = 42; // hi");
    assert!(kinds.contains(&(TokenKind::Type, "int".into())));
    assert!(kinds.contains(&(TokenKind::Number, "42".into())));
    assert!(kinds.contains(&(TokenKind::CommentLine, "// hi".into())));
    let kinds = tokens_of(&lexer, "#include <stdio.h>");
    assert_eq!(kinds[0], (TokenKind::Preprocessor, "#include".into()));
    let kinds = tokens_of(&lexer, r#"const char* s = "hi";"#);
    assert!(kinds.contains(&(TokenKind::Type, "const".into())));
    assert!(kinds.contains(&(TokenKind::String, "\"hi\"".into())));
}

#[test]
fn cpp_block_comment_spans_lines() {
    let lexer = lexer("cpp");
    let (tokens, state) = lexer.tokenize_line("code /* start", LexState::default());
    assert_eq!(tokens.last().unwrap().kind, TokenKind::Comment);
    assert!(state.in_block_comment);
    let (tokens, state) = lexer.tokenize_line("still comment", state);
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::Comment);
    assert!(state.in_block_comment);
    let (tokens, state) = lexer.tokenize_line("end */ code", state);
    assert_eq!(tokens[0].kind, TokenKind::Comment);
    assert!(!state.in_block_comment);
}

#[test]
fn python_triple_quoted_string() {
    let lexer = lexer("python");
    let (tokens, state) = lexer.tokenize_line("s = \"\"\"hello", LexState::default());
    assert_eq!(tokens.last().unwrap().kind, TokenKind::TripleDouble);
    assert_eq!(state.in_string, Some('"'));
    assert!(state.in_triple);
    assert!(!state.in_f_string);
    let (tokens, state) = lexer.tokenize_line("world\"\"\"", state);
    assert_eq!(tokens[0].kind, TokenKind::TripleDouble);
    assert_eq!(state.in_string, None);
    // Closing triple quote at column 0.
    let (_, state) = lexer.tokenize_line("s = \"\"\"hello", LexState::default());
    let (tokens, state) = lexer.tokenize_line("\"\"\" + \"x\"", state);
    assert_eq!(tokens[0].kind, TokenKind::TripleDouble);
    assert_eq!((tokens[0].start, tokens[0].end), (0, 3));
    assert_eq!(state.in_string, None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::String && t.end - t.start == 3),
        "{tokens:?}"
    );

    let (tokens, state) = lexer.tokenize_line("s = f\"\"\"hello", LexState::default());
    assert_eq!(tokens.last().unwrap().kind, TokenKind::FTripleDouble);
    assert!(state.in_f_string);
    let (tokens, state) = lexer.tokenize_line("world\"\"\"", state);
    assert_eq!(tokens[0].kind, TokenKind::FTripleDouble);
    assert_eq!(state.in_string, None);
    assert!(!state.in_f_string);
    // Closing f-string triple quote at column 0.
    let (_, state) = lexer.tokenize_line("s = f\"\"\"hello", LexState::default());
    let (tokens, state) = lexer.tokenize_line("\"\"\" + \"x\"", state);
    assert_eq!(tokens[0].kind, TokenKind::FTripleDouble);
    assert_eq!((tokens[0].start, tokens[0].end), (0, 3));
    assert_eq!(state.in_string, None);
    assert!(!state.in_f_string);

    // Closing a normal string at column 0 works, including a leading
    // backslash escape on the continuation line.
    let (_, state) = lexer.tokenize_line("s = \"abc\\", LexState::default());
    assert_eq!(state.in_string, Some('"'));
    let (tokens, state) = lexer.tokenize_line("\" + 1", state);
    assert_eq!(tokens[0].kind, TokenKind::String);
    assert_eq!((tokens[0].start, tokens[0].end), (0, 1));
    assert_eq!(state.in_string, None);
    let (_, state) = lexer.tokenize_line("s = \"abc", LexState::default());
    let (tokens, state) = lexer.tokenize_line("\\\"still\"", state);
    assert_eq!(tokens[0].kind, TokenKind::String);
    assert_eq!(state.in_string, None);
}

#[test]
fn hash_language_line_comment() {
    let lexer = lexer("bash");
    let kinds = tokens_of(&lexer, "echo hi # comment");
    assert!(kinds.contains(&(TokenKind::CommentLine, "# comment".into())));
}

#[test]
fn r_raw_strings_infix_and_special_identifiers() {
    let r = lexer("r");
    let kinds = tokens_of(&r, r#"s <- r"(a ) b)""#);
    assert!(
        kinds.contains(&(TokenKind::RawStringDouble, r#"r"(a ) b)""#.into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&r, r#"t <- R'--[a ) -]--'"#);
    assert!(
        kinds.contains(&(TokenKind::RawStringSingle, r#"R'--[a ) -]--'"#.into())),
        "{kinds:?}"
    );
    let first = r#"s <- r"{line1"#;
    let (tokens, state) = r.tokenize_line(first, LexState::default());
    let texts = token_texts(first, &tokens);
    assert!(
        texts.contains(&(TokenKind::RawStringDouble, r#"r"{line1"#.into())),
        "{texts:?}"
    );
    assert!(state.r_raw.is_some());
    let second = "line2}\"";
    let (tokens, state) = r.tokenize_line(second, state);
    let texts = token_texts(second, &tokens);
    assert!(
        texts.contains(&(TokenKind::RawStringDouble, "line2}\"".into())),
        "{texts:?}"
    );
    assert!(state.r_raw.is_none());

    let kinds = tokens_of(&r, "x %in% y %>% f()");
    assert!(
        kinds.contains(&(TokenKind::Infix, "%in%".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Infix, "%>%".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&r, "x %unclosed");
    assert!(
        kinds.contains(&(TokenKind::InfixEol, "%unclosed".into())),
        "{kinds:?}"
    );

    let kinds = tokens_of(&r, "function( ... ) ..1 `my var`");
    assert!(
        kinds.contains(&(TokenKind::Keyword, "...".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Keyword, "..1".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Backtick, "`my var`".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&r, ".5 + 0x1F");
    assert!(
        kinds.contains(&(TokenKind::Number, ".5".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Number, "0x1F".into())),
        "{kinds:?}"
    );

    let kinds = tokens_of(&r, "abbreviate + aareg");
    assert!(
        kinds.contains(&(TokenKind::Keyword2, "abbreviate".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Type, "aareg".into())),
        "{kinds:?}"
    );

    // Non-opener `r` forms stay normal strings/identifiers, and raw
    // strings may be followed by code or contain `%`/`#`.
    let kinds = tokens_of(&r, r#"r "normal" + r"no opener" + r'foo'"#);
    assert!(
        !kinds.iter().any(|(kind, _)| matches!(
            kind,
            TokenKind::RawStringDouble | TokenKind::RawStringSingle
        )),
        "{kinds:?}"
    );
    let kinds = tokens_of(&r, r#"r"(x)" + 1"#);
    assert!(
        kinds.contains(&(TokenKind::RawStringDouble, r#"r"(x)""#.into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Number, "1".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&r, r#"r"(x)"%in%y"#);
    assert!(
        kinds.contains(&(TokenKind::RawStringDouble, r#"r"(x)""#.into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Infix, "%in%".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&r, r#"r"(100% # not comment)""#);
    assert_eq!(
        kinds,
        vec![(
            TokenKind::RawStringDouble,
            r#"r"(100% # not comment)""#.to_string()
        )],
        "{kinds:?}"
    );

    // Multi-line backtick identifiers keep their style across lines.
    let first = "`my";
    let (tokens, state) = r.tokenize_line(first, LexState::default());
    assert!(tokens.iter().any(|t| t.kind == TokenKind::Backtick));
    assert!(state.r_backtick);
    let second = "name` + 1";
    let (tokens, state) = r.tokenize_line(second, state);
    let texts = token_texts(second, &tokens);
    assert!(
        texts.contains(&(TokenKind::Backtick, "name`".into())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&(TokenKind::Number, "1".into())),
        "{texts:?}"
    );
    assert!(!state.r_backtick);
}

#[test]
fn ruby_names_vars_symbols_and_backticks() {
    let ruby = lexer("ruby");
    let kinds = tokens_of(&ruby, "class Foo < Bar");
    assert!(
        kinds.contains(&(TokenKind::ClassName, "Foo".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&ruby, "def build(x)");
    assert!(
        kinds.contains(&(TokenKind::DefName, "build".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&ruby, "def self.build(x)");
    assert!(
        kinds.contains(&(TokenKind::Keyword, "self".into())),
        "{kinds:?}"
    );
    assert!(
        !kinds
            .iter()
            .any(|(kind, text)| *kind == TokenKind::DefName && text == "self"),
        "{kinds:?}"
    );
    let kinds = tokens_of(&ruby, "module MyMod; end");
    assert!(
        kinds.contains(&(TokenKind::ModuleName, "MyMod".into())),
        "{kinds:?}"
    );

    let kinds = tokens_of(
        &ruby,
        "@count += 1; @@total = $global; :sym; :@x; :$y; `echo hi`; 'c'; \"s\"",
    );
    for (kind, text) in [
        (TokenKind::InstanceVar, "@count"),
        (TokenKind::ClassVar, "@@total"),
        (TokenKind::Global, "$global"),
        (TokenKind::Symbol, ":sym"),
        (TokenKind::Symbol, ":@x"),
        (TokenKind::Symbol, ":$y"),
        (TokenKind::Backtick, "`echo hi`"),
        (TokenKind::Char, "'c'"),
        (TokenKind::String, "\"s\""),
    ] {
        assert!(kinds.contains(&(kind, text.into())), "{text}: {kinds:?}");
    }

    let kinds = tokens_of(&ruby, "Foo::Bar :foo?");
    assert!(
        kinds.contains(&(TokenKind::Operator, "::".into())),
        "{kinds:?}"
    );
    assert!(
        !kinds
            .iter()
            .any(|(kind, text)| *kind == TokenKind::Symbol && text == "::"),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Symbol, ":foo?".into())),
        "{kinds:?}"
    );

    // Ruby special global variables.
    let kinds = tokens_of(&ruby, "$! $~ $1 $-w $$ $&");
    for text in ["$!", "$~", "$1", "$-w", "$$", "$&"] {
        assert!(
            kinds.contains(&(TokenKind::Global, text.into())),
            "{text}: {kinds:?}"
        );
    }

    // Method calls after `.` are not keywords and must not start pending
    // class/def names.
    for line in [
        "obj.class then y end",
        "obj.class rescue nil",
        "obj.class if cond",
    ] {
        let kinds = tokens_of(&ruby, line);
        assert!(
            !kinds.iter().any(|(kind, _)| *kind == TokenKind::ClassName),
            "{line}: {kinds:?}"
        );
        assert!(
            !kinds
                .iter()
                .any(|(kind, text)| *kind == TokenKind::Keyword && text == "class"),
            "{line}: {kinds:?}"
        );
        let last = line.split_whitespace().nth(1).expect("keyword");
        assert!(
            kinds.contains(&(TokenKind::Keyword, last.into())),
            "{line}: {kinds:?}"
        );
    }

    // Multi-line single-quoted strings stay CHARACTER.
    let (tokens, state) = ruby.tokenize_line("x = 'line1", LexState::default());
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Char && t.start == 4),
        "{tokens:?}"
    );
    assert_eq!(state.in_string, Some('\''));
    let (tokens, state) = ruby.tokenize_line("line2'", state);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Char && t.start == 0 && t.end == 6),
        "{tokens:?}"
    );
    assert_eq!(state.in_string, None);
}

#[test]
fn comment_syntax_drives_lexer_family() {
    // Languages whose tokenizer is picked from their comment syntax.
    for name in [
        "cpp",
        "c",
        "java",
        "javascript",
        "json",
        "rust",
        "go",
        "css",
        "typescript",
        "swift",
        "python",
        "bash",
        "yaml",
        "toml",
        "ini",
        "makefile",
        "batch",
        "cmake",
        "diff",
        "ruby",
        "perl",
        "r",
        "tex",
        "erlang",
        "tcl",
        "matlab",
        "fortran",
        "lisp",
        "powershell",
        "sql",
        "haskell",
        "pascal",
        "xml",
        "html",
        "php",
        "objc",
        "actionscript",
        "vb",
        "ada",
        "asm",
        "coffeescript",
        "scheme",
        "d",
        "vhdl",
    ] {
        let language = Language::from_name(name);
        assert!(
            Lexer::for_language(language).is_some(),
            "{name} (model={}) should have a lexer",
            language.name()
        );
    }
}

#[test]
fn tokens_resolve_to_style_colors() {
    // End-to-end: a token kind picks a WordsStyle and its colour.
    let lexer = lexer("cpp");
    let styles = crate::style::StyleTable::embedded();
    let cpp = styles.lexer("cpp").unwrap();
    let color = |line: &str| {
        let (tokens, _) = lexer.tokenize_line(line, LexState::default());
        let kind = tokens[0].kind;
        cpp.first_of(kind.style_names())
            .and_then(|s| s.fg_color)
            .unwrap()
    };
    assert_eq!(color("// c"), 0x008000); // COMMENT LINE (green)
    assert_eq!(color("42"), 0xFF8000); // NUMBER (orange)
    assert_eq!(color("\"s\""), 0x808080); // STRING (grey)
}
