//! Root application view: menu bar, tab bar, editor and status bar.

use std::path::PathBuf;

use gpui::{
    App, AppContext, Bounds, ClickEvent, Context, ExternalPaths, FocusHandle, Focusable,
    KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent, QuitMode, Render, Subscription,
    Window, WindowAppearance, WindowBounds, WindowOptions, actions, div, prelude::*, px, relative,
    rgb, rgba, size, uniform_list,
};
use gpui_platform::application;
use npp_core::config::ThemeMode;
use npp_core::{Config, Direction, Encoding, Eol, Language, LanguageTable, SearchOptions};
use npp_editor::EditorState;

use crate::editor_view::{self, EditorView};
use crate::fonts;
use crate::text_input::{self, TextInput};
use crate::theme;

/// IPC queue: file paths received from secondary instances.
/// Global clipboard history (max 30 entries).
pub(crate) static CLIP_HISTORY: std::sync::Mutex<std::collections::VecDeque<String>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

static IPC_QUEUE: std::sync::LazyLock<std::sync::Mutex<Vec<std::path::PathBuf>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(Vec::new()));

actions!(
    notepad,
    [
        NewTab,
        OpenFile,
        SaveFile,
        SaveFileAs,
        Print,
        CloseTab,
        QuitApp,
        NextTab,
        PrevTab,
        OpenFind,
        OpenReplace,
        OpenGoToLine,
        FindNext,
        FindPrev,
        ConfirmGoToLine,
        ConfirmSaveMacro,
        ToggleFullScreen,
        OpenFindInFiles,
        RunCommand,
        ClosePanel,
        OpenSettings,
        ToggleSplit,
        ToggleOutline,
        OpenColumnEditor,
        MacroRecord,
        MacroPlay,
        CompareFiles,
        ToggleDocumentMap,
        OpenWorkspace,
        SaveWorkspace,
        NavigateBack,
        NavigateForward,
    ]
);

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

/// Commands whose key binding can be changed in the UI: `(id, label key, default)`.
const REBINDABLE_KEYS: &[(&str, &str, &str)] = &[
    ("new", "menu.new", "ctrl-n"),
    ("open", "menu.open", "ctrl-o"),
    ("save", "menu.save", "ctrl-s"),
    ("save_as", "menu.save_as", "ctrl-shift-s"),
    ("close_tab", "menu.close_tab", "ctrl-w"),
    ("quit", "menu.exit", "ctrl-q"),
    ("find", "menu.find", "ctrl-f"),
    ("replace", "menu.replace", "ctrl-h"),
    ("goto", "menu.goto", "ctrl-g"),
    ("settings", "menu.settings_item", "ctrl-,"),
    ("split", "menu.split", "ctrl-\\"),
    ("outline", "menu.function_list", "ctrl-shift-o"),
    ("document_map", "menu.document_map", "ctrl-shift-m"),
    ("column_editor", "menu.column_editor", "alt-c"),
    ("macro_record", "menu.macro_record", "ctrl-shift-r"),
    ("macro_play", "menu.macro_play", "ctrl-shift-p"),
    ("compare", "menu.compare", "alt-d"),
    ("find_next", "menu.find_next", "f3"),
    ("find_prev", "menu.find_prev", "shift-f3"),
];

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

/// A command runnable from a menu.
#[derive(Clone, PartialEq, Eq)]
#[allow(dead_code)]
enum MenuCommand {
    New,
    Open,
    Save,
    SaveAs,
    CloseTab,
    NextTab,
    PrevTab,
    Quit,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    DuplicateLine,
    DeleteLine,
    MoveLineUp,
    MoveLineDown,
    Indent,
    Unindent,
    Find,
    Replace,
    FindNext,
    FindPrev,
    GoToLine,
    ToggleBookmark,
    NextBookmark,
    PrevBookmark,
    ClearBookmarks,
    NextChange,
    PrevChange,
    ClearChangeHistory,
    /// Open the document statistics dialog.
    DocStatistics,
    MarkAll,
    ClearMarks,
    SaveMacro,
    PlayMacro(usize),
    ManageMacros,
    OpenRecent(usize),
    ClearRecent,
    UiLanguage,
    KeyBindings,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleTabPin,
    CycleTabColor,
    Print,
    PrintPreview,
    /// Activate the tab at this index (Window menu).
    ActivateTab(usize),
    /// Open the About dialog.
    About,
    /// Toggle word wrap for the active document.
    ToggleWordWrap,
    /// Toggle the line-number gutter for the active document.
    ToggleLineNumbers,
    ToggleShowWhitespace,
    ToggleShowEol,
    /// Toggle the split-pane Markdown preview.
    ToggleMarkdownPreview,
    /// Toggle OS full screen.
    FullScreen,
    /// Toggle distraction-free mode.
    DistractionFree,
    /// Minimize the window.
    MinimizeWindow,
    /// Toggle maximize / restore for the window.
    MaximizeWindow,
    /// Close the window.
    CloseWindow,
    /// Open the Find in Files panel.
    FindInFiles,
    /// Open a folder in the tree panel.
    OpenFolder,
    /// Toggle the folder tree panel.
    ToggleFolderPanel,
    /// Open the Style Configurator.
    StyleConfigurator,
    CharPanel,
    RemotePanel,
    /// Open the User Defined Language manager.
    UdlManager,
    ToggleSplit,
    ToggleOutline,
    ToggleDocumentMap,
    ColumnEditor,
    MacroRecord,
    MacroPlay,
    Compare,
    Settings,
    Eol(Eol),
    Encoding(Encoding),
    Language(Language),
    /// A greyed-out, non-clickable entry.
    Disabled,
    /// A horizontal separator line.
    Separator,
    /// A plugin command `(plugin_name, command_id)`.
    /// Open a workspace file.
    OpenWorkspace,
    /// Save the current session as a workspace.
    SaveWorkspace,
    Plugin(String, String),
    /// Open the Run dialog.
    Run,
}

