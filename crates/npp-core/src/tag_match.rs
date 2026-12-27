//! XML/HTML tag and attribute matching for the editor's tag-match highlight.
//!
//! Ported from Notepad++'s `XmlMatchedTagsHighlighter` behavior: when the
//! caret is inside a tag, highlight the matching open/close tag delimiters and
//! (optionally) the attribute spans of the open tag.

/// Character ranges to highlight for a tag match.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagMatch {
    /// Ranges covering the `<name` head and `>` / `/>` tail of the matched tags.
    pub tag_spans: Vec<(usize, usize)>,
    /// Ranges covering attribute assignments (`name="value"`) in the open tag.
    pub attr_spans: Vec<(usize, usize)>,
}

impl TagMatch {
    pub fn is_empty(&self) -> bool {
        self.tag_spans.is_empty()
    }
}

#[derive(Debug, Clone)]
struct RawTag {
    start: usize,
    end: usize,
    name_end: usize,
    attrs: Vec<(usize, usize)>,
    closing: bool,
    self_closing: bool,
    name: String,
}

/// Match the tag at `caret` (character index) in `text`, case-sensitively.
pub fn match_tags_at(text: &str, caret: usize) -> TagMatch {
    match_tags_at_with_case(text, caret, true)
}

/// Match the tag at `caret` using the rules of Notepad++'s `tagMatch` for
/// `language`: XML is case-sensitive while HTML-like languages ignore ASCII
/// case, and PHP/ASP/JSP code blocks (`<?...?>`, `<%...%>`) are skipped.
pub fn match_tags_at_for_language(text: &str, caret: usize, language: &str) -> TagMatch {
    let Some(caret_byte) = char_to_byte(text, caret) else {
        return TagMatch::default();
    };
    let code_blocks = match language {
        "php" => Some(("<?", "?>")),
        "asp" | "jsp" => Some(("<%", "%>")),
        _ => None,
    };
    if let Some((open, close)) = code_blocks
        && inside_code_block(text, caret_byte, open, close)
    {
        return TagMatch::default();
    }
    match_tags_at_with_case(text, caret, language == "xml")
}

fn inside_code_block(text: &str, caret_byte: usize, open: &str, close: &str) -> bool {
    let prefix = &text[..caret_byte.min(text.len())];
    let Some(open_pos) = prefix.rfind(open) else {
        return false;
    };
    match prefix.rfind(close) {
        Some(close_pos) => close_pos >= open_pos + open.len(),
        None => true,
    }
}

fn match_tags_at_with_case(text: &str, caret: usize, case_sensitive: bool) -> TagMatch {
    let Some(caret_byte) = char_to_byte(text, caret) else {
        return TagMatch::default();
    };
    let tags = parse_tags(text);
    if tags.is_empty() {
        return TagMatch::default();
    }
    let Some(index) = tags
        .iter()
        .rposition(|tag| tag.start < caret_byte && caret_byte < tag.end)
    else {
        return TagMatch::default();
    };
    let tag = &tags[index];
    let same_name = |a: &str, b: &str| {
        if case_sensitive {
            a == b
        } else {
            a.eq_ignore_ascii_case(b)
        }
    };

    let mut matched_tags: Vec<&RawTag> = Vec::new();
    if tag.closing {
        let mut depth = 1usize;
        let mut open = None;
        for candidate in tags[..index].iter().rev() {
            if !same_name(&candidate.name, &tag.name) || candidate.self_closing {
                continue;
            }
            if candidate.closing {
                depth += 1;
            } else {
                depth -= 1;
                if depth == 0 {
                    open = Some(candidate);
                    break;
                }
            }
        }
        let Some(open) = open else {
            return TagMatch::default();
        };
        matched_tags.push(open);
        matched_tags.push(tag);
    } else if tag.self_closing {
        matched_tags.push(tag);
    } else {
        let mut depth = 1usize;
        let mut close = None;
        for candidate in tags[index + 1..].iter() {
            if !same_name(&candidate.name, &tag.name) || candidate.self_closing {
                continue;
            }
            if candidate.closing {
                depth -= 1;
                if depth == 0 {
                    close = Some(candidate);
                    break;
                }
            } else {
                depth += 1;
            }
        }
        let Some(close) = close else {
            return TagMatch::default();
        };
        matched_tags.push(tag);
        matched_tags.push(close);
    }

    let mut tag_spans = Vec::new();
    for matched in &matched_tags {
        push_char_span(text, matched.start, matched.name_end, &mut tag_spans);
        let tail = if !matched.closing && matched.self_closing {
            2
        } else {
            1
        };
        push_char_span(
            text,
            matched.end.saturating_sub(tail),
            matched.end,
            &mut tag_spans,
        );
    }
    let open_tag = matched_tags
        .iter()
        .find(|tag| !tag.closing)
        .copied()
        .unwrap_or(tag);
    let mut attr_spans = Vec::new();
    for &(start, end) in &open_tag.attrs {
        push_char_span(text, start, end, &mut attr_spans);
    }
    TagMatch {
        tag_spans,
        attr_spans,
    }
}

