//! Line-based document comparison (Notepad++'s Compare plugin stand-in).
//!
//! Uses a classic longest-common-subsequence diff over lines. Very large
//! documents fall back to a positional comparison to bound the cost.

/// What happened to one line between document A and document B.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    /// Present in both.
    Equal,
    /// Only in B (added).
    Insert,
    /// Only in A (removed).
    Delete,
}

/// One row of a diff, with the source line numbers (0-based).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub a_line: Option<usize>,
    pub b_line: Option<usize>,
    pub text: String,
}

/// Maximum LCS table size (`a_lines * b_lines`) before falling back.
const MAX_CELLS: usize = 4_000_000;

/// Compare two documents line by line.
///
/// Trailing newlines are preserved: `"a\nb\n"` (terminated) and
/// `"a\nb"` (not terminated) produce different trailing-line entries.
pub fn diff_lines(a: &str, b: &str) -> Vec<DiffLine> {
    // Accept CRLF / CR input as well as LF: normalize line endings first so
    // differences in line encoding alone do not mark every line as changed.
    let a_norm = crate::eol::normalize_newlines(a);
    let b_norm = crate::eol::normalize_newlines(b);
    let a = a_norm.as_str();
    let b = b_norm.as_str();
    // `split_terminator('\n')` splits on `\n` but drops the final empty
    // segment from a trailing `\n`, same as `lines()` behaviour.
    // To distinguish `"a\n"` from `"a"` we add an explicit trailing empty
    // line for terminated strings.
    let a_has_trailing = a.ends_with('\n');
    let b_has_trailing = b.ends_with('\n');
    let a_body: Vec<&str> = a.split_terminator('\n').collect();
    let b_body: Vec<&str> = b.split_terminator('\n').collect();
    let mut a_lines = a_body;
    let mut b_lines = b_body;
    if a_has_trailing {
        a_lines.push("");
    }
    if b_has_trailing {
        b_lines.push("");
    }
    let n = a_lines.len();
    let m = b_lines.len();

    if n.saturating_mul(m) > MAX_CELLS {
        return positional_diff(&a_lines, &b_lines);
    }

    // LCS length table, filled bottom-up.
    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if a_lines[i] == b_lines[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }

    let mut out = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < n && j < m {
        if a_lines[i] == b_lines[j] {
            out.push(DiffLine {
                kind: DiffKind::Equal,
                a_line: Some(i),
                b_line: Some(j),
                text: a_lines[i].to_string(),
            });
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            out.push(DiffLine {
                kind: DiffKind::Delete,
                a_line: Some(i),
                b_line: None,
                text: a_lines[i].to_string(),
            });
            i += 1;
        } else {
            out.push(DiffLine {
                kind: DiffKind::Insert,
                a_line: None,
                b_line: Some(j),
                text: b_lines[j].to_string(),
            });
            j += 1;
        }
    }
    while i < n {
        out.push(DiffLine {
            kind: DiffKind::Delete,
            a_line: Some(i),
            b_line: None,
            text: a_lines[i].to_string(),
        });
        i += 1;
    }
    while j < m {
        out.push(DiffLine {
            kind: DiffKind::Insert,
            a_line: None,
            b_line: Some(j),
            text: b_lines[j].to_string(),
        });
        j += 1;
    }
    out
}

/// Cheap fallback: compare by index, then report the tail as added/removed.
fn positional_diff(a: &[&str], b: &[&str]) -> Vec<DiffLine> {
    let mut out = Vec::new();
    let common = a.len().min(b.len());
    for i in 0..common {
        if a[i] == b[i] {
            out.push(DiffLine {
                kind: DiffKind::Equal,
                a_line: Some(i),
                b_line: Some(i),
                text: a[i].to_string(),
            });
        } else {
            // A changed line is a delete followed by an insert, matching the
            // LCS path above (otherwise B's text would never be shown).
            out.push(DiffLine {
                kind: DiffKind::Delete,
                a_line: Some(i),
                b_line: None,
                text: a[i].to_string(),
            });
            out.push(DiffLine {
                kind: DiffKind::Insert,
                a_line: None,
                b_line: Some(i),
                text: b[i].to_string(),
            });
        }
    }
    for (i, line) in a.iter().enumerate().skip(common) {
        out.push(DiffLine {
            kind: DiffKind::Delete,
            a_line: Some(i),
            b_line: None,
            text: (*line).to_string(),
        });
    }
    for (j, line) in b.iter().enumerate().skip(common) {
        out.push(DiffLine {
            kind: DiffKind::Insert,
            a_line: None,
            b_line: Some(j),
            text: (*line).to_string(),
        });
    }
    out
}

/// `(equal, inserted, deleted)` counts for a diff.
pub fn diff_counts(diff: &[DiffLine]) -> (usize, usize, usize) {
    let mut equal = 0;
    let mut inserted = 0;
    let mut deleted = 0;
    for line in diff {
        match line.kind {
            DiffKind::Equal => equal += 1,
            DiffKind::Insert => inserted += 1,
            DiffKind::Delete => deleted += 1,
        }
    }
    (equal, inserted, deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_documents_are_all_equal() {
        let diff = diff_lines("a\nb\nc\n", "a\nb\nc\n");
        assert!(diff.iter().all(|d| d.kind == DiffKind::Equal));
        assert_eq!(diff_counts(&diff), (4, 0, 0));
    }

    #[test]
    fn huge_documents_fall_back_but_still_show_both_sides() {
        // 2001 * 2001 > MAX_CELLS forces the positional fallback.
        let n = 2001;
        let a_lines: Vec<String> = (0..n).map(|i| format!("line {i}")).collect();
        let mut b_lines = a_lines.clone();
        b_lines[1000] = "changed".to_string();
        let diff = diff_lines(&a_lines.join("\n"), &b_lines.join("\n"));

        let deleted = diff.iter().find(|d| d.kind == DiffKind::Delete).unwrap();
        let inserted = diff.iter().find(|d| d.kind == DiffKind::Insert).unwrap();
        assert_eq!(deleted.text, "line 1000");
        assert_eq!(inserted.text, "changed");
        assert_eq!(diff_counts(&diff), (n - 1, 1, 1));
    }

    #[test]
    fn detects_change_in_the_middle() {
        let diff = diff_lines("a\nb\nc", "a\nx\nc");
        let kinds: Vec<_> = diff.iter().map(|d| d.kind).collect();
        assert_eq!(
            kinds,
            vec![
                DiffKind::Equal,
                DiffKind::Delete,
                DiffKind::Insert,
                DiffKind::Equal
            ]
        );
        assert_eq!(diff_counts(&diff), (2, 1, 1));
        let deleted = diff.iter().find(|d| d.kind == DiffKind::Delete).unwrap();
        assert_eq!(deleted.text, "b");
        assert_eq!(deleted.a_line, Some(1));
    }

    #[test]
    fn crlf_input_matches_lf_input() {
        let diff = diff_lines("line1\r\nline2\r\n", "line1\nline2\n");
        assert!(diff.iter().all(|d| d.kind == DiffKind::Equal));
        assert_eq!(diff_counts(&diff), (3, 0, 0));
    }

    #[test]
    fn detects_pure_insert_and_delete() {
        let diff = diff_lines("a\nc", "a\nb\nc");
        assert_eq!(diff_counts(&diff), (2, 1, 0));
        let diff = diff_lines("a\nb\nc", "a\nc");
        assert_eq!(diff_counts(&diff), (2, 0, 1));
    }
}