/// Which find-panel history dropdown is open.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HistoryKind {
    Find,
    Replace,
}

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
                    let len = state.char_len();
                    state.replace_chars(0, len, &text);
                    EditorView::new(state, cx)
                });
                let untitled_id = self.next_untitled;
                self.next_untitled += 1;
                self.push_tab(view, untitled_id, cx);
            }
            recovered += 1;
        }
        if recovered > 0 {
            let _ = self.backups.clear();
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
                self.status_message = Some(format!("Saved {}", target.display()));
                if self.external_change.as_deref() == Some(target.as_path()) {
                    self.external_change = None;
                }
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
        match std::fs::write(&path, &pdf) {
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

    fn confirm_save_and_close(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.save_tab(index, false, cx) {
            self.pending_close = None;
            self.close_tab(index, window, cx);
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
        let ws = match npp_core::workspace::Workspace::load_from(&path) {
            Ok(ws) => ws,
            Err(e) => {
                self.status_message = Some(format!("Failed to load workspace: {e}"));
                return;
            }
        };
        // Close existing tabs and load workspace files.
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
                    div()
                        .id(("tab-close", i))
                        .flex()
                        .items_center()
                        .h(px(30.0))
                        .px(px(6.0))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::hover_bg())))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.request_close_tab(i, window, cx)
                        }))
                        .child("×"),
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
        let (mut text, file_name, language, selection) = {
            let v = view.read(cx);
            let sel = if v.state.has_selection() {
                Some(v.state.selected_text())
            } else {
                None
            };
            (
                v.state.text(),
                v.state.file_name(),
                v.state.language().name().to_string(),
                sel,
            )
        };
        let builtin_ok = {
            let mut pctx = npp_plugin::PluginContext {
                text: &mut text,
                file_name,
                language,
                selection,
            };
            self.plugins.run(plugin, command, &mut pctx).is_ok()
        };
        let new_text = if builtin_ok {
            Some(text)
        } else {
            // Fall back to a dynamically loaded plugin.
            self.dynamic_plugins.run(plugin, command, &text)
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
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .child(
                div()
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
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .child(
                div()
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
                        toggle_chip(
                            if number { "On" } else { "Off" },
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
                                    div()
                                        .id(("outline-item", i))
                                        .w_full()
                                        .px(px(8.0))
                                        .py(px(2.0))
                                        .whitespace_nowrap()
                                        .truncate()
                                        .cursor_pointer()
                                        .hover(|style| style.bg(rgb(theme::hover_bg())))
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, window, cx| {
                                                this.goto_line(line, window, cx);
                                            },
                                        ))
                                        .child(format!("{marker} {}", entry.name)),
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

    fn run_menu_command(&mut self, cmd: MenuCommand, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = None;
        match cmd {
            MenuCommand::New => self.on_new_tab(&NewTab, window, cx),
            MenuCommand::Open => self.on_open_file(&OpenFile, window, cx),
            MenuCommand::Save => self.on_save_file(&SaveFile, window, cx),
            MenuCommand::SaveAs => self.on_save_file_as(&SaveFileAs, window, cx),
            MenuCommand::CloseTab => self.on_close_tab(&CloseTab, window, cx),
            MenuCommand::NextTab => self.on_next_tab(&NextTab, window, cx),
            MenuCommand::PrevTab => self.on_prev_tab(&PrevTab, window, cx),
            MenuCommand::Quit => cx.quit(),
            MenuCommand::Undo => window.dispatch_action(Box::new(editor_view::Undo), cx),
            MenuCommand::Redo => window.dispatch_action(Box::new(editor_view::Redo), cx),
            MenuCommand::Cut => window.dispatch_action(Box::new(editor_view::Cut), cx),
            MenuCommand::Copy => window.dispatch_action(Box::new(editor_view::Copy), cx),
            MenuCommand::Paste => window.dispatch_action(Box::new(editor_view::Paste), cx),
            MenuCommand::SelectAll => {
                window.dispatch_action(Box::new(editor_view::SelectAll), cx);
            }
            MenuCommand::DuplicateLine => {
                window.dispatch_action(Box::new(editor_view::DuplicateLine), cx);
            }
            MenuCommand::DeleteLine => {
                window.dispatch_action(Box::new(editor_view::DeleteLine), cx);
            }
            MenuCommand::MoveLineUp => {
                window.dispatch_action(Box::new(editor_view::MoveLineUp), cx);
            }
            MenuCommand::MoveLineDown => {
                window.dispatch_action(Box::new(editor_view::MoveLineDown), cx);
            }
            MenuCommand::Indent => window.dispatch_action(Box::new(editor_view::Tab), cx),
            MenuCommand::Unindent => window.dispatch_action(Box::new(editor_view::Unindent), cx),
            MenuCommand::Find => self.on_open_find(&OpenFind, window, cx),
            MenuCommand::Replace => self.on_open_replace(&OpenReplace, window, cx),
            MenuCommand::FindNext => self.on_find_next(&FindNext, window, cx),
            MenuCommand::FindPrev => self.on_find_prev(&FindPrev, window, cx),
            MenuCommand::GoToLine => self.on_open_goto_line(&OpenGoToLine, window, cx),
            MenuCommand::ToggleBookmark => {
                window.dispatch_action(Box::new(editor_view::ToggleBookmark), cx)
            }
            MenuCommand::NextBookmark => {
                window.dispatch_action(Box::new(editor_view::NextBookmark), cx)
            }
            MenuCommand::PrevBookmark => {
                window.dispatch_action(Box::new(editor_view::PrevBookmark), cx)
            }
            MenuCommand::ClearBookmarks => {
                window.dispatch_action(Box::new(editor_view::ClearBookmarks), cx)
            }
            MenuCommand::NextChange => {
                window.dispatch_action(Box::new(editor_view::NextChange), cx)
            }
            MenuCommand::PrevChange => {
                window.dispatch_action(Box::new(editor_view::PrevChange), cx)
            }
            MenuCommand::ClearChangeHistory => {
                window.dispatch_action(Box::new(editor_view::ClearChangeHistory), cx)
            }
            MenuCommand::DocStatistics => {
                self.stats_open = true;
                cx.notify();
            }
            MenuCommand::MarkAll => self.do_mark_all(cx),
            MenuCommand::ClearMarks => self.do_clear_marks(cx),
            MenuCommand::SaveMacro => self.on_open_save_macro(window, cx),
            MenuCommand::PlayMacro(index) => self.play_named_macro(index, window, cx),
            MenuCommand::ManageMacros => {
                self.macro_manage_open = true;
                cx.notify();
            }
            MenuCommand::OpenRecent(index) => {
                if let Some(path) = self.config.recent_files.get(index).cloned() {
                    self.open_path(path, cx);
                }
            }
            MenuCommand::ClearRecent => {
                self.config.recent_files.clear();
                let _ = self.config.save();
                self.status_message = Some("Recent files cleared".to_string());
                cx.notify();
            }
            MenuCommand::UiLanguage => {
                self.ui_lang_open = true;
                cx.notify();
            }
            MenuCommand::KeyBindings => {
                self.keys_open = true;
                self.keys_selected = None;
                cx.notify();
            }
            MenuCommand::ZoomIn => window.dispatch_action(Box::new(editor_view::ZoomIn), cx),
            MenuCommand::ZoomOut => window.dispatch_action(Box::new(editor_view::ZoomOut), cx),
            MenuCommand::ZoomReset => window.dispatch_action(Box::new(editor_view::ZoomReset), cx),
            MenuCommand::ToggleTabPin => self.toggle_tab_pin(cx),
            MenuCommand::CycleTabColor => self.cycle_tab_color(cx),
            MenuCommand::Print => self.print_active(cx),
            MenuCommand::PrintPreview => self.preview_print(cx),
            MenuCommand::OpenWorkspace => self.on_open_workspace(window, cx),
            MenuCommand::SaveWorkspace => self.on_save_workspace(window, cx),
            MenuCommand::Run => {
                self.run_open = true;
                window.focus(&self.run_command.focus_handle(cx), cx);
            }
            MenuCommand::ActivateTab(i) => self.activate_tab(i, window, cx),
            MenuCommand::StyleConfigurator => {
                self.style_dialog_open = true;
                self.style_selected = None;
                cx.notify();
            }
            MenuCommand::OpenFolder => {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.folder_expanded.clear();
                    self.folder_expanded.insert(dir.clone());
                    self.folder_root = Some(dir);
                    self.folder_open = true;
                }
                cx.notify();
            }
            MenuCommand::ToggleFolderPanel => {
                self.folder_open = !self.folder_open;
                cx.notify();
            }
            MenuCommand::RemotePanel => {
                self.remote_open = !self.remote_open;
                cx.notify();
            }
            MenuCommand::UdlManager => {
                self.udl_manager_open = true;
                self.udl_status.clear();
                self.reload_udl_table(cx);
                cx.notify();
            }
            MenuCommand::CharPanel => {
                self.char_panel_open = !self.char_panel_open;
                if self.char_panel_open {
                    let h = CLIP_HISTORY.lock().unwrap();
                    self.clipboard_history = h.iter().cloned().collect();
                }
                cx.notify();
            }
            MenuCommand::FindInFiles => {
                self.fif_open = true;
                self.fif_results.clear();
                self.fif_status.clear();
                let dir = self
                    .tabs
                    .get(self.active_index())
                    .and_then(|tab| tab.view.read(cx).state.path().map(|p| p.to_path_buf()))
                    .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                    .map(|d| d.to_string_lossy().to_string())
                    .unwrap_or_default();
                if !dir.is_empty() {
                    self.fif_dir_input
                        .update(cx, |input, cx| input.set_value(dir, cx));
                }
                cx.notify();
            }
            MenuCommand::MinimizeWindow => window.minimize_window(),
            MenuCommand::MaximizeWindow => window.zoom_window(),
            MenuCommand::CloseWindow => window.remove_window(),
            MenuCommand::FullScreen => window.toggle_fullscreen(),
            MenuCommand::DistractionFree => {
                self.zen_mode = !self.zen_mode;
            }
            MenuCommand::About => {
                self.about_open = true;
                cx.notify();
            }
            MenuCommand::ToggleWordWrap => {
                if let Some(view) = self.tabs.get(self.active_index()).map(|t| t.view.clone()) {
                    let on = !view.read(cx).word_wrap();
                    view.update(cx, |v, cx| v.set_word_wrap(on, cx));
                    self.config.word_wrap = on;
                    let _ = self.config.save();
                }
            }
            MenuCommand::ToggleLineNumbers => {
                if let Some(view) = self.tabs.get(self.active_index()).map(|t| t.view.clone()) {
                    let on = !view.read(cx).show_line_numbers();
                    view.update(cx, |v, cx| v.set_show_line_numbers(on, cx));
                    self.config.show_line_numbers = on;
                    let _ = self.config.save();
                }
            }
            MenuCommand::ToggleMarkdownPreview => {
                if let Some(view) = self.tabs.get(self.active_index()).map(|t| t.view.clone()) {
                    let on = !view.read(cx).markdown_preview();
                    view.update(cx, |v, cx| v.set_markdown_preview(on, cx));
                }
            }
            MenuCommand::ToggleShowWhitespace => {
                self.config.show_whitespace = !self.config.show_whitespace;
                let (ws, eol) = (self.config.show_whitespace, self.config.show_eol);
                let views: Vec<_> = self.tabs.iter().map(|t| t.view.clone()).collect();
                for view in views {
                    view.update(cx, |v, cx| v.set_show_whitespace(ws, eol, cx));
                }
                let _ = self.config.save();
            }
            MenuCommand::ToggleShowEol => {
                self.config.show_eol = !self.config.show_eol;
                let (ws, eol) = (self.config.show_whitespace, self.config.show_eol);
                let views: Vec<_> = self.tabs.iter().map(|t| t.view.clone()).collect();
                for view in views {
                    view.update(cx, |v, cx| v.set_show_whitespace(ws, eol, cx));
                }
                let _ = self.config.save();
            }
            MenuCommand::ToggleSplit => self.toggle_split(window, cx),
            MenuCommand::ToggleOutline => self.outline_open = !self.outline_open,
            MenuCommand::ToggleDocumentMap => self.document_map_open = !self.document_map_open,
            MenuCommand::ColumnEditor => self.on_open_column_editor(&OpenColumnEditor, window, cx),
            MenuCommand::MacroRecord => self.macro_toggle_recording(cx),
            MenuCommand::MacroPlay => self.macro_play(window, cx),
            MenuCommand::Compare => self.on_compare(&CompareFiles, window, cx),
            MenuCommand::Plugin(plugin, command) => self.run_plugin(&plugin, &command, cx),
            MenuCommand::Settings => self.open_settings(cx),
            MenuCommand::Eol(eol) => self.apply_eol(eol, cx),
            MenuCommand::Encoding(encoding) => self.apply_encoding(encoding, cx),
            MenuCommand::Language(language) => self.apply_language(language, cx),
            MenuCommand::Disabled => {}
            MenuCommand::Separator => {}
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Whether a menu command should show a check mark.
    fn menu_checked(&self, cmd: &MenuCommand, cx: &Context<Self>) -> bool {
        match cmd {
            MenuCommand::ToggleOutline => return self.outline_open,
            MenuCommand::ToggleDocumentMap => return self.document_map_open,
            MenuCommand::ToggleSplit => return self.split_open,
            MenuCommand::CharPanel => return self.char_panel_open,
            MenuCommand::ToggleTabPin => {
                return self
                    .tabs
                    .get(self.active_index())
                    .map(|t| t.pinned)
                    .unwrap_or(false);
            }
            MenuCommand::ToggleWordWrap => {
                return self
                    .tabs
                    .get(self.active_index())
                    .map(|t| t.view.read(cx).word_wrap())
                    .unwrap_or(false);
            }
            MenuCommand::ToggleLineNumbers => {
                return self
                    .tabs
                    .get(self.active_index())
                    .map(|t| t.view.read(cx).show_line_numbers())
                    .unwrap_or(false);
            }
            MenuCommand::ToggleShowWhitespace => return self.config.show_whitespace,
            MenuCommand::ToggleShowEol => return self.config.show_eol,
            MenuCommand::ToggleMarkdownPreview => {
                return self
                    .tabs
                    .get(self.active_index())
                    .map(|t| t.view.read(cx).markdown_preview())
                    .unwrap_or(false);
            }
            _ => {}
        }
        let Some(tab) = self.tabs.get(self.active_index()) else {
            return false;
        };
        let view = tab.view.read(cx);
        match cmd {
            MenuCommand::Eol(e) => view.state.eol() == *e,
            MenuCommand::Encoding(enc) => view.state.encoding() == *enc,
            MenuCommand::Language(lang) => view.state.language() == *lang,
            _ => false,
        }
    }

    fn render_menu_dropdown(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        type Row = (MenuCommand, String, &'static str);
        let rows: Vec<Row> = match index {
            0 => {
                let mut items = vec![
                    (
                        MenuCommand::New,
                        self.loc.get("menu.new").to_string(),
                        "Ctrl+N",
                    ),
                    (
                        MenuCommand::Open,
                        self.loc.get("menu.open").to_string(),
                        "Ctrl+O",
                    ),
                    (
                        MenuCommand::Save,
                        self.loc.get("menu.save").to_string(),
                        "Ctrl+S",
                    ),
                    (
                        MenuCommand::SaveAs,
                        self.loc.get("menu.save_as").to_string(),
                        "Ctrl+Shift+S",
                    ),
                    (
                        MenuCommand::Print,
                        self.loc.get("menu.print").to_string(),
                        "Ctrl+P",
                    ),
                    (
                        MenuCommand::PrintPreview,
                        self.loc.get("menu.print_preview").to_string(),
                        "",
                    ),
                    (MenuCommand::Separator, String::new(), ""),
                    (
                        MenuCommand::OpenWorkspace,
                        self.loc.get("menu.open_workspace").to_string(),
                        "",
                    ),
                    (
                        MenuCommand::SaveWorkspace,
                        self.loc.get("menu.save_workspace").to_string(),
                        "",
                    ),
                    (
                        MenuCommand::CloseTab,
                        self.loc.get("menu.close_tab").to_string(),
                        "Ctrl+W",
                    ),
                    (MenuCommand::Separator, String::new(), ""),
                    (
                        MenuCommand::Quit,
                        self.loc.get("menu.exit").to_string(),
                        "Ctrl+Q",
                    ),
                ];
                if !self.config.recent_files.is_empty() {
                    items.push((
                        MenuCommand::Disabled,
                        self.loc.get("menu.recent_files").to_string(),
                        "",
                    ));
                    for (i, path) in self.config.recent_files.iter().enumerate() {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| path.display().to_string());
                        items.push((MenuCommand::OpenRecent(i), name, ""));
                    }
                    items.push((
                        MenuCommand::ClearRecent,
                        self.loc.get("menu.clear_recent").to_string(),
                        "",
                    ));
                }
                items
            }
            1 => vec![
                (
                    MenuCommand::Undo,
                    self.loc.get("menu.undo").to_string(),
                    "Ctrl+Z",
                ),
                (
                    MenuCommand::Redo,
                    self.loc.get("menu.redo").to_string(),
                    "Ctrl+Y",
                ),
                (
                    MenuCommand::Cut,
                    self.loc.get("menu.cut").to_string(),
                    "Ctrl+X",
                ),
                (
                    MenuCommand::Copy,
                    self.loc.get("menu.copy").to_string(),
                    "Ctrl+C",
                ),
                (
                    MenuCommand::Paste,
                    self.loc.get("menu.paste").to_string(),
                    "Ctrl+V",
                ),
                (
                    MenuCommand::SelectAll,
                    self.loc.get("menu.select_all").to_string(),
                    "Ctrl+A",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::DuplicateLine,
                    self.loc.get("menu.duplicate_line").to_string(),
                    "Ctrl+D",
                ),
                (
                    MenuCommand::DeleteLine,
                    self.loc.get("menu.delete_line").to_string(),
                    "Ctrl+L",
                ),
                (
                    MenuCommand::MoveLineUp,
                    self.loc.get("menu.move_line_up").to_string(),
                    "Ctrl+Shift+Up",
                ),
                (
                    MenuCommand::MoveLineDown,
                    self.loc.get("menu.move_line_down").to_string(),
                    "Ctrl+Shift+Down",
                ),
                (
                    MenuCommand::Indent,
                    self.loc.get("menu.indent").to_string(),
                    "Tab",
                ),
                (
                    MenuCommand::Unindent,
                    self.loc.get("menu.unindent").to_string(),
                    "Shift+Tab",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::Eol(Eol::Lf),
                    self.loc.get("menu.eol_lf").to_string(),
                    "",
                ),
                (
                    MenuCommand::Eol(Eol::CrLf),
                    self.loc.get("menu.eol_crlf").to_string(),
                    "",
                ),
                (
                    MenuCommand::Eol(Eol::Cr),
                    self.loc.get("menu.eol_cr").to_string(),
                    "",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::ColumnEditor,
                    self.loc.get("menu.column_editor").to_string(),
                    "Alt+C",
                ),
            ],
            2 => vec![
                (
                    MenuCommand::Find,
                    self.loc.get("menu.find").to_string(),
                    "Ctrl+F",
                ),
                (
                    MenuCommand::Replace,
                    self.loc.get("menu.replace").to_string(),
                    "Ctrl+H",
                ),
                (
                    MenuCommand::FindNext,
                    self.loc.get("menu.find_next").to_string(),
                    "F3",
                ),
                (
                    MenuCommand::FindPrev,
                    self.loc.get("menu.find_prev").to_string(),
                    "Shift+F3",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::FindInFiles,
                    self.loc.get("menu.find_in_files").to_string(),
                    "Ctrl+Shift+F",
                ),
                (
                    MenuCommand::GoToLine,
                    self.loc.get("menu.goto").to_string(),
                    "Ctrl+G",
                ),
                (
                    MenuCommand::ToggleBookmark,
                    self.loc.get("menu.toggle_bookmark").to_string(),
                    "Ctrl+F2",
                ),
                (
                    MenuCommand::NextBookmark,
                    self.loc.get("menu.next_bookmark").to_string(),
                    "F2",
                ),
                (
                    MenuCommand::PrevBookmark,
                    self.loc.get("menu.prev_bookmark").to_string(),
                    "Shift+F2",
                ),
                (
                    MenuCommand::ClearBookmarks,
                    self.loc.get("menu.clear_bookmarks").to_string(),
                    "",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::NextChange,
                    self.loc.get("menu.next_change").to_string(),
                    "",
                ),
                (
                    MenuCommand::PrevChange,
                    self.loc.get("menu.prev_change").to_string(),
                    "",
                ),
                (
                    MenuCommand::ClearChangeHistory,
                    self.loc.get("menu.clear_change_history").to_string(),
                    "",
                ),
                (
                    MenuCommand::MarkAll,
                    self.loc.get("menu.mark_all").to_string(),
                    "",
                ),
                (
                    MenuCommand::ClearMarks,
                    self.loc.get("menu.clear_marks").to_string(),
                    "",
                ),
            ],
            3 => vec![
                (
                    MenuCommand::OpenFolder,
                    self.loc.get("menu.open_folder").to_string(),
                    "",
                ),
                (
                    MenuCommand::ToggleFolderPanel,
                    self.loc.get("menu.folder_panel").to_string(),
                    "",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::FullScreen,
                    self.loc.get("menu.full_screen").to_string(),
                    "F11",
                ),
                (
                    MenuCommand::DistractionFree,
                    self.loc.get("menu.distraction_free").to_string(),
                    "",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::ToggleWordWrap,
                    self.loc.get("menu.word_wrap").to_string(),
                    "",
                ),
                (
                    MenuCommand::ToggleLineNumbers,
                    self.loc.get("menu.line_numbers").to_string(),
                    "",
                ),
                (
                    MenuCommand::ToggleShowWhitespace,
                    self.loc.get("menu.show_whitespace").to_string(),
                    "",
                ),
                (
                    MenuCommand::ToggleShowEol,
                    self.loc.get("menu.show_eol").to_string(),
                    "",
                ),
                (
                    MenuCommand::ToggleMarkdownPreview,
                    self.loc.get("menu.markdown_preview").to_string(),
                    "Alt+P",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::ToggleSplit,
                    self.loc.get("menu.split").to_string(),
                    "Ctrl+\\",
                ),
                (
                    MenuCommand::ToggleOutline,
                    self.loc.get("menu.function_list").to_string(),
                    "Ctrl+Shift+O",
                ),
                (
                    MenuCommand::ToggleDocumentMap,
                    self.loc.get("menu.document_map").to_string(),
                    "Ctrl+Shift+M",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::ZoomIn,
                    self.loc.get("menu.zoom_in").to_string(),
                    "Ctrl+=",
                ),
                (
                    MenuCommand::ZoomOut,
                    self.loc.get("menu.zoom_out").to_string(),
                    "Ctrl+-",
                ),
                (
                    MenuCommand::ZoomReset,
                    self.loc.get("menu.zoom_reset").to_string(),
                    "Ctrl+0",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::ToggleTabPin,
                    self.loc.get("menu.tab_pin").to_string(),
                    "",
                ),
                (
                    MenuCommand::CycleTabColor,
                    self.loc.get("menu.tab_color").to_string(),
                    "",
                ),
            ],
            4 => {
                let mut v: Vec<Row> = vec![
                    (MenuCommand::Encoding(Encoding::Ansi), "ANSI".into(), ""),
                    (MenuCommand::Encoding(Encoding::Utf8), "UTF-8".into(), ""),
                    (
                        MenuCommand::Encoding(Encoding::Utf8Bom),
                        "UTF-8-BOM".into(),
                        "",
                    ),
                    (
                        MenuCommand::Encoding(Encoding::Utf16Be),
                        "UTF-16 BE BOM".into(),
                        "",
                    ),
                    (
                        MenuCommand::Encoding(Encoding::Utf16Le),
                        "UTF-16 LE BOM".into(),
                        "",
                    ),
                ];
                v.extend(npp_core::CODE_PAGES.iter().map(|info| {
                    (
                        MenuCommand::Encoding(Encoding::CodePage(info.code_page)),
                        info.label.to_string(),
                        "",
                    )
                }));
                v.extend(npp_core::oem::OEM_PAGES.iter().map(|page| {
                    (
                        MenuCommand::Encoding(Encoding::CodePage(page.code_page)),
                        page.label.to_string(),
                        "",
                    )
                }));
                v
            }
            5 => {
                let mut v: Vec<Row> = LanguageTable::embedded()
                    .all()
                    .iter()
                    .map(|def| {
                        (
                            MenuCommand::Language(Language::from_name(&def.name)),
                            def.short_name.clone(),
                            "",
                        )
                    })
                    .collect();
                v.push((MenuCommand::Separator, String::new(), ""));
                v.push((
                    MenuCommand::UdlManager,
                    self.loc.get("menu.define_language").to_string(),
                    "",
                ));
                v
            }
            6 => vec![
                (
                    MenuCommand::Settings,
                    self.loc.get("menu.settings_item").to_string(),
                    "Ctrl+,",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::UiLanguage,
                    self.loc.get("menu.ui_language").to_string(),
                    "",
                ),
                (
                    MenuCommand::KeyBindings,
                    self.loc.get("menu.key_bindings").to_string(),
                    "",
                ),
                (
                    MenuCommand::StyleConfigurator,
                    self.loc.get("menu.style_configurator").to_string(),
                    "",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::DocStatistics,
                    self.loc.get("menu.doc_statistics").to_string(),
                    "",
                ),
            ],
            9 => vec![(
                MenuCommand::Run,
                self.loc.get("menu.run_item").to_string(),
                "F5",
            )],
            10 => {
                let mut items: Vec<Row> = Vec::new();
                // Group built-in plugins by name
                let mut by_plugin: std::collections::BTreeMap<String, Vec<(String, String)>> =
                    std::collections::BTreeMap::new();
                for (plugin, command, label) in self.plugins.commands() {
                    by_plugin
                        .entry(plugin.clone())
                        .or_default()
                        .push((command, label));
                }
                for (i, (plugin, cmds)) in by_plugin.iter().enumerate() {
                    if i > 0 {
                        items.push((MenuCommand::Separator, String::new(), ""));
                    }
                    items.push((MenuCommand::Disabled, plugin.clone(), ""));
                    for (cmd, label) in cmds {
                        items.push((
                            MenuCommand::Plugin(plugin.clone(), cmd.clone()),
                            format!("  {label}"),
                            "",
                        ));
                    }
                }
                // Dynamic plugins
                let mut dyn_by_plugin: std::collections::BTreeMap<String, Vec<(String, String)>> =
                    std::collections::BTreeMap::new();
                for (plugin, command, label) in self.dynamic_plugins.commands() {
                    dyn_by_plugin
                        .entry(plugin)
                        .or_default()
                        .push((command, label));
                }
                if !by_plugin.is_empty() && !dyn_by_plugin.is_empty() {
                    items.push((MenuCommand::Separator, String::new(), ""));
                }
                for (plugin, cmds) in &dyn_by_plugin {
                    items.push((MenuCommand::Disabled, plugin.clone(), ""));
                    for (cmd, label) in cmds {
                        items.push((
                            MenuCommand::Plugin(plugin.clone(), cmd.clone()),
                            format!("  {label}"),
                            "",
                        ));
                    }
                }
                if items.is_empty() {
                    items.push((
                        MenuCommand::Disabled,
                        self.loc.get("menu.not_implemented").to_string(),
                        "",
                    ));
                }
                items
            }
            8 => {
                let mut items = vec![
                    (
                        MenuCommand::MacroRecord,
                        self.loc.get("menu.macro_record").to_string(),
                        "Ctrl+Shift+R",
                    ),
                    (
                        MenuCommand::MacroPlay,
                        self.loc.get("menu.macro_play").to_string(),
                        "Ctrl+Shift+P",
                    ),
                    (MenuCommand::Separator, String::new(), ""),
                    (
                        MenuCommand::SaveMacro,
                        self.loc.get("menu.macro_save").to_string(),
                        "",
                    ),
                ];
                for (i, mac) in self.macros.iter().enumerate() {
                    items.push((MenuCommand::PlayMacro(i), mac.name.clone(), ""));
                }
                if !self.macros.is_empty() {
                    items.push((
                        MenuCommand::ManageMacros,
                        self.loc.get("menu.macro_manage").to_string(),
                        "",
                    ));
                }
                items
            }
            11 => {
                let maximize_label = if window.is_maximized() {
                    self.loc.get("menu.restore").to_string()
                } else {
                    self.loc.get("menu.maximize").to_string()
                };
                let mut items: Vec<Row> = vec![
                    (
                        MenuCommand::MinimizeWindow,
                        self.loc.get("menu.minimize").to_string(),
                        "",
                    ),
                    (MenuCommand::MaximizeWindow, maximize_label, ""),
                    (
                        MenuCommand::CloseWindow,
                        self.loc.get("menu.close_window").to_string(),
                        "",
                    ),
                    (MenuCommand::Separator, String::new(), ""),
                    (
                        MenuCommand::NextTab,
                        self.loc.get("menu.next_tab").to_string(),
                        "Ctrl+Tab",
                    ),
                    (
                        MenuCommand::PrevTab,
                        self.loc.get("menu.prev_tab").to_string(),
                        "Ctrl+Shift+Tab",
                    ),
                    (
                        MenuCommand::CloseTab,
                        self.loc.get("menu.close_tab").to_string(),
                        "Ctrl+W",
                    ),
                    (MenuCommand::Separator, String::new(), ""),
                ];
                for (i, tab) in self.tabs.iter().enumerate() {
                    let (name, dirty) = {
                        let v = tab.view.read(cx);
                        (
                            v.state
                                .file_name()
                                .unwrap_or_else(|| format!("new {}", tab.untitled_id)),
                            v.state.is_dirty(),
                        )
                    };
                    let pin = if tab.pinned { "◆ " } else { "" };
                    let dot = if dirty { " ●" } else { "" };
                    items.push((MenuCommand::ActivateTab(i), format!("{pin}{name}{dot}"), ""));
                }
                items
            }
            12 => vec![
                (
                    MenuCommand::About,
                    self.loc.get("menu.about").to_string(),
                    "",
                ),
                (
                    MenuCommand::Disabled,
                    self.loc.get("menu.porting_plan").to_string(),
                    "",
                ),
            ],
            _ => vec![(
                MenuCommand::Disabled,
                self.loc.get("menu.not_implemented").to_string(),
                "",
            )],
        };
        let rows = if index == 7 {
            vec![(
                MenuCommand::Compare,
                self.loc.get("menu.compare").to_string(),
                "Alt+D",
            )]
        } else {
            rows
        };

        let items: Vec<gpui::AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(i, (cmd, label, shortcut))| {
                if cmd == MenuCommand::Separator {
                    return div()
                        .w_full()
                        .h(px(1.0))
                        .my(px(3.0))
                        .bg(rgb(theme::chrome_border()))
                        .into_any_element();
                }
                let disabled = cmd == MenuCommand::Disabled;
                let checked = self.menu_checked(&cmd, cx);
                let fg = if disabled {
                    rgb(theme::text_muted())
                } else {
                    rgb(theme::text())
                };
                div()
                    .id(("menu-item", index * 100 + i))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded_md()
                    .text_color(fg)
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if cmd != MenuCommand::Disabled {
                            this.run_menu_command(cmd.clone(), window, cx);
                        }
                    }))
                    .child(div().w(px(12.0)).flex_shrink_0().child(if checked {
                        "✓"
                    } else {
                        ""
                    }))
                    .child(div().flex_1().min_w_0().child(label))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(theme::text_muted()))
                            .child(shortcut.to_string()),
                    )
                    .into_any_element()
            })
            .collect();

        let labels: Vec<&str> = MENU_KEYS.iter().map(|k| self.loc.get(k)).collect();
        div()
            .id("menu-dropdown")
            .absolute()
            .top(px(28.0))
            .left(px(menu_x(index, &labels)))
            .min_w(px(240.0))
            .max_h(px(560.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .p(px(4.0))
            .rounded_md()
            .bg(rgb(theme::surface()))
            .border_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .occlude()
            .children(items)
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
            .child(div().child(text))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(div().text_color(rgb(theme::text_muted())).child(message))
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

    // ---- settings dialog -------------------------------------------------

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_draft = self.config.clone();
        let font = self.settings_draft.font_name.clone();
        self.settings_font_input
            .update(cx, |input, cx| input.set_value(font, cx));
        let dir = self.settings_draft.default_dir.clone();
        self.settings_dir_input
            .update(cx, |input, cx| input.set_value(dir, cx));
        self.settings_picker = SettingsPicker::None;
        self.settings_open = true;
        self.status_menu = None;
        cx.notify();
    }

    fn cancel_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = false;
        self.settings_picker = SettingsPicker::None;
        self.focus_active(window, cx);
        cx.notify();
    }

    fn reset_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_draft = Config::default();
        let font = self.settings_draft.font_name.clone();
        self.settings_font_input
            .update(cx, |input, cx| input.set_value(font, cx));
        self.settings_dir_input
            .update(cx, |input, cx| input.set_value(String::new(), cx));
        cx.notify();
    }

    fn apply_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_draft.font_name = self.settings_font_input.read(cx).value().to_string();
        self.settings_draft.default_dir = self.settings_dir_input.read(cx).value().to_string();
        self.config = self.settings_draft.clone();
        let saved = self.config.save();
        self.sync_theme(cx);
        self.apply_config_to_all_tabs(cx);
        self.notify_theme_dependents(cx);
        self.settings_open = false;
        self.settings_picker = SettingsPicker::None;
        self.status_message = Some(match saved {
            Ok(()) => "Settings saved".to_string(),
            Err(err) => format!("Settings applied but not saved: {err}"),
        });
        self.focus_active(window, cx);
        cx.refresh_windows();
        cx.notify();
    }

    /// Resolve the configured theme against the current OS appearance.
    fn sync_theme(&self, cx: &Context<Self>) {
        theme::apply(self.config.theme, system_is_dark(cx));
    }

    /// Re-render child entities that read the global palette directly.
    fn notify_theme_dependents(&mut self, cx: &mut Context<Self>) {
        let inputs = [
            self.find_input.clone(),
            self.replace_input.clone(),
            self.goto_input.clone(),
            self.settings_font_input.clone(),
            self.settings_dir_input.clone(),
            self.column_text_input.clone(),
            self.macro_name_input.clone(),
            self.run_command.clone(),
            self.fif_pattern_input.clone(),
            self.fif_dir_input.clone(),
            self.keys_input.clone(),
            self.style_color_input.clone(),
        ];
        for input in inputs {
            input.update(cx, |_, cx| cx.notify());
        }
    }

    /// Re-apply the theme when the OS switches between light and dark while
    /// the `System` theme is selected.
    fn observe_system_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sub = cx.observe_window_appearance(window, |this, _window, cx| {
            if this.config.theme == ThemeMode::System {
                this.sync_theme(cx);
                cx.refresh_windows();
                cx.notify();
            }
        });
        self.subscriptions.push(sub);
    }

    fn apply_config_to_all_tabs(&mut self, cx: &mut Context<Self>) {
        let tab_width = self.config.tab_width;
        let use_spaces = self.config.use_spaces;
        let auto_indent = self.config.auto_indent;
        let show_line_numbers = self.config.show_line_numbers;
        let word_wrap = self.config.word_wrap;
        let font_name = self.config.font_name.clone();
        let font_size = self.config.font_size;
        let highlight_active_line = self.config.highlight_active_line;
        let auto_completion = self.config.auto_completion;
        let backspace_unindent = self.config.backspace_unindent;
        let spell_check = self.config.spell_check;
        for tab in &self.tabs {
            tab.view.update(cx, |view, cx| {
                view.state.set_tab_width(tab_width);
                view.state.set_use_spaces(use_spaces);
                view.state.set_auto_indent(auto_indent);
                view.state.set_backspace_unindent(backspace_unindent);
                view.set_show_line_numbers(show_line_numbers, cx);
                view.set_word_wrap(word_wrap, cx);
                view.set_font(&font_name, font_size, cx);
                view.set_highlight_active_line(highlight_active_line, cx);
                view.set_auto_completion(auto_completion, cx);
                view.set_spell_check(spell_check, cx);
                view.set_show_whitespace(self.config.show_whitespace, self.config.show_eol, cx);
                view.set_auto_close(self.config.auto_close_brackets);
                view.set_scroll_beyond_last_line(self.config.scroll_beyond_last_line);
                view.set_edge_column(self.config.edge_column, cx);
            });
        }
    }

    fn on_open_settings(&mut self, _: &OpenSettings, _window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(cx);
    }

    fn on_toggle_split(&mut self, _: &ToggleSplit, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_split(window, cx);
    }

    fn apply_eol(&mut self, eol: Eol, cx: &mut Context<Self>) {
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            view.update(cx, |view, cx| {
                view.state.set_eol(eol);
                view.reveal_cursor(cx);
            });
            self.status_message = Some(format!("EOL set to {}", eol.label()));
        }
        self.status_menu = None;
        cx.notify();
    }

    fn apply_encoding(&mut self, encoding: Encoding, cx: &mut Context<Self>) {
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            view.update(cx, |view, cx| {
                view.state.set_encoding(encoding);
                cx.notify();
            });
            self.status_message = Some(format!("Encoding set to {}", encoding.label()));
        }
        self.status_menu = None;
        cx.notify();
    }

    fn apply_language(&mut self, language: Language, cx: &mut Context<Self>) {
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            view.update(cx, |view, cx| {
                view.state.set_language(language);
                cx.notify();
            });
            self.status_message = Some(format!("Language set to {}", language.short_name()));
        }
        self.status_menu = None;
        cx.notify();
    }

    fn render_char_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let clip_items: Vec<gpui::AnyElement> = self
            .clipboard_history
            .iter()
            .rev()
            .take(20)
            .map(|text| {
                let t = text.clone();
                let label = if t.chars().count() > 40 {
                    let mut s: String = t.chars().take(40).collect();
                    s.push_str("...");
                    s
                } else {
                    t.clone()
                };
                let id = gpui::SharedString::from(label.clone());
                div()
                    .id(id)
                    .px(px(6.0))
                    .py(px(3.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let Some(view) = this.tabs.get(this.active_index()).map(|t| t.view.clone())
                        else {
                            return;
                        };
                        view.update(cx, |v, cx| {
                            v.state.insert_str_multi(&t);
                            cx.notify();
                        });
                    }))
                    .child(label)
                    .into_any_element()
            })
            .collect();

        div()
            .id("char-panel")
            .key_context("CharPanel")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .occlude()
            .child(
                div()
                    .w(px(380.0))
                    .max_h(relative(0.8))
                    .flex()
                    .flex_col()
                    .p(px(12.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(
                        div()
                            .text_base()
                            .mb(px(4.0))
                            .child(self.loc.get("char.clipboard").to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .max_h(px(200.0))
                            .children(clip_items),
                    )
                    .child(div().h(px(1.0)).my(px(6.0)).bg(rgb(theme::chrome_border())))
                    .child(
                        div()
                            .text_base()
                            .mb(px(4.0))
                            .child(self.loc.get("char.panel").to_string()),
                    )
                    .child(
                        div().flex().flex_wrap().gap(px(2.0)).children(
                            [
                                "\u{2190}", "\u{2191}", "\u{2192}", "\u{2193}", "\u{2194}",
                                "\u{2195}", "\u{00B1}", "\u{00D7}", "\u{00F7}", "\u{221A}",
                                "\u{221E}", "\u{2248}", "\u{2013}", "\u{2014}", "\u{2022}",
                                "\u{00B7}", "\u{2026}", "\u{2032}", "$", "\u{00A2}", "\u{00A3}",
                                "\u{00A5}", "\u{20AC}", "\u{20B1}", "\u{03B1}", "\u{03B2}",
                                "\u{03B3}", "\u{03B4}", "\u{03B5}", "\u{03C0}", "\u{300C}",
                                "\u{300D}", "\u{300E}", "\u{300F}", "\u{3010}", "\u{3011}",
                            ]
                            .iter()
                            .map(|ch_str| {
                                let ch = ch_str.to_string();
                                let ch_display = ch.clone();
                                let id = gpui::SharedString::from(format!("ch-{ch}"));
                                div()
                                    .id(id)
                                    .w(px(28.0))
                                    .h(px(28.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                                    .rounded_sm()
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _window, cx| {
                                            let Some(view) = this
                                                .tabs
                                                .get(this.active_index())
                                                .map(|t| t.view.clone())
                                            else {
                                                return;
                                            };
                                            view.update(cx, |v, cx| {
                                                v.state.insert_str_multi(&ch);
                                                cx.notify();
                                            });
                                        },
                                    ))
                                    .child(ch_display)
                                    .into_any_element()
                            }),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(rgb(theme::chrome_border()))
                            .child(dialog_button(
                                self.loc.get("button.close").to_string(),
                                "char-close",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.char_panel_open = false;
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }
    #[allow(dead_code)]
    /// Connect to `conn` and refresh the listing.
    fn remote_connect(
        &mut self,
        conn: &npp_core::remote::RemoteConnection,
        cx: &mut Context<Self>,
    ) {
        self.remote_status = format!("Connecting to {}...", conn.host);
        match npp_core::remote::FtpSession::connect(conn) {
            Ok(mut session) => {
                let files = session.list().unwrap_or_default();
                self.remote_status = format!("Connected: {} entries", files.len());
                self.remote_files = files;
                self.remote_session = Some(session);
            }
            Err(e) => {
                self.remote_status = format!("FTP error: {e}");
                self.remote_session = None;
                self.remote_files.clear();
            }
        }
        cx.notify();
    }

    /// Reload the current remote directory listing.
    fn remote_refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.remote_session.as_mut() {
            match session.list() {
                Ok(files) => {
                    self.remote_status = format!("{} entries", files.len());
                    self.remote_files = files;
                }
                Err(e) => self.remote_status = format!("List failed: {e}"),
            }
        }
        cx.notify();
    }

    /// Enter a subdirectory (or go up when `name` is `".."`).
    fn remote_cd(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(session) = self.remote_session.as_mut() {
            let target = if name == ".." {
                let mut parts: Vec<&str> =
                    session.pwd.split('/').filter(|s| !s.is_empty()).collect();
                parts.pop();
                format!("/{}", parts.join("/"))
            } else if name.starts_with('/') {
                name.to_string()
            } else {
                format!("{}/{}", session.pwd.trim_end_matches('/'), name)
            };
            match session.cwd(&target) {
                Ok(()) => {
                    let files = session.list().unwrap_or_default();
                    self.remote_status = format!("{} entries in {}", files.len(), session.pwd);
                    self.remote_files = files;
                }
                Err(e) => self.remote_status = format!("cd failed: {e}"),
            }
        }
        cx.notify();
    }

    /// Download a remote file and open it in a new tab.
    fn remote_open_file(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(session) = self.remote_session.as_mut() else {
            return;
        };
        let path = format!("{}/{}", session.pwd.trim_end_matches('/'), name);
        match session.retrieve(&path) {
            Ok(bytes) => {
                // Write to a temp file and open it.
                let dir = std::env::temp_dir().join("notepadpp-rs-remote");
                let _ = std::fs::create_dir_all(&dir);
                let local = dir.join(name);
                match std::fs::write(&local, &bytes) {
                    Ok(()) => {
                        self.open_path(local, cx);
                        self.remote_status = format!("Downloaded {name} ({} bytes)", bytes.len());
                    }
                    Err(e) => self.remote_status = format!("Write failed: {e}"),
                }
            }
            Err(e) => self.remote_status = format!("Download failed: {e}"),
        }
        cx.notify();
    }

    /// Upload the active document to the current remote directory.
    fn remote_upload_active(&mut self, cx: &mut Context<Self>) {
        // Read the active document first (avoids borrowing `self` twice).
        let payload = self.tabs.get(self.active_index()).map(|tab| {
            let v = tab.view.read(cx);
            (
                v.state.text(),
                v.state
                    .file_name()
                    .unwrap_or_else(|| "untitled.txt".to_string()),
            )
        });
        let Some((text, name)) = payload else {
            return;
        };
        let Some(session) = self.remote_session.as_mut() else {
            self.remote_status = "Not connected".to_string();
            cx.notify();
            return;
        };
        let remote_path = format!("{}/{}", session.pwd.trim_end_matches('/'), name);
        match session.store(&remote_path, text.as_bytes()) {
            Ok(()) => self.remote_status = format!("Uploaded {name}"),
            Err(e) => self.remote_status = format!("Upload failed: {e}"),
        }
        self.remote_refresh(cx);
    }

    /// Delete a remote file by name.
    fn remote_delete(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(session) = self.remote_session.as_mut() {
            let path = format!("{}/{}", session.pwd.trim_end_matches('/'), name);
            match session.delete(&path) {
                Ok(()) => self.remote_status = format!("Deleted {name}"),
                Err(e) => self.remote_status = format!("Delete failed: {e}"),
            }
        }
        self.remote_refresh(cx);
    }

    /// Save the quick-connect form as a connection profile.
    fn remote_save_connection(&mut self, cx: &mut Context<Self>) {
        let host = self.remote_host_input.read(cx).value().trim().to_string();
        if host.is_empty() {
            self.remote_status = "Enter a host".to_string();
            cx.notify();
            return;
        }
        let name = self.remote_name_input.read(cx).value().trim().to_string();
        let name = if name.is_empty() { host.clone() } else { name };
        let conn = npp_core::remote::RemoteConnection {
            name,
            host,
            port: 21,
            username: self.remote_user_input.read(cx).value().trim().to_string(),
            password: self.remote_pass_input.read(cx).value().to_string(),
            remote_dir: "/".to_string(),
            protocol: "ftp".to_string(),
            passive: true,
        };
        let mut conns = npp_core::remote::load_connections();
        conns.retain(|c| c.name != conn.name);
        conns.push(conn.clone());
        match npp_core::remote::save_connections(&conns) {
            Ok(()) => {
                self.remote_status = format!("Saved connection '{}'", conn.name);
                self.remote_connect(&conn, cx);
            }
            Err(e) => self.remote_status = format!("Save failed: {e}"),
        }
        cx.notify();
    }

    fn render_remote_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let connections = npp_core::remote::load_connections();
        let conn_items: Vec<gpui::AnyElement> = connections
            .iter()
            .enumerate()
            .map(|(i, conn)| {
                let name = conn.name.clone();
                let host = conn.host.clone();
                let port = conn.port;
                let label = format!("{name} ({host}:{port})");
                let conn_clone = conn.clone();
                div()
                    .id(gpui::SharedString::from(format!("remote-{i}")))
                    .px(px(6.0))
                    .py(px(3.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.remote_connect(&conn_clone, cx);
                    }))
                    .child(label)
                    .into_any_element()
            })
            .collect();

        let connected = self.remote_session.is_some();
        let pwd = self
            .remote_session
            .as_ref()
            .map(|s| s.pwd.clone())
            .unwrap_or_default();

        // File listing rows (directories first).
        let mut entries: Vec<(bool, String, u64)> = self
            .remote_files
            .iter()
            .map(|f| (f.is_dir, f.name.clone(), f.size))
            .collect();
        entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let file_rows: Vec<gpui::AnyElement> = entries
            .iter()
            .enumerate()
            .map(|(i, (is_dir, name, size))| {
                let is_dir = *is_dir;
                let name = name.clone();
                let name_del = name.clone();
                let label = if is_dir {
                    format!("[dir] {name}")
                } else {
                    format!("{name}  ({size} B)")
                };
                let mut row = div()
                    .id(("rf", i))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .px(px(6.0))
                    .py(px(2.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover_bg())));
                let name_open = name.clone();
                row = row.child(
                    div()
                        .id(("rf-open", i))
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            if is_dir {
                                this.remote_cd(&name_open, cx);
                            } else {
                                this.remote_open_file(&name_open, cx);
                            }
                        }))
                        .child(label),
                );
                if !is_dir {
                    row = row.child(
                        div()
                            .id(("rf-del", i))
                            .px(px(6.0))
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(theme::danger_bg())))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.remote_delete(&name_del, cx);
                            }))
                            .child("✕"),
                    );
                }
                row.into_any_element()
            })
            .collect();

        let input_box = |input: gpui::Entity<TextInput>, id: &'static str| {
            div()
                .id(id)
                .flex_1()
                .h(px(text_input::INPUT_HEIGHT))
                .border_1()
                .border_color(rgb(theme::chrome_border()))
                .rounded_md()
                .overflow_hidden()
                .child(input)
        };

        div()
            .id("remote-panel")
            .key_context("RemotePanel")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .occlude()
            .child(
                div()
                    .w(px(560.0))
                    .max_h(relative(0.85))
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
                    .child(
                        div()
                            .text_base()
                            .child(self.loc.get("remote.connections").to_string()),
                    )
                    .children(conn_items)
                    .child(
                        crate::components::Divider::horizontal()
                            .color(crate::components::DividerColor::Border),
                    )
                    // Quick-connect form.
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.name").to_string()),
                            )
                            .child(input_box(self.remote_name_input.clone(), "rname"))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.host").to_string()),
                            )
                            .child(input_box(self.remote_host_input.clone(), "rhost")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.user").to_string()),
                            )
                            .child(input_box(self.remote_user_input.clone(), "ruser"))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.pass").to_string()),
                            )
                            .child(input_box(self.remote_pass_input.clone(), "rpass"))
                            .child(dialog_button(
                                self.loc.get("remote.connect").to_string(),
                                "remote-connect",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.remote_save_connection(cx);
                                }),
                            )),
                    )
                    // Remote directory listing.
                    .when(connected, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(div().text_xs().child(pwd.clone()))
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(4.0))
                                        .child(dialog_button(
                                            self.loc.get("remote.up").to_string(),
                                            "remote-up",
                                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                                this.remote_cd("..", cx);
                                            }),
                                        ))
                                        .child(dialog_button(
                                            self.loc.get("remote.upload").to_string(),
                                            "remote-upload",
                                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                                this.remote_upload_active(cx);
                                            }),
                                        ))
                                        .child(dialog_button(
                                            self.loc.get("remote.refresh").to_string(),
                                            "remote-refresh",
                                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                                this.remote_refresh(cx);
                                            }),
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .id("remote-files")
                                .h(px(220.0))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .border_1()
                                .border_color(rgb(theme::chrome_border()))
                                .rounded_md()
                                .children(file_rows),
                        )
                    })
                    .children((!self.remote_status.is_empty()).then(|| {
                        crate::components::Banner::new()
                            .severity(crate::components::Severity::from_message(
                                &self.remote_status,
                            ))
                            .child(self.remote_status.clone())
                    }))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(rgb(theme::chrome_border()))
                            .child(dialog_button(
                                self.loc.get("button.close").to_string(),
                                "remote-close",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    if let Some(session) = this.remote_session.as_mut() {
                                        session.quit();
                                    }
                                    this.remote_session = None;
                                    this.remote_files.clear();
                                    this.remote_open = false;
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }
    fn render_print_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ps = &self.print_settings_draft;
        div()
            .id("print-settings-backdrop")
            .key_context("PrintSettings")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .occlude()
            .child(
                div()
                    .w(px(420.0))
                    .flex()
                    .flex_col()
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .gap(px(8.0))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(
                        div()
                            .text_base()
                            .child(self.loc.get("print.title").to_string()),
                    )
                    .child(settings_row(
                        self.loc.get("print.paper"),
                        div().flex().gap(px(4.0)).children(
                            npp_core::pdf::PaperSize::all()
                                .iter()
                                .enumerate()
                                .map(|(i, p)| {
                                    toggle_chip(
                                        p.label().to_string(),
                                        ("set-paper", i),
                                        *p == ps.paper,
                                        cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                            this.print_settings_draft.paper =
                                                npp_core::pdf::PaperSize::all()[i];
                                            cx.notify();
                                        }),
                                    )
                                    .into_any_element()
                                }),
                        ),
                    ))
                    .child(settings_row(
                        self.loc.get("print.font_size"),
                        stepper(
                            format!("{}", ps.font_size),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.print_settings_draft.font_size =
                                    (this.print_settings_draft.font_size - 1).max(6);
                                cx.notify();
                            }),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.print_settings_draft.font_size =
                                    (this.print_settings_draft.font_size + 1).min(24);
                                cx.notify();
                            }),
                            "set-print-font-dec",
                            "set-print-font-inc",
                        ),
                    ))
                    .child(settings_row(
                        self.loc.get("print.margin"),
                        stepper(
                            format!("{}", ps.margin_top),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.print_settings_draft.margin_top =
                                    (this.print_settings_draft.margin_top - 5).max(10);
                                this.print_settings_draft.margin_bottom =
                                    this.print_settings_draft.margin_top;
                                this.print_settings_draft.margin_left =
                                    this.print_settings_draft.margin_top;
                                this.print_settings_draft.margin_right =
                                    this.print_settings_draft.margin_top;
                                cx.notify();
                            }),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.print_settings_draft.margin_top =
                                    (this.print_settings_draft.margin_top + 5).min(150);
                                this.print_settings_draft.margin_bottom =
                                    this.print_settings_draft.margin_top;
                                this.print_settings_draft.margin_left =
                                    this.print_settings_draft.margin_top;
                                this.print_settings_draft.margin_right =
                                    this.print_settings_draft.margin_top;
                                cx.notify();
                            }),
                            "set-print-margin-dec",
                            "set-print-margin-inc",
                        ),
                    ))
                    .child(settings_row(
                        self.loc.get("print.header"),
                        toggle_chip(
                            if ps.header { "On" } else { "Off" },
                            "set-print-header",
                            ps.header,
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.print_settings_draft.header =
                                    !this.print_settings_draft.header;
                                cx.notify();
                            }),
                        ),
                    ))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(rgb(theme::chrome_border()))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "print-cancel",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.print_settings_open = false;
                                    cx.notify();
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.apply").to_string(),
                                "print-ok",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.print_settings_open = false;
                                    let settings = this.print_settings_draft;
                                    this.print_active_with_settings(settings, cx);
                                }),
                            )),
                    ),
            )
    }
    fn render_settings_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tab_width = self.settings_draft.tab_width;
        let use_spaces = self.settings_draft.use_spaces;
        let auto_indent = self.settings_draft.auto_indent;
        let backspace_unindent = self.settings_draft.backspace_unindent;
        let show_line_numbers = self.settings_draft.show_line_numbers;
        let highlight_active_line = self.settings_draft.highlight_active_line;
        let auto_completion = self.settings_draft.auto_completion;
        let spell_check = self.settings_draft.spell_check;
        let edge_column = self.settings_draft.edge_column;
        let scroll_bl = self.settings_draft.scroll_beyond_last_line;
        let multi_line_tab = self.settings_draft.multi_line_tab;
        let show_wrap_marker = self.settings_draft.show_wrap_marker;
        let word_wrap = self.settings_draft.word_wrap;
        let font_size = self.settings_draft.font_size;
        let theme_mode = self.settings_draft.theme;
        let default_eol = self.settings_draft.default_eol;
        let default_encoding = self.settings_draft.default_encoding;
        let default_language_name = self.settings_draft.default_language.clone();
        let detect_encoding = self.settings_draft.detect_encoding;
        let auto_save = self.settings_draft.auto_save;
        let auto_save_secs = self.settings_draft.auto_save_interval_secs;
        let remember_last_session = self.settings_draft.remember_last_session;
        let max_recent_files = self.settings_draft.max_recent_files;

        let eol_chips: Vec<gpui::AnyElement> = [Eol::Lf, Eol::CrLf, Eol::Cr]
            .iter()
            .enumerate()
            .map(|(i, &eol)| {
                toggle_chip(
                    eol.label(),
                    ("set-eol", i),
                    eol == default_eol,
                    cx.listener(move |this, _: &ClickEvent, _w, cx| {
                        this.settings_draft.default_eol = eol;
                        cx.notify();
                    }),
                )
                .into_any_element()
            })
            .collect();
        let language_label = Language::from_name(&default_language_name)
            .short_name()
            .to_string();

        div()
            .id("settings-backdrop")
            .key_context("Settings")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .occlude()
            .child(
                div()
                    .w(px(620.0))
                    .h(relative(0.88))
                    .max_h(px(660.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(16.0))
                            .pt(px(16.0))
                            .pb(px(8.0))
                            .text_base()
                            .child(self.loc.get("dialog.settings").to_string()),
                    )
                    .child(
                        div()
                            .id("settings-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .px(px(16.0))
                            .pb(px(8.0))
                            .child(settings_section(self.loc.get("section.indentation")))
                            .child(settings_row(
                                self.loc.get("settings.tab_width"),
                                stepper(
                                    tab_width.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_width =
                                            this.settings_draft.tab_width.saturating_sub(1).max(1);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_width =
                                            (this.settings_draft.tab_width + 1).min(16);
                                        cx.notify();
                                    }),
                                    "set-tab-dec",
                                    "set-tab-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.use_spaces"),
                                toggle_chip(
                                    if use_spaces { "On" } else { "Off" },
                                    "set-spaces",
                                    use_spaces,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.use_spaces =
                                            !this.settings_draft.use_spaces;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_indent"),
                                toggle_chip(
                                    if auto_indent { "On" } else { "Off" },
                                    "set-autoindent",
                                    auto_indent,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_indent =
                                            !this.settings_draft.auto_indent;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.backspace_unindent"),
                                toggle_chip(
                                    if backspace_unindent { "On" } else { "Off" },
                                    "set-bs-unindent",
                                    backspace_unindent,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.backspace_unindent =
                                            !this.settings_draft.backspace_unindent;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.display")))
                            .child(settings_row(
                                self.loc.get("settings.show_line_numbers"),
                                toggle_chip(
                                    if show_line_numbers { "On" } else { "Off" },
                                    "set-linenum",
                                    show_line_numbers,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.show_line_numbers =
                                            !this.settings_draft.show_line_numbers;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("menu.show_whitespace"),
                                toggle_chip(
                                    if self.settings_draft.show_whitespace {
                                        "On"
                                    } else {
                                        "Off"
                                    },
                                    "set-ws",
                                    self.settings_draft.show_whitespace,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.show_whitespace =
                                            !this.settings_draft.show_whitespace;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("menu.show_eol"),
                                toggle_chip(
                                    if self.settings_draft.show_eol {
                                        "On"
                                    } else {
                                        "Off"
                                    },
                                    "set-eol-sym",
                                    self.settings_draft.show_eol,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.show_eol =
                                            !this.settings_draft.show_eol;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.word_wrap"),
                                toggle_chip(
                                    if word_wrap { "On" } else { "Off" },
                                    "set-wrap",
                                    word_wrap,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.word_wrap =
                                            !this.settings_draft.word_wrap;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.highlight_active_line"),
                                toggle_chip(
                                    if highlight_active_line { "On" } else { "Off" },
                                    "set-active-line",
                                    highlight_active_line,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.highlight_active_line =
                                            !this.settings_draft.highlight_active_line;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_completion"),
                                toggle_chip(
                                    if auto_completion { "On" } else { "Off" },
                                    "set-autocomplete",
                                    auto_completion,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_completion =
                                            !this.settings_draft.auto_completion;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.font_family"),
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .w(px(200.0))
                                            .h(px(text_input::INPUT_HEIGHT))
                                            .border_1()
                                            .border_color(rgb(theme::chrome_border()))
                                            .rounded_md()
                                            .overflow_hidden()
                                            .child(self.settings_font_input.clone()),
                                    )
                                    .child(panel_button(
                                        "▾".to_string(),
                                        "set-font-pick",
                                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                                            this.settings_picker = SettingsPicker::Font;
                                            cx.notify();
                                        }),
                                    )),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.font_size"),
                                stepper(
                                    format!("{font_size:.0}"),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.font_size =
                                            (this.settings_draft.font_size - 1.0).max(6.0);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.font_size =
                                            (this.settings_draft.font_size + 1.0).min(48.0);
                                        cx.notify();
                                    }),
                                    "set-font-dec",
                                    "set-font-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.theme"),
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(toggle_chip(
                                        self.loc.get("theme.light").to_string(),
                                        "set-theme-light",
                                        theme_mode == ThemeMode::Light,
                                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                                            this.settings_draft.theme = ThemeMode::Light;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(toggle_chip(
                                        self.loc.get("theme.dark").to_string(),
                                        "set-theme-dark",
                                        theme_mode == ThemeMode::Dark,
                                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                                            this.settings_draft.theme = ThemeMode::Dark;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(toggle_chip(
                                        self.loc.get("theme.system").to_string(),
                                        "set-theme-system",
                                        theme_mode == ThemeMode::System,
                                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                                            this.settings_draft.theme = ThemeMode::System;
                                            cx.notify();
                                        }),
                                    )),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.edge_column"),
                                stepper(
                                    edge_column.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.edge_column = this
                                            .settings_draft
                                            .edge_column
                                            .saturating_sub(5)
                                            .min(1000);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.edge_column =
                                            (this.settings_draft.edge_column + 5).min(1000);
                                        cx.notify();
                                    }),
                                    "set-edge-dec",
                                    "set-edge-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.scroll_beyond_last_line"),
                                toggle_chip(
                                    if scroll_bl { "On" } else { "Off" },
                                    "set-scroll-bl",
                                    scroll_bl,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.scroll_beyond_last_line =
                                            !this.settings_draft.scroll_beyond_last_line;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.multi_line_tab"),
                                toggle_chip(
                                    if multi_line_tab { "On" } else { "Off" },
                                    "set-mlt-line-tab",
                                    multi_line_tab,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.multi_line_tab =
                                            !this.settings_draft.multi_line_tab;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.show_wrap_marker"),
                                toggle_chip(
                                    if show_wrap_marker { "On" } else { "Off" },
                                    "set-wrap-marker",
                                    show_wrap_marker,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.show_wrap_marker =
                                            !this.settings_draft.show_wrap_marker;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.new_docs")))
                            .child(settings_row(
                                self.loc.get("settings.default_eol"),
                                div().flex().items_center().gap(px(4.0)).children(eol_chips),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.default_encoding"),
                                picker_button(
                                    default_encoding.label().to_string(),
                                    "set-enc-pick",
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_picker = SettingsPicker::Encoding;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.default_language"),
                                picker_button(
                                    language_label,
                                    "set-lang-pick",
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_picker = SettingsPicker::Language;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.misc")))
                            .child(settings_row(
                                self.loc.get("settings.detect_encoding"),
                                toggle_chip(
                                    if detect_encoding { "On" } else { "Off" },
                                    "set-detect",
                                    detect_encoding,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.detect_encoding =
                                            !this.settings_draft.detect_encoding;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_save"),
                                toggle_chip(
                                    if auto_save { "On" } else { "Off" },
                                    "set-autosave",
                                    auto_save,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_save =
                                            !this.settings_draft.auto_save;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.spell_check"),
                                toggle_chip(
                                    if spell_check { "On" } else { "Off" },
                                    "set-spellcheck",
                                    spell_check,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.spell_check =
                                            !this.settings_draft.spell_check;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_close"),
                                toggle_chip(
                                    if self.settings_draft.auto_close_brackets {
                                        "On"
                                    } else {
                                        "Off"
                                    },
                                    "set-autoclose",
                                    self.settings_draft.auto_close_brackets,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_close_brackets =
                                            !this.settings_draft.auto_close_brackets;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_save_interval"),
                                stepper(
                                    auto_save_secs.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_save_interval_secs = this
                                            .settings_draft
                                            .auto_save_interval_secs
                                            .saturating_sub(5)
                                            .max(5);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_save_interval_secs =
                                            (this.settings_draft.auto_save_interval_secs + 5)
                                                .min(3600);
                                        cx.notify();
                                    }),
                                    "set-autosave-dec",
                                    "set-autosave-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.remember_session"),
                                toggle_chip(
                                    if remember_last_session { "On" } else { "Off" },
                                    "set-session",
                                    remember_last_session,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.remember_last_session =
                                            !this.settings_draft.remember_last_session;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.max_recent"),
                                stepper(
                                    max_recent_files.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.max_recent_files = this
                                            .settings_draft
                                            .max_recent_files
                                            .saturating_sub(1)
                                            .max(1);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.max_recent_files =
                                            (this.settings_draft.max_recent_files + 1).min(50);
                                        cx.notify();
                                    }),
                                    "set-recent-dec",
                                    "set-recent-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.default_dir"),
                                div()
                                    .w(px(240.0))
                                    .h(px(text_input::INPUT_HEIGHT))
                                    .border_1()
                                    .border_color(rgb(theme::chrome_border()))
                                    .rounded_md()
                                    .overflow_hidden()
                                    .child(self.settings_dir_input.clone()),
                            )),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .px(px(16.0))
                            .py(px(12.0))
                            .border_t_1()
                            .border_color(rgb(theme::chrome_border()))
                            .child(dialog_button(
                                self.loc.get("button.reset").to_string(),
                                "set-reset",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.reset_settings(cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "set-cancel",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.cancel_settings(window, cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.apply").to_string(),
                                "set-apply",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.apply_settings(window, cx);
                                }),
                            )),
                    ),
            )
    }

    fn render_settings_picker(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (title, items): (&str, Vec<gpui::AnyElement>) = match self.settings_picker {
            SettingsPicker::Encoding => {
                let current = self.settings_draft.default_encoding;
                let mut options = vec![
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
                let items = options
                    .iter()
                    .enumerate()
                    .map(|(i, &encoding)| {
                        menu_item(
                            encoding.label().to_string(),
                            encoding == current,
                            ("set-enc-item", i),
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.settings_draft.default_encoding = encoding;
                                this.settings_picker = SettingsPicker::None;
                                cx.notify();
                            }),
                        )
                        .into_any_element()
                    })
                    .collect();
                ("Default encoding", items)
            }
            SettingsPicker::Language => {
                let current = Language::from_name(&self.settings_draft.default_language);
                let table = LanguageTable::embedded();
                let items = table
                    .all()
                    .iter()
                    .enumerate()
                    .map(|(i, def)| {
                        let language = Language::from_name(&def.name);
                        menu_item(
                            def.short_name.clone(),
                            language == current,
                            ("set-lang-item", i),
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.settings_draft.default_language = language.name().to_string();
                                this.settings_picker = SettingsPicker::None;
                                cx.notify();
                            }),
                        )
                        .w(px(180.0))
                        .into_any_element()
                    })
                    .collect();
                ("Default language", items)
            }
            SettingsPicker::Font => {
                let current = self.settings_font_input.read(cx).value().to_string();
                let families = crate::fonts::available_families();
                let items = families
                    .iter()
                    .enumerate()
                    .map(|(i, name)| {
                        let family = name.clone();
                        let selected = family.eq_ignore_ascii_case(&current);
                        let family_for_input = family.clone();
                        let family_for_draft = family.clone();
                        let row = menu_item(
                            family.clone(),
                            selected,
                            ("set-font-item", i),
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.settings_font_input.update(cx, |input, cx| {
                                    input.set_value(family_for_input.clone(), cx);
                                });
                                this.settings_draft.font_name = family_for_draft.clone();
                                this.settings_picker = SettingsPicker::None;
                                cx.notify();
                            }),
                        );
                        // Preview each family name in its own typeface.
                        row.w_full()
                            .font(gpui::Font {
                                family: gpui::SharedString::from(name.clone()),
                                ..gpui::Font::default()
                            })
                            .into_any_element()
                    })
                    .collect();
                ("Font family", items)
            }
            SettingsPicker::None => ("", Vec::new()),
        };

        let picker_width = match self.settings_picker {
            SettingsPicker::Language => 780.0,
            SettingsPicker::Font => 420.0,
            _ => 320.0,
        };
        div()
            .id("settings-picker-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .occlude()
            .child(
                div()
                    .w(px(picker_width))
                    .h(relative(0.72))
                    .max_h(px(520.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .p(px(10.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(theme::text_muted()))
                            .child(title),
                    )
                    .child(
                        div()
                            .id("settings-picker-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(if self.settings_picker == SettingsPicker::Font {
                                div()
                                    .flex()
                                    .flex_col()
                                    .w_full()
                                    .children(items)
                                    .into_any_element()
                            } else {
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(2.0))
                                    .w_full()
                                    .children(items)
                                    .into_any_element()
                            }),
                    ),
            )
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

    /// Lexer name of the active document.
    fn active_lexer(&self, cx: &Context<Self>) -> String {
        self.tabs
            .get(self.active_index())
            .map(|t| t.view.read(cx).state.language().lexer().to_string())
            .unwrap_or_else(|| "normal".to_string())
    }

    /// Styles of `lexer` from the embedded table.
    fn lexer_styles(&self, lexer: &str) -> Vec<npp_core::StyleDef> {
        npp_core::StyleTable::embedded()
            .lexer(lexer)
            .map(|l| l.styles.clone())
            .unwrap_or_default()
    }

    /// Select a style row and load its colour / bold / italic into the inputs.
    fn select_style(&mut self, index: usize, cx: &mut Context<Self>) {
        self.style_selected = Some(index);
        let lexer = self.active_lexer(cx);
        if let Some(style) = self.lexer_styles(&lexer).get(index) {
            let hex = style
                .fg_color
                .map(|c| format!("{c:06X}"))
                .unwrap_or_default();
            self.style_color_input
                .update(cx, |input, cx| input.set_value(hex, cx));
            self.style_bold = style.is_bold();
            self.style_italic = style.is_italic();
        }
        cx.notify();
    }

    /// Apply the edited colour / bold / italic to the selected style.
    fn apply_style_override(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.style_selected else {
            return;
        };
        let lexer = self.active_lexer(cx);
        let Some(style) = self.lexer_styles(&lexer).get(index).cloned() else {
            return;
        };
        let hex = self.style_color_input.read(cx).value().trim().to_string();
        let fg = u32::from_str_radix(hex.trim_start_matches('#'), 16).ok();
        let mut font_style = 0u8;
        if self.style_bold {
            font_style |= 1;
        }
        if self.style_italic {
            font_style |= 2;
        }
        let entry = self
            .style_overrides
            .entry(lexer)
            .or_default()
            .entry(style.name.clone())
            .or_default();
        entry.fg_color = fg;
        entry.font_style = Some(font_style);
        let _ = npp_core::save_user_styles(&self.style_overrides);
        let overrides = self.style_overrides.clone();
        for tab in &self.tabs {
            tab.view
                .update(cx, |v, cx| v.set_style_overrides(overrides.clone(), cx));
        }
        self.status_message = Some(format!("Style \"{}\" updated", style.name));
        cx.notify();
    }

    fn render_style_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lexer = self.active_lexer(cx);
        let styles = self.lexer_styles(&lexer);
        let rows: Vec<gpui::AnyElement> = styles
            .iter()
            .enumerate()
            .map(|(i, style)| {
                let label = format!(
                    "{:<24} {}",
                    style.name,
                    style
                        .fg_color
                        .map(|c| format!("#{c:06X}"))
                        .unwrap_or_else(|| "#------".to_string())
                );
                let selected = self.style_selected == Some(i);
                let row = div()
                    .id(("style-row", i))
                    .w_full()
                    .px(px(8.0))
                    .py(px(1.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.select_style(i, cx);
                    }))
                    .child(label);
                let row = if selected {
                    row.bg(rgb(theme::hover_bg()))
                } else {
                    row
                };
                row.into_any_element()
            })
            .collect();
        div()
            .key_context("StylePanel")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(560.0))
                    .max_h(px(560.0))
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
                    .child(format!("{} ({lexer})", self.loc.get("dialog.style")))
                    .child(
                        div()
                            .id("style-list")
                            .max_h(px(320.0))
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .children(rows),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(self.loc.get("style.color").to_string())
                            .child(
                                div()
                                    .w(px(120.0))
                                    .h(px(text_input::INPUT_HEIGHT))
                                    .border_1()
                                    .border_color(rgb(theme::chrome_border()))
                                    .rounded_md()
                                    .overflow_hidden()
                                    .child(self.style_color_input.clone()),
                            )
                            .child(toggle_chip(
                                "B".to_string(),
                                "style-bold",
                                self.style_bold,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.style_bold = !this.style_bold;
                                    cx.notify();
                                }),
                            ))
                            .child(toggle_chip(
                                "I".to_string(),
                                "style-italic",
                                self.style_italic,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.style_italic = !this.style_italic;
                                    cx.notify();
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.apply").to_string(),
                                "style-apply",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.apply_style_override(cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.close").to_string(),
                                "style-close",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.style_dialog_open = false;
                                    this.focus_active(window, cx);
                                    cx.notify();
                                }),
                            )),
                    ),
            )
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

    /// Run Find in Files over the entered folder, in the background so the UI
    /// stays responsive (a spinner is shown while it runs).
    fn do_find_in_files(&mut self, cx: &mut Context<Self>) {
        let pattern = self.fif_pattern_input.read(cx).value().trim().to_string();
        let dir = self.fif_dir_input.read(cx).value().trim().to_string();
        if pattern.is_empty() || dir.is_empty() {
            self.fif_status = "Enter a pattern and a folder".to_string();
            cx.notify();
            return;
        }
        self.config.push_find_history(&pattern);
        let _ = self.config.save();
        let opts = self.current_options(Direction::Forward);
        self.fif_running = true;
        self.fif_status = "Searching…".to_string();
        self.fif_results.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let matches = cx
                .background_executor()
                .spawn(async move {
                    npp_core::find_in_files(std::path::Path::new(&dir), &pattern, &opts, 2000, 500)
                })
                .await;
            this.update(cx, |this, cx| {
                this.fif_status = format!("{} match(es)", matches.len());
                this.fif_results = matches;
                this.fif_running = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Append the rows of `dir` to `out` (recursive, depth-limited).
    #[allow(clippy::only_used_in_recursion)]
    fn folder_rows(
        &self,
        dir: &std::path::Path,
        depth: usize,
        out: &mut Vec<gpui::AnyElement>,
        cx: &mut Context<Self>,
    ) {
        if depth > 8 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort_by(|a, b| {
            let key = |p: &PathBuf| {
                (
                    !p.is_dir(),
                    p.file_name()
                        .map(|n| n.to_string_lossy().to_lowercase())
                        .unwrap_or_default(),
                )
            };
            key(a).cmp(&key(b))
        });
        for path in paths {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if name.starts_with('.') {
                continue;
            }
            let is_dir = path.is_dir();
            let expanded = self.folder_expanded.contains(&path);
            let marker = if is_dir {
                if expanded { "▾ " } else { "▸ " }
            } else {
                "   "
            };
            let p = path.clone();
            out.push(
                div()
                    .id(gpui::SharedString::from(format!("ft-{}", path.display())))
                    .flex()
                    .items_center()
                    .pl(px(4.0 + depth as f32 * 12.0))
                    .pr(px(6.0))
                    .py(px(1.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if p.is_dir() {
                            if !this.folder_expanded.remove(&p) {
                                this.folder_expanded.insert(p.clone());
                            }
                            cx.notify();
                        } else {
                            this.open_path(p.clone(), cx);
                            this.focus_active(window, cx);
                        }
                    }))
                    .child(format!("{marker}{name}"))
                    .into_any_element(),
            );
            if is_dir && expanded {
                self.folder_rows(&path, depth + 1, out, cx);
            }
        }
    }

    fn render_folder_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        if let Some(root) = self.folder_root.clone() {
            let title = root
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| root.display().to_string());
            rows.push(
                div()
                    .px(px(6.0))
                    .py(px(2.0))
                    .text_color(rgb(theme::text_muted()))
                    .child(title)
                    .into_any_element(),
            );
            self.folder_rows(&root, 0, &mut rows, cx);
        }
        div()
            .w(px(240.0))
            .h_full()
            .overflow_hidden()
            .bg(rgb(theme::panel_bg()))
            .border_r_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .flex()
            .flex_col()
            .children(rows)
    }

    fn render_fif_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let input_box = |input: gpui::Entity<TextInput>| {
            div()
                .flex_1()
                .min_w_0()
                .h(px(text_input::INPUT_HEIGHT))
                .border_1()
                .border_color(rgb(theme::chrome_border()))
                .rounded_md()
                .overflow_hidden()
                .child(input)
        };
        let row = |label: &str, control: gpui::AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .w(px(64.0))
                        .flex_shrink_0()
                        .text_right()
                        .child(label.to_string()),
                )
                .child(control)
        };
        // Virtualized list: only the visible rows are rendered, so a folder
        // with hundreds of matches stays responsive and scrolls smoothly.
        let results_list = (!self.fif_results.is_empty()).then(|| {
            let count = self.fif_results.len();
            div()
                .id("fif-results")
                .h(px(180.0))
                .overflow_hidden()
                .child(
                    uniform_list(
                        "fif-rows",
                        count,
                        cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                            let mut items = Vec::with_capacity(range.end - range.start);
                            for i in range {
                                let Some(m) = this.fif_results.get(i) else {
                                    continue;
                                };
                                let path = m.path.clone();
                                let line = m.line;
                                let label = format!(
                                    "{}:{}: {}",
                                    path.file_name()
                                        .map(|n| n.to_string_lossy().to_string())
                                        .unwrap_or_default(),
                                    line + 1,
                                    m.text
                                );
                                items.push(
                                    div()
                                        .id(("fif-row", i))
                                        .w_full()
                                        .px(px(8.0))
                                        .whitespace_nowrap()
                                        .truncate()
                                        .cursor_pointer()
                                        .hover(|style| style.bg(rgb(theme::hover_bg())))
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, window, cx| {
                                                this.open_at_line(path.clone(), line, cx);
                                                this.fif_open = false;
                                                this.focus_active(window, cx);
                                                cx.notify();
                                            },
                                        ))
                                        .child(label),
                                );
                            }
                            items
                        }),
                    )
                    .w_full()
                    .h_full(),
                )
        });
        let status = self.fif_status.clone();
        div()
            .key_context("FindInFilesPanel")
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(8.0))
            .py(px(6.0))
            .bg(rgb(theme::panel_bg()))
            .border_t_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .child(row(
                self.loc.get("find.label"),
                input_box(self.fif_pattern_input.clone()).into_any_element(),
            ))
            .child(row(
                self.loc.get("fif.folder"),
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.0))
                    .child(input_box(self.fif_dir_input.clone()))
                    .child(panel_button(
                        self.loc.get("fif.find_all").to_string(),
                        "fif-run",
                        cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.do_find_in_files(cx);
                        }),
                    ))
                    .child(panel_button(
                        self.loc.get("find.close").to_string(),
                        "fif-close",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.fif_open = false;
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    ))
                    .into_any_element(),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_color(rgb(theme::text_muted()))
                    .when(self.fif_running, |el| {
                        el.child(crate::components::Spinner::new(px(12.0)))
                    })
                    .child(status),
            )
            .children(results_list)
    }

    fn render_find_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let input_box = |input: gpui::Entity<TextInput>| {
            div()
                .flex_1()
                .min_w_0()
                .h(px(text_input::INPUT_HEIGHT))
                .border_1()
                .border_color(rgb(theme::chrome_border()))
                .rounded_md()
                .overflow_hidden()
                .child(input)
        };

        let find_row = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .w(px(64.0))
                    .flex_shrink_0()
                    .text_right()
                    .child(self.loc.get("find.label").to_string()),
            )
            .child(input_box(self.find_input.clone()))
            .child(
                crate::components::Disclosure::new(
                    "find-history",
                    self.history_menu == Some(HistoryKind::Find),
                )
                .tooltip(crate::components::Tooltip::text("Find history"))
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.history_menu = if this.history_menu == Some(HistoryKind::Find) {
                        None
                    } else {
                        Some(HistoryKind::Find)
                    };
                    cx.notify();
                })),
            )
            .child(panel_button(
                self.loc.get("find.next").to_string(),
                "find-next",
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    let forward = !this.backward;
                    this.do_find(forward, cx);
                }),
            ))
            .child(panel_button(
                self.loc.get("find.prev").to_string(),
                "find-prev",
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    let forward = this.backward;
                    this.do_find(forward, cx);
                }),
            ))
            .child(panel_button(
                self.loc.get("find.count").to_string(),
                "find-count",
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.do_count(cx);
                }),
            ))
            .child(
                div()
                    .min_w(px(48.0))
                    .flex()
                    .items_center()
                    .when_some(self.match_count, |el, n| {
                        el.child(crate::components::CountBadge::new(n))
                    }),
            )
            .child(panel_button(
                self.loc.get("find.mark_all").to_string(),
                "find-mark-all",
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.do_mark_all(cx);
                }),
            ))
            .child(panel_button(
                self.loc.get("find.clear_marks").to_string(),
                "find-clear-marks",
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.do_clear_marks(cx);
                }),
            ))
            .child(panel_button(
                self.loc.get("find.close").to_string(),
                "find-close",
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.on_close_panel(&ClosePanel, window, cx);
                }),
            ));

        let replace_row = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .w(px(64.0))
                    .flex_shrink_0()
                    .text_right()
                    .child(self.loc.get("find.replace_label").to_string()),
            )
            .child(input_box(self.replace_input.clone()))
            .child(
                crate::components::Disclosure::new(
                    "replace-history",
                    self.history_menu == Some(HistoryKind::Replace),
                )
                .tooltip(crate::components::Tooltip::text("Replace history"))
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.history_menu = if this.history_menu == Some(HistoryKind::Replace) {
                        None
                    } else {
                        Some(HistoryKind::Replace)
                    };
                    cx.notify();
                })),
            )
            .child(panel_button(
                self.loc.get("find.replace_one").to_string(),
                "replace-one",
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.do_replace(cx);
                }),
            ))
            .child(panel_button(
                self.loc.get("find.replace_all").to_string(),
                "replace-all",
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.do_replace_all(cx);
                }),
            ));

        let options_row = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(div().w(px(64.0)).flex_shrink_0())
            .child(toggle_chip(
                self.loc.get("opt.match_case").to_string(),
                "opt-match-case",
                self.match_case,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.match_case = !this.match_case;
                    this.search_scope = None;
                    this.search_scope_ready = false;
                    cx.notify();
                }),
            ))
            .child(toggle_chip(
                self.loc.get("opt.whole_word").to_string(),
                "opt-whole-word",
                self.whole_word,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.whole_word = !this.whole_word;
                    this.search_scope = None;
                    this.search_scope_ready = false;
                    cx.notify();
                }),
            ))
            .child(toggle_chip(
                self.loc.get("opt.regex").to_string(),
                "opt-regex",
                self.regex,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.regex = !this.regex;
                    this.search_scope = None;
                    this.search_scope_ready = false;
                    cx.notify();
                }),
            ))
            .child(toggle_chip(
                self.loc.get("opt.wrap").to_string(),
                "opt-wrap",
                self.wrap_around,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.wrap_around = !this.wrap_around;
                    this.search_scope = None;
                    this.search_scope_ready = false;
                    cx.notify();
                }),
            ))
            .child(toggle_chip(
                self.loc.get("opt.in_selection").to_string(),
                "opt-in-selection",
                self.in_selection,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.in_selection = !this.in_selection;
                    this.search_scope = None;
                    this.search_scope_ready = false;
                    cx.notify();
                }),
            ))
            .child(toggle_chip(
                self.loc.get("opt.backward").to_string(),
                "opt-backward",
                self.backward,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.backward = !this.backward;
                    cx.notify();
                }),
            ))
            .child(toggle_chip(
                self.loc.get("opt.fold_kana").to_string(),
                "opt-fold-kana",
                self.fold_kana,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.fold_kana = !this.fold_kana;
                    this.search_scope = None;
                    this.search_scope_ready = false;
                    cx.notify();
                }),
            ));

        let history_row = self.history_menu.map(|kind| {
            let entries = match kind {
                HistoryKind::Find => self.config.find_history.clone(),
                HistoryKind::Replace => self.config.replace_history.clone(),
            };
            let items: Vec<gpui::AnyElement> = entries
                .iter()
                .take(8)
                .enumerate()
                .map(|(i, entry)| {
                    let label = entry.clone();
                    let entry = entry.clone();
                    div()
                        .id(("hist-item", i))
                        .px(px(8.0))
                        .py(px(2.0))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::hover_bg())))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            let input = match kind {
                                HistoryKind::Find => this.find_input.clone(),
                                HistoryKind::Replace => this.replace_input.clone(),
                            };
                            input.update(cx, |input, cx| input.set_value(entry.clone(), cx));
                            this.history_menu = None;
                            cx.notify();
                        }))
                        .child(label)
                        .into_any_element()
                })
                .collect();
            div()
                .flex()
                .flex_col()
                .px(px(72.0))
                .text_color(rgb(theme::text_muted()))
                .children(items)
        });

        div()
            .key_context("FindPanel")
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(8.0))
            .py(px(6.0))
            .bg(rgb(theme::panel_bg()))
            .border_t_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .child(find_row)
            .children(self.replace_mode.then_some(replace_row))
            .children(history_row)
            .child(options_row)
    }

    fn render_goto_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .key_context("GoToPanel")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(340.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(self.loc.get("goto.label").to_string())
                    .child(
                        div()
                            .h(px(text_input::INPUT_HEIGHT))
                            .border_1()
                            .border_color(rgb(theme::chrome_border()))
                            .rounded_md()
                            .overflow_hidden()
                            .child(self.goto_input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.go").to_string(),
                                "goto-go",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.confirm_goto(window, cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "goto-cancel",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.goto_open = false;
                                    this.focus_active(window, cx);
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }

    fn render_macro_name_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .key_context("MacroNamePanel")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(360.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(self.loc.get("dialog.macro_name").to_string())
                    .child(
                        div()
                            .h(px(text_input::INPUT_HEIGHT))
                            .border_1()
                            .border_color(rgb(theme::chrome_border()))
                            .rounded_md()
                            .overflow_hidden()
                            .child(self.macro_name_input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.save").to_string(),
                                "macro-name-save",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.confirm_save_macro(window, cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "macro-name-cancel",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.macro_name_open = false;
                                    this.focus_active(window, cx);
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }

    fn render_macro_manage_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows: Vec<gpui::AnyElement> = (0..self.macros.len())
            .map(|i| {
                let name = self.macros[i].name.clone();
                let steps = self.macros[i].steps.len();
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .py(px(2.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(format!("{name} ({steps} steps)")),
                    )
                    .child(
                        div()
                            .id(("macro-play", i))
                            .px(px(8.0))
                            .py(px(1.0))
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(theme::chrome_border()))
                            .bg(rgb(theme::surface()))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::hover_bg())))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.play_named_macro(i, window, cx);
                            }))
                            .child(self.loc.get("find.next").to_string()),
                    )
                    .child(
                        div()
                            .id(("macro-del", i))
                            .px(px(8.0))
                            .py(px(1.0))
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(theme::chrome_border()))
                            .bg(rgb(theme::surface()))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::danger_bg())))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.delete_macro(i, cx);
                            }))
                            .child(self.loc.get("button.delete").to_string()),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .key_context("MacroManagePanel")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(420.0))
                    .max_h(px(400.0))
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
                    .child(self.loc.get("dialog.macro_manage").to_string())
                    .children(rows)
                    .child(div().flex().justify_end().child(dialog_button(
                        self.loc.get("button.close").to_string(),
                        "macro-manage-close",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.macro_manage_open = false;
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    ))),
            )
    }

    /// Reload the UDL table from disk and re-apply it to every tab.
    fn reload_udl_table(&mut self, cx: &mut Context<Self>) {
        self.udl_table = npp_core::udl::UdlTable::load();
        let views: Vec<gpui::Entity<EditorView>> =
            self.tabs.iter().map(|t| t.view.clone()).collect();
        for view in views {
            let udl = self.udl_for_view(&view, cx);
            view.update(cx, |v, cx| v.set_udl(udl, cx));
        }
    }

    /// Save the UDL currently described by the dialog form.
    fn save_udl_from_form(&mut self, cx: &mut Context<Self>) {
        let name = self.udl_name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.udl_status = "Enter a language name".to_string();
            cx.notify();
            return;
        }
        let ext_raw = self.udl_ext_input.read(cx).value().to_string();
        let extensions: Vec<String> = ext_raw
            .split_whitespace()
            .map(|s| s.trim_start_matches('.').to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let keywords = self.udl_keywords_input.read(cx).value().to_string();
        let mut def = npp_core::udl::UdlDef {
            name,
            extensions,
            keywords: Vec::new(),
            comment_line: None,
            comment_start: None,
            comment_end: None,
            styles: Vec::new(),
            case_ignored: true,
        };
        if !keywords.trim().is_empty() {
            def.keywords
                .push(("Keywords1".to_string(), keywords.trim().to_string()));
        }
        match npp_core::udl::UdlTable::save_udl(&def) {
            Ok(path) => {
                self.udl_status = format!("Saved {}", path.display());
                self.reload_udl_table(cx);
                // Clear the form.
                self.udl_name_input.update(cx, |i, cx| i.set_value("", cx));
                self.udl_ext_input.update(cx, |i, cx| i.set_value("", cx));
                self.udl_keywords_input
                    .update(cx, |i, cx| i.set_value("", cx));
            }
            Err(e) => self.udl_status = format!("Save failed: {e}"),
        }
        cx.notify();
    }

    fn render_stats_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let stats = self
            .tabs
            .get(self.active_index())
            .map(|tab| {
                let v = tab.view.read(cx);
                let state = &v.state;
                let (sel_start, sel_end) = state.selection();
                [
                    ("stats.lines", state.line_count()),
                    ("stats.words", state.word_count()),
                    ("stats.chars", state.char_len()),
                    ("stats.paragraphs", state.paragraph_count()),
                    ("stats.selection", sel_end.saturating_sub(sel_start)),
                ]
            })
            .unwrap_or([("stats.lines", 0); 5]);
        let rows: Vec<gpui::AnyElement> = stats
            .iter()
            .map(|(key, value)| {
                div()
                    .flex()
                    .justify_between()
                    .gap(px(24.0))
                    .px(px(4.0))
                    .child(self.loc.get(key).to_string())
                    .child(
                        div()
                            .text_color(rgb(theme::text_muted()))
                            .child(format!("{value}")),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .id("stats-backdrop")
            .key_context("DocStatistics")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(320.0))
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
                            .child(self.loc.get("dialog.doc_statistics").to_string()),
                    )
                    .children(rows)
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(rgb(theme::chrome_border()))
                            .child(dialog_button(
                                self.loc.get("button.close").to_string(),
                                "stats-close",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.stats_open = false;
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }

    fn render_udl_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let udls: Vec<(String, String)> = self
            .udl_table
            .all()
            .iter()
            .map(|d| (d.name.clone(), d.extensions.join(" ")))
            .collect();
        let rows: Vec<gpui::AnyElement> = udls
            .iter()
            .enumerate()
            .map(|(i, (name, ext))| {
                let name_del = name.clone();
                let label = if ext.is_empty() {
                    name.clone()
                } else {
                    format!("{name}  ({ext})")
                };
                div()
                    .id(("udl-row", i))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .py(px(3.0))
                    .child(div().flex_1().min_w_0().child(label))
                    .child(
                        div()
                            .id(("udl-del", i))
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(theme::danger_bg())))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                match npp_core::udl::UdlTable::delete_udl(&name_del) {
                                    Ok(()) => {
                                        this.udl_status = format!("Deleted {name_del}");
                                        this.reload_udl_table(cx);
                                    }
                                    Err(e) => this.udl_status = format!("Delete failed: {e}"),
                                }
                                cx.notify();
                            }))
                            .child(self.loc.get("button.delete").to_string()),
                    )
                    .into_any_element()
            })
            .collect();

        let input_box = |input: gpui::Entity<TextInput>, id: &'static str| {
            div()
                .id(id)
                .flex_1()
                .h(px(text_input::INPUT_HEIGHT))
                .border_1()
                .border_color(rgb(theme::chrome_border()))
                .rounded_md()
                .overflow_hidden()
                .child(input)
        };

        div()
            .key_context("UdlManager")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(480.0))
                    .max_h(px(560.0))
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
                            .child(self.loc.get("dialog.define_language").to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::text_muted()))
                            .child(self.loc.get("udl.installed").to_string()),
                    )
                    .child(
                        div()
                            .id("udl-list")
                            .max_h(px(160.0))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .children(rows),
                    )
                    .child(
                        crate::components::Divider::horizontal()
                            .color(crate::components::DividerColor::Border),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::text_muted()))
                            .child(self.loc.get("udl.new").to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w(px(70.0))
                                    .child(self.loc.get("udl.name").to_string()),
                            )
                            .child(input_box(self.udl_name_input.clone(), "udl-name")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w(px(70.0))
                                    .child(self.loc.get("udl.extensions").to_string()),
                            )
                            .child(input_box(self.udl_ext_input.clone(), "udl-ext")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w(px(70.0))
                                    .child(self.loc.get("udl.keywords").to_string()),
                            )
                            .child(input_box(self.udl_keywords_input.clone(), "udl-kw")),
                    )
                    .children((!self.udl_status.is_empty()).then(|| {
                        crate::components::Banner::new()
                            .severity(crate::components::Severity::from_message(&self.udl_status))
                            .child(self.udl_status.clone())
                    }))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.save").to_string(),
                                "udl-save",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.save_udl_from_form(cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.close").to_string(),
                                "udl-close",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.udl_manager_open = false;
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }

    fn render_ui_lang_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let langs = npp_core::available_languages();
        let current = self.config.lang.clone();
        let rows: Vec<gpui::AnyElement> = langs
            .iter()
            .enumerate()
            .map(|(i, (name, _path))| {
                let label = if name.is_empty() {
                    "English".to_string()
                } else {
                    name.clone()
                };
                let selected = *name == current;
                let name = name.clone();
                let row = div()
                    .id(("uilang", i))
                    .w_full()
                    .px(px(8.0))
                    .py(px(3.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.set_ui_language(&name, window, cx);
                    }))
                    .child(label);
                let row = if selected {
                    row.bg(rgb(theme::hover_bg()))
                } else {
                    row
                };
                row.into_any_element()
            })
            .collect();
        div()
            .key_context("UiLangPanel")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(360.0))
                    .max_h(px(420.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(self.loc.get("dialog.ui_language").to_string())
                    .children(rows)
                    .child(div().flex().justify_end().child(dialog_button(
                        self.loc.get("button.close").to_string(),
                        "uilang-close",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.ui_lang_open = false;
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    ))),
            )
    }

    /// Switch the UI language and persist the choice.
    fn set_ui_language(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.config.lang = name.to_string();
        let _ = self.config.save();
        self.loc = npp_core::Localization::load_named(name);
        self.ui_lang_open = false;
        let label = if name.is_empty() { "English" } else { name };
        self.status_message = Some(format!("UI language: {label}"));
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Current key for a rebindable command (override or default).
    fn current_key(&self, id: &str, default: &str) -> String {
        self.config
            .keybindings
            .get(id)
            .cloned()
            .unwrap_or_else(|| default.to_string())
    }

    /// Select a key-binding row and load its key into the input.
    fn select_key_binding(&mut self, index: usize, cx: &mut Context<Self>) {
        self.keys_selected = Some(index);
        if let Some((id, _, default)) = REBINDABLE_KEYS.get(index) {
            let key = self.current_key(id, default);
            self.keys_input
                .update(cx, |input, cx| input.set_value(key, cx));
        }
        cx.notify();
    }

    /// Apply the input key to the selected command.
    fn apply_key_binding(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.keys_selected else {
            return;
        };
        let Some((id, _, _)) = REBINDABLE_KEYS.get(index) else {
            return;
        };
        let key = self.keys_input.read(cx).value().trim().to_string();
        if key.is_empty() {
            return;
        }
        let leaked: &'static str = Box::leak(key.clone().into_boxed_str());
        if gpui::Keystroke::parse(leaked).is_err() {
            self.status_message = Some(format!("Invalid keystroke: {key}"));
            cx.notify();
            return;
        }
        self.config
            .keybindings
            .insert((*id).to_string(), key.clone());
        let _ = self.config.save();
        self.status_message = Some(format!("Bound \"{id}\" to {key} (restart to apply)"));
        cx.notify();
    }

    /// Remove the override for the selected command (restore the default).
    fn reset_key_binding(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.keys_selected else {
            return;
        };
        let Some((id, _, default)) = REBINDABLE_KEYS.get(index) else {
            return;
        };
        self.config.keybindings.remove(*id);
        let _ = self.config.save();
        self.keys_input
            .update(cx, |input, cx| input.set_value(default.to_string(), cx));
        self.status_message = Some(format!("Reset \"{id}\" to {default}"));
        cx.notify();
    }

    fn render_keys_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows: Vec<gpui::AnyElement> = REBINDABLE_KEYS
            .iter()
            .enumerate()
            .map(|(i, (id, label_key, default))| {
                let label = self.loc.get(label_key).to_string();
                let key = self.current_key(id, default);
                let selected = self.keys_selected == Some(i);
                let row = div()
                    .id(("keybind", i))
                    .w_full()
                    .px(px(8.0))
                    .py(px(3.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.select_key_binding(i, cx);
                    }))
                    .child(div().flex_1().min_w_0().child(label))
                    .child(div().text_color(rgb(theme::text_muted())).child(key));
                let row = if selected {
                    row.bg(rgb(theme::hover_bg()))
                } else {
                    row
                };
                row.into_any_element()
            })
            .collect();
        div()
            .key_context("KeysPanel")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(460.0))
                    .max_h(px(520.0))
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
                    .child(self.loc.get("dialog.key_bindings").to_string())
                    .children(rows)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(text_input::INPUT_HEIGHT))
                                    .border_1()
                                    .border_color(rgb(theme::chrome_border()))
                                    .rounded_md()
                                    .overflow_hidden()
                                    .child(self.keys_input.clone()),
                            )
                            .child(dialog_button(
                                self.loc.get("button.apply").to_string(),
                                "keys-apply",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.apply_key_binding(cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.reset").to_string(),
                                "keys-reset",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.reset_key_binding(cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.close").to_string(),
                                "keys-close",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.keys_open = false;
                                    this.focus_active(window, cx);
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }

    fn render_print_preview(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lines: Vec<gpui::AnyElement> = self
            .print_preview_text
            .lines()
            .map(|line| div().child(line.to_string()).into_any_element())
            .collect();
        div()
            .key_context("PrintPreview")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(640.0))
                    .max_h(px(560.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_color(rgb(theme::text()))
                    .text_size(px(11.0))
                    .child(self.loc.get("dialog.print_preview").to_string())
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .children(lines),
                    )
                    .child(div().flex().justify_end().child(dialog_button(
                        self.loc.get("button.close").to_string(),
                        "print-preview-close",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.print_preview_open = false;
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    ))),
            )
    }

    fn render_about_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let version = env!("CARGO_PKG_VERSION");
        let lines = [
            format!("notepadpp-rs {version}"),
            self.loc.get("about.port").to_string(),
            String::new(),
            self.loc.get("about.license").to_string(),
            self.loc.get("about.upstream").to_string(),
        ];
        div()
            .key_context("AboutPanel")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(460.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .children(lines.into_iter().map(|line| div().child(line)))
                    .child(div().flex().justify_end().pt(px(6.0)).child(dialog_button(
                        self.loc.get("button.close").to_string(),
                        "about-close",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.about_open = false;
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    ))),
            )
    }

    fn render_confirm_dialog(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let name = self
            .tabs
            .get(index)
            .map(|tab| {
                let v = tab.view.read(cx);
                v.state
                    .file_name()
                    .unwrap_or_else(|| format!("new {}", tab.untitled_id))
            })
            .unwrap_or_default();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .occlude()
            .child(
                div()
                    .w(px(440.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(format!("{} ({name})", self.loc.get("confirm.save_changes")))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.save").to_string(),
                                "dlg-save",
                                cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.confirm_save_and_close(index, window, cx)
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.dont_save").to_string(),
                                "dlg-discard",
                                cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.pending_close = None;
                                    this.close_tab(index, window, cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "dlg-cancel",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.pending_close = None;
                                    cx.notify();
                                }),
                            )),
                    ),
            )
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
            let mut q = IPC_QUEUE.lock().unwrap();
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

