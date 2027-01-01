//! User Defined Language lexer (upstream `LexUser.cxx` compatible subset).
//!
//! Extends the original line-based UDL tokenizer with LexUser's nesting stack:
//! `<WordsStyle name="DELIMITERSn" nesting="...">`, `COMMENTS` and
//! `LINE COMMENTS` nesting masks control which delimiters, comments,
//! keywords, operators and numbers are recognised inside them, and nested
//! delimiters/comments push frames that return to the enclosing state when
//! closed. Numbers follow LexUser's `IsNumber` state machine (including
//! negative prefixes, extras/suffix combinations and boundary checks).

use super::code::{
    is_udl_whitespace, match_udl_token, scan_number, scan_udl_suffix, token_matches,
};
use super::*;
use crate::udl::UdlKeywordSeparator;

/// Upstream LexUser `IsNumber` scanner for UDL numeric literals.
impl Lexer {
    pub(in crate::lexer) fn tokenize_udl(
        &self,
        line: &str,
        mut state: LexState,
    ) -> (Vec<Token>, LexState) {
        let Some(rules) = self.udl_rules.as_deref() else {
            return (Vec::new(), state);
        };
        let chars: Vec<char> = line.chars().collect();
        let n = chars.len();

        // Backwards compatibility with callers that only set the legacy
        // `udl_delimiter` / `in_block_comment` fields.
        if state.udl_frames.is_empty() {
            if let Some(group) = state.udl_delimiter {
                state
                    .udl_frames
                    .push(UdlNestedFrame::Delimiter { group, entry: 0 });
            }
            if state.in_block_comment {
                state.udl_frames.push(UdlNestedFrame::Comment);
            }
        }

        let mut tokens = Vec::new();
        let mut i = 0usize;
        let skip_next_char = std::mem::take(&mut state.udl_skip_next_char);
        // An upstream EOL escape consumes one character after the newline.
        // When the next line is empty that character is the empty line's own
        // newline, so the escape does not fire again at that same newline.
        let skip_consumed_by_empty_line = skip_next_char && n == 0;
        let mut delimiter_closed_at_line_end = false;
        let pending_multipart = state.udl_multipart_pending.take();
        // Continue a C-like string/char literal opened on a previous line.
        if let Some(quote) = state.in_string {
            let (end, closed) = self.scan_string_body(&chars, 0, quote, false);
            let kind = if quote == '\'' {
                TokenKind::Char
            } else {
                TokenKind::String
            };
            push_udl_token(&mut tokens, 0, end, kind);
            i = end;
            if closed {
                state.in_string = None;
            }
        }
        // An upstream `((EOL ...))` escape entry at the previous EOL skips
        // exactly one character at the start of this line.
        if i == 0 && skip_next_char && n > 0 {
            match state.udl_frames.last().copied() {
                Some(UdlNestedFrame::Delimiter { group, .. }) => {
                    push_udl_token(&mut tokens, 0, 1, TokenKind::Delimiter(group));
                    i = 1;
                }
                Some(UdlNestedFrame::Comment) => {
                    push_udl_token(&mut tokens, 0, 1, TokenKind::Comment);
                    i = 1;
                }
                Some(UdlNestedFrame::LineComment) => {
                    push_udl_token(&mut tokens, 0, 1, TokenKind::CommentLine);
                    i = 1;
                }
                None => {}
            }
        }
        if state.in_string.is_some() {
            state.udl_multipart_pending = pending_multipart;
        } else if let Some(pending) = pending_multipart
            && let Some(end) =
                self.continue_udl_multipart(&chars, i, &pending, rules, &mut state, &mut tokens)
        {
            i = end;
        }
        while i < n {
            let Some(frame) = state.udl_frames.last().copied() else {
                i = self.step_udl_code(&chars, i, rules, &mut state, &mut tokens);
                continue;
            };
            match frame {
                UdlNestedFrame::Delimiter { group, entry } => {
                    let Some((rule, entry_rule)) = udl_frame_entry(rules, group, entry) else {
                        state.udl_frames.pop();
                        continue;
                    };
                    let kind = TokenKind::Delimiter(group);
                    // First, check escape sequence (skip escape + one char).
                    if let Some(len) =
                        match_udl_token(&entry_rule.escape, &chars, i, self.case_ignored)
                    {
                        let end = (i + len + 1).min(n);
                        push_udl_token(&mut tokens, i, end, kind);
                        i = end;
                        continue;
                    }
                    // Second, check end of the current delimiter entry.
                    if let Some(len) =
                        match_udl_token(&entry_rule.close, &chars, i, self.case_ignored)
                    {
                        let end = (i + len).min(n);
                        push_udl_token(&mut tokens, i, end, kind);
                        state.udl_frames.pop();
                        if end >= n {
                            delimiter_closed_at_line_end = true;
                        }
                        i = end;
                        continue;
                    }
                    // Third, check nested lexer constructs allowed by the
                    // style's upstream `nesting` mask.
                    if let Some(len) = self.udl_nested_step(
                        &chars,
                        i,
                        rule.nesting,
                        kind,
                        rules,
                        &mut state,
                        &mut tokens,
                    ) {
                        i += len;
                        continue;
                    }
                    push_udl_token(&mut tokens, i, i + 1, kind);
                    i += 1;
                }
                UdlNestedFrame::Comment => {
                    let kind = TokenKind::Comment;
                    if let Some(close) = self.comment_end.as_deref()
                        && !close.is_empty()
                        && starts_with(&chars, i, close)
                    {
                        let end = (i + close.chars().count()).min(n);
                        push_udl_token(&mut tokens, i, end, kind);
                        state.udl_frames.pop();
                        i = end;
                        continue;
                    }
                    if let Some(len) = self.udl_nested_step(
                        &chars,
                        i,
                        rules.comment_nesting,
                        kind,
                        rules,
                        &mut state,
                        &mut tokens,
                    ) {
                        i += len;
                        continue;
                    }
                    push_udl_token(&mut tokens, i, i + 1, kind);
                    i += 1;
                }
                UdlNestedFrame::LineComment => {
                    let kind = TokenKind::CommentLine;
                    if let Some(len) =
                        match_udl_token(&rules.comment_line_close, &chars, i, self.case_ignored)
                    {
                        let end = (i + len).min(n);
                        push_udl_token(&mut tokens, i, end, kind);
                        state.udl_frames.pop();
                        i = end;
                        continue;
                    }
                    if let Some(len) = self.udl_nested_step(
                        &chars,
                        i,
                        rules.line_comment_nesting,
                        kind,
                        rules,
                        &mut state,
                        &mut tokens,
                    ) {
                        i += len;
                        continue;
                    }
                    push_udl_token(&mut tokens, i, i + 1, kind);
                    i += 1;
                }
            }
        }

        // Line comments end at end of line, together with anything nested in
        // them, unless an upstream line-continuation marker ends the line.
        let mut continued_line_comment = false;
        let mut eol_frame_action = false;
        if let Some(pos) = state
            .udl_frames
            .iter()
            .position(|frame| matches!(frame, UdlNestedFrame::LineComment))
        {
            let top_line_comment = pos + 1 == state.udl_frames.len();
            if top_line_comment
                && udl_line_comment_continues(
                    &chars,
                    &rules.comment_line_continue,
                    self.case_ignored,
                )
            {
                continued_line_comment = true;
            } else {
                let before = state.udl_frames.len();
                state.udl_frames.truncate(pos);
                if state.udl_frames.len() != before {
                    eol_frame_action = true;
                }
            }
        }
        if !continued_line_comment && !skip_consumed_by_empty_line {
            // Delimiters configured with `((EOL))` close at line end, or
            // escape the first character of the next line.
            let mut closed_at_eol = false;
            while let Some(UdlNestedFrame::Delimiter { group, entry }) =
                state.udl_frames.last().copied()
            {
                let Some((_, entry_rule)) = udl_frame_entry(rules, group, entry) else {
                    state.udl_frames.pop();
                    eol_frame_action = true;
                    continue;
                };
                if entry_rule.escape_at_eol {
                    state.udl_skip_next_char = true;
                    eol_frame_action = true;
                    break;
                }
                if entry_rule.close_at_eol {
                    state.udl_frames.pop();
                    eol_frame_action = true;
                    closed_at_eol = true;
                    // A close-at-EOL consumes the newline and ends the line;
                    // enclosing frames stay open until the next line.
                    break;
                }
                break;
            }
            if !closed_at_eol && (!delimiter_closed_at_line_end || !state.udl_frames.is_empty()) {
                let (can_open, allowed_mask) = match state.udl_frames.last().copied() {
                    None => (true, None),
                    Some(UdlNestedFrame::Comment) => {
                        let mask = rules.comment_nesting;
                        (mask & 0xff != 0, Some(mask))
                    }
                    Some(UdlNestedFrame::Delimiter { group, .. }) => {
                        let mask = rules
                            .delimiters
                            .get((group as usize).saturating_sub(1))
                            .map_or(0, |rule| rule.nesting);
                        (mask & 0xff != 0, Some(mask))
                    }
                    _ => (false, None),
                };
                if can_open
                    && let Some((group, entry)) = find_udl_eol_open(&rules.delimiters, allowed_mask)
                {
                    state.udl_frames.push(UdlNestedFrame::Delimiter {
                        group: (group + 1) as u8,
                        entry,
                    });
                    eol_frame_action = true;
                }
            }
        }
        if eol_frame_action {
            // A frame transition at EOL cannot continue a multi-part keyword
            // that was being matched inside the changed frame.
            state.udl_multipart_pending = None;
        }
        self.sync_udl_state(&mut state);
        (tokens, state)
    }

