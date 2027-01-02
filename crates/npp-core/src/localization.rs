//! UI localization (Notepad++'s `localization.cpp` stand-in).
//!
//! Provides a small key → string table. The built-in table is English; a
//! translation can be loaded from a JSON file (`{"lang": "...", "strings":
//! {"key": "value"}}`). Missing keys fall back to the English string, then to
//! the key itself, so a partial translation never breaks the UI.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

use serde::Deserialize;

/// A loaded string table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Localization {
    lang: String,
    strings: HashMap<String, String>,
}

#[derive(Deserialize)]
struct LocalizationFile {
    #[serde(default)]
    lang: String,
    #[serde(default)]
    strings: HashMap<String, String>,
}

impl Default for Localization {
    fn default() -> Self {
        Self::english()
    }
}

impl Localization {
    /// The built-in English table.
    pub fn english() -> Self {
        let pairs: &[(&str, &str)] = &[
            ("menu.file", "File"),
            ("menu.edit", "Edit"),
            ("menu.search", "Search"),
            ("menu.view", "View"),
            ("menu.encoding", "Encoding"),
            ("menu.language", "Language"),
            ("menu.settings", "Settings"),
            ("menu.tools", "Tools"),
            ("menu.macro", "Macro"),
            ("menu.run", "Run"),
            ("menu.run_item", "Run..."),
            ("run.title", "Run Program"),
            ("run.execute", "Run"),
            ("menu.plugins", "Plugins"),
            ("menu.window", "Window"),
            ("menu.minimize", "Minimize"),
            ("menu.maximize", "Maximize"),
            ("menu.restore", "Restore"),
            ("menu.close_window", "Close Window"),
            ("menu.help", "?"),
            ("menu.new", "New"),
            ("menu.open", "Open…"),
            ("menu.recent_files", "Recent Files"),
            ("menu.clear_recent", "Clear Recent Files"),
            ("menu.save", "Save"),
            ("menu.save_as", "Save As…"),
            ("menu.print", "Print…"),
            ("menu.print_preview", "Print Preview"),
            ("menu.char_panel", "Character Panel"),
            ("menu.define_language", "Define your language..."),
            ("menu.doc_statistics", "Document Statistics..."),
            ("dialog.doc_statistics", "Document Statistics"),
            ("stats.lines", "Lines"),
            ("stats.words", "Words"),
            ("stats.chars", "Characters"),
            ("stats.paragraphs", "Paragraphs"),
            ("stats.selection", "Selected"),
            ("dialog.define_language", "User Defined Language"),
            ("udl.installed", "Installed languages"),
            ("udl.new", "New language"),
            ("udl.name", "Name"),
            ("udl.extensions", "Extensions"),
            ("udl.keywords", "Keywords"),
            ("udl.keywords2", "Keywords 2"),
            ("udl.keywords3", "Keywords 3"),
            ("udl.keywords4", "Keywords 4"),
            ("udl.keywords5", "Keywords 5"),
            ("udl.keywords6", "Keywords 6"),
            ("udl.keywords7", "Keywords 7"),
            ("udl.keywords8", "Keywords 8"),
            ("udl.comment_line", "Line comment"),
            ("udl.comment_start", "Block comment start"),
            ("udl.comment_end", "Block comment end"),
            ("udl.case_ignored", "Ignore case"),
            ("udl.operators1", "Operators 1"),
            ("udl.operators2", "Operators 2"),
            ("udl.number_prefix1", "Number prefix 1"),
            ("udl.number_prefix2", "Number prefix 2"),
            ("udl.number_extras1", "Number extras 1"),
            ("udl.number_extras2", "Number extras 2"),
            ("udl.number_suffix1", "Number suffix 1"),
            ("udl.number_suffix2", "Number suffix 2"),
            ("udl.number_range", "Number range"),
            ("udl.decimal_separator", "Decimal separator"),
            ("udl.delimiters", "Delimiters"),
            ("udl.keyword_prefix", "Keyword prefix"),
            (
                "udl.help_operators_numbers",
                "Operators and numbers: space-separated tokens; empty clears the list.",
            ),
            (
                "udl.help_delimiters",
                "Groups: N: open | escape | close separated by ';' (N=1..8). In each slot, entries are separated by ',' or spaces, and '+' joins alternative tokens in one entry; EOL in open/escape/close marks that entry at line end; write \"\" for an empty placeholder entry. Quote tokens containing | ; \" + , and tokens starting with '((', with double quotes (\"\" escapes a quote); all non-whitespace tokens (including '((' and '))') are accepted; tokens cannot contain whitespace; unchanged groups keep their original XML. XML ((...)) groups double-quote tokens containing ')' or '\"' and escape quotes as \"\"; other quoted-looking spans keep the legacy whitespace split.",
            ),
            (
                "udl.help_prefix",
                "Keywords1..Keywords8 separated by spaces or commas; empty clears all.",
            ),
            (
                "udl.help_keywords",
                "Keywords 2..8: space-separated words per class; empty clears the class; duplicate words are rejected.",
            ),
            ("udl.editing", "Editing {}"),
            ("udl.new_button", "New"),
            ("udl.import", "Import"),
            ("udl.export", "Export"),
            ("udl.dialog_filter", "UDL XML"),
            ("menu.remote_panel", "Remote Files"),
            ("remote.connections", "Connections"),
            ("remote.protocol", "Protocol"),
            ("remote.name", "Name"),
            ("remote.host", "Host"),
            ("remote.port", "Port"),
            ("remote.dir", "Dir"),
            ("remote.user", "User"),
            ("remote.pass", "Pass"),
            ("remote.key", "Key"),
            ("remote.passphrase", "Passphrase"),
            ("remote.ssh_agent", "ssh-agent"),
            ("remote.ca_cert", "CA cert"),
            ("remote.client_cert", "Client cert"),
            ("remote.client_key", "Client key"),
            ("remote.master_password", "Master password"),
            ("remote.master_password_apply", "Set / Unlock"),
            ("remote.master_password_remove", "Remove encryption"),
            (
                "remote.master_password_state_on",
                "Master password: enabled",
            ),
            (
                "remote.master_password_state_off",
                "Master password: disabled",
            ),
            ("remote.master_password_empty", "Enter a master password"),
            (
                "remote.master_password_required",
                "Master password required for encrypted connections",
            ),
            (
                "remote.master_password_error",
                "Incorrect master password or corrupted encrypted connections",
            ),
            (
                "remote.master_password_enabled_status",
                "Remote connections will be encrypted with the master password",
            ),
            (
                "remote.master_password_disabled_status",
                "Encryption removed; remote connections will be saved in plain text",
            ),
            ("remote.store_error", "Remote connection store error: {}"),
            (
                "remote.store_load_failed",
                "Cannot save connections until the store is reloaded successfully",
            ),
            ("remote.insecure_tls", "Allow invalid certs"),
            ("remote.data_mode", "Data mode"),
            ("remote.passive_mode", "Passive"),
            ("remote.active_mode", "Active"),
            ("remote.data_protection", "Data protection"),
            ("remote.data_protection_private", "PROT P (encrypted)"),
            ("remote.data_protection_clear", "PROT C (plaintext)"),
            (
                "remote.insecure_tls_warning",
                "Warning: certificate and host name verification are disabled. \
                 Only use this for FTPS servers you trust; the connection is vulnerable to interception.",
            ),
            (
                "remote.clear_data_warning",
                "Warning: PROT C sends file data over an unencrypted data connection. \
                 Only use this for FTPS servers you trust; transferred files are vulnerable to interception.",
            ),
            ("remote.connect", "Connect"),
            ("remote.up", "Up"),
            ("remote.upload", "Upload"),
            ("remote.refresh", "Refresh"),
            ("menu.open_workspace", "Open Workspace"),
            ("menu.save_workspace", "Save Workspace"),
            ("menu.close_tab", "Close Tab"),
            ("menu.exit", "Exit"),
            ("menu.undo", "Undo"),
            ("menu.redo", "Redo"),
            ("menu.cut", "Cut"),
            ("menu.copy", "Copy"),
            ("menu.paste", "Paste"),
            ("menu.select_all", "Select All"),
            ("menu.duplicate_line", "Duplicate Line"),
            ("menu.delete_line", "Delete Line"),
            ("menu.move_line_up", "Move Line Up"),
            ("menu.move_line_down", "Move Line Down"),
            ("menu.indent", "Indent"),
            ("menu.unindent", "Unindent"),
            ("menu.eol_lf", "EOL: Unix (LF)"),
            ("menu.eol_crlf", "EOL: Windows (CR LF)"),
            ("menu.eol_cr", "EOL: Macintosh (CR)"),
            ("menu.column_editor", "Column Editor…"),
            ("menu.function_params_hint", "Function Parameters Hint"),
            (
                "menu.function_params_prev",
                "Function Parameters Previous Hint",
            ),
            ("menu.function_params_next", "Function Parameters Next Hint"),
            ("calltip.overload", "{} of {}"),
            ("menu.find", "Find…"),
            ("menu.find_in_files", "Find in Files…"),
            ("menu.search_internet", "Search on Internet"),
            ("menu.insert_datetime", "Insert Date/Time"),
            ("menu.replace", "Replace…"),
            ("menu.find_next", "Find Next"),
            ("menu.find_prev", "Find Previous"),
            ("menu.goto", "Go To Line…"),
            ("menu.toggle_bookmark", "Toggle Bookmark"),
            ("menu.next_bookmark", "Next Bookmark"),
            ("menu.prev_bookmark", "Previous Bookmark"),
            ("menu.clear_bookmarks", "Clear All Bookmarks"),
            ("menu.next_change", "Go to Next Change"),
            ("menu.prev_change", "Go to Previous Change"),
            ("menu.clear_change_history", "Clear Change History"),
            ("menu.mark_all", "Mark All"),
            ("menu.clear_marks", "Clear Marks"),
            ("menu.split", "Split View"),
            ("menu.function_list", "Function List"),
            ("menu.document_map", "Document Map"),
            ("menu.zoom_in", "Zoom In"),
            ("menu.zoom_out", "Zoom Out"),
            ("menu.zoom_reset", "Reset Zoom"),
            ("menu.tab_pin", "Pin / Unpin Tab"),
            ("menu.tab_color", "Cycle Tab Color"),
            ("menu.settings_item", "Settings…"),
            ("menu.ui_language", "UI Language…"),
            ("menu.key_bindings", "Key Bindings…"),
            ("menu.style_configurator", "Style Configurator…"),
            ("menu.next_tab", "Next Tab"),
            ("menu.prev_tab", "Previous Tab"),
            ("menu.about", "About notepadpp-rs"),
            ("menu.word_wrap", "Word Wrap"),
            ("menu.line_numbers", "Line Numbers"),
            ("menu.show_whitespace", "Show Whitespace"),
            ("menu.show_eol", "Show End of Line"),
            ("menu.markdown_preview", "Markdown Preview"),
            ("menu.full_screen", "Full Screen"),
            ("menu.open_folder", "Open Folder…"),
            ("menu.folder_panel", "Folder Panel"),
            ("menu.project_panel_1", "Project Panel 1"),
            ("menu.project_panel_2", "Project Panel 2"),
            ("menu.project_panel_3", "Project Panel 3"),
            ("project.title", "Project Panel"),
            ("project.workspace_menu", "Workspace"),
            ("project.edit_menu", "Edit"),
            ("project.new", "New"),
            ("project.open", "Open"),
            ("project.save", "Save"),
            ("project.save_as", "Save As"),
            ("project.reload", "Reload"),
            ("project.add_project", "+Project"),
            ("project.add_folder", "+Folder"),
            ("project.add_files", "+Files"),
            ("project.add_dir", "+Dir"),
            ("project.remove", "Remove"),
            ("project.find", "Find in Projects"),
            ("project.loaded", "Loaded: {}"),
            (
                "project.load_failed",
                "Failed to load project workspace: {}",
            ),
            ("project.saved", "Saved: {}"),
            (
                "project.save_failed",
                "Failed to save project workspace: {}",
            ),
            ("project.new_status", "New workspace"),
            (
                "project.unsaved_block",
                "Save the changes or use Reload to discard them first",
            ),
            (
                "project.save_blocked",
                "Cannot save before the workspace file loads successfully",
            ),
            (
                "project.changed_during_add",
                "The project changed while adding files; nothing was added",
            ),
            ("project.select_target", "Select a project or folder first"),
            ("project.added_project", "Added project"),
            ("project.added_folder", "Added folder"),
            ("project.files_added", "Added {} file(s)"),
            ("project.folder_added", "Added folder: {}"),
            ("project.removed", "Removed from project"),
            ("project.need_selection", "Select an item to remove"),
            ("project.save_copy_as", "Save a Copy As..."),
            ("project.new_workspace", "New Workspace"),
            ("project.open_workspace", "Open Workspace"),
            ("project.reload_workspace", "Reload Workspace"),
            ("project.save_workspace", "Save"),
            ("project.save_as_workspace", "Save As..."),
            ("project.add_new_project", "Add New Project"),
            ("project.find_in_projects", "Find in Projects..."),
            ("project.rename", "Rename"),
            ("project.move_up", "Move Up"),
            ("project.move_down", "Move Down"),
            ("project.modify_file_path", "Modify File Path"),
            ("project.add_folder_menu", "Add Folder"),
            ("project.add_files_menu", "Add Files..."),
            ("project.add_dir_menu", "Add Files from Directory..."),
            ("project.rename_invalid", "Enter a valid name"),
            ("project.path_empty", "Enter a file path"),
            ("project.modify_path_file_only", "Select a file first"),
            ("project.modify_path_title", "Change file full path name"),
            ("project.renamed", "Renamed: {}"),
            ("project.modified_path", "File path changed: {}"),
            ("project.moved", "Moved item"),
            ("project.cannot_move", "The item cannot be moved further"),
            ("project.drop_invalid", "Cannot drop the item there"),
            (
                "project.select_edit_target",
                "Select a project, folder or file first",
            ),
            ("project.copy_saved", "Saved a copy: {}"),
            ("project.copy_failed", "Failed to save a copy: {}"),
            ("project.missing_file", "File not found: {}"),
            (
                "project.save_changes",
                "The workspace was modified. Do you want to save it?",
            ),
            ("menu.distraction_free", "Distraction Free Mode"),
            ("menu.porting_plan", "Porting Plan (docs/porting-plan.md)"),
            ("menu.compare", "Compare Documents…"),
            ("menu.macro_record", "Start / Stop Recording"),
            ("menu.macro_play", "Play"),
            ("menu.macro_save", "Save Macro…"),
            ("menu.macro_manage", "Manage Macros…"),
            ("menu.not_implemented", "(not implemented)"),
            ("find.label", "Find:"),
            ("find.replace_label", "Replace:"),
            ("find.next", "Find Next"),
            ("find.prev", "Find Prev"),
            ("find.count", "Count"),
            ("fif.folder", "Folder"),
            ("fif.filter", "Filters"),
            ("fif.recursive", "In all sub-folders"),
            ("fif.include_hidden", "In hidden folders"),
            ("fif.purge_before_every_search", "Purge for every search"),
            ("fif.find_all", "Find All"),
            ("fif.replace", "Replace in Files"),
            ("fif.project1", "Project 1"),
            ("fif.project2", "Project 2"),
            ("fif.project3", "Project 3"),
            ("fif.need_pattern", "Enter a search pattern"),
            (
                "fif.no_project_files",
                "No files in the selected Project Panel(s)",
            ),
            (
                "fif.replace_confirm_projects",
                "Do you want to replace all occurrences in all documents in the selected Project Panel(s)?",
            ),
            ("fif.replace_confirm_panels", "Project Panel(s): {}"),
            ("fif.need_pattern_folder", "Enter a pattern and a folder"),
            (
                "fif.folder_not_found",
                "Folder not found or not readable: {}",
            ),
            ("fif.searching", "Searching…"),
            ("fif.matches", "{} match(es)"),
            ("fif.replacing", "Replacing…"),
            ("fif.busy", "Another search or replace is still running"),
            ("fif.replace_confirm_title", "Are you sure?"),
            (
                "fif.replace_confirm_dir",
                "Are you sure you want to replace all occurrences in:",
            ),
            ("fif.replace_confirm_filetype", "For file type:"),
            (
                "fif.replaced_one",
                "Replace in Files: 1 occurrence was replaced.",
            ),
            (
                "fif.replaced_many",
                "Replace in Files: {} occurrences were replaced.",
            ),
            ("fif.replace_failed", "Replace in Files failed: {}"),
            ("fif.search_failed", "Find in Files failed: {}"),
            ("fif.replace_failed_files", " ({} file(s) were not updated)"),
            (
                "fif.replace_failed_open_tabs",
                " ({} occurrence(s) in open tabs were already replaced)",
            ),
            (
                "fif.replace_truncated",
                " (stopped at the file limit; some files were not processed)",
            ),
            ("find.mark_all", "Mark All"),
            ("find.bookmark_line", "Bookmark line"),
            ("find.purge_before_search", "Purge for each search"),
            ("find.clear_marks", "Clear Marks"),
            ("find.close", "Close"),
            ("find.replace_one", "Replace"),
            ("find.replace_all", "Replace All"),
            ("opt.match_case", "Match case"),
            ("opt.whole_word", "Whole word"),
            ("opt.regex", "Regex"),
            ("opt.wrap", "Wrap around"),
            ("opt.in_selection", "In selection"),
            ("opt.backward", "Backward"),
            ("opt.fold_kana", "Kana/width"),
            ("section.general", "General"),
            (
                "settings.hot_exit",
                "Hot exit (restore unsaved tabs on next launch)",
            ),
            ("settings.show_menu_bar", "Show menu bar"),
            ("settings.show_status_bar", "Show status bar"),
            ("section.editing", "Editing"),
            (
                "settings.editing_right_click",
                "Right-click keeps selection",
            ),
            (
                "settings.editing_line_cut_copy",
                "Copy/Cut line without selection",
            ),
            (
                "settings.editing_disable_drag",
                "Disable selected-text drag and drop",
            ),
            (
                "settings.editing_multi",
                "Enable multi-editing (extra carets)",
            ),
            (
                "settings.editing_column_multi",
                "Column selection to multi-editing",
            ),
            ("settings.editing_smooth_font", "Enable smooth font"),
            ("settings.editing_virtual_space", "Enable virtual space"),
            ("section.indentation_language", "Indentation per language"),
            ("settings.indent_language", "Language"),
            ("settings.indent_tab_width", "Indent size"),
            ("settings.indent_use_spaces", "Indent using spaces"),
            ("settings.indent_reset", "Reset to default"),
            ("section.indentation", "Indentation"),
            ("section.display", "Display"),
            ("section.new_docs", "New documents"),
            ("section.misc", "Misc"),
            ("settings.tab_width", "Tab width"),
            ("settings.use_spaces", "Replace by spaces"),
            ("settings.auto_indent", "Auto-indent"),
            ("autoindent.none", "None"),
            ("autoindent.basic", "Basic"),
            ("autoindent.advanced", "Advanced"),
            ("settings.backspace_unindent", "Backspace unindent"),
            ("settings.highlight_active_line", "Highlight active line"),
            ("highlight.none", "None"),
            ("highlight.frame", "Frame"),
            ("highlight.highlight", "Highlight"),
            (
                "settings.highlight_frame_width",
                "Active line frame width (1-6)",
            ),
            ("settings.open_save_dir", "Open/Save dialog directory"),
            ("opensave.follow_current", "Follow current document"),
            ("opensave.remember_last", "Remember last used"),
            ("opensave.user_defined", "User defined"),
            ("settings.auto_completion", "Auto-completion"),
            ("settings.default_dir", "Default directory"),
            ("settings.show_line_numbers", "Show line numbers"),
            ("settings.word_wrap", "Word wrap"),
            ("settings.font_family", "Font family"),
            ("settings.font_size", "Font size"),
            ("settings.default_eol", "Default EOL"),
            ("settings.default_encoding", "Default encoding"),
            ("settings.default_language", "Default language"),
            ("settings.detect_encoding", "Detect encoding on open"),
            ("section.margins_edge", "Margins/Border/Edge"),
            ("settings.border_edge", "Show border/edge line"),
            ("settings.bookmark_margin", "Show bookmark margin"),
            ("settings.change_margin", "Show change-history margin"),
            ("settings.change_indicator", "Show change-history indicator"),
            (
                "settings.line_number_dynamic",
                "Dynamic line-number margin width",
            ),
            ("settings.folder_style", "Folder marker style"),
            ("folder.box", "Box"),
            ("folder.simple", "Simple"),
            ("folder.arrow", "Arrow"),
            ("folder.circle", "Circle"),
            ("folder.none", "None"),
            ("section.highlighting", "Highlighting"),
            ("settings.mark_all_case", "Mark all: match case"),
            ("settings.mark_all_word", "Mark all: whole word only"),
            ("settings.smart_highlighting", "Enable smart highlighting"),
            ("settings.smart_case", "Smart highlighting: match case"),
            ("settings.smart_word", "Smart highlighting: whole word only"),
            (
                "settings.smart_find",
                "Smart highlighting uses Find dialog settings",
            ),
            ("settings.tag_match_highlight", "Highlight matching tags"),
            ("settings.tag_attr_highlight", "Highlight tag attributes"),
            (
                "settings.tag_non_html_zone",
                "Highlight tags in comment/PHP/ASP zones",
            ),
            ("section.searching", "Searching"),
            (
                "settings.fill_find_selected",
                "Fill Find with selected text",
            ),
            (
                "settings.fill_find_caret",
                "Select word under caret when nothing selected",
            ),
            (
                "settings.fill_find_threshold",
                "Max characters to auto-fill Find",
            ),
            ("settings.find_monospaced", "Monospaced font in Find dialog"),
            (
                "settings.find_always_visible",
                "Keep Find dialog open after search",
            ),
            (
                "settings.find_once_per_line",
                "Find results: one entry per found line",
            ),
            (
                "settings.fif_prefer_disk",
                "Find in Files prefers on-disk content",
            ),
            (
                "settings.fill_dir_active_doc",
                "Fill Find in Files directory from active document",
            ),
            ("section.language", "Language"),
            ("settings.language_menu_compact", "Compact language menu"),
            (
                "settings.backslash_sql",
                "Treat backslash as escape character for SQL",
            ),
            (
                "settings.matlab_octave_mode",
                "Parse MATLAB files with Octave rules",
            ),
            (
                "settings.vb_multiline_strings",
                "Allow VB strings to continue over line ends",
            ),
            (
                "settings.pascal_smart_highlighting",
                "Pascal: smart property/export highlighting",
            ),
            (
                "settings.haskell_allow_hash",
                "Haskell: allow trailing # on identifiers (MagicHash)",
            ),
            (
                "settings.haskell_allow_quotes",
                "Haskell: highlight quoted names and promoted constructors",
            ),
            (
                "settings.haskell_allow_questionmark",
                "Haskell: allow ? to start implicit parameters",
            ),
            (
                "settings.haskell_highlight_safe",
                "Haskell: highlight the safe keyword in imports",
            ),
            (
                "settings.haskell_cpp",
                "Haskell: highlight C-preprocessor lines",
            ),
            (
                "settings.verilog_track_preprocessor",
                "Verilog: track preprocessor conditionals",
            ),
            (
                "settings.verilog_update_preprocessor",
                "Verilog: update preprocessor definitions",
            ),
            (
                "settings.verilog_port_styling",
                "Verilog: style input/output/inout ports",
            ),
            (
                "settings.verilog_allupper_keywords",
                "Verilog: style all-uppercase identifiers as keywords",
            ),
            ("section.date_time", "Multi-Instance & Date"),
            (
                "settings.date_time_reverse",
                "Reverse default date/time order",
            ),
            ("settings.date_time_format", "Date/time format"),
            ("datefmt.iso", "yyyy-MM-dd HH:mm:ss"),
            ("datefmt.dmy", "dd/MM/yyyy HH:mm:ss"),
            ("datefmt.us", "MMM d, yyyy HH:mm:ss"),
            ("section.delimiter", "Delimiter"),
            (
                "settings.delimiter_default_chars",
                "Use default word characters",
            ),
            ("settings.delimiter_pair", "Delimiter pair"),
            ("delim.parens", "( )"),
            ("delim.brackets", "[ ]"),
            ("delim.braces", "{ }"),
            ("settings.delimiter_entire_doc", "Allow on entire document"),
            ("section.performance", "Performance"),
            (
                "settings.large_file_restriction",
                "Enable large-file restriction",
            ),
            (
                "settings.large_file_size",
                "Large-file size limit (MB, 1-4096)",
            ),
            (
                "settings.large_file_deactivate_wrap",
                "Deactivate word wrap for large files",
            ),
            (
                "settings.large_file_allow_ac",
                "Allow autocomplete for large files",
            ),
            (
                "settings.large_file_allow_brace",
                "Allow brace matching for large files",
            ),
            (
                "settings.large_file_allow_smart",
                "Allow smart highlighting for large files",
            ),
            (
                "settings.large_file_allow_link",
                "Allow clickable links for large files",
            ),
            (
                "settings.large_file_suppress_2gb",
                "Suppress warning for files >= 2 GB",
            ),
            ("section.cloud_link", "Cloud & Link"),
            ("settings.clickable_link", "Enable clickable links"),
            (
                "settings.clickable_link_no_underline",
                "Clickable links without underline",
            ),
            (
                "settings.clickable_link_fullbox",
                "Clickable links in full-box mode",
            ),
            ("section.search_engine", "Search Engine"),
            ("settings.search_engine", "Search engine"),
            ("engine.duckduckgo", "DuckDuckGo"),
            ("engine.google", "Google"),
            ("engine.bing", "Bing"),
            ("engine.yahoo", "Yahoo!"),
            ("engine.stackoverflow", "Stack Overflow"),
            ("engine.custom", "Custom"),
            (
                "settings.auto_completion_ignore_numbers",
                "Ignore numeric prefixes in autocomplete",
            ),
            (
                "settings.auto_completion_tab_confirm",
                "Confirm autocomplete with Tab",
            ),
            ("settings.auto_completion_brief", "Brief autocomplete list"),
            (
                "settings.auto_completion_func_params",
                "Function parameter hints",
            ),
            (
                "settings.backup_verbose",
                "Verbose backup (numbered .bak files)",
            ),
            (
                "settings.backup_use_custom_dir",
                "Use custom backup directory",
            ),
            ("settings.backup_dir", "Backup directory"),
            (
                "settings.delimiter_chars_added",
                "Additional word characters",
            ),
            ("settings.excluded_language", "Language for menu exclusion"),
            (
                "settings.hide_excluded_language",
                "Hide this language from Language menu",
            ),
            ("settings.cloud_path", "Cloud settings path"),
            ("settings.uri_schemes", "Customized URI schemes"),
            ("settings.search_engine_custom", "Custom search URL"),
            ("section.logging", "Logging"),
            ("settings.log_enabled", "Write log file"),
            ("settings.saved", "Settings saved"),
            (
                "settings.langs_not_saved",
                "Settings saved, but langs.xml could not be written: {}",
            ),
            ("settings.restart_cloud", "cloud path applies after restart"),
            (
                "settings.applied_not_saved",
                "Settings applied but not saved",
            ),
            ("picker.indent_language", "Indentation language"),
            ("picker.exclude_language", "Language to hide from menu"),
            ("settings.log_level", "Log level"),
            ("log.off", "Off"),
            ("log.error", "Error"),
            ("log.info", "Info"),
            ("log.debug", "Debug"),
            (
                "settings.auto_completion_enter_confirm",
                "Confirm autocomplete with Enter",
            ),
            ("settings.auto_completion_source", "Autocomplete source"),
            ("auto.source.function", "Keywords"),
            ("auto.source.word", "Document words"),
            ("auto.source.both", "Both"),
            (
                "settings.auto_completion_min_chars",
                "Autocomplete minimum characters (1-9)",
            ),
            ("settings.backup_on_save", "Backup file on save (.bak)"),
            ("settings.auto_save", "Auto-save (crash recovery)"),
            ("settings.auto_save_interval", "Auto-save interval (sec)"),
            ("settings.remember_session", "Remember last session"),
            ("settings.max_recent", "Max recent files"),
            ("section.recent_files", "Recent Files History"),
            (
                "settings.recent_in_submenu",
                "Put recent files in a submenu",
            ),
            (
                "settings.check_history",
                "Check whether recent files still exist",
            ),
            ("settings.recent_display", "Recent file display"),
            ("recent.full_path", "Full path"),
            ("recent.file_name", "File name only"),
            ("recent.custom", "Custom length"),
            ("settings.recent_custom_len", "Custom display length"),
            ("section.print", "Print"),
            ("print.title", "Print Settings"),
            ("print.paper", "Paper size"),
            ("print.font_size", "Font size"),
            ("print.margin", "Margin"),
            ("print.header", "Header"),
            ("print.line_numbers", "Print line numbers"),
            ("print.form_feed", "Form feed page break"),
            ("print.print_option", "Print option"),
            ("print.option_normal", "Normal"),
            ("print.option_invert", "Invert light"),
            ("print.option_black", "Black on white"),
            ("print.option_color", "Colour on white"),
            ("print.header_left", "Header left"),
            ("print.header_middle", "Header middle"),
            ("print.header_right", "Header right"),
            ("print.footer_left", "Footer left"),
            ("print.footer_middle", "Footer middle"),
            ("print.footer_right", "Footer right"),
            ("print.header_font_name", "Header font name (empty = Arial)"),
            ("print.header_font_style", "Header font style"),
            ("print.footer_font_name", "Footer font name (empty = Arial)"),
            ("print.footer_font_style", "Footer font style"),
            ("print.font_bold", "Bold"),
            ("print.font_italic", "Italic"),
            ("print.header_font_size", "Header font size (0 = auto)"),
            ("print.footer_font_size", "Footer font size (0 = auto)"),
            ("print.auto", "Auto"),
            ("print.from_page", "From page (empty = first)"),
            ("print.to_page", "To page (empty = last)"),
            ("settings.theme", "Theme"),
            ("theme.light", "Light"),
            ("theme.dark", "Dark"),
            ("theme.system", "System"),
            ("settings.spell_check", "Spell check"),
            ("settings.auto_close", "Auto-close brackets"),
            ("settings.auto_close_parens", "Auto-close parentheses ()"),
            (
                "settings.auto_close_square",
                "Auto-close square brackets []",
            ),
            ("settings.auto_close_braces", "Auto-close braces {}"),
            ("settings.edge_column", "Edge column"),
            (
                "settings.scroll_beyond_last_line",
                "Scroll beyond last line",
            ),
            ("settings.multi_line_tab", "Multi-line tab bar"),
            ("settings.show_wrap_marker", "Show wrap marker"),
            ("section.tabbar", "Tab Bar"),
            ("settings.tab_close_button", "Show close button on tabs"),
            ("settings.tab_pin_button", "Show pin button on tabs"),
            (
                "settings.tab_buttons_on_inactive",
                "Show buttons on inactive tabs",
            ),
            (
                "settings.tab_show_only_pinned",
                "Show pin button only on pinned tabs",
            ),
            ("settings.tab_double_click", "Double-click tab to close"),
            ("settings.tab_drag_drop", "Enable tab drag and drop"),
            ("settings.first_line_tab_name", "Use first line as tab name"),
            ("settings.tab_draw_top_bar", "Draw top bar on active tab"),
            ("settings.tab_reduce", "Reduced tab bar height"),
            ("settings.tab_vertical", "Vertical tab bar"),
            ("settings.tab_hide", "Hide tab bar"),
            ("settings.tab_quit_on_empty", "Quit when last tab is closed"),
            ("settings.tab_compact_label_len", "Compact tab label length"),
            ("settings.multi_instance", "Allow multiple instances"),
            ("column.text", "Text to insert"),
            ("column.number", "Insert number (\\i)"),
            ("column.start", "Start"),
            ("column.increment", "Increment"),
            ("goto.label", "Go to line:"),
            ("confirm.save_changes", "Save changes before closing?"),
            ("confirm.huge_file_title", "Opening huge file warning"),
            (
                "confirm.huge_file_message",
                "Opening a huge file of 2GB+ ({}) could take several minutes.\nDo you want to open it?",
            ),
            ("status.ln", "Ln"),
            ("status.col", "Col"),
            ("status.sel", "Sel"),
            ("status.chars", "chars"),
            ("status.lines", "lines"),
            ("dialog.settings", "Settings"),
            ("dialog.column_editor", "Column Editor"),
            ("dialog.compare", "Compare Documents"),
            ("dialog.macro_name", "Macro name"),
            ("dialog.macro_manage", "Manage Macros"),
            ("dialog.ui_language", "UI Language"),
            ("dialog.cancel", "Cancel"),
            ("dialog.key_bindings", "Key Bindings"),
            ("dialog.style", "Style Configurator"),
            ("style.theme", "Select theme:"),
            ("style.color", "Color (RRGGBB)"),
            ("dialog.print_preview", "Print Preview (page 1)"),
            ("about.port", "A Notepad++ (GPL-3.0) port to Rust + GPUI."),
            ("about.license", "License: GPL-3.0-or-later"),
            (
                "about.upstream",
                "Upstream: Notepad++ (https://notepad-plus-plus.org/)",
            ),
            ("dialog.go_to_line", "Go to line:"),
            ("dialog.save_changes", "Save changes before closing?"),
            ("button.apply", "Apply"),
            ("button.yes", "Yes"),
            ("button.no", "No"),
            ("button.cancel", "Cancel"),
            ("button.close", "Close"),
            ("button.delete", "Delete"),
            ("button.insert", "Insert"),
            ("button.reset", "Reset"),
            ("button.save", "Save"),
            ("button.dont_save", "Don't Save"),
            ("button.save_all", "Save All"),
            ("button.dont_save_all", "Don't Save All"),
            ("button.go", "Go"),
            ("button.ok", "OK"),
            ("button.open", "Open"),
            ("find.title", "Find"),
            ("find.replace", "Replace"),
            ("panel.function_list", "Function List"),
            ("status.no_macro", "No macro recorded"),
            ("status.need_two_tabs", "Compare: need at least two tabs"),
            ("lang.normal", "Normal text"),
            ("status.read_only", "This document is read-only"),
            ("status.open_failed", "Failed to open {}: {}"),
            ("status.saved", "Saved {}"),
            (
                "status.saved_utf8_fallback",
                "Saved {} as UTF-8 (selected code page cannot represent the text)",
            ),
            ("status.save_failed", "Save failed: {}"),
            ("status.eol_set", "EOL set to {}"),
            ("status.encoding_set", "Encoding set to {}"),
            ("status.language_set", "Language set to {}"),
            ("status.tab_pinned_close", "Tab is pinned (unpin to close)"),
            ("status.recovered", "Recovered {} unsaved file(s)"),
            (
                "status.session_save_failed",
                "Failed to save session; operation cancelled",
            ),
            ("status.ui_language", "UI language: {}"),
            ("status.eol_tooltip", "Line ending"),
            ("status.eol_title", "Line ending (EOL)"),
            ("status.mixed", " (Mixed)"),
            ("tab.new", "new"),
            ("tab.close", "Close tab"),
            ("tabmenu.close", "Close"),
            ("tabmenu.close_multiple", "Close Multiple Tabs"),
            ("tabmenu.pin", "Pin Tab"),
            ("tabmenu.unpin", "Unpin Tab"),
            ("tabmenu.save", "Save"),
            ("tabmenu.save_as", "Save As..."),
            ("tabmenu.open_into", "Open into"),
            ("tabmenu.rename", "Rename"),
            ("tabmenu.move_to_trash", "Move to Recycle Bin"),
            ("tabmenu.reload", "Reload"),
            ("tabmenu.print", "Print"),
            ("tabmenu.readonly_npp", "Read-Only in Notepad++"),
            ("tabmenu.readonly_file", "Read-Only Attribute in Windows"),
            ("tabmenu.copy_to_clipboard", "Copy to Clipboard"),
            ("tabmenu.move_document", "Move Document"),
            ("tabmenu.apply_color", "Apply Color to Tab"),
            ("tabmenu.copy_doc_id", "Copy Document ID"),
            ("tabmenu.close_all_but_this", "Close All BUT This"),
            ("tabmenu.close_all_but_pinned", "Close All BUT Pinned"),
            ("tabmenu.close_left", "Close All to the Left"),
            ("tabmenu.close_right", "Close All to the Right"),
            ("tabmenu.close_unchanged", "Close All Unchanged"),
            (
                "tabmenu.open_folder_explorer",
                "Open Containing Folder in Explorer",
            ),
            ("tabmenu.open_folder", "Open Containing Folder"),
            ("tabmenu.open_cmd", "Open Containing Folder in cmd"),
            (
                "tabmenu.open_powershell",
                "Open Containing Folder in PowerShell",
            ),
            (
                "tabmenu.open_workspace",
                "Open Containing Folder as Workspace",
            ),
            ("tabmenu.open_default_viewer", "Open in Default Viewer"),
            ("tabmenu.copy_full_path", "Copy Full File Path"),
            ("tabmenu.copy_filename", "Copy Filename"),
            ("tabmenu.copy_dir_path", "Copy Current Dir. Path"),
            ("tabmenu.move_start", "Move to Start"),
            ("tabmenu.move_end", "Move to End"),
            ("tabmenu.move_other_view", "Move to Other View"),
            ("tabmenu.clone_other_view", "Clone to Other View"),
            ("tabmenu.move_new_instance", "Move to New Instance"),
            ("tabmenu.open_new_instance", "Open in New Instance"),
            ("tabmenu.apply_color_n", "Apply Color {}"),
            ("tabmenu.remove_color", "Remove Color"),
            ("status.tab_pinned", "Tab pinned"),
            ("status.tab_unpinned", "Tab unpinned"),
            ("status.copied", "Copied: {}"),
            ("status.no_folder", "No folder for this tab"),
            ("status.opened", "Opened {}"),
            ("status.open_folder_failed", "Failed to open folder: {}"),
            ("status.opened_in", "Opened {} in {}"),
            ("status.open_shell_failed", "Failed to open shell: {}"),
            (
                "status.cmd_windows_only",
                "cmd / PowerShell are only available on Windows",
            ),
            ("status.folder_as_workspace", "Folder as workspace: {}"),
            ("status.no_file_on_disk", "No file on disk for this tab"),
            ("status.open_file_failed", "Failed to open file: {}"),
            ("status.readonly_on", "Read-Only in Notepad++: on"),
            ("status.readonly_off", "Read-Only in Notepad++: off"),
            (
                "status.file_readonly_on",
                "File read-only attribute: on ({})",
            ),
            (
                "status.file_readonly_off",
                "File read-only attribute: off ({})",
            ),
            (
                "status.file_attr_change_failed",
                "Failed to change file attribute: {}",
            ),
            (
                "status.file_attr_read_failed",
                "Failed to read file attribute: {}",
            ),
            (
                "status.rename_needs_disk",
                "Rename is only available for files on disk",
            ),
            ("status.rename_enter_name", "Rename: enter a file name"),
            (
                "status.rename_no_separator",
                "Rename: name cannot contain a path separator",
            ),
            (
                "status.rename_no_parent",
                "Rename: cannot determine parent directory",
            ),
            ("status.rename_exists", "Rename failed: {} already exists"),
            ("status.renamed_to", "Renamed to {}"),
            ("status.rename_failed", "Rename failed: {}"),
            ("status.moved_to_trash", "Moved to Recycle Bin: {}"),
            ("status.trash_failed", "Move to Recycle Bin failed: {}"),
            ("status.moved_other_view", "Moved to other view"),
            ("status.cloned_other_view", "Cloned to other view"),
            (
                "status.save_before_new_instance",
                "Save changes before opening in a new instance",
            ),
            ("status.opened_new_instance", "Opened {} in a new instance"),
            (
                "status.new_instance_failed",
                "Failed to start new instance: {}",
            ),
            ("status.no_file_to_reload", "No file on disk to reload"),
            ("status.reloaded", "Reloaded {}"),
            ("status.reload_failed", "Reload failed: {}"),
            (
                "confirm.reload_message",
                "Reload {} and discard unsaved changes?",
            ),
            (
                "confirm.delete_message",
                "Move {} to the Recycle Bin? Unsaved changes will be discarded.",
            ),
            ("button.reload", "Reload"),
            ("button.move_to_trash", "Move to Recycle Bin"),
            ("button.dismiss", "Dismiss"),
            ("callout.external_change_title", "File changed externally"),
            (
                "callout.external_change_description",
                "{} was modified by another program. Saving will overwrite those changes.",
            ),
            ("window.read_only_suffix", " [Read-Only]"),
            ("placeholder.new_file_name", "New file name"),
            ("placeholder.find_what", "Find what"),
            ("placeholder.replace_with", "Replace with"),
            ("placeholder.line_number", "Line number"),
            ("placeholder.font_family", "Font family"),
            ("placeholder.default_directory", "Default directory"),
            ("placeholder.backup_directory", "Backup directory"),
            ("placeholder.word_characters", "Word characters"),
            ("placeholder.uri_schemes", "URI schemes"),
            ("placeholder.cloud_path", "Cloud path"),
            ("placeholder.search_url", "Search URL"),
            ("placeholder.run_command", "Run command"),
            ("placeholder.udl_name", "My Language"),
            ("placeholder.udl_extensions", "ext1 ext2"),
            ("placeholder.udl_keywords", "keyword words"),
            ("placeholder.udl_comment_line", "//"),
            ("placeholder.udl_comment_start", "/*"),
            ("placeholder.udl_comment_end", "*/"),
            ("placeholder.udl_operators", "+ - << >>"),
            ("placeholder.udl_number_prefix", "0x 0b"),
            ("placeholder.udl_number_extras", "0123456789abcdef _"),
            ("placeholder.udl_number_suffix", "u l f"),
            ("placeholder.udl_number_range", ".."),
            (
                "placeholder.udl_decimal_separator",
                "0=dot, 1=comma, 2=both",
            ),
            (
                "placeholder.udl_delimiters",
                "1: [ | \\ | ] ; 2: ` | \\ | `",
            ),
            ("placeholder.udl_keyword_prefix", "Keywords1 Keywords3"),
            ("placeholder.remote_host", "host"),
            ("placeholder.remote_port", "port"),
            ("placeholder.remote_dir", "/path"),
            ("placeholder.remote_user", "user"),
            ("placeholder.remote_pass", "password"),
            ("placeholder.remote_master_password", "master password"),
            (
                "placeholder.remote_key",
                "key file (empty = password or ssh-agent)",
            ),
            (
                "placeholder.remote_passphrase",
                "key passphrase (empty = unencrypted key)",
            ),
            (
                "placeholder.remote_ca_cert",
                "CA cert PEM file for FTPS (empty=system roots)",
            ),
            (
                "placeholder.remote_client_cert",
                "client certificate PEM file for FTPS",
            ),
            (
                "placeholder.remote_client_key",
                "client private key file for FTPS (PEM/OpenSSH)",
            ),
            (
                "placeholder.remote_client_key_passphrase",
                "client key passphrase (empty = unencrypted key)",
            ),
            ("placeholder.remote_name", "name"),
            ("placeholder.folder", "Folder"),
            ("placeholder.filters", "Filters"),
            ("placeholder.rrggbb", "RRGGBB"),
            ("placeholder.project_name", "Name"),
            ("status.find_enter_pattern", "Find: enter a search pattern"),
            ("status.find_failed", "Find failed: {}"),
            ("status.no_matches", "No matches found for \"{}\""),
            ("status.match_of", "Match {} of {} for \"{}\""),
            (
                "status.count_enter_pattern",
                "Count: enter a search pattern",
            ),
            ("status.count_matches", "Count: {} match(es) for \"{}\""),
            ("status.mark_enter_pattern", "Mark: enter a search pattern"),
            ("status.marked_matches", "Marked {} match(es) for \"{}\""),
            ("status.mark_failed", "Mark failed: {}"),
            ("status.marks_cleared", "Marks cleared"),
            (
                "status.replace_enter_pattern",
                "Replace: enter a search pattern",
            ),
            ("status.replace_failed", "Replace failed: {}"),
            ("status.replaced_one", "Replaced 1 occurrence"),
            ("status.replaced_many", "Replaced {} occurrence(s)"),
            ("status.goto_enter_line", "Go to line: enter a line number"),
            (
                "status.goto_out_of_range",
                "Line \"{}\" is out of range (1..={})",
            ),
            ("status.goto_line", "Go to line {}"),
            (
                "status.select_word_or_text",
                "Select text or place caret on a word",
            ),
            (
                "status.search_url_not_configured",
                "Search URL is not configured",
            ),
            ("status.open_url_failed", "Failed to open URL: {}"),
            ("status.external_change", "File changed externally: {}"),
            ("status.macro_record_started", "Macro recording started"),
            (
                "status.macro_record_stopped",
                "Macro recording stopped ({} steps)",
            ),
            ("status.macro_played_steps", "Played macro ({} steps)"),
            ("status.macro_name_empty", "Macro name is empty"),
            ("status.macro_saved", "Macro \"{}\" saved"),
            ("status.macro_save_failed", "Save macro failed: {}"),
            ("status.macro_played", "Played macro \"{}\""),
            ("status.macro_deleted", "Macro \"{}\" deleted"),
            ("status.plugin_message", "Plugin {}: {}"),
            ("status.plugin_not_found", "Plugin not found: {}"),
            ("status.column_insert", "Column insert on {} line(s)"),
            ("status.run_failed", "Run failed: {}"),
            ("udl.need_name", "Enter a language name"),
            ("udl.need_extension", "Enter at least one extension"),
            ("udl.need_select", "Select a language first"),
            ("udl.invalid_field", "Invalid value: {}"),
            ("udl.imported", "Imported {}"),
            ("udl.import_failed", "Import failed: {}"),
            ("udl.exported", "Exported {}"),
            ("udl.export_failed", "Export failed: {}"),
            ("udl.no_source", "No UDL source found for {}"),
            ("udl.deleted", "Deleted {}"),
            ("udl.delete_failed", "Delete failed: {}"),
            ("status.invalid_color", "Invalid color: {}"),
            ("status.style_updated", "Style \"{}\" updated"),
            ("status.theme_updated", "Theme \"{}\" applied"),
            ("status.invalid_keystroke", "Invalid keystroke: {}"),
            ("status.key_bound", "Bound \"{}\" to {} (restart to apply)"),
            ("status.key_reset", "Reset \"{}\" to {}"),
            ("macro.steps", "{} ({} steps)"),
            ("remote.connecting", "Connecting to {}..."),
            ("remote.connected_entries", "Connected: {} entries"),
            ("remote.connection_error", "Remote error: {}"),
            ("remote.invalid_settings", "Invalid connection settings: {}"),
            ("remote.entries", "{} entries"),
            ("remote.list_failed", "List failed: {}"),
            ("remote.entries_in", "{} entries in {}"),
            ("remote.cd_failed", "cd failed: {}"),
            ("remote.downloaded", "Downloaded {} ({} bytes)"),
            ("remote.write_failed", "Write failed: {}"),
            ("remote.download_failed", "Download failed: {}"),
            ("remote.not_connected", "Not connected"),
            ("remote.uploaded", "Uploaded {}"),
            ("remote.upload_failed", "Upload failed: {}"),
            ("remote.deleted", "Deleted {}"),
            ("remote.delete_failed", "Delete failed: {}"),
            ("remote.enter_host", "Enter a host"),
            ("remote.saved_connection", "Saved connection '{}'"),
            ("remote.dir_label", "[dir] {}"),
            ("remote.file_size_label", "{}  ({} B)"),
            ("remote.host_key_title", "Unknown SFTP Host Key"),
            (
                "remote.host_key_summary",
                "The host {}:{} is not listed in known_hosts.",
            ),
            ("remote.host_key_details", "Key: {} {}"),
            ("remote.host_key_known_hosts", "known_hosts: {}"),
            (
                "remote.host_key_warning",
                "Verify the fingerprint before trusting it. A changed key for an existing host is always rejected.",
            ),
            ("remote.host_key_trust", "Trust and Connect"),
            ("remote.host_key_reject", "Reject"),
            (
                "remote.host_key_waiting",
                "Confirm the host key for {}:{} to continue",
            ),
            (
                "remote.host_key_rejected",
                "Cancelled: the host key for {}:{} was not trusted",
            ),
            (
                "remote.host_key_trust_failed",
                "Could not save host key to known_hosts: {}",
            ),
            ("find.history_tooltip", "Find history"),
            ("find.replace_history_tooltip", "Replace history"),
            ("status.print_failed", "Print failed: {}"),
            ("status.printed_to", "Printed to {}"),
            (
                "status.printed_to_open_failed",
                "Printed to {} (open failed: {})",
            ),
            (
                "status.hot_exit_backup_failed_close",
                "Hot Exit: failed to save backup; close cancelled",
            ),
            (
                "status.hot_exit_backup_failed_quit",
                "Hot Exit: failed to save backup; quit cancelled",
            ),
            (
                "status.workspace_load_failed",
                "Failed to load workspace: {}",
            ),
            ("status.workspace_loaded", "Loaded workspace: {}"),
            (
                "status.workspace_save_failed",
                "Failed to save workspace: {}",
            ),
            ("status.workspace_saved", "Saved workspace: {}"),
            ("print.preview_page", "-- page 1/{} ({} lines total) --"),
            ("workspace.dialog_filter", "Notepad++ Workspace"),
            ("status.cloud_path_error", "Cloud path error: {}"),
            ("status.recent_cleared", "Recent files cleared"),
            ("project.default_name", "Project {}"),
            ("project.default_folder", "Folder"),
            ("project.dialog_filter", "Project Workspace"),
            ("status.rename_name_too_long", "name too long"),
            ("markdown.image_placeholder", "[image] {}"),
            ("markdown.image_placeholder_alt", "[image: {}] {}"),
            ("status.document_id", "ID: {}"),
            ("date.month.1", "January"),
            ("date.month.2", "February"),
            ("date.month.3", "March"),
            ("date.month.4", "April"),
            ("date.month.5", "May"),
            ("date.month.6", "June"),
            ("date.month.7", "July"),
            ("date.month.8", "August"),
            ("date.month.9", "September"),
            ("date.month.10", "October"),
            ("date.month.11", "November"),
            ("date.month.12", "December"),
            ("date.weekday.0", "Sunday"),
            ("date.weekday.1", "Monday"),
            ("date.weekday.2", "Tuesday"),
            ("date.weekday.3", "Wednesday"),
            ("date.weekday.4", "Thursday"),
            ("date.weekday.5", "Friday"),
            ("date.weekday.6", "Saturday"),
            ("date.am", "AM"),
            ("date.pm", "PM"),
            (
                "confirm.save_changes_named",
                "Save changes before closing? ({})",
            ),
            ("dialog.style_with_lexer", "Style Configurator ({})"),
            ("panel.function_list_count", "Function List ({})"),
            ("dialog.compare_title", "{}: {} ↔ {}    (+{} -{}, ={})"),
            ("status.plugin_output", "{}: {}"),
            (
                "settings.saved_cloud_restart",
                "Settings saved (cloud path applies after restart)",
            ),
            (
                "settings.applied_not_saved_detail",
                "Settings applied but not saved: {}",
            ),
            ("project.panel_tab", "P{}"),
            ("project.title_indexed", "Project Panel {}"),
        ];
        let mut strings = HashMap::new();
        for (k, v) in pairs {
            strings.insert((*k).to_string(), (*v).to_string());
        }
        Self {
            lang: "en".to_string(),
            strings,
        }
    }

