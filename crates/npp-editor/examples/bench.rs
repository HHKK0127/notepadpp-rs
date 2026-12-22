//! Micro-benchmarks for the editor hot paths (no external crates).
//!
//! Run with: `cargo run -p npp-editor --example bench --release`

use std::time::Instant;

use npp_core::{Language, LexState, Lexer};
use npp_editor::EditorState;

fn main() {
    // ---- Lexer throughput ----
    let lines: Vec<String> = (0..50_000)
        .map(|i| format!("fn function_{i}(x: i32) -> i32 {{ let s = \"str {i}\"; x + 1 }}"))
        .collect();
    let lexer = Lexer::for_language(Language::from_name("rust")).unwrap();

    let start = Instant::now();
    let mut state = LexState::default();
    for line in &lines {
        let (_tokens, next) = lexer.tokenize_line(line, state);
        state = next;
    }
    let lex_elapsed = start.elapsed();
    println!(
        "lexer: {} lines in {:?} ({:.0} lines/ms)",
        lines.len(),
        lex_elapsed,
        lines.len() as f64 / lex_elapsed.as_secs_f64() / 1000.0
    );

    // ---- Document load ----
    let big_text: String = (0..100_000)
        .map(|i| format!("line {i} with some content here\n"))
        .collect();
    let path = std::env::temp_dir().join("npp-bench-big.txt");
    std::fs::write(&path, &big_text).unwrap();

    let start = Instant::now();
    let mut state = EditorState::load(&path).unwrap();
    let load_elapsed = start.elapsed();
    println!("load: {} lines in {:?}", state.line_count(), load_elapsed);

    // ---- Line access ----
    let start = Instant::now();
    let mut total = 0usize;
    for i in 0..10_000 {
        if let Some(line) = state.line(i) {
            total += line.len();
        }
    }
    let access_elapsed = start.elapsed();
    println!(
        "line(): 10000 calls in {:?} (total {total} bytes)",
        access_elapsed
    );

    // ---- Editing (insert/undo churn) ----
    let start = Instant::now();
    for i in 0..10_000 {
        state.insert_str("x");
        if i % 100 == 0 {
            state.undo();
        }
    }
    let edit_elapsed = start.elapsed();
    println!("edit: 10000 inserts in {:?}", edit_elapsed);

    // ---- Search ----
    let start = Instant::now();
    let opts = npp_core::SearchOptions::default();
    let n = state
        .find_all_in_range("line", &opts, None)
        .map(|m| m.len())
        .unwrap_or(0);
    let search_elapsed = start.elapsed();
    println!("search: {n} matches in {:?}", search_elapsed);

    // ---- Fold indentation scan (was: allocate every line as String) ----
    let start = Instant::now();
    let indents = state.line_indents();
    let indent_elapsed = start.elapsed();
    println!(
        "line_indents: {} lines in {:?} (no per-line String alloc)",
        indents.len(),
        indent_elapsed
    );

    // Old approach (baseline): materialize every line as a String.
    let start = Instant::now();
    let texts: Vec<String> = (0..state.line_count())
        .map(|line| state.line(line).unwrap_or_default())
        .collect();
    let text_elapsed = start.elapsed();
    println!(
        "old line-strings: {} lines in {:?} ({} bytes allocated)",
        texts.len(),
        text_elapsed,
        texts.iter().map(|s| s.len()).sum::<usize>()
    );

    let _ = std::fs::remove_file(&path);
}
