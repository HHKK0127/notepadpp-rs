use super::*;

#[test]
fn html_embeds_javascript_and_css() {
    let lexer = lexer("html");
    let (_, state) = lexer.tokenize_line("<script>", LexState::default());
    assert_eq!(state.embedded, Embedded::Script);
    let (tokens, state) = lexer.tokenize_line("  let x = \"a\"; // c", state);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::String),
        "{tokens:?}"
    );
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::CommentLine),
        "{tokens:?}"
    );
    let (tokens, state) = lexer.tokenize_line("</script>", state);
    assert_eq!(state.embedded, Embedded::None);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::TagEnd),
        "{tokens:?}"
    );

    let (_, state) = lexer.tokenize_line("<style>", LexState::default());
    assert_eq!(state.embedded, Embedded::Style);
    let (tokens, _) = lexer.tokenize_line("body { color: red; } /* c */", state);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::Comment),
        "{tokens:?}"
    );
}

#[test]
fn html_embedded_css_and_script_use_dedicated_tokens() {
    let lexer = lexer("html");
    let (_, state) = lexer.tokenize_line("<style>", LexState::default());
    assert_eq!(state.embedded, Embedded::Style);
    let (tokens, state) = lexer.tokenize_line("nav.top:hover {", state);
    assert!(
        tokens.iter().all(|t| t.embedded == Embedded::Style),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Tag && t.start == 0 && t.end == 3),
        "{tokens:?}"
    );
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::Class),
        "{tokens:?}"
    );
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::Pseudo),
        "{tokens:?}"
    );
    assert_eq!(state.css_blocks, vec![true]);
    let (tokens, state) =
        lexer.tokenize_line("color: #ff0000 !important; }</style><p>x</p>", state);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Identifier && t.embedded == Embedded::Style),
        "{tokens:?}"
    );
    let important = tokens
        .iter()
        .find(|t| t.kind == TokenKind::Important)
        .expect("important token");
    assert_eq!(important.embedded, Embedded::Style);
    let tag_end = tokens
        .iter()
        .find(|t| t.kind == TokenKind::TagEnd)
        .expect("closing style tag");
    assert_eq!(tag_end.embedded, Embedded::None);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::Tag
            && t.start > tag_end.start
            && t.embedded == Embedded::None),
        "{tokens:?}"
    );
    assert_eq!(state.embedded, Embedded::None);
    assert!(state.css_blocks.is_empty());

    // CSS block comments carry across lines inside <style>.
    let (_, state) = lexer.tokenize_line("<style>/* start", LexState::default());
    assert!(state.in_block_comment);
    let (tokens, state) = lexer.tokenize_line("still */ .x { color: blue }", state);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Comment && t.embedded == Embedded::Style),
        "{tokens:?}"
    );
    assert!(!state.in_block_comment);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Class && t.embedded == Embedded::Style),
        "{tokens:?}"
    );
    let (tokens, state) = lexer.tokenize_line("</style>", state);
    assert_eq!(state.embedded, Embedded::None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
        "{tokens:?}"
    );

    // <script> uses the JavaScript tokenizer and style scope.
    let (_, state) = lexer.tokenize_line("<script>", LexState::default());
    assert_eq!(state.embedded, Embedded::Script);
    let (tokens, state) = lexer.tokenize_line("const s = `hi ${name}`; // c", state);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && t.embedded == Embedded::Script),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::TemplateString && t.embedded == Embedded::Script),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::CommentLine && t.embedded == Embedded::Script),
        "{tokens:?}"
    );
    let (tokens, state) = lexer.tokenize_line("let r = /a+/gi;</script>", state);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Regex && t.embedded == Embedded::Script),
        "{tokens:?}"
    );
    assert_eq!(state.embedded, Embedded::None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
        "{tokens:?}"
    );
    // Multi-line template strings carry over inside <script>.
    let (_, state) = lexer.tokenize_line("<script>`line1", LexState::default());
    assert_eq!(state.in_string, Some('`'));
    let (tokens, state) = lexer.tokenize_line("line2`</script>", state);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::TemplateString && t.embedded == Embedded::Script),
        "{tokens:?}"
    );
    assert_eq!(state.in_string, None);
    assert_eq!(state.embedded, Embedded::None);

    // CSS backslash-newline strings continue across lines in <style>.
    let (_, state) = lexer.tokenize_line("<style>a { content: \"x\\", LexState::default());
    assert_eq!(state.in_string, Some('"'));
    let (tokens, state) = lexer.tokenize_line("y\"; }</style>", state);
    assert_eq!(state.in_string, None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::String && t.embedded == Embedded::Style),
        "{tokens:?}"
    );
    assert_eq!(state.embedded, Embedded::None);

    // A JS block comment carries across lines, and an open string/comment
    // is cleared when the closing tag ends the embedded block.
    let (_, state) = lexer.tokenize_line("<script>/* start", LexState::default());
    assert!(state.in_block_comment);
    let (tokens, state) = lexer.tokenize_line("still */ const x = 1;", state);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Comment && t.embedded == Embedded::Script),
        "{tokens:?}"
    );
    assert!(!state.in_block_comment);
    let (_, state) = lexer.tokenize_line("const s = \"open", state);
    assert_eq!(state.in_string, Some('"'));
    let (tokens, state) = lexer.tokenize_line("</script>", state);
    assert_eq!(state.in_string, None);
    assert_eq!(state.embedded, Embedded::None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
        "{tokens:?}"
    );

    // Same-line style content keeps offsets relative to the line.
    let (tokens, state) = lexer.tokenize_line("<style>.a{color:red}</style>", LexState::default());
    let class = tokens
        .iter()
        .find(|t| t.kind == TokenKind::Class)
        .expect("class selector");
    assert_eq!((class.start, class.end), (7, 9));
    assert_eq!(class.embedded, Embedded::Style);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Identifier && t.embedded == Embedded::Style),
        "{tokens:?}"
    );
    assert_eq!(state.embedded, Embedded::None);
}

