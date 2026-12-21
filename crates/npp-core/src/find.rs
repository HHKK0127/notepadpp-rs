//! Search and replace engine.
//!
//! Mirrors the search behaviour Notepad++ gets from Scintilla's search API
//! (`ScintillaEditView::find` / `FindReplaceDlg.cpp`): literal or regular
//! expression search, match case, whole word, wrap-around, backward search
//! and "in selection".
//!
//! All offsets in this module are UTF-8 byte offsets into the searched text.

use std::fmt;

use regex::{NoExpand, Regex, RegexBuilder};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Backward,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchOptions {
    pub match_case: bool,
    pub whole_word: bool,
    pub regex: bool,
    pub wrap_around: bool,
    pub search_in_selection: bool,
    pub direction: Direction,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            match_case: false,
            whole_word: false,
            regex: false,
            wrap_around: true,
            search_in_selection: false,
            direction: Direction::Forward,
        }
    }
}

/// A match as a byte range `start..end` in the searched text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindError {
    EmptyPattern,
    InvalidRegex(String),
}

impl fmt::Display for FindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FindError::EmptyPattern => write!(f, "search pattern is empty"),
            FindError::InvalidRegex(msg) => write!(f, "invalid regular expression: {msg}"),
        }
    }
}

impl std::error::Error for FindError {}

fn build_regex(pattern: &str, opts: &SearchOptions) -> Result<Regex, FindError> {
    if pattern.is_empty() {
        return Err(FindError::EmptyPattern);
    }
    let body = if opts.regex {
        pattern.to_owned()
    } else {
        regex::escape(pattern)
    };
    let body = if opts.whole_word {
        format!(r"\b(?:{body})\b")
    } else {
        body
    };
    RegexBuilder::new(&body)
        .case_insensitive(!opts.match_case)
        .multi_line(true)
        .build()
        .map_err(|e| FindError::InvalidRegex(e.to_string()))
}

fn clamp_range(haystack: &str, range: Option<(usize, usize)>) -> (usize, usize) {
    match range {
        Some((start, end)) => {
            let len = haystack.len();
            let start = start.min(len);
            let end = end.min(len).max(start);
            (start, end)
        }
        None => (0, haystack.len()),
    }
}

/// All non-overlapping matches, optionally restricted to a byte `range`.
/// A match found by [`find_in_files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatch {
    pub path: std::path::PathBuf,
    /// 0-based line index within the file.
    pub line: usize,
    /// The matching line's text (truncated for display).
    pub text: String,
}

/// Search every text file under `root` (recursively) for `pattern`.
///
/// `max_files` and `max_results` bound the work; hidden entries and files with
/// NUL bytes (binary) or larger than 5 MB are skipped. Results are ordered by
/// path then line.
pub fn find_in_files(
    root: &std::path::Path,
    pattern: &str,
    opts: &SearchOptions,
    max_files: usize,
    max_results: usize,
) -> Vec<FileMatch> {
    let mut out = Vec::new();
    let mut files = 0usize;
    if pattern.is_empty() {
        return out;
    }
    walk_files(root, &mut |path| {
        if out.len() >= max_results || files >= max_files {
            return false;
        }
        let Ok(meta) = std::fs::metadata(path) else {
            return true;
        };
        if meta.len() > 5 * 1024 * 1024 {
            return true;
        }
        let Ok(bytes) = std::fs::read(path) else {
            return true;
        };
        if bytes.contains(&0) {
            return true;
        }
        files += 1;
        let text = String::from_utf8_lossy(&bytes);
        for (i, line) in text.lines().enumerate() {
            if let Ok(matches) = find_all(line, pattern, opts, None)
                && !matches.is_empty()
            {
                out.push(FileMatch {
                    path: path.to_path_buf(),
                    line: i,
                    text: line.trim_end().chars().take(200).collect(),
                });
                if out.len() >= max_results {
                    return false;
                }
            }
        }
        true
    });
    out
}

/// Depth-first walk of `dir`, calling `visit` for each file. `visit` returns
/// `false` to stop the walk. Hidden entries are skipped.
fn walk_files(dir: &std::path::Path, visit: &mut impl FnMut(&std::path::Path) -> bool) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return true;
    };
    let mut paths: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if !walk_files(&path, visit) {
                return false;
            }
        } else if !visit(&path) {
            return false;
        }
    }
    true
}

pub fn find_all(
    haystack: &str,
    pattern: &str,
    opts: &SearchOptions,
    range: Option<(usize, usize)>,
) -> Result<Vec<Match>, FindError> {
    let re = build_regex(pattern, opts)?;
    let (lo, hi) = clamp_range(haystack, range);
    let slice = &haystack[lo..hi];
    Ok(re
        .find_iter(slice)
        .map(|m| Match {
            start: m.start() + lo,
            end: m.end() + lo,
        })
        .collect())
}