    fn sync_udl_state(&self, state: &mut LexState) {
        state.udl_delimiter = state.udl_frames.iter().rev().find_map(|frame| match frame {
            UdlNestedFrame::Delimiter { group, .. } => Some(*group),
            _ => None,
        });
        state.in_block_comment = state
            .udl_frames
            .iter()
            .any(|frame| matches!(frame, UdlNestedFrame::Comment));
    }

    /// One tokenization step in normal UDL code (no enclosing frame).
    fn step_udl_code(
        &self,
        chars: &[char],
        i: usize,
        rules: &UdlLexerRules,
        state: &mut LexState,
        tokens: &mut Vec<Token>,
    ) -> usize {
        let n = chars.len();
        let c = chars[i];
        if is_udl_whitespace(c) {
            return i + 1;
        }

        // Upstream `SCE_USER_STYLE_IDENTIFIER` checks IsNumber first. When no
        // number rules are configured, fall back to the generic scanner so
        // legacy literals (`0xFF`, `0b101`, `1_000`) stay numbers.
        match self.scan_udl_number_token(rules, chars, i) {
            UdlNumberScan::Number(end) => {
                push_udl_token(tokens, i, end, TokenKind::Number);
                return end;
            }
            // Upstream switches to the default state when IsNumber rejects a
            // candidate, so later digits inside the same run are not numbers.
            UdlNumberScan::Rejected if !self.udl_default_boundary(rules, chars, i) => {
                let mut j = i + 1;
                while j < n && !self.udl_default_boundary(rules, chars, j) {
                    j += 1;
                }
                return j;
            }
            UdlNumberScan::Rejected | UdlNumberScan::NotStarted => {}
        }

        // Block comment open.
        if let Some(open) = self.comment_start.as_deref()
            && !open.is_empty()
            && starts_with(chars, i, open)
        {
            let end = (i + open.chars().count()).min(n);
            push_udl_token(tokens, i, end, TokenKind::Comment);
            state.udl_frames.push(UdlNestedFrame::Comment);
            return end;
        }
        // Line comment open (respecting forcePureLC).
        if let Some(open) = self.comment_line.as_deref()
            && !open.is_empty()
            && self.udl_line_comment_allowed(chars, i)
            && starts_with(chars, i, open)
        {
            let end = (i + open.chars().count()).min(n);
            push_udl_token(tokens, i, end, TokenKind::CommentLine);
            state.udl_frames.push(UdlNestedFrame::LineComment);
            return end;
        }
        // Delimiter open (longest matching entry across all groups).
        if let Some((index, entry, len)) =
            match_udl_delimiter_open_entry(chars, i, &rules.delimiters, self.case_ignored, None)
        {
            let end = (i + len).min(n);
            let group = (index + 1) as u8;
            push_udl_token(tokens, i, end, TokenKind::Delimiter(group));
            state
                .udl_frames
                .push(UdlNestedFrame::Delimiter { group, entry });
            return end;
        }

        // C-like string/char fallback for legacy UDLs whose delimiter rules
        // do not claim the quote characters.
        if c == '"' || c == '\'' {
            let (end, closed) = self.scan_string(chars, i, c, false);
            let kind = if c == '\'' {
                TokenKind::Char
            } else {
                TokenKind::String
            };
            let end = if kind == TokenKind::String && closed {
                scan_udl_suffix(chars, end)
            } else {
                end
            };
            push_udl_token(tokens, i, end, kind);
            if !closed {
                state.in_string = Some(c);
                state.in_triple = false;
                state.in_f_string = false;
            }
            return end;
        }

        // Identifiers, multipart keywords and single-word keywords.
        if is_ident_start(c) {
            if let Some((end, kind)) =
                self.match_udl_multipart_line(chars, i, rules, UDL_ALL_KEYWORDS_MASK, state)
            {
                push_udl_token(tokens, i, end, kind);
                return end;
            }
            let mut j = i + 1;
            while j < n && is_ident_continue(chars[j]) {
                j += 1;
            }
            let word: String = chars[i..j].iter().collect();
            if let Some(kind) = self.udl_keyword_kind_for_word(&word, UDL_ALL_KEYWORDS_MASK) {
                push_udl_token(tokens, i, j, kind);
            }
            return j;
        }

        // Operators.
        if rules.has_operators() {
            if let Some(len) = match_udl_token(&rules.operators, chars, i, self.case_ignored) {
                let end = (i + len).min(n);
                push_udl_token(tokens, i, end, TokenKind::Operator);
                return end;
            }
            // Operators not listed in Operators1/Operators2 stay default.
            return i + 1;
        }
        // Legacy fallback when the UDL does not configure operators.
        if is_operator(c) {
            let mut j = i + 1;
            while j < n && is_operator(chars[j]) {
                j += 1;
            }
            push_udl_token(tokens, i, j, TokenKind::Operator);
            return j;
        }
        i + 1
    }

