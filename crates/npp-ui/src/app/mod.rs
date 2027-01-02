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
mod chrome;
mod document_map;
mod file_dialogs;
mod file_ops;
mod find_panels;
mod keys_dialog;
mod macro_dialogs;
mod menu_ui;
mod modal_dialogs;
mod print_dialog;
mod project_panel;
mod remote_panel;
mod search_actions;
mod settings_actions;
mod settings_dialog;
use settings_dialog::SettingsCategory;
pub(crate) mod shell_open;
mod status_bar;
mod style_dialog;
mod tab_menu;
mod tool_dialogs;
mod tools_ui;
pub use actions::*;

use crate::fonts;
use crate::helpers::*;
use crate::text_input::{self, TextInput};
use crate::theme;

/// IPC queue: file paths received from secondary instances.
/// Global clipboard history (max 30 entries).
pub(crate) static CLIP_HISTORY: std::sync::Mutex<std::collections::VecDeque<String>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

static IPC_QUEUE: std::sync::LazyLock<std::sync::Mutex<Vec<npp_core::ipc::LaunchRequest>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(Vec::new()));

pub struct Tab {
    pub view: gpui::Entity<EditorView>,
    pub untitled_id: usize,
    /// Stable session-id-style identifier (shown in the status bar and saved
    /// with the session / workspace).
    pub doc_id: String,
    /// Pinned tabs cannot be closed accidentally.
    pub pinned: bool,
    /// Index into `TAB_COLORS` for the tab's accent colour.
    pub color: Option<u8>,
    /// User-assigned title for an untitled tab.
    pub custom_title: Option<String>,
    /// Observation subscription for this tab's view, dropped when the tab closes.
    _view_subscription: Subscription,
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
const TAB_COLORS: &[u32] = &[0x2F6FDE, 0x2FA84F, 0xE0A020, 0xD04040, 0x8040C0];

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
    IndentLanguage,
    ExcludeLanguage,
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
    /// Tab index waiting for the reload confirmation (discard unsaved changes).
    pending_reload: Option<usize>,
    /// Tab index waiting for the "Move to Recycle Bin?" confirmation.
    pending_delete: Option<usize>,
    /// Path waiting for the 2 GB huge-file confirmation.
    pending_huge_file: Option<PathBuf>,
    /// Bypass the huge-file prompt while confirming the open.
    skip_huge_file_warning: bool,
    /// Doc IDs queued for a multi-tab close (waits for each dirty-tab prompt).
    pending_close_queue: Vec<String>,
    /// Open tab context menu (tab index + window position).
    tab_menu: Option<tab_menu::TabMenu>,
    /// Parsed `<config_dir>/tabContextMenu.xml` when present.
    tab_menu_custom: Option<Vec<npp_core::TabContextMenuItem>>,
    /// Rename dialog state.
    rename_open: bool,
    rename_index: Option<usize>,
    rename_input: gpui::Entity<TextInput>,
    /// When true, Quit will proceed after pending_close resolves.
    pending_quit: bool,
    /// Whether shared session/backup files must not be read or modified
    /// (--new-instance, or another live instance owns the IPC lock).
    isolated_state: bool,
    /// Unix-ns save timestamp of the session restored at startup.
    session_saved_at: u64,
    /// A native save dialog opened from the unsaved-change prompt is active.
    confirm_save_inflight: bool,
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
    /// One-shot `--encoding` override applied while opening startup documents.
    launch_encoding_override: Option<Encoding>,
    status_menu: Option<StatusMenu>,
    settings_open: bool,
    settings_draft: Config,
    settings_font_input: gpui::Entity<TextInput>,
    settings_dir_input: gpui::Entity<TextInput>,
    settings_backup_dir_input: gpui::Entity<TextInput>,
    settings_delimiter_chars_input: gpui::Entity<TextInput>,
    settings_uri_schemes_input: gpui::Entity<TextInput>,
    settings_cloud_path_input: gpui::Entity<TextInput>,
    settings_search_custom_input: gpui::Entity<TextInput>,
    settings_picker: SettingsPicker,
    /// Category selected in the settings dialog sidebar.
    settings_category: SettingsCategory,
    /// Language whose indentation override is edited in Preferences.
    settings_indent_language: String,
    /// Language whose Language-menu visibility is edited in Preferences.
    settings_excluded_language: String,
    /// Whether the function-list side panel is shown.
    outline_open: bool,
    /// Whether the document map (minimap) is shown.
    document_map_open: bool,
    /// Cached document-map bucket widths keyed by (doc id, version, line count).
    #[allow(clippy::type_complexity)]
    map_cache: Option<(String, u64, usize, Vec<(usize, String)>)>,
    /// Cached outline keyed by (doc id, document version, language).
    outline_cache: Option<(String, u64, npp_core::Language, Vec<npp_core::OutlineEntry>)>,
    /// Index of the open top-level menu, if any.
    menu_open: Option<usize>,
    /// Whether the Recent Files submenu inside the File menu is open.
    recent_submenu_open: bool,
    /// Open first-letter group in the compact Language menu.
    lang_submenu_open: Option<char>,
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
    /// Generation counter for restarting the auto-save task.
    autosave_generation: u64,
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
    nav_history: Vec<(String, usize, usize)>,
    nav_history_index: usize,
    macro_manage_open: bool,
    // ---- run dialog --------------------------------------------------------
    run_open: bool,
    run_command: gpui::Entity<TextInput>,
    // ---- user defined languages -----------------------------------------
    udl_table: npp_core::udl::UdlTable,
    /// Whether the UDL manager dialog is open.
    udl_manager_open: bool,
    /// Name of the installed UDL being edited (`None` = new UDL).
    udl_editing_old_name: Option<String>,
    /// UDL editor form inputs.
    udl_name_input: gpui::Entity<TextInput>,
    udl_ext_input: gpui::Entity<TextInput>,
    udl_keywords_input: gpui::Entity<TextInput>,
    udl_keywords2_input: gpui::Entity<TextInput>,
    udl_keywords3_input: gpui::Entity<TextInput>,
    udl_keywords4_input: gpui::Entity<TextInput>,
    udl_keywords5_input: gpui::Entity<TextInput>,
    udl_keywords6_input: gpui::Entity<TextInput>,
    udl_keywords7_input: gpui::Entity<TextInput>,
    udl_keywords8_input: gpui::Entity<TextInput>,
    udl_comment_line_input: gpui::Entity<TextInput>,
    udl_comment_start_input: gpui::Entity<TextInput>,
    udl_comment_end_input: gpui::Entity<TextInput>,
    udl_case_ignored: bool,
    /// Vocabulary inputs (operators, numbers, delimiters, keyword prefixes).
    udl_operators1_input: gpui::Entity<TextInput>,
    udl_operators2_input: gpui::Entity<TextInput>,
    udl_number_prefix1_input: gpui::Entity<TextInput>,
    udl_number_prefix2_input: gpui::Entity<TextInput>,
    udl_number_extras1_input: gpui::Entity<TextInput>,
    udl_number_extras2_input: gpui::Entity<TextInput>,
    udl_number_suffix1_input: gpui::Entity<TextInput>,
    udl_number_suffix2_input: gpui::Entity<TextInput>,
    udl_number_range_input: gpui::Entity<TextInput>,
    udl_decimal_separator_input: gpui::Entity<TextInput>,
    udl_delimiters_input: gpui::Entity<TextInput>,
    udl_keyword_prefix_input: gpui::Entity<TextInput>,
    /// Status message inside the UDL dialog.
    udl_status: String,
    /// Whether the document statistics dialog is open.
    stats_open: bool,
    /// Whether the UI-language picker is open.
    ui_lang_open: bool,
    /// Print settings dialog.
    print_settings_open: bool,
    print_settings_draft: npp_core::pdf::PrintSettings,
    print_header_left_input: gpui::Entity<TextInput>,
    print_header_middle_input: gpui::Entity<TextInput>,
    print_header_right_input: gpui::Entity<TextInput>,
    print_header_font_input: gpui::Entity<TextInput>,
    print_footer_font_input: gpui::Entity<TextInput>,
    print_footer_left_input: gpui::Entity<TextInput>,
    print_footer_middle_input: gpui::Entity<TextInput>,
    print_footer_right_input: gpui::Entity<TextInput>,
    print_page_from_input: gpui::Entity<TextInput>,
    print_page_to_input: gpui::Entity<TextInput>,
    /// Open find/replace history dropdown.
    clipboard_history: Vec<String>,
    char_panel_open: bool,
    remote_open: bool,
    /// Active FTP/FTPS/SFTP session and its directory listing.
    remote_session: Option<npp_core::remote::RemoteSession>,
    remote_protocol: npp_core::remote::RemoteProtocol,
    remote_use_ssh_agent: bool,
    remote_accept_invalid_certs: bool,
    remote_passive: bool,
    remote_data_protection: npp_core::remote::FtpDataProtection,
    remote_files: Vec<npp_core::remote::RemoteFile>,
    remote_status: String,
    /// Decrypted remote connection profiles cached while the panel is open.
    remote_connections: Vec<npp_core::remote::RemoteConnection>,
    /// Whether loading the connection store failed; saving is refused until a
    /// reload succeeds so an empty or stale cache cannot overwrite profiles.
    remote_connections_load_failed: bool,
    /// In-memory master password used to encrypt/decrypt `remote-connections.json`.
    remote_master_password: Option<npp_core::remote::MasterPassword>,
    /// Master password prompt input (masked).
    remote_master_password_input: gpui::Entity<TextInput>,
    /// Pending unknown SFTP host key awaiting explicit TOFU confirmation.
    remote_host_key_prompt: Option<remote_panel::RemoteHostKeyPrompt>,
    /// Quick-connect form inputs.
    remote_host_input: gpui::Entity<TextInput>,
    remote_user_input: gpui::Entity<TextInput>,
    remote_pass_input: gpui::Entity<TextInput>,
    remote_key_input: gpui::Entity<TextInput>,
    remote_passphrase_input: gpui::Entity<TextInput>,
    remote_ca_cert_input: gpui::Entity<TextInput>,
    remote_client_cert_input: gpui::Entity<TextInput>,
    remote_client_key_input: gpui::Entity<TextInput>,
    remote_client_key_passphrase_input: gpui::Entity<TextInput>,
    remote_name_input: gpui::Entity<TextInput>,
    remote_port_input: gpui::Entity<TextInput>,
    remote_dir_input: gpui::Entity<TextInput>,
    history_menu: Option<HistoryKind>,
    /// Distraction-free mode: hide the chrome and show only the editor.
    zen_mode: bool,
    // ---- find in files ---------------------------------------------------
    fif_open: bool,
    fif_pattern_input: gpui::Entity<TextInput>,
    fif_replace_input: gpui::Entity<TextInput>,
    fif_dir_input: gpui::Entity<TextInput>,
    fif_filter_input: gpui::Entity<TextInput>,
    fif_results: Vec<npp_core::FileMatch>,
    fif_status: String,
    /// Whether a Find in Files search is running in the background.
    fif_running: bool,
    /// Generation counter so stale background Find in Files results are ignored.
    fif_generation: u64,
    fif_recursive: bool,
    fif_include_hidden: bool,
    fif_project_panels: [bool; 3],
    /// Pending Replace in Files confirmation (upstream shows a modal prompt).
    pending_fif_replace: Option<find_panels::FifReplaceRequest>,
    /// Search match count from the last Count action.
    match_count: Option<usize>,
    // ---- folder tree -----------------------------------------------------
    // ---- style configurator ---------------------------------------------
    style_overrides: npp_core::UserStyles,
    style_dialog_open: bool,
    style_lexer: Option<String>,
    style_selected: Option<usize>,
    style_color_input: gpui::Entity<TextInput>,
    style_bold: bool,
    style_italic: bool,
    folder_root: Option<PathBuf>,
    folder_expanded: std::collections::BTreeSet<PathBuf>,
    folder_open: bool,
    // ---- project panels 1/2/3 -------------------------------------------
    project_panels: [project_panel::ProjectPanelState; 3],
    project_panels_open: [bool; 3],
    active_project_panel: usize,
    project_panel_focus: FocusHandle,
    project_menu: Option<project_panel::ProjectMenu>,
    project_dialog: Option<project_panel::ProjectDialog>,
    project_dirty_prompt: Option<project_panel::ProjectDirtyPrompt>,
    project_dirty_save_inflight: bool,
    /// Restore editor focus after an asynchronous project save closes the
    /// dirty-workspace prompt.
    project_dirty_restore_focus: bool,
    project_input: gpui::Entity<TextInput>,
    /// Panel index awaiting the "workspace modified" prompt while quitting.
    pending_project_quit: Option<usize>,
    project_quit_cursor: usize,
    project_quit_save_inflight: bool,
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

/// Command-line launch options for the initial UI instance.
#[derive(Default)]
pub struct LaunchOptions {
    pub goto: Option<(PathBuf, usize, usize)>,
    pub diff: Option<(PathBuf, PathBuf)>,
    pub encoding: Option<Encoding>,
    pub force_new_instance: bool,
    pub reuse_window: bool,
    pub wait: bool,
    /// Set by run_with_options when another process holds the instance lock.
    pub other_instance_running: bool,
}

#[allow(dead_code)]
impl NotepadApp {
    pub fn new(cx: &mut Context<Self>, files: Vec<PathBuf>, options: LaunchOptions) -> Self {
        let mut config = Config::load();
        config.style_theme = npp_core::set_active_theme(&config.style_theme).to_string();
        let fif_recursive = config.fif_recursive;
        let fif_include_hidden = config.fif_include_hidden;
        let fif_project_panels = config.fif_project_panels;
        let project_panel_workspaces = config.project_panel_workspaces.clone();
        npp_core::lexer::set_sql_backslash_escape(config.backslash_escape_sql);
        npp_core::lexer::set_matlab_octave_mode(config.matlab_octave_mode);
        npp_core::lexer::set_vb_multiline_strings(config.vb_multiline_strings);
        npp_core::lexer::set_pascal_smart_highlighting(config.pascal_smart_highlighting);
        npp_core::lexer::set_haskell_allow_hash(config.haskell_allow_hash);
        npp_core::lexer::set_haskell_allow_quotes(config.haskell_allow_quotes);
        npp_core::lexer::set_haskell_allow_questionmark(config.haskell_allow_questionmark);
        npp_core::lexer::set_haskell_highlight_safe(config.haskell_highlight_safe);
        npp_core::lexer::set_haskell_cpp(config.haskell_cpp);
        npp_core::lexer::set_verilog_track_preprocessor(config.verilog_track_preprocessor);
        npp_core::lexer::set_verilog_update_preprocessor(config.verilog_update_preprocessor);
        npp_core::lexer::set_verilog_port_styling(config.verilog_port_styling);
        npp_core::lexer::set_verilog_allupper_keywords(config.verilog_allupper_keywords);
        theme::apply(config.theme, system_is_dark(cx));
        settings_actions::apply_text_rendering_mode(config.editing_smooth_font, cx);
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
            pending_reload: None,
            pending_delete: None,
            pending_huge_file: None,
            skip_huge_file_warning: false,
            pending_close_queue: Vec::new(),
            tab_menu: None,
            tab_menu_custom: None,
            rename_open: false,
            rename_index: None,
            rename_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.new_file_name").to_string(), cx)),
            pending_quit: false,
            isolated_state: options.force_new_instance || options.other_instance_running,
            session_saved_at: 0,
            confirm_save_inflight: false,
            pending_workspace: None,
            find_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.find_what").to_string(), cx)),
            replace_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.replace_with").to_string(), cx)),
            goto_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.line_number").to_string(), cx)),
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
            launch_encoding_override: options.encoding,
            status_menu: None,
            settings_open: false,
            settings_draft: Config::default(),
            settings_font_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.font_family").to_string(), cx)),
            settings_dir_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.default_directory").to_string(), cx)),
            settings_backup_dir_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.backup_directory").to_string(), cx)),
            settings_delimiter_chars_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.word_characters").to_string(), cx)),
            settings_uri_schemes_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.uri_schemes").to_string(), cx)),
            settings_cloud_path_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.cloud_path").to_string(), cx)),
            settings_search_custom_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.search_url").to_string(), cx)),
            settings_picker: SettingsPicker::None,
            settings_category: SettingsCategory::General,
            settings_indent_language: "normal".to_string(),
            settings_excluded_language: "normal".to_string(),
            outline_open: false,
            document_map_open: false,
            map_cache: None,
            outline_cache: None,
            menu_open: None,
            recent_submenu_open: false,
            lang_submenu_open: None,
            loc: loc.clone(),
            plugins: npp_plugin::registry_with_builtins(),
            dynamic_plugins: npp_plugin::dynamic::DynamicPlugins::load_dir(
                &Config::config_dir().join("plugins"),
            ),
            backups: npp_core::BackupManager::new_default(),
            file_watcher: npp_core::filewatch::FileWatcher::new(),
            last_watch_check: std::time::Instant::now(),
            autosave_generation: 0,
            column_open: false,
            column_text_input: cx.new(|cx| TextInput::new(loc.get("column.text").to_string(), cx)),
            column_number: false,
            column_start: 1,
            column_increment: 1,
            compare_open: false,
            compare_title: String::new(),
            compare_result: Vec::new(),
            macros: crate::macros::load(),
            macro_name_open: false,
            macro_name_input: cx
                .new(|cx| TextInput::new(loc.get("dialog.macro_name").to_string(), cx)),
            nav_history: Vec::new(),
            nav_history_index: 0,
            macro_manage_open: false,
            run_open: false,
            run_command: cx
                .new(|cx| TextInput::new(loc.get("placeholder.run_command").to_string(), cx)),
            udl_table: npp_core::udl::UdlTable::load(),
            udl_manager_open: false,
            udl_editing_old_name: None,
            udl_name_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_name").to_string(), cx)),
            udl_ext_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_extensions").to_string(), cx)),
            udl_keywords_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_keywords").to_string(), cx)),
            udl_keywords2_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_keywords").to_string(), cx)),
            udl_keywords3_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_keywords").to_string(), cx)),
            udl_keywords4_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_keywords").to_string(), cx)),
            udl_keywords5_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_keywords").to_string(), cx)),
            udl_keywords6_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_keywords").to_string(), cx)),
            udl_keywords7_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_keywords").to_string(), cx)),
            udl_keywords8_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_keywords").to_string(), cx)),
            udl_comment_line_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_comment_line").to_string(), cx)),
            udl_comment_start_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_comment_start").to_string(), cx)),
            udl_comment_end_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_comment_end").to_string(), cx)),
            udl_case_ignored: true,
            udl_operators1_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_operators").to_string(), cx)),
            udl_operators2_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_operators").to_string(), cx)),
            udl_number_prefix1_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_number_prefix").to_string(), cx)),
            udl_number_prefix2_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_number_prefix").to_string(), cx)),
            udl_number_extras1_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_number_extras").to_string(), cx)),
            udl_number_extras2_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_number_extras").to_string(), cx)),
            udl_number_suffix1_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_number_suffix").to_string(), cx)),
            udl_number_suffix2_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_number_suffix").to_string(), cx)),
            udl_number_range_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_number_range").to_string(), cx)),
            udl_decimal_separator_input: cx.new(|cx| {
                TextInput::new(loc.get("placeholder.udl_decimal_separator").to_string(), cx)
            }),
            udl_delimiters_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.udl_delimiters").to_string(), cx)),
            udl_keyword_prefix_input: cx.new(|cx| {
                TextInput::new(loc.get("placeholder.udl_keyword_prefix").to_string(), cx)
            }),
            udl_status: String::new(),
            stats_open: false,
            ui_lang_open: false,
            print_settings_open: false,
            print_settings_draft: npp_core::pdf::PrintSettings::default(),
            print_header_left_input: cx.new(|cx| TextInput::new("", cx)),
            print_header_middle_input: cx.new(|cx| TextInput::new("", cx)),
            print_header_right_input: cx.new(|cx| TextInput::new("", cx)),
            print_header_font_input: cx.new(|cx| TextInput::new("", cx)),
            print_footer_font_input: cx.new(|cx| TextInput::new("", cx)),
            print_footer_left_input: cx.new(|cx| TextInput::new("", cx)),
            print_footer_middle_input: cx.new(|cx| TextInput::new("", cx)),
            print_footer_right_input: cx.new(|cx| TextInput::new("", cx)),
            print_page_from_input: cx.new(|cx| TextInput::new("", cx)),
            print_page_to_input: cx.new(|cx| TextInput::new("", cx)),
            clipboard_history: Vec::new(),
            char_panel_open: false,
            remote_open: false,
            remote_session: None,
            remote_protocol: npp_core::remote::RemoteProtocol::Ftp,
            remote_use_ssh_agent: false,
            remote_accept_invalid_certs: false,
            remote_passive: true,
            remote_data_protection: npp_core::remote::FtpDataProtection::Private,
            remote_files: Vec::new(),
            remote_status: String::new(),
            remote_connections: Vec::new(),
            remote_connections_load_failed: false,
            remote_master_password: None,
            remote_master_password_input: cx.new(|cx| {
                let mut input = TextInput::new(
                    loc.get("placeholder.remote_master_password").to_string(),
                    cx,
                );
                input.set_masked(true, cx);
                input
            }),
            remote_host_key_prompt: None,
            remote_host_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.remote_host").to_string(), cx)),
            remote_user_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.remote_user").to_string(), cx)),
            remote_pass_input: cx.new(|cx| {
                let mut input = TextInput::new(loc.get("placeholder.remote_pass").to_string(), cx);
                input.set_masked(true, cx);
                input
            }),
            remote_key_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.remote_key").to_string(), cx)),
            remote_passphrase_input: cx.new(|cx| {
                let mut input =
                    TextInput::new(loc.get("placeholder.remote_passphrase").to_string(), cx);
                input.set_masked(true, cx);
                input
            }),
            remote_ca_cert_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.remote_ca_cert").to_string(), cx)),
            remote_client_cert_input: cx.new(|cx| {
                TextInput::new(loc.get("placeholder.remote_client_cert").to_string(), cx)
            }),
            remote_client_key_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.remote_client_key").to_string(), cx)),
            remote_client_key_passphrase_input: cx.new(|cx| {
                let mut input = TextInput::new(
                    loc.get("placeholder.remote_client_key_passphrase")
                        .to_string(),
                    cx,
                );
                input.set_masked(true, cx);
                input
            }),
            remote_name_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.remote_name").to_string(), cx)),
            remote_port_input: cx.new(|cx| {
                let mut input = TextInput::new(loc.get("placeholder.remote_port").to_string(), cx);
                input.set_value(
                    npp_core::remote::RemoteProtocol::Ftp
                        .default_port()
                        .to_string(),
                    cx,
                );
                input
            }),
            remote_dir_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.remote_dir").to_string(), cx)),
            history_menu: None,
            zen_mode: false,
            fif_open: false,
            fif_pattern_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.find_what").to_string(), cx)),
            fif_replace_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.replace_with").to_string(), cx)),
            fif_dir_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.folder").to_string(), cx)),
            fif_filter_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.filters").to_string(), cx)),
            fif_results: Vec::new(),
            fif_status: String::new(),
            fif_running: false,
            fif_generation: 0,
            fif_recursive,
            fif_include_hidden,
            fif_project_panels,
            pending_fif_replace: None,
            match_count: None,
            style_overrides: npp_core::load_user_styles(),
            style_dialog_open: false,
            style_lexer: None,
            style_selected: None,
            style_color_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.rrggbb").to_string(), cx)),
            style_bold: false,
            style_italic: false,
            folder_root: None,
            folder_expanded: std::collections::BTreeSet::new(),
            folder_open: false,
            project_panels: std::array::from_fn(|index| {
                project_panel::ProjectPanelState::from_config_path(&project_panel_workspaces[index])
            }),
            project_panels_open: [false; 3],
            active_project_panel: 0,
            project_panel_focus: cx.focus_handle(),
            project_menu: None,
            project_dialog: None,
            project_dirty_prompt: None,
            project_dirty_save_inflight: false,
            project_dirty_restore_focus: false,
            project_input: cx
                .new(|cx| TextInput::new(loc.get("placeholder.project_name").to_string(), cx)),
            pending_project_quit: None,
            project_quit_cursor: 0,
            project_quit_save_inflight: false,
            keys_open: false,
            keys_selected: None,
            keys_input: cx.new(|cx| TextInput::new("ctrl-shift-x", cx)),
            print_preview_open: false,
            print_preview_text: String::new(),
            about_open: false,
        };
        let find_mono = app.config.find_monospaced_font;
        for input in [
            app.find_input.clone(),
            app.replace_input.clone(),
            app.fif_pattern_input.clone(),
            app.fif_replace_input.clone(),
            app.fif_dir_input.clone(),
            app.fif_filter_input.clone(),
        ] {
            input.update(cx, |input, cx| input.set_monospace(find_mono, cx));
        }
        let has_goto = options.goto.is_some();
        let has_diff = options.diff.is_some();
        if files.is_empty() && !has_goto && !has_diff {
            if app.config.remember_last_session && !app.isolated_state && app.restore_session(cx) {
                // Restored the previous session.
            } else {
                app.new_tab(cx);
            }
        }
        for path in files {
            app.open_path(path, cx);
        }
        if let Some((path, line, col)) = options.goto {
            app.open_at_line(path, line, col, cx);
        }
        if let Some((a, b)) = options.diff {
            app.open_diff_pair(a, b, cx);
        }
        if !app.isolated_state && (app.config.auto_save || app.config.hot_exit) {
            let (recovered, old_backup_entries) = app.recover_backups(cx);
            if recovered > 0 || !old_backup_entries.is_empty() {
                if recovered > 0 {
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
                    app.status_message = Some(loc_format(
                        app.loc.get("status.recovered"),
                        &[&recovered.to_string()],
                    ));
                }
                let session_ok = app.save_session(cx);
                let backups_ok = app.write_backups(cx);
                if session_ok && backups_ok {
                    let active_paths = app.active_backup_paths(cx);
                    for entry in old_backup_entries {
                        if !active_paths.contains(&entry) {
                            let _ = app.backups.remove_path(&entry);
                        }
                    }
                }
            }
        }
        if app.tabs.is_empty() {
            app.new_tab(cx);
        }
        app.launch_encoding_override = None;
        app.start_autosave(cx);
        app.start_wakeup_task(cx);
        let find_input = app.find_input.clone();
        app.subscriptions
            .push(cx.observe(&find_input, |this, _input, cx| {
                this.on_find_input_changed(cx);
            }));
        app
    }

