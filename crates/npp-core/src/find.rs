//! Search and replace engine.
//!
//! Mirrors the search behaviour Notepad++ gets from Scintilla's search API
//! (`ScintillaEditView::find` / `FindReplaceDlg.cpp`): literal or regular
//! expression search, match case, whole word, wrap-around, backward search
//! and "in selection".
//!
//! All offsets in this module are UTF-8 byte offsets into the searched text.

use std::fmt;

use regex::{Regex, RegexBuilder};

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
    /// Fold kana (katakana/hiragana), full/half-width and case before matching
    /// (literal search only). A romaji query also matches its kana reading
    /// (`ringo` finds リンゴ). Ignored when `regex` is set.
    pub fold_kana: bool,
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
            fold_kana: false,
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
    // Note: whole-word is NOT applied here via regex wrapping.  The `regex`
    // crate does not support lookahead/lookbehind, and `\b` uses Unicode
    // word boundaries that don't match between CJK characters (they are all
    // word characters).  Instead, [`is_whole_word_match`] is applied after
    // the regex match to do a character-class boundary check.
    RegexBuilder::new(&body)
        .case_insensitive(!opts.match_case)
        .multi_line(true)
        .build()
        .map_err(|e| FindError::InvalidRegex(e.to_string()))
}

/// Whether `(start, end)` is a whole-word match in `text`: the characters
/// immediately before and after the match must not be word characters
/// (alphanumeric or `_`).  This works for CJK text where CJK characters
/// are word characters (`\w`), so boundaries appear at punctuation,
/// whitespace and string edges — not between CJK characters.
fn is_whole_word_match(text: &str, start: usize, end: usize) -> bool {
    let is_word_char = |c: char| c.is_alphanumeric() || c == '_';
    let left_ok = start == 0 || !text[..start].chars().next_back().is_some_and(is_word_char);
    let right_ok = end >= text.len() || !text[end..].chars().next().is_some_and(is_word_char);
    left_ok && right_ok
}

/// Literal matches using kana/width/case folding (see [`crate::kana`]).
/// Offsets in the returned [`Match`]es are byte offsets into the full
/// `haystack`; when `range` is given only matches contained in that range are
/// returned. Whole-word boundaries are always evaluated against the full
/// document, so a range edge is not mistaken for a document edge.
fn folded_matches(
    haystack: &str,
    pattern: &str,
    opts: &SearchOptions,
    range: Option<(usize, usize)>,
) -> Vec<Match> {
    let (lo, hi) = clamp_range(haystack, range);
    let (folded, offsets) = crate::kana::fold_with_offsets(haystack);
    // A romaji query may also match its kana reading; try each needle.
    let needles: Vec<Vec<char>> = crate::kana::needles(pattern)
        .into_iter()
        .map(|n| n.chars().collect::<Vec<char>>())
        .filter(|n| !n.is_empty())
        .collect();
    if needles.is_empty() {
        return Vec::new();
    }
    let hay: Vec<char> = folded.chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out: Vec<Match> = Vec::new();
    for needle in &needles {
        let n = needle.len();
        if n > hay.len() {
            continue;
        }
        let mut i = 0;
        while i + n <= hay.len() {
            if hay[i..i + n] == needle[..] {
                let start = offsets[i];
                let end = offsets[i + n];
                let in_range = start >= lo && end <= hi;
                let boundary_ok = !opts.whole_word
                    || ((i == 0 || !is_word(hay[i - 1]))
                        && (i + n == hay.len() || !is_word(hay[i + n])));
                if in_range && boundary_ok {
                    out.push(Match { start, end });
                }
                i += n;
            } else {
                i += 1;
            }
        }
    }
    out.sort_by_key(|m| (m.start, m.end));
    out.dedup();
    out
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

/// A match found by [`find_in_files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatch {
    pub path: std::path::PathBuf,
    /// 0-based line index within the file.
    pub line: usize,
    /// The matching line's text (truncated for display).
    pub text: String,
}

/// One file changed by [`replace_in_files_filtered_with_options`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileReplace {
    pub path: std::path::PathBuf,
    pub count: usize,
}

/// Outcome of a Replace in Files run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplaceInFilesResult {
    /// Files whose contents were rewritten, with the number of replacements.
    pub files: Vec<FileReplace>,
    /// Total number of replaced occurrences across all files.
    pub total: usize,
    /// Files whose replacement could not be written (e.g. permission errors,
    /// lossy/fallback encoding) or was refused to avoid corrupting bytes.
    pub failed: Vec<std::path::PathBuf>,
    /// True when the walk stopped at `max_files` with files left unprocessed.
    pub truncated: bool,
}