/// Find the next match starting from `from` (a byte offset).
///
/// Forward search finds a match whose start is `>= from`; backward search
/// finds a match whose start is `< from`. If `opts.wrap_around` is set the
/// search wraps to the other end of the range (or the text).
pub fn find_next(
    haystack: &str,
    pattern: &str,
    from: usize,
    opts: &SearchOptions,
    range: Option<(usize, usize)>,
) -> Result<Option<Match>, FindError> {
    let re = build_regex(pattern, opts)?;
    let (lo, hi) = clamp_range(haystack, range);
    let from = from.clamp(lo, hi);
    let slice = &haystack[lo..hi];
    let matches: Vec<Match> = re
        .find_iter(slice)
        .map(|m| Match {
            start: m.start() + lo,
            end: m.end() + lo,
        })
        .collect();
    if matches.is_empty() {
        return Ok(None);
    }
    let found = match opts.direction {
        Direction::Forward => matches
            .iter()
            .copied()
            .find(|m| m.start >= from)
            .or_else(|| {
                if opts.wrap_around {
                    matches.first().copied()
                } else {
                    None
                }
            }),
        Direction::Backward => matches
            .iter()
            .rev()
            .copied()
            .find(|m| m.start < from)
            .or_else(|| {
                if opts.wrap_around {
                    matches.last().copied()
                } else {
                    None
                }
            }),
    };
    Ok(found)
}

/// Replace every match (optionally restricted to `range`).
///
/// In literal mode the replacement is inserted verbatim; in regex mode
/// `$1` / `${name}` capture references are expanded.
pub fn replace_all(
    haystack: &str,
    pattern: &str,
    replacement: &str,
    opts: &SearchOptions,
    range: Option<(usize, usize)>,
) -> Result<(String, usize), FindError> {
    let re = build_regex(pattern, opts)?;
    let (lo, hi) = clamp_range(haystack, range);
    let slice = &haystack[lo..hi];
    let count = re.find_iter(slice).count();
    let replaced = if opts.regex {
        re.replace_all(slice, replacement).into_owned()
    } else {
        re.replace_all(slice, NoExpand(replacement)).into_owned()
    };
    let mut out = String::with_capacity(haystack.len() - slice.len() + replaced.len());
    out.push_str(&haystack[..lo]);
    out.push_str(&replaced);
    out.push_str(&haystack[hi..]);
    Ok((out, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> SearchOptions {
        SearchOptions::default()
    }

    #[test]
    fn literal_case_insensitive_and_sensitive() {
        let text = "Hello hello HELLO";
        let all = find_all(text, "hello", &opts(), None).unwrap();
        assert_eq!(all.len(), 3);
        let mut o = opts();
        o.match_case = true;
        let all = find_all(text, "hello", &o, None).unwrap();
        assert_eq!(all, vec![Match { start: 6, end: 11 }]);
    }

    #[test]
    fn whole_word_only_matches_whole_words() {
        let mut o = opts();
        o.whole_word = true;
        let all = find_all("cat scatter cat_x cat", "cat", &o, None).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].start, all[1].start), (0, 18));
    }

    #[test]
    fn regex_search_and_replace() {
        let mut o = opts();
        o.regex = true;
        let all = find_all("a1 b22 c333", r"\d+", &o, None).unwrap();
        assert_eq!(all.len(), 3);
        let (out, count) = replace_all("a1 b22", r"(\d+)", "[$1]", &o, None).unwrap();
        assert_eq!(out, "a[1] b[22]");
        assert_eq!(count, 2);
    }

    #[test]
    fn literal_replacement_is_not_expanded() {
        let (out, count) = replace_all("a b", "b", "$1\\n", &opts(), None).unwrap();
        assert_eq!(out, "a $1\\n");
        assert_eq!(count, 1);
    }

    #[test]
    fn forward_and_backward_with_wrap() {
        let text = "one two one two";
        let mut o = opts();
        let m = find_next(text, "one", 1, &o, None).unwrap().unwrap();
        assert_eq!(m.start, 8); // wraps around
        o.direction = Direction::Backward;
        let m = find_next(text, "one", 8, &o, None).unwrap().unwrap();
        assert_eq!(m.start, 0);
        let m = find_next(text, "one", 0, &o, None).unwrap().unwrap();
        assert_eq!(m.start, 8); // wraps backward
        o.wrap_around = false;
        assert!(find_next(text, "one", 0, &o, None).unwrap().is_none());
    }

    #[test]
    fn search_in_selection_range() {
        let text = "foo bar foo";
        let m = find_next(text, "foo", 0, &opts(), Some((4, 11))).unwrap();
        assert_eq!(m.unwrap().start, 8);
    }

    #[test]
    fn errors() {
        assert_eq!(
            find_all("abc", "", &opts(), None),
            Err(FindError::EmptyPattern)
        );
        let mut o = opts();
        o.regex = true;
        assert!(matches!(
            find_all("abc", "(", &o, None),
            Err(FindError::InvalidRegex(_))
        ));
    }

    #[test]
    fn find_in_files_walks_directory() {
        let dir = std::env::temp_dir().join(format!("npp-fif-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), "hello\nworld\n").unwrap();
        std::fs::write(dir.join("sub/b.txt"), "HELLO\n").unwrap();
        std::fs::write(dir.join("bin.dat"), [0u8, 1, 2]).unwrap();
        let opts = SearchOptions::default();
        let matches = find_in_files(&dir, "hello", &opts, 100, 100);
        assert_eq!(matches.len(), 2, "{matches:?}");
        assert!(
            matches
                .iter()
                .all(|m| m.path.to_string_lossy().ends_with(".txt"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
