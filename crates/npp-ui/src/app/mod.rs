//! Root application view: menu bar, tab bar, editor and status bar.

use std::path::PathBuf;

use gpui::{
    App, AppContext, Bounds, ClickEvent, Context, ExternalPaths, FocusHandle, Focusable,
    MouseButton, MouseDownEvent, MouseMoveEvent, QuitMode, Render, Subscription, Window,
    WindowAppearance, WindowBounds, WindowOptions, div, prelude::*, px, relative, rgb, rgba, size,
    uniform_list,
};
use gpui_platform::application;
use npp_core::config::ThemeMode;
use npp_core::{Config, Direction, Encoding, Eol, Language, LanguageTable, SearchOptions};
use npp_editor::EditorState;

use crate::editor_view::{self, EditorView};
pub mod actions;
mod char_panel;
mod find_panels;
mod keys_dialog;
mod macro_dialogs;
mod menu_ui;
mod modal_dialogs;
mod print_dialog;
mod remote_panel;
mod settings_actions;
mod settings_dialog;
mod style_dialog;
mod tool_dialogs;
pub use actions::*;

use crate::fonts;
use crate::helpers::*;
use crate::text_input::{self, TextInput};
use crate::theme;

/// IPC queue: file paths received from secondary instances.
/// Global clipboard history (max 30 entries).
pub(crate) static CLIP_HISTORY: std::sync::Mutex<std::collections::VecDeque<String>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

static IPC_QUEUE: std::sync::LazyLock<std::sync::Mutex<Vec<std::path::PathBuf>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(Vec::new()));

pub struct Tab {
    pub view: gpui::Entity<EditorView>,
    pub untitled_id: usize,
    /// Pinned tabs cannot be closed accidentally.
    pub pinned: bool,
    /// Index into `TAB_COLORS` for the tab's accent colour.
    pub color: Option<u8>,
}

/// Which status bar dropdown is open.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusMenu {
    Eol,
    Encoding,
    Language,
}

/// Which editor pane has focus when the view is split.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pane {
    Primary,
    Secondary,
}

/// Payload carried while dragging a tab.
#[derive(Clone)]
struct TabDrag {
    index: usize,
    title: String,
}

/// The floating preview shown while dragging a tab.
struct TabDragPreview {
    title: String,
}

impl Render for TabDragPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.0))
            .py(px(3.0))
            .rounded_md()
            .bg(rgb(theme::surface()))
            .border_1()
            .border_color(rgb(theme::accent()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .child(self.title.clone())
    }
}

/// Accent colours cycled by the "Tab Color" command.
const TAB_COLORS: &[u32] = &[0x2F6FDE, 0x2FA84F, 0xE0A020, 0xD04040, 0x8040C0, 0x20A0A0];

/// Top-level menu labels (order matters; index == menu id).
const MENU_KEYS: [&str; 13] = [
    "menu.file",
    "menu.edit",
    "menu.search",
    "menu.view",
    "menu.encoding",
    "menu.language",
    "menu.settings",
    "menu.tools",
    "menu.macro",
    "menu.run",
    "menu.plugins",
    "menu.window",
    "menu.help",
];

/// Nested picker inside the settings dialog.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsPicker {
    None,
    Encoding,
    Language,
    Font,
}

pub struct NotepadApp {
    tabs: Vec<Tab>,
    active: usize,
    /// Active tab of the secondary pane (used when the view is split).
    secondary: usize,
    split_open: bool,
    focused_pane: Pane,
    next_untitled: usize,
    subscriptions: Vec<Subscription>,
    focus_handle: FocusHandle,
    status_message: Option<String>,
    /// File reported as modified by another program since the last save.
    external_change: Option<PathBuf>,
    /// Tab index waiting for the "save changes?" confirmation.
    pending_close: Option<usize>,
    /// When true, Quit will proceed after pending_close resolves.
    pending_quit: bool,
    /// When set, a workspace load waits for pending_close to resolve.
    pending_workspace: Option<PathBuf>,
    // ---- search / replace / go-to-line state ----------------------------
    find_input: gpui::Entity<TextInput>,
    replace_input: gpui::Entity<TextInput>,
    goto_input: gpui::Entity<TextInput>,
    find_open: bool,
    replace_mode: bool,
    goto_open: bool,
    match_case: bool,
    whole_word: bool,
    regex: bool,
    wrap_around: bool,
    in_selection: bool,
    /// Fold kana/width/case in literal searches.
    fold_kana: bool,
    backward: bool,
    /// Caret position the incremental search anchors at.
    incr_anchor: Option<usize>,
    /// Last find-field value seen (to detect real edits).
    last_find_query: String,
    /// Original selection captured when an "In selection" search starts.
    search_scope: Option<(usize, usize)>,
    /// Whether the "In selection" scope has been captured for this search.
    search_scope_ready: bool,
    // ---- settings / status bar menus ------------------------------------
    config: Config,
    status_menu: Option<StatusMenu>,
    settings_open: bool,
    settings_draft: Config,
    settings_font_input: gpui::Entity<TextInput>,
    settings_dir_input: gpui::Entity<TextInput>,
    settings_picker: SettingsPicker,
    /// Whether the function-list side panel is shown.
    outline_open: bool,
    /// Whether the document map (minimap) is shown.
    document_map_open: bool,
    /// Cached document-map bucket widths keyed by (version, line count).
    #[allow(clippy::type_complexity)]
    map_cache: Option<(u64, usize, Vec<(usize, String)>)>,
    /// Cached outline keyed by (document version, language).
    outline_cache: Option<(u64, npp_core::Language, Vec<npp_core::OutlineEntry>)>,
    /// Index of the open top-level menu, if any.
    menu_open: Option<usize>,
    /// UI string table.
    loc: npp_core::Localization,
    /// Registered plugins.
    plugins: npp_plugin::PluginRegistry,
    dynamic_plugins: npp_plugin::dynamic::DynamicPlugins,
    /// Crash-recovery backup manager.
    backups: npp_core::BackupManager,
    file_watcher: npp_core::filewatch::FileWatcher,
    /// Last time the file watcher was polled (throttles metadata syscalls).
    last_watch_check: std::time::Instant,
    // ---- column editor ---------------------------------------------------
    column_open: bool,
    column_text_input: gpui::Entity<TextInput>,
    column_number: bool,
    column_start: i64,
    column_increment: i64,
    // ---- compare ---------------------------------------------------------
    compare_open: bool,
    compare_title: String,
    compare_result: Vec<npp_core::DiffLine>,
    // ---- named macros ----------------------------------------------------
    macros: Vec<crate::macros::NamedMacro>,
    macro_name_open: bool,
    macro_name_input: gpui::Entity<TextInput>,
    /// Navigation history (cursor positions) for Alt+Left/Right.
    nav_history: Vec<(usize, usize)>,
    nav_history_index: usize,
    macro_manage_open: bool,
    // ---- run dialog --------------------------------------------------------
    run_open: bool,
    run_command: gpui::Entity<TextInput>,
    // ---- user defined languages -----------------------------------------
    udl_table: npp_core::udl::UdlTable,
    /// Whether the UDL manager dialog is open.
    udl_manager_open: bool,
    /// UDL editor form inputs.
    udl_name_input: gpui::Entity<TextInput>,
    udl_ext_input: gpui::Entity<TextInput>,
    udl_keywords_input: gpui::Entity<TextInput>,
    /// Status message inside the UDL dialog.
    udl_status: String,
    /// Whether the document statistics dialog is open.
    stats_open: bool,
    /// Whether the UI-language picker is open.
    ui_lang_open: bool,
    /// Print settings dialog.
    print_settings_open: bool,
    print_settings_draft: npp_core::pdf::PrintSettings,
    /// Open find/replace history dropdown.
    clipboard_history: Vec<String>,
    char_panel_open: bool,
    remote_open: bool,
    /// Active FTP session and its directory listing.
    remote_session: Option<npp_core::remote::FtpSession>,
    remote_files: Vec<npp_core::remote::RemoteFile>,
    remote_status: String,
    /// Quick-connect form inputs.
    remote_host_input: gpui::Entity<TextInput>,
    remote_user_input: gpui::Entity<TextInput>,
    remote_pass_input: gpui::Entity<TextInput>,
    remote_name_input: gpui::Entity<TextInput>,
    history_menu: Option<HistoryKind>,
    /// Distraction-free mode: hide the chrome and show only the editor.
    zen_mode: bool,
    // ---- find in files ---------------------------------------------------
    fif_open: bool,
    fif_pattern_input: gpui::Entity<TextInput>,
    fif_dir_input: gpui::Entity<TextInput>,
    fif_results: Vec<npp_core::FileMatch>,
    fif_status: String,
    /// Whether a Find in Files search is running in the background.
    fif_running: bool,
    /// Search match count from the last Count action.
    match_count: Option<usize>,
    // ---- folder tree -----------------------------------------------------
    // ---- style configurator ---------------------------------------------
    style_overrides: npp_core::UserStyles,
    style_dialog_open: bool,
    style_selected: Option<usize>,
    style_color_input: gpui::Entity<TextInput>,
    style_bold: bool,
    style_italic: bool,
    folder_root: Option<PathBuf>,
    folder_expanded: std::collections::BTreeSet<PathBuf>,
    folder_open: bool,
    /// Whether the key-binding editor is open.
    keys_open: bool,
    /// Selected row in the key-binding editor.
    keys_selected: Option<usize>,
    keys_input: gpui::Entity<TextInput>,
    // ---- print -----------------------------------------------------------
    print_preview_open: bool,
    print_preview_text: String,
    /// Whether the About dialog is open.
    about_open: bool,
}