/// Find in Files traversal options (`isRecursive` / `isInHiddenDir` in upstream).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalkOptions {
    /// Descend into sub-folders.
    pub recursive: bool,
    /// Include hidden files and folders (dot-prefixed names).
    pub include_hidden: bool,
}

impl Default for WalkOptions {
    fn default() -> Self {
        Self {
            recursive: true,
            include_hidden: false,
        }
    }
}

impl WalkOptions {
    /// Whether a path relative to the search root passes the walk options.
    pub fn allows_relative_path(&self, relative: &std::path::Path) -> bool {
        let mut components = 0usize;
        for component in relative.components() {
            let name = component.as_os_str().to_string_lossy();
            components += 1;
            // VCS directories are always skipped by `walk_files`.
            if matches!(name.as_ref(), ".git" | ".svn" | ".hg" | ".bzr") {
                return false;
            }
            if !self.include_hidden && name.starts_with('.') {
                return false;
            }
        }
        self.recursive || components <= 1
    }
}

/// Find in Files include/exclude filter parsed from the dialog filter text.
///
/// Mirrors upstream `matchInList` / `matchInExcludeDirList`
/// (`PowerEditor/src/MISC/Common/Common.cpp:1085-1123`): space-separated
/// filename wildcards; a leading `!` excludes, `!\name` excludes a first-level
/// directory, and `!+\name` excludes matching directories at any depth.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileFilter {
    includes: Vec<String>,
    excludes: Vec<String>,
    excluded_dirs: Vec<String>,
    recursive_excluded_dirs: Vec<String>,
}

impl FileFilter {
    /// Parse a filter expression (empty = all files).
    pub fn parse(spec: &str) -> Self {
        let mut filter = Self::default();
        for token in spec.split_whitespace() {
            if token.is_empty() {
                continue;
            }
            if let Some(rest) = token.strip_prefix('!') {
                if let Some(rec) = rest.strip_prefix('+') {
                    if let Some(dir) = rec.strip_prefix('\\').or_else(|| rec.strip_prefix('/'))
                        && !dir.is_empty()
                    {
                        filter.recursive_excluded_dirs.push(dir.to_string());
                    } else {
                        filter.excludes.push(rest.to_string());
                    }
                } else if let Some(dir) = rest.strip_prefix('\\').or_else(|| rest.strip_prefix('/'))
                    && !dir.is_empty()
                {
                    filter.excluded_dirs.push(dir.to_string());
                } else {
                    filter.excludes.push(rest.to_string());
                }
            } else {
                filter.includes.push(token.to_string());
            }
        }
        let has_exclusions = !filter.excludes.is_empty()
            || !filter.excluded_dirs.is_empty()
            || !filter.recursive_excluded_dirs.is_empty();
        if filter.includes.is_empty() && has_exclusions {
            filter.includes.push("*.*".to_string());
        }
        filter
    }

    /// Whether a path relative to the search root passes the filters.
    pub fn allows_relative_path(&self, relative: &std::path::Path) -> bool {
        let mut level = 0usize;
        let mut components = relative.components().peekable();
        while let Some(component) = components.next() {
            let name = component.as_os_str().to_string_lossy();
            if components.peek().is_some() {
                level += 1;
                if self.excludes_dir_name(&name, level) {
                    return false;
                }
            } else {
                return self.allows_file_name(&name);
            }
        }
        true
    }

    /// Whether `name` passes the include/exclude patterns.
    pub fn allows_file_name(&self, name: &str) -> bool {
        if self.excludes.iter().any(|p| wildcard_match(name, p)) {
            return false;
        }
        if self.includes.is_empty() && self.excludes.is_empty() {
            return true;
        }
        self.includes.iter().any(|p| wildcard_match(name, p))
    }

    fn excludes_dir_name(&self, name: &str, level: usize) -> bool {
        if self
            .recursive_excluded_dirs
            .iter()
            .any(|p| wildcard_match(name, p))
        {
            return true;
        }
        level <= 1 && self.excluded_dirs.iter().any(|p| wildcard_match(name, p))
    }
}

