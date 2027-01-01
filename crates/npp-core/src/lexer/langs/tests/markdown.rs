use super::*;

#[test]
fn markdown_tokenizer_handles_headings_and_code() {
    let lexer = lexer("markdown");
    let (tokens, _) = lexer.tokenize_line("## Title", LexState::default());
    assert_eq!(tokens[0].kind, TokenKind::Keyword);
    let kinds = tokens_of(&lexer, "use `code` here");
    assert!(
        kinds.contains(&(TokenKind::String, "`code`".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "*em* **strong** _u_");
    assert!(
        kinds
            .iter()
            .filter(|(kind, _)| *kind == TokenKind::Operator)
            .count()
            >= 6
    );
    assert!(
        kinds.contains(&(TokenKind::Operator, "*".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Operator, "_".into())),
        "{kinds:?}"
    );
}

#[test]
fn markdown_headings_setext_and_rules() {
    let lexer = lexer("markdown");
    for line in ["# H1", "###### H6", "  ## H2"] {
        let kinds = tokens_of(&lexer, line);
        assert_eq!(kinds, vec![(TokenKind::Keyword, line.into())], "{line}");
    }
    let kinds = tokens_of(&lexer, "####### Too deep");
    assert!(
        !kinds.iter().any(|(kind, _)| *kind == TokenKind::Keyword),
        "{kinds:?}"
    );

    // Setext underline after paragraph content.
    let (_, state) = lexer.tokenize_line("Setext title", LexState::default());
    assert!(state.markdown_prev_content);
    let (tokens, _) = lexer.tokenize_line("===", state);
    assert_eq!(
        token_texts("===", &tokens),
        vec![(TokenKind::Keyword, "===".into())]
    );
    let (_, state) = lexer.tokenize_line("Sub title", LexState::default());
    let (tokens, _) = lexer.tokenize_line("---", state);
    assert_eq!(
        token_texts("---", &tokens),
        vec![(TokenKind::Keyword, "---".into())]
    );

    // Thematic breaks need no preceding paragraph content.
    for line in ["---", "***", "_ _ _", "  - - - "] {
        let (_, state) = lexer.tokenize_line("", LexState::default());
        let (tokens, _) = lexer.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::MarkdownHrule, line.into())],
            "{line}"
        );
    }
}