#[test]
fn html_embeds_php() {
    let html = lexer("html");
    let (tokens, state) = html.tokenize_line("<?php $x = 1; # note", LexState::default());
    assert_eq!(state.embedded, Embedded::Php);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::Variable
            && t.embedded == Embedded::Php
            && t.start == 6
            && t.end == 8),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::CommentLine && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    assert!(
        !tokens.iter().any(|t| t.kind == TokenKind::Preprocessor),
        "PHP # comment must not be a preprocessor: {tokens:?}"
    );
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::QuestionMark
            && t.embedded == Embedded::Php
            && t.start == 0
            && t.end == 5),
        "{tokens:?}"
    );
    let php_tokens: Vec<_> = tokens.iter().filter(|t| t.start >= 5).collect();
    assert!(!php_tokens.is_empty(), "{tokens:?}");
    assert!(
        php_tokens.iter().all(|t| t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    let (_, state) = html.tokenize_line("?>", state);
    assert_eq!(state.embedded, Embedded::None);

    // `?>` inside strings / block comments / heredoc bodies does not end
    // the PHP block.
    let line = "<p><?php $s = '?>'; $y = 2; ?></p>";
    let (tokens, state) = html.tokenize_line(line, LexState::default());
    assert_eq!(state.embedded, Embedded::None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Char && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Variable && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    let line = "<?php /* ?> */ $x = 1; ?>";
    let (tokens, state) = html.tokenize_line(line, LexState::default());
    assert_eq!(state.embedded, Embedded::None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Variable && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    let (_, state) = html.tokenize_line("<?php $h = <<<EOT", LexState::default());
    assert_eq!(state.embedded, Embedded::Php);
    assert!(state.heredoc.is_active());
    let (tokens, state) = html.tokenize_line("?>", state);
    assert_eq!(state.embedded, Embedded::Php);
    assert!(state.heredoc.is_active());
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::String && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    let (tokens, state) = html.tokenize_line("EOT;", state);
    assert_eq!(state.embedded, Embedded::Php);
    assert!(!state.heredoc.is_active());
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::String && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    let (_, state) = html.tokenize_line("?>", state);
    assert_eq!(state.embedded, Embedded::None);

    // A heredoc terminator and `?>` on the same line end both the heredoc
    // and the PHP block, leaving the following markup to HTML.
    let (_, state) = html.tokenize_line("<?php $h = <<<EOT", LexState::default());
    assert!(state.heredoc.is_active());
    let (_, state) = html.tokenize_line("text", state);
    assert!(state.heredoc.is_active());
    let (tokens, state) = html.tokenize_line("EOT; ?></p>", state);
    assert!(!state.heredoc.is_active(), "{tokens:?}");
    assert_eq!(state.embedded, Embedded::None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::String && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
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

    // Flexible PHP heredoc: indented terminator may be followed by code
    // or a closing tag on the same line.
    let (_, state) = html.tokenize_line("<?php $h = <<<EOT", LexState::default());
    assert!(state.heredoc.is_active());
    let (_, state) = html.tokenize_line("  body", state);
    assert!(state.heredoc.is_active());
    let (tokens, state) = html.tokenize_line("    EOT . \"!\";", state);
    assert!(!state.heredoc.is_active(), "{tokens:?}");
    assert_eq!(state.embedded, Embedded::Php);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::String
            && t.embedded == Embedded::Php
            && t.start == 0
            && t.end == 7),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Operator && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::String && t.embedded == Embedded::Php && t.start > 7),
        "{tokens:?}"
    );

    let (_, state) = html.tokenize_line("<?php $h = <<<EOT", LexState::default());
    let (_, state) = html.tokenize_line("  body", state);
    let (tokens, state) = html.tokenize_line("  EOT; ?></p>", state);
    assert!(!state.heredoc.is_active(), "{tokens:?}");
    assert_eq!(state.embedded, Embedded::None);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::QuestionMark
            && t.embedded == Embedded::Php
            && t.start == 7
            && t.end == 9),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
        "{tokens:?}"
    );

    // Backtick strings and PHP attribute arguments containing `?>` do not
    // end the PHP block.
    let (tokens, state) = html.tokenize_line("<?php $x = `echo \"?>\"`; ?>", LexState::default());
    assert_eq!(state.embedded, Embedded::None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::String && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Variable && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    let (tokens, state) =
        html.tokenize_line("<?php #[Foo(\"?>\")] $x = 1; ?>", LexState::default());
    assert_eq!(state.embedded, Embedded::None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Variable && t.embedded == Embedded::Php),
        "{tokens:?}"
    );

    // Both `//` and `#` comments plus `$variables` work in PHP sources.
    let php = lexer("php");
    let kinds = tokens_of(&php, "<?php echo $name; // line");
    assert!(
        kinds.contains(&(TokenKind::Keyword, "echo".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Variable, "$name".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::CommentLine, "// line".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&php, "<?php # hash comment");
    assert!(
        kinds.contains(&(TokenKind::CommentLine, "# hash comment".into())),
        "{kinds:?}"
    );
    assert!(
        !kinds
            .iter()
            .any(|(kind, _)| *kind == TokenKind::Preprocessor),
        "{kinds:?}"
    );
    let kinds = tokens_of(&php, "<?php #[Route('/')]");
    assert!(
        !kinds
            .iter()
            .any(|(kind, _)| *kind == TokenKind::CommentLine),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Operator, "#".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&php, "<?php $$name");
    assert!(
        kinds.contains(&(TokenKind::Variable, "$$name".into())),
        "{kinds:?}"
    );
    // PHP substyle keywords (predefined constants and built-in
    // functions/methods) and case-insensitive keyword matching.
    let kinds = tokens_of(&php, "<?php echo STRLEN($x); self::_GET;");
    assert!(
        kinds.contains(&(TokenKind::Keyword, "echo".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Substyle(7), "STRLEN".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Substyle(6), "self".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Substyle(8), "_GET".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&php, "<?php static::strlen($x);");
    assert!(
        kinds.contains(&(TokenKind::Keyword, "static".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Substyle(7), "strlen".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&php, "<?php ECHO TRUE;");
    assert!(
        kinds.contains(&(TokenKind::Keyword, "ECHO".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Keyword, "TRUE".into())),
        "{kinds:?}"
    );
    // R `substyle1` built-in objects, including dot-prefixed/containing
    // identifiers.
    let r = lexer("r");
    let kinds = tokens_of(&r, "LETTERS + pi");
    assert!(
        kinds.contains(&(TokenKind::Substyle(1), "LETTERS".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&r, ".ArgsEnv + ..deparseOpts + month.abb");
    for name in [".ArgsEnv", "..deparseOpts", "month.abb"] {
        assert!(
            kinds.contains(&(TokenKind::Substyle(1), name.into())),
            "{name}: {kinds:?}"
        );
    }
    assert!(
        !kinds
            .iter()
            .any(|(kind, text)| *kind == TokenKind::Operator && text == "."),
        "{kinds:?}"
    );
    // Standalone PHP files use markup transitions: HTML outside `<?php ?>`
    // is not parsed as PHP code.
    let (tokens, state) = php.tokenize_line("<?php $x = 1; ?>", LexState::default());
    assert_eq!(state.embedded, Embedded::None);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Variable && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::QuestionMark
            && t.embedded == Embedded::Php
            && t.start == 14
            && t.end == 16),
        "{tokens:?}"
    );
    let (tokens, state) = php.tokenize_line("<p class=note>C# tips $word</p>", state);
    assert_eq!(state.embedded, Embedded::None);
    assert!(
        !tokens.iter().any(|t| t.kind == TokenKind::CommentLine),
        "{tokens:?}"
    );
    assert!(
        !tokens.iter().any(|t| t.kind == TokenKind::Variable),
        "{tokens:?}"
    );
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::Tag),
        "{tokens:?}"
    );
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::Attribute),
        "{tokens:?}"
    );
    let (tokens, state) = php.tokenize_line("<?php $y = 2;", state);
    assert_eq!(state.embedded, Embedded::Php);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Variable && t.embedded == Embedded::Php),
        "{tokens:?}"
    );
    // Variables are not recognised in other C-like languages.
    let cpp = lexer("cpp");
    assert!(
        !tokens_of(&cpp, "$x")
            .iter()
            .any(|(kind, _)| *kind == TokenKind::Variable)
    );
}