    /// Recognize one nested construct inside a delimiter/comment frame.
    #[allow(clippy::too_many_arguments)]
    fn udl_nested_step(
        &self,
        chars: &[char],
        pos: usize,
        mask: u32,
        outer_kind: TokenKind,
        rules: &UdlLexerRules,
        state: &mut LexState,
        tokens: &mut Vec<Token>,
    ) -> Option<usize> {
        let n = chars.len();
        if mask == 0 {
            return None;
        }

        // Nested delimiter open (longest matching enabled entry).
        if let Some((index, entry, len)) = match_udl_delimiter_open_entry(
            chars,
            pos,
            &rules.delimiters,
            self.case_ignored,
            Some(mask),
        ) {
            let end = (pos + len).min(n);
            let group = (index + 1) as u8;
            push_udl_token(tokens, pos, end, TokenKind::Delimiter(group));
            state
                .udl_frames
                .push(UdlNestedFrame::Delimiter { group, entry });
            return Some(end - pos);
        }

        // Nested block comment.
        if mask & UDL_MASK_COMMENT != 0
            && let Some(open) = self.comment_start.as_deref()
            && !open.is_empty()
            && starts_with(chars, pos, open)
        {
            let end = (pos + open.chars().count()).min(n);
            push_udl_token(tokens, pos, end, TokenKind::Comment);
            state.udl_frames.push(UdlNestedFrame::Comment);
            return Some(end - pos);
        }
        // Nested line comment.
        if mask & UDL_MASK_COMMENT_LINE != 0
            && self.udl_line_comment_allowed(chars, pos)
            && let Some(open) = self.comment_line.as_deref()
            && !open.is_empty()
            && starts_with(chars, pos, open)
        {
            let end = (pos + open.chars().count()).min(n);
            push_udl_token(tokens, pos, end, TokenKind::CommentLine);
            state.udl_frames.push(UdlNestedFrame::LineComment);
            return Some(end - pos);
        }

        // Nested keywords (multipart and single part).
        if mask & UDL_ALL_KEYWORDS_MASK != 0
            && let Some((end, kind)) =
                self.match_udl_keyword_in_frame(chars, pos, mask, rules, state)
        {
            push_udl_token(tokens, pos, end, kind);
            return Some(end - pos);
        }

        // Nested operators (upstream recolors them as the enclosing state).
        // The Operators1/Operators2 nesting bits are independent in upstream
        // LexUser (`operators1` is a forward list, `operators2` belongs to the
        // backward keyword mask), so each bit enables only its own list.
        let mut operator_len: Option<usize> = None;
        if mask & UDL_MASK_OPERATORS1 != 0
            && let Some(len) = match_udl_token(&rules.operators1, chars, pos, self.case_ignored)
        {
            operator_len = Some(len);
        }
        if mask & UDL_MASK_OPERATORS2 != 0
            && let Some(len) = match_udl_token(&rules.operators2, chars, pos, self.case_ignored)
            && operator_len.is_none_or(|current| len > current)
        {
            operator_len = Some(len);
        }
        if let Some(len) = operator_len {
            let end = (pos + len).min(n);
            push_udl_token(tokens, pos, end, outer_kind);
            return Some(end - pos);
        }

        // Nested numbers (also kept in the enclosing state's style).
        if mask & UDL_MASK_NUMBERS != 0
            && let UdlNumberScan::Number(end) = self.scan_udl_number_token(rules, chars, pos)
        {
            push_udl_token(tokens, pos, end, outer_kind);
            return Some(end - pos);
        }
        None
    }