    /// Load a localization JSON file.
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let text = fs::read_to_string(path)?;
        let file: LocalizationFile = serde_json::from_str(&text)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        Ok(Self::from_map(file.lang, file.strings))
    }

    /// Build from an explicit map (overlaying the English defaults).
    pub fn from_map(lang: impl Into<String>, strings: HashMap<String, String>) -> Self {
        let mut base = Self::english();
        let lang = lang.into();
        if !lang.is_empty() {
            base.lang = lang;
        }
        base.strings.extend(strings);
        base
    }

    pub fn lang(&self) -> &str {
        &self.lang
    }

    /// The string for `key`, or the key itself when unknown.
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.strings.get(key).map(String::as_str).unwrap_or(key)
    }

    /// Load a UI language by name: `""` = English, otherwise `lang/<name>.json`.
    pub fn load_named(name: &str) -> Self {
        if name.is_empty() {
            return Self::english();
        }
        let path = lang_dir().join(format!("{name}.json"));
        if let Ok(loc) = Self::load(path) {
            return loc;
        }
        if name == "ja"
            && let Some(loc) = builtin_language("ja")
        {
            return loc;
        }
        Self::english()
    }
}

/// Default UI language for a fresh profile: prefer the language chosen in the
/// Windows installer (`ui-language.txt`), otherwise follow the OS locale.
/// Returns `""` for English (the built-in default) or a language id like `"ja"`.
pub fn default_ui_language() -> String {
    let marker = crate::config::Config::config_dir().join("ui-language.txt");
    if let Ok(text) = fs::read_to_string(&marker) {
        return normalize_installer_language(&text).to_string();
    }
    if os_locale_is_japanese() {
        "ja".to_string()
    } else {
        String::new()
    }
}