fn dialog_button(
    label: impl Into<gpui::SharedString>,
    id: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let label = label.into();
    div()
        .id(id)
        .px(px(12.0))
        .py(px(4.0))
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::chrome_border()))
        .bg(rgb(theme::surface_alt()))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme::hover_bg())))
        .on_click(on_click)
        .child(label)
}

fn panel_button(
    label: impl Into<gpui::SharedString>,
    id: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let label = label.into();
    div()
        .id(id)
        .px(px(10.0))
        .py(px(2.0))
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::chrome_border()))
        .bg(rgb(theme::surface()))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme::hover_bg())))
        .on_click(on_click)
        .child(label)
}

fn toggle_chip(
    label: impl Into<gpui::SharedString>,
    id: impl Into<gpui::ElementId>,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let label = label.into();
    let border = if active {
        rgb(theme::accent())
    } else {
        rgb(theme::chrome_border())
    };
    let bg = if active {
        rgb(theme::chip_active_bg())
    } else {
        rgb(theme::surface())
    };
    let fg = if active {
        rgb(theme::accent())
    } else {
        rgb(theme::text())
    };
    div()
        .id(id)
        .px(px(8.0))
        .py(px(2.0))
        .rounded_md()
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme::hover_bg())))
        .on_click(on_click)
        .child(label)
}