    fn match_udl_multipart_line(
        &self,
        chars: &[char],
        start: usize,
        rules: &UdlLexerRules,
        keyword_mask: u32,
        state: &mut LexState,
    ) -> Option<(usize, TokenKind)> {
        if start >= chars.len() {
            return None;
        }
        let mut builder = UdlMultipartSelectionBuilder::default();
        for (index, keyword) in rules.multipart_keywords.iter().enumerate() {
            if keyword_mask & udl_keyword_mask(keyword.keyword_index) == 0 {
                continue;
            }
            self.evaluate_udl_multipart_keyword(
                chars,
                rules,
                index,
                keyword,
                0,
                start,
                &mut builder,
            );
        }
        let selection = builder.finish(chars.len())?;
        state.udl_multipart_pending = selection.pending;
        Some((selection.end, selection.kind))
    }

    #[allow(clippy::too_many_arguments)]
    fn evaluate_udl_multipart_keyword(
        &self,
        chars: &[char],
        rules: &UdlLexerRules,
        keyword_index: usize,
        keyword: &UdlMultipartKeyword,
        first_part: usize,
        match_start: usize,
        builder: &mut UdlMultipartSelectionBuilder,
    ) {
        let Some(advance) =
            self.advance_udl_multipart_parts(chars, match_start, keyword, first_part)
        else {
            return;
        };
        match advance {
            UdlMultipartAdvance::Pending { next_part } => {
                builder.add_partial(keyword_index, keyword.kind, next_part);
            }
            UdlMultipartAdvance::Complete { end } => {
                let boundary = self.udl_multipart_boundary(chars, end, rules);
                if boundary == UdlMultipartBoundary::None {
                    return;
                }
                if boundary == UdlMultipartBoundary::Whitespace
                    && rules
                        .keyword_prefix
                        .get(keyword.keyword_index)
                        .copied()
                        .unwrap_or(false)
                {
                    match self.udl_multipart_prefix_extension(chars, end, keyword, rules) {
                        UdlMultipartPrefixExtension::Stay(final_end) => {
                            builder.add_complete(final_end, keyword.kind);
                        }
                        UdlMultipartPrefixExtension::PendingWord { end: pending_end } => {
                            builder.add_prefix_pending(pending_end, keyword.kind);
                        }
                    }
                    return;
                }
                builder.add_complete(end, keyword.kind);
            }
        }
    }

    fn advance_udl_multipart_parts(
        &self,
        chars: &[char],
        start: usize,
        keyword: &UdlMultipartKeyword,
        first_part: usize,
    ) -> Option<UdlMultipartAdvance> {
        let n = chars.len();
        let mut part_index = first_part;
        let mut pos = start;
        loop {
            let part = keyword.parts.get(part_index)?;
            if !token_matches(chars, pos, part, self.case_ignored) {
                return None;
            }
            pos += part.chars().count();
            if part_index + 1 == keyword.parts.len() {
                return Some(UdlMultipartAdvance::Complete { end: pos });
            }
            let separator = *keyword.separators.get(part_index)?;
            let separator_start = pos;
            match separator {
                UdlKeywordSeparator::Whitespace => {
                    while pos < n && is_udl_whitespace(chars[pos]) {
                        pos += 1;
                    }
                    if pos == n {
                        return Some(UdlMultipartAdvance::Pending {
                            next_part: part_index + 1,
                        });
                    }
                    if pos == separator_start {
                        return None;
                    }
                }
                UdlKeywordSeparator::Horizontal => {
                    while pos < n && matches!(chars[pos], ' ' | '\t') {
                        pos += 1;
                    }
                    if pos == n || pos == separator_start {
                        return None;
                    }
                }
            }
            part_index += 1;
        }
    }

    fn udl_multipart_boundary(
        &self,
        chars: &[char],
        pos: usize,
        rules: &UdlLexerRules,
    ) -> UdlMultipartBoundary {
        if pos >= chars.len() {
            return UdlMultipartBoundary::Whitespace;
        }
        if is_udl_whitespace(chars[pos]) {
            return UdlMultipartBoundary::Whitespace;
        }
        if self.udl_forward_end_token(chars, pos, rules) {
            return UdlMultipartBoundary::ForwardToken;
        }
        UdlMultipartBoundary::None
    }

