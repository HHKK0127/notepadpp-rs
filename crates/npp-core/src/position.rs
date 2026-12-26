//! UTF-16 ⇄ character-offset conversion and LSP position utilities.
//!
//! The MCP API uses LSP-compatible `{ line, character }` positions where
//! `character` is a UTF-16 code-unit offset (surrogate pairs count as 2),
//! matching VS Code and other LSP clients.  EditorState internally uses
//! Rust `char` indices.
//!
//! Out-of-range inputs are clamped to the end of the text.  Char-offset
//! inputs (`char_to_utf16`, `char_to_lsp`) also assert `offset <= char_count`
//! in debug builds so byte-vs-char confusion surfaces during development.
//!
//! All functions are O(n) in the text length.  Callers should cache the
//! result for repeated access to the same text.
//!
//! GPL-3.0-or-later — Notepad++ RS project.

/// A 0-based position in LSP terms: line number and UTF-16 code-unit column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LspPosition {
    pub line: u32,
    pub character: u32,
}

/// A range in LSP terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LspRange {
    pub start: LspPosition,
    pub end: LspPosition,
}

/// Convert a UTF-16 code-unit offset to a Rust char offset.
///
/// `text` is the full document text; `utf16_offset` is a 0-based UTF-16
/// code-unit index.  Surrogate pairs (outside BMP) count as 2 units.
/// Returns the char index whose UTF-16 span contains `utf16_offset`.
pub fn utf16_to_char(text: &str, utf16_offset: usize) -> usize {
    let total = text.chars().map(|c| c.len_utf16()).sum::<usize>();
    if utf16_offset > total {
        return text.chars().count();
    }
    let mut utf16 = 0usize;
    for (i, ch) in text.chars().enumerate() {
        if utf16 >= utf16_offset {
            return i;
        }
        let next = utf16 + ch.len_utf16();
        if next > utf16_offset {
            return i;
        }
        utf16 = next;
    }
    text.chars().count()
}

/// Convert a Rust char offset to a UTF-16 code-unit offset.
pub fn char_to_utf16(text: &str, char_offset: usize) -> usize {
    let len = text.chars().count();
    debug_assert!(
        char_offset <= len,
        "char_offset {char_offset} exceeds char length {len}"
    );
    let clamped = char_offset.min(len);
    text.chars().take(clamped).map(char::len_utf16).sum()
}

/// Convert an LSP `{ line, character }` to a Rust char offset.
///
/// `text` is the full document text.  Lines are 0-based.
/// `character` is a UTF-16 code-unit offset within the line.
/// Returns the char index of the first character whose UTF-16 span
/// contains the given code-unit offset.
pub fn lsp_to_char(text: &str, pos: LspPosition) -> usize {
    let mut line = 0u32;
    let mut line_utf16 = 0usize;
    for (char_idx, ch) in text.chars().enumerate() {
        if line > pos.line {
            break;
        }
        if ch == '\n' {
            if line == pos.line {
                return char_idx;
            }
            line += 1;
            line_utf16 = 0;
        } else if line == pos.line {
            let next = line_utf16 + ch.len_utf16();
            if next > pos.character as usize {
                return char_idx;
            }
            line_utf16 = next;
        }
    }
    text.chars().count()
}

/// Convert a Rust char offset to an LSP `{ line, character }`.
pub fn char_to_lsp(text: &str, char_offset: usize) -> LspPosition {
    let len = text.chars().count();
    debug_assert!(
        char_offset <= len,
        "char_offset {char_offset} exceeds char length {len}"
    );
    let clamped = char_offset.min(len);
    let mut line = 0u32;
    let mut col_utf16 = 0u32;
    for (char_idx, ch) in text.chars().enumerate() {
        if char_idx >= clamped {
            break;
        }
        if ch == '\n' {
            line += 1;
            col_utf16 = 0;
        } else {
            col_utf16 += ch.len_utf16() as u32;
        }
    }
    LspPosition {
        line,
        character: col_utf16,
    }
}