#[test]
fn markup_tags_and_comments() {
    let lexer = lexer("xml");
    let kinds = tokens_of(&lexer, "<a href=\"x\">text</a>");
    assert!(
        kinds.iter().any(|(k, s)| *k == TokenKind::Tag && s == "<a"),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Attribute && s == "href"),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::String && s == "\"x\""),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::TagEnd && s == "</a>"),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "<!-- c -->");
    assert_eq!(kinds[0].0, TokenKind::Comment);
    let kinds = tokens_of(&lexer, "<p class=note>&amp;</p>");
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Attribute && s == "class"),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Value && s == "note"),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Entity && s == "&amp;"),
        "{kinds:?}"
    );
}

#[test]
fn markup_edge_cases_and_embedded_state_reset() {
    let lexer = lexer("html");
    let kinds = tokens_of(&lexer, "<p>It's fine</p>");
    assert!(
        kinds.contains(&(TokenKind::TagEnd, "</p>".into())),
        "{kinds:?}"
    );
    assert!(
        !kinds.iter().any(|(k, _)| *k == TokenKind::Char),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "<日本語 attr='値'>");
    assert!(
        kinds.contains(&(TokenKind::Tag, "<日本語".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Attribute, "attr".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Char, "'値'".into())),
        "{kinds:?}"
    );
    let (tokens, state) = lexer.tokenize_line("<?target foo?>", LexState::default());
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::Directive);
    assert_eq!(state.embedded, Embedded::None);

    let (_, state) = lexer.tokenize_line("<SCRIPT>", LexState::default());
    assert_eq!(state.embedded, Embedded::Script);
    let (_, state) = lexer.tokenize_line("/* still open", state);
    assert!(state.in_block_comment);
    let (tokens, state) = lexer.tokenize_line("</SCRIPT>", state);
    assert_eq!(state.embedded, Embedded::None);
    assert!(!state.in_block_comment);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::TagEnd),
        "{tokens:?}"
    );
    let (tokens, _) = lexer.tokenize_line("<p>ok</p>", state);
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::Tag),
        "{tokens:?}"
    );
    assert!(
        tokens.iter().all(|t| t.kind != TokenKind::Comment),
        "{tokens:?}"
    );

    let (tokens, state) = lexer.tokenize_line("<![CDATA[x", LexState::default());
    assert_eq!(tokens[0].kind, TokenKind::CData);
    assert!(state.in_cdata);
    let (tokens, state) = lexer.tokenize_line("<a>&amp;</a>", state);
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::CData);
    assert!(state.in_cdata);
    let (tokens, state) = lexer.tokenize_line("]]><b>", state);
    assert_eq!(tokens[0].kind, TokenKind::CData);
    assert_eq!(tokens[0].start, 0);
    assert_eq!(tokens[0].end, 3);
    assert!(tokens.iter().any(|t| t.kind == TokenKind::Tag));
    assert!(!state.in_cdata);

    let (tokens, state) = lexer.tokenize_line("<!DOCTYPE note [", LexState::default());
    assert_eq!(tokens[0].kind, TokenKind::Directive);
    assert_eq!(state.markup_declaration_depth, Some(1));
    let (tokens, state) = lexer.tokenize_line("<!ELEMENT note (to)>", state);
    assert_eq!(tokens[0].kind, TokenKind::Directive);
    assert_eq!(tokens[0].end, "<!ELEMENT note (to)>".chars().count());
    assert_eq!(state.markup_declaration_depth, Some(1));
    let (tokens, state) = lexer.tokenize_line("]>", state);
    assert_eq!(tokens[0].kind, TokenKind::Directive);
    assert_eq!(tokens[0].end, 2);
    assert_eq!(state.markup_declaration_depth, None);
}

