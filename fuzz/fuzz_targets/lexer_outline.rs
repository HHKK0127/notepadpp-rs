#![no_main]

use libfuzzer_sys::fuzz_target;
use npp_core::{Language, LexState, Lexer, outline};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if text.len() > 8192 {
        return;
    }
    for name in ["cpp", "python", "rust", "markdown", "sql", "js"] {
        let lang = Language::from_name(name);
        let _ = outline(text, lang);
    }
    if let Some(lexer) = Lexer::for_language(Language::from_name("rust")) {
        let mut state = LexState::default();
        for line in text.lines() {
            let (_tokens, next) = lexer.tokenize_line(line, state);
            state = next;
        }
    }
});
