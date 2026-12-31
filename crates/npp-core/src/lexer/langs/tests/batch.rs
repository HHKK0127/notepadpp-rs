use super::*;

#[test]
fn batch_comments_labels_and_hide_symbol() {
    let batch = lexer("batch");
    assert_eq!(
        tokens_of(&batch, "REM comment"),
        vec![(TokenKind::Comment, "REM comment".to_string())]
    );
    assert_eq!(
        tokens_of(&batch, "  rem note"),
        vec![(TokenKind::Comment, "rem note".to_string())]
    );
    assert_eq!(
        tokens_of(&batch, ":: comment"),
        vec![(TokenKind::Comment, ":: comment".to_string())]
    );
    assert_eq!(
        tokens_of(&batch, "  :: indented"),
        vec![(TokenKind::Comment, ":: indented".to_string())]
    );
    // `::` after an `echo` default-text remainder is not a comment.
    assert_eq!(
        tokens_of(&batch, "echo hi :: not comment"),
        vec![(TokenKind::Keyword, "echo".to_string())]
    );
    assert_eq!(
        tokens_of(&batch, ":label"),
        vec![(TokenKind::Label, ":label".to_string())]
    );
    assert_eq!(
        tokens_of(&batch, ":label rest of line"),
        vec![
            (TokenKind::Label, ":label".to_string()),
            (TokenKind::AfterLabel, " rest of line".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&batch, ": label arg"),
        vec![
            (TokenKind::Label, ": label".to_string()),
            (TokenKind::AfterLabel, " arg".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&batch, ":a:b"),
        vec![
            (TokenKind::Label, ":a".to_string()),
            (TokenKind::AfterLabel, ":b".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&batch, ":label & echo ignored"),
        vec![
            (TokenKind::Label, ":label".to_string()),
            (TokenKind::AfterLabel, " & echo ignored".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&batch, "@echo off"),
        vec![
            (TokenKind::HideSymbol, "@".to_string()),
            (TokenKind::Keyword, "echo".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&batch, "  @ECHO OFF"),
        vec![
            (TokenKind::HideSymbol, "@".to_string()),
            (TokenKind::Keyword, "ECHO".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&batch, "C: foo"),
        vec![(TokenKind::Keyword, "C: foo".to_string())]
    );
    assert_eq!(
        tokens_of(&batch, "C:\\ foo"),
        vec![(TokenKind::Keyword, "C:\\ foo".to_string())]
    );
}

#[test]
fn batch_commands_and_keywords() {
    let batch = lexer("batch");
    assert_eq!(
        tokens_of(&batch, "DIR /B"),
        vec![(TokenKind::Keyword, "DIR".to_string())]
    );
    assert_eq!(
        tokens_of(&batch, "mytool.exe arg"),
        vec![(TokenKind::Command, "mytool.exe".to_string())]
    );
    assert_eq!(
        tokens_of(&batch, "my tool"),
        vec![(TokenKind::Command, "my".to_string())]
    );
    assert_eq!(
        tokens_of(&batch, "set X=1"),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Operator, "=".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&batch, "call :sub"),
        vec![(TokenKind::Keyword, "call".to_string())]
    );
    assert_eq!(
        tokens_of(&batch, "if errorlevel 1 goto done"),
        vec![
            (TokenKind::Keyword, "if".to_string()),
            (TokenKind::Keyword, "errorlevel".to_string()),
            (TokenKind::Keyword, "goto".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&batch, "if \"%A%\"==\"x\" echo ok"),
        vec![
            (TokenKind::Keyword, "if".to_string()),
            (TokenKind::Variable, "%A%".to_string()),
            (TokenKind::Operator, "==".to_string()),
            (TokenKind::Keyword, "echo".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&batch, "cd. foo"),
        vec![(TokenKind::Keyword, "cd".to_string())]
    );
    assert_eq!(
        tokens_of(&batch, "dir|more"),
        vec![
            (TokenKind::Keyword, "dir".to_string()),
            (TokenKind::Operator, "|".to_string()),
            (TokenKind::Command, "more".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&batch, "echo hello"),
        vec![(TokenKind::Keyword, "echo".to_string())]
    );
    assert_eq!(
        tokens_of(&batch, "setlocal enabledelayedexpansion"),
        vec![(TokenKind::Keyword, "setlocal".to_string())]
    );
}

#[test]
fn batch_variables_and_operators() {
    let batch = lexer("batch");
    assert_eq!(
        tokens_of(&batch, "echo %VAR% %1 %*"),
        vec![
            (TokenKind::Keyword, "echo".to_string()),
            (TokenKind::Variable, "%VAR%".to_string()),
            (TokenKind::Variable, "%1".to_string()),
            (TokenKind::Variable, "%*".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&batch, "echo %~dp0 %%~nxF %%a"),
        vec![
            (TokenKind::Keyword, "echo".to_string()),
            (TokenKind::Variable, "%~dp0".to_string()),
            (TokenKind::Variable, "%%~nxF".to_string()),
            (TokenKind::Variable, "%%a".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&batch, "for %%i in (*.txt) do echo %%i"),
        vec![
            (TokenKind::Keyword, "for".to_string()),
            (TokenKind::Variable, "%%i".to_string()),
            (TokenKind::Keyword, "in".to_string()),
            (TokenKind::Operator, "*".to_string()),
            (TokenKind::Keyword, "do".to_string()),
            (TokenKind::Keyword, "echo".to_string()),
            (TokenKind::Variable, "%%i".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&batch, "setlocal enabledelayedexpansion & echo !var! %VAL%"),
        vec![
            (TokenKind::Keyword, "setlocal".to_string()),
            (TokenKind::Operator, "&".to_string()),
            (TokenKind::Keyword, "echo".to_string()),
            (TokenKind::Variable, "!var!".to_string()),
            (TokenKind::Variable, "%VAL%".to_string()),
        ]
    );
    // Escaped operators stay default and do not re-enable keyword
    // checking inside `echo`.
    assert_eq!(
        tokens_of(&batch, "echo foo ^& rem bar"),
        vec![(TokenKind::Keyword, "echo".to_string())]
    );
    assert_eq!(
        tokens_of(&batch, "echo foo & rem bar"),
        vec![
            (TokenKind::Keyword, "echo".to_string()),
            (TokenKind::Operator, "&".to_string()),
            (TokenKind::Comment, "rem bar".to_string()),
        ]
    );
    // Operators and quotes suppress operator/path tokenization.
    assert_eq!(
        tokens_of(&batch, "echo \"a > b\" & echo done"),
        vec![
            (TokenKind::Keyword, "echo".to_string()),
            (TokenKind::Operator, "&".to_string()),
            (TokenKind::Keyword, "echo".to_string()),
        ]
    );
}

#[test]
fn batch_continuation_state_spans_lines() {
    let batch = lexer("batch");
    let (_, state) = batch.tokenize_line("echo one ^", LexState::default());
    assert!(state.batch_continued_line);
    let (tokens, state) = batch.tokenize_line("two rem still text", state);
    assert!(tokens.is_empty(), "{tokens:?}");
    assert!(!state.batch_continued_line);
    let (tokens, _) = batch.tokenize_line("echo hi", state);
    assert_eq!(
        token_texts("echo hi", &tokens),
        vec![(TokenKind::Keyword, "echo".to_string())]
    );

    // An escaped caret and a caret inside an open quote are not
    // continuations.
    let (_, state) = batch.tokenize_line("echo one ^^", LexState::default());
    assert!(!state.batch_continued_line);
    let (_, state) = batch.tokenize_line("echo \"x^", LexState::default());
    assert!(!state.batch_continued_line);

    // CRLF line endings are ignored when tokenizing.
    let (tokens, _) = batch.tokenize_line("echo %VAR%\r", LexState::default());
    assert_eq!(
        token_texts("echo %VAR%\r", &tokens),
        vec![
            (TokenKind::Keyword, "echo".to_string()),
            (TokenKind::Variable, "%VAR%".to_string()),
        ]
    );
}

#[test]
fn batch_set_assignment_spans_continuations() {
    let batch = lexer("batch");

    // A pending `set` assignment is carried to the continued line, where
    // its first `=` is highlighted as an operator.
    let (tokens, state) = batch.tokenize_line("set VAR^", LexState::default());
    assert_eq!(
        token_texts("set VAR^", &tokens),
        vec![(TokenKind::Keyword, "set".to_string())]
    );
    assert!(state.batch_continued_line);
    assert!(state.batch_set_assignment);
    let (tokens, state) = batch.tokenize_line("=value", state);
    assert_eq!(
        token_texts("=value", &tokens),
        vec![(TokenKind::Operator, "=".to_string())]
    );
    assert!(!state.batch_continued_line);
    assert!(!state.batch_set_assignment);

    // Once consumed on the first line, a later `=` on the continued line
    // stays default text.
    let (tokens, state) = batch.tokenize_line("set VAR=^", LexState::default());
    assert_eq!(
        token_texts("set VAR=^", &tokens),
        vec![
            (TokenKind::Keyword, "set".to_string()),
            (TokenKind::Operator, "=".to_string()),
        ]
    );
    assert!(state.batch_continued_line);
    assert!(!state.batch_set_assignment);
    let (tokens, state) = batch.tokenize_line("=more", state);
    assert!(tokens.is_empty(), "{tokens:?}");
    assert!(!state.batch_continued_line);
    assert!(!state.batch_set_assignment);

    // Multiple continuation lines keep the pending assignment.
    let (_, state) = batch.tokenize_line("set VAR^", LexState::default());
    let (tokens, state) = batch.tokenize_line("  ^", state);
    assert!(tokens.is_empty(), "{tokens:?}");
    assert!(state.batch_continued_line);
    assert!(state.batch_set_assignment);
    let (tokens, _) = batch.tokenize_line("=value", state);
    assert_eq!(
        token_texts("=value", &tokens),
        vec![(TokenKind::Operator, "=".to_string())]
    );

    // A continuation from a non-`set` command does not create an
    // assignment.
    let (_, state) = batch.tokenize_line("echo one ^", LexState::default());
    let (tokens, state) = batch.tokenize_line("=two", state);
    assert!(tokens.is_empty(), "{tokens:?}");
    assert!(!state.batch_set_assignment);

    // Without a `^` continuation the pending state is cleared and does not
    // leak into the next line.
    let (_, state) = batch.tokenize_line("set VAR", LexState::default());
    assert!(!state.batch_continued_line);
    assert!(!state.batch_set_assignment);
    let (tokens, _) = batch.tokenize_line("=value", state);
    assert!(tokens.is_empty(), "{tokens:?}");

    // `==` clears the pending assignment state as well.
    let (_, state) = batch.tokenize_line("set VAR ==^", LexState::default());
    assert!(state.batch_continued_line);
    assert!(!state.batch_set_assignment);
    let (tokens, _) = batch.tokenize_line("=value", state);
    assert!(tokens.is_empty(), "{tokens:?}");

    // Another command (`&`) clears the pending assignment state.
    let (_, state) = batch.tokenize_line("set VAR^", LexState::default());
    let (tokens, state) = batch.tokenize_line("& echo x=1", state);
    assert_eq!(
        token_texts("& echo x=1", &tokens),
        vec![
            (TokenKind::Operator, "&".to_string()),
            (TokenKind::Keyword, "echo".to_string()),
        ]
    );
    assert!(!state.batch_set_assignment);

    // An empty line ends the continuation and clears the assignment state.
    let (_, state) = batch.tokenize_line("set VAR^", LexState::default());
    let (tokens, state) = batch.tokenize_line("", state);
    assert!(tokens.is_empty(), "{tokens:?}");
    assert!(!state.batch_continued_line);
    assert!(!state.batch_set_assignment);
    let (tokens, _) = batch.tokenize_line("=value", state);
    assert!(tokens.is_empty(), "{tokens:?}");
}

#[test]
fn batch_styles_resolve() {
    let styles = crate::style::StyleTable::embedded();
    let batch = styles.lexer("batch").expect("batch style table");
    for (kind, name, color) in [
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::Keyword, "KEYWORDS", 0x0000FF),
        (TokenKind::Label, "LABEL", 0xFF0000),
        (TokenKind::HideSymbol, "HIDE SYMBOL", 0xFF00FF),
        (TokenKind::Command, "COMMAND", 0x0080FF),
        (TokenKind::Variable, "VARIABLE", 0xFF8000),
        (TokenKind::Operator, "OPERATOR", 0xFF0000),
        (TokenKind::AfterLabel, "AFTER LABEL", 0x008000),
    ] {
        let resolved = batch
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn batch_state_resets_for_embedded_markup() {
    let mut state = LexState {
        batch_continued_line: true,
        batch_set_assignment: true,
        ..LexState::default()
    };
    state.reset_embedded_code_state();
    assert!(!state.batch_continued_line);
    assert!(!state.batch_set_assignment);
}