#[test]
fn css_selectors_declarations_and_at_rules() {
    let lexer = lexer("css");
    let kinds = tokens_of(&lexer, "nav.top#main:hover::before > a[href=\"x\"] {");
    assert!(kinds.contains(&(TokenKind::Tag, "nav".into())), "{kinds:?}");
    assert!(
        kinds.contains(&(TokenKind::Class, ".top".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Id, "#main".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Pseudo, ":hover".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::PseudoElement, "::before".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Attribute, "href".into())),
        "{kinds:?}"
    );

    let (declaration, state) = lexer.tokenize_line(
        "color: #ff0000 !important;",
        LexState {
            css_blocks: vec![true],
            ..LexState::default()
        },
    );
    assert!(
        declaration.iter().any(|t| t.kind == TokenKind::Identifier),
        "{declaration:?}"
    );
    assert!(
        declaration.iter().any(|t| t.kind == TokenKind::Value),
        "{declaration:?}"
    );
    assert!(
        declaration.iter().any(|t| t.kind == TokenKind::Important),
        "{declaration:?}"
    );
    assert!(!state.css_in_value);

    let (comment, state) = lexer.tokenize_line("/* multi", LexState::default());
    assert_eq!(comment[0].kind, TokenKind::Comment);
    assert!(state.in_block_comment);
    let (comment, state) = lexer.tokenize_line("line */ color", state);
    assert_eq!(comment[0].kind, TokenKind::Comment);
    assert!(!state.in_block_comment);
    assert!(
        comment.iter().any(|t| t.kind == TokenKind::Tag),
        "{comment:?}"
    );
    let (unknown, _) = lexer.tokenize_line(
        "unknown-prop: 1;",
        LexState {
            css_blocks: vec![true],
            ..LexState::default()
        },
    );
    assert!(
        unknown
            .iter()
            .any(|t| t.kind == TokenKind::UnknownIdentifier),
        "{unknown:?}"
    );

    let (media, state) = lexer.tokenize_line("@media (max-width: 600px) {", LexState::default());
    assert!(
        media.iter().any(|t| t.kind == TokenKind::Media),
        "{media:?}"
    );
    assert!(
        media.iter().any(|t| t.kind == TokenKind::Identifier),
        "{media:?}"
    );
    assert!(!state.css_group_at_rule);
    assert_eq!(state.css_blocks, vec![false]);
    let (selector, state) = lexer.tokenize_line(".narrow:hover {", state);
    assert!(
        selector.iter().any(|t| t.kind == TokenKind::Class),
        "{selector:?}"
    );
    assert_eq!(state.css_blocks, vec![false, true]);
    let (body, state) = lexer.tokenize_line("display: grid; --gap: 1rem;", state);
    assert!(
        body.iter().any(|t| t.kind == TokenKind::Identifier),
        "{body:?}"
    );
    assert!(
        body.iter().any(|t| t.kind == TokenKind::Variable),
        "{body:?}"
    );
    assert_eq!(state.css_blocks, vec![false, true]);
    let (_, state) = lexer.tokenize_line("} }", state);
    assert!(state.css_blocks.is_empty());

    // CSS strings continue across a backslash-newline.
    let (tokens, state) = lexer.tokenize_line("a { content: \"x\\", LexState::default());
    assert!(
        tokens.iter().any(|t| t.kind == TokenKind::String),
        "{tokens:?}"
    );
    assert_eq!(state.in_string, Some('"'));
    let (tokens, state) = lexer.tokenize_line("y\"; }", state);
    assert_eq!(tokens[0].kind, TokenKind::String);
    assert_eq!((tokens[0].start, tokens[0].end), (0, 2));
    assert_eq!(state.in_string, None);
    // Single-quoted strings also continue and stay CHARACTER tokens.
    let (_, state) = lexer.tokenize_line("a { content: 'x\\", LexState::default());
    assert_eq!(state.in_string, Some('\''));
    let (tokens, state) = lexer.tokenize_line("y'; }", state);
    assert_eq!(tokens[0].kind, TokenKind::Char);
    assert_eq!((tokens[0].start, tokens[0].end), (0, 2));
    assert_eq!(state.in_string, None);
    // An even number of trailing backslashes is an escaped backslash, not
    // a line continuation, and an empty continuation line ends the string.
    let (_, state) = lexer.tokenize_line("a { content: \"x\\\\", LexState::default());
    assert_eq!(state.in_string, None);
    let (_, state) = lexer.tokenize_line("a { content: \"x\\", LexState::default());
    assert!(state.in_string.is_some());
    let (tokens, state) = lexer.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert_eq!(state.in_string, None);
    // An unclosed string without a trailing backslash does not carry over.
    let (_, state) = lexer.tokenize_line("a { content: \"broken", LexState::default());
    assert_eq!(state.in_string, None);
}

