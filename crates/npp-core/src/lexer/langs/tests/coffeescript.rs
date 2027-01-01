use super::*;

fn kv(kind: TokenKind, text: &str) -> (TokenKind, String) {
    (kind, text.to_string())
}

#[test]
fn coffeescript_comments_and_strings() {
    let coffee = lexer("coffeescript");
    assert_eq!(
        lexer_kind(Language::from_name("coffeescript")),
        Some(LexerKind::CoffeeScript)
    );

    assert_eq!(
        tokens_of(&coffee, "x = 1 # note"),
        vec![
            kv(TokenKind::Identifier, "x"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::Number, "1"),
            kv(TokenKind::CommentLine, "# note"),
        ]
    );
    assert_eq!(
        tokens_of(&coffee, "# whole line"),
        vec![kv(TokenKind::CommentLine, "# whole line")]
    );
    assert_eq!(
        tokens_of(&coffee, "### block ### after"),
        vec![
            kv(TokenKind::CommentBlock, "### block ###"),
            kv(TokenKind::Identifier, "after"),
        ]
    );

    // Block comments span lines until a closing `###`.
    let (tokens, state) = coffee.tokenize_line("a = 1 ### start", LexState::default());
    assert_eq!(
        token_texts("a = 1 ### start", &tokens),
        vec![
            kv(TokenKind::Identifier, "a"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::Number, "1"),
            kv(TokenKind::CommentBlock, "### start"),
        ]
    );
    assert_eq!(
        state.coffeescript.line_state,
        CoffeeScriptLineState::CommentBlock
    );
    let (tokens, state) = coffee.tokenize_line("still comment", state);
    assert_eq!(
        token_texts("still comment", &tokens),
        vec![kv(TokenKind::CommentBlock, "still comment")]
    );
    let (tokens, state) = coffee.tokenize_line("end ### y = 2", state);
    assert_eq!(
        token_texts("end ### y = 2", &tokens),
        vec![
            kv(TokenKind::CommentBlock, "end ###"),
            kv(TokenKind::Identifier, "y"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::Number, "2"),
        ]
    );
    assert_eq!(
        state.coffeescript.line_state,
        CoffeeScriptLineState::Default
    );

    // A backslash escapes the next character inside a block comment.
    let (tokens, state) = coffee.tokenize_line(r"### a \### b", LexState::default());
    assert_eq!(
        token_texts(r"### a \### b", &tokens),
        vec![kv(TokenKind::CommentBlock, r"### a \### b")]
    );
    assert_eq!(
        state.coffeescript.line_state,
        CoffeeScriptLineState::CommentBlock
    );

    // Double and single quoted strings, escapes.
    assert_eq!(
        tokens_of(&coffee, r#"s = "hello""#),
        vec![
            kv(TokenKind::Identifier, "s"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::String, r#""hello""#),
        ]
    );
    assert_eq!(
        tokens_of(&coffee, "s = 'hi'"),
        vec![
            kv(TokenKind::Identifier, "s"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::Char, "'hi'"),
        ]
    );
    assert_eq!(
        tokens_of(&coffee, r#""a\"b" + 'c\'d'"#),
        vec![
            kv(TokenKind::String, r#""a\"b""#),
            kv(TokenKind::Operator, "+"),
            kv(TokenKind::Char, r"'c\'d'"),
        ]
    );
    assert_eq!(
        tokens_of(&coffee, r#""a\\" + 'b\\'"#),
        vec![
            kv(TokenKind::String, r#""a\\""#),
            kv(TokenKind::Operator, "+"),
            kv(TokenKind::Char, r"'b\\'"),
        ]
    );

    // Multi-line strings continue until the matching quote.
    let (tokens, state) = coffee.tokenize_line(r#"s = "open"#, LexState::default());
    assert_eq!(
        token_texts(r#"s = "open"#, &tokens),
        vec![
            kv(TokenKind::Identifier, "s"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::String, r#""open"#),
        ]
    );
    assert_eq!(state.coffeescript.line_state, CoffeeScriptLineState::String);
    let (tokens, state) = coffee.tokenize_line("middle", state);
    assert_eq!(
        token_texts("middle", &tokens),
        vec![kv(TokenKind::String, "middle")]
    );
    let (tokens, state) = coffee.tokenize_line(r#"close" + 1"#, state);
    assert_eq!(
        token_texts(r#"close" + 1"#, &tokens),
        vec![
            kv(TokenKind::String, r#"close""#),
            kv(TokenKind::Operator, "+"),
            kv(TokenKind::Number, "1"),
        ]
    );
    assert_eq!(
        state.coffeescript.line_state,
        CoffeeScriptLineState::Default
    );

    // Unterminated strings never become STRING EOL; the state carries.
    let (tokens, state) = coffee.tokenize_line("'open", LexState::default());
    assert_eq!(
        token_texts("'open", &tokens),
        vec![kv(TokenKind::Char, "'open")]
    );
    assert_eq!(
        state.coffeescript.line_state,
        CoffeeScriptLineState::Character
    );
    let (tokens, state) = coffee.tokenize_line("still'", state);
    assert_eq!(
        token_texts("still'", &tokens),
        vec![kv(TokenKind::Char, "still'")]
    );
    assert_eq!(
        state.coffeescript.line_state,
        CoffeeScriptLineState::Default
    );

    // Triple quotes behave like upstream's successive quote toggles, so a
    // heredoc is a multi-line STRING / CHARACTER literal.
    let (tokens, state) = coffee.tokenize_line(r#"doc = """hello"#, LexState::default());
    assert_eq!(
        token_texts(r#"doc = """hello"#, &tokens),
        vec![
            kv(TokenKind::Identifier, "doc"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::String, r#""""hello"#),
        ]
    );
    assert_eq!(state.coffeescript.line_state, CoffeeScriptLineState::String);
    let (tokens, state) = coffee.tokenize_line("world", state);
    assert_eq!(
        token_texts("world", &tokens),
        vec![kv(TokenKind::String, "world")]
    );
    let (tokens, state) = coffee.tokenize_line(r#"end""" tail"#, state);
    assert_eq!(
        token_texts(r#"end""" tail"#, &tokens),
        vec![
            kv(TokenKind::String, r#"end""""#),
            kv(TokenKind::Identifier, "tail"),
        ]
    );
    assert_eq!(
        state.coffeescript.line_state,
        CoffeeScriptLineState::Default
    );

    let (tokens, state) = coffee.tokenize_line("doc = '''hello", LexState::default());
    assert_eq!(
        token_texts("doc = '''hello", &tokens),
        vec![
            kv(TokenKind::Identifier, "doc"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::Char, "'''hello"),
        ]
    );
    assert_eq!(
        state.coffeescript.line_state,
        CoffeeScriptLineState::Character
    );
    let (tokens, state) = coffee.tokenize_line("end'''", state);
    assert_eq!(
        token_texts("end'''", &tokens),
        vec![kv(TokenKind::Char, "end'''")]
    );
    assert_eq!(
        state.coffeescript.line_state,
        CoffeeScriptLineState::Default
    );

    // Trailing CR/LF is not part of the token range.
    let (tokens, _) = coffee.tokenize_line("x = 1\r\n", LexState::default());
    assert_eq!(
        token_texts("x = 1\r\n", &tokens),
        vec![
            kv(TokenKind::Identifier, "x"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::Number, "1"),
        ]
    );
}

#[test]
fn coffeescript_interpolation() {
    let coffee = lexer("coffeescript");

    assert_eq!(
        tokens_of(&coffee, r#""hi #{name}!""#),
        vec![
            kv(TokenKind::String, r#""hi "#),
            kv(TokenKind::Operator, "#{"),
            kv(TokenKind::Identifier, "name"),
            kv(TokenKind::Operator, "}"),
            kv(TokenKind::String, r#"!""#),
        ]
    );
    assert_eq!(
        tokens_of(&coffee, r#""a #{x + 1} b""#),
        vec![
            kv(TokenKind::String, r#""a "#),
            kv(TokenKind::Operator, "#{"),
            kv(TokenKind::Identifier, "x"),
            kv(TokenKind::Operator, "+"),
            kv(TokenKind::Number, "1"),
            kv(TokenKind::Operator, "}"),
            kv(TokenKind::String, r#" b""#),
        ]
    );
    // Nested interpolation restores the outer string and brace count.
    assert_eq!(
        tokens_of(&coffee, r#""a #{"b #{c}"} d""#),
        vec![
            kv(TokenKind::String, r#""a "#),
            kv(TokenKind::Operator, "#{"),
            kv(TokenKind::String, r#""b "#),
            kv(TokenKind::Operator, "#{"),
            kv(TokenKind::Identifier, "c"),
            kv(TokenKind::Operator, "}"),
            kv(TokenKind::String, r#"""#),
            kv(TokenKind::Operator, "}"),
            kv(TokenKind::String, r#" d""#),
        ]
    );
    // Inner braces in the interpolated expression do not end it early.
    assert_eq!(
        tokens_of(&coffee, r##""#{{a: 1}}""##),
        vec![
            kv(TokenKind::String, r#"""#),
            kv(TokenKind::Operator, "#{{"),
            kv(TokenKind::Identifier, "a"),
            kv(TokenKind::Operator, ":"),
            kv(TokenKind::Number, "1"),
            kv(TokenKind::Operator, "}}"),
            kv(TokenKind::String, r#"""#),
        ]
    );
    // Keywords inside interpolation are classified normally.
    assert_eq!(
        tokens_of(&coffee, r##""#{if}""##),
        vec![
            kv(TokenKind::String, r#"""#),
            kv(TokenKind::Operator, "#{"),
            kv(TokenKind::Keyword, "if"),
            kv(TokenKind::Operator, "}"),
            kv(TokenKind::String, r#"""#),
        ]
    );
    // Single-quoted literals do not interpolate.
    assert_eq!(
        tokens_of(&coffee, "'#{x}'"),
        vec![kv(TokenKind::Char, "'#{x}'")]
    );
    // Interpolation starts at `#{` even after a non-escapable backslash.
    assert_eq!(
        tokens_of(&coffee, r#""\#{x}""#),
        vec![
            kv(TokenKind::String, r#""\"#),
            kv(TokenKind::Operator, "#{"),
            kv(TokenKind::Identifier, "x"),
            kv(TokenKind::Operator, "}"),
            kv(TokenKind::String, r#"""#),
        ]
    );

    // Interpolation carries its brace count across line boundaries.
    let (tokens, state) = coffee.tokenize_line(r#"s = "a #{x"#, LexState::default());
    assert_eq!(
        token_texts(r#"s = "a #{x"#, &tokens),
        vec![
            kv(TokenKind::Identifier, "s"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::String, r#""a "#),
            kv(TokenKind::Operator, "#{"),
            kv(TokenKind::Identifier, "x"),
        ]
    );
    assert_eq!(state.coffeescript.inner_string_count, 1);
    let (tokens, state) = coffee.tokenize_line(r#" + 1} b" c = 2"#, state);
    assert_eq!(
        token_texts(r#" + 1} b" c = 2"#, &tokens),
        vec![
            kv(TokenKind::Operator, "+"),
            kv(TokenKind::Number, "1"),
            kv(TokenKind::Operator, "}"),
            kv(TokenKind::String, r#" b""#),
            kv(TokenKind::Identifier, "c"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::Number, "2"),
        ]
    );
    assert_eq!(state.coffeescript.inner_string_count, 0);
    assert_eq!(
        state.coffeescript.line_state,
        CoffeeScriptLineState::Default
    );
    assert_eq!(state.coffeescript.brace_counts, 0);

    // Nested interpolation spanning lines restores the saved brace count.
    let (_, state) = coffee.tokenize_line(r#""a #{"b #{c"#, LexState::default());
    assert_eq!(state.coffeescript.inner_string_count, 2);
    let (tokens, state) = coffee.tokenize_line(r#"}"} d""#, state);
    assert_eq!(
        token_texts(r#"}"} d""#, &tokens),
        vec![
            kv(TokenKind::Operator, "}"),
            kv(TokenKind::String, r#"""#),
            kv(TokenKind::Operator, "}"),
            kv(TokenKind::String, r#" d""#),
        ]
    );
    assert_eq!(state.coffeescript.inner_string_count, 0);
    assert_eq!(
        state.coffeescript.line_state,
        CoffeeScriptLineState::Default
    );
}

#[test]
fn coffeescript_regexes_and_verbose_regexes() {
    let coffee = lexer("coffeescript");

    assert_eq!(
        tokens_of(&coffee, "x = /ab+c/g"),
        vec![
            kv(TokenKind::Identifier, "x"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::Regex, "/ab+c/g"),
        ]
    );
    // Division when the previous token is not a regex context.
    assert_eq!(
        tokens_of(&coffee, "x = a / b"),
        vec![
            kv(TokenKind::Identifier, "x"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::Identifier, "a"),
            kv(TokenKind::Operator, "/"),
            kv(TokenKind::Identifier, "b"),
        ]
    );
    // A preceding keyword permits a regex (`followsKeyword`).
    assert_eq!(
        tokens_of(&coffee, "if /re/"),
        vec![kv(TokenKind::Keyword, "if"), kv(TokenKind::Regex, "/re/"),]
    );
    // Only `WORD` keywords permit it, not secondary keywords/constants.
    assert_eq!(
        tokens_of(&coffee, "Object /re/"),
        vec![
            kv(TokenKind::Keyword2, "Object"),
            kv(TokenKind::Operator, "/"),
            kv(TokenKind::Identifier, "re"),
            kv(TokenKind::Operator, "/"),
        ]
    );
    // Postfix `++`/`--` means division, while a binary `+`/`-` allows regex.
    assert_eq!(
        tokens_of(&coffee, "x++ / 2"),
        vec![
            kv(TokenKind::Identifier, "x"),
            kv(TokenKind::Operator, "++"),
            kv(TokenKind::Operator, "/"),
            kv(TokenKind::Number, "2"),
        ]
    );
    assert_eq!(
        tokens_of(&coffee, "x-- / 2"),
        vec![
            kv(TokenKind::Identifier, "x"),
            kv(TokenKind::Operator, "--"),
            kv(TokenKind::Operator, "/"),
            kv(TokenKind::Number, "2"),
        ]
    );
    assert_eq!(
        tokens_of(&coffee, "x + /re/"),
        vec![
            kv(TokenKind::Identifier, "x"),
            kv(TokenKind::Operator, "+"),
            kv(TokenKind::Regex, "/re/"),
        ]
    );
    assert_eq!(
        tokens_of(&coffee, "x = /a\\/b/gi"),
        vec![
            kv(TokenKind::Identifier, "x"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::Regex, "/a\\/b/gi"),
        ]
    );
    // Only lowercase flags are consumed by the regex state.
    assert_eq!(
        tokens_of(&coffee, "x = /a/gI"),
        vec![
            kv(TokenKind::Identifier, "x"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::Regex, "/a/g"),
            kv(TokenKind::Identifier, "I"),
        ]
    );
    // An unclosed regex ends at the line end and does not carry over.
    let (tokens, state) = coffee.tokenize_line("x = /abc", LexState::default());
    assert_eq!(
        token_texts("x = /abc", &tokens),
        vec![
            kv(TokenKind::Identifier, "x"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::Regex, "/abc"),
        ]
    );
    let (tokens, _state) = coffee.tokenize_line("y = /re/", state);
    assert_eq!(
        token_texts("y = /re/", &tokens),
        vec![
            kv(TokenKind::Identifier, "y"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::Regex, "/re/"),
        ]
    );

    // Verbose regexes and their `#` comments.
    assert_eq!(
        tokens_of(&coffee, "x = ///a b/// + y"),
        vec![
            kv(TokenKind::Identifier, "x"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::VerboseRegex, "///a b///"),
            kv(TokenKind::Operator, "+"),
            kv(TokenKind::Identifier, "y"),
        ]
    );
    let (tokens, state) = coffee.tokenize_line("r = ///start", LexState::default());
    assert_eq!(
        token_texts("r = ///start", &tokens),
        vec![
            kv(TokenKind::Identifier, "r"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::VerboseRegex, "///start"),
        ]
    );
    assert_eq!(
        state.coffeescript.line_state,
        CoffeeScriptLineState::VerboseRegex
    );
    let (tokens, state) = coffee.tokenize_line("body # note", state);
    assert_eq!(
        token_texts("body # note", &tokens),
        vec![
            kv(TokenKind::VerboseRegex, "body "),
            kv(TokenKind::VerboseRegexComment, "# note"),
        ]
    );
    assert_eq!(
        state.coffeescript.line_state,
        CoffeeScriptLineState::VerboseRegex
    );
    let (tokens, state) = coffee.tokenize_line("end/// after", state);
    assert_eq!(
        token_texts("end/// after", &tokens),
        vec![
            kv(TokenKind::VerboseRegex, "end///"),
            kv(TokenKind::Identifier, "after"),
        ]
    );
    assert_eq!(
        state.coffeescript.line_state,
        CoffeeScriptLineState::Default
    );

    // A backslash escapes `#` inside a verbose regex.
    assert_eq!(
        tokens_of(&coffee, r"///a \# b///"),
        vec![kv(TokenKind::VerboseRegex, r"///a \# b///")]
    );
}

#[test]
fn coffeescript_numbers_keywords_and_operators() {
    let coffee = lexer("coffeescript");

    assert_eq!(
        tokens_of(&coffee, "if x then 42 else true"),
        vec![
            kv(TokenKind::Keyword, "if"),
            kv(TokenKind::Identifier, "x"),
            kv(TokenKind::Keyword, "then"),
            kv(TokenKind::Number, "42"),
            kv(TokenKind::Keyword, "else"),
            kv(TokenKind::Type2, "true"),
        ]
    );
    assert_eq!(
        tokens_of(&coffee, "Object RegExp foo"),
        vec![
            kv(TokenKind::Keyword2, "Object"),
            kv(TokenKind::Keyword2, "RegExp"),
            kv(TokenKind::Identifier, "foo"),
        ]
    );
    assert_eq!(
        tokens_of(&coffee, "false yes no undefined null NaN Infinity"),
        vec![
            kv(TokenKind::Type2, "false"),
            kv(TokenKind::Type2, "yes"),
            kv(TokenKind::Type2, "no"),
            kv(TokenKind::Type2, "undefined"),
            kv(TokenKind::Type2, "null"),
            kv(TokenKind::Type2, "NaN"),
            kv(TokenKind::Type2, "Infinity"),
        ]
    );
    // Keywords are case-sensitive.
    assert_eq!(
        tokens_of(&coffee, "IF Object"),
        vec![
            kv(TokenKind::Identifier, "IF"),
            kv(TokenKind::Keyword2, "Object"),
        ]
    );
    // `@` starts an instance property identifier.
    assert_eq!(
        tokens_of(&coffee, "foo @bar"),
        vec![
            kv(TokenKind::Identifier, "foo"),
            kv(TokenKind::InstanceVar, "@bar"),
        ]
    );
    assert_eq!(
        tokens_of(&coffee, "@value = 1"),
        vec![
            kv(TokenKind::InstanceVar, "@value"),
            kv(TokenKind::Operator, "="),
            kv(TokenKind::Number, "1"),
        ]
    );
    // Identifiers stop at `.` and `$`.
    assert_eq!(
        tokens_of(&coffee, "foo.bar"),
        vec![
            kv(TokenKind::Identifier, "foo"),
            kv(TokenKind::Operator, "."),
            kv(TokenKind::Identifier, "bar"),
        ]
    );

    for number in ["42", "3.14", ".5", "0xFF", "1e3", "1_000", "1.2.3"] {
        assert_eq!(
            tokens_of(&coffee, number),
            vec![kv(TokenKind::Number, number)],
            "{number}"
        );
    }
    // Signed exponent splits like upstream because `-` ends `NUMBER`.
    assert_eq!(
        tokens_of(&coffee, "1e-3"),
        vec![
            kv(TokenKind::Number, "1e"),
            kv(TokenKind::Operator, "-"),
            kv(TokenKind::Number, "3"),
        ]
    );
    // `..` ends a number and starts an operator.
    assert_eq!(
        tokens_of(&coffee, "1..2"),
        vec![
            kv(TokenKind::Number, "1"),
            kv(TokenKind::Operator, ".."),
            kv(TokenKind::Number, "2"),
        ]
    );
    assert_eq!(
        tokens_of(&coffee, "a == b && c"),
        vec![
            kv(TokenKind::Identifier, "a"),
            kv(TokenKind::Operator, "=="),
            kv(TokenKind::Identifier, "b"),
            kv(TokenKind::Operator, "&&"),
            kv(TokenKind::Identifier, "c"),
        ]
    );
}

#[test]
fn coffeescript_multiline_state_resets() {
    let coffee = lexer("coffeescript");

    // Each carried multiline state is cleared for embedded-language reuse.
    let carried = [
        coffee.tokenize_line("### open", LexState::default()).1,
        coffee.tokenize_line(r#""open"#, LexState::default()).1,
        coffee.tokenize_line("'open", LexState::default()).1,
        coffee.tokenize_line("///open", LexState::default()).1,
        coffee.tokenize_line(r#""a #{x"#, LexState::default()).1,
    ];
    for mut state in carried {
        assert_ne!(state, LexState::default());
        state.reset_embedded_code_state();
        assert_eq!(state, LexState::default());
        let (tokens, next) = coffee.tokenize_line("x = 1", state);
        assert_eq!(
            token_texts("x = 1", &tokens),
            vec![
                kv(TokenKind::Identifier, "x"),
                kv(TokenKind::Operator, "="),
                kv(TokenKind::Number, "1"),
            ]
        );
        assert_eq!(next.coffeescript.line_state, CoffeeScriptLineState::Default);
    }
}

#[test]
fn coffeescript_style_resolution() {
    let table = crate::style::StyleTable::embedded();
    let coffee = table.lexer("coffeescript").expect("coffeescript styles");
    for (kind, name, color) in [
        (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
        (TokenKind::Keyword2, "TYPE WORD", 0x8000FF),
        (TokenKind::Type2, "PREDEFINED CONSTANT", 0x800000),
        (TokenKind::Number, "NUMBER", 0xFF8000),
        (TokenKind::String, "STRING", 0x808080),
        (TokenKind::Char, "CHARACTER", 0x808080),
        (TokenKind::Operator, "OPERATOR", 0x000080),
        (TokenKind::Regex, "REGEX", 0x000000),
        (TokenKind::VerboseRegex, "VERBOSE REGEX", 0x000000),
        (
            TokenKind::VerboseRegexComment,
            "VERBOSE REGEX COMMENT",
            0x008080,
        ),
        (TokenKind::CommentLine, "COMMENT LINE", 0x008000),
        (TokenKind::CommentBlock, "COMMENT BLOCK", 0x008080),
        (TokenKind::CommentDoc, "COMMENT DOC", 0x008080),
        (TokenKind::Identifier, "DEFAULT", 0x000000),
        (TokenKind::Preprocessor, "PREPROCESSOR", 0x804000),
    ] {
        let resolved = coffee
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
}
