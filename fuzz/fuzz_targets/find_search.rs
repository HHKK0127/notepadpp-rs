#![no_main]

use libfuzzer_sys::fuzz_target;
use npp_core::find::{find_all, find_next, replace_all, SearchOptions};

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    if input.len() > 4096 {
        return;
    }
    let (pattern, text) = input.split_once('\n').unwrap_or(("a", input));
    if pattern.is_empty() || pattern.len() > 64 {
        return;
    }
    let mut opts = SearchOptions::default();
    opts.fold_kana = data.len() % 2 == 0;
    opts.whole_word = data.len() % 3 == 0;
    let range = (data.len() % 5 == 0).then(|| (text.len() / 3, text.len()));
    let _ = find_all(text, pattern, &opts, range);
    let _ = find_next(text, pattern, 0, &opts, range);
    let _ = replace_all(text, pattern, "x", &opts, range);
});