#[test]
fn css_selector_functions_and_at_rule_preludes() {
    let lexer = lexer("css");
    let kinds = tokens_of(&lexer, ":nth-child(2n+1)::after");
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Pseudo && s == ":nth-child"),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Value && s == "2n"),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Value && s == "+1"),
        "{kinds:?}"
    );
    assert!(
        !kinds.iter().any(|(k, _)| *k == TokenKind::Tag),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "nav:not(.hidden)");
    assert!(
        kinds.contains(&(TokenKind::Class, ".hidden".into())),
        "{kinds:?}"
    );

    let (declaration, _) = lexer.tokenize_line(
        "margin: calc(100% - 20px);",
        LexState {
            css_blocks: vec![true],
            ..LexState::default()
        },
    );
    assert!(
        declaration
            .iter()
            .any(|t| t.kind == TokenKind::Operator && t.start + 1 == t.end),
        "{declaration:?}"
    );
    let text = |token: &Token| -> String {
        "margin: calc(100% - 20px);"
            .chars()
            .skip(token.start)
            .take(token.end - token.start)
            .collect()
    };
    assert!(
        declaration
            .iter()
            .any(|t| t.kind == TokenKind::Operator && text(t) == "-"),
        "{declaration:?}"
    );
    assert!(
        !declaration
            .iter()
            .any(|t| t.kind == TokenKind::Value && text(t) == "-"),
        "{declaration:?}"
    );

    let kinds = tokens_of(
        &lexer,
        "@import url(\"x.css\") screen and (min-width: 1px);",
    );
    assert!(
        kinds.contains(&(TokenKind::Directive, "@import".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::String, "\"x.css\"".into())),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(k, s)| *k == TokenKind::Value && s == "1px"),
        "{kinds:?}"
    );
    assert!(
        !kinds.iter().any(|(k, _)| *k == TokenKind::Tag),
        "{kinds:?}"
    );
}