fn push_char_span(text: &str, start: usize, end: usize, out: &mut Vec<(usize, usize)>) {
    if start >= end || end > text.len() {
        return;
    }
    let (Some(s), Some(e)) = (char_index_of(text, start), char_index_of(text, end)) else {
        return;
    };
    if e > s {
        out.push((s, e));
    }
}

fn char_index_of(text: &str, byte: usize) -> Option<usize> {
    if byte > text.len() || !text.is_char_boundary(byte) {
        return None;
    }
    Some(text[..byte].chars().count())
}

fn char_to_byte(text: &str, char_idx: usize) -> Option<usize> {
    if char_idx == text.chars().count() {
        return Some(text.len());
    }
    text.char_indices().nth(char_idx).map(|(b, _)| b)
}

fn parse_tags(text: &str) -> Vec<RawTag> {
    let bytes = text.as_bytes();
    let mut tags = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if text[i..].starts_with("<!--") {
            match text[i + 4..].find("-->") {
                Some(pos) => i = i + 4 + pos + 3,
                None => break,
            }
            continue;
        }
        if text[i..].starts_with("<![CDATA[") {
            match text[i + 9..].find("]]>") {
                Some(pos) => i = i + 9 + pos + 3,
                None => break,
            }
            continue;
        }
        if text[i..].starts_with("<?") {
            match text[i + 2..].find("?>") {
                Some(pos) => i = i + 2 + pos + 2,
                None => break,
            }
            continue;
        }
        if text[i..].starts_with("<!") {
            let mut k = i + 2;
            let mut quote = None;
            while k < bytes.len() {
                let c = bytes[k];
                if let Some(q) = quote {
                    if c == q {
                        quote = None;
                    }
                } else if c == b'"' || c == b'\'' {
                    quote = Some(c);
                } else if c == b'>' {
                    k += 1;
                    break;
                }
                k += 1;
            }
            i = k.max(i + 1);
            continue;
        }

        let mut j = i + 1;
        let closing = j < bytes.len() && bytes[j] == b'/';
        if closing {
            j += 1;
        }
        let name_start = j;
        while j < bytes.len() {
            let c = bytes[j];
            if c.is_ascii_whitespace() || matches!(c, b'/' | b'>' | b'"' | b'\'') {
                break;
            }
            j += 1;
        }
        let name_end = j;
        let valid_start = name_end > name_start && {
            let first = bytes[name_start];
            first.is_ascii_alphabetic() || first == b'_' || first == b':' || first >= 0x80
        };
        if !valid_start {
            i += 1;
            continue;
        }
        let name = text[name_start..name_end].to_string();

        let mut k = name_end;
        let mut quote = None;
        let mut end = None;
        while k < bytes.len() {
            let c = bytes[k];
            if let Some(q) = quote {
                if c == q {
                    quote = None;
                }
            } else if c == b'"' || c == b'\'' {
                quote = Some(c);
            } else if c == b'>' {
                end = Some(k + 1);
                break;
            }
            k += 1;
        }
        let Some(end) = end else {
            break;
        };
        let mut last = end - 1;
        while last > name_end && bytes[last - 1].is_ascii_whitespace() {
            last -= 1;
        }
        let self_closing = !closing && last > name_end && bytes[last - 1] == b'/';
        let attrs = if closing {
            Vec::new()
        } else {
            let attr_end = if self_closing { last - 1 } else { end - 1 };
            parse_attributes(text, name_end, attr_end)
        };
        tags.push(RawTag {
            start: i,
            end,
            name_end,
            attrs,
            closing,
            self_closing,
            name,
        });
        i = end;
    }
    tags
}