/// Map the installer language name written by Inno Setup to our language id.
fn normalize_installer_language(text: &str) -> &'static str {
    match text.trim().to_ascii_lowercase().as_str() {
        "ja" | "japanese" => "ja",
        _ => "",
    }
}

fn locale_is_japanese(locale: &str) -> bool {
    let lower = locale.to_ascii_lowercase();
    lower == "ja"
        || lower.starts_with("ja_")
        || lower.starts_with("ja-")
        || lower.starts_with("ja.")
}

fn os_locale_is_japanese() -> bool {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        // LANGID primary language 0x11 is Japanese.
        let langid = unsafe { GetUserDefaultUILanguage() };
        (langid & 0x03ff) == 0x11
    }
    #[cfg(not(windows))]
    {
        // GNU gettext gives LANGUAGE priority for message translations, then
        // LC_ALL / LC_MESSAGES / LANG. `C` and `POSIX` mean English.
        let value_of = |key: &str| {
            std::env::var_os(key)
                .map(|v| v.to_string_lossy().to_string())
                .filter(|v| !v.is_empty())
        };
        let base = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|key| value_of(key));
        if let Some(value) = &base
            && matches!(value.as_str(), "C" | "POSIX")
        {
            return false;
        }
        if let Some(language) = value_of("LANGUAGE")
            && !matches!(language.as_str(), "C" | "POSIX")
            && language
                .split(':')
                .any(|part| !matches!(part, "C" | "POSIX") && locale_is_japanese(part))
        {
            return true;
        }
        base.is_some_and(|value| locale_is_japanese(&value))
    }
}