#[allow(dead_code)]
impl NotepadApp {
    pub fn new(cx: &mut Context<Self>, files: Vec<PathBuf>) -> Self {
        let config = Config::load();
        theme::apply(config.theme, system_is_dark(cx));
        let loc = load_localization(&config);
        let mut app = Self {
            tabs: Vec::new(),
            active: 0,
            secondary: 0,
            split_open: false,
            focused_pane: Pane::Primary,
            next_untitled: 1,
            subscriptions: Vec::new(),
            focus_handle: cx.focus_handle(),
            status_message: None,
            external_change: None,
            pending_close: None,
            pending_quit: false,
            pending_workspace: None,
            find_input: cx.new(|cx| TextInput::new("Find what", cx)),
            replace_input: cx.new(|cx| TextInput::new("Replace with", cx)),
            goto_input: cx.new(|cx| TextInput::new("Line number", cx)),
            find_open: false,
            replace_mode: false,
            goto_open: false,
            match_case: false,
            whole_word: false,
            regex: false,
            wrap_around: true,
            in_selection: false,
            fold_kana: false,
            backward: false,
            incr_anchor: None,
            last_find_query: String::new(),
            search_scope: None,
            search_scope_ready: false,
            config,
            status_menu: None,
            settings_open: false,
            settings_draft: Config::default(),
            settings_font_input: cx.new(|cx| TextInput::new("Font family", cx)),
            settings_dir_input: cx.new(|cx| TextInput::new("Default directory", cx)),
            settings_picker: SettingsPicker::None,
            outline_open: false,
            document_map_open: false,
            map_cache: None,
            outline_cache: None,
            menu_open: None,
            loc,
            plugins: npp_plugin::registry_with_builtins(),
            dynamic_plugins: npp_plugin::dynamic::DynamicPlugins::load_dir(
                &Config::config_dir().join("plugins"),
            ),
            backups: npp_core::BackupManager::new_default(),
            file_watcher: npp_core::filewatch::FileWatcher::new(),
            last_watch_check: std::time::Instant::now(),
            column_open: false,
            column_text_input: cx.new(|cx| TextInput::new("Text to insert", cx)),
            column_number: false,
            column_start: 1,
            column_increment: 1,
            compare_open: false,
            compare_title: String::new(),
            compare_result: Vec::new(),
            macros: crate::macros::load(),
            macro_name_open: false,
            macro_name_input: cx.new(|cx| TextInput::new("Macro name", cx)),
            nav_history: Vec::new(),
            nav_history_index: 0,
            macro_manage_open: false,
            run_open: false,
            run_command: cx.new(|cx| TextInput::new("Run command", cx)),
            udl_table: npp_core::udl::UdlTable::load(),
            udl_manager_open: false,
            udl_name_input: cx.new(|cx| TextInput::new("My Language", cx)),
            udl_ext_input: cx.new(|cx| TextInput::new("ext1 ext2", cx)),
            udl_keywords_input: cx.new(|cx| TextInput::new("keyword words", cx)),
            udl_status: String::new(),
            stats_open: false,
            ui_lang_open: false,
            print_settings_open: false,
            print_settings_draft: npp_core::pdf::PrintSettings::default(),
            clipboard_history: Vec::new(),
            char_panel_open: false,
            remote_open: false,
            remote_session: None,
            remote_files: Vec::new(),
            remote_status: String::new(),
            remote_host_input: cx.new(|cx| TextInput::new("host", cx)),
            remote_user_input: cx.new(|cx| TextInput::new("user", cx)),
            remote_pass_input: cx.new(|cx| TextInput::new("password", cx)),
            remote_name_input: cx.new(|cx| TextInput::new("name", cx)),
            history_menu: None,
            zen_mode: false,
            fif_open: false,
            fif_pattern_input: cx.new(|cx| TextInput::new("Find what", cx)),
            fif_dir_input: cx.new(|cx| TextInput::new("Folder", cx)),
            fif_results: Vec::new(),
            fif_status: String::new(),
            fif_running: false,
            match_count: None,
            style_overrides: npp_core::load_user_styles(),
            style_dialog_open: false,
            style_selected: None,
            style_color_input: cx.new(|cx| TextInput::new("RRGGBB", cx)),
            style_bold: false,
            style_italic: false,
            folder_root: None,
            folder_expanded: std::collections::BTreeSet::new(),
            folder_open: false,
            keys_open: false,
            keys_selected: None,
            keys_input: cx.new(|cx| TextInput::new("ctrl-shift-x", cx)),
            print_preview_open: false,
            print_preview_text: String::new(),
            about_open: false,
        };
        if files.is_empty() {
            if app.config.remember_last_session && app.restore_session(cx) {
                // Restored the previous session.
            } else {
                app.new_tab(cx);
            }
            if app.config.auto_save {
                let recovered = app.recover_backups(cx);
                if recovered > 0 {
                    // Drop the empty placeholder tab we started with.
                    if app.tabs.len() > 1 {
                        let first_empty = {
                            let v = app.tabs[0].view.read(cx);
                            v.state.path().is_none()
                                && v.state.text().is_empty()
                                && !v.state.is_dirty()
                        };
                        if first_empty {
                            app.tabs.remove(0);
                            app.active = app.active.saturating_sub(1);
                            app.secondary = app.secondary.saturating_sub(1);
                        }
                    }
                    app.status_message = Some(format!("Recovered {recovered} unsaved file(s)"));
                    app.save_session(cx);
                }
            }
        } else {
            for path in files {
                app.open_path(path, cx);
            }
            if app.tabs.is_empty() {
                app.new_tab(cx);
            }
        }
        app.start_autosave(cx);
        let find_input = app.find_input.clone();
        app.subscriptions
            .push(cx.observe(&find_input, |this, _input, cx| {
                this.on_find_input_changed(cx);
            }));
        app
    }

    /// Start the periodic auto-save task.
    fn start_autosave(&mut self, cx: &mut Context<Self>) {
        if !self.config.auto_save {
            return;
        }
        let interval = self.config.auto_save_interval_secs.max(5);
        cx.spawn(async move |this, cx| {
            loop {
                smol::Timer::after(std::time::Duration::from_secs(interval)).await;
                let ok = this.update(cx, |this, cx| this.write_backups(cx)).is_ok();
                if !ok {
                    break;
                }
            }
        })
        .detach();
    }

    /// Backup key for a tab: its path, or `untitled-<n>`.
    fn backup_key(&self, tab: &Tab, cx: &Context<Self>) -> String {
        let view = tab.view.read(cx);
        match view.state.path() {
            Some(path) => path.to_string_lossy().to_string(),
            None => format!("untitled-{}", tab.untitled_id),
        }
    }