#[test]
fn css_pseudo_classes_and_elements_classify_known_legacy_and_unknown() {
    let lexer = lexer("css");
    let kinds = tokens_of(
        &lexer,
        "a:hover:before::before:after:unknown::unknown::selection",
    );
    assert!(
        kinds.contains(&(TokenKind::Pseudo, ":hover".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Pseudo, ":before".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::PseudoElement, "::before".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::PseudoElement, "::selection".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::LegacyPseudoElement, ":after".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::UnknownPseudo, ":unknown".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::UnknownPseudo, "::unknown".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "a:first-letter:first-line:HOVER");
    for name in [":first-letter", ":first-line", ":HOVER"] {
        assert!(
            kinds.contains(&(TokenKind::Pseudo, name.into())),
            "{name}: {kinds:?}"
        );
    }
}

#[test]
fn style_names_resolve_css_and_markup_styles() {
    let table = crate::style::StyleTable::embedded();
    let css = table.lexer("css").expect("css styles");
    assert_eq!(
        css.first_of(TokenKind::Identifier.style_names())
            .map(|style| style.name.as_str()),
        Some("IDENTIFIER")
    );
    assert_eq!(
        css.first_of(TokenKind::Class.style_names())
            .map(|style| style.name.as_str()),
        Some("CLASS")
    );
    assert_eq!(
        css.first_of(TokenKind::UnknownPseudo.style_names())
            .map(|style| style.name.as_str()),
        Some("UNKNOWN PSEUDOCLASS")
    );
    assert_eq!(
        css.first_of(TokenKind::LegacyPseudoElement.style_names())
            .map(|style| style.name.as_str()),
        Some("LEGACY PSEUDOELEMENT")
    );
    let html = table.lexer("html").expect("html styles");
    assert_eq!(
        html.first_of(TokenKind::Tag.style_names())
            .map(|style| style.name.as_str()),
        Some("TAG")
    );
    assert_eq!(
        html.first_of(TokenKind::TagEnd.style_names())
            .map(|style| style.name.as_str()),
        Some("TAG END")
    );
    assert_eq!(
        html.first_of(TokenKind::String.style_names())
            .map(|style| style.name.as_str()),
        Some("DOUBLE STRING")
    );
    assert_eq!(
        html.first_of(TokenKind::Char.style_names())
            .map(|style| style.name.as_str()),
        Some("SINGLE STRING")
    );
    let php_styles = table.lexer("php").expect("php styles");
    assert_eq!(
        php_styles
            .first_of(TokenKind::QuestionMark.style_names())
            .map(|style| style.name.as_str()),
        Some("QUESTION MARK")
    );
    assert_eq!(
        php_styles
            .first_of(TokenKind::Substyle(6).style_names())
            .map(|style| style.name.as_str()),
        Some("PREDEFINED")
    );
    assert_eq!(
        php_styles
            .first_of(TokenKind::Substyle(7).style_names())
            .map(|style| style.name.as_str()),
        Some("FUNCS AND METHODS 1")
    );
    assert_eq!(
        php_styles
            .first_of(TokenKind::Substyle(8).style_names())
            .map(|style| style.name.as_str()),
        Some("FUNCS AND METHODS 2")
    );
    assert_eq!(
        php_styles
            .first_of(TokenKind::StringVariable.style_names())
            .map(|style| style.name.as_str()),
        Some("STRING VARIABLE")
    );
    assert_eq!(
        php_styles
            .first_of(TokenKind::ComplexVariable.style_names())
            .map(|style| style.name.as_str()),
        Some("COMPLEX VARIABLE")
    );
    let bash_styles = table.lexer("bash").expect("bash styles");
    for (kind, name) in [
        (TokenKind::Param, "PARAM"),
        (TokenKind::Scalar, "SCALAR"),
        (TokenKind::Backtick, "BACKTICKS"),
        (TokenKind::HereDelim, "HERE DELIM"),
        (TokenKind::HereQ, "HERE Q"),
    ] {
        assert_eq!(
            bash_styles
                .first_of(kind.style_names())
                .map(|style| style.name.as_str()),
            Some(name),
            "{kind:?}"
        );
    }
    let ruby_styles = table.lexer("ruby").expect("ruby styles");
    for (kind, name) in [
        (TokenKind::ClassName, "CLASS NAME"),
        (TokenKind::DefName, "DEF NAME"),
        (TokenKind::ModuleName, "MODULE NAME"),
        (TokenKind::Global, "GLOBAL"),
        (TokenKind::InstanceVar, "INSTANCE VAR"),
        (TokenKind::ClassVar, "CLASS VAR"),
        (TokenKind::Symbol, "SYMBOL"),
        (TokenKind::Backtick, "BACKTICKS"),
    ] {
        assert_eq!(
            ruby_styles
                .first_of(kind.style_names())
                .map(|style| style.name.as_str()),
            Some(name),
            "{kind:?}"
        );
    }
    let r_styles = table.lexer("r").expect("r styles");
    assert_eq!(
        r_styles
            .first_of(TokenKind::Substyle(1).style_names())
            .map(|style| style.name.as_str()),
        Some("BUILTIN OBJECTS")
    );
    assert_eq!(
        r_styles
            .first_of(TokenKind::Keyword2.style_names())
            .map(|style| style.name.as_str()),
        Some("BASE PKG FUNCTION")
    );
    assert_eq!(
        r_styles
            .first_of(TokenKind::Type.style_names())
            .map(|style| style.name.as_str()),
        Some("REC PKG FUNCTION")
    );
    for (kind, name) in [
        (TokenKind::RawStringDouble, "RAWSTRING"),
        (TokenKind::RawStringSingle, "RAWSTRING2"),
        (TokenKind::Infix, "INFIX"),
        (TokenKind::InfixEol, "INFIXEOL"),
        (TokenKind::Backtick, "BACKTICKS"),
    ] {
        assert_eq!(
            r_styles
                .first_of(kind.style_names())
                .map(|style| style.name.as_str()),
            Some(name),
            "{kind:?}"
        );
    }
    let js = table.lexer("javascript").expect("javascript styles");
    assert_eq!(
        js.first_of(TokenKind::String.style_names())
            .map(|style| style.name.as_str()),
        Some("DOUBLE STRING")
    );
    assert_eq!(
        js.first_of(TokenKind::TemplateString.style_names())
            .map(|style| style.name.as_str()),
        Some("TEMPLATE LIT. (CLIENT)")
    );
    let python_styles = table.lexer("python").expect("python styles");
    assert_eq!(
        python_styles
            .first_of(TokenKind::ClassName.style_names())
            .map(|style| style.name.as_str()),
        Some("CLASS NAME")
    );
    assert_eq!(
        python_styles
            .first_of(TokenKind::FStringDouble.style_names())
            .map(|style| style.name.as_str()),
        Some("F STRING")
    );
    assert_eq!(
        python_styles
            .first_of(TokenKind::TripleDouble.style_names())
            .map(|style| style.name.as_str()),
        Some("TRIPLE DOUBLE")
    );
    let python = table.lexer("python").expect("python styles");
    assert_eq!(
        python
            .first_of(TokenKind::String.style_names())
            .map(|style| style.name.as_str()),
        Some("STRING")
    );
    assert_eq!(
        python
            .first_of(TokenKind::DefName.style_names())
            .map(|style| style.name.as_str()),
        Some("DEF NAME")
    );
    assert_eq!(
        python
            .first_of(TokenKind::Decorator.style_names())
            .map(|style| style.name.as_str()),
        Some("DECORATOR")
    );
    assert_eq!(
        python
            .first_of(TokenKind::FStringSingle.style_names())
            .map(|style| style.name.as_str()),
        Some("F CHARACTER")
    );
    assert_eq!(
        python
            .first_of(TokenKind::FTripleDouble.style_names())
            .map(|style| style.name.as_str()),
        Some("F TRIPLEDOUBLE")
    );
    // TypeScript has no TEMPLATE LIT. style; falls back to STRING.
    let typescript = table.lexer("typescript").expect("typescript styles");
    assert_eq!(
        typescript
            .first_of(TokenKind::TemplateString.style_names())
            .map(|style| style.name.as_str()),
        Some("STRING")
    );
}