#[test]
fn markdown_inline_markup_and_escapes() {
    let lexer = lexer("markdown");
    let kinds = tokens_of(&lexer, "~~gone~~ tail");
    assert!(
        kinds.contains(&(TokenKind::MarkdownStrikeout, "~~gone~~".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, r"escaped \* and \_");
    assert!(
        kinds.contains(&(TokenKind::MarkdownEscape, r"\*".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::MarkdownEscape, r"\_".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "use ``a ` b`` here");
    assert!(
        kinds.contains(&(TokenKind::String, "``a ` b``".into())),
        "{kinds:?}"
    );
}

#[test]
fn markdown_links_images_references_and_autolinks() {
    let lexer = lexer("markdown");
    let kinds = tokens_of(&lexer, "see [text](https://example.com) now");
    assert!(
        kinds.contains(&(
            TokenKind::MarkdownLink,
            "[text](https://example.com)".into()
        )),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "![alt](img.png \"title\")");
    assert_eq!(
        kinds,
        vec![(TokenKind::MarkdownLink, "![alt](img.png \"title\")".into())]
    );
    let kinds = tokens_of(&lexer, "[ref][id]");
    assert_eq!(kinds, vec![(TokenKind::MarkdownLink, "[ref][id]".into())]);
    let kinds = tokens_of(&lexer, "[id]: https://example.com");
    assert_eq!(
        kinds,
        vec![(TokenKind::MarkdownLink, "[id]: https://example.com".into())]
    );
    let kinds = tokens_of(&lexer, "<https://example.com> <user@example.com>");
    assert!(
        kinds.contains(&(TokenKind::MarkdownLink, "<https://example.com>".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::MarkdownLink, "<user@example.com>".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, r"\[not](link)");
    assert!(
        !kinds
            .iter()
            .any(|(kind, _)| *kind == TokenKind::MarkdownLink),
        "{kinds:?}"
    );
}

#[test]
fn markdown_quotes_lists_and_fences() {
    let lexer = lexer("markdown");
    let kinds = tokens_of(&lexer, "> quoted");
    assert_eq!(kinds, vec![(TokenKind::MarkdownQuote, ">".into())]);
    let kinds = tokens_of(&lexer, "> see [link](url)");
    assert!(
        kinds.contains(&(TokenKind::MarkdownQuote, ">".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::MarkdownLink, "[link](url)".into())),
        "{kinds:?}"
    );

    for line in ["- item", "* item", "+ item"] {
        let kinds = tokens_of(&lexer, line);
        let marker: String = line.chars().take(1).collect();
        assert_eq!(
            kinds,
            vec![(TokenKind::MarkdownUlistMarker, marker)],
            "{line}"
        );
    }
    let kinds = tokens_of(&lexer, "12. item");
    assert_eq!(kinds, vec![(TokenKind::MarkdownOlistMarker, "12.".into())]);
    let kinds = tokens_of(&lexer, "1) item");
    assert_eq!(kinds, vec![(TokenKind::MarkdownOlistMarker, "1)".into())]);
    let kinds = tokens_of(&lexer, "#. item");
    assert_eq!(kinds, vec![(TokenKind::MarkdownOlistMarker, "#.".into())]);

    let (tokens, state) = lexer.tokenize_line("```rust", LexState::default());
    assert_eq!(
        token_texts("```rust", &tokens),
        vec![
            (TokenKind::MarkdownCodeBlock, "```".into()),
            (TokenKind::MarkdownFenceInfo, "rust".into())
        ]
    );
    assert_eq!(
        state.markdown_fence,
        Some(MarkdownFenceState {
            marker: '`',
            len: 3
        })
    );
    let (tokens, state) = lexer.tokenize_line("let x = *y*;", state);
    assert_eq!(
        token_texts("let x = *y*;", &tokens),
        vec![(TokenKind::MarkdownCodeBlock, "let x = *y*;".into())]
    );
    let (tokens, state) = lexer.tokenize_line("```", state);
    assert_eq!(
        token_texts("```", &tokens),
        vec![(TokenKind::MarkdownCodeBlock, "```".into())]
    );
    assert_eq!(state.markdown_fence, None);

    // Tilde fences require at least as many markers to close.
    let (_, state) = lexer.tokenize_line("  ~~~~", LexState::default());
    assert_eq!(
        state.markdown_fence,
        Some(MarkdownFenceState {
            marker: '~',
            len: 4
        })
    );
    let (tokens, state) = lexer.tokenize_line("~~~", state);
    assert_eq!(tokens[0].kind, TokenKind::MarkdownCodeBlock);
    assert!(state.markdown_fence.is_some());
    let (_, state) = lexer.tokenize_line("~~~~", state);
    assert_eq!(state.markdown_fence, None);

    // An unclosed fence stays active and resets on embedded-state reset.
    let (_, mut state) = lexer.tokenize_line("```js", LexState::default());
    assert!(state.markdown_fence.is_some());
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
    let (tokens, _) = lexer.tokenize_line("plain `code`", state);
    assert!(
        tokens.iter().any(|token| token.kind == TokenKind::String),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .all(|token| token.kind != TokenKind::MarkdownCodeBlock),
        "{tokens:?}"
    );
}

#[test]
fn markdown_html_comments_and_tags() {
    let lexer = lexer("markdown");
    let kinds = tokens_of(&lexer, "before <!-- note --> after");
    assert!(
        kinds.contains(&(TokenKind::Comment, "<!-- note -->".into())),
        "{kinds:?}"
    );

    let (tokens, state) = lexer.tokenize_line("<!-- start", LexState::default());
    assert_eq!(
        token_texts("<!-- start", &tokens),
        vec![(TokenKind::Comment, "<!-- start".into())]
    );
    assert!(state.markdown_html_comment);
    let (tokens, state) = lexer.tokenize_line("still --> text", state);
    assert_eq!(
        token_texts("still --> text", &tokens),
        vec![(TokenKind::Comment, "still -->".into())]
    );
    assert!(!state.markdown_html_comment);

    let kinds = tokens_of(&lexer, "<div class=\"x\">hi</div>");
    assert!(
        kinds.contains(&(TokenKind::Tag, "<div".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Attribute, "class".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::String, "\"x\"".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::TagEnd, "</div>".into())),
        "{kinds:?}"
    );
    let kinds = tokens_of(&lexer, "<!DOCTYPE html>");
    assert_eq!(
        kinds,
        vec![(TokenKind::Directive, "<!DOCTYPE html>".into())]
    );

    // A multi-line HTML comment is cleared by the embedded-state reset.
    let (_, mut state) = lexer.tokenize_line("<!-- open", LexState::default());
    assert!(state.markdown_html_comment);
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
    let (tokens, _) = lexer.tokenize_line("# Heading", state);
    assert_eq!(tokens[0].kind, TokenKind::Keyword);
}

#[test]
fn markdown_indented_code_respects_commonmark_boundaries() {
    let lexer = lexer("markdown");
    let (tokens, state) = lexer.tokenize_line("    let x = *y*;", LexState::default());
    assert_eq!(
        token_texts("    let x = *y*;", &tokens),
        vec![(TokenKind::MarkdownCodeBlock, "    let x = *y*;".into())]
    );
    assert!(state.markdown_indented_code);

    // Continuation lines (including tabs) stay inside the code block.
    let (tokens, state) = lexer.tokenize_line("\tmore code", state);
    assert_eq!(
        token_texts("\tmore code", &tokens),
        vec![(TokenKind::MarkdownCodeBlock, "\tmore code".into())]
    );
    assert!(state.markdown_indented_code);

    // Blank lines keep the block open, and an unindented line ends it.
    let (tokens, state) = lexer.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert!(state.markdown_indented_code);
    let (tokens, state) = lexer.tokenize_line("    still code", state);
    assert_eq!(tokens[0].kind, TokenKind::MarkdownCodeBlock);
    assert!(state.markdown_indented_code);
    let (tokens, state) = lexer.tokenize_line("*em*", state);
    assert!(!state.markdown_indented_code);
    assert!(
        tokens.iter().any(|token| token.kind == TokenKind::Operator),
        "{tokens:?}"
    );
    assert!(
        tokens
            .iter()
            .all(|token| token.kind != TokenKind::MarkdownCodeBlock),
        "{tokens:?}"
    );

    // An indented code block cannot interrupt a paragraph.
    let (_, state) = lexer.tokenize_line("paragraph line", LexState::default());
    let (tokens, state) = lexer.tokenize_line("    continuation", state);
    assert!(
        tokens
            .iter()
            .all(|token| token.kind != TokenKind::MarkdownCodeBlock),
        "{tokens:?}"
    );
    assert!(!state.markdown_indented_code);
    // After a blank line, indentation starts a code block again.
    let (_, state) = lexer.tokenize_line("", state);
    let (tokens, state) = lexer.tokenize_line("    code", state);
    assert_eq!(
        token_texts("    code", &tokens),
        vec![(TokenKind::MarkdownCodeBlock, "    code".into())]
    );
    assert!(state.markdown_indented_code);

    // Headings are block boundaries, so indentation starts code directly.
    let (_, state) = lexer.tokenize_line("# Heading", LexState::default());
    let (tokens, _) = lexer.tokenize_line("    code", state);
    assert_eq!(
        token_texts("    code", &tokens),
        vec![(TokenKind::MarkdownCodeBlock, "    code".into())]
    );
}

#[test]
fn markdown_indented_code_avoids_list_continuation_false_positives() {
    let lexer = lexer("markdown");
    let (_, state) = lexer.tokenize_line("- item", LexState::default());
    assert_eq!(state.markdown_list_indent, Some(2));
    // Direct indented continuation of a list item is not code.
    let (tokens, state) = lexer.tokenize_line("    continuation", state);
    assert!(
        tokens
            .iter()
            .all(|token| token.kind != TokenKind::MarkdownCodeBlock),
        "{tokens:?}"
    );
    assert!(!state.markdown_indented_code);

    // Blank line inside the list keeps the list content indent.
    let (_, state) = lexer.tokenize_line("", LexState::default());
    let (_, state) = lexer.tokenize_line("- item", state);
    let (_, state) = lexer.tokenize_line("", state);
    assert_eq!(state.markdown_list_indent, Some(2));
    let (tokens, state) = lexer.tokenize_line("    continuation", state);
    assert!(
        tokens
            .iter()
            .all(|token| token.kind != TokenKind::MarkdownCodeBlock),
        "{tokens:?}"
    );
    assert!(!state.markdown_indented_code);
    // A nested list marker is not mistaken for indented code either.
    let (_, state) = lexer.tokenize_line("", state);
    let (tokens, _) = lexer.tokenize_line("    - nested", state);
    assert!(
        tokens
            .iter()
            .all(|token| token.kind != TokenKind::MarkdownCodeBlock),
        "{tokens:?}"
    );

    // Code inside a list requires four columns beyond the list content.
    let (_, state) = lexer.tokenize_line("- item", LexState::default());
    let (_, state) = lexer.tokenize_line("", state);
    let (tokens, state) = lexer.tokenize_line("      code", state);
    assert_eq!(
        token_texts("      code", &tokens),
        vec![(TokenKind::MarkdownCodeBlock, "      code".into())]
    );
    assert!(state.markdown_indented_code);
    // A non-indented line clears the list context.
    let (_, state) = lexer.tokenize_line("paragraph", state);
    assert_eq!(state.markdown_list_indent, None);

    // Reset clears indented code and list state.
    let (_, state) = lexer.tokenize_line("- item", LexState::default());
    let (_, state) = lexer.tokenize_line("", state);
    let (_, mut state) = lexer.tokenize_line("      code", state);
    assert!(state.markdown_indented_code);
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
}

#[test]
fn markdown_multiline_html_tags_and_quoted_gt() {
    let lexer = lexer("markdown");

    let (tokens, state) = lexer.tokenize_line("<div", LexState::default());
    assert_eq!(
        token_texts("<div", &tokens),
        vec![(TokenKind::Tag, "<div".into())]
    );
    assert_eq!(
        state.markdown_html_tag,
        Some(MarkdownHtmlTagState { quote: None })
    );
    let (tokens, state) = lexer.tokenize_line(" class=\"x\">", state);
    assert_eq!(
        token_texts(" class=\"x\">", &tokens),
        vec![
            (TokenKind::Attribute, "class".into()),
            (TokenKind::Operator, "=".into()),
            (TokenKind::String, "\"x\"".into()),
            (TokenKind::Tag, ">".into()),
        ]
    );
    assert_eq!(state.markdown_html_tag, None);

    // `>` inside a quoted attribute value does not close the tag.
    let (tokens, state) = lexer.tokenize_line("<a title=\"a > b\" href='x'>", LexState::default());
    assert!(
        tokens
            .iter()
            .any(|token| token.kind == TokenKind::String && token.start == 9),
        "{tokens:?}"
    );
    assert_eq!(state.markdown_html_tag, None);
    let kinds = tokens_of(&lexer, "<a title=\"a > b\" href='x'>");
    assert!(
        kinds.contains(&(TokenKind::String, "\"a > b\"".into())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(TokenKind::Char, "'x'".into())),
        "{kinds:?}"
    );

    // A quoted value spanning lines keeps its state and still ends at the
    // matching quote, not at a `>` inside the value.
    let (tokens, state) = lexer.tokenize_line("<a title=\"line1", LexState::default());
    assert_eq!(
        token_texts("<a title=\"line1", &tokens),
        vec![
            (TokenKind::Tag, "<a".into()),
            (TokenKind::Attribute, "title".into()),
            (TokenKind::Operator, "=".into()),
            (TokenKind::String, "\"line1".into()),
        ]
    );
    assert_eq!(
        state.markdown_html_tag,
        Some(MarkdownHtmlTagState { quote: Some('"') })
    );
    let (tokens, state) = lexer.tokenize_line("line2 > end\"> **bold**", state);
    assert_eq!(
        token_texts("line2 > end\"> **bold**", &tokens),
        vec![
            (TokenKind::String, "line2 > end\"".into()),
            (TokenKind::Tag, ">".into()),
            (TokenKind::Operator, "**".into()),
            (TokenKind::Operator, "**".into()),
        ]
    );
    assert_eq!(state.markdown_html_tag, None);

    // Multi-line tag state is cleared by the embedded-state reset.
    let (_, mut state) = lexer.tokenize_line("<div", LexState::default());
    assert!(state.markdown_html_tag.is_some());
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
    let (tokens, _) = lexer.tokenize_line("# Heading", state);
    assert_eq!(tokens[0].kind, TokenKind::Keyword);
}

#[test]
fn markdown_indented_code_is_not_setext_content() {
    let lexer = lexer("markdown");
    let (tokens, state) = lexer.tokenize_line("    code", LexState::default());
    assert_eq!(
        token_texts("    code", &tokens),
        vec![(TokenKind::MarkdownCodeBlock, "    code".into())]
    );
    assert!(!state.markdown_prev_content);
    let (tokens, _) = lexer.tokenize_line("---", state);
    assert_eq!(
        token_texts("---", &tokens),
        vec![(TokenKind::MarkdownHrule, "---".into())]
    );

    // Continuation indented code lines also reset previous content.
    let (_, state) = lexer.tokenize_line("    code", LexState::default());
    let (_, state) = lexer.tokenize_line("    more", state);
    assert!(!state.markdown_prev_content);
    let (tokens, _) = lexer.tokenize_line("---", state);
    assert_eq!(
        token_texts("---", &tokens),
        vec![(TokenKind::MarkdownHrule, "---".into())]
    );
}

#[test]
fn markdown_blank_line_clears_open_html_tag() {
    let lexer = lexer("markdown");
    let (_, state) = lexer.tokenize_line("<div", LexState::default());
    assert!(state.markdown_html_tag.is_some());
    let (tokens, state) = lexer.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert_eq!(state.markdown_html_tag, None);
    let (tokens, _) = lexer.tokenize_line(" class=\"x\">", state);
    assert!(
        !tokens
            .iter()
            .any(|token| matches!(token.kind, TokenKind::Tag | TokenKind::Attribute)),
        "{tokens:?}"
    );

    // Blank lines inside an HTML comment keep the comment state.
    let (_, state) = lexer.tokenize_line("<!-- open", LexState::default());
    let (tokens, state) = lexer.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert!(state.markdown_html_comment);
    let (_, state) = lexer.tokenize_line("close -->", state);
    assert!(!state.markdown_html_comment);
}

#[test]
fn markdown_multiline_comment_end_resets_paragraph_state() {
    let lexer = lexer("markdown");
    let (_, state) = lexer.tokenize_line("<!-- open", LexState::default());
    assert!(state.markdown_html_comment);
    let (tokens, state) = lexer.tokenize_line("close -->", state);
    assert_eq!(
        token_texts("close -->", &tokens),
        vec![(TokenKind::Comment, "close -->".into())]
    );
    assert!(!state.markdown_html_comment);
    assert!(!state.markdown_prev_content);
    assert!(!state.markdown_prev_paragraph);
    let (tokens, _) = lexer.tokenize_line("    code", state.clone());
    assert_eq!(
        token_texts("    code", &tokens),
        vec![(TokenKind::MarkdownCodeBlock, "    code".into())]
    );
    let (tokens, _) = lexer.tokenize_line("---", state);
    assert_eq!(
        token_texts("---", &tokens),
        vec![(TokenKind::MarkdownHrule, "---".into())]
    );
}

#[test]
fn markdown_comment_only_lines_do_not_set_setext_context() {
    let lexer = lexer("markdown");
    // Single-line HTML comment leaves no paragraph content.
    let (_, state) = lexer.tokenize_line("<!-- c -->", LexState::default());
    assert!(!state.markdown_prev_content);
    assert!(!state.markdown_prev_paragraph);
    let (tokens, _) = lexer.tokenize_line("---", state);
    assert_eq!(
        token_texts("---", &tokens),
        vec![(TokenKind::MarkdownHrule, "---".into())]
    );

    // The closing line of a multi-line comment behaves the same as a
    // single-line comment.
    let (_, state) = lexer.tokenize_line("<!-- open", LexState::default());
    let (_, state) = lexer.tokenize_line("close -->", state);
    assert!(!state.markdown_prev_content);
    assert!(!state.markdown_prev_paragraph);
    let (tokens, _) = lexer.tokenize_line("---", state);
    assert_eq!(
        token_texts("---", &tokens),
        vec![(TokenKind::MarkdownHrule, "---".into())]
    );

    // Text after the closing `-->` is still paragraph content.
    let (_, state) = lexer.tokenize_line("text <!-- note -->", LexState::default());
    assert!(state.markdown_prev_content);
    assert!(state.markdown_prev_paragraph);
    let (tokens, _) = lexer.tokenize_line("---", state);
    assert_eq!(
        token_texts("---", &tokens),
        vec![(TokenKind::Keyword, "---".into())]
    );

    let (_, state) = lexer.tokenize_line("<!-- open", LexState::default());
    let (_, state) = lexer.tokenize_line("close --> text", state);
    assert!(state.markdown_prev_content);
    assert!(state.markdown_prev_paragraph);
    let (tokens, _) = lexer.tokenize_line("---", state);
    assert_eq!(
        token_texts("---", &tokens),
        vec![(TokenKind::Keyword, "---".into())]
    );
}

#[test]
fn markdown_nested_list_updates_content_indent() {
    let lexer = lexer("markdown");
    let (_, state) = lexer.tokenize_line("- outer", LexState::default());
    assert_eq!(state.markdown_list_indent, Some(2));
    assert_eq!(state.markdown_list_indent_stack, vec![2]);

    let (tokens, state) = lexer.tokenize_line("  - nested", state);
    assert_eq!(tokens[0].kind, TokenKind::MarkdownUlistMarker);
    assert_eq!(state.markdown_list_indent, Some(4));
    assert_eq!(state.markdown_list_indent_stack, vec![2, 4]);

    // A nested sibling replaces only the inner content column.
    let (_, state) = lexer.tokenize_line("  - sibling", state);
    assert_eq!(state.markdown_list_indent, Some(4));
    assert_eq!(state.markdown_list_indent_stack, vec![2, 4]);

    // Six spaces is not enough for code inside the nested item (4 + 4),
    // and the nested content column stays active.
    let (_, state) = lexer.tokenize_line("", state);
    let (tokens, state) = lexer.tokenize_line("      continuation", state);
    assert!(
        tokens
            .iter()
            .all(|token| token.kind != TokenKind::MarkdownCodeBlock),
        "{tokens:?}"
    );
    assert_eq!(state.markdown_list_indent, Some(4));

    // Dedenting returns to the outer list's content column.
    let (_, state) = lexer.tokenize_line("  outer continuation", state);
    assert_eq!(state.markdown_list_indent, Some(2));
    assert_eq!(state.markdown_list_indent_stack, vec![2]);

    // Code after the outer item still requires 2 + 4 columns.
    let (_, state) = lexer.tokenize_line("", state);
    let (tokens, state) = lexer.tokenize_line("      code", state);
    assert_eq!(
        token_texts("      code", &tokens),
        vec![(TokenKind::MarkdownCodeBlock, "      code".into())]
    );
    assert!(state.markdown_indented_code);

    // Leaving the list clears all tracked levels.
    let (_, state) = lexer.tokenize_line("paragraph", state);
    assert_eq!(state.markdown_list_indent, None);
    assert!(state.markdown_list_indent_stack.is_empty());
}

#[test]
fn markdown_block_quote_lists_track_quote_scoped_indent() {
    let lexer = lexer("markdown");
    let (tokens, state) = lexer.tokenize_line("> - item", LexState::default());
    assert_eq!(
        token_texts("> - item", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownUlistMarker, "-".into()),
        ]
    );
    assert_eq!(state.markdown_quote_depth, 1);
    assert_eq!(state.markdown_quote_list_indent, Some(2));
    assert_eq!(state.markdown_quote_list_indent_stack, vec![2]);
    assert_eq!(state.markdown_list_indent, None);

    // Quoted continuation lines keep the quote list context and are not code.
    let (tokens, state) = lexer.tokenize_line(">   continuation", state);
    assert_eq!(
        token_texts(">   continuation", &tokens),
        vec![(TokenKind::MarkdownQuote, ">".into())]
    );
    assert!(!state.markdown_indented_code);
    assert_eq!(state.markdown_quote_list_indent, Some(2));

    // Nested lists inside a quote track relative content columns.
    let (tokens, state) = lexer.tokenize_line(">   - nested", state);
    assert_eq!(
        token_texts(">   - nested", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownUlistMarker, "-".into()),
        ]
    );
    assert_eq!(state.markdown_quote_list_indent, Some(4));
    assert_eq!(state.markdown_quote_list_indent_stack, vec![2, 4]);

    // Four columns inside the nested item are continuation, not code.
    let (tokens, state) = lexer.tokenize_line(">     continuation", state);
    assert_eq!(
        token_texts(">     continuation", &tokens),
        vec![(TokenKind::MarkdownQuote, ">".into())]
    );
    assert!(!state.markdown_indented_code);
    assert_eq!(state.markdown_quote_list_indent_stack, vec![2, 4]);

    // Dedenting returns to the outer quote list content column.
    let (_, state) = lexer.tokenize_line(">   outer continuation", state);
    assert_eq!(state.markdown_quote_list_indent, Some(2));
    assert_eq!(state.markdown_quote_list_indent_stack, vec![2]);

    // Ordered markers inside a quote register their wider content column.
    let (tokens, state) = lexer.tokenize_line("> 1. item", LexState::default());
    assert_eq!(
        token_texts("> 1. item", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownOlistMarker, "1.".into()),
        ]
    );
    assert_eq!(state.markdown_quote_list_indent, Some(3));
    assert_eq!(state.markdown_quote_list_indent_stack, vec![3]);

    // Nested block quotes consume all markers before parsing the list.
    let (tokens, state) = lexer.tokenize_line("> > - deep", LexState::default());
    assert_eq!(
        token_texts("> > - deep", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownUlistMarker, "-".into()),
        ]
    );
    assert_eq!(state.markdown_quote_depth, 2);
    assert_eq!(state.markdown_quote_list_indent, Some(2));

    // A blank line (or leaving the quote) clears quote-scoped list state.
    let (_, state) = lexer.tokenize_line("", state);
    assert_eq!(state.markdown_quote_depth, 0);
    assert_eq!(state.markdown_quote_list_indent, None);
    assert!(state.markdown_quote_list_indent_stack.is_empty());

    let (_, mut state) = lexer.tokenize_line("> - item", LexState::default());
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
}

#[test]
fn markdown_block_quote_indented_code_uses_quote_boundaries() {
    let lexer = lexer("markdown");
    let (_, state) = lexer.tokenize_line("> paragraph", LexState::default());
    assert_eq!(state.markdown_quote_depth, 1);
    assert!(state.markdown_prev_paragraph);

    // Indented code cannot interrupt a quoted paragraph.
    let (tokens, state) = lexer.tokenize_line(">     continuation", state);
    assert_eq!(
        token_texts(">     continuation", &tokens),
        vec![(TokenKind::MarkdownQuote, ">".into())]
    );
    assert!(!state.markdown_indented_code);

    // A quoted blank line (`>`) is a block boundary inside the quote.
    let (tokens, state) = lexer.tokenize_line(">", state);
    assert_eq!(
        token_texts(">", &tokens),
        vec![(TokenKind::MarkdownQuote, ">".into())]
    );
    assert!(!state.markdown_prev_paragraph);
    assert_eq!(state.markdown_block_state, MarkdownBlockState::Boundary);
    assert_eq!(state.markdown_quote_depth, 1);

    let (tokens, state) = lexer.tokenize_line(">     code", state);
    assert_eq!(
        token_texts(">     code", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "    code".into()),
        ]
    );
    assert!(state.markdown_indented_code);

    // Continuation and quoted blank lines stay inside the quoted code block.
    let (tokens, state) = lexer.tokenize_line(">     more", state);
    assert_eq!(
        token_texts(">     more", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "    more".into()),
        ]
    );
    let (tokens, state) = lexer.tokenize_line(">", state);
    assert_eq!(
        token_texts(">", &tokens),
        vec![(TokenKind::MarkdownQuote, ">".into())]
    );
    assert!(state.markdown_indented_code);

    // An unquoted blank line ends the quote and its indented code block.
    let (_, state) = lexer.tokenize_line("", state);
    assert_eq!(state.markdown_quote_depth, 0);
    assert!(!state.markdown_indented_code);

    // Quoted code inside a list needs list content + 4 columns.
    let (_, state) = lexer.tokenize_line("> - item", LexState::default());
    let (_, state) = lexer.tokenize_line(">", state);
    let (tokens, state) = lexer.tokenize_line(">     continuation", state);
    assert_eq!(
        token_texts(">     continuation", &tokens),
        vec![(TokenKind::MarkdownQuote, ">".into())]
    );
    assert!(!state.markdown_indented_code);
    let (_, state) = lexer.tokenize_line(">", state);
    let (tokens, state) = lexer.tokenize_line(">       code", state);
    assert_eq!(
        token_texts(">       code", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "      code".into()),
        ]
    );
    assert!(state.markdown_indented_code);

    // Block-level lines inside a quote are boundaries for indented code too.
    let (tokens, state) = lexer.tokenize_line("> # Heading", LexState::default());
    assert_eq!(
        token_texts("> # Heading", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::Keyword, "# Heading".into()),
        ]
    );
    assert_eq!(state.markdown_block_state, MarkdownBlockState::Boundary);
    let (tokens, _) = lexer.tokenize_line(">     code", state);
    assert_eq!(
        token_texts(">     code", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "    code".into()),
        ]
    );
}

