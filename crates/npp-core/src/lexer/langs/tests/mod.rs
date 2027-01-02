//! Tests for the line-based lexer, grouped by language area.

use crate::lexer::*;

fn lexer(name: &str) -> Lexer {
    Lexer::for_language(Language::from_name(name)).unwrap()
}

/// Serialize VB tests that read the process-wide `vb_multiline_strings`
/// option so they cannot observe another test's setting.
fn vb_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static VB_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    VB_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn tokens_of(lexer: &Lexer, line: &str) -> Vec<(TokenKind, String)> {
    let (tokens, _) = lexer.tokenize_line(line, LexState::default());
    token_texts(line, &tokens)
}

fn token_texts(line: &str, tokens: &[Token]) -> Vec<(TokenKind, String)> {
    tokens
        .iter()
        .map(|t| {
            let text: String = line.chars().skip(t.start).take(t.end - t.start).collect();
            (t.kind, text)
        })
        .collect()
}

mod batch;
mod caml;
mod cmake;
mod coffeescript;
mod core;
mod diff;
mod erlang;
mod fortran;
mod haskell;
mod json;
mod kinds;
mod latex;
mod lua;
mod makefile;
mod markdown;
mod markup;
mod matlab;
mod pascal;
mod perl;
mod php;
mod powershell;
mod props;
mod rust;
mod shell;
mod sql;
mod tcl;
mod toml;
mod udl;
mod vb;
mod verilog;
mod vhdl;
mod yaml;