    /// Upstream `fwEndVectors` check for the character after a multi-part
    /// keyword: Operators1, comment markers and delimiter close tokens.
    fn udl_forward_end_token(&self, chars: &[char], pos: usize, rules: &UdlLexerRules) -> bool {
        if match_udl_token(&rules.operators1, chars, pos, self.case_ignored).is_some()
            || match_udl_token(&rules.comment_line_continue, chars, pos, self.case_ignored)
                .is_some()
            || match_udl_token(&rules.comment_line_close, chars, pos, self.case_ignored).is_some()
        {
            return true;
        }
        let marker_matches = |marker: Option<&str>| {
            marker.is_some_and(|marker| {
                !marker.is_empty() && token_matches(chars, pos, marker, self.case_ignored)
            })
        };
        if marker_matches(self.comment_line.as_deref())
            || marker_matches(self.comment_start.as_deref())
            || marker_matches(self.comment_end.as_deref())
        {
            return true;
        }
        rules.delimiters.iter().any(|rule| {
            rule.entries.iter().any(|entry| {
                entry.close.iter().any(|token| {
                    !token.is_empty() && token_matches(chars, pos, token, self.case_ignored)
                })
            })
        })
    }

    fn udl_multipart_prefix_extension(
        &self,
        chars: &[char],
        keyword_end: usize,
        keyword: &UdlMultipartKeyword,
        rules: &UdlLexerRules,
    ) -> UdlMultipartPrefixExtension {
        let n = chars.len();
        let Some(last_separator) = keyword.separators.last().copied() else {
            return UdlMultipartPrefixExtension::Stay(keyword_end);
        };
        let is_separator_ws = |ch: char| match last_separator {
            UdlKeywordSeparator::Whitespace => is_udl_whitespace(ch),
            UdlKeywordSeparator::Horizontal => matches!(ch, ' ' | '\t'),
        };
        let mut pos = keyword_end;
        while pos < n && is_separator_ws(chars[pos]) {
            pos += 1;
        }
        if pos == n {
            return if last_separator == UdlKeywordSeparator::Whitespace {
                UdlMultipartPrefixExtension::PendingWord { end: n }
            } else {
                UdlMultipartPrefixExtension::Stay(keyword_end)
            };
        }
        if self.udl_forward_end_token(chars, pos, rules) {
            return UdlMultipartPrefixExtension::Stay(keyword_end);
        }
        let word_start = pos;
        while pos < n
            && !is_separator_ws(chars[pos])
            && !self.udl_forward_end_token(chars, pos, rules)
        {
            pos += 1;
        }
        if pos > word_start {
            UdlMultipartPrefixExtension::Stay(pos)
        } else {
            UdlMultipartPrefixExtension::Stay(keyword_end)
        }
    }

    fn continue_udl_multipart(
        &self,
        chars: &[char],
        line_start: usize,
        pending: &UdlMultipartPending,
        rules: &UdlLexerRules,
        state: &mut LexState,
        tokens: &mut Vec<Token>,
    ) -> Option<usize> {
        let n = chars.len();
        match pending {
            UdlMultipartPending::Parts {
                candidates,
                next_part,
            } => {
                let mut pos = line_start;
                while pos < n && is_udl_whitespace(chars[pos]) {
                    pos += 1;
                }
                if pos == n {
                    state.udl_multipart_pending = Some(UdlMultipartPending::Parts {
                        candidates: candidates.clone(),
                        next_part: *next_part,
                    });
                    return Some(n);
                }
                let mut builder = UdlMultipartSelectionBuilder::default();
                for &keyword_index in candidates {
                    let Some(keyword) = rules.multipart_keywords.get(keyword_index) else {
                        continue;
                    };
                    self.evaluate_udl_multipart_keyword(
                        chars,
                        rules,
                        keyword_index,
                        keyword,
                        *next_part,
                        pos,
                        &mut builder,
                    );
                }
                let selection = builder.finish(n)?;
                state.udl_multipart_pending = selection.pending;
                push_udl_token(tokens, line_start, selection.end, selection.kind);
                Some(selection.end)
            }
            UdlMultipartPending::PrefixWord { kind } => {
                let mut pos = line_start;
                while pos < n && is_udl_whitespace(chars[pos]) {
                    pos += 1;
                }
                if pos == n {
                    state.udl_multipart_pending =
                        Some(UdlMultipartPending::PrefixWord { kind: *kind });
                    return Some(n);
                }
                if self.udl_forward_end_token(chars, pos, rules) {
                    return None;
                }
                let word_start = pos;
                while pos < n
                    && !is_udl_whitespace(chars[pos])
                    && !self.udl_forward_end_token(chars, pos, rules)
                {
                    pos += 1;
                }
                if pos == word_start {
                    return None;
                }
                push_udl_token(tokens, line_start, pos, *kind);
                Some(pos)
            }
        }
    }

    fn match_udl_keyword_in_frame(
        &self,
        chars: &[char],
        pos: usize,
        mask: u32,
        rules: &UdlLexerRules,
        state: &mut LexState,
    ) -> Option<(usize, TokenKind)> {
        let n = chars.len();
        if pos > 0 && is_ident_continue(chars[pos - 1]) && is_ident_continue(chars[pos]) {
            return None;
        }
        if let Some(found) = self.match_udl_multipart_line(chars, pos, rules, mask, state) {
            return Some(found);
        }
        if !is_ident_start(chars[pos]) {
            return None;
        }
        let mut j = pos + 1;
        while j < n && is_ident_continue(chars[j]) {
            j += 1;
        }
        let word: String = chars[pos..j].iter().collect();
        self.udl_keyword_kind_for_word(&word, mask)
            .map(|kind| (j, kind))
    }