#[test]
fn markdown_indented_code_tracks_block_boundary_state() {
    let lexer = lexer("markdown");
    let (_, state) = lexer.tokenize_line("paragraph", LexState::default());
    assert_eq!(state.markdown_block_state, MarkdownBlockState::Content);
    let (tokens, state) = lexer.tokenize_line("    not code", state);
    assert!(
        tokens
            .iter()
            .all(|token| token.kind != TokenKind::MarkdownCodeBlock),
        "{tokens:?}"
    );
    assert_eq!(state.markdown_block_state, MarkdownBlockState::Content);

    let (_, state) = lexer.tokenize_line("", state);
    assert_eq!(state.markdown_block_state, MarkdownBlockState::Boundary);
    let (tokens, _) = lexer.tokenize_line("    code", state);
    assert_eq!(
        token_texts("    code", &tokens),
        vec![(TokenKind::MarkdownCodeBlock, "    code".into())]
    );

    // Lazy continuation lines keep the quote paragraph open.
    let (_, state) = lexer.tokenize_line("> quote", LexState::default());
    assert_eq!(state.markdown_block_state, MarkdownBlockState::Content);
    let (_, state) = lexer.tokenize_line("    lazy continuation", state);
    assert_eq!(state.markdown_quote_depth, 1);
    assert_eq!(state.markdown_block_state, MarkdownBlockState::Content);
}