fn status_chip(
    label: String,
    id: &'static str,
    active: bool,
    tooltip: impl Into<gpui::SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let bg = if active {
        rgb(theme::chip_active_bg())
    } else {
        rgb(theme::status_bg())
    };
    div()
        .id(id)
        .px(px(6.0))
        .py(px(1.0))
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::chrome_border()))
        .bg(bg)
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme::hover_bg())))
        .tooltip(crate::components::Tooltip::text(tooltip))
        .on_click(on_click)
        .child(label)
}

fn menu_item(
    label: String,
    selected: bool,
    id: impl Into<gpui::ElementId>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.0))
        .px(px(8.0))
        .py(px(3.0))
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme::hover_bg())))
        .on_click(on_click)
        .child(div().w(px(12.0)).child(if selected { "✓" } else { "" }))
        .child(label)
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

/// A draggable area that moves the window (works without OS decorations).
fn window_drag_handle() -> gpui::Div {
    div()
        .flex_1()
        .h_full()
        .cursor(gpui::CursorStyle::OpenHand)
        .on_mouse_down(
            MouseButton::Left,
            |_: &MouseDownEvent, window: &mut Window, _cx: &mut App| {
                window.start_window_move();
            },
        )
}

/// Approximate left offset (px) of a top-level menu label.
fn menu_x(index: usize, labels: &[&str]) -> f32 {
    let mut x = 8.0;
    for (i, label) in labels.iter().enumerate() {
        if i == index {
            return x;
        }
        x += menu_label_width(label) + 14.0;
    }
    x
}