    /// Write backups for dirty tabs and remove them for clean tabs.
    fn write_backups(&mut self, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            let key = self.backup_key(tab, cx);
            let view = tab.view.clone();
            let (dirty, text) = {
                let v = view.read(cx);
                (v.state.is_dirty(), v.state.text())
            };
            if dirty {
                let _ = self.backups.write(&key, &text);
            } else {
                let _ = self.backups.remove(&key);
            }
        }
    }

    /// Restore backups left over from a crash. Returns how many were recovered.
    fn recover_backups(&mut self, cx: &mut Context<Self>) -> usize {
        let entries = self.backups.list().unwrap_or_default();
        let mut recovered = 0;
        for entry in entries {
            let Some(text) = self.backups.read(&entry.key).ok().flatten() else {
                continue;
            };
            let path = PathBuf::from(&entry.key);
            // A file backup: replace the text of an already-open tab with the
            // same path, otherwise open a new untitled tab with the text.
            let existing = self
                .tabs
                .iter()
                .position(|tab| tab.view.read(cx).state.path() == Some(path.as_path()));
            if let Some(index) = existing {
                let view = self.tabs[index].view.clone();
                view.update(cx, |v, _cx| {
                    let len = v.state.char_len();
                    v.state.replace_chars(0, len, &text);
                });
            } else {
                let tab_width = self.config.tab_width;
                let use_spaces = self.config.use_spaces;
                let auto_indent = self.config.auto_indent;
                let view = cx.new(move |cx| {
                    let mut state = EditorState::new();
                    state.set_tab_width(tab_width);
                    state.set_use_spaces(use_spaces);
                    state.set_auto_indent(auto_indent);
                    // If the backup key is an absolute file path, restore
                    // the association so the tab shows the original name and
                    // file-watching works.
                    if path.is_absolute() {
                        state.set_path(path);
                    }
                    let len = state.char_len();
                    state.replace_chars(0, len, &text);
                    EditorView::new(state, cx)
                });
                let untitled_id = self.next_untitled;
                self.next_untitled += 1;
                self.push_tab(view, untitled_id, cx);
            }
            // Remove only the entry that was successfully recovered, so that
            // failed-backup entries are not silently deleted.
            let _ = self.backups.remove(&entry.key);
            recovered += 1;
        }
        recovered
    }

    fn push_tab(
        &mut self,
        view: gpui::Entity<EditorView>,
        untitled_id: usize,
        cx: &mut Context<Self>,
    ) {
        let subscription = cx.observe(&view, |_this, _view, cx| cx.notify());
        self.subscriptions.push(subscription);
        let word_wrap = self.config.word_wrap;
        // Watch the file for external changes.
        if let Some(path) = view.read(cx).state.path() {
            self.file_watcher.watch(path);
        }
        view.update(cx, |v, cx| v.set_word_wrap(word_wrap, cx));
        let font_name = self.config.font_name.clone();
        let font_size = self.config.font_size;
        view.update(cx, |v, cx| v.set_font(&font_name, font_size, cx));
        let highlight_active_line = self.config.highlight_active_line;
        let auto_completion = self.config.auto_completion;
        let backspace_unindent = self.config.backspace_unindent;
        let spell_check = self.config.spell_check;
        view.update(cx, |v, cx| {
            v.set_highlight_active_line(highlight_active_line, cx);
            v.set_auto_completion(auto_completion, cx);
            v.set_spell_check(spell_check, cx);
            v.set_show_whitespace(self.config.show_whitespace, self.config.show_eol, cx);
            v.set_auto_close(self.config.auto_close_brackets);
            v.set_scroll_beyond_last_line(self.config.scroll_beyond_last_line);
            v.set_edge_column(self.config.edge_column, cx);
            v.state.set_backspace_unindent(backspace_unindent);
        });
        let udl = self.udl_for_view(&view, cx);
        view.update(cx, |v, cx| v.set_udl(udl, cx));
        let overrides = self.style_overrides.clone();
        view.update(cx, |v, cx| v.set_style_overrides(overrides, cx));
        self.tabs.push(Tab {
            view,
            untitled_id,
            pinned: false,
            color: None,
        });
        self.active = self.tabs.len() - 1;
    }

    /// The UDL matching a view's file extension, if any.
    fn udl_for_view(
        &self,
        view: &gpui::Entity<EditorView>,
        cx: &Context<Self>,
    ) -> Option<npp_core::udl::UdlDef> {
        let ext = view
            .read(cx)
            .state
            .path()
            .and_then(|p| p.extension().map(|e| e.to_string_lossy().to_string()))?;
        self.udl_table.by_extension(&ext).cloned()
    }

    /// Re-evaluate the UDL for a tab (e.g. after Save As).
    fn refresh_udl(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(view) = self.tabs.get(index).map(|t| t.view.clone()) else {
            return;
        };
        let udl = self.udl_for_view(&view, cx);
        view.update(cx, |v, cx| v.set_udl(udl, cx));
    }

    fn new_tab(&mut self, cx: &mut Context<Self>) {
        let tab_width = self.config.tab_width;
        let use_spaces = self.config.use_spaces;
        let auto_indent = self.config.auto_indent;
        let view = cx.new(move |cx| {
            let mut state = EditorState::new();
            state.set_tab_width(tab_width);
            state.set_use_spaces(use_spaces);
            state.set_auto_indent(auto_indent);
            EditorView::new(state, cx)
        });
        let untitled_id = self.next_untitled;
        self.next_untitled += 1;
        self.push_tab(view, untitled_id, cx);
        self.save_session(cx);
    }

    fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.open_path_inner(path.clone(), cx) {
            self.config.push_recent(&path);
            let _ = self.config.save();
        }
        self.save_session(cx);
    }

    /// Open `path` without touching the recent-files list (used by session
    /// restore). Returns whether it opened.
    fn open_path_inner(&mut self, path: PathBuf, cx: &mut Context<Self>) -> bool {
        match EditorState::load(&path) {
            Ok(mut state) => {
                state.set_tab_width(self.config.tab_width);
                state.set_use_spaces(self.config.use_spaces);
                state.set_auto_indent(self.config.auto_indent);
                // The file's own Emacs/Vim variables override the defaults.
                state.apply_file_variables();
                let wrap = state.file_variables().word_wrap;
                let view = cx.new(|cx| EditorView::new(state, cx));
                self.push_tab(view.clone(), 0, cx);
                if let Some(wrap) = wrap {
                    view.update(cx, |v, cx| v.set_word_wrap(wrap, cx));
                }
                self.status_message = Some(format!("Opened {}", path.display()));
                true
            }
            Err(err) => {
                self.status_message = Some(format!("Failed to open {}: {err}", path.display()));
                false
            }
        }
    }

    /// Restore the previous session (tabs, cursors, split state).
    fn restore_session(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(session) = npp_core::Session::load() else {
            return false;
        };
        if session.is_empty() {
            return false;
        }
        for saved in &session.tabs {
            if let Some(path) = &saved.path {
                self.open_path_inner(PathBuf::from(path), cx);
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
                self.push_tab(view, untitled_id, cx);
            }
            // Restore the cursor.
            if let Some(tab) = self.tabs.last() {
                let view = tab.view.clone();
                let line = saved.cursor_line;
                let col = saved.cursor_col;
                view.update(cx, |v, _cx| {
                    if let Some((start, end)) = v.state.line_char_range(line) {
                        let idx = (start + col).min(end);
                        v.state.set_cursor(idx, false);
                    }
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
    fn save_session(&self, cx: &Context<Self>) {
        if !self.config.remember_last_session {
            return;
        }
        let session = self.current_session(cx);
        let _ = session.save();
    }

    /// Build a session from the current tabs (shared by save_session and save_workspace).
    fn current_session(&self, cx: &Context<Self>) -> npp_core::Session {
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
                    path: Some(path.to_string_lossy().to_string()),
                    text: None,
                    cursor_line: line,
                    cursor_col: col,
                },
                None => npp_core::SessionTab {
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
    fn active_index(&self) -> usize {
        if self.split_open && self.focused_pane == Pane::Secondary {
            self.secondary
        } else {
            self.active
        }
    }

    fn activate_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.set_focused_index(index);
        self.focus_active(window, cx);
        self.save_session(cx);
        cx.notify();
    }

    /// Set the active tab of the focused pane.
    fn set_focused_index(&mut self, index: usize) {
        match self.focused_pane {
            Pane::Secondary if self.split_open => self.secondary = index,
            _ => self.active = index,
        }
    }

    /// Move the tab at `from` to position `to` (drag reorder).
    fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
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

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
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

    fn toggle_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active_index();
        if let Some(tab) = self.tabs.get(index) {
            let handle = tab.view.focus_handle(cx);
            window.focus(&handle, cx);
        }
    }

    /// Save tab `index`. Returns `true` when the file was written.
    fn save_tab(&mut self, index: usize, force_dialog: bool, cx: &mut Context<Self>) -> bool {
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
                    self.status_message = Some(format!(
                        "Saved {} as UTF-8 (selected code page cannot represent the text)",
                        target.display()
                    ));
                } else {
                    self.status_message = Some(format!("Saved {}", target.display()));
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
                self.status_message = Some(format!("Save failed: {err}"));
                cx.notify();
                false
            }
        }
    }

    fn save_active(&mut self, force_dialog: bool, cx: &mut Context<Self>) {
        let active = self.active_index();
        self.save_tab(active, force_dialog, cx);
    }

    /// Print the active document by rendering it to a PDF and opening it.
    fn print_active(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        self.print_active_inner(view, npp_core::pdf::PrintSettings::default(), cx);
    }

    fn print_active_with_settings(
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

    fn print_active_inner(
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
    fn preview_print(&mut self, cx: &mut Context<Self>) {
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

    /// Pin/unpin the active tab.
    fn navigate_back(&mut self, cx: &mut Context<Self>) {
        if self.nav_history_index > 0 {
            self.nav_history_index -= 1;
            let (line, col) = self.nav_history[self.nav_history_index];
            self.go_to_line_col(line, col, cx);
        }
        cx.notify();
    }

    fn navigate_forward(&mut self, cx: &mut Context<Self>) {
        if self.nav_history_index + 1 < self.nav_history.len() {
            self.nav_history_index += 1;
            let (line, col) = self.nav_history[self.nav_history_index];
            self.go_to_line_col(line, col, cx);
        }
        cx.notify();
    }

    /// Record a navigation point when the cursor moves.
    fn record_nav(&mut self, cx: &Context<Self>) {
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
    fn go_to_line_col(&mut self, line: usize, col: usize, cx: &mut Context<Self>) {
        if let Some(view) = self.tabs.get(self.active_index()).map(|t| t.view.clone()) {
            view.update(cx, |v, cx| {
                let char_idx = v.state.line_char_range(line).map(|(s, _)| s).unwrap_or(0);
                v.state.set_cursor(char_idx + col, false);
                cx.notify();
            });
        }
    }

    fn toggle_tab_pin(&mut self, cx: &mut Context<Self>) {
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
    fn cycle_tab_color(&mut self, cx: &mut Context<Self>) {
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
    fn request_close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if tab.pinned {
            self.status_message = Some("Tab is pinned (unpin to close)".to_string());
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
    fn request_quit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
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

    fn confirm_save_and_close(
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
                cx.notify();
            }
        }
    }

    // ---- action handlers -------------------------------------------------

    fn on_new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        self.new_tab(cx);
        self.focus_active(window, cx);
        cx.notify();
    }

    fn on_open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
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

    fn on_save_file(&mut self, _: &SaveFile, _window: &mut Window, cx: &mut Context<Self>) {
        self.save_active(false, cx);
    }

    fn on_save_file_as(&mut self, _: &SaveFileAs, _window: &mut Window, cx: &mut Context<Self>) {
        self.save_active(true, cx);
    }

    fn on_open_workspace(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let path = rfd::FileDialog::new()
            .add_filter("Notepad++ Workspace", &["npp-work"])
            .pick_file();
        if let Some(path) = path {
            self.load_workspace(path, cx);
        }
        cx.notify();
    }

    fn on_save_workspace(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.save_workspace(cx);
    }

    fn load_workspace(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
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
    fn do_load_workspace(&mut self, path: PathBuf, cx: &mut Context<Self>) {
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
                self.open_path(std::path::PathBuf::from(p), cx);
            }
        }
        // Add at least one untitled tab if none loaded.
        if self.tabs.is_empty() {
            let view = cx
                .new(|cx| crate::editor_view::EditorView::new(npp_editor::EditorState::new(), cx));
            self.push_tab(view, self.next_untitled, cx);
            self.next_untitled += 1;
        }
        self.active = ws.active.min(self.tabs.len().max(1) - 1);
        self.secondary = self.secondary.min(self.tabs.len().max(1) - 1);
        self.save_session(cx);
        self.status_message = Some(format!("Loaded workspace: {}", path.display()));
        cx.notify();
    }

    fn save_workspace(&mut self, cx: &mut Context<Self>) {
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

    fn on_print(&mut self, _: &Print, _window: &mut Window, cx: &mut Context<Self>) {
        self.print_settings_draft = npp_core::pdf::PrintSettings::default();
        self.print_settings_open = true;
        cx.notify();
    }

    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_index();
        self.request_close_tab(active, window, cx);
    }

    fn on_next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() > 1 {
            let next = (self.active_index() + 1) % self.tabs.len();
            self.set_focused_index(next);
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    fn on_prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() > 1 {
            let prev = (self.active_index() + self.tabs.len() - 1) % self.tabs.len();
            self.set_focused_index(prev);
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    // ---- search / replace / go-to-line -----------------------------------

    fn current_options(&self, direction: Direction) -> SearchOptions {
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

    fn pattern(&self, cx: &Context<Self>) -> String {
        self.find_input.read(cx).value().to_string()
    }

    fn replacement(&self, cx: &Context<Self>) -> String {
        self.replace_input.read(cx).value().to_string()
    }

    fn focus_find_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.find_input.focus_handle(cx), cx);
    }

    /// Capture the current selection as the search scope when "In selection"
    /// is enabled and no scope has been established yet.
    fn ensure_search_scope(
        &mut self,
        opts: &SearchOptions,
        view: &gpui::Entity<EditorView>,
        cx: &mut Context<Self>,
    ) {
        if opts.search_in_selection {
            if !self.search_scope_ready {
                let (start, end) = view.read(cx).state.selection();
                self.search_scope = if start != end {
                    Some((start, end))
                } else {
                    None
                };
                self.search_scope_ready = true;
            }
        } else {
            self.search_scope = None;
            self.search_scope_ready = false;
        }
    }

    fn active_scope(&self, opts: &SearchOptions) -> Option<(usize, usize)> {
        if opts.search_in_selection {
            self.search_scope
        } else {
            None
        }
    }

    fn do_find(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.incr_anchor = None;
        self.match_count = None;
        let pattern = self.pattern(cx);
        if !pattern.is_empty() {
            self.config.push_find_history(&pattern);
            let _ = self.config.save();
        }
        if pattern.is_empty() {
            self.find_open = true;
            self.status_message = Some("Find: enter a search pattern".to_string());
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
                self.status_message = Some(format!("Find failed: {err}"));
                view.update(cx, |v, cx| v.set_search_highlights(Vec::new(), None, cx));
                cx.notify();
                return;
            }
        };
        if matches.is_empty() {
            self.status_message = Some(format!("No matches found for \"{pattern}\""));
            view.update(cx, |v, cx| v.set_search_highlights(Vec::new(), None, cx));
            cx.notify();
            return;
        }
        let index = if forward {
            matches
                .iter()
                .position(|&(start, _)| start >= sel_end)
                .unwrap_or(0)
        } else {
            matches
                .iter()
                .rposition(|&(_, end)| end <= sel_start)
                .unwrap_or(matches.len() - 1)
        };
        let (match_start, match_end) = matches[index];
        let total = matches.len();
        view.update(cx, |v, cx| {
            v.state.set_selection(match_start, match_end);
            v.set_search_highlights(matches, Some(index), cx);
            v.reveal_cursor(cx);
        });
        self.status_message = Some(format!(
            "Match {} of {} for \"{pattern}\"",
            index + 1,
            total
        ));
        cx.notify();
    }

    /// React to edits in the find field (incremental search).
    fn on_find_input_changed(&mut self, cx: &mut Context<Self>) {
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
    fn incremental_find(&mut self, cx: &mut Context<Self>) {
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
                self.status_message = Some(format!("Find failed: {err}"));
                view.update(cx, |v, cx| v.set_search_highlights(Vec::new(), None, cx));
                cx.notify();
                return;
            }
        };
        if matches.is_empty() {
            self.status_message = Some(format!("No matches found for \"{pattern}\""));
            view.update(cx, |v, cx| v.set_search_highlights(Vec::new(), None, cx));
            cx.notify();
            return;
        }
        let index = matches
            .iter()
            .position(|&(start, _)| start >= anchor)
            .unwrap_or(0);
        let (match_start, match_end) = matches[index];
        let total = matches.len();
        view.update(cx, |v, cx| {
            v.state.set_selection(match_start, match_end);
            v.set_search_highlights(matches, Some(index), cx);
            v.reveal_cursor(cx);
        });
        self.status_message = Some(format!(
            "Match {} of {} for \"{pattern}\"",
            index + 1,
            total
        ));
        cx.notify();
    }

    fn do_count(&mut self, cx: &mut Context<Self>) {
        let pattern = self.pattern(cx);
        if !pattern.is_empty() {
            self.config.push_find_history(&pattern);
            let _ = self.config.save();
        }
        if pattern.is_empty() {
            self.find_open = true;
            self.status_message = Some("Count: enter a search pattern".to_string());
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
                self.status_message = Some(format!("Count: {count} match(es) for \"{pattern}\""));
            }
            Err(err) => {
                self.status_message = Some(format!("Find failed: {err}"));
            }
        }
        cx.notify();
    }

    /// Highlight all matches of the current pattern (persistent marks).
    fn do_mark_all(&mut self, cx: &mut Context<Self>) {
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
            self.status_message = Some("Mark: enter a search pattern".to_string());
            cx.notify();
            return;
        }
        let opts = self.current_options(Direction::Forward);
        self.ensure_search_scope(&opts, &view, cx);
        let scope = self.active_scope(&opts);
        match view
            .read(cx)
            .state
            .find_all_in_range(&pattern, &opts, scope)
        {
            Ok(matches) => {
                let count = matches.len();
                view.update(cx, |v, cx| v.set_marks(matches, cx));
                self.status_message = Some(format!("Marked {count} match(es) for \"{pattern}\""));
            }
            Err(err) => {
                self.status_message = Some(format!("Mark failed: {err}"));
            }
        }
        cx.notify();
    }

    /// Remove all persistent search marks.
    fn do_clear_marks(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            view.update(cx, |v, cx| v.clear_marks(cx));
        }
        self.status_message = Some("Marks cleared".to_string());
        cx.notify();
    }

    fn do_replace(&mut self, cx: &mut Context<Self>) {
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
            self.status_message = Some("Replace: enter a search pattern".to_string());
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
                    if let Ok((text, 1)) = npp_core::find::replace_all(
                        &selected_text,
                        &pattern,
                        &replacement,
                        &o,
                        None,
                    ) {
                        matched = Some(text);
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    self.status_message = Some(format!("Replace failed: {err}"));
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
            self.status_message = Some("Replaced 1 occurrence".to_string());
            let forward = !self.backward;
            self.do_find(forward, cx);
        } else {
            let forward = !self.backward;
            self.do_find(forward, cx);
        }
    }

    fn do_replace_all(&mut self, cx: &mut Context<Self>) {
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
            self.status_message = Some("Replace: enter a search pattern".to_string());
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
        let opts = self.current_options(Direction::Forward);
        self.ensure_search_scope(&opts, &view, cx);
        let scope = self.active_scope(&opts);
        let result = view.update(cx, |v, cx| {
            let result = v
                .state
                .replace_all_in_range(&pattern, &replacement, &opts, scope);
            if matches!(result, Ok(n) if n > 0) {
                v.clear_search_highlights(cx);
                v.reveal_cursor(cx);
            }
            result
        });
        match result {
            Ok(count) => {
                self.search_scope = None;
                self.search_scope_ready = false;
                self.status_message = Some(format!("Replaced {count} occurrence(s)"));
            }
            Err(err) => {
                self.status_message = Some(format!("Replace failed: {err}"));
            }
        }
        cx.notify();
    }

    fn confirm_goto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        let raw = self.goto_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            self.status_message = Some("Go to line: enter a line number".to_string());
            cx.notify();
            return;
        }
        let line_count = view.read(cx).state.line_count();
        let parsed = raw.parse::<usize>();
        let line = match parsed {
            Ok(n) if n >= 1 && n <= line_count => n,
            _ => {
                self.status_message =
                    Some(format!("Line \"{raw}\" is out of range (1..={line_count})"));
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
            self.status_message = Some(format!("Go to line {line}"));
        }
        self.goto_open = false;
        self.focus_active(window, cx);
        cx.notify();
    }

    fn on_open_find(&mut self, _: &OpenFind, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = true;
        self.replace_mode = false;
        self.goto_open = false;
        self.search_scope = None;
        self.search_scope_ready = false;
        self.incr_anchor = None;
        self.last_find_query = self.pattern(cx);
        self.focus_find_input(window, cx);
        cx.notify();
    }

    fn on_open_replace(&mut self, _: &OpenReplace, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = true;
        self.replace_mode = true;
        self.goto_open = false;
        self.search_scope = None;
        self.search_scope_ready = false;
        self.incr_anchor = None;
        self.last_find_query = self.pattern(cx);
        self.focus_find_input(window, cx);
        cx.notify();
    }

    fn on_open_goto_line(&mut self, _: &OpenGoToLine, window: &mut Window, cx: &mut Context<Self>) {
        self.goto_open = true;
        self.goto_input.update(cx, |input, cx| input.clear(cx));
        window.focus(&self.goto_input.focus_handle(cx), cx);
        cx.notify();
    }

    fn on_find_next(&mut self, _: &FindNext, _window: &mut Window, cx: &mut Context<Self>) {
        let forward = !self.backward;
        self.do_find(forward, cx);
    }

    fn on_find_prev(&mut self, _: &FindPrev, _window: &mut Window, cx: &mut Context<Self>) {
        let forward = self.backward;
        self.do_find(forward, cx);
    }

    fn on_confirm_goto_line(
        &mut self,
        _: &ConfirmGoToLine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_goto(window, cx);
    }

    fn on_open_find_in_files(
        &mut self,
        _: &OpenFindInFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_menu_command(MenuCommand::FindInFiles, window, cx);
        window.focus(&self.fif_pattern_input.focus_handle(cx), cx);
    }

    fn on_run_command(&mut self, _: &RunCommand, window: &mut Window, cx: &mut Context<Self>) {
        self.run_open = true;
        window.focus(&self.run_command.focus_handle(cx), cx);
        cx.notify();
    }

    fn on_toggle_full_screen(
        &mut self,
        _: &ToggleFullScreen,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        window.toggle_fullscreen();
    }

    fn on_confirm_save_macro(
        &mut self,
        _: &ConfirmSaveMacro,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_save_macro(window, cx);
    }

    fn on_quit_app(&mut self, _: &QuitApp, window: &mut Window, cx: &mut Context<Self>) {
        self.request_quit(window, cx);
    }

    fn on_close_panel(&mut self, _: &ClosePanel, window: &mut Window, cx: &mut Context<Self>) {
        if self.style_dialog_open {
            self.style_dialog_open = false;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.fif_open {
            self.fif_open = false;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.menu_open.is_some() {
            self.menu_open = None;
            cx.notify();
        } else if self.macro_name_open {
            self.macro_name_open = false;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.macro_manage_open {
            self.macro_manage_open = false;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.ui_lang_open {
            self.ui_lang_open = false;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.keys_open {
            self.keys_open = false;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.print_preview_open {
            self.print_preview_open = false;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.about_open {
            self.about_open = false;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.compare_open {
            self.compare_open = false;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.column_open {
            self.column_open = false;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.settings_picker != SettingsPicker::None {
            self.settings_picker = SettingsPicker::None;
            cx.notify();
        } else if self.settings_open {
            self.settings_open = false;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.status_menu.is_some() {
            self.status_menu = None;
            cx.notify();
        } else if self.pending_close.is_some() {
            self.pending_close = None;
            self.pending_quit = false;
            self.pending_workspace = None;
            cx.notify();
        } else if self.goto_open {
            self.goto_open = false;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.find_open {
            self.find_open = false;
            if let Some(view) = self
                .tabs
                .get(self.active_index())
                .map(|tab| tab.view.clone())
            {
                view.update(cx, |v, cx| v.clear_search_highlights(cx));
            }
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    // ---- rendering -------------------------------------------------------

    fn render_menu_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let maximized = window.is_maximized();
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(28.0))
            .px(px(8.0))
            .bg(rgb(theme::chrome_bg()))
            .border_b_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .min_w_0()
                    .overflow_hidden()
                    .children(MENU_KEYS.iter().enumerate().map(|(i, key)| {
                        let label = self.loc.get(key).to_string();
                        let bg = if self.menu_open == Some(i) {
                            rgb(theme::hover_bg())
                        } else {
                            rgb(theme::chrome_bg())
                        };
                        div()
                            .id(("menu", i))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded_md()
                            .bg(bg)
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::hover_bg())))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.menu_open = if this.menu_open == Some(i) {
                                    None
                                } else {
                                    Some(i)
                                };
                                cx.notify();
                            }))
                            .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _w, cx| {
                                if this.menu_open.is_some() && this.menu_open != Some(i) {
                                    this.menu_open = Some(i);
                                    cx.notify();
                                }
                            }))
                            .child(label)
                    })),
            )
            .child(window_drag_handle())
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.0))
                    .child(window_control_button(
                        "—".to_string(),
                        "wc-minimize",
                        cx.listener(|_this, _: &ClickEvent, window, _cx| {
                            window.minimize_window();
                        }),
                    ))
                    .child(window_control_button(
                        if maximized {
                            "▣".to_string()
                        } else {
                            "▢".to_string()
                        },
                        "wc-maximize",
                        cx.listener(|_this, _: &ClickEvent, window, _cx| {
                            window.zoom_window();
                        }),
                    ))
                    .child(window_control_button(
                        "✕".to_string(),
                        "wc-close",
                        cx.listener(|_this, _: &ClickEvent, window, _cx| {
                            window.remove_window();
                        }),
                    )),
            )
    }

    /// Build a tooltip handler showing the localized command name and the
    /// shortcut currently bound to `id` (falling back to `default`).
    fn tooltip_for(
        &self,
        id: &str,
        label_key: &str,
        default: &str,
    ) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
        let title = self.loc.get(label_key).to_string();
        let shortcut = crate::components::format_shortcut(&self.current_key(id, default));
        crate::components::Tooltip::for_action(title, shortcut)
    }

    fn render_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .h(px(30.0))
            .px(px(8.0))
            .bg(rgb(theme::chrome_bg()))
            .border_b_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .child(toolbar_button(
                "New",
                "tb-new",
                self.tooltip_for("new", "menu.new", "ctrl-n"),
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.on_new_tab(&NewTab, window, cx)
                }),
            ))
            .child(toolbar_button(
                "Open",
                "tb-open",
                self.tooltip_for("open", "menu.open", "ctrl-o"),
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.on_open_file(&OpenFile, window, cx)
                }),
            ))
            .child(toolbar_button(
                "Save",
                "tb-save",
                self.tooltip_for("save", "menu.save", "ctrl-s"),
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.on_save_file(&SaveFile, window, cx)
                }),
            ))
            .child(toolbar_button(
                "Save As",
                "tb-save-as",
                self.tooltip_for("save_as", "menu.save_as", "ctrl-shift-s"),
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.on_save_file_as(&SaveFileAs, window, cx)
                }),
            ))
            .child(toolbar_button(
                "Settings",
                "tb-settings",
                self.tooltip_for("settings", "menu.settings_item", "ctrl-,"),
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.on_open_settings(&OpenSettings, window, cx)
                }),
            ))
    }

    fn render_tab_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let wrap = self.config.multi_line_tab;
        let mut row = div()
            .flex()
            .when(wrap, |d| d.flex_wrap())
            .items_center()
            .min_h(px(30.0))
            .bg(rgb(theme::chrome_bg()))
            .border_b_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()));

        // Disambiguate tab titles: when two tabs share a file name, show just
        // enough trailing path components to tell them apart.
        let tab_labels: Vec<String> = {
            let paths: Vec<Option<std::path::PathBuf>> = self
                .tabs
                .iter()
                .map(|t| {
                    t.view
                        .read(cx)
                        .state
                        .path()
                        .map(std::path::Path::to_path_buf)
                })
                .collect();
            let with_path: Vec<&std::path::Path> =
                paths.iter().filter_map(|p| p.as_deref()).collect();
            let mut disambiguated =
                npp_core::disambiguate::disambiguate_paths(&with_path).into_iter();
            paths
                .iter()
                .enumerate()
                .map(|(i, p)| match p {
                    Some(_) => disambiguated.next().unwrap_or_default(),
                    None => format!("new {}", self.tabs[i].untitled_id),
                })
                .collect()
        };

        for i in 0..self.tabs.len() {
            let dirty = self.tabs[i].view.read(cx).state.is_dirty();
            let title = tab_labels[i].clone();
            let is_active = i == self.active || (self.split_open && i == self.secondary);
            let bg = if is_active {
                theme::tab_active_bg()
            } else {
                theme::tab_inactive_bg()
            };
            let pinned = self.tabs[i].pinned;
            let color = self.tabs[i].color;
            let mut title_text = title;
            if pinned {
                title_text = format!("◆ {title_text}");
            }
            let drag_title = if dirty {
                format!("{title_text} ●")
            } else {
                title_text.clone()
            };
            let mut container = div()
                .relative()
                .flex()
                .items_center()
                .h(px(30.0))
                .bg(rgb(bg))
                .border_r_1()
                .border_color(rgb(theme::chrome_border()));
            if let Some(c) = color {
                let accent = TAB_COLORS[(c as usize).min(TAB_COLORS.len() - 1)];
                container = container.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .h(px(3.0))
                        .bg(rgb(accent)),
                );
            }
            let mut container = container.child(
                div()
                    .id(("tab", i))
                    .flex()
                    .items_center()
                    .h(px(30.0))
                    .px(px(10.0))
                    .cursor_pointer()
                    .on_drag(
                        TabDrag {
                            index: i,
                            title: drag_title,
                        },
                        |drag, _offset, _window, cx| {
                            cx.new(|_| TabDragPreview {
                                title: drag.title.clone(),
                            })
                        },
                    )
                    .on_drop::<TabDrag>(cx.listener(move |this, drag: &TabDrag, _window, cx| {
                        this.move_tab(drag.index, i, cx);
                    }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.activate_tab(i, window, cx)
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(title_text)
                            .children(dirty.then(|| {
                                crate::components::Indicator::dot().color(theme::change_mark())
                            })),
                    ),
            );
            if !pinned {
                container = container.child(
                    crate::components::IconButton::new(("tab-close", i), "×")
                        .style(crate::components::ButtonStyle::Transparent)
                        .size(crate::components::ButtonSize::Compact)
                        .tooltip(crate::components::Tooltip::text("Close tab"))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.request_close_tab(i, window, cx)
                        })),
                );
            }
            row = row.child(container);
        }

        row.child(
            div()
                .id("tab-new")
                .flex()
                .items_center()
                .h(px(30.0))
                .px(px(10.0))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::hover_bg())))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.on_new_tab(&NewTab, window, cx)
                }))
                .child("+"),
        )
        .child(window_drag_handle())
    }

    /// Outline of the focused document (cached by version + language).
    fn current_outline(&mut self, cx: &mut Context<Self>) -> Vec<npp_core::OutlineEntry> {
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return Vec::new();
        };
        let (version, language, text) = {
            let v = view.read(cx);
            (v.state.version(), v.state.language(), v.state.text())
        };
        if let Some((v, l, entries)) = &self.outline_cache
            && *v == version
            && *l == language
        {
            return entries.clone();
        }
        let entries = npp_core::outline(&text, language);
        self.outline_cache = Some((version, language, entries.clone()));
        entries
    }

    fn goto_line(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            let target = view
                .read(cx)
                .state
                .line_char_range(line)
                .map(|(start, _)| start);
            if let Some(char_idx) = target {
                view.update(cx, |v, cx| {
                    v.state.set_cursor(char_idx, false);
                    v.reveal_cursor(cx);
                });
            }
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    fn on_toggle_outline(
        &mut self,
        _: &ToggleOutline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.outline_open = !self.outline_open;
        self.focus_active(window, cx);
        cx.notify();
    }

    fn on_open_column_editor(
        &mut self,
        _: &OpenColumnEditor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.column_open = true;
        self.menu_open = None;
        window.focus(&self.column_text_input.focus_handle(cx), cx);
        cx.notify();
    }

    fn on_macro_record(&mut self, _: &MacroRecord, _window: &mut Window, cx: &mut Context<Self>) {
        self.macro_toggle_recording(cx);
    }

    fn on_macro_play(&mut self, _: &MacroPlay, window: &mut Window, cx: &mut Context<Self>) {
        self.macro_play(window, cx);
    }

    fn macro_toggle_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            view.update(cx, |v, cx| v.toggle_macro_recording(cx));
            let (recording, len) = {
                let v = view.read(cx);
                (v.is_macro_recording(), v.macro_len())
            };
            self.status_message = Some(if recording {
                "Macro recording started".to_string()
            } else {
                format!("Macro recording stopped ({len} steps)")
            });
        }
        cx.notify();
    }

    fn macro_play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            let len = view.read(cx).macro_len();
            if len == 0 {
                self.status_message = Some("No macro recorded".to_string());
            } else {
                view.update(cx, |v, cx| v.play_macro(window, cx));
                self.status_message = Some(format!("Played macro ({len} steps)"));
            }
        }
        cx.notify();
    }

    /// Open the "save macro" dialog.
    fn on_open_save_macro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.macro_name_open = true;
        self.macro_name_input
            .update(cx, |input, cx| input.clear(cx));
        window.focus(&self.macro_name_input.focus_handle(cx), cx);
        cx.notify();
    }

    /// Save the current recording under the entered name.
    fn confirm_save_macro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.macro_name_input.read(cx).value().trim().to_string();
        self.macro_name_open = false;
        if name.is_empty() {
            self.status_message = Some("Macro name is empty".to_string());
            self.focus_active(window, cx);
            cx.notify();
            return;
        }
        let steps = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.read(cx).recorded_macro())
            .unwrap_or_default();
        if steps.is_empty() {
            self.status_message = Some("No macro recorded".to_string());
        } else {
            if let Some(existing) = self.macros.iter_mut().find(|m| m.name == name) {
                existing.steps = steps;
            } else {
                self.macros.push(crate::macros::NamedMacro {
                    name: name.clone(),
                    steps,
                });
            }
            match crate::macros::save(&self.macros) {
                Ok(()) => self.status_message = Some(format!("Macro \"{name}\" saved")),
                Err(err) => self.status_message = Some(format!("Save macro failed: {err}")),
            }
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Play the saved macro at `index`.
    fn play_named_macro(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mac) = self.macros.get(index).cloned() else {
            return;
        };
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        view.update(cx, |v, cx| v.play_steps(&mac.steps, window, cx));
        self.status_message = Some(format!("Played macro \"{}\"", mac.name));
        cx.notify();
    }

    /// Delete the saved macro at `index`.
    fn delete_macro(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.macros.len() {
            let name = self.macros.remove(index).name;
            let _ = crate::macros::save(&self.macros);
            self.status_message = Some(format!("Macro \"{name}\" deleted"));
            cx.notify();
        }
    }

    fn run_plugin(&mut self, plugin: &str, command: &str, cx: &mut Context<Self>) {
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        let (text, file_name, language, selection, selection_range) = {
            let v = view.read(cx);
            let sel = if v.state.has_selection() {
                Some(v.state.selected_text())
            } else {
                None
            };
            let range = if v.state.has_selection() {
                let (s, e) = v.state.selection();
                Some((s.min(e), s.max(e)))
            } else {
                None
            };
            (
                v.state.text(),
                v.state.file_name().map(|s| s.to_string()),
                v.state.language().name().to_string(),
                sel,
                range,
            )
        };
        let new_text = {
            let pctx = npp_plugin::PluginContext {
                text: &text,
                file_name,
                language,
                selection,
                selection_range,
            };
            match self.plugins.run(plugin, command, &pctx) {
                Ok(npp_plugin::PluginOutput::OverwriteDocument(t)) => Some(t),
                Ok(npp_plugin::PluginOutput::ReplaceSelection(t)) => {
                    if let Some((s, e)) = selection_range {
                        let mut buf = text;
                        buf.replace_range(s..e, &t);
                        Some(buf)
                    } else {
                        Some(t)
                    }
                }
                Ok(npp_plugin::PluginOutput::ShowInDialog(msg)) => {
                    self.status_message = Some(format!("{plugin}: {msg}"));
                    None
                }
                Err(_) => {
                    // Fall back to a dynamically loaded plugin.
                    self.dynamic_plugins.run(plugin, command, &text)
                }
            }
        };
        match new_text {
            Some(new_text) => {
                view.update(cx, |v, cx| {
                    let len = v.state.char_len();
                    v.state.replace_chars(0, len, &new_text);
                    v.reveal_cursor(cx);
                });
                self.status_message = Some(format!("Plugin {plugin}: {command}"));
            }
            None => self.status_message = Some(format!("Plugin not found: {plugin}")),
        }
        cx.notify();
    }

    fn on_compare(&mut self, _: &CompareFiles, _window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() < 2 {
            self.status_message = Some("Compare: need at least two tabs".to_string());
            self.menu_open = None;
            cx.notify();
            return;
        }
        let a_idx = self.active;
        let b_idx = if self.split_open && self.secondary != self.active {
            self.secondary
        } else {
            (self.active + 1) % self.tabs.len()
        };
        let (a_text, a_name) = {
            let v = self.tabs[a_idx].view.read(cx);
            (
                v.state.text(),
                v.state.file_name().unwrap_or_else(|| "A".to_string()),
            )
        };
        let (b_text, b_name) = {
            let v = self.tabs[b_idx].view.read(cx);
            (
                v.state.text(),
                v.state.file_name().unwrap_or_else(|| "B".to_string()),
            )
        };
        let diff = npp_core::diff_lines(&a_text, &b_text);
        let (equal, inserted, deleted) = npp_core::diff_counts(&diff);
        self.compare_result = diff;
        self.compare_title = format!(
            "{}: {a_name} ↔ {b_name}    (+{inserted} -{deleted}, ={equal})",
            self.loc.get("dialog.compare")
        );
        self.compare_open = true;
        self.menu_open = None;
        cx.notify();
    }

    fn render_compare_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let items: Vec<gpui::AnyElement> = self
            .compare_result
            .iter()
            .take(2000)
            .enumerate()
            .map(|(i, line)| {
                let (bg, prefix, num) = match line.kind {
                    npp_core::DiffKind::Equal => {
                        (rgb(theme::surface()), " ", line.a_line.map(|l| l + 1))
                    }
                    npp_core::DiffKind::Insert => (
                        rgb(theme::diff_insert_bg()),
                        "+",
                        line.b_line.map(|l| l + 1),
                    ),
                    npp_core::DiffKind::Delete => (
                        rgb(theme::diff_delete_bg()),
                        "-",
                        line.a_line.map(|l| l + 1),
                    ),
                };
                div()
                    .id(("cmp", i))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(8.0))
                    .py(px(1.0))
                    .bg(bg)
                    .child(
                        div()
                            .w(px(44.0))
                            .flex_shrink_0()
                            .text_color(rgb(theme::text_muted()))
                            .child(num.map(|n| n.to_string()).unwrap_or_default()),
                    )
                    .child(div().w(px(10.0)).flex_shrink_0().child(prefix))
                    .child(div().flex_1().child(line.text.clone()))
                    .into_any_element()
            })
            .collect();
        div()
            .key_context("Compare")
            .id("compare-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.compare_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .id("dialog-content-0")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(780.0))
                    .max_h(px(620.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .p(px(12.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(div().text_base().child(self.compare_title.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .children(items),
                    )
                    .child(div().flex().justify_end().child(dialog_button(
                        self.loc.get("button.close").to_string(),
                        "cmp-close",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.compare_open = false;
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    ))),
            )
    }

    fn apply_column_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.column_text_input.read(cx).value().to_string();
        let number = self.column_number.then_some(self.column_start);
        let increment = self.column_increment;
        let mut changed = 0;
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            changed = view.update(cx, |view, cx| {
                let n = view.state.insert_column(&text, number, increment);
                view.reveal_cursor(cx);
                n
            });
        }
        self.status_message = Some(format!("Column insert on {changed} line(s)"));
        self.column_open = false;
        self.focus_active(window, cx);
        cx.notify();
    }

    fn render_column_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let number = self.column_number;
        let start = self.column_start;
        let increment = self.column_increment;
        div()
            .key_context("ColumnEditor")
            .id("column-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.column_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .id("dialog-content-1")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(430.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(
                        div()
                            .text_base()
                            .child(self.loc.get("dialog.column_editor").to_string()),
                    )
                    .child(settings_row(
                        self.loc.get("column.text"),
                        div()
                            .w(px(220.0))
                            .h(px(text_input::INPUT_HEIGHT))
                            .border_1()
                            .border_color(rgb(theme::chrome_border()))
                            .rounded_md()
                            .overflow_hidden()
                            .child(self.column_text_input.clone()),
                    ))
                    .child(settings_row(
                        self.loc.get("column.number"),
                        toggle_switch(
                            "col-number",
                            number,
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.column_number = !this.column_number;
                                cx.notify();
                            }),
                        ),
                    ))
                    .child(settings_row(
                        self.loc.get("column.start"),
                        stepper(
                            start.to_string(),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.column_start -= 1;
                                cx.notify();
                            }),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.column_start += 1;
                                cx.notify();
                            }),
                            "col-start-dec",
                            "col-start-inc",
                        ),
                    ))
                    .child(settings_row(
                        self.loc.get("column.increment"),
                        stepper(
                            increment.to_string(),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.column_increment -= 1;
                                cx.notify();
                            }),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.column_increment += 1;
                                cx.notify();
                            }),
                            "col-inc-dec",
                            "col-inc-inc",
                        ),
                    ))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .pt(px(6.0))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "col-cancel",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.column_open = false;
                                    this.focus_active(window, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.insert").to_string(),
                                "col-insert",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.apply_column_editor(window, cx);
                                }),
                            )),
                    ),
            )
    }

    fn render_run_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let run_title = self.loc.get("run.title").to_string();
        let run_execute = self.loc.get("run.execute").to_string();
        let cancel = self.loc.get("dialog.cancel").to_string();
        let input = self.run_command.clone();
        div()
            .key_context("RunDialog")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(rgba(0x00000066))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    this.run_open = false;
                    this.focus_active(window, cx);
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("run-dialog")
                    .absolute()
                    .top(px(200.0))
                    .left(px(200.0))
                    .w(px(400.0))
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .rounded_md()
                    .shadow_lg()
                    .child(
                        div()
                            .px(px(16.0))
                            .py(px(12.0))
                            .child(div().mb(px(8.0)).child(run_title))
                            .child(div().mb(px(8.0)).child(input))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .child(dialog_button(
                                        run_execute,
                                        "run-execute",
                                        cx.listener(|this, _: &ClickEvent, window, cx| {
                                            let cmd = this.run_command.read(cx).value().to_string();
                                            if !cmd.is_empty() {
                                                let _ = std::process::Command::new("sh")
                                                    .arg("-c")
                                                    .arg(&cmd)
                                                    .spawn();
                                                this.run_open = false;
                                                this.focus_active(window, cx);
                                                cx.notify();
                                            }
                                        }),
                                    ))
                                    .child(dialog_button(
                                        cancel,
                                        "run-cancel",
                                        cx.listener(|this, _: &ClickEvent, window, cx| {
                                            this.run_open = false;
                                            this.focus_active(window, cx);
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .on_mouse_down(MouseButton::Left, |_ev, _window, _cx| {}),
            )
    }

    fn on_toggle_document_map(
        &mut self,
        _: &ToggleDocumentMap,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.document_map_open = !self.document_map_open;
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Bucket widths (0..1) for the document map, plus `(line_count, buckets)`.
    /// Representative `(line, text)` rows for the document map (mini text).
    fn document_buckets(&mut self, cx: &mut Context<Self>) -> Vec<(usize, String)> {
        const BUCKETS: usize = 160;
        const CHARS: usize = 52;
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return Vec::new();
        };
        let (version, line_count) = {
            let v = view.read(cx);
            (v.state.version(), v.state.line_count().max(1))
        };
        if let Some((v, lc, items)) = &self.map_cache
            && *v == version
            && *lc == line_count
        {
            return items.clone();
        }
        let buckets = BUCKETS.min(line_count).max(1);
        let mut rep = vec![(0usize, 0usize); buckets];
        {
            let v = view.read(cx);
            for line in 0..line_count {
                let len = v
                    .state
                    .line_char_range(line)
                    .map(|(s, e)| e.saturating_sub(s))
                    .unwrap_or(0);
                let b = (line * buckets) / line_count;
                if b < buckets && len > rep[b].1 {
                    rep[b] = (line, len);
                }
            }
        }
        let items: Vec<(usize, String)> = {
            let v = view.read(cx);
            rep.iter()
                .map(|&(line, _)| {
                    let text: String = v
                        .state
                        .line(line)
                        .unwrap_or_default()
                        .chars()
                        .take(CHARS)
                        .collect();
                    (line, text)
                })
                .collect()
        };
        self.map_cache = Some((version, line_count, items.clone()));
        items
    }

    fn render_document_map(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        const MAP_W: f32 = 110.0;
        const ROW_H: f32 = 4.0;
        let items = self.document_buckets(cx);
        let (scroll_row, viewport_rows, total_rows) = self
            .tabs
            .get(self.active_index())
            .map(|tab| {
                let v = tab.view.read(cx);
                (v.scroll_row(), v.viewport_rows(), v.total_row_count())
            })
            .unwrap_or((0, 1, 1));
        let map_h = items.len() as f32 * ROW_H;
        let rows: Vec<gpui::AnyElement> = items
            .iter()
            .enumerate()
            .map(|(i, (line, text))| {
                let line = *line;
                let text = text.clone();
                div()
                    .id(("map-row", i))
                    .w_full()
                    .h(px(ROW_H))
                    .overflow_hidden()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                        if let Some(view) =
                            this.tabs.get(this.active_index()).map(|t| t.view.clone())
                        {
                            view.update(cx, |v, cx| v.scroll_to_line(line, cx));
                        }
                        cx.notify();
                    }))
                    .text_size(px(ROW_H))
                    .text_color(rgb(theme::text_muted()))
                    .child(text)
                    .into_any_element()
            })
            .collect();
        let (ind_top, ind_h) = if total_rows > 0 {
            let top = (scroll_row as f32 / total_rows as f32) * map_h;
            let h = ((viewport_rows as f32 / total_rows as f32) * map_h).max(6.0);
            (top, h)
        } else {
            (0.0, 6.0)
        };
        div()
            .relative()
            .w(px(MAP_W))
            .h_full()
            .overflow_hidden()
            .bg(rgb(theme::panel_bg()))
            .border_l_1()
            .border_color(rgb(theme::chrome_border()))
            .flex()
            .flex_col()
            .children(rows)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .w_full()
                    .top(px(ind_top))
                    .h(px(ind_h))
                    .bg(rgba(theme::selection())),
            )
    }

    fn render_outline_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let count = self.current_outline(cx).len();
        div()
            .w(px(260.0))
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::panel_bg()))
            .border_l_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .text_color(rgb(theme::text_muted()))
                    .child(format!("{} ({count})", self.loc.get("panel.function_list"))),
            )
            .child(
                div().flex_1().min_h_0().overflow_hidden().child(
                    // Virtualized: only the visible rows of a large outline
                    // are rendered.
                    uniform_list(
                        "outline-rows",
                        count,
                        cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                            let entries = this.current_outline(cx);
                            let mut items = Vec::with_capacity(range.end - range.start);
                            for i in range {
                                let Some(entry) = entries.get(i) else {
                                    continue;
                                };
                                let line = entry.line;
                                let marker = match entry.kind {
                                    npp_core::OutlineKind::Function => "ƒ",
                                    npp_core::OutlineKind::Class => "C",
                                    npp_core::OutlineKind::Heading => "#",
                                };
                                items.push(
                                    crate::components::ListItem::new(("outline-item", i))
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, window, cx| {
                                                this.goto_line(line, window, cx);
                                            },
                                        ))
                                        .child(
                                            crate::components::Label::new(format!(
                                                "{marker} {}",
                                                entry.name
                                            ))
                                            .truncate(),
                                        )
                                        .into_any_element(),
                                );
                            }
                            items
                        }),
                    )
                    .size_full(),
                ),
            )
    }

    fn render_editor_area(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let primary = self.tabs.get(self.active).map(|tab| tab.view.clone());
        if !self.split_open {
            return div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .children(primary)
                .into_any_element();
        }
        let secondary = self.tabs.get(self.secondary).map(|tab| tab.view.clone());
        let primary_focused = self.focused_pane == Pane::Primary;
        let secondary_focused = self.focused_pane == Pane::Secondary;
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_row()
            .overflow_hidden()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .border_2()
                    .border_color(rgb(if primary_focused {
                        theme::accent()
                    } else {
                        theme::chrome_bg()
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, window, cx| {
                            this.focused_pane = Pane::Primary;
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    )
                    .on_drop::<TabDrag>(cx.listener(|this, drag: &TabDrag, window, cx| {
                        if drag.index < this.tabs.len() {
                            this.active = drag.index;
                            this.focused_pane = Pane::Primary;
                            this.focus_active(window, cx);
                            cx.notify();
                        }
                    }))
                    .children(primary),
            )
            .child(div().w(px(1.0)).h_full().bg(rgb(theme::chrome_border())))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .border_2()
                    .border_color(rgb(if secondary_focused {
                        theme::accent()
                    } else {
                        theme::chrome_bg()
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, window, cx| {
                            this.focused_pane = Pane::Secondary;
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    )
                    .on_drop::<TabDrag>(cx.listener(|this, drag: &TabDrag, window, cx| {
                        if drag.index < this.tabs.len() {
                            this.secondary = drag.index;
                            this.focused_pane = Pane::Secondary;
                            this.focus_active(window, cx);
                            cx.notify();
                        }
                    }))
                    .children(secondary),
            )
            .into_any_element()
    }

    fn render_status_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let (text, eol_label, enc_label, lang_label) =
            if let Some(tab) = self.tabs.get(self.active_index()) {
                let v = tab.view.read(cx);
                let state = &v.state;
                let (line, col) = state.line_col();
                let (sel_start, sel_end) = state.selection();
                let mixed = if state.has_mixed_eol() {
                    " (Mixed)"
                } else {
                    ""
                };
                let text = format!(
                    "{} {}, {} {}   |   {} {}   |   {} {}   |   {} {}",
                    self.loc.get("status.ln"),
                    line + 1,
                    self.loc.get("status.col"),
                    col + 1,
                    self.loc.get("status.sel"),
                    sel_end - sel_start,
                    state.char_len(),
                    self.loc.get("status.chars"),
                    state.line_count(),
                    self.loc.get("status.lines")
                );
                (
                    text,
                    format!("{}{}", state.eol().label(), mixed),
                    state.encoding().label().to_string(),
                    state.language().short_name().to_string(),
                )
            } else {
                (String::new(), String::new(), String::new(), String::new())
            };
        let message = self.status_message.clone().unwrap_or_default();
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(24.0))
            .px(px(8.0))
            .bg(rgb(theme::status_bg()))
            .border_t_1()
            .border_color(rgb(theme::chrome_border()))
            .text_xs()
            .text_color(rgb(theme::text()))
            .child(crate::components::Label::new(text).size(crate::components::LabelSize::Small))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        crate::components::Label::new(message)
                            .color(theme::text_muted())
                            .size(crate::components::LabelSize::Small),
                    )
                    .child(status_chip(
                        eol_label,
                        "status-eol",
                        self.status_menu == Some(StatusMenu::Eol),
                        "Line ending",
                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                            this.toggle_status_menu(StatusMenu::Eol, cx)
                        }),
                    ))
                    .child(status_chip(
                        enc_label,
                        "status-enc",
                        self.status_menu == Some(StatusMenu::Encoding),
                        self.loc.get("menu.encoding").to_string(),
                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                            this.toggle_status_menu(StatusMenu::Encoding, cx)
                        }),
                    ))
                    .child(status_chip(
                        lang_label,
                        "status-lang",
                        self.status_menu == Some(StatusMenu::Language),
                        self.loc.get("menu.language").to_string(),
                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                            this.toggle_status_menu(StatusMenu::Language, cx)
                        }),
                    )),
            )
    }

    fn toggle_status_menu(&mut self, menu: StatusMenu, cx: &mut Context<Self>) {
        self.status_menu = if self.status_menu == Some(menu) {
            None
        } else {
            Some(menu)
        };
        cx.notify();
    }

    fn render_status_menu(
        &mut self,
        menu: StatusMenu,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (cur_eol, cur_enc, cur_lang) = self
            .tabs
            .get(self.active_index())
            .map(|tab| {
                let view = tab.view.read(cx);
                (
                    view.state.eol(),
                    view.state.encoding(),
                    view.state.language(),
                )
            })
            .unwrap_or((Eol::Lf, Encoding::Utf8, Language::plain()));

        let (title, body): (&str, gpui::AnyElement) = match menu {
            StatusMenu::Eol => {
                let options = [Eol::Lf, Eol::CrLf, Eol::Cr];
                let items: Vec<gpui::AnyElement> = options
                    .iter()
                    .enumerate()
                    .map(|(i, &eol)| {
                        menu_item(
                            eol.label().to_string(),
                            eol == cur_eol,
                            ("eol-item", i),
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.apply_eol(eol, cx)
                            }),
                        )
                        .into_any_element()
                    })
                    .collect();
                (
                    "Line ending (EOL)",
                    div()
                        .flex()
                        .flex_col()
                        .w(px(280.0))
                        .children(items)
                        .into_any_element(),
                )
            }
            StatusMenu::Encoding => {
                let mut options: Vec<Encoding> = vec![
                    Encoding::Ansi,
                    Encoding::Utf8,
                    Encoding::Utf8Bom,
                    Encoding::Utf16Be,
                    Encoding::Utf16Le,
                ];
                options.extend(
                    npp_core::CODE_PAGES
                        .iter()
                        .map(|info| Encoding::CodePage(info.code_page)),
                );
                options.extend(
                    npp_core::oem::OEM_PAGES
                        .iter()
                        .map(|page| Encoding::CodePage(page.code_page)),
                );
                let items: Vec<gpui::AnyElement> = options
                    .iter()
                    .enumerate()
                    .map(|(i, &encoding)| {
                        menu_item(
                            encoding.label().to_string(),
                            encoding == cur_enc,
                            ("enc-item", i),
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.apply_encoding(encoding, cx)
                            }),
                        )
                        .into_any_element()
                    })
                    .collect();
                (
                    "Encoding",
                    div()
                        .flex()
                        .flex_col()
                        .w(px(280.0))
                        .children(items)
                        .into_any_element(),
                )
            }
            StatusMenu::Language => {
                let table = LanguageTable::embedded();
                let items: Vec<gpui::AnyElement> = table
                    .all()
                    .iter()
                    .enumerate()
                    .map(|(i, def)| {
                        let language = Language::from_name(&def.name);
                        menu_item(
                            def.short_name.clone(),
                            language == cur_lang,
                            ("lang-item", i),
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.apply_language(language, cx)
                            }),
                        )
                        .w(px(170.0))
                        .into_any_element()
                    })
                    .collect();
                (
                    "Language",
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(2.0))
                        .w(px(880.0))
                        .children(items)
                        .into_any_element(),
                )
            }
        };

        div()
            .absolute()
            .bottom(px(26.0))
            .right(px(8.0))
            .max_h(px(460.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .p(px(8.0))
            .rounded_md()
            .bg(rgb(theme::surface()))
            .border_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .child(div().text_color(rgb(theme::text_muted())).child(title))
            .child(body)
    }

    /// Open `path` (or activate its tab) and move the caret to `line`.
    fn open_at_line(&mut self, path: std::path::PathBuf, line: usize, cx: &mut Context<Self>) {
        let existing = self
            .tabs
            .iter()
            .position(|tab| tab.view.read(cx).state.path() == Some(path.as_path()));
        let index = match existing {
            Some(i) => {
                self.active = i;
                i
            }
            None => {
                if !self.open_path_inner(path, cx) {
                    return;
                }
                self.tabs.len() - 1
            }
        };
        if let Some(view) = self.tabs.get(index).map(|t| t.view.clone()) {
            view.update(cx, |v, cx| {
                if let Some((start, _)) = v.state.line_char_range(line) {
                    v.state.set_cursor(start, false);
                }
                v.reveal_cursor(cx);
            });
        }
        cx.notify();
    }
}