#[test]
fn markdown_block_quote_fenced_code() {
    let lexer = lexer("markdown");
    let (tokens, state) = lexer.tokenize_line("> ```rust", LexState::default());
    assert_eq!(
        token_texts("> ```rust", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "```".into()),
            (TokenKind::MarkdownFenceInfo, "rust".into()),
        ]
    );
    assert_eq!(state.markdown_quote_depth, 1);
    assert_eq!(
        state.markdown_fence,
        Some(MarkdownFenceState {
            marker: '`',
            len: 3
        })
    );

    // Quoted fence body keeps the quote marker token and emits the code text.
    let (tokens, state) = lexer.tokenize_line("> let x = *y*;", state);
    assert_eq!(
        token_texts("> let x = *y*;", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "let x = *y*;".into()),
        ]
    );
    assert!(state.markdown_fence.is_some());
    assert_eq!(state.markdown_block_state, MarkdownBlockState::Boundary);

    // A quoted blank line stays inside the fence.
    let (tokens, state) = lexer.tokenize_line(">", state);
    assert_eq!(
        token_texts(">", &tokens),
        vec![(TokenKind::MarkdownQuote, ">".into())]
    );
    assert!(state.markdown_fence.is_some());
    assert_eq!(state.markdown_quote_depth, 1);

    let (tokens, state) = lexer.tokenize_line("> more", state);
    assert_eq!(
        token_texts("> more", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "more".into()),
        ]
    );

    let (tokens, state) = lexer.tokenize_line("> ```", state);
    assert_eq!(
        token_texts("> ```", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "```".into()),
        ]
    );
    assert_eq!(state.markdown_fence, None);
    let (tokens, state) = lexer.tokenize_line("> after", state);
    assert_eq!(
        token_texts("> after", &tokens),
        vec![(TokenKind::MarkdownQuote, ">".into())]
    );
    assert_eq!(state.markdown_quote_depth, 1);

    // Tilde fences require matching character, enough markers, and <= 3
    // columns of indentation relative to the quote content.
    let (_, state) = lexer.tokenize_line("> ~~~~", LexState::default());
    assert_eq!(
        state.markdown_fence,
        Some(MarkdownFenceState {
            marker: '~',
            len: 4
        })
    );
    let (tokens, state) = lexer.tokenize_line("> ~~~", state);
    assert_eq!(
        token_texts("> ~~~", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "~~~".into()),
        ]
    );
    assert!(state.markdown_fence.is_some());
    let (tokens, state) = lexer.tokenize_line("> ```", state);
    assert_eq!(
        token_texts("> ```", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "```".into()),
        ]
    );
    assert!(state.markdown_fence.is_some());
    let (tokens, state) = lexer.tokenize_line(">     ~~~~", state);
    assert_eq!(
        token_texts(">     ~~~~", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "    ~~~~".into()),
        ]
    );
    assert!(state.markdown_fence.is_some());
    let (tokens, state) = lexer.tokenize_line(">    ~~~~", state);
    assert_eq!(
        token_texts(">    ~~~~", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "   ~~~~".into()),
        ]
    );
    assert_eq!(state.markdown_fence, None);

    // Reset clears an unclosed quoted fence and quote state.
    let (_, mut state) = lexer.tokenize_line("> ```js", LexState::default());
    assert!(state.markdown_fence.is_some());
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
}