/// Built-in translations bundled with the binary (available without any
/// external `lang/*.json` file).
const BUILTIN_LANGUAGES: &[(&str, &str)] =
    &[("ja", include_str!("../../../docs/lang.example.json"))];

fn builtin_language(name: &str) -> Option<Localization> {
    let source = BUILTIN_LANGUAGES
        .iter()
        .find(|(id, _)| *id == name)
        .map(|(_, src)| *src)?;
    let file: LocalizationFile = serde_json::from_str(source).ok()?;
    Some(Localization::from_map(name, file.strings))
}

/// Directory holding extra UI language files (`<config>/lang/*.json`).
pub fn lang_dir() -> std::path::PathBuf {
    crate::config::Config::config_dir().join("lang")
}

/// Available UI languages: English (`""`) first, then each `lang/*.json`
/// (labelled by its file stem).
pub fn available_languages() -> Vec<(String, std::path::PathBuf)> {
    let mut out = vec![(String::new(), std::path::PathBuf::new())];
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(lang_dir()) {
        files = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .map(|x| x.eq_ignore_ascii_case("json"))
                    .unwrap_or(false)
            })
            .collect();
        files.sort();
    }
    let names: Vec<String> = files
        .iter()
        .map(|f| {
            f.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default()
        })
        .collect();
    // Built-in languages stay selectable even when no `lang/*.json` file
    // exists (a user-provided file of the same name overrides the built-in).
    for (id, _) in BUILTIN_LANGUAGES {
        if !names.iter().any(|n| n == id) {
            out.push(((*id).to_string(), std::path::PathBuf::new()));
        }
    }
    for (f, name) in files.into_iter().zip(names) {
        if !name.is_empty() {
            out.push((name, f));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_has_menu_labels() {
        let loc = Localization::english();
        assert_eq!(loc.get("menu.file"), "File");
        assert_eq!(loc.get("button.apply"), "Apply");
    }

    #[test]
    fn installer_and_locale_language_mapping() {
        assert_eq!(normalize_installer_language("ja"), "ja");
        assert_eq!(normalize_installer_language("Japanese\r\n"), "ja");
        assert_eq!(normalize_installer_language("en"), "");
        assert_eq!(normalize_installer_language(""), "");
        assert!(locale_is_japanese("ja_JP.UTF-8"));
        assert!(locale_is_japanese("ja-JP"));
        assert!(!locale_is_japanese("en_US.UTF-8"));
    }

    #[test]
    fn unknown_key_falls_back_to_key() {
        assert_eq!(Localization::english().get("nope.missing"), "nope.missing");
    }

    #[test]
    fn overlay_overrides_some_keys() {
        let mut m = HashMap::new();
        m.insert("menu.file".to_string(), "ファイル".to_string());
        let loc = Localization::from_map("ja", m);
        assert_eq!(loc.get("menu.file"), "ファイル");
        assert_eq!(loc.get("menu.edit"), "Edit"); // untouched
        assert_eq!(loc.lang(), "ja");
    }

    #[test]
    fn ui_keys_are_defined() {
        let loc = Localization::english();
        for key in [
            "menu.new",
            "menu.open",
            "menu.exit",
            "menu.compare",
            "menu.toggle_bookmark",
            "menu.not_implemented",
            "find.label",
            "find.replace_label",
            "find.replace_all",
            "opt.match_case",
            "opt.backward",
            "section.indentation",
            "settings.tab_width",
            "settings.auto_save",
            "settings.max_recent",
            "settings.theme",
            "theme.dark",
            "theme.system",
            "section.logging",
            "settings.log_enabled",
            "settings.log_level",
            "log.off",
            "log.error",
            "log.info",
            "log.debug",
            "settings.spell_check",
            "settings.langs_not_saved",
            "print.title",
            "print.paper",
            "print.font_size",
            "print.margin",
            "print.header",
            "print.line_numbers",
            "print.form_feed",
            "print.print_option",
            "print.header_left",
            "print.footer_right",
            "print.from_page",
            "print.to_page",
            "print.header_font_name",
            "print.header_font_style",
            "print.footer_font_name",
            "print.footer_font_style",
            "print.font_bold",
            "print.font_italic",
            "print.header_font_size",
            "print.footer_font_size",
            "fif.recursive",
            "fif.include_hidden",
            "fif.purge_before_every_search",
            "find.bookmark_line",
            "find.purge_before_search",
            "fif.replace",
            "fif.need_pattern_folder",
            "fif.folder_not_found",
            "fif.searching",
            "fif.matches",
            "fif.replacing",
            "fif.busy",
            "fif.replace_confirm_title",
            "fif.replace_confirm_dir",
            "fif.replace_confirm_filetype",
            "fif.replaced_one",
            "fif.replaced_many",
            "fif.replace_failed",
            "fif.search_failed",
            "fif.replace_failed_files",
            "fif.replace_failed_open_tabs",
            "fif.replace_truncated",
            "fif.project1",
            "fif.need_pattern",
            "fif.no_project_files",
            "fif.replace_confirm_projects",
            "menu.project_panel_1",
            "menu.project_panel_2",
            "menu.project_panel_3",
            "project.loaded",
            "project.load_failed",
            "project.saved",
            "project.save_failed",
            "project.title",
            "project.workspace_menu",
            "project.edit_menu",
            "project.new",
            "project.open",
            "project.save",
            "project.save_as",
            "project.reload",
            "project.add_project",
            "project.add_folder",
            "project.add_files",
            "project.add_dir",
            "project.remove",
            "project.find",
            "project.new_status",
            "project.unsaved_block",
            "project.save_blocked",
            "project.changed_during_add",
            "project.select_target",
            "project.added_project",
            "project.added_folder",
            "project.files_added",
            "project.folder_added",
            "project.removed",
            "project.need_selection",
            "project.save_copy_as",
            "project.new_workspace",
            "project.open_workspace",
            "project.reload_workspace",
            "project.save_workspace",
            "project.save_as_workspace",
            "project.add_new_project",
            "project.find_in_projects",
            "project.rename",
            "project.move_up",
            "project.move_down",
            "project.modify_file_path",
            "project.add_folder_menu",
            "project.add_files_menu",
            "project.add_dir_menu",
            "project.rename_invalid",
            "project.path_empty",
            "project.modify_path_file_only",
            "project.modify_path_title",
            "project.renamed",
            "project.modified_path",
            "project.moved",
            "project.cannot_move",
            "project.drop_invalid",
            "project.select_edit_target",
            "project.copy_saved",
            "project.copy_failed",
            "project.missing_file",
            "project.save_changes",
            "button.yes",
            "button.no",
            "button.ok",
            "fif.replace_confirm_panels",
            "fif.project2",
            "fif.project3",
            "fif.need_pattern",
            "fif.no_project_files",
            "fif.replace_confirm_projects",
            "settings.edge_column",
            "settings.scroll_beyond_last_line",
            "settings.multi_line_tab",
            "settings.show_wrap_marker",
            "section.tabbar",
            "settings.tab_close_button",
            "settings.tab_pin_button",
            "settings.tab_buttons_on_inactive",
            "settings.tab_show_only_pinned",
            "settings.tab_double_click",
            "settings.tab_drag_drop",
            "settings.first_line_tab_name",
            "settings.multi_instance",
            "style.theme",
            "status.theme_updated",
            "column.text",
            "column.number",
            "menu.function_params_hint",
            "menu.function_params_prev",
            "menu.function_params_next",
            "calltip.overload",
            "goto.label",
            "confirm.save_changes",
            "confirm.huge_file_title",
            "confirm.huge_file_message",
            "button.open",
            "status.ln",
            "status.eol_title",
            "status.mixed",
            "tab.new",
            "tab.close",
            "tabmenu.close",
            "tabmenu.copy_doc_id",
            "tabmenu.apply_color_n",
            "status.tab_pinned",
            "panel.function_list",
        ] {
            assert_ne!(loc.get(key), key, "missing localization key: {key}");
        }
    }

    #[test]
    fn builtin_japanese_is_available_without_lang_file() {
        // Test the bundled table directly so parallel tests that temporarily
        // set NPP_CONFIG_DIR cannot affect the result.
        let ja = builtin_language("ja").expect("bundled ja localization");
        assert_eq!(ja.get("menu.file"), "ファイル");
        assert_eq!(ja.get("status.ln"), "行");
        let langs = available_languages();
        assert!(langs.iter().any(|(name, _)| name == "ja"));
    }

    #[test]
    fn english_keys_all_have_bundled_japanese_translations() {
        let en = Localization::english();
        let file: LocalizationFile =
            serde_json::from_str(include_str!("../../../docs/lang.example.json")).unwrap();
        for (key, en_value) in &en.strings {
            let ja_value = file
                .strings
                .get(key)
                .unwrap_or_else(|| panic!("missing bundled ja translation: {key}"));
            assert_eq!(
                en_value.matches("{}").count(),
                ja_value.matches("{}").count(),
                "placeholder count mismatch for {key}"
            );
        }
    }

    #[test]
    fn load_from_json() {
        let dir = std::env::temp_dir().join(format!("npp-loc-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lang.json");
        fs::write(
            &path,
            r#"{"lang":"ja","strings":{"button.apply":"適用","menu.view":"表示"}}"#,
        )
        .unwrap();
        let loc = Localization::load(&path).unwrap();
        assert_eq!(loc.get("button.apply"), "適用");
        assert_eq!(loc.get("menu.view"), "表示");
        assert_eq!(loc.get("menu.file"), "File");
        let _ = fs::remove_dir_all(&dir);
    }
}
