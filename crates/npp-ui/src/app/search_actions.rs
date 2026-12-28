//! Find, replace and go-to-line actions.

use super::*;

impl NotepadApp {
    // ---- search / replace / go-to-line -----------------------------------

    /// Reset per-document search state after switching or closing a tab.
    pub(super) fn reset_search_context(&mut self) {
        self.search_scope = None;
        self.search_scope_ready = false;
        self.incr_anchor = None;
        self.last_find_query.clear();
    }

    pub(super) fn current_options(&self, direction: Direction) -> SearchOptions {
        SearchOptions {
            match_case: self.match_case,
            whole_word: self.whole_word,
            regex: self.regex,
            wrap_around: self.wrap_around,
            search_in_selection: self.in_selection,
            direction,
            fold_kana: self.fold_kana,
        }
    }

    pub(super) fn pattern(&self, cx: &Context<Self>) -> String {
        self.find_input.read(cx).value().to_string()
    }

    pub(super) fn replacement(&self, cx: &Context<Self>) -> String {
        self.replace_input.read(cx).value().to_string()
    }

    pub(super) fn focus_find_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.find_input.focus_handle(cx), cx);
    }

    /// Capture the current selection as the search scope when "In selection"
    /// is enabled and no scope has been established yet.
    pub(super) fn ensure_search_scope(
        &mut self,
        opts: &SearchOptions,
        view: &gpui::Entity<EditorView>,
        cx: &mut Context<Self>,
    ) {
        if opts.search_in_selection {
            if !self.search_scope_ready {
                let (start, end) = view.read(cx).state.selection();
                // Keep an empty selection as an empty range instead of
                // falling back to the whole document (upstream In selection
                // searches/clears nothing when no text is selected).
                self.search_scope = Some((start, end));
                self.search_scope_ready = true;
            }
        } else {
            self.search_scope = None;
            self.search_scope_ready = false;
        }
    }

    pub(super) fn active_scope(&self, opts: &SearchOptions) -> Option<(usize, usize)> {
        if opts.search_in_selection {
            self.search_scope
        } else {
            None
        }
    }

    pub(super) fn do_find(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.record_nav(cx);
        self.incr_anchor = None;
        self.match_count = None;
        let pattern = self.pattern(cx);
        if !pattern.is_empty() {
            self.config.push_find_history(&pattern);
            let _ = self.config.save();
        }
        if pattern.is_empty() {
            self.find_open = true;
            self.status_message = Some(self.loc.get("status.find_enter_pattern").to_string());
            cx.notify();
            return;
        }
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        let opts = self.current_options(if forward {
            Direction::Forward
        } else {
            Direction::Backward
        });
        self.ensure_search_scope(&opts, &view, cx);
        let scope = self.active_scope(&opts);
        let (result, (sel_start, sel_end)) = {
            let v = view.read(cx);
            (
                v.state.find_all_in_range(&pattern, &opts, scope),
                v.state.selection(),
            )
        };
        let matches = match result {
            Ok(matches) => matches,
            Err(err) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.find_failed"),
                    &[&err.to_string()],
                ));
                view.update(cx, |v, cx| v.set_search_highlights(Vec::new(), None, cx));
                cx.notify();
                return;
            }
        };
        if matches.is_empty() {
            self.status_message = Some(loc_format(self.loc.get("status.no_matches"), &[&pattern]));
            view.update(cx, |v, cx| v.set_search_highlights(Vec::new(), None, cx));
            cx.notify();
            return;
        }
        let found = if forward {
            matches.iter().position(|&(start, _)| start >= sel_end)
        } else {
            matches.iter().rposition(|&(_, end)| end <= sel_start)
        };
        let index = match found {
            Some(index) => index,
            None if opts.wrap_around => {
                if forward {
                    0
                } else {
                    matches.len() - 1
                }
            }
            None => {
                self.status_message =
                    Some(loc_format(self.loc.get("status.no_matches"), &[&pattern]));
                view.update(cx, |v, cx| v.set_search_highlights(Vec::new(), None, cx));
                cx.notify();
                return;
            }
        };
        let (match_start, match_end) = matches[index];
        let total = matches.len();
        view.update(cx, |v, cx| {
            v.state.set_selection(match_start, match_end);
            v.set_search_highlights(matches, Some(index), cx);
            v.reveal_cursor(cx);
        });
        self.status_message = Some(loc_format(
            self.loc.get("status.match_of"),
            &[&(index + 1).to_string(), &total.to_string(), &pattern],
        ));
        cx.notify();
    }

    /// React to edits in the find field (incremental search).
    pub(super) fn on_find_input_changed(&mut self, cx: &mut Context<Self>) {
        if !self.find_open {
            return;
        }
        let query = self.pattern(cx);
        if query == self.last_find_query {
            return;
        }
        if self.last_find_query.is_empty() && !query.is_empty() {
            // Re-anchor when the query starts from empty.
            self.incr_anchor = None;
        }
        self.last_find_query = query;
        self.incremental_find(cx);
    }

    /// Highlight and select the first match at/after the anchor (incremental).
    pub(super) fn incremental_find(&mut self, cx: &mut Context<Self>) {
        let pattern = self.pattern(cx);
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        if pattern.is_empty() {
            view.update(cx, |v, cx| v.set_search_highlights(Vec::new(), None, cx));
            self.status_message = None;
            cx.notify();
            return;
        }
        let anchor = match self.incr_anchor {
            Some(a) => a,
            None => {
                let a = view.read(cx).state.selection().0;
                self.incr_anchor = Some(a);
                a
            }
        };
        let opts = self.current_options(Direction::Forward);
        self.ensure_search_scope(&opts, &view, cx);
        let scope = self.active_scope(&opts);
        let result = view
            .read(cx)
            .state
            .find_all_in_range(&pattern, &opts, scope);
        let matches = match result {
            Ok(matches) => matches,
            Err(err) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.find_failed"),
                    &[&err.to_string()],
                ));
                view.update(cx, |v, cx| v.set_search_highlights(Vec::new(), None, cx));
                cx.notify();
                return;
            }
        };
        if matches.is_empty() {
            self.status_message = Some(loc_format(self.loc.get("status.no_matches"), &[&pattern]));
            view.update(cx, |v, cx| v.set_search_highlights(Vec::new(), None, cx));
            cx.notify();
            return;
        }
        let index = match matches.iter().position(|&(start, _)| start >= anchor) {
            Some(index) => index,
            None if opts.wrap_around => 0,
            None => {
                self.status_message =
                    Some(loc_format(self.loc.get("status.no_matches"), &[&pattern]));
                view.update(cx, |v, cx| v.set_search_highlights(Vec::new(), None, cx));
                cx.notify();
                return;
            }
        };
        let (match_start, match_end) = matches[index];
        let total = matches.len();
        view.update(cx, |v, cx| {
            v.state.set_selection(match_start, match_end);
            v.set_search_highlights(matches, Some(index), cx);
            v.reveal_cursor(cx);
        });
        self.status_message = Some(loc_format(
            self.loc.get("status.match_of"),
            &[&(index + 1).to_string(), &total.to_string(), &pattern],
        ));
        cx.notify();
    }

    pub(super) fn do_count(&mut self, cx: &mut Context<Self>) {
        let pattern = self.pattern(cx);
        if !pattern.is_empty() {
            self.config.push_find_history(&pattern);
            let _ = self.config.save();
        }
        if pattern.is_empty() {
            self.find_open = true;
            self.status_message = Some(self.loc.get("status.count_enter_pattern").to_string());
            cx.notify();
            return;
        }
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        let opts = self.current_options(Direction::Forward);
        self.ensure_search_scope(&opts, &view, cx);
        let scope = self.active_scope(&opts);
        let result = view
            .read(cx)
            .state
            .find_all_in_range(&pattern, &opts, scope);
        match result {
            Ok(matches) => {
                let count = matches.len();
                self.match_count = Some(count);
                view.update(cx, |v, cx| v.set_search_highlights(matches, None, cx));
                self.status_message = Some(loc_format(
                    self.loc.get("status.count_matches"),
                    &[&count.to_string(), &pattern],
                ));
            }
            Err(err) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.find_failed"),
                    &[&err.to_string()],
                ));
            }
        }
        cx.notify();
    }

    /// Highlight all matches of the current pattern (persistent marks).
    fn close_find_panel_if_configured(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.config.find_dialog_always_visible {
            self.find_open = false;
            if let Some(view) = self
                .tabs
                .get(self.active_index())
                .map(|tab| tab.view.clone())
            {
                view.update(cx, |v, cx| v.clear_search_highlights(cx));
            }
            self.focus_active(window, cx);
        }
    }

    pub(super) fn do_mark_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pattern = self.pattern(cx);
        if !pattern.is_empty() {
            self.config.push_find_history(&pattern);
            let _ = self.config.save();
        }
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        if pattern.is_empty() {
            self.find_open = true;
            self.status_message = Some(self.loc.get("status.mark_enter_pattern").to_string());
            cx.notify();
            return;
        }
        let mut opts = self.current_options(Direction::Forward);
        opts.match_case = self.config.mark_all_case_sensitive;
        opts.whole_word = self.config.mark_all_word_only;
        self.ensure_search_scope(&opts, &view, cx);
        let scope = self.active_scope(&opts);
        let bookmark_line = self.config.mark_bookmark_line;
        let purge = self.config.mark_purge_before_search;
        if purge {
            // Upstream `FindReplaceDlg::processAll(ProcessMarkAll)` clears
            // existing marks before every Mark All when "Purge for each
            // search" is checked; with "Bookmark line" it also clears
            // bookmarks, restricted to the selection scope when active.
            view.update(cx, |v, cx| {
                v.clear_marks_in_range(scope, cx);
                if bookmark_line {
                    match scope {
                        Some((start, end)) => v.state.clear_bookmarks_in_range(start, end),
                        None => v.state.clear_bookmarks(),
                    }
                    cx.notify();
                }
            });
        }
        match view
            .read(cx)
            .state
            .find_all_in_range(&pattern, &opts, scope)
        {
            Ok(matches) => {
                let count = matches.len();
                view.update(cx, |v, cx| {
                    v.add_marks(&matches, cx);
                    if bookmark_line {
                        v.state.bookmark_match_lines(&matches);
                        cx.notify();
                    }
                });
                self.close_find_panel_if_configured(window, cx);
                self.status_message = Some(loc_format(
                    self.loc.get("status.marked_matches"),
                    &[&count.to_string(), &pattern],
                ));
            }
            Err(err) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.mark_failed"),
                    &[&err.to_string()],
                ));
            }
        }
        cx.notify();
    }

    /// Remove persistent search marks (and bookmarks when "Bookmark line" is
    /// enabled, scoped to the selection when "In selection" is active).
    pub(super) fn do_clear_marks(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            let bookmark_line = self.config.mark_bookmark_line;
            let selection = if self.in_selection {
                Some(view.read(cx).state.selection())
            } else {
                None
            };
            view.update(cx, |v, cx| {
                v.clear_marks_in_range(selection, cx);
                if bookmark_line {
                    match selection {
                        Some((start, end)) => v.state.clear_bookmarks_in_range(start, end),
                        None => v.state.clear_bookmarks(),
                    }
                    cx.notify();
                }
            });
        }
        self.status_message = Some(self.loc.get("status.marks_cleared").to_string());
        cx.notify();
    }

    pub(super) fn do_replace(&mut self, cx: &mut Context<Self>) {
        let pattern = self.pattern(cx);
        if !pattern.is_empty() {
            self.config.push_find_history(&pattern);
            let replacement = self.replacement(cx);
            if !replacement.is_empty() {
                self.config.push_replace_history(&replacement);
            }
            let _ = self.config.save();
        }
        if pattern.is_empty() {
            self.find_open = true;
            self.status_message = Some(self.loc.get("status.replace_enter_pattern").to_string());
            cx.notify();
            return;
        }
        let replacement = self.replacement(cx);
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        if view.read(cx).state.is_read_only() {
            self.status_message = Some(self.loc.get("status.read_only").to_string());
            cx.notify();
            return;
        }
        let opts = self.current_options(Direction::Forward);
        self.ensure_search_scope(&opts, &view, cx);

        let (selection, selected_text) = {
            let v = view.read(cx);
            (v.state.selection(), v.state.selected_text())
        };
        let mut matched: Option<String> = None;
        if selection.0 != selection.1 && !selected_text.is_empty() {
            let mut o = opts.clone();
            o.search_in_selection = false;
            match npp_core::find::find_all(&selected_text, &pattern, &o, None) {
                Ok(ms) if ms.len() == 1 && ms[0].start == 0 && ms[0].end == selected_text.len() => {
                    match npp_core::find::replace_all(
                        &selected_text,
                        &pattern,
                        &replacement,
                        &o,
                        None,
                    ) {
                        Ok((text, 1)) => matched = Some(text),
                        Ok(_) => {}
                        Err(err) => {
                            self.status_message = Some(loc_format(
                                self.loc.get("status.replace_failed"),
                                &[&err.to_string()],
                            ));
                            cx.notify();
                            return;
                        }
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    self.status_message = Some(loc_format(
                        self.loc.get("status.replace_failed"),
                        &[&err.to_string()],
                    ));
                    cx.notify();
                    return;
                }
            }
        }
        if let Some(new_text) = matched {
            let old_len = selection.1 - selection.0;
            let new_len = new_text.chars().count();
            view.update(cx, |v, cx| v.replace_selection(&new_text, cx));
            if let Some((scope_start, scope_end)) = self.search_scope {
                let adjusted = (scope_end as isize + new_len as isize - old_len as isize)
                    .max(scope_start as isize) as usize;
                self.search_scope = Some((scope_start, adjusted));
            }
            self.status_message = Some(self.loc.get("status.replaced_one").to_string());
            let forward = !self.backward;
            self.do_find(forward, cx);
        } else {
            let forward = !self.backward;
            self.do_find(forward, cx);
        }
    }

    pub(super) fn do_replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pattern = self.pattern(cx);
        if !pattern.is_empty() {
            self.config.push_find_history(&pattern);
            let replacement = self.replacement(cx);
            if !replacement.is_empty() {
                self.config.push_replace_history(&replacement);
            }
            let _ = self.config.save();
        }
        if pattern.is_empty() {
            self.find_open = true;
            self.status_message = Some(self.loc.get("status.replace_enter_pattern").to_string());
            cx.notify();
            return;
        }
        let replacement = self.replacement(cx);
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        if view.read(cx).state.is_read_only() {
            self.status_message = Some(self.loc.get("status.read_only").to_string());
            cx.notify();
            return;
        }
        let opts = self.current_options(Direction::Forward);
        self.ensure_search_scope(&opts, &view, cx);
        let scope = self.active_scope(&opts);
        let old_len = view.read(cx).state.char_len();
        let result = view.update(cx, |v, cx| {
            let result = v
                .state
                .replace_all_in_range(&pattern, &replacement, &opts, scope);
            if matches!(result, Ok(n) if n > 0) {
                v.after_programmatic_change(cx);
            }
            result
        });
        match result {
            Ok(count) => {
                if count > 0
                    && let Some((scope_start, scope_end)) = self.search_scope
                {
                    let new_len = view.read(cx).state.char_len();
                    let adjusted = (scope_end as isize + new_len as isize - old_len as isize)
                        .max(scope_start as isize) as usize;
                    self.search_scope = Some((scope_start, adjusted));
                }
                self.status_message = Some(loc_format(
                    self.loc.get("status.replaced_many"),
                    &[&count.to_string()],
                ));
                self.close_find_panel_if_configured(window, cx);
            }
            Err(err) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.replace_failed"),
                    &[&err.to_string()],
                ));
            }
        }
        cx.notify();
    }

    pub(super) fn confirm_goto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        let raw = self.goto_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            self.status_message = Some(self.loc.get("status.goto_enter_line").to_string());
            cx.notify();
            return;
        }
        let line_count = view.read(cx).state.line_count();
        let parsed = raw.parse::<usize>();
        let line = match parsed {
            Ok(n) if n >= 1 && n <= line_count => n,
            _ => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.goto_out_of_range"),
                    &[&raw, &line_count.to_string()],
                ));
                cx.notify();
                return;
            }
        };
        let target = view
            .read(cx)
            .state
            .line_char_range(line - 1)
            .map(|(s, _)| s);
        if let Some(char_idx) = target {
            view.update(cx, |v, cx| {
                v.state.set_cursor(char_idx, false);
                v.reveal_cursor(cx);
            });
            self.status_message = Some(loc_format(
                self.loc.get("status.goto_line"),
                &[&line.to_string()],
            ));
        }
        self.goto_open = false;
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Fill the Find field from the selected text or word under the caret.
    fn fill_find_from_selection(&mut self, cx: &mut Context<Self>) {
        if !self.config.fill_find_with_selected {
            return;
        }
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        let max_chars = self.config.fill_find_threshold.max(1);
        let selected = {
            let view = view.read(cx);
            view.state.selected_text()
        };
        let text = if !selected.is_empty() {
            if selected.contains(['\n', '\r']) || selected.chars().count() > max_chars {
                return;
            }
            selected
        } else if self.config.fill_find_select_caret {
            let view = view.read(cx);
            word_at_cursor(&view.state)
        } else {
            return;
        };
        if !text.is_empty() && text.chars().count() <= max_chars {
            self.find_input
                .update(cx, |input, cx| input.set_value(text, cx));
        }
    }

    pub(super) fn on_open_find(
        &mut self,
        _: &OpenFind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_dialog_open() {
            return;
        }
        self.find_open = true;
        self.replace_mode = false;
        self.goto_open = false;
        self.search_scope = None;
        self.search_scope_ready = false;
        self.incr_anchor = None;
        self.fill_find_from_selection(cx);
        self.last_find_query = self.pattern(cx);
        self.focus_find_input(window, cx);
        cx.notify();
    }

    pub(super) fn on_open_replace(
        &mut self,
        _: &OpenReplace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_dialog_open() {
            return;
        }
        self.find_open = true;
        self.replace_mode = true;
        self.goto_open = false;
        self.search_scope = None;
        self.search_scope_ready = false;
        self.incr_anchor = None;
        self.fill_find_from_selection(cx);
        self.last_find_query = self.pattern(cx);
        self.focus_find_input(window, cx);
        cx.notify();
    }

    pub(super) fn on_open_goto_line(
        &mut self,
        _: &OpenGoToLine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_dialog_open() {
            return;
        }
        self.goto_open = true;
        self.goto_input.update(cx, |input, cx| input.clear(cx));
        window.focus(&self.goto_input.focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn on_find_next(
        &mut self,
        _: &FindNext,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let forward = !self.backward;
        self.do_find(forward, cx);
    }

    pub(super) fn on_find_prev(
        &mut self,
        _: &FindPrev,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let forward = self.backward;
        self.do_find(forward, cx);
    }

    pub(super) fn on_confirm_goto_line(
        &mut self,
        _: &ConfirmGoToLine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_goto(window, cx);
    }

    pub(super) fn search_on_internet(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        let query = {
            let view = view.read(cx);
            let state = &view.state;
            let mut text = state.selected_text();
            if text.is_empty() {
                text = word_at_cursor(state);
            }
            text.trim().to_string()
        };
        if query.is_empty() {
            self.status_message = Some(self.loc.get("status.select_word_or_text").to_string());
            cx.notify();
            return;
        }
        let encoded = percent_encode_query(&query);
        let url = match self.config.search_engine {
            npp_core::config::SearchEngineChoice::DuckDuckGo => {
                format!("https://duckduckgo.com/?q={encoded}")
            }
            npp_core::config::SearchEngineChoice::Google => {
                format!("https://www.google.com/search?q={encoded}")
            }
            npp_core::config::SearchEngineChoice::Bing => {
                format!("https://www.bing.com/search?q={encoded}")
            }
            npp_core::config::SearchEngineChoice::Yahoo => {
                format!("https://search.yahoo.com/search?p={encoded}")
            }
            npp_core::config::SearchEngineChoice::StackOverflow => {
                format!("https://stackoverflow.com/search?q={encoded}")
            }
            npp_core::config::SearchEngineChoice::Custom => self
                .config
                .search_engine_custom
                .replace("$(CURRENT_WORD)", &encoded),
        };
        if !url.starts_with("http://") && !url.starts_with("https://") {
            self.status_message =
                Some(self.loc.get("status.search_url_not_configured").to_string());
            cx.notify();
            return;
        }
        match super::shell_open::open_with_default_app(std::path::Path::new(&url)) {
            Ok(()) => {
                self.status_message = Some(loc_format(self.loc.get("status.opened"), &[&url]))
            }
            Err(err) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.open_url_failed"),
                    &[&err.to_string()],
                ))
            }
        }
        cx.notify();
    }

    pub(super) fn insert_date_time(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        if view.read(cx).state.is_read_only() {
            self.status_message = Some(self.loc.get("status.read_only").to_string());
            cx.notify();
            return;
        }
        let mut template = if self.config.date_time_format.trim().is_empty() {
            "yyyy-MM-dd HH:mm:ss".to_string()
        } else {
            self.config.date_time_format.trim().to_string()
        };
        if self.config.date_time_reverse_order {
            template = match template.as_str() {
                "yyyy-MM-dd HH:mm:ss" => "HH:mm:ss yyyy-MM-dd".to_string(),
                "dd/MM/yyyy HH:mm:ss" => "HH:mm:ss dd/MM/yyyy".to_string(),
                "MMM d, yyyy HH:mm:ss" => "HH:mm:ss MMM d, yyyy".to_string(),
                _ => template,
            };
        }
        let text = format_datetime_local(&template, &self.loc);
        view.update(cx, |v, cx| v.replace_selection(&text, cx));
        cx.notify();
    }

    pub(super) fn on_open_find_in_files(
        &mut self,
        _: &OpenFindInFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_dialog_open() {
            return;
        }
        self.run_menu_command(MenuCommand::FindInFiles, window, cx);
        window.focus(&self.fif_pattern_input.focus_handle(cx), cx);
    }
}
/// Percent-encode a query string for URL use.
fn percent_encode_query(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::new();
    for &byte in text.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    out
}
/// Format the current local time using common Notepad++ date/time tokens.
pub(super) fn format_datetime_local(template: &str, loc: &npp_core::Localization) -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let time_value = libc::time_t::try_from(seconds).ok();
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = time_value.is_some_and(|time_value| {
        #[cfg(unix)]
        {
            let value = time_value;
            !unsafe { libc::localtime_r(&value as *const libc::time_t, &mut tm) }.is_null()
        }
        #[cfg(windows)]
        {
            let value = time_value;
            unsafe { libc::localtime_s(&mut tm, &value as *const libc::time_t) == 0 }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = time_value;
            false
        }
    });
    let (year, month, day, hour, minute, second) = if ok {
        (
            tm.tm_year + 1900,
            (tm.tm_mon + 1).clamp(1, 12) as u32,
            tm.tm_mday.clamp(1, 31) as u32,
            tm.tm_hour.clamp(0, 23) as u32,
            tm.tm_min.clamp(0, 59) as u32,
            tm.tm_sec.clamp(0, 60) as u32,
        )
    } else {
        let days = seconds.div_euclid(86_400);
        let rem = seconds.rem_euclid(86_400) as u32;
        let z = days + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = if m <= 2 { y + 1 } else { y };
        (
            y as i32,
            m as u32,
            d as u32,
            rem / 3600,
            (rem % 3600) / 60,
            rem % 60,
        )
    };
    const MONTH_KEYS: [&str; 12] = [
        "date.month.1",
        "date.month.2",
        "date.month.3",
        "date.month.4",
        "date.month.5",
        "date.month.6",
        "date.month.7",
        "date.month.8",
        "date.month.9",
        "date.month.10",
        "date.month.11",
        "date.month.12",
    ];
    let month_name = loc.get(MONTH_KEYS[(month as usize - 1).min(11)]);
    let (hour12, ampm) = {
        let h = hour % 12;
        (
            if h == 0 { 12 } else { h },
            if hour < 12 {
                loc.get("date.am")
            } else {
                loc.get("date.pm")
            },
        )
    };
    const WEEKDAY_KEYS: [&str; 7] = [
        "date.weekday.0",
        "date.weekday.1",
        "date.weekday.2",
        "date.weekday.3",
        "date.weekday.4",
        "date.weekday.5",
        "date.weekday.6",
    ];
    let weekday_name = loc.get(WEEKDAY_KEYS[(tm.tm_wday.clamp(0, 6)) as usize]);
    #[cfg(unix)]
    let tz_offset_minutes = (tm.tm_gmtoff / 60) as i32;
    #[cfg(not(unix))]
    let tz_offset_minutes = 0i32;
    let mut out = String::new();
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0;
    let token = |chars: &[char], i: usize, ch: char| -> usize {
        chars[i..].iter().take_while(|&&c| c == ch).count()
    };
    while i < chars.len() {
        let c = chars[i];
        match c {
            'y' => {
                let n = token(&chars, i, 'y').min(4);
                if n >= 4 {
                    out.push_str(&format!("{year:04}"));
                } else {
                    out.push_str(&format!("{:02}", year % 100));
                }
                i += n;
            }
            'M' => {
                let n = token(&chars, i, 'M').min(4);
                if n >= 4 {
                    out.push_str(month_name);
                } else if n == 3 {
                    let short: String = month_name.chars().take(3).collect();
                    out.push_str(&short);
                } else if n == 2 {
                    out.push_str(&format!("{month:02}"));
                } else {
                    out.push_str(&month.to_string());
                }
                i += n;
            }
            'd' => {
                let n = token(&chars, i, 'd').min(4);
                if n >= 4 {
                    out.push_str(weekday_name);
                } else if n == 3 {
                    let short: String = weekday_name.chars().take(3).collect();
                    out.push_str(&short);
                } else if n == 2 {
                    out.push_str(&format!("{day:02}"));
                } else {
                    out.push_str(&day.to_string());
                }
                i += n;
            }
            'z' => {
                let n = token(&chars, i, 'z').min(3);
                let sign = if tz_offset_minutes < 0 { '-' } else { '+' };
                let abs = tz_offset_minutes.unsigned_abs();
                let (hh, mm) = (abs / 60, abs % 60);
                match n {
                    3 => out.push_str(&format!("{sign}{hh:02}:{mm:02}")),
                    2 => out.push_str(&format!("{sign}{hh:02}")),
                    _ => out.push_str(&format!("{sign}{hh}")),
                }
                i += n;
            }
            'H' | 'h' => {
                let n = token(&chars, i, c).min(2);
                let value = if c == 'H' { hour } else { hour12 };
                if n == 2 {
                    out.push_str(&format!("{value:02}"));
                } else {
                    out.push_str(&value.to_string());
                }
                i += n;
            }
            'm' => {
                let n = token(&chars, i, 'm').min(2);
                if n == 2 {
                    out.push_str(&format!("{minute:02}"));
                } else {
                    out.push_str(&minute.to_string());
                }
                i += n;
            }
            's' => {
                let n = token(&chars, i, 's').min(2);
                if n == 2 {
                    out.push_str(&format!("{second:02}"));
                } else {
                    out.push_str(&second.to_string());
                }
                i += n;
            }
            't' => {
                let n = token(&chars, i, 't').min(2);
                if n >= 2 {
                    out.push_str(ampm);
                } else {
                    out.extend(ampm.chars().take(1));
                }
                i += n;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}
/// Extract the word at the caret using only the current line text.
fn word_at_cursor(state: &npp_editor::EditorState) -> String {
    let pos = state.selection().0;
    let (line, col) = state.line_col_for_char(pos);
    let Some((start, end)) = state.line_char_range(line) else {
        return String::new();
    };
    let line_text = state.text_in_char_range(start, end);
    let chars: Vec<char> = line_text.chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let col = col.min(chars.len());
    let anchor = if col < chars.len() && is_word(chars[col]) {
        Some(col)
    } else if col > 0 && is_word(chars[col - 1]) {
        Some(col - 1)
    } else {
        None
    };
    let Some(anchor) = anchor else {
        return String::new();
    };
    let mut left = anchor;
    while left > 0 && is_word(chars[left - 1]) {
        left -= 1;
    }
    let mut right = anchor + 1;
    while right < chars.len() && is_word(chars[right]) {
        right += 1;
    }
    chars[left..right].iter().collect()
}