/// Approximate advance width (px) of a menu label at the menu font size.
fn menu_label_width(label: &str) -> f32 {
    label
        .chars()
        .map(|c| if is_wide_char(c) { 14.4 } else { 7.2 })
        .sum()
}

/// Whether `c` occupies a full-width cell (CJK, Hangul, full-width forms).
fn is_wide_char(c: char) -> bool {
    matches!(
        c as u32,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
    )
}

fn settings_section(title: &str) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .pt(px(6.0))
        .text_color(rgb(theme::text_muted()))
        .child(crate::components::Divider::horizontal())
        .child(title.to_string())
}

fn settings_row(label: &str, control: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(div().flex_shrink_0().child(label.to_string()))
        .child(control)
}

fn stepper(
    value: String,
    on_minus: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_plus: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    id_minus: &'static str,
    id_plus: &'static str,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(small_button("−", id_minus, on_minus))
        .child(div().w(px(44.0)).text_center().child(value))
        .child(small_button("+", id_plus, on_plus))
}

fn small_button(
    label: &'static str,
    id: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(8.0))
        .py(px(1.0))
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::chrome_border()))
        .bg(rgb(theme::surface()))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme::hover_bg())))
        .on_click(on_click)
        .child(label)
}

fn picker_button(
    label: String,
    id: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(240.0))
        .px(px(8.0))
        .py(px(2.0))
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::chrome_border()))
        .bg(rgb(theme::surface()))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme::hover_bg())))
        .on_click(on_click)
        .child(label)
}

