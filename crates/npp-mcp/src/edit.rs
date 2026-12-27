//! Exact text edit matching ported from OpenCode's `edit` tool.
//!
//! Adapted from `packages/core/src/tool/plugin/edit.ts` in the OpenCode
//! repository (https://github.com/anomalyco/opencode), licensed under the
//! MIT License. Copyright (c) 2025 opencode. See `THIRD-PARTY.md` for the
//! full license notice.

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;

const CRLF: &str = "\r\n";
const HINT_LINES: usize = 12;
const HINT_LINE_LENGTH: usize = 200;

/// Normalize one typographic character for matching.
fn normalize_char(ch: char) -> char {
    match ch {
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
        '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}'
        | '\u{2212}' => '-',
        '\u{00A0}' | '\u{2002}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => ' ',
        other => other,
    }
}

/// JavaScript `\s` / trim whitespace characters (includes U+FEFF, excludes U+0085).
fn js_is_whitespace(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | ' ' | '\u{00A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// Trim trailing whitespace the same way JavaScript `String.prototype.trimEnd` does.
fn js_trim_end(value: &str) -> &str {
    value.trim_end_matches(js_is_whitespace)
}

/// Trim both ends using JavaScript whitespace semantics.
fn js_trim(value: &str) -> &str {
    value.trim_matches(js_is_whitespace)
}

/// Replace whitespace runs with one space and trim, matching JS `replace(/\s+/g, " ").trim()`.
fn js_collapse_whitespace(value: &str) -> String {
    let normalized = normalize_for_match(value);
    let mut out = String::with_capacity(normalized.len());
    let mut pending_space = false;
    for ch in normalized.chars() {
        if js_is_whitespace(ch) {
            pending_space = true;
            continue;
        }
        if pending_space && !out.is_empty() {
            out.push(' ');
        }
        pending_space = false;
        out.push(ch);
    }
    out
}

/// A byte range in the source text together with its replacement text.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MatchedEdit {
    start: usize,
    end: usize,
    replacement: String,
}

/// The number of replacements and the resulting text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditOutput {
    pub replacements: usize,
    pub text: String,
}

/// Normalize typographic quotes, dashes, and special spaces for matching.
pub fn normalize_for_match(value: &str) -> String {
    value.chars().map(normalize_char).collect()
}

/// Normalize `value` while mapping normalized byte offsets back to original ones.
fn normalize_with_map(value: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(value.len());
    let mut map = Vec::with_capacity(value.len() + 1);
    for (offset, ch) in value.char_indices() {
        let before = out.len();
        out.push(normalize_char(ch));
        for _ in before..out.len() {
            map.push(offset);
        }
    }
    map.push(value.len());
    (out, map)
}

/// Find every non-overlapping byte occurrence of `search` in `content`.
fn find_occurrences(content: &str, search: &str) -> Vec<MatchedRange> {
    let mut result = Vec::new();
    if search.is_empty() {
        return result;
    }
    let mut offset = 0usize;
    while offset <= content.len() {
        let Some(pos) = content[offset..].find(search) else {
            break;
        };
        let start = offset + pos;
        result.push(MatchedRange {
            start,
            end: start + search.len(),
        });
        offset = start + search.len();
    }
    result
}

/// A plain byte range in a searched view of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MatchedRange {
    start: usize,
    end: usize,
}

/// Whether any character changes under `normalize_for_match`.
fn needs_normalization(value: &str) -> bool {
    value.chars().any(|ch| normalize_char(ch) != ch)
}

/// Find occurrences after typographic normalization, mapped to original offsets.
fn find_normalized_occurrences(content: &str, search: &str) -> Vec<MatchedRange> {
    if !needs_normalization(content) && !needs_normalization(search) {
        return Vec::new();
    }
    let (normalized_content, map) = normalize_with_map(content);
    let normalized_search = normalize_for_match(search);
    find_occurrences(&normalized_content, &normalized_search)
        .into_iter()
        .map(|found| MatchedRange {
            start: map[found.start],
            end: map[found.end],
        })
        .collect()
}

/// A line's byte geometry in the LF view.
struct LineInfo<'a> {
    start: usize,
    end: usize,
    text: &'a str,
    content_end: usize,
    newline: bool,
}