    /// Keyword lookup restricted to the classes enabled by `keyword_mask`.
    fn udl_keyword_kind_for_word(&self, word: &str, keyword_mask: u32) -> Option<TokenKind> {
        let lookup = if self.case_ignored {
            word.to_ascii_lowercase()
        } else {
            word.to_string()
        };
        let sets = [
            &self.keywords,
            &self.keywords2,
            &self.types,
            &self.types2,
            &self.types3,
            &self.types4,
            &self.types5,
            &self.types6,
        ];
        for (index, set) in sets.iter().enumerate() {
            if keyword_mask & udl_keyword_mask(index) == 0 {
                continue;
            }
            if set.contains(&lookup) {
                return Some(udl_keyword_kind(index));
            }
        }
        let rules = self.udl_rules.as_deref()?;
        for (index, set) in sets.iter().enumerate() {
            if keyword_mask & udl_keyword_mask(index) == 0 || !rules.keyword_prefix[index] {
                continue;
            }
            if set
                .iter()
                .any(|keyword| lookup.starts_with(keyword.as_str()))
            {
                return Some(udl_keyword_kind(index));
            }
        }
        None
    }

    /// Scan a UDL number at `start`.
    ///
    /// Configured number rules use the upstream `IsNumber` state machine;
    /// when none are configured, fall back to the generic scanner so legacy
    /// hex/binary/underscore literals keep tokenizing as numbers.
    fn scan_udl_number_token(
        &self,
        rules: &UdlLexerRules,
        chars: &[char],
        start: usize,
    ) -> UdlNumberScan {
        if rules.numbers.is_configured() {
            self.scan_udl_number(rules, chars, start)
        } else if chars.get(start).is_some_and(|c| c.is_ascii_digit()) {
            UdlNumberScan::Number(scan_number(chars, start))
        } else {
            UdlNumberScan::NotStarted
        }
    }

    /// Upstream LexUser `IsNumber` state machine.
    fn scan_udl_number(
        &self,
        rules: &UdlLexerRules,
        chars: &[char],
        start: usize,
    ) -> UdlNumberScan {
        let number_rules = &rules.numbers;
        let n = chars.len();
        if start >= n {
            return UdlNumberScan::NotStarted;
        }
        let at = |offset: isize| -> char {
            let index = start as isize + offset;
            if index < 0 || index >= n as isize {
                '\0'
            } else {
                chars[index as usize]
            }
        };
        let is_digit = |ch: char| ch.is_ascii_digit();
        let sep_allows = |ch: char| match number_rules.decimal_separator {
            1 => ch == ',',
            2 => ch == '.' || ch == ',',
            _ => ch == '.',
        };

        let mut offset: usize = 0;
        let mut started = false;
        let mut has_dot = false;
        let mut has_prefix1 = false;
        let mut has_prefix2 = false;
        let mut has_suffix1 = false;
        let mut has_suffix2 = false;
        let mut has_extras2 = false;
        let mut has_range = false;
        let mut has_exp = false;
        let mut previous_was_range = false;

        let first = at(0);
        if sep_allows(first) && is_digit(at(1)) {
            started = true;
            has_dot = true;
            offset = 2;
        } else {
            // A leading inactive decimal separator followed by a digit is a
            // rejected numeric candidate rather than plain punctuation.
            if (first == '.' || first == ',') && is_digit(at(1)) {
                started = true;
            }
            // Prefix 2 (with upstream negative prefix list `-<token>`).
            if let Some(len) =
                match_udl_number_affix(&number_rules.prefix2, chars, start, self.case_ignored)
            {
                started = true;
                let after = start + len;
                if let Some(skip) =
                    match_udl_token(&number_rules.extras1, chars, after, self.case_ignored)
                {
                    offset += len + skip;
                    has_prefix2 = true;
                    has_exp = true;
                } else if is_digit(at(len as isize)) {
                    offset += len + 1;
                    has_prefix2 = true;
                    has_exp = true;
                }
            }
            if !has_prefix2
                && let Some(len) =
                    match_udl_number_affix(&number_rules.prefix1, chars, start, self.case_ignored)
            {
                started = true;
                // Upstream accepts prefix1 only when a decimal digit directly
                // follows it; extras1/suffix1 are not allowed after prefix1.
                if is_digit(at(len as isize)) {
                    offset += len + 1;
                    has_prefix1 = true;
                    has_exp = true;
                }
            }
            if !has_prefix1
                && !has_prefix2
                && let Some(len) =
                    match_udl_number_affix(&number_rules.extras2, chars, start, self.case_ignored)
            {
                started = true;
                offset += len;
                has_extras2 = true;
                has_exp = true;
            }
        }

        if offset == 0 {
            if is_digit(first) {
                started = true;
                offset = 1;
            } else if (first == '-' || first == '+')
                && is_digit(at(1))
                && !is_ident_continue(at(-1))
            {
                started = true;
                offset = 2;
            }
            if offset == 0 {
                return if started {
                    UdlNumberScan::Rejected
                } else {
                    UdlNumberScan::NotStarted
                };
            }
        }

        loop {
            let next = at(offset as isize);
            if is_udl_number_whitespace(next)
                || self.udl_number_boundary(rules, chars, start + offset)
            {
                if has_extras2 && !has_suffix1 {
                    return UdlNumberScan::Rejected;
                }
                return UdlNumberScan::Number(start + offset);
            }

            if !has_range
                && let Some(len) = match_udl_token(
                    &number_rules.range,
                    chars,
                    start + offset,
                    self.case_ignored,
                )
            {
                if has_extras2 && !has_suffix1 {
                    return UdlNumberScan::Rejected;
                }
                offset += len;
                has_suffix1 = false;
                has_suffix2 = false;
                has_dot = false;
                has_range = true;
                has_exp = false;
                has_extras2 = false;
                previous_was_range = true;
                continue;
            }

            if has_suffix2 {
                return UdlNumberScan::Rejected;
            }

            // The prefix directly after a range must be matched before the
            // prefix1/prefix2 extras branches (otherwise extras1 would eat
            // the first digit of e.g. `0x1..0x2`).
            if previous_was_range {
                if let Some(len) = match_udl_token(
                    &number_rules.prefix2,
                    chars,
                    start + offset,
                    self.case_ignored,
                ) {
                    offset += len;
                    has_exp = false;
                    has_prefix2 = true;
                    continue;
                }
                if let Some(len) = match_udl_token(
                    &number_rules.prefix1,
                    chars,
                    start + offset,
                    self.case_ignored,
                ) {
                    offset += len;
                    has_exp = false;
                    has_prefix1 = true;
                    continue;
                }
            }

            if has_prefix2
                && let Some(len) = match_udl_token(
                    &number_rules.extras1,
                    chars,
                    start + offset,
                    self.case_ignored,
                )
            {
                offset += len;
                continue;
            }

            if !has_suffix1
                && !has_prefix1
                && !has_prefix2
                && let Some(len) = match_udl_token(
                    &number_rules.suffix1,
                    chars,
                    start + offset,
                    self.case_ignored,
                )
            {
                offset += len;
                has_extras2 = false;
                has_suffix1 = true;
                continue;
            }
            if !has_suffix1
                && !has_prefix1
                && !has_prefix2
                && let Some(len) = match_udl_token(
                    &number_rules.extras2,
                    chars,
                    start + offset,
                    self.case_ignored,
                )
            {
                offset += len;
                has_extras2 = true;
                has_exp = true;
                continue;
            }

            if !has_suffix2
                && let Some(len) = match_udl_token(
                    &number_rules.suffix2,
                    chars,
                    start + offset,
                    self.case_ignored,
                )
            {
                offset += len;
                has_suffix2 = true;
                continue;
            }

            if is_digit(next) {
                offset += 1;
                continue;
            }

            if !has_dot
                && sep_allows(next)
                && is_digit(at(offset as isize + 1))
                && (is_digit(at(offset as isize - 1)) || previous_was_range)
            {
                offset += 2;
                has_dot = true;
                continue;
            }

            if !has_exp && matches!(next, 'e' | 'E') && is_digit(at(offset as isize - 1)) {
                let ch_next = at(offset as isize + 1);
                let ch_next_next = at(offset as isize + 2);
                let advance = if is_digit(ch_next) {
                    1
                } else if (ch_next == '+' || ch_next == '-') && is_digit(ch_next_next) {
                    2
                } else {
                    0
                };
                if advance > 0 {
                    offset += advance;
                    has_prefix2 = false;
                    has_dot = false;
                    has_exp = true;
                    continue;
                }
            }

            // Upstream `IsNumber` returns false for any unclaimed character,
            // including a non-active decimal separator (`3.5` with comma
            // decimals), so the whole candidate is rejected.
            return UdlNumberScan::Rejected;
        }
    }