/// A compact title-bar button (minimize / maximize / close).
fn window_control_button(
    label: String,
    id: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_shrink_0()
        .w(px(28.0))
        .h(px(20.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme::hover_bg())))
        .on_click(on_click)
        .child(label)
}

fn toolbar_button(
    label: &'static str,
    id: &'static str,
    tooltip: impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(8.0))
        .py(px(2.0))
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::chrome_border()))
        .bg(rgb(theme::surface()))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme::hover_bg())))
        .tooltip(tooltip)
        .on_click(on_click)
        .child(label)
}

fn register_key_bindings(cx: &mut App, overrides: &std::collections::HashMap<String, String>) {
    let kb = |id: &str, default: &'static str| -> &'static str {
        match overrides.get(id) {
            Some(key) => {
                let leaked: &'static str = Box::leak(key.clone().into_boxed_str());
                if gpui::Keystroke::parse(leaked).is_ok() {
                    leaked
                } else {
                    default
                }
            }
            None => default,
        }
    };
    cx.bind_keys([
        KeyBinding::new(kb("new", "ctrl-n"), NewTab, None),
        KeyBinding::new(kb("open", "ctrl-o"), OpenFile, None),
        KeyBinding::new(kb("save", "ctrl-s"), SaveFile, None),
        KeyBinding::new(kb("save_as", "ctrl-shift-s"), SaveFileAs, None),
        KeyBinding::new(kb("print", "ctrl-p"), Print, None),
        KeyBinding::new(kb("close_tab", "ctrl-w"), CloseTab, None),
        KeyBinding::new(kb("quit", "ctrl-q"), QuitApp, None),
        KeyBinding::new(kb("next_tab", "ctrl-tab"), NextTab, None),
        KeyBinding::new(kb("prev_tab", "ctrl-shift-tab"), PrevTab, None),
        KeyBinding::new(kb("find", "ctrl-f"), OpenFind, None),
        KeyBinding::new(kb("replace", "ctrl-h"), OpenReplace, None),
        KeyBinding::new(kb("goto", "ctrl-g"), OpenGoToLine, None),
        KeyBinding::new(kb("settings", "ctrl-,"), OpenSettings, None),
        KeyBinding::new(kb("split", "ctrl-\\"), ToggleSplit, None),
        KeyBinding::new(kb("outline", "ctrl-shift-o"), ToggleOutline, None),
        KeyBinding::new(kb("document_map", "ctrl-shift-m"), ToggleDocumentMap, None),
        KeyBinding::new(kb("navigate_back", "alt-left"), NavigateBack, None),
        KeyBinding::new(kb("navigate_forward", "alt-right"), NavigateForward, None),
        KeyBinding::new(kb("column_editor", "alt-c"), OpenColumnEditor, None),
        KeyBinding::new(kb("macro_record", "ctrl-shift-r"), MacroRecord, None),
        KeyBinding::new(kb("macro_play", "ctrl-shift-p"), MacroPlay, None),
        KeyBinding::new(kb("compare", "alt-d"), CompareFiles, None),
        KeyBinding::new(kb("find_next", "f3"), FindNext, None),
        KeyBinding::new(kb("find_prev", "shift-f3"), FindPrev, None),
        KeyBinding::new(kb("close_panel", "escape"), ClosePanel, None),
        KeyBinding::new("enter", FindNext, Some("FindPanel")),
        KeyBinding::new("enter", ConfirmGoToLine, Some("GoToPanel")),
        KeyBinding::new("f5", RunCommand, None),
        KeyBinding::new("enter", ConfirmSaveMacro, Some("MacroNamePanel")),
        KeyBinding::new("f11", ToggleFullScreen, None),
        KeyBinding::new("ctrl-shift-f", OpenFindInFiles, None),
        // Text inputs in the find / replace / go-to-line panels
        KeyBinding::new("backspace", text_input::InputBackspace, Some("TextInput")),
        KeyBinding::new("delete", text_input::InputDelete, Some("TextInput")),
        KeyBinding::new("left", text_input::InputLeft, Some("TextInput")),
        KeyBinding::new("right", text_input::InputRight, Some("TextInput")),
        KeyBinding::new("home", text_input::InputHome, Some("TextInput")),
        KeyBinding::new("end", text_input::InputEnd, Some("TextInput")),
        KeyBinding::new("ctrl-a", text_input::InputSelectAll, Some("TextInput")),
        KeyBinding::new("ctrl-c", text_input::InputCopy, Some("TextInput")),
        KeyBinding::new("ctrl-x", text_input::InputCut, Some("TextInput")),
        KeyBinding::new("ctrl-v", text_input::InputPaste, Some("TextInput")),
        // Editor
        KeyBinding::new("backspace", editor_view::Backspace, Some("Editor")),
        KeyBinding::new("delete", editor_view::Delete, Some("Editor")),
        KeyBinding::new("enter", editor_view::Enter, Some("Editor")),
        KeyBinding::new("tab", editor_view::Tab, Some("Editor")),
        KeyBinding::new("shift-tab", editor_view::Unindent, Some("Editor")),
        KeyBinding::new("ctrl-d", editor_view::DuplicateLine, Some("Editor")),
        KeyBinding::new("ctrl-l", editor_view::DeleteLine, Some("Editor")),
        KeyBinding::new("ctrl-shift-up", editor_view::MoveLineUp, Some("Editor")),
        KeyBinding::new("ctrl-shift-down", editor_view::MoveLineDown, Some("Editor")),
        KeyBinding::new("ctrl-b", editor_view::MatchBracket, Some("Editor")),
        KeyBinding::new("escape", editor_view::DismissCompletion, Some("Editor")),
        KeyBinding::new("ctrl-alt-f", editor_view::ToggleFold, Some("Editor")),
        KeyBinding::new("alt-0", editor_view::FoldAll, Some("Editor")),
        KeyBinding::new("alt-shift-0", editor_view::UnfoldAll, Some("Editor")),
        KeyBinding::new("ctrl-alt-down", editor_view::AddCaretBelow, Some("Editor")),
        KeyBinding::new("ctrl-alt-up", editor_view::AddCaretAbove, Some("Editor")),
        KeyBinding::new("ctrl-f2", editor_view::ToggleBookmark, Some("Editor")),
        KeyBinding::new("f2", editor_view::NextBookmark, Some("Editor")),
        KeyBinding::new("shift-f2", editor_view::PrevBookmark, Some("Editor")),
        KeyBinding::new("alt-down", editor_view::NextChange, Some("Editor")),
        KeyBinding::new("alt-up", editor_view::PrevChange, Some("Editor")),
        KeyBinding::new("ctrl-=", editor_view::ZoomIn, Some("Editor")),
        KeyBinding::new("ctrl--", editor_view::ZoomOut, Some("Editor")),
        KeyBinding::new("ctrl-0", editor_view::ZoomReset, Some("Editor")),
        KeyBinding::new("left", editor_view::Left, Some("Editor")),
        KeyBinding::new("right", editor_view::Right, Some("Editor")),
        KeyBinding::new("up", editor_view::Up, Some("Editor")),
        KeyBinding::new("down", editor_view::Down, Some("Editor")),
        KeyBinding::new("shift-left", editor_view::SelectLeft, Some("Editor")),
        KeyBinding::new("shift-right", editor_view::SelectRight, Some("Editor")),
        KeyBinding::new("shift-up", editor_view::SelectUp, Some("Editor")),
        KeyBinding::new("shift-down", editor_view::SelectDown, Some("Editor")),
        KeyBinding::new("home", editor_view::Home, Some("Editor")),
        KeyBinding::new("end", editor_view::End, Some("Editor")),
        KeyBinding::new("shift-home", editor_view::SelectHome, Some("Editor")),
        KeyBinding::new("shift-end", editor_view::SelectEnd, Some("Editor")),
        KeyBinding::new("ctrl-home", editor_view::DocStart, Some("Editor")),
        KeyBinding::new("ctrl-end", editor_view::DocEnd, Some("Editor")),
        KeyBinding::new(
            "ctrl-shift-home",
            editor_view::SelectDocStart,
            Some("Editor"),
        ),
        KeyBinding::new("ctrl-shift-end", editor_view::SelectDocEnd, Some("Editor")),
        KeyBinding::new("ctrl-left", editor_view::WordLeft, Some("Editor")),
        KeyBinding::new("ctrl-right", editor_view::WordRight, Some("Editor")),
        KeyBinding::new(
            "ctrl-shift-left",
            editor_view::SelectWordLeft,
            Some("Editor"),
        ),
        KeyBinding::new(
            "ctrl-shift-right",
            editor_view::SelectWordRight,
            Some("Editor"),
        ),
        KeyBinding::new("pageup", editor_view::PageUp, Some("Editor")),
        KeyBinding::new("pagedown", editor_view::PageDown, Some("Editor")),
        KeyBinding::new("shift-pageup", editor_view::SelectPageUp, Some("Editor")),
        KeyBinding::new(
            "shift-pagedown",
            editor_view::SelectPageDown,
            Some("Editor"),
        ),
        KeyBinding::new("ctrl-a", editor_view::SelectAll, Some("Editor")),
        KeyBinding::new("ctrl-z", editor_view::Undo, Some("Editor")),
        KeyBinding::new("ctrl-y", editor_view::Redo, Some("Editor")),
        KeyBinding::new("ctrl-shift-z", editor_view::Redo, Some("Editor")),
        KeyBinding::new("ctrl-c", editor_view::Copy, Some("Editor")),
        KeyBinding::new("ctrl-x", editor_view::Cut, Some("Editor")),
        KeyBinding::new("ctrl-v", editor_view::Paste, Some("Editor")),
        KeyBinding::new("alt-p", editor_view::TogglePreview, Some("Editor")),
    ]);
}

pub fn run(files: Vec<PathBuf>) {
    // IPC: start listening for files from secondary instances.
    {
        let config = Config::load();
        if !config.multi_instance {
            npp_core::ipc::start_server(
                &npp_core::Config::config_dir(),
                Box::new(move |paths| {
                    let mut q = IPC_QUEUE.lock().unwrap();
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
            cx.on_action(|_: &QuitApp, cx: &mut App| cx.quit());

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
