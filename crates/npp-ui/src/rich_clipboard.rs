//! Rich clipboard metadata attached to plain-text editor copies.
//!
//! GPUI 0.3.0 exposes only plain text plus an opaque metadata string, and its
//! platform backends do not publish native `HTML Format` / `Rich Text Format`
//! clipboard flavors. To keep plain-text copy/paste and clipboard history
//! intact while carrying rich snippets for GPUI-aware consumers, copies attach
//! a versioned JSON metadata document containing escaped HTML and RTF bodies.
//! External applications still receive only the plain-text clipboard entry.

use std::fmt::Write as _;

use gpui::ClipboardItem;
use serde::{Deserialize, Serialize};

/// Maximum UTF-8 byte length of copied text that gets rich metadata.
/// Larger selections stay plain text to bound clipboard and memory cost.
pub(crate) const RICH_METADATA_TEXT_LIMIT: usize = 256 * 1024;

/// Schema version of [`RichClipboardMetadata`].
pub(crate) const RICH_METADATA_VERSION: u32 = 1;

/// JSON payload stored in GPUI's opaque clipboard metadata field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RichClipboardMetadata {
    pub version: u32,
    pub html: String,
    pub rtf: String,
}

/// Builds a GPUI clipboard item containing plain text plus HTML/RTF metadata.
///
/// Returns a plain-text-only item for empty text or selections larger than
/// [`RICH_METADATA_TEXT_LIMIT`].
pub(crate) fn clipboard_item_for_text(text: &str) -> ClipboardItem {
    if text.is_empty() || text.len() > RICH_METADATA_TEXT_LIMIT {
        return ClipboardItem::new_string(text.to_string());
    }
    let metadata = RichClipboardMetadata {
        version: RICH_METADATA_VERSION,
        html: html_document(text),
        rtf: rtf_document(text),
    };
    ClipboardItem::new_string_with_json_metadata(text.to_string(), metadata)
}

/// Builds a minimal UTF-8 HTML document whose `<pre>` preserves whitespace.
pub(crate) fn html_document(text: &str) -> String {
    let mut html = String::with_capacity(text.len() + 128);
    html.push_str(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n</head>\n<body>\n<pre>",
    );
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            '\'' => html.push_str("&#39;"),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                html.push('\n');
            }
            '\n' | '\t' => html.push(ch),
            ch if ch.is_ascii_control() => {}
            _ => html.push(ch),
        }
    }
    html.push_str("</pre>\n</body>\n</html>\n");
    html
}

/// Builds an RTF 1 document that renders the text in a monospace font.
pub(crate) fn rtf_document(text: &str) -> String {
    let mut rtf = String::with_capacity(text.len() + 128);
    rtf.push_str(
        "{\\rtf1\\ansi\\ansicpg1252\\deff0\\nouicompat\
         {\\fonttbl{\\f0\\fmodern\\fcharset0 Consolas;}}\
         \\viewkind4\\uc1\\pard\\f0\\fs20 ",
    );
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => rtf.push_str("\\\\"),
            '{' => rtf.push_str("\\{"),
            '}' => rtf.push_str("\\}"),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                rtf.push_str("\\par ");
            }
            '\n' => rtf.push_str("\\par "),
            '\t' => rtf.push_str("\\tab "),
            ch if ch.is_ascii_control() => {}
            ch if ch.is_ascii() => rtf.push(ch),
            ch => {
                let mut utf16 = [0u16; 2];
                for unit in ch.encode_utf16(&mut utf16) {
                    // RTF \uN takes a signed 16-bit decimal code unit.
                    let _ = write!(rtf, "\\u{}?", *unit as i16);
                }
            }
        }
    }
    rtf.push('}');
    rtf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_escapes_markup_and_keeps_whitespace() {
        let html = html_document("<b>& \"x\" 'y'\n\tindent");
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("<pre>&lt;b&gt;&amp; &quot;x&quot; &#39;y&#39;\n\tindent</pre>"));
    }

    #[test]
    fn rtf_escapes_control_words_and_unicode() {
        let rtf = rtf_document("a\\b {c}\r\n\t日本語😀");
        assert!(rtf.starts_with("{\\rtf1"));
        assert!(rtf.contains("a\\\\b \\{c\\}"));
        assert!(rtf.contains("\\par \\tab "));
        // Japanese code points (signed 16-bit where > 0x7FFF) and an emoji
        // surrogate pair.
        assert!(rtf.contains("\\u26085?\\u26412?\\u-30050?"));
        assert!(rtf.contains("\\u-10179?\\u-8704?"));
        assert!(rtf.ends_with('}'));
    }

    #[test]
    fn html_and_rtf_share_ascii_control_character_handling() {
        let text = "a\x00b\x08c\r\nd\re\tf";
        let html = html_document(text);
        assert!(html.contains("<pre>abc\nd\ne\tf</pre>"));
        assert!(
            !html
                .chars()
                .any(|ch| ch.is_ascii_control() && !"\n\t".contains(ch))
        );

        let rtf = rtf_document(text);
        assert!(rtf.contains("abc\\par d\\par e\\tab f"));
    }

    #[test]
    fn text_at_exact_limit_keeps_rich_metadata() {
        let text = "a".repeat(RICH_METADATA_TEXT_LIMIT);
        let item = clipboard_item_for_text(&text);
        assert_eq!(item.text().as_deref(), Some(text.as_str()));
        assert!(item.metadata().is_some());
    }

    #[test]
    fn clipboard_item_keeps_plain_text_and_json_metadata() {
        let text = "let x = a < b;\n// 日本語";
        let item = clipboard_item_for_text(text);
        assert_eq!(item.text().as_deref(), Some(text));
        let metadata: RichClipboardMetadata =
            serde_json::from_str(item.metadata().expect("metadata")).expect("json");
        assert_eq!(metadata.version, RICH_METADATA_VERSION);
        assert!(metadata.html.contains("a &lt; b;"));
        assert!(metadata.rtf.contains("\\u26085?\\u26412?\\u-30050?"));
    }

    #[test]
    fn empty_and_oversized_text_use_plain_clipboard_items() {
        let empty = clipboard_item_for_text("");
        assert!(empty.metadata().is_none());

        let large = "a".repeat(RICH_METADATA_TEXT_LIMIT + 1);
        let item = clipboard_item_for_text(&large);
        assert!(item.metadata().is_none());
        assert_eq!(item.text().as_deref(), Some(large.as_str()));
    }
}
