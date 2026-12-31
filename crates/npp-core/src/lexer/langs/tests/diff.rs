use super::*;

#[test]
fn diff_headers_positions_and_lines() {
    let diff = lexer("diff");
    let full_line =
        |line: &str, kind: TokenKind| vec![(kind, line.trim_end_matches(['\r', '\n']).to_string())];
    // Commands: `diff ` (including `diff --git` / `diff --cc`) and
    // Subversion's `Index: ` (with the required trailing space).
    for line in ["diff --git a/x b/x", "diff --cc x", "Index: a/file"] {
        assert_eq!(
            tokens_of(&diff, line),
            full_line(line, TokenKind::Command),
            "{line}"
        );
    }
    assert_eq!(
        tokens_of(&diff, "Index:a/file"),
        full_line("Index:a/file", TokenKind::Comment)
    );

    // File headers.
    for line in [
        "--- a/file",
        "+++ b/file",
        "--- /dev/null",
        "+++ /dev/null",
        "--- foo/bar 1,4 ----",
        "--- 0,0 ----",
        "*** a/file",
        "====",
        "? line",
    ] {
        assert_eq!(
            tokens_of(&diff, line),
            full_line(line, TokenKind::Header),
            "{line}"
        );
    }

    // Hunk positions (unified, context diff, and bare markers).
    for line in [
        "@@ -1,3 +1,3 @@",
        "@ custom",
        "1,3c1,3",
        "---",
        "--- 1,4 ----",
        "+++ 1,4 ----",
        "*** 1,4 ****",
        "****",
    ] {
        assert_eq!(
            tokens_of(&diff, line),
            full_line(line, TokenKind::Position),
            "{line}"
        );
    }

    // Added, deleted, changed, and patch-prefix fallbacks.
    for line in ["+added", ">added", "++ patch add", "+- patch delete"] {
        assert_eq!(
            tokens_of(&diff, line),
            full_line(line, TokenKind::Added),
            "{line}"
        );
    }
    for line in ["-deleted", "<deleted", "-- removed add", "-+ removed add"] {
        assert_eq!(
            tokens_of(&diff, line),
            full_line(line, TokenKind::Deleted),
            "{line}"
        );
    }
    // Upstream CHANGED has no WordsStyle in the bundled diff table, so it
    // maps to COMMAND.
    assert_eq!(
        tokens_of(&diff, "!changed"),
        full_line("!changed", TokenKind::Command)
    );

    // Free-form leading comments and `===` (not `====`).
    for line in ["Only in a: b", "Binary files a and b differ", "==="] {
        assert_eq!(
            tokens_of(&diff, line),
            full_line(line, TokenKind::Comment),
            "{line}"
        );
    }
    // `---x` has a fourth character `x`, so upstream treats it as a
    // deleted line (`SCE_DIFF_DELETED`).
    assert_eq!(
        tokens_of(&diff, "---x"),
        full_line("---x", TokenKind::Deleted)
    );

    // Context lines and blank lines stay default (no tokens).
    for line in [" context", "   ", "", "\r\n"] {
        assert!(tokens_of(&diff, line).is_empty(), "{line:?}");
    }
    // Trailing CR/LF is not part of the token range.
    assert_eq!(
        token_texts(
            "diff --git a/x b/x\r\n",
            &diff
                .tokenize_line("diff --git a/x b/x\r\n", LexState::default())
                .0
        ),
        vec![(TokenKind::Command, "diff --git a/x b/x".to_string())]
    );
    // No state is carried between lines (multiple-file diff).
    let mut state = LexState::default();
    let mut kinds = Vec::new();
    for line in [
        "diff --git a/a b/a",
        "--- a/a",
        "+++ b/a",
        "@@ -1 +1 @@",
        "-old",
        "+new",
        " context",
        "diff --git a/b b/b",
        "Binary files a/b and b/b differ",
    ] {
        let (tokens, next) = diff.tokenize_line(line, state);
        state = next;
        kinds.push(tokens.first().map(|token| token.kind));
    }
    assert_eq!(
        kinds,
        vec![
            Some(TokenKind::Command),
            Some(TokenKind::Header),
            Some(TokenKind::Header),
            Some(TokenKind::Position),
            Some(TokenKind::Deleted),
            Some(TokenKind::Added),
            None,
            Some(TokenKind::Command),
            Some(TokenKind::Comment),
        ]
    );
}

#[test]
fn diff_styles_resolve() {
    let table = crate::style::StyleTable::embedded();
    let diff = table.lexer("diff").expect("diff styles");
    for (kind, name, color) in [
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::Command, "COMMAND", 0x0000FF),
        (TokenKind::Header, "HEADER", 0x8000FF),
        (TokenKind::Position, "POSITION", 0xFF8000),
        (TokenKind::Deleted, "DELETED", 0x808040),
        (TokenKind::Added, "ADDED", 0x0080FF),
    ] {
        let resolved = diff
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
    assert_eq!(
        lexer("diff")
            .tokenize_line("+x", LexState::default())
            .0
            .len(),
        1
    );
}