    /// Upstream `fwEndVectors` boundary check used by `IsNumber`.
    fn udl_number_boundary(&self, rules: &UdlLexerRules, chars: &[char], index: usize) -> bool {
        let Some(&ch) = chars.get(index) else {
            return true;
        };
        if is_udl_number_whitespace(ch) {
            return true;
        }
        let starts = |tokens: &[String]| tokens.iter().any(|token| token.starts_with(ch));
        if starts(&rules.operators) {
            return true;
        }
        for marker in [
            self.comment_line.as_deref(),
            self.comment_start.as_deref(),
            self.comment_end.as_deref(),
        ] {
            if marker.is_some_and(|value| value.starts_with(ch)) {
                return true;
            }
        }
        rules.delimiters.iter().any(|rule| {
            rule.entries
                .iter()
                .any(|entry| entry.close.iter().any(|token| token.starts_with(ch)))
        })
    }

    /// Characters that leave upstream's default state after a rejected
    /// number candidate (comments, delimiters, operators or whitespace).
    fn udl_default_boundary(&self, rules: &UdlLexerRules, chars: &[char], pos: usize) -> bool {
        let Some(&ch) = chars.get(pos) else {
            return true;
        };
        if is_udl_whitespace(ch) {
            return true;
        }
        if let Some(open) = self.comment_start.as_deref()
            && !open.is_empty()
            && starts_with(chars, pos, open)
        {
            return true;
        }
        if let Some(open) = self.comment_line.as_deref()
            && !open.is_empty()
            && self.udl_line_comment_allowed(chars, pos)
            && starts_with(chars, pos, open)
        {
            return true;
        }
        if match_udl_delimiter_open_entry(chars, pos, &rules.delimiters, self.case_ignored, None)
            .is_some()
        {
            return true;
        }
        if rules.has_operators() {
            if match_udl_token(&rules.operators, chars, pos, self.case_ignored).is_some() {
                return true;
            }
        } else if is_operator(ch) {
            return true;
        }
        ch == '"' || ch == '\''
    }
}

enum UdlNumberScan {
    Number(usize),
    Rejected,
    NotStarted,
}