#[test]
fn markdown_block_quote_fenced_code_nesting_and_exit() {
    let lexer = lexer("markdown");

    // Nested quote fence consumes one `>` per quote depth; extra markers are
    // literal code content.
    let (tokens, state) = lexer.tokenize_line("> > ```rust", LexState::default());
    assert_eq!(
        token_texts("> > ```rust", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "```".into()),
            (TokenKind::MarkdownFenceInfo, "rust".into()),
        ]
    );
    assert_eq!(state.markdown_quote_depth, 2);
    assert!(state.markdown_fence.is_some());

    let (tokens, state) = lexer.tokenize_line("> > > code", state);
    assert_eq!(
        token_texts("> > > code", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "> code".into()),
        ]
    );
    assert!(state.markdown_fence.is_some());
    assert_eq!(state.markdown_quote_depth, 2);

    let (tokens, state) = lexer.tokenize_line("> >", state);
    assert_eq!(
        token_texts("> >", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
        ]
    );
    assert!(state.markdown_fence.is_some());

    let (tokens, state) = lexer.tokenize_line("> > ```", state);
    assert_eq!(
        token_texts("> > ```", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "```".into()),
        ]
    );
    assert_eq!(state.markdown_fence, None);
    assert_eq!(state.markdown_quote_depth, 2);

    // Fewer quote markers than the fence's quote depth ends the inner quote and
    // its fence; the line is parsed as an outer quote line.
    let (_, state) = lexer.tokenize_line("> > ```rust", LexState::default());
    let (tokens, state) = lexer.tokenize_line("> outer", state);
    assert_eq!(
        token_texts("> outer", &tokens),
        vec![(TokenKind::MarkdownQuote, ">".into())]
    );
    assert_eq!(state.markdown_fence, None);
    assert_eq!(state.markdown_quote_depth, 1);

    // An unquoted line leaves the quote and ends its fence.
    let (_, state) = lexer.tokenize_line("> ```js", LexState::default());
    let (tokens, state) = lexer.tokenize_line("plain *em*", state);
    assert!(
        tokens
            .iter()
            .all(|token| token.kind != TokenKind::MarkdownCodeBlock),
        "{tokens:?}"
    );
    assert!(tokens.iter().any(|token| token.kind == TokenKind::Operator));
    assert_eq!(state.markdown_fence, None);
    assert_eq!(state.markdown_quote_depth, 0);
    assert!(state.markdown_prev_content);

    // An unquoted blank line leaves the quote and ends its fence.
    let (_, state) = lexer.tokenize_line("> ```js", LexState::default());
    let (tokens, state) = lexer.tokenize_line("", state);
    assert!(tokens.is_empty());
    assert_eq!(state.markdown_fence, None);
    assert_eq!(state.markdown_quote_depth, 0);
}