/// Match `search` line-by-line, ignoring trailing whitespace on each line.
fn find_line_occurrences(content: &str, search: &str) -> Vec<MatchedRange> {
    let trailing_newline = search.ends_with('\n');
    let mut expected: Vec<&str> = search.split('\n').collect();
    if trailing_newline {
        expected.pop();
    }
    let mut lines: Vec<LineInfo<'_>> = Vec::new();
    let mut offset = 0usize;
    for segment in content.split_inclusive('\n') {
        let start = offset;
        let end = start + segment.len();
        let newline = segment.ends_with('\n');
        let text = if newline {
            &segment[..segment.len() - 1]
        } else {
            segment
        };
        let content_end = start + text.len() - usize::from(text.ends_with('\r'));
        lines.push(LineInfo {
            start,
            end,
            text,
            content_end,
            newline,
        });
        offset = end;
    }
    let mut candidates: Vec<MatchedRange> = Vec::new();
    for index in 0..lines.len() {
        let actual_end = (index + expected.len()).min(lines.len());
        if actual_end - index != expected.len() {
            continue;
        }
        let actual = &lines[index..actual_end];
        if !actual.iter().zip(expected.iter()).all(|(item, want)| {
            normalize_for_match(js_trim_end(item.text)) == normalize_for_match(js_trim_end(want))
        }) {
            continue;
        }
        let Some(last) = actual.last() else {
            continue;
        };
        if trailing_newline && !last.newline {
            continue;
        }
        candidates.push(MatchedRange {
            start: lines[index].start,
            end: if trailing_newline {
                last.end
            } else {
                last.content_end
            },
        });
    }
    let mut result: Vec<MatchedRange> = Vec::new();
    for candidate in candidates {
        if result
            .iter()
            .any(|found| found.end > candidate.start && found.start < candidate.end)
        {
            continue;
        }
        result.push(candidate);
    }
    result
}

/// Whether `text` contains an LF that is not part of CRLF.
fn has_bare_lf(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes
        .iter()
        .enumerate()
        .any(|(index, &byte)| byte == b'\n' && (index == 0 || bytes[index - 1] != b'\r'))
}

/// The dominant line ending in `text`, or `fallback` when there is none.
fn line_ending(text: &str, fallback: &'static str) -> &'static str {
    if !text.contains(CRLF) {
        return if text.contains('\n') { "\n" } else { fallback };
    }
    let crlf_count = text.matches(CRLF).count();
    let lf_count = text.matches('\n').count() - crlf_count;
    if crlf_count == lf_count {
        return fallback;
    }
    if crlf_count > lf_count { CRLF } else { "\n" }
}

/// Split on `\r?\n` like the reference implementation's line regex.
fn split_lf_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0usize;
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'\n' {
            let end = if index > start && bytes[index - 1] == b'\r' {
                index - 1
            } else {
                index
            };
            lines.push(&text[start..end]);
            start = index + 1;
        }
    }
    lines.push(&text[start..]);
    lines
}

/// Collect line endings matched by `\r?\n` in order.
fn line_endings(text: &str) -> Vec<&'static str> {
    let bytes = text.as_bytes();
    let mut endings = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'\r' && index + 1 < bytes.len() && bytes[index + 1] == b'\n' {
            endings.push(CRLF);
            index += 2;
        } else if bytes[index] == b'\n' {
            endings.push("\n");
            index += 1;
        } else {
            index += 1;
        }
    }
    endings
}

/// Join replacement lines using line endings from matched source lines.
fn with_region_endings(region: &str, replacement: &str, fallback: &'static str) -> String {
    if !replacement.contains('\n') {
        return replacement.to_string();
    }
    if !region.contains('\n') {
        return if fallback == "\n" {
            replacement.to_string()
        } else {
            replacement.replace('\n', fallback)
        };
    }
    if fallback == "\n" && !region.contains(CRLF) {
        return replacement.to_string();
    }
    if fallback == CRLF && !has_bare_lf(region) {
        return replacement.replace('\n', CRLF);
    }
    let before = split_lf_lines(region);
    let endings = line_endings(region);
    let after: Vec<&str> = replacement.split('\n').collect();
    let before_keys: Vec<String> = before
        .iter()
        .map(|line| normalize_for_match(js_trim_end(line)))
        .collect();
    let after_keys: Vec<String> = after
        .iter()
        .map(|line| normalize_for_match(js_trim_end(line)))
        .collect();
    let source = align_lines(&before_keys, &after_keys);
    let mut out = String::new();
    for (index, line) in after.iter().enumerate() {
        out.push_str(line);
        if index == after.len() - 1 {
            break;
        }
        let ending = match source[index] {
            Some(source_index) => endings.get(source_index).copied().unwrap_or(fallback),
            None => fallback,
        };
        out.push_str(ending);
    }
    out
}