enum UdlMultipartAdvance {
    Complete { end: usize },
    Pending { next_part: usize },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UdlMultipartBoundary {
    None,
    Whitespace,
    ForwardToken,
}

enum UdlMultipartPrefixExtension {
    Stay(usize),
    PendingWord { end: usize },
}

struct UdlMultipartSelection {
    end: usize,
    kind: TokenKind,
    pending: Option<UdlMultipartPending>,
}

#[derive(Default)]
struct UdlMultipartSelectionBuilder {
    best_complete: Option<(usize, TokenKind)>,
    prefix_pending: Option<(usize, TokenKind)>,
    pending_candidates: Vec<usize>,
    pending_next_part: Option<usize>,
    pending_kind: Option<TokenKind>,
}

impl UdlMultipartSelectionBuilder {
    fn add_complete(&mut self, end: usize, kind: TokenKind) {
        if self
            .best_complete
            .is_none_or(|(best_end, _)| end > best_end)
        {
            self.best_complete = Some((end, kind));
        }
    }

    fn add_prefix_pending(&mut self, end: usize, kind: TokenKind) {
        if self.prefix_pending.is_none() {
            self.prefix_pending = Some((end, kind));
        }
    }

    fn add_partial(&mut self, keyword_index: usize, kind: TokenKind, next_part: usize) {
        if let Some(current) = self.pending_next_part {
            if current != next_part {
                return;
            }
        } else {
            self.pending_next_part = Some(next_part);
        }
        self.pending_candidates.push(keyword_index);
        if self.pending_kind.is_none() {
            self.pending_kind = Some(kind);
        }
    }

    fn finish(self, line_end: usize) -> Option<UdlMultipartSelection> {
        if let Some(next_part) = self.pending_next_part
            && !self.pending_candidates.is_empty()
        {
            let kind = self
                .best_complete
                .and_then(|(end, kind)| (end == line_end).then_some(kind))
                .or_else(|| {
                    self.prefix_pending
                        .and_then(|(end, kind)| (end == line_end).then_some(kind))
                })
                .or(self.pending_kind)?;
            return Some(UdlMultipartSelection {
                end: line_end,
                kind,
                pending: Some(UdlMultipartPending::Parts {
                    candidates: self.pending_candidates,
                    next_part,
                }),
            });
        }
        if let Some((end, kind)) = self.prefix_pending {
            return Some(UdlMultipartSelection {
                end,
                kind,
                pending: Some(UdlMultipartPending::PrefixWord { kind }),
            });
        }
        self.best_complete.map(|(end, kind)| UdlMultipartSelection {
            end,
            kind,
            pending: None,
        })
    }
}

fn match_udl_delimiter_open_entry(
    chars: &[char],
    pos: usize,
    delimiters: &[UdlDelimiterRule; 8],
    ignore_case: bool,
    allowed_mask: Option<u32>,
) -> Option<(usize, usize, usize)> {
    let mut best: Option<(usize, usize, usize)> = None;
    for (index, rule) in delimiters.iter().enumerate() {
        if allowed_mask.is_some_and(|mask| mask & udl_delimiter_mask(index) == 0) {
            continue;
        }
        if rule.is_empty() {
            continue;
        }
        for (entry_index, entry) in rule.entries.iter().enumerate() {
            if let Some(len) = match_udl_token(&entry.open, chars, pos, ignore_case)
                && best.is_none_or(|(_, _, best_len)| len > best_len)
            {
                best = Some((index, entry_index, len));
            }
        }
    }
    best
}

fn find_udl_eol_open(
    delimiters: &[UdlDelimiterRule; 8],
    allowed_mask: Option<u32>,
) -> Option<(usize, usize)> {
    for (index, rule) in delimiters.iter().enumerate() {
        if allowed_mask.is_some_and(|mask| mask & udl_delimiter_mask(index) == 0) {
            continue;
        }
        for (entry_index, entry) in rule.entries.iter().enumerate() {
            if entry.open_at_eol {
                return Some((index, entry_index));
            }
        }
    }
    None
}

fn udl_frame_entry(
    rules: &UdlLexerRules,
    group: u8,
    entry: usize,
) -> Option<(&UdlDelimiterRule, &UdlDelimiterEntryRule)> {
    let index = (group as usize).checked_sub(1)?;
    let rule = rules.delimiters.get(index)?;
    let entry_rule = rule.entry(entry)?;
    Some((rule, entry_rule))
}

fn udl_line_comment_continues(chars: &[char], markers: &[String], ignore_case: bool) -> bool {
    let end = if chars.last() == Some(&'\r') {
        chars.len().saturating_sub(1)
    } else {
        chars.len()
    };
    markers.iter().any(|marker| {
        let needle: Vec<char> = marker.chars().collect();
        if needle.is_empty() || needle.len() > end {
            return false;
        }
        chars[end - needle.len()..end]
            .iter()
            .zip(&needle)
            .all(|(actual, expected)| {
                if ignore_case {
                    actual.eq_ignore_ascii_case(expected)
                } else {
                    actual == expected
                }
            })
    })
}

fn is_udl_number_whitespace(ch: char) -> bool {
    (ch as u32) <= 0x20
}

fn match_udl_number_affix(
    tokens: &[String],
    chars: &[char],
    pos: usize,
    ignore_case: bool,
) -> Option<usize> {
    if chars.get(pos) == Some(&'-') {
        match_udl_token(tokens, chars, pos + 1, ignore_case).map(|len| len + 1)
    } else {
        match_udl_token(tokens, chars, pos, ignore_case)
    }
}

fn push_udl_token(tokens: &mut Vec<Token>, start: usize, end: usize, kind: TokenKind) {
    if end <= start {
        return;
    }
    if let Some(last) = tokens.last_mut()
        && last.kind == kind
        && last.end == start
    {
        last.end = end;
        return;
    }
    tokens.push(Token::new(start, end, kind));
}