#[test]
fn markdown_block_quote_prefix_spacing_and_tabs() {
    let lexer = lexer("markdown");

    // Multiple spaces between nested markers still form a depth-2 quote.
    let (tokens, state) = lexer.tokenize_line(">   > text", LexState::default());
    assert_eq!(
        token_texts(">   > text", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
        ]
    );
    assert_eq!(state.markdown_quote_depth, 2);
    assert!(state.markdown_prev_content);

    // A tab between markers is accepted as spacing for the nested marker.
    let (tokens, state) = lexer.tokenize_line(">\t> text", LexState::default());
    assert_eq!(
        token_texts(">\t> text", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
        ]
    );
    assert_eq!(state.markdown_quote_depth, 2);
    assert!(state.markdown_prev_content);

    // A tab directly after `>` is the marker's optional space, not indented
    // code.
    let (tokens, state) = lexer.tokenize_line(">\ttext", LexState::default());
    assert_eq!(
        token_texts(">\ttext", &tokens),
        vec![(TokenKind::MarkdownQuote, ">".into())]
    );
    assert!(!state.markdown_indented_code);
    assert_eq!(state.markdown_quote_depth, 1);

    // Tab indentation of quoted content is measured from the content column
    // (column 2 here), so the tab is only two columns wide.
    let (tokens, state) = lexer.tokenize_line("> \ttext", LexState::default());
    assert_eq!(
        token_texts("> \ttext", &tokens),
        vec![(TokenKind::MarkdownQuote, ">".into())]
    );
    assert!(!state.markdown_indented_code);

    // Nested quoted blank lines, headings, lists, and continuations work with
    // spaced markers.
    let (tokens, state) = lexer.tokenize_line(">   >", LexState::default());
    assert_eq!(
        token_texts(">   >", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
        ]
    );
    assert_eq!(state.markdown_quote_depth, 2);
    assert_eq!(state.markdown_block_state, MarkdownBlockState::Boundary);

    let (tokens, state) = lexer.tokenize_line(">   > # Heading", LexState::default());
    assert_eq!(
        token_texts(">   > # Heading", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::Keyword, "# Heading".into()),
        ]
    );
    assert_eq!(state.markdown_quote_depth, 2);

    let (tokens, state) = lexer.tokenize_line(">\t> - item", LexState::default());
    assert_eq!(
        token_texts(">\t> - item", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownUlistMarker, "-".into()),
        ]
    );
    assert_eq!(state.markdown_quote_depth, 2);
    assert_eq!(state.markdown_quote_list_indent, Some(2));

    let (tokens, state) = lexer.tokenize_line(">   >   continuation", state);
    assert_eq!(
        token_texts(">   >   continuation", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
        ]
    );
    assert!(!state.markdown_indented_code);
    assert_eq!(state.markdown_quote_list_indent, Some(2));

    // Indented code inside a spaced nested quote requires four columns from
    // the quote content start.
    let (_, state) = lexer.tokenize_line(">   >", LexState::default());
    let (tokens, state) = lexer.tokenize_line(">   >     code", state);
    assert_eq!(
        token_texts(">   >     code", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "    code".into()),
        ]
    );
    assert!(state.markdown_indented_code);

    // Four columns between markers are not nested markers; the content is
    // indented code inside the outer quote.
    let (tokens, state) = lexer.tokenize_line(">     > code", LexState::default());
    assert_eq!(state.markdown_quote_depth, 1);
    assert_eq!(
        token_texts(">     > code", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "    > code".into()),
        ]
    );
    assert!(state.markdown_indented_code);

    let (_, mut state) = lexer.tokenize_line(">   > - item", LexState::default());
    state.reset_embedded_code_state();
    assert_eq!(state, LexState::default());
}