impl Focusable for NotepadApp {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for NotepadApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_theme(cx);
        // Drain IPC queue (files from secondary instances).
        {
            let mut q = IPC_QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            for path in q.drain(..) {
                self.open_path(path, cx);
            }
        }
        // Check for external file changes (throttled: metadata syscalls are
        // expensive, so poll at most every 500 ms instead of every frame).
        if !self.file_watcher.is_empty()
            && self.last_watch_check.elapsed() >= std::time::Duration::from_millis(500)
        {
            self.last_watch_check = std::time::Instant::now();
            for changed in self.file_watcher.changed() {
                self.status_message =
                    Some(format!("File changed externally: {}", changed.display()));
                self.external_change = Some(changed);
            }
        }
        if let Some(tab) = self.tabs.get(self.active_index()) {
            let v = tab.view.read(cx);
            let name = v
                .state
                .file_name()
                .unwrap_or_else(|| format!("new {}", tab.untitled_id));
            let title = format!(
                "{}{} - notepadpp-rs",
                name,
                if v.state.is_dirty() { "*" } else { "" }
            );
            window.set_window_title(&title);
        }

        let dialog = self
            .pending_close
            .map(|index| self.render_confirm_dialog(index, cx));
        let find_panel = self.find_open.then(|| self.render_find_panel(cx));
        let fif_panel = self.fif_open.then(|| self.render_fif_panel(cx));
        let style_dialog = self.style_dialog_open.then(|| self.render_style_dialog(cx));
        let remote_dialog = self.remote_open.then(|| self.render_remote_panel(cx));
        let char_dialog = self.char_panel_open.then(|| self.render_char_panel(cx));
        let folder_panel = (self.folder_open && self.folder_root.is_some() && !self.zen_mode)
            .then(|| self.render_folder_panel(cx));
        let goto_dialog = self.goto_open.then(|| self.render_goto_dialog(cx));
        let status_menu = self
            .status_menu
            .map(|menu| self.render_status_menu(menu, cx));
        let settings_dialog = self.settings_open.then(|| self.render_settings_dialog(cx));
        let settings_picker =
            (self.settings_picker != SettingsPicker::None).then(|| self.render_settings_picker(cx));
        let outline_panel = self.outline_open.then(|| self.render_outline_panel(cx));
        let document_map = self.document_map_open.then(|| self.render_document_map(cx));
        let menu_dropdown = self
            .menu_open
            .map(|i| self.render_menu_dropdown(i, window, cx));
        let column_dialog = self.column_open.then(|| self.render_column_dialog(cx));
        let compare_dialog = self.compare_open.then(|| self.render_compare_dialog(cx));
        let macro_name_dialog = self
            .macro_name_open
            .then(|| self.render_macro_name_dialog(cx));
        let macro_manage_dialog = self
            .macro_manage_open
            .then(|| self.render_macro_manage_dialog(cx));
        let ui_lang_dialog = self.ui_lang_open.then(|| self.render_ui_lang_dialog(cx));
        let udl_dialog = self.udl_manager_open.then(|| self.render_udl_dialog(cx));
        let stats_dialog = self.stats_open.then(|| self.render_stats_dialog(cx));
        let run_dialog = self.run_open.then(|| self.render_run_dialog(cx));
        let keys_dialog = self.keys_open.then(|| self.render_keys_dialog(cx));
        let print_dialog = self
            .print_settings_open
            .then(|| self.render_print_dialog(cx));
        let print_preview = self
            .print_preview_open
            .then(|| self.render_print_preview(cx));
        let about_dialog = self.about_open.then(|| self.render_about_dialog(cx));
        let external_change_callout = self.external_change.clone().map(|path| {
            crate::components::Callout::new()
                .severity(crate::components::Severity::Warning)
                .title("File changed externally")
                .description(format!(
                    "{} was modified by another program. Saving will overwrite those changes.",
                    path.display()
                ))
                .dismiss_action(dialog_button(
                    "Dismiss",
                    "external-change-dismiss",
                    cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.external_change = None;
                        cx.notify();
                    }),
                ))
        });

        div()
            .key_context("NotepadApp")
            .font(fonts::ui_font())
            .track_focus(&self.focus_handle(cx))
            .on_action(cx.listener(Self::on_new_tab))
            .on_action(cx.listener(Self::on_open_file))
            .on_action(cx.listener(Self::on_save_file))
            .on_action(cx.listener(Self::on_save_file_as))
            .on_action(cx.listener(Self::on_print))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_prev_tab))
            .on_action(cx.listener(Self::on_open_find))
            .on_action(cx.listener(Self::on_open_replace))
            .on_action(cx.listener(Self::on_open_goto_line))
            .on_action(cx.listener(Self::on_find_next))
            .on_action(cx.listener(Self::on_find_prev))
            .on_action(cx.listener(Self::on_confirm_goto_line))
            .on_action(cx.listener(Self::on_confirm_save_macro))
            .on_action(cx.listener(Self::on_toggle_full_screen))
            .on_action(cx.listener(Self::on_open_find_in_files))
            .on_action(cx.listener(Self::on_run_command))
            .on_action(cx.listener(Self::on_quit_app))
            .on_action(cx.listener(Self::on_close_panel))
            .on_action(cx.listener(Self::on_open_settings))
            .on_action(cx.listener(Self::on_toggle_split))
            .on_action(cx.listener(Self::on_toggle_outline))
            .on_action(cx.listener(Self::on_toggle_document_map))
            .on_action(cx.listener(Self::on_open_column_editor))
            .on_action(cx.listener(Self::on_macro_record))
            .on_action(cx.listener(Self::on_macro_play))
            .on_action(cx.listener(Self::on_compare))
            .on_drop::<ExternalPaths>(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                for path in paths.paths() {
                    this.open_path(path.clone(), cx);
                }
                this.focus_active(window, cx);
                cx.notify();
            }))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(theme::chrome_bg()))
            .text_color(rgb(theme::text()))
            .children((!self.zen_mode).then(|| self.render_menu_bar(window, cx)))
            .children((!self.zen_mode).then(|| self.render_toolbar(cx)))
            .children((!self.zen_mode).then(|| self.render_tab_bar(cx)))
            .children(external_change_callout)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .children(folder_panel)
                    .child(self.render_editor_area(cx))
                    .children(outline_panel)
                    .children(document_map),
            )
            .children((!self.zen_mode).then_some(fif_panel).flatten())
            .children((!self.zen_mode).then_some(find_panel).flatten())
            .children((!self.zen_mode).then(|| self.render_status_bar(cx)))
            .children(status_menu)
            .children(menu_dropdown)
            .children(goto_dialog)
            .children(settings_dialog)
            .children(settings_picker)
            .children(column_dialog)
            .children(compare_dialog)
            .children(macro_name_dialog)
            .children(macro_manage_dialog)
            .children(ui_lang_dialog)
            .children(udl_dialog)
            .children(stats_dialog)
            .children(run_dialog)
            .children(keys_dialog)
            .children(print_dialog)
            .children(print_preview)
            .children(about_dialog)
            .children(style_dialog)
            .children(remote_dialog)
            .children(char_dialog)
            .children(dialog)
    }
}

