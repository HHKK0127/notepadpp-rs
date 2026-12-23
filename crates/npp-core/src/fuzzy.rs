//! Fuzzy matching for autocomplete and pickers.
//!
//! Ported from Microsoft's `edit` (`crates/edit/src/fuzzy.rs`, MIT License,
//! Copyright (c) Microsoft Corporation), which follows VS Code's
//! `fuzzyScorer.ts`. <https://github.com/microsoft/edit>
//!
//! [`score_fuzzy`] scores how well a `needle` matches a `haystack` and returns
//! the matched character positions, so a caller can rank candidates and
//! highlight the matched characters. The score rewards matches at the start of
//! a word, after a separator, on a case change (camelCase) and in a run.

/// A score of 0 means "no match".
const NO_MATCH: i32 = 0;

/// Score how well `needle` matches `haystack` and return the matched
/// character positions (ascending).
///
/// When `allow_non_contiguous_matches` is `false`, the needle must appear as a
/// contiguous substring; otherwise its characters may be spread out. A return
/// of `(0, _)` means no match.
pub fn score_fuzzy(
    haystack: &str,
    needle: &str,
    allow_non_contiguous_matches: bool,
) -> (i32, Vec<usize>) {
    if haystack.is_empty() || needle.is_empty() {
        return (NO_MATCH, Vec::new());
    }
    let target: Vec<char> = haystack.chars().collect();
    let query: Vec<char> = needle.chars().collect();
    if target.len() < query.len() {
        return (NO_MATCH, Vec::new());
    }
    let target_lower: Vec<char> = target.iter().map(|&c| fold(c)).collect();
    let query_lower: Vec<char> = query.iter().map(|&c| fold(c)).collect();

    let area = query.len() * target.len();
    let mut scores = vec![0i32; area];
    let mut matches = vec![0i32; area];

    // Build the scorer matrix: score each query char against each target char,
    // keeping the best score so far and the length of the current run.
    for qi in 0..query.len() {
        let row = qi * target.len();
        let prev_row = if qi > 0 { (qi - 1) * target.len() } else { 0 };
        for ti in 0..target.len() {
            let cur = row + ti;
            let diag = if qi > 0 && ti > 0 {
                prev_row + ti - 1
            } else {
                0
            };
            let left_score = if ti > 0 { scores[cur - 1] } else { 0 };
            let diag_score = if qi > 0 && ti > 0 { scores[diag] } else { 0 };
            let run_len = if qi > 0 && ti > 0 { matches[diag] } else { 0 };

            // Past the first query char, only continue a match that the previous
            // query char already scored (keeps the query in sequence).
            let score = if diag_score == 0 && qi != 0 {
                0
            } else {
                compute_char_score(
                    query[qi],
                    query_lower[qi],
                    if ti != 0 { Some(target[ti - 1]) } else { None },
                    target[ti],
                    target_lower[ti],
                    run_len,
                )
            };

            let valid = score != 0 && diag_score + score >= left_score;
            if valid
                && (allow_non_contiguous_matches
                    || qi > 0
                    || target_lower[ti..].starts_with(&query_lower))
            {
                matches[cur] = run_len + 1;
                scores[cur] = diag_score + score;
            } else {
                matches[cur] = NO_MATCH;
                scores[cur] = left_score;
            }
        }
    }

    // Walk back from the bottom-right to recover the matched positions.
    let mut positions = Vec::new();
    let mut qi = query.len() - 1;
    let mut ti = target.len() - 1;
    loop {
        let cur = qi * target.len() + ti;
        if matches[cur] == NO_MATCH {
            if ti == 0 {
                break;
            }
            ti -= 1;
        } else {
            positions.push(ti);
            if qi == 0 || ti == 0 {
                break;
            }
            qi -= 1;
            ti -= 1;
        }
    }
    positions.reverse();
    (scores[area - 1], positions)
}

/// Score how well `needle` matches `haystack`, requiring a contiguous match.
/// A value of 0 means no match.
pub fn score(haystack: &str, needle: &str) -> i32 {
    score_fuzzy(haystack, needle, false).0
}

/// Score one query char against one target char.
fn compute_char_score(
    query: char,
    query_lower: char,
    target_prev: Option<char>,
    target_curr: char,
    target_curr_lower: char,
    run_len: i32,
) -> i32 {
    if !consider_as_equal(query_lower, target_curr_lower) {
        return 0;
    }

    // Character match.
    let mut score = 1;
    // Consecutive run.
    if run_len > 0 {
        score += run_len * 5;
    }
    // Same case.
    if query == target_curr {
        score += 1;
    }

    match target_prev {
        Some(prev) => {
            let separator_bonus = score_separator_at_pos(prev);
            if separator_bonus > 0 {
                score += separator_bonus;
            } else if target_curr != target_curr_lower && run_len == 0 {
                // Inside a word on a case change (camelCase), only when not in
                // a run (`NPE` => NullPointerException scores, `HTTP` does not).
                score += 2;
            }
        }
        // Start of word.
        None => score += 8,
    }
    score
}

/// Whether two folded chars are equal, treating `/` and `\` as the same.
fn consider_as_equal(a: char, b: char) -> bool {
    a == b || (a == '/' && b == '\\') || (a == '\\' && b == '/')
}

/// Bonus for a match that follows `ch`.
fn score_separator_at_pos(ch: char) -> i32 {
    match ch {
        '/' | '\\' => 5,                               // prefer path separators
        '_' | '-' | '.' | ' ' | '\'' | '"' | ':' => 4, // over other separators
        _ => 0,
    }
}

/// Fold one character to lower case, keeping one char per char so positions
/// line up.
fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_inputs_do_not_match() {
        assert_eq!(score("", "a"), 0);
        assert_eq!(score("abc", ""), 0);
        assert_eq!(score("ab", "abc"), 0);
    }

    #[test]
    fn contiguous_match_scores() {
        assert!(score("hello", "hell") > 0);
        assert_eq!(score("hello", "xyz"), 0);
        // Prefix matches score higher than interior matches.
        assert!(score("hello", "he") > score("othello", "he"));
    }

    #[test]
    fn camel_case_and_separators_score_higher() {
        // A match at the start of a word beats the same match inside a word.
        assert!(score("abcx", "abc") > score("xabc", "abc"));
        // A camelCase boundary beats a plain interior character.
        let camel = score_fuzzy("foobarBaz", "b", true).0;
        let flat = score_fuzzy("foobarbaz", "b", true).0;
        assert!(camel > flat, "camel={camel} flat={flat}");
        // `_` is a separator, so the `b` scores a boundary bonus.
        let snake = score_fuzzy("foo_bar", "fb", true).0;
        let flat2 = score_fuzzy("foobar", "fb", true).0;
        assert!(snake > flat2, "snake={snake} flat={flat2}");
    }

    #[test]
    fn non_contiguous_when_allowed() {
        assert_eq!(score("abc", "ac"), 0);
        assert!(score_fuzzy("abc", "ac", true).0 > 0);
    }

    #[test]
    fn positions_are_ascending_and_in_range() {
        let (score, positions) = score_fuzzy("NullPointerException", "NPE", true);
        assert!(score > 0);
        assert!(!positions.is_empty());
        assert!(positions.windows(2).all(|w| w[0] < w[1]));
        assert!(positions.iter().all(|&p| p < "NullPointerException".len()));
    }

    #[test]
    fn path_separators_are_interchangeable() {
        // The contiguity check compares raw chars, so this needs spread mode.
        assert!(score_fuzzy("a/b", "a\\b", true).0 > 0);
        assert!(score_fuzzy("a\\b", "a/b", true).0 > 0);
    }
}
