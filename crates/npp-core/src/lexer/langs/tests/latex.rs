use super::*;

#[test]
fn latex_comments_commands_and_tags() {
    let latex = lexer("latex");
    assert_eq!(
        lexer_kind(Language::from_name("latex")),
        Some(LexerKind::Latex)
    );
    assert_eq!(
        tokens_of(&latex, "% comment"),
        vec![(TokenKind::Comment, "% comment".to_string())]
    );
    assert_eq!(
        tokens_of(&latex, "\\section{Title} % note"),
        vec![
            (TokenKind::Command, "\\section".to_string()),
            (TokenKind::Comment, "% note".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&latex, "\\begin{document}"),
        vec![
            (TokenKind::Command, "\\begin".to_string()),
            (TokenKind::TagOpening, "{document}".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&latex, "\\end{document}"),
        vec![
            (TokenKind::Command, "\\end".to_string()),
            (TokenKind::TagClosing, "{document}".to_string()),
        ]
    );
    // Escaped percent is a special character, not a comment.
    assert_eq!(
        tokens_of(&latex, "50\\% text"),
        vec![(TokenKind::SpecialChar, "\\%".to_string())]
    );
    // A comment after math resets to the active math mode.
    let (_, state) = latex.tokenize_line("$x", LexState::default());
    assert_eq!(state.latex_math_mode, 1);
    let (tokens, state) = latex.tokenize_line("% note", state);
    assert_eq!(
        token_texts("% note", &tokens),
        vec![(TokenKind::Comment, "% note".to_string())]
    );
    assert_eq!(state.latex_math_mode, 1);
}

#[test]
fn latex_optional_arguments() {
    let latex = lexer("latex");
    assert_eq!(
        tokens_of(&latex, "\\x[12pt]"),
        vec![
            (TokenKind::Command, "\\x".to_string()),
            (TokenKind::CommandOptionalArgument, "[12pt]".to_string()),
        ]
    );
    // Blanks before `[` are part of the optional argument token, matching
    // LexLaTeX's segment start right after the command.
    assert_eq!(
        tokens_of(&latex, "$ x \\in [0,1] $"),
        vec![
            (TokenKind::ShortCommand, "$".to_string()),
            (TokenKind::MathInline, " x ".to_string()),
            (TokenKind::Command, "\\in".to_string()),
            (TokenKind::CommandOptionalArgument, " [0,1]".to_string()),
            (TokenKind::MathInline, " ".to_string()),
            (TokenKind::ShortCommand, "$".to_string()),
        ]
    );
    // A special character before `]` prevents the optional argument.
    assert_eq!(
        tokens_of(&latex, "$ x \\in [0,1) $"),
        vec![
            (TokenKind::ShortCommand, "$".to_string()),
            (TokenKind::MathInline, " x ".to_string()),
            (TokenKind::Command, "\\in".to_string()),
            (TokenKind::MathInline, " [0,1) ".to_string()),
            (TokenKind::ShortCommand, "$".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&latex, "$\\sqrt[n]{abc}$"),
        vec![
            (TokenKind::ShortCommand, "$".to_string()),
            (TokenKind::Command, "\\sqrt".to_string()),
            (TokenKind::CommandOptionalArgument, "[n]".to_string()),
            (TokenKind::MathInline, "{abc}".to_string()),
            (TokenKind::ShortCommand, "$".to_string()),
        ]
    );
    // Optional argument that spans lines.
    let (tokens, state) = latex.tokenize_line("\\usepackage[", LexState::default());
    assert_eq!(
        token_texts("\\usepackage[", &tokens),
        vec![
            (TokenKind::Command, "\\usepackage".to_string()),
            (TokenKind::CommandOptionalArgument, "[".to_string()),
        ]
    );
    assert!(state.latex_cmdopt);
    let (tokens, state) = latex.tokenize_line("a,b]", state);
    assert_eq!(
        token_texts("a,b]", &tokens),
        vec![(TokenKind::CommandOptionalArgument, "a,b]".to_string())]
    );
    assert!(!state.latex_cmdopt);

    // A special character before `]` on a continuation line cancels the
    // optional argument; the current line is tokenized normally.
    let (_, state) = latex.tokenize_line("\\documentclass[a4paper,", LexState::default());
    assert!(state.latex_cmdopt);
    let (tokens, state) = latex.tokenize_line("% note", state);
    assert_eq!(
        token_texts("% note", &tokens),
        vec![(TokenKind::Comment, "% note".to_string())]
    );
    assert!(!state.latex_cmdopt);
    let (_, state) = latex.tokenize_line("\\cmd[a", LexState::default());
    assert!(state.latex_cmdopt);
    let (tokens, state) = latex.tokenize_line("$x$", state);
    assert_eq!(
        token_texts("$x$", &tokens),
        vec![
            (TokenKind::ShortCommand, "$".to_string()),
            (TokenKind::MathInline, "x".to_string()),
            (TokenKind::ShortCommand, "$".to_string()),
        ]
    );
    assert!(!state.latex_cmdopt);
}

#[test]
fn latex_optional_argument_lookahead_and_rollback() {
    let latex = lexer("latex");
    let lex_lines = |lines: &[&str]| -> Vec<(Vec<(TokenKind, String)>, LexState)> {
        let mut state = LexState::default();
        let mut out = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            let (tokens, next) = latex.tokenize_line_with_lookahead(line, state, |offset| {
                lines.get(index + 1 + offset).map(|s| (*s).to_string())
            });
            let texts = tokens
                .iter()
                .map(|token| {
                    (
                        token.kind,
                        line.chars()
                            .skip(token.start)
                            .take(token.end - token.start)
                            .collect::<String>(),
                    )
                })
                .collect();
            out.push((texts, next.clone()));
            state = next;
        }
        out
    };

    // Command at end of line: optional argument starts on the next line.
    let result = lex_lines(&["\\cmd", "[opt]"]);
    assert_eq!(result[0].0, vec![(TokenKind::Command, "\\cmd".to_string())]);
    assert!(result[0].1.latex_cmdopt);
    assert_eq!(result[0].1.latex_lookahead_span, 1);
    assert_eq!(
        result[1].0,
        vec![(TokenKind::CommandOptionalArgument, "[opt]".to_string())]
    );
    assert!(!result[1].1.latex_cmdopt);
    assert_eq!(result[1].1.latex_lookahead_span, 0);

    // Blanks, `*`, and a blank line before `[` are allowed, and the
    // closing `]` may be several lines later.
    let result = lex_lines(&["\\cmd", "  * [foo", "bar", "baz]"]);
    assert_eq!(result[0].1.latex_lookahead_span, 3);
    assert!(result[0].1.latex_cmdopt);
    assert_eq!(
        result[1].0,
        vec![(TokenKind::CommandOptionalArgument, "  * [foo".to_string())]
    );
    assert_eq!(
        result[2].0,
        vec![(TokenKind::CommandOptionalArgument, "bar".to_string())]
    );
    assert_eq!(
        result[3].0,
        vec![(TokenKind::CommandOptionalArgument, "baz]".to_string())]
    );
    assert!(!result[3].1.latex_cmdopt);

    let result = lex_lines(&["\\cmd", "", "[opt]"]);
    assert_eq!(result[0].1.latex_lookahead_span, 2);
    assert!(result[0].1.latex_cmdopt);
    assert!(result[1].0.is_empty());
    assert!(result[1].1.latex_cmdopt);
    assert_eq!(
        result[2].0,
        vec![(TokenKind::CommandOptionalArgument, "[opt]".to_string())]
    );

    // A special character before `]` invalidates the whole optional
    // argument, so the start line keeps only its Command token (rollback
    // happens before emission) and the continuation line is lexed
    // normally.
    let result = lex_lines(&["\\usepackage[", "a#b]"]);
    assert_eq!(
        result[0].0,
        vec![(TokenKind::Command, "\\usepackage".to_string())]
    );
    assert!(!result[0].1.latex_cmdopt);
    assert_eq!(result[0].1.latex_lookahead_span, 1);

    let result = lex_lines(&["\\usepackage[", "% note"]);
    assert_eq!(
        result[0].0,
        vec![(TokenKind::Command, "\\usepackage".to_string())]
    );
    assert!(!result[0].1.latex_cmdopt);
    assert_eq!(
        result[1].0,
        vec![(TokenKind::Comment, "% note".to_string())]
    );

    let result = lex_lines(&["\\cmd[", "$x$"]);
    assert_eq!(result[0].0, vec![(TokenKind::Command, "\\cmd".to_string())]);
    assert!(!result[0].1.latex_cmdopt);
    assert_eq!(
        result[1].0,
        vec![
            (TokenKind::ShortCommand, "$".to_string()),
            (TokenKind::MathInline, "x".to_string()),
            (TokenKind::ShortCommand, "$".to_string()),
        ]
    );

    // No closing `]` by EOF: upstream `latexIsCmdOpt` returns false, so
    // the start line is not styled as an optional argument.
    let result = lex_lines(&["\\cmd[", "abc"]);
    assert_eq!(result[0].0, vec![(TokenKind::Command, "\\cmd".to_string())]);
    assert!(!result[0].1.latex_cmdopt);
    assert_eq!(result[0].1.latex_lookahead_span, 2);

    // `tokenize_line` without lookahead keeps its line-local behavior.
    let (tokens, state) = latex.tokenize_line("\\usepackage[", LexState::default());
    assert_eq!(
        token_texts("\\usepackage[", &tokens),
        vec![
            (TokenKind::Command, "\\usepackage".to_string()),
            (TokenKind::CommandOptionalArgument, "[".to_string()),
        ]
    );
    assert!(state.latex_cmdopt);
    assert_eq!(state.latex_lookahead_span, 0);
}

#[test]
fn latex_inline_and_block_math() {
    let latex = lexer("latex");
    assert_eq!(
        tokens_of(&latex, "$x+1$"),
        vec![
            (TokenKind::ShortCommand, "$".to_string()),
            (TokenKind::MathInline, "x+1".to_string()),
            (TokenKind::ShortCommand, "$".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&latex, "\\(x\\)"),
        vec![
            (TokenKind::ShortCommand, "\\(".to_string()),
            (TokenKind::MathInline, "x".to_string()),
            (TokenKind::ShortCommand, "\\)".to_string()),
        ]
    );
    // `$$` display math spans lines.
    let (tokens, state) = latex.tokenize_line("$$", LexState::default());
    assert_eq!(
        token_texts("$$", &tokens),
        vec![(TokenKind::ShortCommand, "$$".to_string())]
    );
    assert_eq!(state.latex_math_mode, 2);
    let (tokens, state) = latex.tokenize_line("E &= mc^2", state);
    assert_eq!(
        token_texts("E &= mc^2", &tokens),
        vec![(TokenKind::MathBlock, "E &= mc^2".to_string())]
    );
    assert_eq!(state.latex_math_mode, 2);
    let (tokens, state) = latex.tokenize_line("$$", state);
    assert_eq!(
        token_texts("$$", &tokens),
        vec![(TokenKind::ShortCommand, "$$".to_string())]
    );
    assert_eq!(state.latex_math_mode, 0);
    // `\[ ... \]` and math environments are display math.
    let (tokens, state) = latex.tokenize_line("\\[ a + b \\]", LexState::default());
    assert_eq!(
        token_texts("\\[ a + b \\]", &tokens),
        vec![
            (TokenKind::ShortCommand, "\\[".to_string()),
            (TokenKind::MathBlock, " a + b ".to_string()),
            (TokenKind::ShortCommand, "\\]".to_string()),
        ]
    );
    assert_eq!(state.latex_math_mode, 0);
    let (tokens, state) = latex.tokenize_line("\\begin{align*}", LexState::default());
    assert_eq!(
        token_texts("\\begin{align*}", &tokens),
        vec![
            (TokenKind::Command, "\\begin".to_string()),
            (TokenKind::TagOpening, "{align*}".to_string()),
        ]
    );
    assert_eq!(state.latex_math_mode, 2);
    let (tokens, state) = latex.tokenize_line("\\end{align*}", state);
    assert_eq!(
        token_texts("\\end{align*}", &tokens),
        vec![
            (TokenKind::Command, "\\end".to_string()),
            (TokenKind::TagClosing, "{align*}".to_string()),
        ]
    );
    assert_eq!(state.latex_math_mode, 0);
    // A trailing backslash in math is a syntax error, but math stays
    // active across the comment line.
    let (tokens, state) = latex.tokenize_line("$\\", LexState::default());
    assert_eq!(
        token_texts("$\\", &tokens),
        vec![
            (TokenKind::ShortCommand, "$".to_string()),
            (TokenKind::Error, "\\".to_string()),
        ]
    );
    assert_eq!(state.latex_math_mode, 1);
    let (_, state) = latex.tokenize_line("%comment", state);
    assert_eq!(state.latex_math_mode, 1);
    let (tokens, state) = latex.tokenize_line("$", state);
    assert_eq!(
        token_texts("$", &tokens),
        vec![(TokenKind::ShortCommand, "$".to_string())]
    );
    assert_eq!(state.latex_math_mode, 0);
}

#[test]
fn latex_comment_and_verbatim_blocks() {
    let latex = lexer("latex");
    let (tokens, state) = latex.tokenize_line("\\begin{comment}", LexState::default());
    assert_eq!(
        token_texts("\\begin{comment}", &tokens),
        vec![
            (TokenKind::Command, "\\begin".to_string()),
            (TokenKind::TagOpening, "{comment}".to_string()),
        ]
    );
    assert!(state.latex_block_comment);
    let (tokens, state) = latex.tokenize_line("A block comment", state);
    assert_eq!(
        token_texts("A block comment", &tokens),
        vec![(TokenKind::CommentBlock, "A block comment".to_string())]
    );
    assert!(state.latex_block_comment);
    let (tokens, state) = latex.tokenize_line("x\\end{comment}y", state);
    assert_eq!(
        token_texts("x\\end{comment}y", &tokens),
        vec![
            (TokenKind::CommentBlock, "x".to_string()),
            (TokenKind::Command, "\\end".to_string()),
            (TokenKind::TagClosing, "{comment}".to_string()),
        ]
    );
    assert!(!state.latex_block_comment);

    let (tokens, state) = latex.tokenize_line("\\begin{verbatim}", LexState::default());
    assert_eq!(
        token_texts("\\begin{verbatim}", &tokens),
        vec![
            (TokenKind::Command, "\\begin".to_string()),
            (TokenKind::TagOpening, "{verbatim}".to_string()),
        ]
    );
    assert!(state.latex_verbatim_env);
    let (tokens, state) = latex.tokenize_line("puts $foo", state);
    assert_eq!(
        token_texts("puts $foo", &tokens),
        vec![(TokenKind::VerbatimSegment, "puts $foo".to_string())]
    );
    assert!(state.latex_verbatim_env);
    let (tokens, state) = latex.tokenize_line("\\end{verbatim}", state);
    assert_eq!(
        token_texts("\\end{verbatim}", &tokens),
        vec![
            (TokenKind::Command, "\\end".to_string()),
            (TokenKind::TagClosing, "{verbatim}".to_string()),
        ]
    );
    assert!(!state.latex_verbatim_env);

    // `lstlisting` enters verbatim too and its remainder on the opening
    // line stays verbatim.
    let (tokens, state) =
        latex.tokenize_line("\\begin{lstlisting}[language=make]", LexState::default());
    assert_eq!(
        token_texts("\\begin{lstlisting}[language=make]", &tokens),
        vec![
            (TokenKind::Command, "\\begin".to_string()),
            (TokenKind::TagOpening, "{lstlisting}".to_string()),
            (TokenKind::VerbatimSegment, "[language=make]".to_string()),
        ]
    );
    assert!(state.latex_verbatim_env);

    // Inline `\verb|...|` and its unterminated error case.
    assert_eq!(
        tokens_of(&latex, "\\verb|c|"),
        vec![
            (TokenKind::Command, "\\verb".to_string()),
            (TokenKind::VerbatimSegment, "|c|".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&latex, "\\verb| a"),
        vec![
            (TokenKind::Command, "\\verb".to_string()),
            (TokenKind::Error, "| a".to_string()),
        ]
    );
}

#[test]
fn latex_special_chars_and_syntax_errors() {
    let latex = lexer("latex");
    assert_eq!(
        tokens_of(&latex, "\\# \\$ \\% \\& \\_ \\{ \\} \\ "),
        vec![
            (TokenKind::SpecialChar, "\\#".to_string()),
            (TokenKind::SpecialChar, "\\$".to_string()),
            (TokenKind::SpecialChar, "\\%".to_string()),
            (TokenKind::SpecialChar, "\\&".to_string()),
            (TokenKind::SpecialChar, "\\_".to_string()),
            (TokenKind::SpecialChar, "\\{".to_string()),
            (TokenKind::SpecialChar, "\\}".to_string()),
            (TokenKind::SpecialChar, "\\ ".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&latex, "\\\\"),
        vec![(TokenKind::ShortCommand, "\\\\".to_string())]
    );
    assert_eq!(
        tokens_of(&latex, "\\"),
        vec![(TokenKind::Error, "\\".to_string())]
    );
    assert_eq!(
        tokens_of(&latex, "\\begin a"),
        vec![
            (TokenKind::Command, "\\begin".to_string()),
            (TokenKind::Error, " a".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&latex, "\\begin{env"),
        vec![
            (TokenKind::Command, "\\begin".to_string()),
            (TokenKind::Error, "{env".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&latex, "\\end{env"),
        vec![
            (TokenKind::Command, "\\end".to_string()),
            (TokenKind::Error, "{env".to_string()),
        ]
    );
    // Invalid tags stop at the invalid character and normal lexing
    // continues, so a following comment is still highlighted.
    assert_eq!(
        tokens_of(&latex, "\\begin{bad env} % note"),
        vec![
            (TokenKind::Command, "\\begin".to_string()),
            (TokenKind::Error, "{bad ".to_string()),
            (TokenKind::Comment, "% note".to_string()),
        ]
    );
    // A `\verb` at line end or followed by `*` / space is not a verbatim
    // command (upstream behavior); only the command token is emitted.
    for source in ["\\verb", "\\verb*", "\\verb "] {
        assert_eq!(
            tokens_of(&latex, source),
            vec![(TokenKind::Command, "\\verb".to_string())],
            "{source}"
        );
    }
}

#[test]
fn latex_styles_resolve() {
    let table = crate::style::StyleTable::embedded();
    let latex = table.lexer("latex").expect("latex styles");
    for (kind, name, color) in [
        (TokenKind::Command, "COMMAND", 0xAA0000),
        (TokenKind::TagOpening, "TAG OPENING", 0x880088),
        (TokenKind::MathInline, "MATH INLINE", 0x0000FF),
        (TokenKind::Comment, "COMMENT", 0x00AA00),
        (TokenKind::TagClosing, "TAG CLOSING", 0x880088),
        (TokenKind::MathBlock, "MATH BLOCK", 0x0000AA),
        (TokenKind::CommentBlock, "COMMENT BLOCK", 0x00AA00),
        (TokenKind::VerbatimSegment, "VERBATIM SEGMENT", 0x666666),
        (TokenKind::ShortCommand, "SHORT COMMAND", 0xAA6600),
        (TokenKind::SpecialChar, "SPECIAL CHAR", 0xAAAA00),
        (
            TokenKind::CommandOptionalArgument,
            "COMMAND OPTIONAL ARGUMENT",
            0xFF9900,
        ),
        (TokenKind::Error, "SYNTAX ERROR", 0x000000),
    ] {
        let resolved = latex
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn latex_state_resets_for_embedded_markup() {
    let mut state = LexState {
        latex_math_mode: 2,
        latex_block_comment: true,
        latex_verbatim_env: true,
        latex_cmdopt: true,
        latex_lookahead_span: 3,
        ..LexState::default()
    };
    state.reset_embedded_code_state();
    assert_eq!(state.latex_math_mode, 0);
    assert!(!state.latex_block_comment);
    assert!(!state.latex_verbatim_env);
    assert!(!state.latex_cmdopt);
    assert_eq!(state.latex_lookahead_span, 0);
    assert_eq!(LexState::default().latex_math_mode, 0);
}
