//! Session, tab, file save/print, navigation and workspace actions.

use super::*;

/// Make a user-supplied tab title safe to use as a suggested file name on
/// every platform (strips Windows-reserved characters and trailing dots).
fn sanitize_suggested_file_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        return "untitled.txt".to_string();
    }
    let stem_upper = trimmed.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|r| stem_upper == *r)
        || ((stem_upper.starts_with("COM") || stem_upper.starts_with("LPT"))
            && stem_upper.len() == 4
            && stem_upper.as_bytes()[3].is_ascii_digit());
    if reserved {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    }
}

impl NotepadApp {
    /// Restore saved tabs (shared by session and workspace loading).
    fn restore_saved_tabs(
        &mut self,
        saved_tabs: &[npp_core::SessionTab],
        cx: &mut Context<Self>,
    ) -> usize {
        let mut restored_count = 0;
        for saved in saved_tabs {
            let restored_index = if let Some(path) = saved.path_buf() {
                if self.open_path_inner(path, cx) {
                    let index = self.tabs.len() - 1;
                    self.adopt_doc_id(index, &saved.doc_id);
                    if let Some(tab) = self.tabs.get_mut(index) {
                        tab.pinned = saved.pinned;
                        tab.color = saved.color;
                    }
                    Some(index)
                } else {
                    None
                }
            } else if let Some(text) = &saved.text {
                let mut state = self.editor_state_from_text(text);
                if !text.is_empty() {
                    state.mark_dirty();
                }
                let view = cx.new(|cx| EditorView::new(state, cx));
                let untitled_id = self.next_untitled;
                self.next_untitled += 1;
                let doc_id = if saved.doc_id.is_empty() {
                    npp_core::new_doc_id()
                } else {
                    saved.doc_id.clone()
                };
                self.push_tab(view, untitled_id, doc_id, cx);
                let index = self.tabs.len() - 1;
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.custom_title = saved.title.clone();
                    tab.pinned = saved.pinned;
                    tab.color = saved.color;
                }
                Some(index)
            } else {
                None
            };
            if let Some(index) = restored_index {
                restored_count += 1;
                // Restore the cursor and the view-level read-only flag.
                if let Some(tab) = self.tabs.get(index) {
                    let view = tab.view.clone();
                    let line = saved.cursor_line;
                    let col = saved.cursor_col;
                    let read_only = saved.read_only;
                    view.update(cx, |v, _cx| {
                        if let Some((start, end)) = v.state.line_char_range(line) {
                            let idx = start.saturating_add(col).min(end);
                            v.state.set_cursor(idx, false);
                        }
                        v.state.set_read_only(read_only);
                    });
                }
            }
        }
        restored_count
    }

    /// Restore the previous session (tabs, cursors, split state).
    pub(super) fn restore_session(&mut self, cx: &mut Context<Self>) -> bool {
        if self.isolated_state {
            return false;
        }
        let Some(session) = npp_core::Session::load() else {
            return false;
        };
        self.session_saved_at = session.saved_at;
        if session.is_empty() {
            return false;
        }
        if self.restore_saved_tabs(&session.tabs, cx) == 0 {
            return false;
        }
        npp_core::logging::debug(
            "session",
            format!("restored {} saved tab(s)", self.tabs.len()),
        );
        let last = self.tabs.len() - 1;
        self.active = session.active.min(last);
        self.secondary = session.secondary.min(last);
        self.split_open = session.split_open;
        true
    }

    /// Persist the current session. Returns `false` when writing failed.
    pub(super) fn save_session(&self, cx: &Context<Self>) -> bool {
        if !self.config.remember_last_session || self.isolated_state {
            return true;
        }
        let session = self.current_session(cx);
        if let Err(err) = session.save() {
            npp_core::logging::error("session", format!("failed to save session: {err}"));
            return false;
        }
        true
    }

    /// Persist the session while excluding unsaved untitled tabs the user
    /// explicitly chose to discard on quit.
    fn save_exit_session_without_discarded_untitled(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.config.remember_last_session || self.isolated_state {
            return true;
        }
        let mut excluded_flags = Vec::with_capacity(self.tabs.len());
        let mut mapping = Vec::with_capacity(self.tabs.len());
        let mut next = 0usize;
        for tab in &self.tabs {
            let view = tab.view.read(cx);
            let excluded = view.state.path().is_none() && view.state.is_dirty();
            excluded_flags.push(excluded);
            if excluded {
                mapping.push(None);
            } else {
                mapping.push(Some(next));
                next += 1;
            }
        }
        let remap = |old: usize| -> usize {
            if next == 0 {
                return 0;
            }
            if let Some(Some(mapped)) = mapping.get(old) {
                return *mapped;
            }
            for i in (0..old).rev() {
                if let Some(Some(mapped)) = mapping.get(i) {
                    return *mapped;
                }
            }
            for i in old + 1..mapping.len() {
                if let Some(Some(mapped)) = mapping.get(i) {
                    return *mapped;
                }
            }
            0
        };
        let active = remap(self.active);
        let secondary = remap(self.secondary);
        let mut session = self.current_session(cx);
        let mut index = 0usize;
        session.tabs.retain(|_| {
            let keep = !excluded_flags.get(index).copied().unwrap_or(false);
            index += 1;
            keep
        });
        session.active = active;
        session.secondary = secondary;
        if let Err(err) = session.save() {
            npp_core::logging::error("session", format!("failed to save session: {err}"));
            let message = self.loc.get("status.session_save_failed").to_string();
            self.status_message = Some(message);
            cx.notify();
            return false;
        }
        true
    }

    /// Save the session and report a visible status message on failure.
    pub(super) fn save_session_or_status(&mut self, cx: &mut Context<Self>) -> bool {
        if self.save_session(cx) {
            return true;
        }
        let message = self.loc.get("status.session_save_failed").to_string();
        self.status_message = Some(message);
        cx.notify();
        false
    }

    /// Build a session from the current tabs (shared by save_session and save_workspace).
    pub(super) fn current_session(&self, cx: &Context<Self>) -> npp_core::Session {
        let mut session = npp_core::Session {
            tabs: Vec::new(),
            active: self.active,
            split_open: self.split_open,
            secondary: self.secondary,
            saved_at: 0,
        };
        for tab in &self.tabs {
            let view = tab.view.read(cx);
            let (line, col) = view.state.line_col();
            let saved = match view.state.path() {
                Some(path) => {
                    let mut saved = npp_core::SessionTab::from_path(path);
                    saved.doc_id = tab.doc_id.clone();
                    saved.read_only = view.state.is_read_only();
                    saved.pinned = tab.pinned;
                    saved.color = tab.color;
                    saved.cursor_line = line;
                    saved.cursor_col = col;
                    saved
                }
                None => {
                    let mut saved = npp_core::SessionTab::from_text(view.state.text());
                    saved.doc_id = tab.doc_id.clone();
                    saved.read_only = view.state.is_read_only();
                    saved.title = tab.custom_title.clone();
                    saved.pinned = tab.pinned;
                    saved.color = tab.color;
                    saved.cursor_line = line;
                    saved.cursor_col = col;
                    saved
                }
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
        // Session persistence happens on save/close/quit and other tab-list
        // changes, not on every click, so large untitled tabs do not trigger
        // a full JSON write when switching tabs.
        cx.notify();
    }

    /// Set the active tab of the focused pane.
    pub(super) fn set_focused_index(&mut self, index: usize) {
        match self.focused_pane {
            Pane::Secondary if self.split_open => self.secondary = index,
            _ => self.active = index,
        }
        self.reset_search_context();
    }

    /// Move the tab at `from` to position `to` (drag reorder).
    pub(super) fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let len = self.tabs.len();
        if from == to || from >= len || to >= len {
            return;
        }
        // Upstream exchangeTabItemData refuses to move across the pin boundary.
        if self.tabs[from].pinned != self.tabs[to].pinned {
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
        self.save_session(cx);
        cx.notify();
    }

    pub(super) fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let (old_path, untitled_id, doc_id) = {
            let tab = &self.tabs[index];
            let path = tab
                .view
                .read(cx)
                .state
                .path()
                .map(std::path::Path::to_path_buf);
            (path, tab.untitled_id, tab.doc_id.clone())
        };
        self.tabs.remove(index);
        if let Some(path) = &old_path {
            npp_core::logging::info(
                "file",
                format!("closed {}", npp_core::logging::redact_path(path)),
            );
        } else {
            npp_core::logging::debug("file", "closed untitled tab");
        }
        self.remove_backup_keys_for(old_path.as_deref(), untitled_id, &doc_id);
        if let Some(path) = old_path {
            let still_used = self
                .tabs
                .iter()
                .any(|tab| tab.view.read(cx).state.path() == Some(path.as_path()));
            if !still_used {
                self.file_watcher.unwatch(&path);
                if self.external_change.as_deref() == Some(path.as_path()) {
                    self.external_change = None;
                }
            }
        }
        self.reset_search_context();
        if self.tabs.is_empty() {
            self.active = 0;
            self.secondary = 0;
            if self.config.tab_quit_on_empty && self.save_session_or_status(cx) {
                cx.quit();
                return;
            }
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

    /// Save tab `index`. Returns `true` when the file was written
    /// synchronously. When a destination dialog is required the dialog runs
    /// asynchronously and this returns `false` (the save runs when it closes).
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
                sanitize_suggested_file_name(
                    &v.state
                        .file_name()
                        .or_else(|| tab.custom_title.clone())
                        .unwrap_or_else(|| "untitled.txt".to_string()),
                ),
            )
        };
        if force_dialog || existing_path.is_none() {
            let mut dialog = rfd::FileDialog::new().set_file_name(&default_name);
            if let Some(dir) = self.config.dialog_start_dir(existing_path.as_deref()) {
                dialog = dialog.set_directory(dir);
            }
            let task = super::file_dialogs::save_file(cx, dialog);
            let doc_id = self.tabs[index].doc_id.clone();
            cx.spawn(async move |this, cx| {
                let Some(path) = task.await else {
                    return;
                };
                let _ = this.update(cx, |this, cx| {
                    if let Some(i) = this.tabs.iter().position(|tab| tab.doc_id == doc_id) {
                        this.save_tab_to_path(i, path, cx);
                    }
                });
            })
            .detach();
            return false;
        }
        self.save_tab_to_path(index, existing_path.unwrap_or_default(), cx)
    }

    /// Write tab `index` to `target` and update its watcher, backups and
    /// session. Returns `true` on success.
    pub(super) fn save_tab_to_path(
        &mut self,
        index: usize,
        target: PathBuf,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tab) = self.tabs.get(index) else {
            return false;
        };
        let view = tab.view.clone();
        let existing_path = view.read(cx).state.path().map(|p| p.to_path_buf());
        let untitled_id = tab.untitled_id;
        let doc_id = tab.doc_id.clone();
        if self.config.backup_on_save && target.exists() {
            let base_backup =
                if self.config.backup_use_custom_dir && !self.config.backup_dir.trim().is_empty() {
                    let dir = PathBuf::from(self.config.backup_dir.trim());
                    let _ = std::fs::create_dir_all(&dir);
                    use std::hash::{Hash, Hasher};
                    let name = target
                        .file_name()
                        .map(|value| value.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "file".to_string());
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    target.hash(&mut hasher);
                    dir.join(format!("{name}-{:016x}.bak", hasher.finish()))
                } else {
                    let mut backup = target.clone().into_os_string();
                    backup.push(".bak");
                    PathBuf::from(backup)
                };
            let backup = if self.config.backup_verbose && base_backup.exists() {
                let mut index = 1usize;
                loop {
                    let mut candidate = base_backup.clone().into_os_string();
                    candidate.push(format!(".{index}"));
                    let candidate = PathBuf::from(candidate);
                    if !candidate.exists() {
                        break candidate;
                    }
                    index = index.saturating_add(1);
                }
            } else {
                base_backup
            };
            if let Err(err) = std::fs::copy(&target, &backup) {
                npp_core::logging::error(
                    "backup",
                    format!(
                        "failed to write backup {}: {err}",
                        npp_core::logging::redact_path(&backup)
                    ),
                );
            }
        }
        let _span = npp_core::logging::Span::start("file", "save");
        let mut result: std::io::Result<()> = Ok(());
        view.update(cx, |view, _cx| {
            result = view.state.save_as(&target);
        });
        match result {
            Ok(()) => {
                let fell_back = view.read(cx).state.last_save_fell_back();
                npp_core::logging::info(
                    "file",
                    format!("saved {}", npp_core::logging::redact_path(&target)),
                );
                if fell_back {
                    npp_core::logging::info(
                        "file",
                        format!(
                            "saved {} as UTF-8 (selected code page cannot represent the text)",
                            npp_core::logging::redact_path(&target)
                        ),
                    );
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
                // Save As moved this tab away from the old path: stop
                // watching it (unless another tab still shows it) and drop
                // the old crash-recovery backup.
                if existing_path.as_deref() != Some(target.as_path())
                    && let Some(old_path) = existing_path.as_deref()
                {
                    let still_used = self.tabs.iter().enumerate().any(|(i, tab)| {
                        i != index && tab.view.read(cx).state.path() == Some(old_path)
                    });
                    if !still_used {
                        self.file_watcher.unwatch(old_path);
                    }
                }
                self.remove_backup_keys_for(existing_path.as_deref(), untitled_id, &doc_id);
                // Update file watcher baseline so our own save is not
                // flagged as an external change at the next poll.
                self.file_watcher.watch(&target);
                self.remove_backup_keys_for(Some(&target), untitled_id, &doc_id);
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.custom_title = None;
                }
                self.refresh_udl(index, cx);
                self.refresh_large_file_policy(index, cx);
                self.config.remember_dialog_dir(&target);
                if let Err(err) = self.config.save() {
                    npp_core::logging::error(
                        "settings",
                        format!("failed to save last used directory: {err}"),
                    );
                }
                self.save_session(cx);
                cx.notify();
                true
            }
            Err(err) => {
                npp_core::logging::error(
                    "file",
                    format!(
                        "save failed for {}: {err}",
                        npp_core::logging::redact_path(&target)
                    ),
                );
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
        self.print_active_inner(view, self.config.print_settings.clone(), None, cx);
    }

    pub(super) fn print_active_with_settings(
        &mut self,
        settings: npp_core::pdf::PrintSettings,
        range: Option<npp_core::pdf::PrintPageRange>,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        self.print_active_inner(view, settings, range, cx);
    }

    pub(super) fn print_active_inner(
        &mut self,
        view: gpui::Entity<EditorView>,
        settings: npp_core::pdf::PrintSettings,
        range: Option<npp_core::pdf::PrintPageRange>,
        cx: &mut Context<Self>,
    ) {
        let index = self
            .tabs
            .iter()
            .position(|tab| tab.view == view)
            .unwrap_or(self.active_index());
        let (text, name, source_path, font_family) = {
            let v = view.read(cx);
            let custom = self.tabs.get(index).and_then(|t| t.custom_title.clone());
            let file_name = v
                .state
                .file_name()
                .or(custom)
                .unwrap_or_else(|| "untitled.txt".to_string());
            (
                v.state.text(),
                sanitize_suggested_file_name(&file_name),
                v.state.path().map(std::path::Path::to_path_buf),
                crate::fonts::resolve_family(v.font_family()).to_string(),
            )
        };
        let short_date = super::search_actions::format_datetime_local("yyyy-MM-dd", &self.loc);
        let long_date = super::search_actions::format_datetime_local("MMMM d, yyyy", &self.loc);
        let time = super::search_actions::format_datetime_local("HH:mm", &self.loc);
        let syntax_lines = view
            .read(cx)
            .print_syntax_lines(&text, settings.print_option);
        let context = npp_core::pdf::PrintContext {
            file_path: source_path.as_deref(),
            short_date: &short_date,
            long_date: &long_date,
            time: &time,
            screen_fg: theme::editor_fg(),
            screen_bg: theme::editor_bg(),
            line_number_fg: theme::gutter_fg(),
            syntax_lines: Some(&syntax_lines),
            font_family: Some(&font_family),
        };
        let pdf = npp_core::pdf::text_to_pdf_with_context_range(
            &text,
            &name,
            &context,
            Some(&settings),
            range,
        );
        let dir = std::env::temp_dir().join("notepadpp-rs-print");
        if let Err(err) = std::fs::create_dir_all(&dir) {
            npp_core::logging::error("print", format!("failed to create print dir: {err}"));
            self.status_message = Some(loc_format(
                self.loc.get("status.print_failed"),
                &[&err.to_string()],
            ));
            cx.notify();
            return;
        }
        let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name);
        let path = dir.join(format!("{stem}.pdf"));
        match npp_core::atomic::atomic_write(&path, &pdf) {
            Ok(()) => {
                npp_core::logging::info(
                    "print",
                    format!("printed to {}", npp_core::logging::redact_path(&path)),
                );
                let opened = super::shell_open::open_with_default_app(&path);
                if let Err(err) = opened {
                    npp_core::logging::error("print", format!("failed to open PDF: {err}"));
                    self.status_message = Some(loc_format(
                        self.loc.get("status.printed_to_open_failed"),
                        &[&path.display().to_string(), &err.to_string()],
                    ));
                } else {
                    self.status_message = Some(loc_format(
                        self.loc.get("status.printed_to"),
                        &[&path.display().to_string()],
                    ));
                }
            }
            Err(err) => {
                npp_core::logging::error("print", format!("print failed: {err}"));
                self.status_message = Some(loc_format(
                    self.loc.get("status.print_failed"),
                    &[&err.to_string()],
                ));
            }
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
        let active = self.active_index();
        let (text, name, source_path, font_family) = {
            let v = view.read(cx);
            let custom = self.tabs.get(active).and_then(|t| t.custom_title.clone());
            let file_name = v
                .state
                .file_name()
                .or(custom)
                .unwrap_or_else(|| "untitled.txt".to_string());
            (
                v.state.text(),
                sanitize_suggested_file_name(&file_name),
                v.state.path().map(std::path::Path::to_path_buf),
                crate::fonts::resolve_family(v.font_family()).to_string(),
            )
        };
        let short_date = super::search_actions::format_datetime_local("yyyy-MM-dd", &self.loc);
        let long_date = super::search_actions::format_datetime_local("MMMM d, yyyy", &self.loc);
        let time = super::search_actions::format_datetime_local("HH:mm", &self.loc);
        let context = npp_core::pdf::PrintContext {
            file_path: source_path.as_deref(),
            short_date: &short_date,
            long_date: &long_date,
            time: &time,
            screen_fg: theme::editor_fg(),
            screen_bg: theme::editor_bg(),
            line_number_fg: theme::gutter_fg(),
            syntax_lines: None,
            font_family: Some(&font_family),
        };
        let preview =
            npp_core::pdf::preview_first_page(&text, &name, &context, &self.config.print_settings);
        let page_label = loc_format(
            self.loc.get("print.preview_page"),
            &[
                &preview.total_pages.to_string(),
                &preview.total_lines.to_string(),
            ],
        );
        self.print_preview_text = compose_print_preview_text(&preview.page_one, &page_label);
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
            let (doc_id, line, col) = self.nav_history[self.nav_history_index].clone();
            self.go_to_line_col_in_tab(&doc_id, line, col, cx);
        }
        cx.notify();
    }

    pub(super) fn navigate_forward(&mut self, cx: &mut Context<Self>) {
        if self.nav_history_index + 1 < self.nav_history.len() {
            self.nav_history_index += 1;
            let (doc_id, line, col) = self.nav_history[self.nav_history_index].clone();
            self.go_to_line_col_in_tab(&doc_id, line, col, cx);
        }
        cx.notify();
    }

    /// Record a navigation point when the cursor moves.
    pub(super) fn record_nav(&mut self, cx: &Context<Self>) {
        let Some(tab) = self.tabs.get(self.active_index()) else {
            return;
        };
        let doc_id = tab.doc_id.clone();
        let view = tab.view.clone();
        let (line, col) = view.read(cx).state.line_col();
        let pos = (doc_id, line, col);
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

    /// Move cursor to (line, col) in the tab identified by `doc_id`.
    fn go_to_line_col_in_tab(
        &mut self,
        doc_id: &str,
        line: usize,
        col: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.tabs.iter().position(|tab| tab.doc_id == doc_id) else {
            return;
        };
        self.active = index;
        self.focused_pane = Pane::Primary;
        if let Some(view) = self.tabs.get(index).map(|t| t.view.clone()) {
            view.update(cx, |v, cx| {
                let char_idx = v.state.line_char_range(line).map(|(s, _)| s).unwrap_or(0);
                v.state.set_cursor(char_idx.saturating_add(col), false);
                v.reveal_cursor(cx);
                cx.notify();
            });
        }
    }

    pub(super) fn toggle_tab_pin_at(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let pinned = tab.pinned;
        // Upstream moves pinned tabs to the start (when pinning) or end (when
        // unpinning) of their current pinned/unpinned group before toggling.
        let target = if !pinned {
            let mut t = index;
            while t > 0 && !self.tabs[t - 1].pinned {
                t -= 1;
            }
            t
        } else {
            let mut t = index;
            while t + 1 < self.tabs.len() && self.tabs[t + 1].pinned {
                t += 1;
            }
            t
        };
        if target != index {
            self.move_tab(index, target, cx);
            self.active = target;
            if self.split_open && self.focused_pane == Pane::Secondary {
                self.secondary = target;
            }
        }
        let now_pinned = if let Some(tab) = self.tabs.get_mut(target) {
            tab.pinned = !tab.pinned;
            tab.pinned
        } else {
            return;
        };
        self.status_message = Some(if now_pinned {
            self.loc.get("status.tab_pinned").to_string()
        } else {
            self.loc.get("status.tab_unpinned").to_string()
        });
        self.save_session(cx);
        cx.notify();
    }

    pub(super) fn toggle_tab_pin(&mut self, cx: &mut Context<Self>) {
        let index = self.active_index();
        self.toggle_tab_pin_at(index, cx);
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
        let dirty = tab.view.read(cx).state.is_dirty();
        if dirty {
            if self.active_index() != index {
                self.set_focused_index(index);
            }
            self.pending_close = Some(index);
            cx.notify();
        } else {
            self.pending_close = None;
            self.close_tab(index, window, cx);
        }
    }

    /// Save every pending dirty tab (using existing paths synchronously;
    /// untitled tabs continue through the normal save dialog).
    pub(super) fn save_all_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<String> = if self.pending_quit {
            self.tabs
                .iter()
                .filter(|tab| tab.view.read(cx).state.is_dirty())
                .map(|tab| tab.doc_id.clone())
                .collect()
        } else {
            self.pending_close_queue.clone()
        };
        let mut untitled_ids = Vec::new();
        for id in ids {
            let Some(i) = self.tabs.iter().position(|tab| tab.doc_id == id) else {
                continue;
            };
            if !self.tabs[i].view.read(cx).state.is_dirty() {
                continue;
            }
            if self.tab_path(i, cx).is_some() {
                if !self.save_tab(i, false, cx) {
                    cx.notify();
                    return;
                }
            } else {
                untitled_ids.push(id);
            }
        }
        if !untitled_ids.is_empty() {
            let first = untitled_ids[0].clone();
            if let Some(i) = self.tabs.iter().position(|tab| tab.doc_id == first) {
                self.pending_close = Some(i);
            }
            if !self.pending_quit {
                self.pending_close_queue = untitled_ids;
            }
            cx.notify();
            return;
        }
        if self.pending_quit {
            if !self.save_session_or_status(cx) {
                self.pending_quit = false;
                self.pending_close = None;
                self.pending_close_queue.clear();
                self.pending_workspace = None;
                return;
            }
            self.pending_quit = false;
            self.pending_close = None;
            self.pending_close_queue.clear();
            if let Some(ws_path) = self.pending_workspace.take() {
                self.do_load_workspace(ws_path, cx);
            } else {
                cx.quit();
            }
            return;
        }
        let ids = std::mem::take(&mut self.pending_close_queue);
        self.pending_close = None;
        for id in ids {
            if let Some(i) = self.tabs.iter().position(|tab| tab.doc_id == id) {
                self.close_tab(i, window, cx);
            }
        }
        self.save_session(cx);
        cx.notify();
    }

    fn discard_all_backups(&mut self, cx: &Context<Self>) {
        let mut paths = Vec::new();
        for tab in &self.tabs {
            let view = tab.view.read(cx);
            let path = view.state.path();
            self.remove_backup_keys_for(path, tab.untitled_id, &tab.doc_id);
            if let Some(path) = path {
                paths.push(path.to_path_buf());
            }
        }
        for path in paths {
            self.file_watcher.unwatch(&path);
        }
    }

    /// Discard every pending dirty tab and finish the close/quit flow.
    pub(super) fn discard_all_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_close = None;
        if self.pending_quit {
            self.pending_quit = false;
            self.pending_close_queue.clear();
            if let Some(ws_path) = self.pending_workspace.take() {
                self.discard_all_backups(cx);
                self.do_load_workspace(ws_path, cx);
            } else {
                if !self.save_exit_session_without_discarded_untitled(cx) {
                    return;
                }
                self.discard_all_backups(cx);
                cx.quit();
            }
            cx.notify();
            return;
        }
        let ids = std::mem::take(&mut self.pending_close_queue);
        for id in ids {
            if let Some(i) = self.tabs.iter().position(|tab| tab.doc_id == id) {
                self.close_tab(i, window, cx);
            }
        }
        self.save_session(cx);
        cx.notify();
    }

    /// Handler for the native window close button (WM_CLOSE on Windows,
    /// desktop close requests on Linux). Returns `true` when the window may
    /// close; returns `false` after opening the unsaved-changes prompt.
    pub(super) fn on_native_close(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.pending_close.is_some()
            || self.pending_project_quit.is_some()
            || self.project_quit_save_inflight
        {
            return false;
        }
        if self.any_dirty_project_panel() {
            self.project_quit_cursor = 0;
            if self.advance_project_quit_prompt(cx) {
                self.continue_quit_flow(cx);
            }
            return false;
        }
        if self.config.hot_exit {
            if !self.write_backups(cx) {
                self.status_message = Some(
                    self.loc
                        .get("status.hot_exit_backup_failed_close")
                        .to_string(),
                );
                cx.notify();
                return false;
            }
            return self.save_session_or_status(cx);
        }
        let first_dirty = self
            .tabs
            .iter()
            .position(|tab| tab.view.read(cx).state.is_dirty());
        if let Some(index) = first_dirty {
            self.pending_quit = true;
            self.pending_close = Some(index);
            cx.notify();
            return false;
        }
        self.save_session_or_status(cx)
    }

    /// Quit the application, prompting for unsaved changes first.
    pub(super) fn request_quit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        // If there is already a pending confirmation for a separate tab close,
        // do NOT fold quit into it — the user might click Discard expecting
        // only one tab to close, then the app would quit unexpectedly.
        if self.pending_close.is_some()
            || self.pending_project_quit.is_some()
            || self.project_quit_save_inflight
        {
            return;
        }
        self.project_quit_cursor = 0;
        if !self.advance_project_quit_prompt(cx) {
            return;
        }
        self.continue_quit_flow(cx);
    }

    /// Continue the quit sequence after Project Panel dirty checks have been
    /// resolved (upstream `saveProjectPanelsParams` -> remaining exit flow).
    pub(super) fn continue_quit_flow(&mut self, cx: &mut Context<Self>) {
        if self.config.hot_exit {
            if !self.write_backups(cx) {
                self.status_message = Some(
                    self.loc
                        .get("status.hot_exit_backup_failed_quit")
                        .to_string(),
                );
                cx.notify();
                return;
            }
            if !self.save_session_or_status(cx) {
                return;
            }
            cx.quit();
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
        } else if self.save_session_or_status(cx) {
            cx.quit();
        }
    }

    pub(super) fn confirm_save_and_close(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let needs_dialog = self
            .tabs
            .get(index)
            .map(|tab| {
                let v = tab.view.read(cx);
                v.state.path().is_none()
            })
            .unwrap_or(false);
        if !needs_dialog {
            let saved = self.save_tab(index, false, cx);
            self.finish_confirm_save_and_close(index, saved, window, cx);
            return;
        }
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let default_name = sanitize_suggested_file_name(
            &tab.view
                .read(cx)
                .state
                .file_name()
                .or_else(|| tab.custom_title.clone())
                .unwrap_or_else(|| "untitled.txt".to_string()),
        );
        let doc_id = tab.doc_id.clone();
        let current_path = tab.view.read(cx).state.path().map(|p| p.to_path_buf());
        let mut dialog = rfd::FileDialog::new().set_file_name(&default_name);
        if let Some(dir) = self.config.dialog_start_dir(current_path.as_deref()) {
            dialog = dialog.set_directory(dir);
        }
        let task = super::file_dialogs::save_file(cx, dialog);
        self.confirm_save_inflight = true;
        cx.spawn_in(window, async move |this, cx| {
            let path = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.confirm_save_inflight = false;
                let Some(i) = this.tabs.iter().position(|tab| tab.doc_id == doc_id) else {
                    this.pending_close = None;
                    this.pending_quit = false;
                    this.pending_workspace = None;
                    this.pending_close_queue.clear();
                    cx.notify();
                    return;
                };
                let saved = match path {
                    Some(path) => this.save_tab_to_path(i, path, cx),
                    None => false,
                };
                this.finish_confirm_save_and_close(i, saved, window, cx);
            });
        })
        .detach();
    }

    /// Continue the close/quit/workspace sequence after a save attempt.
    fn finish_confirm_save_and_close(
        &mut self,
        index: usize,
        saved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_save_inflight = false;
        // The confirmation may have been dismissed (Cancel/Discard) while a
        // native save dialog was still open; in that case never close a tab.
        if !self.pending_quit && self.pending_close.is_none() {
            cx.notify();
            return;
        }
        if self.pending_quit {
            if saved {
                // Saving during quit/workspace load keeps the tab open in the
                // session; only advance to the next dirty tab or proceed.
                self.pending_close = None;
                let still_dirty = self
                    .tabs
                    .iter()
                    .any(|tab| tab.view.read(cx).state.is_dirty());
                if !still_dirty {
                    if !self.save_session_or_status(cx) {
                        self.pending_quit = false;
                        self.pending_workspace = None;
                        self.pending_close = None;
                        self.pending_close_queue.clear();
                        return;
                    }
                    self.pending_quit = false;
                    if let Some(ws_path) = self.pending_workspace.take() {
                        self.do_load_workspace(ws_path, cx);
                    } else {
                        cx.quit();
                    }
                } else {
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
            return;
        }
        if saved {
            self.pending_close = None;
            self.close_tab(index, window, cx);
            if !self.pending_close_queue.is_empty() {
                self.pending_close_queue.remove(0);
                self.continue_close_tabs(window, cx);
            } else {
                cx.notify();
            }
        } else if !self.pending_close_queue.is_empty() {
            // Save was cancelled: keep the confirmation open so the user
            // can still choose Don't Save or Cancel.
            cx.notify();
        }
    }

    // ---- action handlers -------------------------------------------------

    pub(super) fn on_new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_dialog_open() {
            return;
        }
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
        if self.modal_dialog_open() {
            return;
        }
        let current_path = self
            .tabs
            .get(self.active_index())
            .and_then(|tab| tab.view.read(cx).state.path().map(|p| p.to_path_buf()));
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = self.config.dialog_start_dir(current_path.as_deref()) {
            dialog = dialog.set_directory(dir);
        }
        let task = super::file_dialogs::pick_file(cx, dialog);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = task.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.config.remember_dialog_dir(&path);
                this.open_path(path, cx);
                this.focus_active(window, cx);
                cx.notify();
            });
        })
        .detach();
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
        if self.modal_dialog_open() {
            return;
        }
        self.save_active(false, cx);
    }

    pub(super) fn on_save_file_as(
        &mut self,
        _: &SaveFileAs,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_dialog_open() {
            return;
        }
        self.save_active(true, cx);
    }

    pub(super) fn on_open_workspace(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let dialog = rfd::FileDialog::new()
            .add_filter(self.loc.get("workspace.dialog_filter"), &["npp-work"]);
        let task = super::file_dialogs::pick_file(cx, dialog);
        cx.spawn(async move |this, cx| {
            let Some(path) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.load_workspace(path, cx);
                cx.notify();
            });
        })
        .detach();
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
                npp_core::logging::error(
                    "workspace",
                    format!(
                        "failed to load {}: {e}",
                        npp_core::logging::redact_path(&path)
                    ),
                );
                self.status_message = Some(loc_format(
                    self.loc.get("status.workspace_load_failed"),
                    &[&e.to_string()],
                ));
                return;
            }
        };
        self.discard_all_backups(cx);
        self.tabs.clear();
        let restored = self.restore_saved_tabs(&ws.tabs, cx);
        // Add at least one untitled tab if none loaded.
        if restored == 0 || self.tabs.is_empty() {
            self.new_tab(cx);
        }
        let last = self.tabs.len().max(1) - 1;
        self.active = ws.active.min(last);
        self.secondary = ws.secondary.min(last);
        self.split_open = ws.split_open;
        self.save_session(cx);
        npp_core::logging::info(
            "workspace",
            format!("loaded {}", npp_core::logging::redact_path(&path)),
        );
        self.status_message = Some(loc_format(
            self.loc.get("status.workspace_loaded"),
            &[&path.display().to_string()],
        ));
        cx.notify();
    }

    pub(super) fn save_workspace(&mut self, cx: &mut Context<Self>) {
        // Build session from current app state
        let session = self.current_session(cx);
        let suggested_name = sanitize_suggested_file_name(
            &self
                .tabs
                .get(self.active_index())
                .and_then(|t| {
                    t.view
                        .read(cx)
                        .state
                        .file_name()
                        .or_else(|| t.custom_title.clone())
                })
                .unwrap_or_else(|| "untitled".to_string()),
        );
        let dialog = rfd::FileDialog::new()
            .set_file_name(format!("{}.npp-work", suggested_name))
            .add_filter(self.loc.get("workspace.dialog_filter"), &["npp-work"]);
        let task = super::file_dialogs::save_file(cx, dialog);
        cx.spawn(async move |this, cx| {
            let Some(path) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.finish_save_workspace(path, &session, &suggested_name, cx);
            });
        })
        .detach();
    }

    fn finish_save_workspace(
        &mut self,
        path: PathBuf,
        session: &npp_core::Session,
        suggested_name: &str,
        cx: &mut Context<Self>,
    ) {
        let ws = npp_core::workspace::Workspace::from_session(session, suggested_name);
        if let Err(e) = ws.save_to(&path) {
            npp_core::logging::error(
                "workspace",
                format!(
                    "failed to save {}: {e}",
                    npp_core::logging::redact_path(&path)
                ),
            );
            self.status_message = Some(loc_format(
                self.loc.get("status.workspace_save_failed"),
                &[&e.to_string()],
            ));
        } else {
            npp_core::logging::info(
                "workspace",
                format!("saved {}", npp_core::logging::redact_path(&path)),
            );
            self.status_message = Some(loc_format(
                self.loc.get("status.workspace_saved"),
                &[&path.display().to_string()],
            ));
        }
        cx.notify();
    }

    pub(super) fn on_print(&mut self, _: &Print, _window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_dialog_open() {
            return;
        }
        self.print_settings_draft = self.config.print_settings.clone();
        let draft = self.print_settings_draft.clone();
        for (input, value) in [
            (&self.print_header_left_input, draft.header_left.clone()),
            (&self.print_header_middle_input, draft.header_middle.clone()),
            (&self.print_header_right_input, draft.header_right.clone()),
            (
                &self.print_header_font_input,
                draft.header_font_name.clone(),
            ),
            (
                &self.print_footer_font_input,
                draft.footer_font_name.clone(),
            ),
            (&self.print_footer_left_input, draft.footer_left.clone()),
            (&self.print_footer_middle_input, draft.footer_middle.clone()),
            (&self.print_footer_right_input, draft.footer_right.clone()),
            (&self.print_page_from_input, String::new()),
            (&self.print_page_to_input, String::new()),
        ] {
            input.update(cx, |input, cx| input.set_value(value, cx));
        }
        self.print_settings_open = true;
        cx.notify();
    }

    pub(super) fn on_close_tab(
        &mut self,
        _: &CloseTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_dialog_open() {
            return;
        }
        let active = self.active_index();
        self.request_close_tab(active, window, cx);
    }

    pub(super) fn on_next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_dialog_open() {
            return;
        }
        if self.tabs.len() > 1 {
            let next = (self.active_index() + 1) % self.tabs.len();
            self.set_focused_index(next);
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    pub(super) fn on_prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_dialog_open() {
            return;
        }
        if self.tabs.len() > 1 {
            let prev = (self.active_index() + self.tabs.len() - 1) % self.tabs.len();
            self.set_focused_index(prev);
            self.focus_active(window, cx);
            cx.notify();
        }
    }
}

fn compose_print_preview_text(page_one: &str, page_label: &str) -> String {
    if page_label.is_empty() {
        page_one.to_string()
    } else {
        format!("{page_one}\n\n{page_label}")
    }
}

#[cfg(test)]
mod preview_tests {
    use super::compose_print_preview_text;

    #[test]
    fn print_preview_keeps_page_body_with_localized_label() {
        let text =
            compose_print_preview_text("first line\nsecond line", "-- page 1/2 (4 lines total) --");
        assert!(text.starts_with("first line\nsecond line\n\n"));
        assert!(text.ends_with("-- page 1/2 (4 lines total) --"));
        assert_eq!(compose_print_preview_text("body", ""), "body");
    }
}