#[test]
fn markdown_block_quote_lazy_continuation_uses_tab_columns() {
    let lexer = lexer("markdown");

    // A leading tab advances to column 4, so `-` is indented code text in a
    // lazy paragraph continuation, not a list marker that ends the quote.
    for line in ["\t- foo", "  \t- foo"] {
        let (_, state) = lexer.tokenize_line("> quote", LexState::default());
        assert_eq!(state.markdown_quote_depth, 1);
        assert!(state.markdown_prev_paragraph);
        let (tokens, state) = lexer.tokenize_line(line, state);
        assert_eq!(token_texts(line, &tokens), vec![], "{line:?}");
        assert_eq!(state.markdown_quote_depth, 1, "{line:?}");
        assert!(state.markdown_prev_paragraph, "{line:?}");
        assert!(!state.markdown_indented_code, "{line:?}");
    }

    // Three columns of spaces still allow a block opener to end the quote.
    let (_, state) = lexer.tokenize_line("> quote", LexState::default());
    let (tokens, state) = lexer.tokenize_line("   - foo", state);
    assert_eq!(
        token_texts("   - foo", &tokens),
        vec![(TokenKind::MarkdownUlistMarker, "-".into())]
    );
    assert_eq!(state.markdown_quote_depth, 0);
}

#[test]
fn markdown_block_quote_prefix_handles_long_nested_lines() {
    let lexer = lexer("markdown");
    let depth = 1024;
    let line = format!("{} text", ">".repeat(depth));

    let (tokens, state) = lexer.tokenize_line(&line, LexState::default());
    assert_eq!(
        tokens
            .iter()
            .filter(|token| token.kind == TokenKind::MarkdownQuote)
            .count(),
        depth
    );
    assert_eq!(state.markdown_quote_depth, depth);
    assert!(state.markdown_prev_paragraph);
}