/// For each `after` line, the index of the `before` line it keeps (longest common
/// subsequence) or, between kept lines, the line it takes the place of; undefined
/// for lines with no counterpart.
fn align_lines(before: &[String], after: &[String]) -> Vec<Option<usize>> {
    let mut prefix = 0usize;
    while prefix < before.len() && prefix < after.len() && before[prefix] == after[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while prefix + suffix < before.len()
        && prefix + suffix < after.len()
        && before[before.len() - 1 - suffix] == after[after.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let mut result: Vec<Option<usize>> = vec![None; after.len()];
    for (index, slot) in result.iter_mut().enumerate().take(prefix) {
        *slot = Some(index);
    }
    for offset in 0..suffix {
        let after_index = after.len() - 1 - offset;
        let before_index = before.len() - 1 - offset;
        result[after_index] = Some(before_index);
    }
    let before_mid = &before[prefix..before.len() - suffix];
    let after_mid = &after[prefix..after.len() - suffix];
    if before_mid.is_empty() || after_mid.is_empty() {
        for (offset, slot) in result
            .iter_mut()
            .enumerate()
            .skip(prefix)
            .take(after_mid.len())
        {
            let mid_index = offset - prefix;
            if mid_index < before_mid.len() {
                *slot = Some(prefix + mid_index);
            }
        }
        return result;
    }
    // Bound DP table memory (4 bytes per cell); fall back to positional pairing.
    let width = after_mid.len() + 1;
    let cells = (before_mid.len() + 1).saturating_mul(width);
    if cells > 4_000_000 {
        for offset in 0..after_mid.len().min(before_mid.len()) {
            result[prefix + offset] = Some(prefix + offset);
        }
        return result;
    }
    let mut table = vec![0u32; cells];
    for i in (0..before_mid.len()).rev() {
        for j in (0..after_mid.len()).rev() {
            table[i * width + j] = if before_mid[i] == after_mid[j] {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    let mut local: Vec<Option<usize>> = vec![None; after_mid.len()];
    let mut gap_before: Vec<usize> = Vec::new();
    let mut gap_after: Vec<usize> = Vec::new();
    let flush = |local: &mut Vec<Option<usize>>,
                 gap_before: &mut Vec<usize>,
                 gap_after: &mut Vec<usize>| {
        for (k, &j) in gap_after.iter().enumerate() {
            local[j] = gap_before.get(k).copied();
        }
        gap_before.clear();
        gap_after.clear();
    };
    let mut i = 0usize;
    let mut j = 0usize;
    while i < before_mid.len() && j < after_mid.len() {
        if before_mid[i] == after_mid[j] {
            flush(&mut local, &mut gap_before, &mut gap_after);
            local[j] = Some(i);
            j += 1;
            i += 1;
            continue;
        }
        if table[(i + 1) * width + j] >= table[i * width + j + 1] {
            gap_before.push(i);
            i += 1;
        } else {
            gap_after.push(j);
            j += 1;
        }
    }
    while i < before_mid.len() {
        gap_before.push(i);
        i += 1;
    }
    while j < after_mid.len() {
        gap_after.push(j);
        j += 1;
    }
    flush(&mut local, &mut gap_before, &mut gap_after);
    for (offset, slot) in result
        .iter_mut()
        .enumerate()
        .skip(prefix)
        .take(after_mid.len())
    {
        *slot = local[offset - prefix].map(|index| prefix + index);
    }
    result
}

/// Match against the LF view and map offsets back to the CRLF source.
fn match_view(source: &str, old_string: &str, new_string: &str) -> Vec<MatchedEdit> {
    let has_cr = source.contains('\r');
    let view = if has_cr {
        source.replace(CRLF, "\n")
    } else {
        source.to_string()
    };
    let search = old_string.replace(CRLF, "\n");
    let replacement = new_string.replace(CRLF, "\n");
    let exact = find_occurrences(&view, &search);
    let unicode = if exact.is_empty() {
        find_normalized_occurrences(&view, &search)
    } else {
        Vec::new()
    };
    let trailing = if exact.is_empty() && unicode.is_empty() {
        find_line_occurrences(&view, &search)
    } else {
        Vec::new()
    };
    let found = if !exact.is_empty() {
        exact
    } else if !unicode.is_empty() {
        unicode
    } else {
        trailing
    };
    if !has_cr {
        return found
            .into_iter()
            .map(|matched| MatchedEdit {
                start: matched.start,
                end: matched.end,
                replacement: replacement.clone(),
            })
            .collect();
    }
    let mut crlf_positions = Vec::new();
    let mut index = 0usize;
    while index + 1 < source.len() {
        if source.as_bytes()[index] == b'\r' && source.as_bytes()[index + 1] == b'\n' {
            crlf_positions.push(index);
            index += 2;
        } else {
            index += 1;
        }
    }
    let removed: Vec<usize> = crlf_positions
        .iter()
        .enumerate()
        .map(|(count, &position)| position - count)
        .collect();
    let file_ending = line_ending(source, "\n");
    found
        .into_iter()
        .map(|matched| {
            let start = matched.start + count_before(&removed, matched.start);
            let end = matched.end + count_before(&removed, matched.end);
            let region = &source[start..end];
            let replacement_text =
                with_region_endings(region, &replacement, line_ending(region, file_ending));
            MatchedEdit {
                start,
                end,
                replacement: replacement_text,
            }
        })
        .collect()
}

/// Number of sorted positions strictly before `offset`.
fn count_before(positions: &[usize], offset: usize) -> usize {
    positions.partition_point(|&position| position < offset)
}

/// Produce a short hint for a missed `oldString` search.
fn miss_hint(source: &str, old_string: &str, new_string: &str) -> Option<String> {
    let view = source.replace(CRLF, "\n");
    let replacement = new_string.replace(CRLF, "\n");
    if js_trim(&replacement).encode_utf16().count() >= 20
        && normalize_for_match(&view).contains(&normalize_for_match(&replacement))
    {
        return Some(
            "newString is already in the file, so this edit may already be applied.".to_string(),
        );
    }
    let key = |line: &str| -> String { js_collapse_whitespace(line) };
    let distinct = |line: &str| -> bool {
        static WORD_RE: OnceLock<Regex> = OnceLock::new();
        WORD_RE
            .get_or_init(|| Regex::new(r"[\p{L}\p{N}]").expect("valid letter/number regex"))
            .is_match(line)
    };
    let lines: Vec<&str> = view.split('\n').collect();
    let old_lf = old_string.replace(CRLF, "\n");
    let search: Vec<&str> = old_lf.split('\n').collect();
    let mut positions: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, line) in lines.iter().enumerate() {
        let value = key(line);
        if !distinct(&value) {
            continue;
        }
        positions.entry(value).or_default().push(index);
    }
    let mut votes: Vec<(isize, usize)> = Vec::new();
    let mut wanted = 0usize;
    for (offset, line) in search.iter().enumerate() {
        let value = key(line);
        if !distinct(&value) {
            continue;
        }
        wanted += 1;
        if let Some(indices) = positions.get(&value) {
            for &index in indices {
                let start = index as isize - offset as isize;
                if let Some(entry) = votes.iter_mut().find(|(key, _)| *key == start) {
                    entry.1 += 1;
                } else {
                    votes.push((start, 1));
                }
            }
        }
    }
    let mut best = (0isize, 0usize);
    for &vote in &votes {
        if vote.1 > best.1 {
            best = vote;
        }
    }
    let (start, count) = best;
    if count == 0 || count * 2 < wanted {
        return None;
    }
    let mut matched: Vec<usize> = Vec::new();
    for (offset, line) in search.iter().enumerate() {
        let value = key(line);
        if value.is_empty() {
            continue;
        }
        let index = start + offset as isize;
        if index >= 0 && (index as usize) < lines.len() && key(lines[index as usize]) == value {
            matched.push(index as usize);
        }
    }
    let &from = matched.first()?;
    let to = (matched.last().copied().unwrap_or(from) + 1).min(from + HINT_LINES);
    let mut out = vec!["The closest lines in the file:".to_string()];
    for (index, line) in lines[from..to].iter().enumerate() {
        let display = if line.chars().count() > HINT_LINE_LENGTH {
            format!(
                "{}…",
                line.chars().take(HINT_LINE_LENGTH).collect::<String>()
            )
        } else {
            (*line).to_string()
        };
        out.push(format!("{}: {display}", from + index + 1));
    }
    Some(out.join("\n"))
}

/// Exact occurrences for line-ending-only edits, avoiding the LF inside existing CRLF.
fn find_endings_only_occurrences(source: &str, old_string: &str) -> Vec<MatchedRange> {
    find_occurrences(source, old_string)
        .into_iter()
        .filter(|found| {
            !(old_string.starts_with('\n')
                && found.start > 0
                && source.as_bytes()[found.start - 1] == b'\r')
        })
        .collect()
}

/// Apply an exact edit using OpenCode's matching and line-ending rules.
pub fn edit_text(
    source: &str,
    path: &str,
    old_string: &str,
    new_string: &str,
    replace_all: bool,
) -> Result<EditOutput, String> {
    if old_string == new_string {
        return Err("No changes to apply: oldString and newString are identical.".to_string());
    }
    if old_string.is_empty() {
        return Err(
            "oldString must not be empty. Use write to create or overwrite a file.".to_string(),
        );
    }
    let endings_only = old_string.replace('\r', "") == new_string.replace('\r', "");
    let matches: Vec<MatchedEdit> = if endings_only {
        find_endings_only_occurrences(source, old_string)
            .into_iter()
            .map(|matched| MatchedEdit {
                start: matched.start,
                end: matched.end,
                replacement: new_string.to_string(),
            })
            .collect()
    } else {
        match_view(source, old_string, new_string)
    };
    let replacements = matches.len();
    let selected_end = if replace_all {
        matches.len()
    } else {
        matches.len().min(1)
    };
    let selected = &matches[..selected_end];
    let mut replaced = String::with_capacity(source.len());
    let mut cursor = 0usize;
    for matched in selected {
        replaced.push_str(&source[cursor..matched.start]);
        replaced.push_str(&matched.replacement);
        cursor = matched.end;
    }
    replaced.push_str(&source[cursor..]);
    if replacements == 0 {
        if endings_only && !find_occurrences(source, old_string).is_empty() {
            return Err(format!(
                "No changes to apply: {path} already has those line endings."
            ));
        }
        let hint = miss_hint(source, old_string, new_string);
        let mut message = format!(
            "Could not find oldString in {path}. It must match exactly, including whitespace and indentation."
        );
        if let Some(hint) = hint {
            message.push_str("\n\n");
            message.push_str(&hint);
        }
        return Err(message);
    }
    if replacements > 1 && !replace_all {
        return Err(format!(
            "Found {replacements} matches for oldString, but expected exactly one. Add more surrounding context to make oldString unique, or set replaceAll to true to replace every occurrence."
        ));
    }
    if replaced == source {
        let message = if endings_only {
            format!("No changes to apply: {path} already has those line endings.")
        } else {
            format!(
                "No changes to apply: the edit leaves {path} unchanged. Line endings follow the file; to change them, write \\r explicitly in oldString or newString."
            )
        };
        return Err(message);
    }
    Ok(EditOutput {
        replacements,
        text: replaced,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_unique_edit_succeeds() {
        let result = edit_text("hello world\n", "f.txt", "world", "rust", false).unwrap();
        assert_eq!(result.replacements, 1);
        assert_eq!(result.text, "hello rust\n");
    }

    #[test]
    fn multiple_matches_require_replace_all() {
        let error = edit_text("a b a\n", "f.txt", "a", "x", false).unwrap_err();
        assert!(error.contains("Found 2 matches"), "{error}");
        let result = edit_text("a b a\n", "f.txt", "a", "x", true).unwrap();
        assert_eq!(result.replacements, 2);
        assert_eq!(result.text, "x b x\n");
    }

    #[test]
    fn identical_or_empty_old_string_errors() {
        assert!(edit_text("a\n", "f.txt", "a", "a", false).is_err());
        assert!(edit_text("a\n", "f.txt", "", "b", false).is_err());
    }

    #[test]
    fn typographic_fallback_matches_quotes_and_spaces() {
        let source = "let s = \u{201C}hi\u{201D};\n";
        let result = edit_text(source, "f.txt", "\"hi\"", "'hi'", false).unwrap();
        assert_eq!(result.text, "let s = 'hi';\n");
    }

    #[test]
    fn line_fallback_ignores_trailing_whitespace() {
        let source = "alpha   \nbeta\n";
        let result = edit_text(source, "f.txt", "alpha\nbeta", "ALPHA\nBETA", false).unwrap();
        assert_eq!(result.text, "ALPHA\nBETA\n");
    }

    #[test]
    fn crlf_preserved_and_mixed_endings_keep_context() {
        let source = "a\r\nb\nc\r\n";
        let result = edit_text(source, "f.txt", "b\nc", "B\nC", false).unwrap();
        assert_eq!(result.text, "a\r\nB\nC\r\n");
    }

    #[test]
    fn endings_only_edit_changes_exact_cr_bytes() {
        let source = "a\nb\n";
        let result = edit_text(source, "f.txt", "a\nb\n", "a\r\nb\r\n", false).unwrap();
        assert_eq!(result.text, "a\r\nb\r\n");
    }

    #[test]
    fn miss_hint_reports_already_applied_edit() {
        let source = "fn already_replaced_value() {}\n";
        let error = edit_text(
            source,
            "f.txt",
            "fn old_function_name() {}\n",
            "fn already_replaced_value() {}\n",
            false,
        )
        .unwrap_err();
        assert!(error.contains("already in the file"), "{error}");
    }

    #[test]
    fn miss_hint_lists_closest_lines() {
        let source = "line one\nline two\nline three\nline four\n";
        let error = edit_text(source, "f.txt", "line two\nline 2", "X", false).unwrap_err();
        assert!(error.contains("The closest lines in the file:"), "{error}");
        assert!(error.contains("2: line two"), "{error}");
    }

    #[test]
    fn typographic_match_maps_multibyte_offsets() {
        let source = "日本語\u{201C}quoted\u{201D}後\n";
        let result = edit_text(source, "f.txt", "\"quoted\"", "\"replaced\"", false).unwrap();
        assert_eq!(result.text, "日本語\"replaced\"後\n");
    }

    #[test]
    fn line_fallback_handles_unicode_context() {
        let source = "見出し  \r\n本文\r\n";
        let result = edit_text(source, "f.txt", "見出し\n本文", "タイトル\n内容", false).unwrap();
        assert_eq!(result.text, "タイトル\r\n内容\r\n");
    }

    #[test]
    fn deletion_preserves_neighboring_line_endings() {
        let source = "a\r\nb\r\nc\r\n";
        let result = edit_text(source, "f.txt", "b\r\n", "", false).unwrap();
        assert_eq!(result.text, "a\r\nc\r\n");
    }

    #[test]
    fn trailing_newline_in_search_spans_line_ending() {
        let source = "a\nb\nc\n";
        let result = edit_text(source, "f.txt", "a\nb\n", "x\n", false).unwrap();
        assert_eq!(result.text, "x\nc\n");
    }

    #[test]
    fn replace_all_across_mixed_endings() {
        let source = "foo\r\nbar\nfoo\r\n";
        let result = edit_text(source, "f.txt", "foo", "baz", true).unwrap();
        assert_eq!(result.replacements, 2);
        assert_eq!(result.text, "baz\r\nbar\nbaz\r\n");
    }

    #[test]
    fn endings_only_skips_lf_inside_existing_crlf() {
        let source = "a\r\nb\r\n";
        assert!(edit_text(source, "f.txt", "\n", "\r\n", true).is_err());
        let mixed = "a\nb\r\n";
        let result = edit_text(mixed, "f.txt", "\n", "\r\n", true).unwrap();
        assert_eq!(result.replacements, 1);
        assert_eq!(result.text, "a\r\nb\r\n");
    }

    #[test]
    fn mixed_endings_lcs_path_preserves_region_endings() {
        let source = "a\r\nb\nc\r\nd\r\ne\r\n";
        let result = edit_text(source, "f.txt", "b\nc\r\nd", "B\nC\r\nD", false).unwrap();
        assert_eq!(result.text, "a\r\nB\nC\r\nD\r\ne\r\n");
    }

    #[test]
    fn line_fallback_uses_js_whitespace_including_bom() {
        let source = "foo\u{FEFF}\n";
        let result = edit_text(source, "f.txt", "foo  \n", "x\n", false).unwrap();
        assert_eq!(result.text, "x\n");
    }

    #[test]
    fn align_lines_falls_back_for_huge_edits() {
        let before: Vec<String> = (0..2100).map(|i| format!("old{i}")).collect();
        let after: Vec<String> = (0..2100).map(|i| format!("new{i}")).collect();
        let aligned = align_lines(&before, &after);
        assert_eq!(aligned.len(), 2100);
        assert_eq!(aligned[0], Some(0));
        assert_eq!(aligned[2099], Some(2099));
    }
}