fn parse_attributes(text: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut attrs = Vec::new();
    let mut i = start;
    while i < end {
        while i < end && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= end {
            break;
        }
        let attr_start = i;
        while i < end && !bytes[i].is_ascii_whitespace() && !matches!(bytes[i], b'=' | b'>' | b'/')
        {
            i += 1;
        }
        let key_end = i;
        if key_end == attr_start {
            i += 1;
            continue;
        }
        while i < end && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        // Upstream `getAttributesPos` only records `name=value` pairs;
        // valueless attributes are ignored.
        if i >= end || bytes[i] != b'=' {
            i = key_end;
            continue;
        }
        i += 1;
        while i < end && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < end && (bytes[i] == b'"' || bytes[i] == b'\'') {
            let quote = bytes[i];
            i += 1;
            while i < end && bytes[i] != quote {
                i += 1;
            }
            if i < end {
                i += 1;
            }
        } else {
            while i < end && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
        }
        let attr_end = i.max(key_end).min(end);
        if attr_end > attr_start {
            attrs.push((attr_start, attr_end));
        }
    }
    attrs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slice(text: &str, spans: &[(usize, usize)]) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        spans
            .iter()
            .map(|&(s, e)| chars[s..e].iter().collect())
            .collect()
    }

    #[test]
    fn matches_open_tag_from_open_and_close_positions() {
        let text = "<div><span class=\"a > b\" id='x'>hi</span></div>";
        let caret_open = text.chars().position(|c| c == 's').unwrap();
        let m = match_tags_at(text, caret_open);
        assert_eq!(slice(text, &m.tag_spans), vec!["<span", ">", "</span", ">"]);
        assert_eq!(
            slice(text, &m.attr_spans),
            vec!["class=\"a > b\"", "id='x'"]
        );
        let close_pos = text.chars().count() - 8;
        let m2 = match_tags_at(text, close_pos);
        assert_eq!(
            slice(text, &m2.tag_spans),
            vec!["<span", ">", "</span", ">"]
        );
    }

    #[test]
    fn handles_nested_same_name_tags() {
        let text = "<a><a>x</a></a>";
        // Caret inside the outer close tag.
        let caret = text.chars().count() - 2;
        let m = match_tags_at(text, caret);
        assert_eq!(slice(text, &m.tag_spans), vec!["<a", ">", "</a", ">"]);
        assert!(m.tag_spans.contains(&(0, 2)));
        assert!(m.tag_spans.contains(&(11, 14)));
    }

    #[test]
    fn self_closing_and_unmatched_tags() {
        let text = "<br/>x";
        let m = match_tags_at(text, 1);
        assert_eq!(slice(text, &m.tag_spans), vec!["<br", "/>"]);
        let text2 = "<div>text</span>";
        assert!(match_tags_at(text2, 1).is_empty());
        assert!(match_tags_at("plain text", 3).is_empty());
    }

    #[test]
    fn case_insensitive_for_html_and_code_blocks_skipped() {
        let html = "<DIV>x</div>";
        assert!(match_tags_at(html, 2).is_empty());
        let m = match_tags_at_for_language(html, 2, "html");
        assert_eq!(slice(html, &m.tag_spans), vec!["<DIV", ">", "</div", ">"]);
        let xml = "<DIV>x</div>";
        assert!(match_tags_at_for_language(xml, 2, "xml").is_empty());
        let php = "<?php $s = '<div>x</div>'; ?>";
        let inside = php.find("<div>").unwrap() + 2;
        assert!(match_tags_at_for_language(php, inside, "php").is_empty());
        let outside = "<div>x</div><?php echo 1; ?>";
        assert!(!match_tags_at_for_language(outside, 2, "php").is_empty());
        let asp = "<% \"<div></div>\" %><div>x</div>";
        let inside = asp.find("<div>").unwrap() + 2;
        assert!(match_tags_at_for_language(asp, inside, "asp").is_empty());
    }

    #[test]
    fn caret_must_be_inside_tag_brackets() {
        let text = "<div>x</div>";
        // Immediately before `<` and immediately after `>` are outside.
        assert!(match_tags_at(text, 0).is_empty());
        assert!(match_tags_at(text, 5).is_empty());
        assert!(!match_tags_at(text, 1).is_empty());
        assert!(!match_tags_at(text, 4).is_empty());
    }

    #[test]
    fn only_assignment_attributes_are_matched() {
        let text = "<input disabled href=http://x class=\"y\"/>";
        let m = match_tags_at(text, 2);
        assert_eq!(
            slice(text, &m.attr_spans),
            vec!["href=http://x", "class=\"y\""]
        );
    }

    #[test]
    fn ignores_comments_and_declarations() {
        let text = "<!-- <div> --><?xml version=\"1.0\"?><div>x</div>";
        let comment_caret = text.chars().position(|c| c == 'd').unwrap();
        assert!(match_tags_at(text, comment_caret).is_empty());
        let div_start = text.rfind("<div").unwrap();
        let div_caret = text[..div_start].chars().count() + 2;
        let m = match_tags_at(text, div_caret);
        assert_eq!(slice(text, &m.tag_spans), vec!["<div", ">", "</div", ">"]);
    }
}
