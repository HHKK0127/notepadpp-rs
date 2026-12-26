//! Session, tab, file save/print, navigation and workspace actions.

use super::*;

impl NotepadApp {
    /// Restore the previous session (tabs, cursors, split state).
    pub(super) fn restore_session(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(session) = npp_core::Session::load() else {
            return false;
        };
        if session.is_empty() {
            return false;
        }
        for saved in &session.tabs {
            let restored = if let Some(path) = &saved.path {
                if self.open_path_inner(PathBuf::from(path), cx) {
                    self.adopt_doc_id(self.tabs.len() - 1, &saved.doc_id);
                    true
                } else {
                    false
                }
            } else if let Some(text) = &saved.text {
                let tab_width = self.config.tab_width;
                let use_spaces = self.config.use_spaces;
                let auto_indent = self.config.auto_indent;
                let text = text.clone();
                let view = cx.new(move |cx| {
                    let mut state = EditorState::new();
                    state.set_tab_width(tab_width);
                    state.set_use_spaces(use_spaces);
                    state.set_auto_indent(auto_indent);
                    let len = state.char_len();
                    state.replace_chars(0, len, &text);
                    EditorView::new(state, cx)
                });
                let untitled_id = self.next_untitled;
                self.next_untitled += 1;
                let doc_id = if saved.doc_id.is_empty() {
                    npp_core::new_doc_id()
                } else {
                    saved.doc_id.clone()
                };
                self.push_tab(view, untitled_id, doc_id, cx);
                true
            } else {
                false
            };
            // Restore the cursor and the view-level read-only flag.
            if restored && let Some(tab) = self.tabs.last() {
                let view = tab.view.clone();
                let line = saved.cursor_line;
                let col = saved.cursor_col;
                let read_only = saved.read_only;
                view.update(cx, |v, _cx| {
                    if let Some((start, end)) = v.state.line_char_range(line) {
                        let idx = (start + col).min(end);
                        v.state.set_cursor(idx, false);
                    }
                    v.state.set_read_only(read_only);
                });
            }
        }
        if self.tabs.is_empty() {
            return false;
        }
        let last = self.tabs.len() - 1;
        self.active = session.active.min(last);
        self.secondary = session.secondary.min(last);
        self.split_open = session.split_open;
        true
    }

    /// Persist the current session.
    pub(super) fn save_session(&self, cx: &Context<Self>) {
        if !self.config.remember_last_session {
            return;
        }
        let session = self.current_session(cx);
        let _ = session.save();
    }

    /// Build a session from the current tabs (shared by save_session and save_workspace).
    pub(super) fn current_session(&self, cx: &Context<Self>) -> npp_core::Session {
        let mut session = npp_core::Session {
            tabs: Vec::new(),
            active: self.active,
            split_open: self.split_open,
            secondary: self.secondary,
        };
        for tab in &self.tabs {
            let view = tab.view.read(cx);
            let (line, col) = view.state.line_col();
            let saved = match view.state.path() {
                Some(path) => npp_core::SessionTab {
                    doc_id: tab.doc_id.clone(),
                    read_only: view.state.is_read_only(),
                    path: Some(path.to_string_lossy().to_string()),
                    text: None,
                    cursor_line: line,
                    cursor_col: col,
                },
                None => npp_core::SessionTab {
                    doc_id: tab.doc_id.clone(),
                    read_only: view.state.is_read_only(),
                    path: None,
                    text: Some(view.state.text()),
                    cursor_line: line,
                    cursor_col: col,
                },
            };
            session.tabs.push(saved);
        }
        session
    }

    /// Index of the tab shown by the focused pane.
    pub(super) fn active_index(&self) -> usize {
        if self.split_open && self.focused_pane == Pane::Secondary {
            self.secondary
        } else {
            self.active
        }
    }