/// Apply an LSP text edit (replace `range` with `new_text`) to `text`,
/// returning the new string, or `None` if the range is invalid.
///
/// `range.end` is exclusive — the character at `range.end.character` is
/// the first character NOT included in the replacement.
pub fn apply_lsp_edit(text: &str, range: LspRange, new_text: &str) -> Option<String> {
    let start_char = lsp_to_char(text, range.start);
    let end_char = lsp_to_char(text, range.end);
    if end_char < start_char || end_char > text.chars().count() {
        return None;
    }
    let mut out: String = text.chars().take(start_char).collect();
    out.push_str(new_text);
    out.extend(text.chars().skip(end_char));
    Some(out)
}

/// Clamp an optional char range `(start, end)` to `[0, text.chars().count()]`.
pub fn clamp_char_range(text: &str, range: Option<(usize, usize)>) -> (usize, usize) {
    let len = text.chars().count();
    match range {
        Some((start, end)) => {
            let start = start.min(len);
            let end = end.min(len).max(start);
            (start, end)
        }
        None => (0, len),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_to_char_ascii() {
        assert_eq!(utf16_to_char("hello", 0), 0);
        assert_eq!(utf16_to_char("hello", 2), 2);
        assert_eq!(utf16_to_char("hello", 5), 5);
    }

    #[test]
    fn utf16_to_char_bmp() {
        let text = "héllo";
        assert_eq!(utf16_to_char(text, 0), 0);
        assert_eq!(utf16_to_char(text, 1), 1);
        assert_eq!(utf16_to_char(text, 2), 2);
    }

    #[test]
    fn utf16_to_char_surrogate_pair() {
        let text = "a😀b";
        assert_eq!(utf16_to_char(text, 0), 0);
        assert_eq!(utf16_to_char(text, 1), 1); // 'a'
        assert_eq!(utf16_to_char(text, 2), 1); // 2nd unit of surrogate
        assert_eq!(utf16_to_char(text, 3), 2); // 'b'
    }

    #[test]
    fn utf16_to_char_past_end() {
        assert_eq!(utf16_to_char("hi", 100), 2);
    }

    #[test]
    fn char_to_utf16_ascii() {
        assert_eq!(char_to_utf16("hello", 0), 0);
        assert_eq!(char_to_utf16("hello", 2), 2);
        assert_eq!(char_to_utf16("hello", 5), 5);
    }

    #[test]
    fn char_to_utf16_surrogate() {
        let text = "a😀b";
        assert_eq!(char_to_utf16(text, 0), 0);
        assert_eq!(char_to_utf16(text, 1), 1); // 'a'
        assert_eq!(char_to_utf16(text, 2), 3); // '😀' → 2 units
        assert_eq!(char_to_utf16(text, 3), 4); // 'b'
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "exceeds char length")]
    fn char_to_utf16_asserts_on_out_of_range_offset() {
        char_to_utf16("hi", 3);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "exceeds char length")]
    fn char_to_lsp_asserts_on_out_of_range_offset() {
        char_to_lsp("hi", 3);
    }

    #[test]
    fn lsp_to_char_basic() {
        let text = "ab\ncde\n";
        assert_eq!(
            lsp_to_char(
                text,
                LspPosition {
                    line: 0,
                    character: 0
                }
            ),
            0
        );
        assert_eq!(
            lsp_to_char(
                text,
                LspPosition {
                    line: 0,
                    character: 2
                }
            ),
            2
        );
        assert_eq!(
            lsp_to_char(
                text,
                LspPosition {
                    line: 1,
                    character: 0
                }
            ),
            3
        );
        assert_eq!(
            lsp_to_char(
                text,
                LspPosition {
                    line: 1,
                    character: 3
                }
            ),
            6
        );
    }

    #[test]
    fn lsp_to_char_multibyte_column() {
        let text = "a\n😀bc";
        // Line 1: 😀(utf16=2) b(utf16=1) c(utf16=1)
        assert_eq!(
            lsp_to_char(
                text,
                LspPosition {
                    line: 1,
                    character: 0
                }
            ),
            2
        );
        assert_eq!(
            lsp_to_char(
                text,
                LspPosition {
                    line: 1,
                    character: 1
                }
            ),
            2
        );
        assert_eq!(
            lsp_to_char(
                text,
                LspPosition {
                    line: 1,
                    character: 2
                }
            ),
            3
        );
        assert_eq!(
            lsp_to_char(
                text,
                LspPosition {
                    line: 1,
                    character: 3
                }
            ),
            4
        );
    }

    #[test]
    fn char_to_lsp_basic() {
        let text = "ab\ncde\n";
        assert_eq!(
            char_to_lsp(text, 0),
            LspPosition {
                line: 0,
                character: 0
            }
        );
        assert_eq!(
            char_to_lsp(text, 2),
            LspPosition {
                line: 0,
                character: 2
            }
        );
        assert_eq!(
            char_to_lsp(text, 3),
            LspPosition {
                line: 1,
                character: 0
            }
        );
        assert_eq!(
            char_to_lsp(text, 6),
            LspPosition {
                line: 1,
                character: 3
            }
        );
    }

    #[test]
    fn char_to_lsp_multibyte() {
        let text = "a😀bc";
        // Char 2 = 'b'. UTF-16 column = 1 ('a') + 2 ('😀') = 3
        assert_eq!(
            char_to_lsp(text, 2),
            LspPosition {
                line: 0,
                character: 3
            }
        );
        // Char 3 = 'c'. UTF-16 column = 1 + 2 + 1 = 4
        assert_eq!(
            char_to_lsp(text, 3),
            LspPosition {
                line: 0,
                character: 4
            }
        );
    }

    #[test]
    fn lsp_roundtrip_preserves_ascii() {
        let text = "hello world";
        for i in 0..text.chars().count() {
            let lsp = char_to_lsp(text, i);
            let back = lsp_to_char(text, lsp);
            assert_eq!(back, i, "roundtrip failed at char {i}");
        }
    }

    #[test]
    fn lsp_roundtrip_preserves_multibyte() {
        let text = "aé😀本✓";
        for i in 0..text.chars().count() {
            let lsp = char_to_lsp(text, i);
            let back = lsp_to_char(text, lsp);
            assert_eq!(back, i, "roundtrip failed at char {i}");
        }
    }

    #[test]
    fn lsp_roundtrip_multiline_multibyte() {
        let text = "ab\nc😀e\nf本g";
        for i in 0..text.chars().count() {
            let lsp = char_to_lsp(text, i);
            let back = lsp_to_char(text, lsp);
            assert_eq!(back, i, "roundtrip failed at char {i}");
        }
    }

    #[test]
    fn apply_lsp_edit_replaces_range() {
        let text = "hello world";
        let edited = apply_lsp_edit(
            text,
            LspRange {
                start: LspPosition {
                    line: 0,
                    character: 6,
                },
                end: LspPosition {
                    line: 0,
                    character: 11,
                },
            },
            "rust",
        );
        assert_eq!(edited, Some("hello rust".to_string()));
    }

    #[test]
    fn apply_lsp_edit_multibyte() {
        let text = "a😀bc";
        // '😀' at UTF-16 offsets 1-2, 'b' at offset 3
        // end is exclusive → offset 4 = first char AFTER 'b'
        let edited = apply_lsp_edit(
            text,
            LspRange {
                start: LspPosition {
                    line: 0,
                    character: 1,
                },
                end: LspPosition {
                    line: 0,
                    character: 4,
                },
            },
            "X",
        );
        assert_eq!(edited, Some("aXc".to_string()));
    }

    #[test]
    fn clamp_char_range_clamps() {
        assert_eq!(clamp_char_range("hello", Some((2, 4))), (2, 4));
        assert_eq!(clamp_char_range("hi", Some((10, 20))), (2, 2));
        assert_eq!(clamp_char_range("hi", None), (0, 2));
        assert_eq!(clamp_char_range("hi", Some((4, 1))), (2, 2));
    }
}