    /// Periodically wake the UI when IPC messages or watched files need
    /// processing, since GPUI only re-renders on demand.
    fn start_wakeup_task(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                smol::Timer::after(std::time::Duration::from_millis(250)).await;
                let result = this.update(cx, |this, cx| {
                    let has_ipc = IPC_QUEUE.lock().map(|q| !q.is_empty()).unwrap_or(false);
                    let mut changed_now = false;
                    if !this.file_watcher.is_empty()
                        && this.last_watch_check.elapsed() >= std::time::Duration::from_millis(500)
                    {
                        this.last_watch_check = std::time::Instant::now();
                        let changed = this.file_watcher.changed();
                        if !changed.is_empty() {
                            changed_now = true;
                            for path in changed {
                                npp_core::logging::info(
                                    "file",
                                    format!(
                                        "external change detected: {}",
                                        npp_core::logging::redact_path(&path)
                                    ),
                                );
                                this.status_message = Some(loc_format(
                                    this.loc.get("status.external_change"),
                                    &[&path.display().to_string()],
                                ));
                                this.external_change = Some(path);
                            }
                        }
                    }
                    if has_ipc || changed_now {
                        cx.notify();
                    }
                });
                if result.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Start (or restart) the periodic auto-save task.
    fn start_autosave(&mut self, cx: &mut Context<Self>) {
        self.autosave_generation = self.autosave_generation.wrapping_add(1);
        let generation = self.autosave_generation;
        if !self.config.auto_save {
            return;
        }
        let interval = self.config.auto_save_interval_secs.max(5);
        cx.spawn(async move |this, cx| {
            loop {
                smol::Timer::after(std::time::Duration::from_secs(interval)).await;
                let result = this.update(cx, |this, cx| {
                    if this.autosave_generation != generation || !this.config.auto_save {
                        return false;
                    }
                    let _ = this.write_backups(cx);
                    true
                });
                if !matches!(result, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Whether a modal dialog is open that should suppress global shortcuts.
    pub(super) fn modal_dialog_open(&self) -> bool {
        self.confirm_save_inflight
            || self.remote_open
            || self.rename_open
            || self.project_menu.is_some()
            || self.project_dialog.is_some()
            || self.project_dirty_prompt.is_some()
            || self.project_dirty_save_inflight
            || self.pending_project_quit.is_some()
            || self.project_quit_save_inflight
            || self.pending_close.is_some()
            || self.pending_reload.is_some()
            || self.pending_delete.is_some()
            || self.pending_huge_file.is_some()
            || self.pending_fif_replace.is_some()
            || self.settings_open
            || self.ui_lang_open
            || self.keys_open
            || self.about_open
            || self.column_open
            || self.compare_open
            || self.goto_open
            || self.run_open
            || self.stats_open
            || self.macro_name_open
            || self.macro_manage_open
            || self.udl_manager_open
            || self.print_settings_open
            || self.print_preview_open
            || self.style_dialog_open
    }

    /// Display name of the tab at `index`: file name, custom title for an
    /// untitled tab, or the localized default `"new N"`.
    pub(super) fn display_tab_name(&self, index: usize, cx: &Context<Self>) -> String {
        let Some(tab) = self.tabs.get(index) else {
            return String::new();
        };
        let path_exists = tab
            .view
            .read(cx)
            .state
            .path()
            .is_some_and(|path| path.exists());
        if path_exists && let Some(name) = tab.view.read(cx).state.file_name() {
            return name;
        }
        if let Some(custom) = &tab.custom_title {
            return custom.clone();
        }
        if let Some(name) = tab.view.read(cx).state.file_name() {
            return name;
        }
        if self.config.use_first_line_as_tab_name
            && let Some(first) = tab.view.read(cx).state.line(0)
        {
            let trimmed = first.trim();
            if !trimmed.is_empty() {
                return trimmed.chars().take(40).collect();
            }
        }
        format!("{} {}", self.loc.get("tab.new"), tab.untitled_id)
    }

    /// Update the placeholder text of every localized text input.
    pub(super) fn refresh_localized_placeholders(&mut self, cx: &mut Context<Self>) {
        let loc = self.loc.clone();
        let entries = [
            (&self.rename_input, "placeholder.new_file_name"),
            (&self.find_input, "placeholder.find_what"),
            (&self.replace_input, "placeholder.replace_with"),
            (&self.goto_input, "placeholder.line_number"),
            (&self.settings_font_input, "placeholder.font_family"),
            (&self.settings_dir_input, "placeholder.default_directory"),
            (
                &self.settings_backup_dir_input,
                "placeholder.backup_directory",
            ),
            (
                &self.settings_delimiter_chars_input,
                "placeholder.word_characters",
            ),
            (&self.settings_uri_schemes_input, "placeholder.uri_schemes"),
            (&self.settings_cloud_path_input, "placeholder.cloud_path"),
            (&self.settings_search_custom_input, "placeholder.search_url"),
            (&self.column_text_input, "column.text"),
            (&self.macro_name_input, "dialog.macro_name"),
            (&self.run_command, "placeholder.run_command"),
            (&self.udl_name_input, "placeholder.udl_name"),
            (&self.udl_ext_input, "placeholder.udl_extensions"),
            (&self.udl_keywords_input, "placeholder.udl_keywords"),
            (&self.udl_keywords2_input, "placeholder.udl_keywords"),
            (&self.udl_keywords3_input, "placeholder.udl_keywords"),
            (&self.udl_keywords4_input, "placeholder.udl_keywords"),
            (&self.udl_keywords5_input, "placeholder.udl_keywords"),
            (&self.udl_keywords6_input, "placeholder.udl_keywords"),
            (&self.udl_keywords7_input, "placeholder.udl_keywords"),
            (&self.udl_keywords8_input, "placeholder.udl_keywords"),
            (&self.udl_comment_line_input, "placeholder.udl_comment_line"),
            (
                &self.udl_comment_start_input,
                "placeholder.udl_comment_start",
            ),
            (&self.udl_comment_end_input, "placeholder.udl_comment_end"),
            (&self.udl_operators1_input, "placeholder.udl_operators"),
            (&self.udl_operators2_input, "placeholder.udl_operators"),
            (
                &self.udl_number_prefix1_input,
                "placeholder.udl_number_prefix",
            ),
            (
                &self.udl_number_prefix2_input,
                "placeholder.udl_number_prefix",
            ),
            (
                &self.udl_number_extras1_input,
                "placeholder.udl_number_extras",
            ),
            (
                &self.udl_number_extras2_input,
                "placeholder.udl_number_extras",
            ),
            (
                &self.udl_number_suffix1_input,
                "placeholder.udl_number_suffix",
            ),
            (
                &self.udl_number_suffix2_input,
                "placeholder.udl_number_suffix",
            ),
            (&self.udl_number_range_input, "placeholder.udl_number_range"),
            (
                &self.udl_decimal_separator_input,
                "placeholder.udl_decimal_separator",
            ),
            (&self.udl_delimiters_input, "placeholder.udl_delimiters"),
            (
                &self.udl_keyword_prefix_input,
                "placeholder.udl_keyword_prefix",
            ),
            (&self.remote_host_input, "placeholder.remote_host"),
            (&self.remote_port_input, "placeholder.remote_port"),
            (&self.remote_dir_input, "placeholder.remote_dir"),
            (&self.remote_user_input, "placeholder.remote_user"),
            (&self.remote_pass_input, "placeholder.remote_pass"),
            (&self.remote_key_input, "placeholder.remote_key"),
            (
                &self.remote_passphrase_input,
                "placeholder.remote_passphrase",
            ),
            (&self.remote_ca_cert_input, "placeholder.remote_ca_cert"),
            (
                &self.remote_client_cert_input,
                "placeholder.remote_client_cert",
            ),
            (
                &self.remote_client_key_input,
                "placeholder.remote_client_key",
            ),
            (
                &self.remote_client_key_passphrase_input,
                "placeholder.remote_client_key_passphrase",
            ),
            (&self.remote_name_input, "placeholder.remote_name"),
            (
                &self.remote_master_password_input,
                "placeholder.remote_master_password",
            ),
            (&self.fif_pattern_input, "placeholder.find_what"),
            (&self.fif_replace_input, "placeholder.replace_with"),
            (&self.fif_dir_input, "placeholder.folder"),
            (&self.fif_filter_input, "placeholder.filters"),
            (&self.style_color_input, "placeholder.rrggbb"),
            (&self.project_input, "placeholder.project_name"),
        ];
        for (input, key) in entries {
            let placeholder = loc.get(key).to_string();
            input.update(cx, |input, cx| input.set_placeholder(placeholder, cx));
        }
    }

    /// Backup keys for a tab/reference path: current key, legacy keys and bare keys.
    fn backup_keys_for(
        path: Option<&std::path::Path>,
        untitled_id: usize,
        doc_id: &str,
    ) -> Vec<String> {
        let mut bases = Vec::new();
        match path {
            Some(path) => {
                bases.push(format!("path:{}", npp_core::path_codec::path_to_hex(path)));
                bases.push(path.to_string_lossy().to_string());
            }
            None => bases.push(format!("untitled-{untitled_id}")),
        }
        bases.sort();
        bases.dedup();
        let mut keys = Vec::new();
        for base in bases {
            keys.push(format!("{base}\u{1f}{doc_id}"));
            keys.push(base);
        }
        keys.retain(|key| !key.is_empty());
        keys.sort();
        keys.dedup();
        keys
    }

    /// Remove every current and legacy backup key associated with a tab.
    fn remove_backup_keys_for(
        &self,
        path: Option<&std::path::Path>,
        untitled_id: usize,
        doc_id: &str,
    ) {
        if self.isolated_state {
            return;
        }
        for key in Self::backup_keys_for(path, untitled_id, doc_id) {
            let _ = self.backups.remove(&key);
        }
    }

    /// Backup key for a tab: its lossless path or `untitled-<n>`, plus doc id.
    fn backup_key(&self, tab: &Tab, cx: &Context<Self>) -> String {
        let view = tab.view.read(cx);
        let base = match view.state.path() {
            Some(path) => format!("path:{}", npp_core::path_codec::path_to_hex(path)),
            None => format!("untitled-{}", tab.untitled_id),
        };
        format!("{base}\u{1f}{}", tab.doc_id)
    }

    /// Older key formats that may still exist for the same tab.
    fn legacy_backup_keys(&self, tab: &Tab, cx: &Context<Self>) -> Vec<String> {
        let view = tab.view.read(cx);
        let current = self.backup_key(tab, cx);
        let mut keys = Self::backup_keys_for(view.state.path(), tab.untitled_id, &tab.doc_id);
        keys.retain(|key| key != &current);
        keys
    }

    /// Backup file paths that currently hold dirty-tab data.
    fn active_backup_paths(&self, cx: &Context<Self>) -> Vec<PathBuf> {
        self.tabs
            .iter()
            .filter(|tab| tab.view.read(cx).state.is_dirty())
            .map(|tab| self.backups.path_for_key(&self.backup_key(tab, cx)))
            .collect()
    }

    /// Write the crash-recovery backup for a single dirty tab.
    fn write_tab_backup(&self, index: usize, cx: &Context<Self>) -> bool {
        if self.isolated_state {
            return true;
        }
        let Some(tab) = self.tabs.get(index) else {
            return true;
        };
        let (dirty, text) = {
            let view = tab.view.read(cx);
            (view.state.is_dirty(), view.state.text())
        };
        if !dirty {
            return true;
        }
        let key = self.backup_key(tab, cx);
        match self.backups.write(&key, &text) {
            Ok(()) => {
                for legacy in self.legacy_backup_keys(tab, cx) {
                    let _ = self.backups.remove(&legacy);
                }
                true
            }
            Err(err) => {
                npp_core::logging::error(
                    "backup",
                    format!("failed to write backup for {}: {err}", tab.doc_id),
                );
                false
            }
        }
    }

    /// Write backups for dirty tabs and remove them for clean tabs.
    /// Returns `false` when any dirty tab could not be backed up.
    fn write_backups(&mut self, cx: &mut Context<Self>) -> bool {
        if self.isolated_state {
            return true;
        }
        let mut ok = true;
        for tab in &self.tabs {
            let key = self.backup_key(tab, cx);
            let view = tab.view.clone();
            let (dirty, text) = {
                let v = view.read(cx);
                (v.state.is_dirty(), v.state.text())
            };
            let legacy_keys = self.legacy_backup_keys(tab, cx);
            if dirty {
                match self.backups.write(&key, &text) {
                    Ok(()) => {
                        for legacy in legacy_keys {
                            let _ = self.backups.remove(&legacy);
                        }
                    }
                    Err(err) => {
                        ok = false;
                        npp_core::logging::error(
                            "backup",
                            format!("failed to write backup for {}: {err}", tab.doc_id),
                        );
                    }
                }
            } else {
                let _ = self.backups.remove(&key);
                for legacy in legacy_keys {
                    let _ = self.backups.remove(&legacy);
                }
            }
        }
        ok
    }

    /// Decode a backup key back into its original path/key base.
    fn backup_path_from_key(raw_key: &str) -> PathBuf {
        let base = raw_key.split('\u{1f}').next().unwrap_or(raw_key);
        if let Some(hex) = base.strip_prefix("path:")
            && let Some(path) = npp_core::path_codec::path_from_hex(hex)
        {
            return path;
        }
        PathBuf::from(base)
    }

    fn replace_tab_text(&mut self, index: usize, raw: &str, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get(index) {
            let view = tab.view.clone();
            view.update(cx, |v, cx| {
                let was_read_only = v.state.is_read_only();
                if was_read_only {
                    v.state.set_read_only(false);
                }
                let len = v.state.char_len();
                v.state.replace_chars(0, len, raw);
                v.state.mark_dirty();
                if was_read_only {
                    v.state.set_read_only(true);
                }
                cx.notify();
            });
        }
        self.refresh_large_file_policy_with_size(index, raw.len() as u64, cx);
    }

    /// Restore backups left over from a crash. Returns how many were recovered
    /// and the old backup files that can be deleted once the recovered state
    /// has been persisted.
    fn recover_backups(&mut self, cx: &mut Context<Self>) -> (usize, Vec<PathBuf>) {
        let entries = self.backups.list_paths().unwrap_or_default();
        let mut records: Vec<(u64, PathBuf, npp_core::BackupRecord)> = Vec::new();
        for entry_path in entries {
            match self.backups.read_path_record(&entry_path) {
                Ok(record) => {
                    let mtime = std::fs::metadata(&entry_path)
                        .and_then(|meta| meta.modified())
                        .ok()
                        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|duration| duration.as_nanos().min(u64::MAX as u128) as u64)
                        .unwrap_or(0);
                    let stamp = if record.saved_at_nanos != 0 {
                        record.saved_at_nanos
                    } else if record.saved_at != 0 {
                        record.saved_at.saturating_mul(1_000_000)
                    } else {
                        mtime
                    };
                    records.push((stamp, entry_path, record));
                }
                Err(err) => {
                    npp_core::logging::error(
                        "backup",
                        format!(
                            "failed to read backup {}: {err}",
                            npp_core::logging::redact_path(&entry_path)
                        ),
                    );
                }
            }
        }
        // Oldest first so the newest backup for the same path/document wins.
        records.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let mut recovered = 0;
        let mut old_entries = Vec::new();
        let mut used_untitled = std::collections::HashSet::new();
        let mut untitled_base_tabs: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for (stamp, entry_path, record) in records {
            let raw = record.text;
            let path = Self::backup_path_from_key(&record.key);
            let (key_base, key_doc_id) = match record.key.split_once('\u{1f}') {
                Some((base, doc_id)) if !doc_id.is_empty() => (base, Some(doc_id)),
                Some((base, _)) => (base, None),
                None => (record.key.as_str(), None),
            };
            let untitled_base = (!path.is_absolute()).then(|| key_base.to_string());
            if !path.is_absolute() && self.session_saved_at > 0 && stamp <= self.session_saved_at {
                // The session already holds newer text than this untitled
                // backup; discard it instead of creating a stale ghost tab.
                old_entries.push(entry_path);
                continue;
            }
            // A file backup: replace the text of an already-open tab with the
            // same path, otherwise open a new untitled tab with the text.
            let existing = key_doc_id
                .and_then(|doc_id| {
                    self.tabs.iter().position(|tab| {
                        tab.doc_id == doc_id
                            && tab.view.read(cx).state.path() == Some(path.as_path())
                    })
                })
                .or_else(|| {
                    self.tabs
                        .iter()
                        .position(|tab| tab.view.read(cx).state.path() == Some(path.as_path()))
                });
            if let Some(index) = existing {
                self.replace_tab_text(index, &raw, cx);
                old_entries.push(entry_path);
                recovered += 1;
                continue;
            }
            if !path.is_absolute() {
                let matched = key_doc_id.and_then(|doc_id| {
                    self.tabs.iter().enumerate().position(|(_, tab)| {
                        tab.view.read(cx).state.path().is_none() && tab.doc_id == doc_id
                    })
                });
                let matched = matched
                    .or_else(|| {
                        untitled_base
                            .as_ref()
                            .and_then(|base| untitled_base_tabs.get(base).copied())
                            .filter(|index| {
                                self.tabs
                                    .get(*index)
                                    .is_some_and(|tab| tab.view.read(cx).state.path().is_none())
                            })
                    })
                    .or_else(|| {
                        self.tabs.iter().enumerate().position(|(i, tab)| {
                            if used_untitled.contains(&i) {
                                return false;
                            }
                            let view = tab.view.read(cx);
                            if view.state.path().is_some() {
                                return false;
                            }
                            let text = view.state.text();
                            text == raw
                                || (text.chars().count() == npp_core::session::MAX_UNTITLED_CHARS
                                    && !text.is_empty()
                                    && raw.starts_with(&text))
                        })
                    });
                if let Some(index) = matched {
                    self.replace_tab_text(index, &raw, cx);
                    if let Some(doc_id) = key_doc_id
                        && !self
                            .tabs
                            .iter()
                            .enumerate()
                            .any(|(i, tab)| i != index && tab.doc_id == doc_id)
                        && let Some(tab) = self.tabs.get_mut(index)
                    {
                        tab.doc_id = doc_id.to_string();
                    }
                    used_untitled.insert(index);
                    if let Some(base) = untitled_base {
                        untitled_base_tabs.insert(base, index);
                    }
                    old_entries.push(entry_path);
                    recovered += 1;
                    continue;
                }
            }
            let mut state = if path.is_absolute() && path.exists() {
                let detect = self.config.detect_encoding;
                let fallback = self.config.default_encoding;
                match EditorState::load_with_options(&path, detect, fallback) {
                    Ok(mut loaded) => {
                        let len = loaded.char_len();
                        loaded.replace_chars(0, len, &raw);
                        loaded.mark_dirty();
                        loaded
                    }
                    Err(_) => {
                        let mut fresh = self.editor_state_from_text(&raw);
                        fresh.mark_dirty();
                        fresh.set_path(path.clone());
                        fresh
                    }
                }
            } else {
                let mut fresh = self.editor_state_from_text(&raw);
                fresh.mark_dirty();
                if path.is_absolute() {
                    fresh.set_path(path.clone());
                }
                fresh
            };
            let (tab_width, use_spaces) = self.config.indentation_for(state.language().name());
            state.set_tab_width(tab_width);
            state.set_use_spaces(use_spaces);
            let view = cx.new(|cx| EditorView::new(state, cx));
            let untitled_id = self.next_untitled;
            self.next_untitled += 1;
            let doc_id = key_doc_id
                .map(str::to_string)
                .filter(|id| !self.tabs.iter().any(|tab| tab.doc_id == *id))
                .unwrap_or_else(npp_core::new_doc_id);
            self.push_tab(view, untitled_id, doc_id, cx);
            let new_index = self.tabs.len() - 1;
            self.refresh_large_file_policy_with_size(new_index, raw.len() as u64, cx);
            if let Some(base) = untitled_base {
                let index = self.tabs.len() - 1;
                used_untitled.insert(index);
                untitled_base_tabs.insert(base, index);
            }
            old_entries.push(entry_path);
            recovered += 1;
        }
        if recovered > 0 {
            npp_core::logging::info(
                "backup",
                format!("recovered {recovered} unsaved file(s) from backups"),
            );
        }
        (recovered, old_entries)
    }

    fn push_tab(
        &mut self,
        view: gpui::Entity<EditorView>,
        untitled_id: usize,
        doc_id: String,
        cx: &mut Context<Self>,
    ) {
        let view_subscription = cx.observe(&view, |_this, _view, cx| cx.notify());
        let loc = self.loc.clone();
        view.update(cx, |v, cx| v.set_localization(loc, cx));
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
        let highlight_frame_width = self.config.highlight_active_line_frame_width as usize;
        let editing_multi = self.config.editing_multi_editing;
        let editing_line_cut_copy = self.config.editing_line_cut_copy_without_selection;
        let editing_disable_drag = self.config.editing_disable_selected_text_drag_drop;
        let editing_right_click = self.config.editing_right_click_keeps_selection;
        let editing_column_multi = self.config.editing_column_to_multi_editing;
        let editing_virtual_space = self.config.editing_virtual_space;
        let smart_use_find = self.config.smart_highlight_use_find_settings;
        let find_match_case = self.match_case;
        let find_whole_word = self.whole_word;
        let show_border_edge = self.config.show_border_edge;
        let show_bookmark_margin = self.config.show_bookmark_margin;
        let show_change_history_margin = self.config.show_change_history_margin;
        let show_change_history_indicator = self.config.show_change_history_indicator;
        let show_markdown_preview = self.config.show_markdown_preview;
        let show_wrap_marker = self.config.show_wrap_marker;
        let completion_brief = self.config.auto_completion_brief;
        let auto_completion_func_params = self.config.auto_completion_func_params;
        let delimiter_left = self.config.delimiter_leftmost.clone();
        let delimiter_right = self.config.delimiter_rightmost.clone();
        let delimiter_entire = self.config.delimiter_on_entire_document;
        let link_enabled = self.config.clickable_link_enabled;
        let link_no_underline = self.config.clickable_link_no_underline;
        let link_fullbox = self.config.clickable_link_fullbox;
        let link_schemes: Vec<String> = self
            .config
            .uri_customized_schemes
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let smart_highlighting = self.config.smart_highlighting;
        let smart_highlight_case_sensitive = self.config.smart_highlight_case_sensitive;
        let smart_highlight_word_only = self.config.smart_highlight_word_only;
        let auto_completion = self.config.auto_completion;
        let auto_completion_min_chars = self.config.auto_completion_min_chars;
        let completion_enter_confirm = self.config.auto_completion_enter_confirm;
        let completion_tab_confirm = self.config.auto_completion_tab_confirm;
        let completion_ignore_numbers = self.config.auto_completion_ignore_numbers;
        let completion_source = self.config.auto_completion_source;
        let auto_close_parens = self.config.auto_close_parentheses;
        let auto_close_square = self.config.auto_close_square_brackets;
        let auto_close_braces = self.config.auto_close_braces;
        let backspace_unindent = self.config.backspace_unindent;
        let spell_check = self.config.spell_check;
        let show_line_numbers = self.config.show_line_numbers;
        let line_number_dynamic_width = self.config.line_number_dynamic_width;
        let folder_style = self.config.folder_style;
        let tag_match_highlight = self.config.tag_match_highlight;
        let tag_attr_highlight = self.config.tag_attr_highlight;
        let file_size = view
            .read(cx)
            .state
            .path()
            .and_then(|path| std::fs::metadata(path).ok())
            .map(|meta| meta.len())
            .unwrap_or(0);
        let large_file_policy = self.config.large_file_policy_for(file_size);
        view.update(cx, |v, cx| {
            v.set_show_line_numbers(show_line_numbers, cx);
            v.set_line_number_dynamic_width(line_number_dynamic_width, cx);
            v.set_folder_style(folder_style, cx);
            v.set_tag_highlight_options(tag_match_highlight, tag_attr_highlight, cx);
            v.set_highlight_active_line(highlight_active_line, cx);
            v.set_highlight_active_line_frame_width(highlight_frame_width, cx);
            v.set_editing_options(
                editing_multi,
                editing_line_cut_copy,
                editing_disable_drag,
                editing_right_click,
                editing_column_multi,
                cx,
            );
            v.set_virtual_space(editing_virtual_space, cx);
            v.set_margin_options(
                show_border_edge,
                show_bookmark_margin,
                show_change_history_margin,
                show_change_history_indicator,
                cx,
            );
            v.set_smart_highlight_options(
                smart_highlighting,
                smart_highlight_case_sensitive,
                smart_highlight_word_only,
                smart_use_find,
                find_match_case,
                find_whole_word,
                cx,
            );
            v.set_markdown_preview(show_markdown_preview, cx);
            v.set_show_wrap_marker(show_wrap_marker, cx);
            v.set_delimiter_options(&delimiter_left, &delimiter_right, delimiter_entire, cx);
            v.set_link_options(
                link_enabled,
                link_no_underline,
                link_fullbox,
                link_schemes.clone(),
                cx,
            );
            v.set_auto_completion(auto_completion, cx);
            v.set_completion_brief(completion_brief, cx);
            v.set_auto_completion_func_params(auto_completion_func_params, cx);
            v.set_auto_completion_min_chars(auto_completion_min_chars, cx);
            v.set_completion_enter_confirm(completion_enter_confirm, cx);
            v.set_completion_tab_confirm(completion_tab_confirm, cx);
            v.set_auto_completion_ignore_numbers(completion_ignore_numbers, cx);
            v.set_completion_source(completion_source, cx);
            v.set_spell_check(spell_check, cx);
            v.set_show_whitespace(self.config.show_whitespace, self.config.show_eol, cx);
            v.set_auto_close(self.config.auto_close_brackets);
            v.set_auto_close_pairs(auto_close_parens, auto_close_square, auto_close_braces);
            v.set_scroll_beyond_last_line(self.config.scroll_beyond_last_line);
            v.set_edge_column(self.config.edge_column, cx);
            v.set_large_file_policy(large_file_policy, cx);
            v.state.set_backspace_unindent(backspace_unindent);
        });
        let udl = self.udl_for_view(&view, cx);
        view.update(cx, |v, cx| v.set_udl(udl, cx));
        let overrides = self.style_overrides.clone();
        view.update(cx, |v, cx| v.set_style_overrides(overrides, cx));
        self.tabs.push(Tab {
            view,
            untitled_id,
            doc_id,
            pinned: false,
            color: None,
            custom_title: None,
            _view_subscription: view_subscription,
        });
        self.active = self.tabs.len() - 1;
    }

    /// Apply a saved document id to the tab at `index` unless it is empty or
    /// already used by another tab (protects against duplicated legacy files).
    fn adopt_doc_id(&mut self, index: usize, saved: &str) {
        if saved.is_empty()
            || self
                .tabs
                .iter()
                .enumerate()
                .any(|(i, tab)| i != index && tab.doc_id == saved)
        {
            return;
        }
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.doc_id = saved.to_string();
        }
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

    /// Build an editor state initialized with the configured defaults for a
    /// new document (default EOL, encoding and language).
    fn editor_state_from_text(&self, text: &str) -> EditorState {
        let mut doc = npp_core::Document::from_text(text);
        self.config.apply_new_document(&mut doc);
        if let Some(encoding) = self.launch_encoding_override {
            doc.set_encoding(encoding);
        }
        let mut state = EditorState::from_document(doc);
        let (tab_width, use_spaces) = self.config.indentation_for(state.language().name());
        state.set_tab_width(tab_width);
        state.set_use_spaces(use_spaces);
        state.set_auto_indent(self.config.auto_indent);
        state
    }

    fn new_tab(&mut self, cx: &mut Context<Self>) {
        let state = self.editor_state_from_text("");
        let view = cx.new(|cx| EditorView::new(state, cx));
        let untitled_id = self.next_untitled;
        self.next_untitled += 1;
        self.push_tab(view, untitled_id, npp_core::new_doc_id(), cx);
        self.save_session(cx);
    }

    fn find_open_tab(&self, path: &std::path::Path, cx: &Context<Self>) -> Option<usize> {
        let target = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        self.tabs.iter().position(|tab| {
            tab.view.read(cx).state.path().is_some_and(|open| {
                std::path::absolute(open).unwrap_or_else(|_| open.to_path_buf()) == target
            })
        })
    }

    fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(index) = self.find_open_tab(&path, cx) {
            self.active = index;
            self.focused_pane = Pane::Primary;
            if let Some(view) = self.tabs.get(index).map(|tab| tab.view.clone()) {
                view.update(cx, |v, cx| v.reveal_cursor(cx));
            }
            self.config.push_recent(&path);
            let _ = self.config.save();
            self.save_session(cx);
            cx.notify();
            return;
        }
        if !self.skip_huge_file_warning {
            let size = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
            if self.config.needs_huge_file_warning(size) {
                self.pending_huge_file = Some(path);
                cx.notify();
                return;
            }
        }
        if self.open_path_inner(path.clone(), cx) {
            self.config.push_recent(&path);
            let _ = self.config.save();
        }
        self.save_session(cx);
    }

    /// Open `path` without touching the recent-files list (used by session
    /// restore). Returns whether it opened.
    fn open_path_inner(&mut self, path: PathBuf, cx: &mut Context<Self>) -> bool {
        let _span = npp_core::logging::Span::start("file", "open");
        let detect_encoding =
            self.launch_encoding_override.is_none() && self.config.detect_encoding;
        let default_encoding = self
            .launch_encoding_override
            .unwrap_or(self.config.default_encoding);
        match EditorState::load_with_options(&path, detect_encoding, default_encoding) {
            Ok(mut state) => {
                let (tab_width, use_spaces) = self.config.indentation_for(state.language().name());
                state.set_tab_width(tab_width);
                state.set_use_spaces(use_spaces);
                state.set_auto_indent(self.config.auto_indent);
                // The file's own Emacs/Vim variables override the defaults.
                state.apply_file_variables();
                let wrap = state.file_variables().word_wrap;
                let view = cx.new(|cx| EditorView::new(state, cx));
                self.push_tab(view.clone(), 0, npp_core::new_doc_id(), cx);
                if let Some(wrap) = wrap {
                    view.update(cx, |v, cx| v.set_word_wrap(wrap, cx));
                }
                npp_core::logging::info(
                    "file",
                    format!("opened {}", npp_core::logging::redact_path(&path)),
                );
                self.status_message = Some(loc_format(
                    self.loc.get("status.opened"),
                    &[&path.display().to_string()],
                ));
                true
            }
            Err(err) => {
                npp_core::logging::error(
                    "file",
                    format!(
                        "failed to open {}: {err}",
                        npp_core::logging::redact_path(&path)
                    ),
                );
                self.status_message = Some(loc_format(
                    self.loc.get("status.open_failed"),
                    &[&path.display().to_string(), &err.to_string()],
                ));
                false
            }
        }
    }

    fn on_run_command(&mut self, _: &RunCommand, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_dialog_open() {
            return;
        }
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
        if self.modal_dialog_open() {
            return;
        }
        self.request_quit(window, cx);
    }

    fn on_close_panel(&mut self, _: &ClosePanel, window: &mut Window, cx: &mut Context<Self>) {
        if self.remote_host_key_prompt.is_some() {
            self.remote_reject_host_key(cx);
        } else if self.project_menu.is_some() {
            self.project_menu = None;
            cx.notify();
        } else if self.project_dialog.is_some() {
            self.cancel_project_dialog(window, cx);
        } else if self.project_dirty_prompt.is_some() {
            self.cancel_project_dirty_prompt(window, cx);
        } else if self.pending_project_quit.is_some() {
            self.cancel_project_quit_prompt(cx);
        } else if self.tab_menu.is_some() {
            self.tab_menu = None;
            cx.notify();
        } else if self.rename_open {
            self.rename_open = false;
            self.rename_index = None;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.pending_reload.is_some() {
            self.pending_reload = None;
            cx.notify();
        } else if self.pending_delete.is_some() {
            self.pending_delete = None;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.pending_huge_file.is_some() {
            self.pending_huge_file = None;
            cx.notify();
        } else if self.pending_fif_replace.is_some() {
            self.pending_fif_replace = None;
            cx.notify();
        } else if self.style_dialog_open {
            self.style_dialog_open = false;
            self.style_lexer = None;
            self.style_selected = None;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.fif_open {
            self.fif_open = false;
            self.focus_active(window, cx);
            cx.notify();
        } else if self.menu_open.is_some() {
            self.menu_open = None;
            self.recent_submenu_open = false;
            self.lang_submenu_open = None;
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
        } else if self.print_settings_open {
            self.print_settings_open = false;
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
            self.pending_close_queue.clear();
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

    fn open_diff_pair(&mut self, a: PathBuf, b: PathBuf, cx: &mut Context<Self>) {
        let before_a = self.tabs.len();
        self.open_path(a.clone(), cx);
        let index_a = if self.tabs.len() > before_a {
            Some(before_a)
        } else {
            self.tabs
                .iter()
                .position(|tab| tab.view.read(cx).state.path() == Some(a.as_path()))
        };
        let before_b = self.tabs.len();
        self.open_path(b.clone(), cx);
        let index_b = if self.tabs.len() > before_b {
            Some(before_b)
        } else {
            self.tabs
                .iter()
                .position(|tab| tab.view.read(cx).state.path() == Some(b.as_path()))
        };
        if let (Some(ia), Some(ib)) = (index_a, index_b)
            && ia != ib
        {
            self.active = ia;
            self.secondary = ib;
            self.split_open = true;
            self.focused_pane = Pane::Primary;
            self.open_compare(cx);
        }
    }

    fn handle_launch_request(
        &mut self,
        request: npp_core::ipc::LaunchRequest,
        cx: &mut Context<Self>,
    ) {
        let previous_encoding = self.launch_encoding_override;
        if request.encoding.is_some() {
            self.launch_encoding_override = request.encoding;
        }
        let encoding_only = request.files.is_empty()
            && request.goto.is_none()
            && request.diff.is_none()
            && request.encoding.is_some();
        for path in request.files {
            self.open_path(path, cx);
        }
        if let Some((path, line, col)) = request.goto {
            self.open_at_line(path, line, col, cx);
        }
        if let Some((a, b)) = request.diff {
            self.open_diff_pair(a, b, cx);
        }
        if encoding_only {
            self.new_tab(cx);
        }
        self.launch_encoding_override = previous_encoding;
    }

    /// Open `path` (or activate its tab) and move the caret to `line`.
    fn open_at_line(
        &mut self,
        path: std::path::PathBuf,
        line: usize,
        col: usize,
        cx: &mut Context<Self>,
    ) {
        self.record_nav(cx);
        let existing = self.find_open_tab(&path, cx);
        let index = match existing {
            Some(i) => {
                self.active = i;
                self.focused_pane = Pane::Primary;
                i
            }
            None => {
                if !self.open_path_inner(path, cx) {
                    return;
                }
                self.tabs.len() - 1
            }
        };
        let line0 = line.saturating_sub(1);
        let col0 = col.saturating_sub(1);
        if let Some(view) = self.tabs.get(index).map(|t| t.view.clone()) {
            view.update(cx, |v, cx| {
                if let Some((start, end)) = v.state.line_char_range(line0) {
                    v.state
                        .set_cursor(start.saturating_add(col0).min(end), false);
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
        let pending_requests: Vec<npp_core::ipc::LaunchRequest> = {
            let mut q = IPC_QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            q.drain(..).collect()
        };
        let had_requests = !pending_requests.is_empty();
        for request in pending_requests {
            self.handle_launch_request(request, cx);
        }
        if had_requests {
            self.focus_active(window, cx);
        }
        if self.project_dirty_restore_focus {
            self.project_dirty_restore_focus = false;
            self.focus_active(window, cx);
        }
        if self.tabs.get(self.active_index()).is_some() {
            let name = self.display_tab_name(self.active_index(), cx);
            let v = self.tabs[self.active_index()].view.read(cx);
            let title = format!(
                "{}{}{} - notepadpp-rs",
                name,
                if v.state.is_dirty() { "*" } else { "" },
                if v.state.is_read_only() {
                    self.loc.get("window.read_only_suffix")
                } else {
                    ""
                }
            );
            window.set_window_title(&title);
        }

        let dialog = self
            .pending_close
            .map(|index| self.render_confirm_dialog(index, cx));
        let reload_dialog = self
            .pending_reload
            .map(|index| self.render_reload_confirm(index, cx));
        let delete_dialog = self
            .pending_delete
            .map(|index| self.render_delete_confirm(index, cx));
        let pending_huge_file = self.pending_huge_file.clone();
        let huge_file_dialog =
            pending_huge_file.map(|path| self.render_huge_file_confirm(path, cx));
        let pending_fif_replace = self.pending_fif_replace.clone();
        let fif_replace_dialog =
            pending_fif_replace.map(|request| self.render_fif_replace_confirm(request, cx));
        let rename_dialog = self.rename_open.then(|| self.render_rename_dialog(cx));
        let project_menu = self
            .project_menu
            .is_some()
            .then(|| self.render_project_menu(window, cx));
        let project_dialog = self
            .project_dialog
            .is_some()
            .then(|| self.render_project_dialog(cx));
        let project_dirty_dialog = self
            .project_dirty_prompt
            .map(|prompt| self.render_project_dirty_confirm(prompt, cx));
        let project_quit_dialog = self
            .pending_project_quit
            .map(|panel| self.render_project_quit_confirm(panel, cx));
        let show_tab_menu = self.tab_menu.is_some();
        let tab_menu = show_tab_menu.then(|| self.render_tab_menu(window, cx));
        let find_panel = self.find_open.then(|| self.render_find_panel(cx));
        let fif_panel = self.fif_open.then(|| self.render_fif_panel(cx));
        let style_dialog = self.style_dialog_open.then(|| self.render_style_dialog(cx));
        let remote_dialog = self.remote_open.then(|| self.render_remote_panel(cx));
        let remote_host_key_info = self
            .remote_host_key_prompt
            .as_ref()
            .map(|prompt| prompt.challenge.info().clone());
        let remote_host_key_dialog =
            remote_host_key_info.map(|info| self.render_remote_host_key_confirm(info, cx));
        let char_dialog = self.char_panel_open.then(|| self.render_char_panel(cx));
        let folder_panel = (self.folder_open && self.folder_root.is_some() && !self.zen_mode)
            .then(|| self.render_folder_panel(cx));
        let project_panel = (self.any_project_panel_open() && !self.zen_mode)
            .then(|| self.render_project_panel(cx));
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
                .title(self.loc.get("callout.external_change_title"))
                .description(loc_format(
                    self.loc.get("callout.external_change_description"),
                    &[&path.display().to_string()],
                ))
                .dismiss_action(dialog_button(
                    self.loc.get("button.dismiss"),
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
            .on_action(cx.listener(Self::on_navigate_back))
            .on_action(cx.listener(Self::on_navigate_forward))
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
            .on_action(cx.listener(Self::on_project_move_up))
            .on_action(cx.listener(Self::on_project_move_down))
            .on_action(cx.listener(Self::on_project_rename))
            .on_action(cx.listener(Self::on_project_remove))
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
            .children(
                (!self.zen_mode && self.config.show_menu_bar)
                    .then(|| self.render_menu_bar(window, cx)),
            )
            .children((!self.zen_mode && !self.config.tab_hide).then(|| self.render_tab_bar(cx)))
            .children(external_change_callout)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .children(folder_panel)
                    .children(project_panel)
                    .child(self.render_editor_area(cx))
                    .children(outline_panel)
                    .children(document_map),
            )
            .children((!self.zen_mode).then_some(fif_panel).flatten())
            .children((!self.zen_mode).then_some(find_panel).flatten())
            .children(
                (!self.zen_mode && self.config.show_status_bar).then(|| self.render_status_bar(cx)),
            )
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
            .children(remote_host_key_dialog)
            .children(char_dialog)
            .children(dialog)
            .children(reload_dialog)
            .children(delete_dialog)
            .children(huge_file_dialog)
            .children(fif_replace_dialog)
            .children(rename_dialog)
            .children(tab_menu)
            .children(project_menu)
            .children(project_dialog)
            .children(project_dirty_dialog)
            .children(project_quit_dialog)
    }
}

/// Whether the OS window appearance is currently dark.
fn system_is_dark(cx: &App) -> bool {
    matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

/// Replace each `{}` placeholder in `template` with the corresponding argument.
pub(crate) fn loc_format(template: &str, args: &[&str]) -> String {
    let mut out = template.to_string();
    for arg in args {
        out = out.replacen("{}", arg, 1);
    }
    out
}

/// Load the UI localization from the config directory, or fall back to English.
fn load_localization(config: &Config) -> npp_core::Localization {
    if !config.lang.is_empty() {
        return npp_core::Localization::load_named(&config.lang);
    }
    // Legacy single-file override only before a config file exists, so an
    // explicit English selection (lang = "") is not overridden on restart.
    if npp_core::Config::default_path().exists() {
        return npp_core::Localization::english();
    }
    let path = npp_core::Config::config_dir().join("lang.json");
    npp_core::Localization::load(path).unwrap_or_else(|_| npp_core::Localization::english())
}

pub fn run(files: Vec<PathBuf>) {
    run_with_options(files, LaunchOptions::default());
}

fn ipc_receiver() -> npp_core::ipc::FileReceiver {
    Box::new(|request| {
        let mut q = IPC_QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        q.push(request);
    })
}

pub fn run_with_options(files: Vec<PathBuf>, mut options: LaunchOptions) {
    // IPC: try to become the single-instance server. If another process won
    // the startup race, forward the launch request after its socket/port is
    // ready; if it never becomes available, fall back to opening this window.
    let config_dir = npp_core::Config::config_dir();
    let request = npp_core::ipc::LaunchRequest {
        files: files.clone(),
        goto: options.goto.clone(),
        diff: options.diff.clone(),
        encoding: options.encoding,
    };
    let has_request = !request.files.is_empty()
        || request.goto.is_some()
        || request.diff.is_some()
        || request.encoding.is_some();
    let config = Config::load();
    let allow_forward =
        !options.force_new_instance && (!config.multi_instance || options.reuse_window);
    let mut other_instance_running = false;
    if !options.force_new_instance {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            match npp_core::ipc::start_server(&config_dir, ipc_receiver()) {
                npp_core::ipc::ServerStart::Started => {
                    other_instance_running = false;
                    break;
                }
                npp_core::ipc::ServerStart::Failed => {
                    npp_core::logging::error(
                        "ipc",
                        "IPC server unavailable; continuing without it",
                    );
                    break;
                }
                npp_core::ipc::ServerStart::AlreadyRunning => {
                    other_instance_running = true;
                    if allow_forward && has_request {
                        if npp_core::ipc::try_send_request(&config_dir, &request) {
                            if options.wait {
                                while npp_core::ipc::is_server_running(&config_dir) {
                                    std::thread::sleep(std::time::Duration::from_millis(200));
                                }
                            }
                            return;
                        }
                        if std::time::Instant::now() < deadline {
                            std::thread::sleep(std::time::Duration::from_millis(50));
                            continue;
                        }
                        npp_core::logging::error(
                            "ipc",
                            "another instance holds the lock but did not accept the launch request; opening a new window",
                        );
                    }
                    break;
                }
            }
        }
    }
    options.other_instance_running = other_instance_running;

    npp_core::logging::debug(
        "ui",
        format!("starting UI run loop with {} file argument(s)", files.len()),
    );
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            cx.on_app_quit(|_cx| {
                npp_core::ipc::shutdown();
                async {}
            })
            .detach();
            let config = Config::load();
            let text_system = cx.text_system();
            fonts::init_fonts(text_system);
            register_key_bindings(cx, &config.keybindings);
            let bounds = Bounds::centered(None, size(px(1100.0), px(720.0)), cx);
            let opening = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    // Match packaging/notepadpp-rs.desktop so Wayland/X11 desktops
                    // resolve the window icon and group the application.
                    app_id: Some("notepadpp-rs".to_string()),
                    ..Default::default()
                },
                move |window, cx| {
                    let app = cx.new(move |cx| NotepadApp::new(cx, files, options));
                    let handle = app.clone();
                    window.on_window_should_close(cx, move |window, cx| {
                        handle.update(cx, |app, cx| app.on_native_close(window, cx))
                    });
                    app
                },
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
    npp_core::ipc::shutdown();
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_keys_cover_current_and_legacy_formats() {
        let path = std::path::Path::new("/tmp/a.txt");
        let keys = NotepadApp::backup_keys_for(Some(path), 1, "doc-1");
        let modern = format!(
            "path:{}\u{1f}doc-1",
            npp_core::path_codec::path_to_hex(path)
        );
        assert!(keys.contains(&modern));
        assert!(keys.contains(&"/tmp/a.txt\u{1f}doc-1".to_string()));
        assert!(keys.contains(&"/tmp/a.txt".to_string()));
        assert_eq!(
            NotepadApp::backup_path_from_key(&modern),
            path.to_path_buf()
        );
        assert_eq!(
            NotepadApp::backup_path_from_key("/tmp/a.txt\u{1f}doc-1"),
            path.to_path_buf()
        );
        let untitled = NotepadApp::backup_keys_for(None, 3, "doc-2");
        assert!(untitled.contains(&"untitled-3\u{1f}doc-2".to_string()));
        assert!(untitled.contains(&"untitled-3".to_string()));
    }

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