    pub(super) fn activate_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.tabs.len() {
            return;
        }
        self.set_focused_index(index);
        self.focus_active(window, cx);
        self.save_session(cx);
        cx.notify();
    }

    /// Set the active tab of the focused pane.
    pub(super) fn set_focused_index(&mut self, index: usize) {
        match self.focused_pane {
            Pane::Secondary if self.split_open => self.secondary = index,
            _ => self.active = index,
        }
    }

    /// Move the tab at `from` to position `to` (drag reorder).
    pub(super) fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let len = self.tabs.len();
        if from == to || from >= len || to >= len {
            return;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        let remap = |i: usize| -> usize {
            if i == from {
                to
            } else if from < to && i > from && i <= to {
                i - 1
            } else if to < from && i >= to && i < from {
                i + 1
            } else {
                i
            }
        };
        self.active = remap(self.active);
        self.secondary = remap(self.secondary);
        cx.notify();
    }

    pub(super) fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.active = 0;
            self.secondary = 0;
            self.new_tab(cx);
        } else {
            if index < self.active {
                self.active -= 1;
            }
            if index < self.secondary {
                self.secondary -= 1;
            }
            let last = self.tabs.len() - 1;
            self.active = self.active.min(last);
            self.secondary = self.secondary.min(last);
        }
        self.focus_active(window, cx);
        self.save_session(cx);
        cx.notify();
    }

    pub(super) fn toggle_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.split_open = !self.split_open;
        if self.split_open {
            self.secondary = if self.tabs.len() > 1 {
                (self.active + 1) % self.tabs.len()
            } else {
                self.active
            };
        }
        self.focused_pane = Pane::Primary;
        self.focus_active(window, cx);
        self.save_session(cx);
        cx.notify();
    }

    pub(super) fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active_index();
        if let Some(tab) = self.tabs.get(index) {
            let handle = tab.view.focus_handle(cx);
            window.focus(&handle, cx);
        }
    }

    /// Save tab `index`. Returns `true` when the file was written.
    pub(super) fn save_tab(
        &mut self,
        index: usize,
        force_dialog: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tab) = self.tabs.get(index) else {
            return false;
        };
        let view = tab.view.clone();
        let (existing_path, default_name) = {
            let v = view.read(cx);
            (
                v.state.path().map(|p| p.to_path_buf()),
                v.state
                    .file_name()
                    .unwrap_or_else(|| "untitled.txt".to_string()),
            )
        };
        let target = if force_dialog || existing_path.is_none() {
            let mut dialog = rfd::FileDialog::new().set_file_name(&default_name);
            if !self.config.default_dir.is_empty() {
                dialog = dialog.set_directory(&self.config.default_dir);
            }
            dialog.save_file()
        } else {
            existing_path
        };
        let Some(target) = target else {
            return false;
        };
        let mut result: std::io::Result<()> = Ok(());
        view.update(cx, |view, _cx| {
            result = view.state.save_as(&target);
        });
        match result {
            Ok(()) => {
                let fell_back = view.read(cx).state.would_fallback_to_utf8();
                if fell_back {
                    self.status_message = Some(loc_format(
                        self.loc.get("status.saved_utf8_fallback"),
                        &[&target.display().to_string()],
                    ));
                } else {
                    self.status_message = Some(loc_format(
                        self.loc.get("status.saved"),
                        &[&target.display().to_string()],
                    ));
                }
                if self.external_change.as_deref() == Some(target.as_path()) {
                    self.external_change = None;
                }
                // Update file watcher baseline so our own save is not
                // flagged as an external change at the next poll.
                self.file_watcher.watch(&target);
                if let Some(tab) = self.tabs.get(index) {
                    let key = self.backup_key(tab, cx);
                    let _ = self.backups.remove(&key);
                }
                self.refresh_udl(index, cx);
                cx.notify();
                true
            }
            Err(err) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.save_failed"),
                    &[&err.to_string()],
                ));
                cx.notify();
                false
            }
        }
    }

    pub(super) fn save_active(&mut self, force_dialog: bool, cx: &mut Context<Self>) {
        let active = self.active_index();
        self.save_tab(active, force_dialog, cx);
    }

    /// Print the active document by rendering it to a PDF and opening it.
    pub(super) fn print_active(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        self.print_active_inner(view, npp_core::pdf::PrintSettings::default(), cx);
    }

    pub(super) fn print_active_with_settings(
        &mut self,
        settings: npp_core::pdf::PrintSettings,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        self.print_active_inner(view, settings, cx);
    }

    pub(super) fn print_active_inner(
        &mut self,
        view: gpui::Entity<EditorView>,
        settings: npp_core::pdf::PrintSettings,
        cx: &mut Context<Self>,
    ) {
        let (text, name) = {
            let v = view.read(cx);
            (
                v.state.text(),
                v.state
                    .file_name()
                    .unwrap_or_else(|| "untitled.txt".to_string()),
            )
        };
        let pdf = npp_core::pdf::text_to_pdf(&text, &name, Some(&settings));
        let dir = std::env::temp_dir().join("notepadpp-rs-print");
        if let Err(err) = std::fs::create_dir_all(&dir) {
            self.status_message = Some(format!("Print failed: {err}"));
            cx.notify();
            return;
        }
        let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name);
        let path = dir.join(format!("{stem}.pdf"));
        match npp_core::atomic::atomic_write(&path, &pdf) {
            Ok(()) => {
                let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
                self.status_message = Some(format!("Printed to {}", path.display()));
            }
            Err(err) => self.status_message = Some(format!("Print failed: {err}")),
        }
        cx.notify();
    }

    /// Show the first page of the print layout as a preview.
    pub(super) fn preview_print(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        let text = view.read(cx).state.text();
        let lines = npp_core::pdf::wrap_lines(&text, npp_core::pdf::chars_per_line());
        let per_page = npp_core::pdf::lines_per_page();
        let total = lines.len();
        let shown: Vec<String> = lines.into_iter().take(per_page).collect();
        self.print_preview_text = format!(
            "{}\n\n-- page 1 ({} lines total) --",
            shown.join("\n"),
            total
        );
        self.print_preview_open = true;
        cx.notify();
    }

    pub(super) fn on_navigate_back(
        &mut self,
        _: &NavigateBack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate_back(cx);
        self.focus_active(window, cx);
    }

    pub(super) fn on_navigate_forward(
        &mut self,
        _: &NavigateForward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate_forward(cx);
        self.focus_active(window, cx);
    }

    /// Move back to the previous navigation point.
    pub(super) fn navigate_back(&mut self, cx: &mut Context<Self>) {
        if self.nav_history_index > 0 {
            self.nav_history_index -= 1;
            let (line, col) = self.nav_history[self.nav_history_index];
            self.go_to_line_col(line, col, cx);
        }
        cx.notify();
    }

    pub(super) fn navigate_forward(&mut self, cx: &mut Context<Self>) {
        if self.nav_history_index + 1 < self.nav_history.len() {
            self.nav_history_index += 1;
            let (line, col) = self.nav_history[self.nav_history_index];
            self.go_to_line_col(line, col, cx);
        }
        cx.notify();
    }

    /// Record a navigation point when the cursor moves.
    pub(super) fn record_nav(&mut self, cx: &Context<Self>) {
        if let Some(view) = self.tabs.get(self.active_index()).map(|t| t.view.clone()) {
            let (line, col) = view.read(cx).state.line_col();
            let pos = (line, col);
            if self.nav_history.last() != Some(&pos) {
                self.nav_history.truncate(self.nav_history_index + 1);
                self.nav_history.push(pos);
                self.nav_history_index = self.nav_history.len() - 1;
                if self.nav_history.len() > 50 {
                    self.nav_history.remove(0);
                    self.nav_history_index = self.nav_history.len() - 1;
                }
            }
        }
    }

    /// Move cursor to (line, col).
    pub(super) fn go_to_line_col(&mut self, line: usize, col: usize, cx: &mut Context<Self>) {
        if let Some(view) = self.tabs.get(self.active_index()).map(|t| t.view.clone()) {
            view.update(cx, |v, cx| {
                let char_idx = v.state.line_char_range(line).map(|(s, _)| s).unwrap_or(0);
                v.state.set_cursor(char_idx + col, false);
                cx.notify();
            });
        }
    }

    pub(super) fn toggle_tab_pin(&mut self, cx: &mut Context<Self>) {
        let index = self.active_index();
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.pinned = !tab.pinned;
            let pinned = tab.pinned;
            self.status_message = Some(if pinned {
                "Tab pinned".to_string()
            } else {
                "Tab unpinned".to_string()
            });
        }
        cx.notify();
    }

    /// Cycle the active tab's accent colour (then back to none).
    pub(super) fn cycle_tab_color(&mut self, cx: &mut Context<Self>) {
        let index = self.active_index();
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.color = match tab.color {
                None => Some(0),
                Some(c) => {
                    let next = c as usize + 1;
                    if next >= TAB_COLORS.len() {
                        None
                    } else {
                        Some(next as u8)
                    }
                }
            };
        }
        cx.notify();
    }

    /// Close `index`, asking for confirmation first when it has unsaved changes.
    pub(super) fn request_close_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if tab.pinned {
            self.status_message = Some(self.loc.get("status.tab_pinned_close").to_string());
            cx.notify();
            return;
        }
        let dirty = tab.view.read(cx).state.is_dirty();
        if dirty {
            self.pending_close = Some(index);
            cx.notify();
        } else {
            self.pending_close = None;
            self.close_tab(index, window, cx);
        }
    }

    /// Quit the application, prompting for unsaved changes first.
    pub(super) fn request_quit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        // If there is already a pending confirmation for a separate tab close,
        // do NOT fold quit into it — the user might click Discard expecting
        // only one tab to close, then the app would quit unexpectedly.
        if self.pending_close.is_some() {
            return;
        }
        let first_dirty = self
            .tabs
            .iter()
            .position(|tab| tab.view.read(cx).state.is_dirty());
        if let Some(index) = first_dirty {
            self.pending_quit = true;
            self.pending_close = Some(index);
            cx.notify();
        } else {
            cx.quit();
        }
    }

    pub(super) fn confirm_save_and_close(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved = self.save_tab(index, false, cx);
        if saved {
            self.pending_close = None;
            self.close_tab(index, window, cx);
        }
        if self.pending_quit {
            if saved {
                // All dirty tabs resolved → proceed with quit or workspace.
                let still_dirty = self
                    .tabs
                    .iter()
                    .any(|tab| tab.view.read(cx).state.is_dirty());
                if !still_dirty {
                    self.pending_quit = false;
                    if let Some(ws_path) = self.pending_workspace.take() {
                        self.do_load_workspace(ws_path, cx);
                    } else {
                        cx.quit();
                    }
                } else {
                    // Open the next dirty tab.
                    self.pending_close = self
                        .tabs
                        .iter()
                        .position(|tab| tab.view.read(cx).state.is_dirty());
                    cx.notify();
                }
            } else {
                // Save was cancelled or failed — abort the entire quit /
                // workspace load so the user is not stuck in a loop.
                self.pending_quit = false;
                self.pending_workspace = None;
                self.pending_close = None;
                self.pending_close_queue.clear();
                cx.notify();
            }
        } else if !self.pending_close_queue.is_empty() {
            if saved {
                self.pending_close_queue.remove(0);
                self.continue_close_tabs(window, cx);
            } else {
                // Save was cancelled: keep the confirmation open so the user
                // can still choose Don't Save or Cancel.
                cx.notify();
            }
        }
    }

    // ---- action handlers -------------------------------------------------

    pub(super) fn on_new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        self.new_tab(cx);
        self.focus_active(window, cx);
        cx.notify();
    }

    pub(super) fn on_open_file(
        &mut self,
        _: &OpenFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut dialog = rfd::FileDialog::new();
        if !self.config.default_dir.is_empty() {
            dialog = dialog.set_directory(&self.config.default_dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.open_path(path, cx);
            self.focus_active(window, cx);
        }
        cx.notify();
    }

    /// Open a file from an absolute path (used by IPC and CLI).
    pub fn open_file_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.open_path(path, cx);
    }

    pub(super) fn on_save_file(
        &mut self,
        _: &SaveFile,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_active(false, cx);
    }

    pub(super) fn on_save_file_as(
        &mut self,
        _: &SaveFileAs,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_active(true, cx);
    }

    pub(super) fn on_open_workspace(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let path = rfd::FileDialog::new()
            .add_filter("Notepad++ Workspace", &["npp-work"])
            .pick_file();
        if let Some(path) = path {
            self.load_workspace(path, cx);
        }
        cx.notify();
    }

    pub(super) fn on_save_workspace(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.save_workspace(cx);
    }

    pub(super) fn load_workspace(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        // Check for unsaved tabs before clearing them.
        let first_dirty = self
            .tabs
            .iter()
            .position(|tab| tab.view.read(cx).state.is_dirty());
        if let Some(index) = first_dirty {
            self.pending_workspace = Some(path);
            self.pending_quit = true;
            self.pending_close = Some(index);
            cx.notify();
            return;
        }
        self.do_load_workspace(path, cx);
    }

    /// Actually load workspace tabs (assumes dirty tabs are resolved).
    pub(super) fn do_load_workspace(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let ws = match npp_core::workspace::Workspace::load_from(&path) {
            Ok(ws) => ws,
            Err(e) => {
                self.status_message = Some(format!("Failed to load workspace: {e}"));
                return;
            }
        };
        self.tabs.clear();
        for tab in &ws.tabs {
            if let Some(p) = &tab.path {
                let before = self.tabs.len();
                self.open_path(std::path::PathBuf::from(p), cx);
                if self.tabs.len() > before {
                    self.adopt_doc_id(before, &tab.doc_id);
                    if tab.read_only
                        && let Some(view) = self.tabs.get(before).map(|t| t.view.clone())
                    {
                        view.update(cx, |v, _cx| v.state.set_read_only(true));
                    }
                }
            }
        }
        // Add at least one untitled tab if none loaded.
        if self.tabs.is_empty() {
            let view = cx
                .new(|cx| crate::editor_view::EditorView::new(npp_editor::EditorState::new(), cx));
            self.push_tab(view, self.next_untitled, npp_core::new_doc_id(), cx);
            self.next_untitled += 1;
        }
        self.active = ws.active.min(self.tabs.len().max(1) - 1);
        self.secondary = self.secondary.min(self.tabs.len().max(1) - 1);
        self.save_session(cx);
        self.status_message = Some(format!("Loaded workspace: {}", path.display()));
        cx.notify();
    }

    pub(super) fn save_workspace(&mut self, cx: &mut Context<Self>) {
        // Build session from current app state
        let session = self.current_session(cx);
        let suggested_name = self
            .tabs
            .get(self.active_index())
            .and_then(|t| t.view.read(cx).state.file_name())
            .unwrap_or_else(|| "untitled".to_string());
        let path = rfd::FileDialog::new()
            .set_file_name(format!("{}.npp-work", suggested_name))
            .add_filter("Notepad++ Workspace", &["npp-work"])
            .save_file();
        if let Some(path) = path {
            let ws = npp_core::workspace::Workspace::from_session(&session, &suggested_name);
            if let Err(e) = ws.save_to(&path) {
                self.status_message = Some(format!("Failed to save workspace: {e}"));
            } else {
                self.status_message = Some(format!("Saved workspace: {}", path.display()));
            }
        }
        cx.notify();
    }

    pub(super) fn on_print(&mut self, _: &Print, _window: &mut Window, cx: &mut Context<Self>) {
        self.print_settings_draft = npp_core::pdf::PrintSettings::default();
        self.print_settings_open = true;
        cx.notify();
    }

    pub(super) fn on_close_tab(
        &mut self,
        _: &CloseTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self.active_index();
        self.request_close_tab(active, window, cx);
    }

    pub(super) fn on_next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() > 1 {
            let next = (self.active_index() + 1) % self.tabs.len();
            self.set_focused_index(next);
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    pub(super) fn on_prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() > 1 {
            let prev = (self.active_index() + self.tabs.len() - 1) % self.tabs.len();
            self.set_focused_index(prev);
            self.focus_active(window, cx);
            cx.notify();
        }
    }
}