/// Whether the OS window appearance is currently dark.
fn system_is_dark(cx: &App) -> bool {
    matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

/// Load the UI localization from the config directory, or fall back to English.
fn load_localization(config: &Config) -> npp_core::Localization {
    if !config.lang.is_empty() {
        return npp_core::Localization::load_named(&config.lang);
    }
    // Legacy single-file override.
    let path = npp_core::Config::config_dir().join("lang.json");
    npp_core::Localization::load(path).unwrap_or_else(|_| npp_core::Localization::english())
}

pub fn run(files: Vec<PathBuf>) {
    // IPC: start listening for files from secondary instances.
    {
        let config = Config::load();
        if !config.multi_instance {
            npp_core::ipc::start_server(
                &npp_core::Config::config_dir(),
                Box::new(move |paths| {
                    let mut q = IPC_QUEUE.lock().unwrap_or_else(|e| e.into_inner());
                    q.extend(paths);
                }),
            );
        }
    }

    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let config = Config::load();
            let text_system = cx.text_system();
            fonts::init_fonts(text_system);
            register_key_bindings(cx, &config.keybindings);
            let bounds = Bounds::centered(None, size(px(1100.0), px(720.0)), cx);
            let opening = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                move |_window, cx| cx.new(move |cx| NotepadApp::new(cx, files)),
            );

            cx.spawn(async move |cx| {
                let window = opening.await?;
                cx.update(|cx| {
                    let _ = window.update(cx, |app, window, cx| {
                        app.focus_active(window, cx);
                        app.observe_system_appearance(window, cx);
                    });
                    cx.activate(true);
                });
                Ok::<(), anyhow::Error>(())
            })
            .detach_and_log_err(cx);
        });
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_x_accounts_for_wide_labels() {
        // Latin labels advance ~7.2px per char; full-width (CJK) ~14.4px.
        assert!((menu_label_width("File") - 4.0 * 7.2).abs() < 0.01);
        assert!((menu_label_width("ファイル") - 4.0 * 14.4).abs() < 0.01);
        // `menu_x` returns the offset before the requested menu.
        let labels = ["File", "Edit", "Search"];
        assert!((menu_x(0, &labels) - 8.0).abs() < 0.01);
        let expected = 8.0 + menu_label_width("File") + 14.0;
        assert!((menu_x(1, &labels) - expected).abs() < 0.01);
    }
}