#[test]
fn markdown_block_quote_fenced_code_with_spaced_markers() {
    let lexer = lexer("markdown");

    let (tokens, state) = lexer.tokenize_line(">   > ```rust", LexState::default());
    assert_eq!(
        token_texts(">   > ```rust", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "```".into()),
            (TokenKind::MarkdownFenceInfo, "rust".into()),
        ]
    );
    assert_eq!(state.markdown_quote_depth, 2);
    assert_eq!(
        state.markdown_fence,
        Some(MarkdownFenceState {
            marker: '`',
            len: 3
        })
    );

    let (tokens, state) = lexer.tokenize_line(">\t> body *not em*", state);
    assert_eq!(
        token_texts(">\t> body *not em*", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "body *not em*".into()),
        ]
    );
    assert!(state.markdown_fence.is_some());

    let (tokens, state) = lexer.tokenize_line("> \t> ```", state);
    assert_eq!(
        token_texts("> \t> ```", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "```".into()),
        ]
    );
    assert_eq!(state.markdown_fence, None);
    assert_eq!(state.markdown_quote_depth, 2);
}

#[test]
fn markdown_block_quote_list_fences() {
    let lexer = lexer("markdown");

    // Fence indented to the content column of a quoted list item.
    let (_, state) = lexer.tokenize_line("> - item", LexState::default());
    assert_eq!(state.markdown_quote_list_indent, Some(2));
    let (tokens, state) = lexer.tokenize_line(">   ```rust", state);
    assert_eq!(
        token_texts(">   ```rust", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "```".into()),
            (TokenKind::MarkdownFenceInfo, "rust".into()),
        ]
    );
    assert_eq!(state.markdown_quote_list_indent, Some(2));
    assert!(state.markdown_fence.is_some());

    let (tokens, state) = lexer.tokenize_line(">   code", state);
    assert_eq!(
        token_texts(">   code", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "  code".into()),
        ]
    );
    let (tokens, state) = lexer.tokenize_line(">   ```", state);
    assert_eq!(
        token_texts(">   ```", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "  ```".into()),
        ]
    );
    assert_eq!(state.markdown_fence, None);
    assert_eq!(state.markdown_quote_list_indent, Some(2));

    // A fence starting right after a quoted list marker.
    let (tokens, state) = lexer.tokenize_line("> - ```rust", LexState::default());
    assert_eq!(
        token_texts("> - ```rust", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownUlistMarker, "-".into()),
            (TokenKind::MarkdownCodeBlock, "```".into()),
            (TokenKind::MarkdownFenceInfo, "rust".into()),
        ]
    );
    assert_eq!(state.markdown_quote_list_indent, Some(2));
    assert!(state.markdown_fence.is_some());
    let (tokens, state) = lexer.tokenize_line(">   more", state);
    assert_eq!(
        token_texts(">   more", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "  more".into()),
        ]
    );
    let (_, state) = lexer.tokenize_line(">   ```", state);
    assert_eq!(state.markdown_fence, None);

    // A fence starting right after an ordered list marker.
    let (tokens, state) = lexer.tokenize_line("> 1. ~~~", LexState::default());
    assert_eq!(
        token_texts("> 1. ~~~", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownOlistMarker, "1.".into()),
            (TokenKind::MarkdownCodeBlock, "~~~".into()),
        ]
    );
    assert_eq!(state.markdown_quote_list_indent, Some(3));
    assert!(state.markdown_fence.is_some());

    // Ordered list content column inside a quote and a fence indented by up to
    // three extra columns are both recognized.
    let (_, state) = lexer.tokenize_line("> 1. item", LexState::default());
    assert_eq!(state.markdown_quote_list_indent, Some(3));
    let (tokens, state) = lexer.tokenize_line(">     ~~~", state);
    assert_eq!(
        token_texts(">     ~~~", &tokens),
        vec![
            (TokenKind::MarkdownQuote, ">".into()),
            (TokenKind::MarkdownCodeBlock, "~~~".into()),
        ]
    );
    assert_eq!(
        state.markdown_fence,
        Some(MarkdownFenceState {
            marker: '~',
            len: 3
        })
    );
    let (_, state) = lexer.tokenize_line(">     ~~~", state);
    assert_eq!(state.markdown_fence, None);
}

#[test]
fn markdown_style_names_cover_lexmarkdown_classes() {
    assert_eq!(TokenKind::MarkdownCodeBlock.style_names()[0], "CODE BLOCK");
    assert_eq!(TokenKind::MarkdownQuote.style_names()[0], "BLOCK QUOTE");
    assert_eq!(
        TokenKind::MarkdownUlistMarker.style_names()[0],
        "ULIST ITEM"
    );
    assert_eq!(
        TokenKind::MarkdownOlistMarker.style_names()[0],
        "OLIST ITEM"
    );
    assert_eq!(TokenKind::MarkdownHrule.style_names()[0], "HRULE");
    assert_eq!(TokenKind::MarkdownLink.style_names()[0], "LINK");
    assert_eq!(TokenKind::MarkdownStrikeout.style_names()[0], "STRIKEOUT");
}