/// Case-insensitive `*` / `?` wildcard match for a single file or folder name.
fn wildcard_match(name: &str, pattern: &str) -> bool {
    if pattern == "*" || pattern == "*.*" {
        return true;
    }
    let name: Vec<char> = name.to_lowercase().chars().collect();
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let (mut ni, mut pi) = (0usize, 0usize);
    let (mut star, mut mark) = (None, 0usize);
    while ni < name.len() {
        if pi < pattern.len() && (pattern[pi] == '?' || pattern[pi] == name[ni]) {
            ni += 1;
            pi += 1;
        } else if pi < pattern.len() && pattern[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(star_pos) = star {
            pi = star_pos + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }
    pi == pattern.len()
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
    find_in_files_filtered(
        root,
        pattern,
        opts,
        &FileFilter::default(),
        max_files,
        max_results,
    )
}

/// Like [`find_in_files`], restricted by a [`FileFilter`].
pub fn find_in_files_filtered(
    root: &std::path::Path,
    pattern: &str,
    opts: &SearchOptions,
    filters: &FileFilter,
    max_files: usize,
    max_results: usize,
) -> Vec<FileMatch> {
    find_in_files_filtered_with_options(
        root,
        pattern,
        opts,
        filters,
        WalkOptions::default(),
        max_files,
        max_results,
    )
}

/// Like [`find_in_files_filtered`] with traversal options.
pub fn find_in_files_filtered_with_options(
    root: &std::path::Path,
    pattern: &str,
    opts: &SearchOptions,
    filters: &FileFilter,
    walk: WalkOptions,
    max_files: usize,
    max_results: usize,
) -> Vec<FileMatch> {
    let mut out = Vec::new();
    let mut files = 0usize;
    if pattern.is_empty() {
        return out;
    }
    walk_files(root, filters, walk, &mut |path| {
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
        let detected = crate::encoding::detect_encoding(&bytes);
        let is_utf16 = matches!(
            detected,
            crate::encoding::Encoding::Utf16Le | crate::encoding::Encoding::Utf16Be
        );
        if bytes.contains(&0) && !is_utf16 {
            return true;
        }
        files += 1;
        let doc = crate::document::Document::from_bytes(&bytes);
        for (i, line) in doc.text().lines().enumerate() {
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

/// Replace every match in text files under `root`.
///
/// Mirrors upstream `Notepad_plus::replaceInFilelist`: files matching the
/// filters and walk options are decoded with their detected encoding and EOL,
/// rewritten atomically only when at least one match was replaced, and paths
/// in `skip_paths` (normally open editor tabs handled in memory) are left
/// untouched. Binary files, files larger than 5 MB and unreadable files are
/// skipped like [`find_in_files`]. Invalid patterns return [`FindError`].
#[allow(clippy::too_many_arguments)]
pub fn replace_in_files_filtered_with_options(
    root: &std::path::Path,
    pattern: &str,
    replacement: &str,
    opts: &SearchOptions,
    filters: &FileFilter,
    walk: WalkOptions,
    skip_paths: &[std::path::PathBuf],
    max_files: usize,
) -> Result<ReplaceInFilesResult, FindError> {
    // Validate the pattern even when no file matches the filters.
    replace_all("", pattern, replacement, opts, None)?;
    let mut result = ReplaceInFilesResult::default();
    if pattern.is_empty() {
        return Err(FindError::EmptyPattern);
    }
    let skip: std::collections::HashSet<std::path::PathBuf> = skip_paths
        .iter()
        .map(|path| normalized_path(path))
        .collect();
    let mut files = 0usize;
    walk_files(root, filters, walk, &mut |path| {
        if !skip.is_empty() && skip.contains(&normalized_path(path)) {
            return true;
        }
        if files >= max_files {
            result.truncated = true;
            return false;
        }
        if replace_candidate_file(path, pattern, replacement, opts, &mut result) {
            files += 1;
        }
        true
    });
    Ok(result)
}

/// Like [`replace_in_files_filtered_with_options`] but over an explicit file
/// list (Project Panel files).
pub fn replace_in_files_list(
    paths: &[std::path::PathBuf],
    pattern: &str,
    replacement: &str,
    opts: &SearchOptions,
    skip_paths: &[std::path::PathBuf],
    max_files: usize,
) -> Result<ReplaceInFilesResult, FindError> {
    replace_all("", pattern, replacement, opts, None)?;
    if pattern.is_empty() {
        return Err(FindError::EmptyPattern);
    }
    let skip: std::collections::HashSet<std::path::PathBuf> = skip_paths
        .iter()
        .map(|path| normalized_path(path))
        .collect();
    let mut result = ReplaceInFilesResult::default();
    let mut files = 0usize;
    for path in paths {
        if !skip.is_empty() && skip.contains(&normalized_path(path)) {
            continue;
        }
        if files >= max_files {
            result.truncated = true;
            break;
        }
        if replace_candidate_file(path, pattern, replacement, opts, &mut result) {
            files += 1;
        }
    }
    Ok(result)
}

/// Validate and replace in one candidate file. Returns `true` when the file
/// passed the searchable-file checks (whether or not anything was replaced).
fn replace_candidate_file(
    path: &std::path::Path,
    pattern: &str,
    replacement: &str,
    opts: &SearchOptions,
    result: &mut ReplaceInFilesResult,
) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.len() > 5 * 1024 * 1024 {
        return false;
    }
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let detected = crate::encoding::detect_encoding(&bytes);
    let is_utf16 = matches!(
        detected,
        crate::encoding::Encoding::Utf16Le | crate::encoding::Encoding::Utf16Be
    );
    if bytes.contains(&0) && !is_utf16 {
        return false;
    }
    let Ok(mut doc) = crate::document::Document::load(path) else {
        return false;
    };
    let old_line_endings = doc.line_endings().to_vec();
    let Ok((new_text, count)) = replace_all(doc.text(), pattern, replacement, opts, None) else {
        return false;
    };
    if count == 0 {
        return true;
    }
    let newline_count = new_text.bytes().filter(|&b| b == b'\n').count();
    doc.set_text(new_text);
    // Keep mixed EOLs when replacements do not change the line count.
    if old_line_endings.len() == newline_count {
        doc.set_line_endings(old_line_endings);
    }
    // Refuse rewrites that would silently change encoding or discard bytes
    // that could not be decoded.
    if doc.would_fallback_to_utf8() || doc.was_decoded_lossily() {
        result.failed.push(path.to_path_buf());
        return true;
    }
    match doc.save_to(path) {
        Ok(()) => {
            result.total += count;
            result.files.push(FileReplace {
                path: path.to_path_buf(),
                count,
            });
        }
        Err(_) => result.failed.push(path.to_path_buf()),
    }
    true
}

/// Search an explicit list of files (Project Panel files) for `pattern`.
pub fn find_in_files_list(
    paths: &[std::path::PathBuf],
    pattern: &str,
    opts: &SearchOptions,
    max_files: usize,
    max_results: usize,
) -> Vec<FileMatch> {
    let mut out = Vec::new();
    if pattern.is_empty() {
        return out;
    }
    let mut files = 0usize;
    for path in paths {
        if out.len() >= max_results || files >= max_files {
            break;
        }
        let Ok(meta) = std::fs::metadata(path) else {
            continue;
        };
        if meta.len() > 5 * 1024 * 1024 {
            continue;
        }
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let detected = crate::encoding::detect_encoding(&bytes);
        let is_utf16 = matches!(
            detected,
            crate::encoding::Encoding::Utf16Le | crate::encoding::Encoding::Utf16Be
        );
        if bytes.contains(&0) && !is_utf16 {
            continue;
        }
        files += 1;
        let doc = crate::document::Document::from_bytes(&bytes);
        for (i, line) in doc.text().lines().enumerate() {
            if let Ok(matches) = find_all(line, pattern, opts, None)
                && !matches.is_empty()
            {
                out.push(FileMatch {
                    path: path.to_path_buf(),
                    line: i,
                    text: line.trim_end().chars().take(200).collect(),
                });
                if out.len() >= max_results {
                    break;
                }
            }
        }
    }
    out
}

fn normalized_path(path: &std::path::Path) -> std::path::PathBuf {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// Depth-first walk of `dir`, calling `visit` for each file. `visit` returns
/// `false` to stop the walk. Hidden entries and VCS directories are skipped.
/// Symlinks are followed but a visited-inode set prevents infinite loops.
fn walk_files(
    dir: &std::path::Path,
    filters: &FileFilter,
    walk: WalkOptions,
    visit: &mut impl FnMut(&std::path::Path) -> bool,
) -> bool {
    walk_files_inner(
        dir,
        filters,
        walk,
        visit,
        &mut std::collections::HashSet::new(),
        0,
        0,
    )
}

fn walk_files_inner(
    dir: &std::path::Path,
    filters: &FileFilter,
    walk: WalkOptions,
    visit: &mut impl FnMut(&std::path::Path) -> bool,
    visited: &mut std::collections::HashSet<std::path::PathBuf>,
    depth: usize,
    level: usize,
) -> bool {
    const MAX_DEPTH: usize = 64;

    if depth >= MAX_DEPTH {
        return true;
    }

    // Canonical paths resolve symlinks and uniquely identify directories on
    // every platform (Windows has no stable device/inode pair in std).
    if let Ok(key) = std::fs::canonicalize(dir)
        && !visited.insert(key)
    {
        return true;
    }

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
        // Skip `.` / `..` and VCS metadata.
        if name == "."
            || name == ".."
            || name == ".git"
            || name == ".svn"
            || name == ".hg"
            || name == ".bzr"
        {
            continue;
        }
        if !walk.include_hidden && name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if !walk.recursive {
                continue;
            }
            let child_level = level + 1;
            if filters.excludes_dir_name(&name, child_level) {
                continue;
            }
            if !walk_files_inner(&path, filters, walk, visit, visited, depth + 1, child_level) {
                return false;
            }
        } else if filters.allows_file_name(&name) && !visit(&path) {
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
    let (lo, hi) = clamp_range(haystack, range);
    if opts.fold_kana && !opts.regex {
        if pattern.is_empty() {
            return Err(FindError::EmptyPattern);
        }
        return Ok(folded_matches(haystack, pattern, opts, range));
    }
    let re = build_regex(pattern, opts)?;
    let slice = &haystack[lo..hi];
    Ok(re
        .find_iter(slice)
        .filter(|m| !opts.whole_word || is_whole_word_match(haystack, m.start() + lo, m.end() + lo))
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
    let (lo, hi) = clamp_range(haystack, range);
    let from = from.clamp(lo, hi);
    let matches: Vec<Match> = if opts.fold_kana && !opts.regex {
        if pattern.is_empty() {
            return Err(FindError::EmptyPattern);
        }
        folded_matches(haystack, pattern, opts, range)
    } else {
        let re = build_regex(pattern, opts)?;
        let slice = &haystack[lo..hi];
        re.find_iter(slice)
            .filter(|m| {
                !opts.whole_word || is_whole_word_match(haystack, m.start() + lo, m.end() + lo)
            })
            .map(|m| Match {
                start: m.start() + lo,
                end: m.end() + lo,
            })
            .collect()
    };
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
    let (lo, hi) = clamp_range(haystack, range);
    if opts.fold_kana && !opts.regex {
        if pattern.is_empty() {
            return Err(FindError::EmptyPattern);
        }
        let matches = folded_matches(haystack, pattern, opts, range);
        let count = matches.len();
        let mut replaced = String::with_capacity(hi - lo);
        let mut last = lo;
        for m in &matches {
            // Guard against overlapping matches where `last` has already
            // passed `m.start` (can happen when folded matches share a
            // starting position with different lengths).
            let start = last.max(m.start);
            replaced.push_str(&haystack[last..start]);
            replaced.push_str(replacement);
            last = m.end.max(start);
        }
        replaced.push_str(&haystack[last..hi]);
        let mut out = String::with_capacity(haystack.len() - (hi - lo) + replaced.len());
        out.push_str(&haystack[..lo]);
        out.push_str(&replaced);
        out.push_str(&haystack[hi..]);
        return Ok((out, count));
    }
    let re = build_regex(pattern, opts)?;
    let slice = &haystack[lo..hi];
    let matches: Vec<regex::Match> = if opts.whole_word {
        re.find_iter(slice)
            .filter(|m| is_whole_word_match(haystack, m.start() + lo, m.end() + lo))
            .collect()
    } else {
        re.find_iter(slice).collect()
    };
    let count = matches.len();
    if count == 0 {
        return Ok((haystack.to_string(), 0));
    }
    let mut replaced = String::with_capacity(slice.len());
    let mut last = 0usize;
    for m in &matches {
        let start = last.max(m.start());
        replaced.push_str(&slice[last..start]);
        if opts.regex {
            // Expand capture references against the original match context so
            // look-around/word-boundary patterns stay valid.
            let mut seg = String::new();
            let caps = re
                .captures_at(slice, m.start())
                .ok_or(FindError::EmptyPattern)?;
            if caps.get(0).map(|c| c.end()) != Some(m.end()) {
                let lone = re
                    .captures(&slice[m.start()..m.end()])
                    .ok_or(FindError::EmptyPattern)?;
                lone.expand(replacement, &mut seg);
            } else {
                caps.expand(replacement, &mut seg);
            }
            replaced.push_str(&seg);
        } else {
            replaced.push_str(replacement);
        }
        last = m.end();
    }
    replaced.push_str(&slice[last..]);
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
    fn regex_replace_preserves_boundary_context() {
        let mut o = opts();
        o.regex = true;
        let (out, n) = replace_all("xfoo", r"\Bfoo", "Z", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("xZ", 1));
        let (out, n) = replace_all("food", r"foo\B", "Z", &o, None).unwrap();
        assert_eq!((out.as_str(), n), ("Zd", 1));
    }

    #[test]
    fn folds_kana_width_and_romaji() {
        let mut o = opts();
        o.fold_kana = true;
        let text = "リンゴを買う\nみかん";
        // Hiragana, katakana, romaji and case all match.
        for q in ["りんご", "リンゴ", "ringo", "RINGO"] {
            let m = find_all(text, q, &o, None).unwrap();
            assert_eq!(m.len(), 1, "{q}: {m:?}");
            assert_eq!(&text[m[0].start..m[0].end], "リンゴ", "{q}");
        }
        // Full/half-width folding.
        let m = find_all("ＡＢＣ", "abc", &o, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(&"ＡＢＣ"[m[0].start..m[0].end], "ＡＢＣ");
    }

    #[test]
    fn folded_find_next_moves_forward() {
        let mut o = opts();
        o.fold_kana = true;
        let text = "すし\nスシ";
        let m = find_next(text, "sushi", 0, &o, None).unwrap().unwrap();
        assert_eq!(&text[m.start..m.end], "すし");
        let m2 = find_next(text, "sushi", m.end, &o, None).unwrap().unwrap();
        assert_eq!(&text[m2.start..m2.end], "スシ");
    }

    #[test]
    fn folded_replace_replaces_the_original_text() {
        let mut o = opts();
        o.fold_kana = true;
        let (out, n) = replace_all("リンゴとりんご", "ringo", "apple", &o, None).unwrap();
        assert_eq!(n, 2);
        assert_eq!(out, "appleとapple");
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
    fn whole_word_boundaries_use_the_full_document_at_range_edges() {
        let mut o = opts();
        o.whole_word = true;
        // Range (0, 3) selects "foo" inside "foobar": it is not a whole word.
        assert!(
            find_all("foobar foo", "foo", &o, Some((0, 3)))
                .unwrap()
                .is_empty()
        );
        assert!(
            find_next("foobar foo", "foo", 0, &o, Some((0, 3)))
                .unwrap()
                .is_none()
        );
        let (out, n) = replace_all("foobar foo", "foo", "x", &o, Some((0, 3))).unwrap();
        assert_eq!((out.as_str(), n), ("foobar foo", 0));

        // Same through the folded-kana path.
        o.fold_kana = true;
        assert!(
            find_all("foobar foo", "foo", &o, Some((0, 3)))
                .unwrap()
                .is_empty()
        );
        assert!(
            find_next("foobar foo", "foo", 0, &o, Some((0, 3)))
                .unwrap()
                .is_none()
        );
        let (out, n) = replace_all("foobar foo", "foo", "x", &o, Some((0, 3))).unwrap();
        assert_eq!((out.as_str(), n), ("foobar foo", 0));

        // A non-word character outside the range still forms a boundary.
        o.fold_kana = false;
        let all = find_all("foo bar", "foo", &o, Some((0, 3))).unwrap();
        assert_eq!(all, vec![Match { start: 0, end: 3 }]);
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
    fn find_in_files_decodes_utf16_and_latin1() {
        use crate::encoding::{Encoding, encode};
        let dir = std::env::temp_dir().join(format!("npp-fif-enc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("utf16le.txt"),
            encode("日本語の検索\n", Encoding::Utf16Le),
        )
        .unwrap();
        std::fs::write(
            dir.join("utf16be.txt"),
            encode("日本語の検索\n", Encoding::Utf16Be),
        )
        .unwrap();
        std::fs::write(
            dir.join("latin1.txt"),
            encode("caf\u{00e9}\n", Encoding::Ansi),
        )
        .unwrap();
        let o = opts();
        let results = find_in_files(&dir, "日本語", &o, 10, 10);
        assert_eq!(results.len(), 2, "{results:?}");
        assert!(results.iter().any(|m| m.path.ends_with("utf16le.txt")));
        assert!(results.iter().any(|m| m.path.ends_with("utf16be.txt")));
        let results = find_in_files(&dir, "caf\u{00e9}", &o, 10, 10);
        assert_eq!(results.len(), 1, "{results:?}");
        assert!(results[0].path.ends_with("latin1.txt"));
        let _ = std::fs::remove_dir_all(&dir);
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
    #[test]
    fn file_filters_include_exclude_and_dirs() {
        let dir = std::env::temp_dir().join(format!("npp-fif-filter-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("tests")).unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::create_dir_all(dir.join("sub/logs")).unwrap();
        std::fs::write(dir.join("a.rs"), "needle\n").unwrap();
        std::fs::write(dir.join("b.txt"), "needle\n").unwrap();
        std::fs::write(dir.join("tests/c.rs"), "needle\n").unwrap();
        std::fs::write(dir.join("sub/d.rs"), "needle\n").unwrap();
        std::fs::write(dir.join("sub/logs/e.rs"), "needle\n").unwrap();
        let opts = SearchOptions::default();

        let only_rs = FileFilter::parse("*.rs");
        let matches = find_in_files_filtered(&dir, "needle", &opts, &only_rs, 100, 100);
        assert_eq!(matches.len(), 4, "{matches:?}");
        assert!(matches.iter().all(|m| !m.path.ends_with("b.txt")));

        let exclude_rs = FileFilter::parse("*.rs !d.rs");
        let matches = find_in_files_filtered(&dir, "needle", &opts, &exclude_rs, 100, 100);
        assert_eq!(matches.len(), 3, "{matches:?}");
        assert!(matches.iter().all(|m| !m.path.ends_with("d.rs")));

        let excl_root_dir = FileFilter::parse("*.rs !\\tests");
        let matches = find_in_files_filtered(&dir, "needle", &opts, &excl_root_dir, 100, 100);
        assert_eq!(matches.len(), 3, "{matches:?}");
        assert!(matches.iter().all(|m| !m.path.ends_with("c.rs")));

        let excl_recursive = FileFilter::parse("*.rs !+\\logs");
        let matches = find_in_files_filtered(&dir, "needle", &opts, &excl_recursive, 100, 100);
        assert_eq!(matches.len(), 3, "{matches:?}");
        assert!(matches.iter().all(|m| !m.path.ends_with("e.rs")));

        let only_excl = FileFilter::parse("!*.txt");
        let matches = find_in_files_filtered(&dir, "needle", &opts, &only_excl, 100, 100);
        assert_eq!(matches.len(), 4, "{matches:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn walk_options_control_recursion_and_hidden_entries() {
        let dir = std::env::temp_dir().join(format!("npp-fif-walk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        std::fs::write(dir.join("a.txt"), "needle\n").unwrap();
        std::fs::write(dir.join(".dot.txt"), "needle\n").unwrap();
        std::fs::write(dir.join("sub/b.txt"), "needle\n").unwrap();
        std::fs::write(dir.join(".hidden/c.txt"), "needle\n").unwrap();
        let opts = SearchOptions::default();
        let filters = FileFilter::parse("");

        let default = find_in_files_filtered_with_options(
            &dir,
            "needle",
            &opts,
            &filters,
            WalkOptions::default(),
            100,
            100,
        );
        assert_eq!(default.len(), 2, "{default:?}");
        assert!(default.iter().all(
            |m| !m.path.to_string_lossy().contains(".hidden") && !m.path.ends_with(".dot.txt")
        ));

        let hidden = find_in_files_filtered_with_options(
            &dir,
            "needle",
            &opts,
            &filters,
            WalkOptions {
                recursive: true,
                include_hidden: true,
            },
            100,
            100,
        );
        assert_eq!(hidden.len(), 4, "{hidden:?}");

        let non_recursive = find_in_files_filtered_with_options(
            &dir,
            "needle",
            &opts,
            &filters,
            WalkOptions {
                recursive: false,
                include_hidden: false,
            },
            100,
            100,
        );
        assert_eq!(non_recursive.len(), 1, "{non_recursive:?}");
        assert!(non_recursive[0].path.ends_with("a.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_in_files_rewrites_matching_files_and_preserves_formatting() {
        let dir = std::env::temp_dir().join(format!("npp-fif-replace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let crlf = dir.join("a.txt");
        std::fs::write(&crlf, b"foo\r\nbar\nfoo").unwrap();
        let excluded = dir.join("b.log");
        std::fs::write(&excluded, "foo\n").unwrap();
        let nested = dir.join("sub/c.txt");
        std::fs::write(&nested, "foo\n").unwrap();
        let skipped = dir.join("skip.txt");
        std::fs::write(&skipped, "foo\n").unwrap();

        let opts = SearchOptions::default();
        let filters = FileFilter::parse("*.txt");
        let result = replace_in_files_filtered_with_options(
            &dir,
            "foo",
            "baz",
            &opts,
            &filters,
            WalkOptions::default(),
            std::slice::from_ref(&skipped),
            100,
        )
        .unwrap();
        assert_eq!(result.total, 3, "{result:?}");
        assert!(result.failed.is_empty());
        assert_eq!(result.files.len(), 2);
        assert_eq!(std::fs::read(&crlf).unwrap(), b"baz\r\nbar\nbaz");
        assert_eq!(std::fs::read_to_string(&excluded).unwrap(), "foo\n");
        assert_eq!(std::fs::read_to_string(&nested).unwrap(), "baz\n");
        assert_eq!(std::fs::read_to_string(&skipped).unwrap(), "foo\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_in_files_regex_captures_and_utf16() {
        let dir = std::env::temp_dir().join(format!("npp-fif-replace-re-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let regex_file = dir.join("caps.txt");
        std::fs::write(&regex_file, "a1 b22\n").unwrap();
        let utf16_file = dir.join("wide.txt");
        std::fs::write(&utf16_file, [0xFF, 0xFE, b'f', 0, b'o', 0, b'o', 0]).unwrap();

        let opts = SearchOptions {
            regex: true,
            ..SearchOptions::default()
        };
        let result = replace_in_files_filtered_with_options(
            &dir,
            r"(\w)(\d+)",
            "$1[$2]",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(result.total, 2, "{result:?}");
        assert_eq!(
            std::fs::read_to_string(&regex_file).unwrap(),
            "a[1] b[22]\n"
        );
        assert_eq!(
            std::fs::read(&utf16_file).unwrap(),
            [0xFF, 0xFE, b'f', 0, b'o', 0, b'o', 0]
        );

        let literal = SearchOptions::default();
        replace_in_files_filtered_with_options(
            &dir,
            "foo",
            "bar",
            &literal,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(
            std::fs::read(&utf16_file).unwrap(),
            [0xFF, 0xFE, b'b', 0, b'a', 0, b'r', 0]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_in_files_rejects_invalid_regex_without_writing() {
        let dir = std::env::temp_dir().join(format!("npp-fif-replace-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, "foo\n").unwrap();
        let opts = SearchOptions {
            regex: true,
            ..SearchOptions::default()
        };
        let err = replace_in_files_filtered_with_options(
            &dir,
            "(",
            "bar",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap_err();
        assert!(matches!(err, FindError::InvalidRegex(_)));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "foo\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_in_files_reports_truncation_and_refuses_encoding_fallback() {
        let dir =
            std::env::temp_dir().join(format!("npp-fif-replace-limit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.txt", "b.txt"] {
            std::fs::write(dir.join(name), "foo\n").unwrap();
        }
        let opts = SearchOptions::default();
        let result = replace_in_files_filtered_with_options(
            &dir,
            "foo",
            "bar",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            1,
        )
        .unwrap();
        assert!(result.truncated);
        assert_eq!(result.files.len(), 1);

        let fallback_dir =
            std::env::temp_dir().join(format!("npp-fif-replace-fb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&fallback_dir);
        std::fs::create_dir_all(&fallback_dir).unwrap();
        let cp = fallback_dir.join("cp.txt");
        let original = b"# coding: windows-1252\nfoo\n";
        std::fs::write(&cp, original).unwrap();
        let result = replace_in_files_filtered_with_options(
            &fallback_dir,
            "foo",
            "日本",
            &opts,
            &FileFilter::parse(""),
            WalkOptions::default(),
            &[],
            100,
        )
        .unwrap();
        assert_eq!(result.total, 0);
        assert_eq!(result.failed, vec![cp.clone()]);
        assert_eq!(std::fs::read(&cp).unwrap(), original);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&fallback_dir);
    }

    #[test]
    fn list_find_and_replace_work_on_explicit_files() {
        let dir = std::env::temp_dir().join(format!("npp-fif-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        std::fs::write(&a, "foo\nfoo\n").unwrap();
        std::fs::write(&b, "foo\n").unwrap();
        let opts = SearchOptions::default();
        let found = find_in_files_list(&[a.clone(), b.clone()], "foo", &opts, 100, 100);
        assert_eq!(found.len(), 3, "{found:?}");
        let result = replace_in_files_list(
            &[a.clone(), b.clone()],
            "foo",
            "bar",
            &opts,
            std::slice::from_ref(&b),
            100,
        )
        .unwrap();
        assert_eq!(result.total, 2);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "bar\nbar\n");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "foo\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wildcard_filter_matching() {
        let f = FileFilter::parse("*.cpp *.h");
        assert!(f.allows_file_name("main.cpp"));
        assert!(f.allows_file_name("MAIN.H"));
        assert!(!f.allows_file_name("main.rs"));
        let f = FileFilter::parse("*.* !*.log");
        assert!(f.allows_file_name("Makefile"));
        assert!(f.allows_file_name("a.txt"));
        assert!(!f.allows_file_name("a.log"));
    }
}
