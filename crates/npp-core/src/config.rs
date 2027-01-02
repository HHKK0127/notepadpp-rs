//! Application settings (Notepad++'s `NppParameters` / `config.xml`).
//!
//! The native format is JSON (serde), written to the user config directory.
//! For interoperability we also read and write the subset of Notepad++'s
//! `config.xml` that maps onto these settings:
//!
//! ```text
//! Notepad++ element                       Config field
//! --------------------------------------  ------------------------------------
//! <GUIConfig name="TabSetting" ...>        tab_width, use_spaces, backspace_unindent
//! <GUIConfig name="NewDocDefaultSettings"> default_eol, default_encoding
//! <GUIConfig name="ScintillaPrimaryView">  word_wrap, show_line_numbers
//! <GUIConfig name="DetectEncoding">        detect_encoding
//! <GUIConfig name="MRU">                   remember_last_session
//! <GUIConfig name="DarkMode">              theme
//! ```
//!
//! The editor font lives in `stylers.xml` (`<GlobalStyles>`) in Notepad++, so
//! `font_name` / `font_size` are only persisted in the native JSON for now.
//! Likewise, `style_theme` (the bundled syntax theme name) is stored only in
//! the native JSON; `config.xml` has no equivalent, so XML round-trips reset it
//! to `Default`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use quick_xml::Reader;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};

use crate::encoding::Encoding;
use crate::eol::Eol;

/// Current on-disk config schema version.
///
/// Bump when an existing field changes meaning or is removed so loaders can
/// distinguish old files. Files without `schema_version` are treated as v1
/// (the first JSON schema) and upgraded by [`Config::migrate`].
pub const CONFIG_SCHEMA_VERSION: u32 = 6;

fn default_style_theme() -> String {
    crate::style::DEFAULT_THEME_NAME.to_string()
}

fn default_config_schema_version() -> u32 {
    1
}

fn default_auto_completion_min_chars() -> usize {
    1
}

/// Candidate source for the autocomplete popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AutoCompletionSource {
    /// Language keywords only.
    Function,
    /// Words from the current document only.
    Word,
    /// Both keywords and document words.
    #[default]
    Both,
}

/// Auto-indent behavior (Notepad++ `MaintainIndent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AutoIndentMode {
    /// Insert a newline with no inherited indentation.
    None,
    /// Copy the previous line's indentation.
    Basic,
    /// Copy the indentation and increase it after an opening brace/colon.
    #[default]
    Advanced,
}

impl AutoIndentMode {
    /// Parse JSON/XML text (`none`, `basic`, `advanced`, `0`, `1`, `2`).
    pub fn from_str_loose(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" | "no" | "false" | "0" => Some(Self::None),
            "basic" | "2" => Some(Self::Basic),
            "advanced" | "yes" | "true" | "1" => Some(Self::Advanced),
            _ => None,
        }
    }

    /// Notepad++ `MaintainIndent` numeric value.
    pub fn xml_value(self) -> &'static str {
        match self {
            Self::None => "0",
            Self::Advanced => "1",
            Self::Basic => "2",
        }
    }
}

impl<'de> Deserialize<'de> for AutoIndentMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct ModeVisitor;
        impl serde::de::Visitor<'_> for ModeVisitor {
            type Value = AutoIndentMode;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a boolean, 0..=2, or auto-indent mode name")
            }
            fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Self::Value, E> {
                Ok(if value {
                    AutoIndentMode::Advanced
                } else {
                    AutoIndentMode::None
                })
            }
            fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Self::Value, E> {
                match value {
                    0 => Ok(AutoIndentMode::None),
                    1 => Ok(AutoIndentMode::Advanced),
                    2 => Ok(AutoIndentMode::Basic),
                    _ => Err(E::custom("invalid auto_indent value")),
                }
            }
            fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Self::Value, E> {
                if value >= 0 {
                    self.visit_u64(value as u64)
                } else {
                    Err(E::custom("invalid auto_indent value"))
                }
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                AutoIndentMode::from_str_loose(value)
                    .ok_or_else(|| E::custom("invalid auto_indent mode"))
            }
        }
        deserializer.deserialize_any(ModeVisitor)
    }
}

/// Active-line highlight style (Notepad++ `lineHiliteMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HighlightActiveLineMode {
    /// No active-line decoration.
    None,
    /// Outline the active line with a frame.
    Frame,
    /// Fill the active line background.
    #[default]
    Highlight,
}

impl HighlightActiveLineMode {
    /// Parse JSON/XML text (`none`, `frame`, `highlight`, `0`, `1`, `2`).
    pub fn from_str_loose(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" | "no" | "false" | "0" => Some(Self::None),
            "highlight" | "hilite" | "show" | "yes" | "true" | "1" => Some(Self::Highlight),
            "frame" | "2" => Some(Self::Frame),
            _ => None,
        }
    }

    /// Notepad++ `currentLineIndicator` numeric value.
    pub fn xml_value(self) -> &'static str {
        match self {
            Self::None => "0",
            Self::Highlight => "1",
            Self::Frame => "2",
        }
    }
}

impl<'de> Deserialize<'de> for HighlightActiveLineMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct ModeVisitor;
        impl serde::de::Visitor<'_> for ModeVisitor {
            type Value = HighlightActiveLineMode;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a boolean, 0..=2, or highlight mode name")
            }
            fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Self::Value, E> {
                Ok(if value {
                    HighlightActiveLineMode::Highlight
                } else {
                    HighlightActiveLineMode::None
                })
            }
            fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Self::Value, E> {
                match value {
                    0 => Ok(HighlightActiveLineMode::None),
                    1 => Ok(HighlightActiveLineMode::Highlight),
                    2 => Ok(HighlightActiveLineMode::Frame),
                    _ => Err(E::custom("invalid highlight_active_line value")),
                }
            }
            fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Self::Value, E> {
                if value >= 0 {
                    self.visit_u64(value as u64)
                } else {
                    Err(E::custom("invalid highlight_active_line value"))
                }
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                HighlightActiveLineMode::from_str_loose(value)
                    .ok_or_else(|| E::custom("invalid highlight_active_line mode"))
            }
        }
        deserializer.deserialize_any(ModeVisitor)
    }
}

/// Directory used when opening or saving files (Notepad++ `openSaveDir`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenSaveDirMode {
    /// Start in the current document's directory.
    #[default]
    FollowCurrent,
    /// Start in the last directory used by an open/save dialog.
    RememberLast,
    /// Start in the user-defined `default_dir`.
    UserDefined,
}

impl OpenSaveDirMode {
    /// Parse stored value (`follow_current`, `remember_last`, `user_defined`, `0..=2`).
    pub fn from_str_loose(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "followcurrent" | "follow_current" | "current" | "0" => Some(Self::FollowCurrent),
            "rememberlast" | "remember_last" | "last" | "1" => Some(Self::RememberLast),
            "userdefined" | "user_defined" | "user" | "custom" | "2" => Some(Self::UserDefined),
            _ => None,
        }
    }

    /// Notepad++ `openSaveDir` value.
    pub fn xml_value(self) -> &'static str {
        match self {
            Self::FollowCurrent => "0",
            Self::RememberLast => "1",
            Self::UserDefined => "2",
        }
    }
}

/// Search engine used for "Search on Internet".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchEngineChoice {
    Custom,
    DuckDuckGo,
    #[default]
    Google,
    Bing,
    Yahoo,
    StackOverflow,
}

/// Folding-margin marker style (`ScintillaPrimaryView folderMarkStyle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FolderStyle {
    #[default]
    Box,
    Simple,
    Arrow,
    Circle,
    None,
}

impl FolderStyle {
    /// Parse a `folderMarkStyle` / stored value (`box`, `simple`, ...).
    pub fn from_str_loose(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "box" => Some(Self::Box),
            "simple" => Some(Self::Simple),
            "arrow" => Some(Self::Arrow),
            "circle" => Some(Self::Circle),
            "none" => Some(Self::None),
            _ => None,
        }
    }

    /// Notepad++ `folderMarkStyle` attribute value.
    pub fn xml_value(self) -> &'static str {
        match self {
            Self::Box => "box",
            Self::Simple => "simple",
            Self::Arrow => "arrow",
            Self::Circle => "circle",
            Self::None => "none",
        }
    }
}

/// Effective editor feature switches for a document size.
///
/// Mirrors upstream `Buffer::isLargeFile()` and the `allow*` helpers in
/// `PowerEditor/src/ScintillaComponent/Buffer.cpp`: a file at or above the
/// configured threshold disables expensive editor features unless explicitly
/// allowed. When the restriction is off all fields are `true`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LargeFilePolicy {
    /// Syntax tokenization / styling is disabled for large files.
    pub styling_allowed: bool,
    pub word_wrap_allowed: bool,
    pub auto_completion_allowed: bool,
    pub brace_match_allowed: bool,
    pub smart_highlight_allowed: bool,
    pub clickable_link_allowed: bool,
}

impl LargeFilePolicy {
    /// Policy when the document is not treated as a large file.
    pub const fn unrestricted() -> Self {
        Self {
            styling_allowed: true,
            word_wrap_allowed: true,
            auto_completion_allowed: true,
            brace_match_allowed: true,
            smart_highlight_allowed: true,
            clickable_link_allowed: true,
        }
    }
}

fn default_highlight_frame_width() -> u8 {
    1
}

fn default_recent_custom_length() -> i32 {
    -1
}

fn default_fill_find_threshold() -> usize {
    1024
}

fn default_date_time_format() -> String {
    "yyyy-MM-dd HH:mm:ss".to_string()
}

fn default_delimiter_left() -> String {
    "(".to_string()
}

fn default_delimiter_right() -> String {
    ")".to_string()
}

fn default_large_file_size_mb() -> usize {
    200
}

fn default_uri_schemes() -> String {
    "svn:// cvs:// git:// imap:// irc:// irc6:// ircs:// ldap:// ldaps:// news: telnet:// gopher:// ssh:// sftp:// smb:// skype: snmp:// spotify: steam:// sms: slack:// chrome:// bitcoin:".to_string()
}

/// Per-language indentation override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LanguageIndent {
    /// Tab width (1..=16).
    pub tab_width: usize,
    /// Replace tabs with spaces.
    pub use_spaces: bool,
    /// Explicitly inherit the global TabSetting (upstream `tabSettings="0"`).
    /// Needed for languages whose `langs.model.xml` defines a default
    /// (python/yaml) so a reset to global survives a roundtrip.
    #[serde(default)]
    pub inherit_global: bool,
}

/// Portable mode: `NPP_PORTABLE` env or `<exe dir>/notepadpp-rs.portable` marker
/// keeps config/session/logs next to the executable.
fn portable_config_dir() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    if std::env::var_os("NPP_PORTABLE").is_some()
        || std::env::args_os().any(|arg| arg == "--portable")
        || exe_dir.join("notepadpp-rs.portable").exists()
    {
        return Some(exe_dir.join("config"));
    }
    None
}

fn cached_cloud_choice(base: &Path) -> Option<PathBuf> {
    static CACHE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| {
            let choice = base.join("cloud").join("choice");
            let text = fs::read_to_string(choice).ok()?;
            let path = PathBuf::from(text.trim());
            path.is_dir().then_some(path)
        })
        .clone()
}

fn default_config_dir() -> PathBuf {
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("notepadpp-rs");
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("notepadpp-rs")
}

/// UI colour theme selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    /// Light palette (default, matches classic Notepad++).
    #[default]
    Light,
    /// Dark palette.
    Dark,
    /// Follow the operating system's window appearance.
    System,
}

impl ThemeMode {
    /// Parse a stored/config.xml value (`light`, `dark`, `system`).
    pub fn from_str_loose(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "light" | "no" | "false" | "0" => Some(Self::Light),
            "dark" | "yes" | "true" | "1" => Some(Self::Dark),
            "system" | "auto" => Some(Self::System),
            _ => None,
        }
    }
}

/// User settings. New fields fall back to [`Config::default`] thanks to
/// `#[serde(default)]`, so older config files keep loading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// On-disk schema version (see [`CONFIG_SCHEMA_VERSION`]).
    #[serde(default = "default_config_schema_version")]
    pub schema_version: u32,
    /// `<GUIConfig name="TabSetting" size>`.
    pub tab_width: usize,
    /// `<GUIConfig name="TabSetting" replaceBySpace>`.
    pub use_spaces: bool,
    /// `<GUIConfig name="TabSetting" backspaceUnindent>`.
    pub backspace_unindent: bool,
    /// Per-language indentation overrides keyed by language model name.
    #[serde(default)]
    pub language_indents: std::collections::HashMap<String, LanguageIndent>,
    /// Right-click outside a selection keeps the selection.
    #[serde(default)]
    pub editing_right_click_keeps_selection: bool,
    /// Copy/Cut acts on the current line when there is no selection.
    #[serde(default = "default_true")]
    pub editing_line_cut_copy_without_selection: bool,
    /// Disable drag-and-drop of selected text.
    #[serde(default)]
    pub editing_disable_selected_text_drag_drop: bool,
    /// Enable multi-editing (extra carets).
    #[serde(default = "default_true")]
    pub editing_multi_editing: bool,
    /// Allow column selection to participate in multi-editing.
    #[serde(default = "default_true")]
    pub editing_column_to_multi_editing: bool,
    /// Smooth font rendering.
    #[serde(default)]
    pub editing_smooth_font: bool,
    /// Virtual space beyond line end.
    #[serde(default)]
    pub editing_virtual_space: bool,
    /// Auto-indent new lines.
    #[serde(default)]
    pub auto_indent: AutoIndentMode,
    /// `<GUIConfig name="NewDocDefaultSettings" format>`.
    pub default_eol: Eol,
    /// `<GUIConfig name="NewDocDefaultSettings" encoding>`.
    pub default_encoding: Encoding,
    /// `<GUIConfig name="NewDocDefaultSettings" lang>` (model name).
    pub default_language: String,
    /// `<GUIConfig name="ScintillaPrimaryView" Wrap>`.
    pub word_wrap: bool,
    /// `<GUIConfig name="ScintillaPrimaryView" lineNumberMargin>`.
    pub show_line_numbers: bool,
    /// Show the border/edge vertical line.
    #[serde(default = "default_true")]
    pub show_border_edge: bool,
    /// Show the bookmark margin strip.
    #[serde(default = "default_true")]
    pub show_bookmark_margin: bool,
    /// Show change-history margin markers.
    #[serde(default = "default_true")]
    pub show_change_history_margin: bool,
    /// Show change-history line indicators.
    #[serde(default)]
    pub show_change_history_indicator: bool,
    /// Expand line-number margin width with the largest line number.
    #[serde(default = "default_true")]
    pub line_number_dynamic_width: bool,
    /// Mark-all case sensitivity.
    #[serde(default)]
    pub mark_all_case_sensitive: bool,
    /// Mark-all whole-word-only matching.
    #[serde(default = "default_true")]
    pub mark_all_word_only: bool,
    /// Enable smart highlighting of the selected word.
    #[serde(default = "default_true")]
    pub smart_highlighting: bool,
    /// Smart highlighting case sensitivity.
    #[serde(default)]
    pub smart_highlight_case_sensitive: bool,
    /// Smart highlighting whole-word-only matching.
    #[serde(default = "default_true")]
    pub smart_highlight_word_only: bool,
    /// Take smart-highlight options from the Find dialog.
    #[serde(default)]
    pub smart_highlight_use_find_settings: bool,
    /// Highlight matching XML/HTML tags around the caret.
    #[serde(default = "default_true")]
    pub tag_match_highlight: bool,
    /// Highlight attribute names in matched tags.
    #[serde(default = "default_true")]
    pub tag_attr_highlight: bool,
    /// Highlight tags inside comments / PHP / ASP zones.
    #[serde(default)]
    pub highlight_non_html_zone: bool,
    /// Folding margin marker style.
    #[serde(default)]
    pub folder_style: FolderStyle,
    /// Highlight the caret's line.
    #[serde(default)]
    pub highlight_active_line: HighlightActiveLineMode,
    /// Frame thickness in pixels for [`HighlightActiveLineMode::Frame`].
    #[serde(default = "default_highlight_frame_width")]
    pub highlight_active_line_frame_width: u8,
    /// Show the keyword autocomplete popup while typing.
    #[serde(default = "default_true")]
    pub auto_completion: bool,
    /// Minimum word length before showing autocomplete candidates (1..=9).
    #[serde(default = "default_auto_completion_min_chars")]
    pub auto_completion_min_chars: usize,
    /// Confirm the highlighted autocomplete candidate with Enter.
    #[serde(default = "default_true")]
    pub auto_completion_enter_confirm: bool,
    /// Candidate source for autocomplete.
    #[serde(default)]
    pub auto_completion_source: AutoCompletionSource,
    /// Do not pop up autocomplete for purely numeric prefixes.
    #[serde(default = "default_true")]
    pub auto_completion_ignore_numbers: bool,
    /// Confirm the highlighted candidate with Tab.
    #[serde(default = "default_true")]
    pub auto_completion_tab_confirm: bool,
    /// Brief autocomplete entries.
    #[serde(default)]
    pub auto_completion_brief: bool,
    /// Append function parameter hints when available.
    #[serde(default = "default_true")]
    pub auto_completion_func_params: bool,
    /// Directory mode for open/save dialogs.
    #[serde(default)]
    pub open_save_dir: OpenSaveDirMode,
    /// Initial directory for [`OpenSaveDirMode::UserDefined`].
    #[serde(default)]
    pub default_dir: String,
    /// Last directory used by open/save dialogs for [`OpenSaveDirMode::RememberLast`].
    #[serde(default)]
    pub last_used_dir: String,
    /// Editor font (native JSON only; maps to `stylers.xml` in Notepad++).
    pub font_name: String,
    pub font_size: f32,
    /// `<GUIConfig name="DetectEncoding">`.
    pub detect_encoding: bool,
    /// Fill Find with the selected text when opening Find.
    #[serde(default = "default_true")]
    pub fill_find_with_selected: bool,
    /// Select word under caret when nothing is selected.
    #[serde(default = "default_true")]
    pub fill_find_select_caret: bool,
    /// Maximum selection length auto-filled into Find.
    #[serde(default = "default_fill_find_threshold")]
    pub fill_find_threshold: usize,
    /// Use a monospaced font in the Find dialog.
    #[serde(default)]
    pub find_monospaced_font: bool,
    /// Keep the Find dialog open after searching.
    #[serde(default)]
    pub find_dialog_always_visible: bool,
    /// Show only one search-results entry per found line.
    #[serde(default = "default_true")]
    pub find_show_once_per_found_line: bool,
    /// `FindHistory bookmarkLine`: Mark All bookmarks every matching line.
    #[serde(default)]
    pub mark_bookmark_line: bool,
    /// `FindHistory purge`: clear persistent marks (and bookmarks when
    /// `mark_bookmark_line` is set) before each Mark All search.
    #[serde(default)]
    pub mark_purge_before_search: bool,
    /// Prefer on-disk content over open buffers in Find in Files.
    #[serde(default)]
    pub fif_prefer_disk: bool,
    /// Fill Find in Files directory from the active document.
    #[serde(default)]
    pub fill_find_dir_from_active_doc: bool,
    /// Find in Files: search sub-folders recursively.
    #[serde(default = "default_true")]
    pub fif_recursive: bool,
    /// Find in Files: include hidden files and folders.
    #[serde(default)]
    pub fif_include_hidden: bool,
    /// `FinderConfig purgeBeforeEverySearch`: clear the Find in Files results
    /// before each search instead of appending to them.
    #[serde(default)]
    pub fif_purge_before_every_search: bool,
    /// Compact language menu.
    #[serde(default = "default_true")]
    pub language_menu_compact: bool,
    /// Languages hidden from the Language menu.
    #[serde(default)]
    pub excluded_languages: Vec<String>,
    /// Treat backslash as escape character for SQL.
    #[serde(default = "default_true")]
    pub backslash_escape_sql: bool,
    /// Parse MATLAB files with Lexilla's Octave rules (off = MATLAB).
    #[serde(default)]
    pub matlab_octave_mode: bool,

    /// Allow Visual Basic strings to continue over line ends
    /// (`lexer.vb.strings.multiline`, upstream default off).
    #[serde(default)]
    pub vb_multiline_strings: bool,
    /// Pascal: context-sensitive highlighting of `property` declarations and
    /// `exports` clauses (`lexer.pascal.smart.highlighting`, upstream default
    /// on).
    #[serde(default = "default_true")]
    pub pascal_smart_highlighting: bool,
    /// Haskell: allow a trailing `#` on identifiers and literals
    /// (`lexer.haskell.allow.hash`, GHC `MagicHash`, upstream default on).
    #[serde(default = "default_true")]
    pub haskell_allow_hash: bool,
    /// Haskell: highlight Template Haskell name quotations and promoted
    /// constructors (`lexer.haskell.allow.quotes`, upstream default on).
    #[serde(default = "default_true")]
    pub haskell_allow_quotes: bool,
    /// Haskell: allow `?` to start an implicit-parameter identifier
    /// (`lexer.haskell.allow.questionmark`, upstream default off).
    #[serde(default)]
    pub haskell_allow_questionmark: bool,
    /// Haskell: highlight the `safe` keyword inside imports
    /// (`lexer.haskell.import.safe`, upstream default on).
    #[serde(default = "default_true")]
    pub haskell_highlight_safe: bool,
    /// Haskell: highlight C-preprocessor lines (`lexer.haskell.cpp`, upstream
    /// default on).
    #[serde(default = "default_true")]
    pub haskell_cpp: bool,
    /// Verilog: track `` `ifdef `` / `` `else `` / `` `endif `` conditional
    /// compilation (`lexer.verilog.track.preprocessor`). Defaults to true to
    /// preserve the port's previous always-on tracking.
    #[serde(default = "default_true")]
    pub verilog_track_preprocessor: bool,
    /// Verilog: update macro definitions on `` `define `` / `` `undef `` /
    /// `` `undefineall `` (`lexer.verilog.update.preprocessor`). Defaults to
    /// true to preserve the port's previous always-on tracking.
    #[serde(default = "default_true")]
    pub verilog_update_preprocessor: bool,
    /// Verilog: style `input` / `output` / `inout` ports separately
    /// (`lexer.verilog.portstyling`).
    #[serde(default)]
    pub verilog_port_styling: bool,
    /// Verilog: style all-uppercase identifiers as documentation keywords
    /// (`lexer.verilog.allupperkeywords`).
    #[serde(default)]
    pub verilog_allupper_keywords: bool,
    /// Periodically back up unsaved documents for crash recovery.
    pub auto_save: bool,
    /// Keep a `<file>.bak` copy of the previous file contents on save.
    #[serde(default)]
    pub backup_on_save: bool,
    /// Use verbose (numbered) backups instead of overwriting a single .bak.
    #[serde(default)]
    pub backup_verbose: bool,
    /// Use a custom directory for backups.
    #[serde(default)]
    pub backup_use_custom_dir: bool,
    /// Custom backup directory (empty = default).
    #[serde(default)]
    pub backup_dir: String,
    /// Auto-save interval in seconds.
    pub auto_save_interval_secs: u64,
    /// `<GUIConfig name="MRU">`.
    pub remember_last_session: bool,
    /// Recently opened files, most recent first.
    pub recent_files: Vec<PathBuf>,
    pub max_recent_files: usize,
    /// Put Recent Files in a submenu.
    #[serde(default)]
    pub recent_files_in_submenu: bool,
    /// Skip recent files that no longer exist on disk.
    #[serde(default)]
    pub check_history_files: bool,
    /// Recent-file menu display length: `< 0` full path, `0` file name only, `> 0` limit.
    #[serde(default = "default_recent_custom_length")]
    pub recent_file_custom_length: i32,
    /// Selected UI language file name (`lang/<name>.json`; empty = English).
    #[serde(default)]
    pub lang: String,
    /// Application log verbosity (`off`, `error`, `info`, `debug`).
    #[serde(default)]
    pub log_level: crate::logging::LogLevel,
    /// Recent find patterns, most recent first.
    #[serde(default)]
    pub find_history: Vec<String>,
    /// Recent replacement strings, most recent first.
    #[serde(default)]
    pub replace_history: Vec<String>,
    /// Key-binding overrides: command id → keystroke string (e.g. `"save"` →
    /// `"ctrl-shift-s"`). Empty = built-in defaults.
    #[serde(default)]
    pub keybindings: std::collections::HashMap<String, String>,
    /// UI colour theme (light / dark / follow system).
    #[serde(default)]
    pub theme: ThemeMode,
    /// Syntax style theme (`Default` or one of the bundled upstream themes).
    #[serde(default = "default_style_theme")]
    pub style_theme: String,
    /// Whether the Markdown split-pane preview is shown.
    #[serde(default)]
    pub show_markdown_preview: bool,
    /// Underline misspelled words in the editor.
    #[serde(default)]
    pub spell_check: bool,
    /// Insert Date/Time custom format.
    #[serde(default = "default_date_time_format")]
    pub date_time_format: String,
    /// Reverse default date/time order.
    #[serde(default)]
    pub date_time_reverse_order: bool,
    /// Use the default word-character list for delimiter selection.
    #[serde(default = "default_true")]
    pub delimiter_word_chars_default: bool,
    /// Extra word characters for delimiter selection.
    #[serde(default)]
    pub delimiter_word_chars_added: String,
    /// Opening delimiter for Ctrl+double-click selection.
    #[serde(default = "default_delimiter_left")]
    pub delimiter_leftmost: String,
    /// Closing delimiter for Ctrl+double-click selection.
    #[serde(default = "default_delimiter_right")]
    pub delimiter_rightmost: String,
    /// Allow delimiter selection across the entire document.
    #[serde(default)]
    pub delimiter_on_entire_document: bool,
    /// Enable Large File Restriction.
    #[serde(default = "default_true")]
    pub large_file_restriction: bool,
    /// Large file styling size limit in MB (1..=4096).
    #[serde(default = "default_large_file_size_mb")]
    pub large_file_size_mb: usize,
    /// Disable word wrap for large files.
    #[serde(default = "default_true")]
    pub large_file_deactivate_word_wrap: bool,
    /// Allow autocomplete for large files.
    #[serde(default)]
    pub large_file_allow_autocompletion: bool,
    /// Allow brace matching for large files.
    #[serde(default)]
    pub large_file_allow_brace_match: bool,
    /// Allow smart highlighting for large files.
    #[serde(default)]
    pub large_file_allow_smart_highlight: bool,
    /// Allow clickable links for large files.
    #[serde(default)]
    pub large_file_allow_clickable_link: bool,
    /// Suppress the 2 GB file warning.
    #[serde(default)]
    pub large_file_suppress_2gb_warning: bool,
    /// Enable clickable links.
    #[serde(default)]
    pub clickable_link_enabled: bool,
    /// Draw clickable links without underline.
    #[serde(default)]
    pub clickable_link_no_underline: bool,
    /// Draw clickable links in full-box mode.
    #[serde(default)]
    pub clickable_link_fullbox: bool,
    /// Customized URI schemes treated as links.
    #[serde(default = "default_uri_schemes")]
    pub uri_customized_schemes: String,
    /// Cloud settings directory path.
    #[serde(default)]
    pub cloud_path: String,
    /// Search engine used by "Search on Internet".
    #[serde(default)]
    pub search_engine: SearchEngineChoice,
    /// Custom search-engine URL template.
    #[serde(default)]
    pub search_engine_custom: String,
    /// Show spaces and tabs as visible symbols.
    #[serde(default)]
    pub show_whitespace: bool,
    /// Show end-of-line markers (¶).
    #[serde(default)]
    pub show_eol: bool,
    /// Auto-close brackets and quotes while typing.
    #[serde(default)]
    pub auto_close_brackets: bool,
    /// Auto-close parentheses when the master switch is on.
    #[serde(default)]
    pub auto_close_parentheses: bool,
    /// Auto-close square brackets when the master switch is on.
    #[serde(default)]
    pub auto_close_square_brackets: bool,
    /// Auto-close braces when the master switch is on.
    #[serde(default)]
    pub auto_close_braces: bool,
    /// Column where a right-edge indicator is drawn (0 = disabled).
    #[serde(default)]
    pub edge_column: usize,
    /// Whether the user can scroll the view past the last line.
    #[serde(default = "default_true")]
    pub scroll_beyond_last_line: bool,
    /// Whether the tab bar wraps to multiple lines (single-line scrolls).
    #[serde(default)]
    pub multi_line_tab: bool,
    /// Show the close (×) button on tabs.
    #[serde(default = "default_true")]
    pub tab_close_button: bool,
    /// Show the pin button on tabs.
    #[serde(default = "default_true")]
    pub tab_pin_button: bool,
    /// Show tab close/pin buttons on inactive tabs too.
    #[serde(default)]
    pub tab_buttons_on_inactive_tabs: bool,
    /// Only show the pin button on already pinned tabs.
    #[serde(default)]
    pub tab_show_only_pinned_button: bool,
    /// Double-clicking a tab closes it.
    #[serde(default)]
    pub tab_double_click2_close: bool,
    /// Allow drag-and-drop reordering of tabs.
    #[serde(default = "default_true")]
    pub tab_drag_and_drop: bool,
    /// Draw the active top bar on the selected tab.
    #[serde(default = "default_true")]
    pub tab_draw_top_bar: bool,
    /// Use the reduced tab bar height.
    #[serde(default = "default_true")]
    pub tab_reduce: bool,
    /// Use the first line of an untitled document as its tab name.
    #[serde(default)]
    pub use_first_line_as_tab_name: bool,
    /// Quit without save prompts and restore unsaved tabs on next launch.
    #[serde(default = "default_true")]
    pub hot_exit: bool,
    /// Show the menu bar.
    #[serde(default = "default_true")]
    pub show_menu_bar: bool,
    /// Show the status bar.
    #[serde(default = "default_true")]
    pub show_status_bar: bool,
    /// Lay out the tab bar vertically.
    #[serde(default)]
    pub tab_vertical: bool,
    /// Hide the tab bar.
    #[serde(default)]
    pub tab_hide: bool,
    /// Quit when the last tab is closed instead of opening a new tab.
    #[serde(default)]
    pub tab_quit_on_empty: bool,
    /// Truncate tab labels to this many characters (0 = full label).
    #[serde(default)]
    pub tab_compact_label_len: usize,
    /// Whether wrapped lines show a continuation marker in the gutter.
    #[serde(default)]
    pub show_wrap_marker: bool,
    /// Allow multiple instances (no IPC socket). Off by default (single
    /// instance: files open in the running window).
    #[serde(default)]
    pub multi_instance: bool,
    /// Recently opened workspace files, most recent first.
    #[serde(default)]
    pub recent_workspaces: Vec<String>,
    /// Project Panel workspace file path per panel (0..=2), from
    /// config.xml `<ProjectPanels>`.
    #[serde(default)]
    pub project_panel_workspaces: [String; 3],
    /// Find in Projects: selected Project Panel(s) (fifProjectPanel1..3).
    #[serde(default)]
    pub fif_project_panels: [bool; 3],
    /// Print dialog / Preferences Print page settings.
    pub print_settings: crate::pdf::PrintSettings,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            tab_width: 4,
            use_spaces: false,
            backspace_unindent: false,
            language_indents: std::collections::HashMap::new(),
            editing_right_click_keeps_selection: false,
            editing_line_cut_copy_without_selection: true,
            editing_disable_selected_text_drag_drop: false,
            editing_multi_editing: true,
            editing_column_to_multi_editing: true,
            editing_smooth_font: false,
            editing_virtual_space: false,
            auto_indent: AutoIndentMode::Advanced,
            default_eol: Eol::default_for_platform(),
            default_encoding: Encoding::Utf8,
            default_language: "normal".to_string(),
            word_wrap: false,
            show_line_numbers: true,
            show_border_edge: true,
            show_bookmark_margin: true,
            show_change_history_margin: true,
            show_change_history_indicator: false,
            line_number_dynamic_width: true,
            mark_all_case_sensitive: false,
            mark_all_word_only: true,
            smart_highlighting: true,
            smart_highlight_case_sensitive: false,
            smart_highlight_word_only: true,
            smart_highlight_use_find_settings: false,
            tag_match_highlight: true,
            tag_attr_highlight: true,
            highlight_non_html_zone: false,
            folder_style: FolderStyle::Box,
            highlight_active_line: HighlightActiveLineMode::Highlight,
            highlight_active_line_frame_width: 1,
            auto_completion: true,
            auto_completion_min_chars: 1,
            auto_completion_enter_confirm: true,
            auto_completion_source: AutoCompletionSource::Both,
            auto_completion_ignore_numbers: true,
            auto_completion_tab_confirm: true,
            auto_completion_brief: false,
            auto_completion_func_params: true,
            open_save_dir: OpenSaveDirMode::FollowCurrent,
            default_dir: String::new(),
            last_used_dir: String::new(),
            font_name: "monospace".to_string(),
            font_size: 14.0,
            detect_encoding: true,
            fill_find_with_selected: true,
            fill_find_select_caret: true,
            fill_find_threshold: 1024,
            find_monospaced_font: false,
            find_dialog_always_visible: false,
            find_show_once_per_found_line: true,
            mark_bookmark_line: false,
            mark_purge_before_search: false,
            fif_prefer_disk: false,
            fill_find_dir_from_active_doc: false,
            fif_recursive: true,
            fif_include_hidden: false,
            fif_purge_before_every_search: false,
            language_menu_compact: true,
            excluded_languages: Vec::new(),
            backslash_escape_sql: true,
            matlab_octave_mode: false,
            vb_multiline_strings: false,
            pascal_smart_highlighting: true,
            haskell_allow_hash: true,
            haskell_allow_quotes: true,
            haskell_allow_questionmark: false,
            haskell_highlight_safe: true,
            haskell_cpp: true,
            verilog_track_preprocessor: true,
            verilog_update_preprocessor: true,
            verilog_port_styling: false,
            verilog_allupper_keywords: false,
            auto_save: true,
            backup_on_save: false,
            backup_verbose: false,
            backup_use_custom_dir: false,
            backup_dir: String::new(),
            auto_save_interval_secs: 7,
            remember_last_session: true,
            recent_files: Vec::new(),
            max_recent_files: 10,
            recent_files_in_submenu: false,
            check_history_files: false,
            recent_file_custom_length: -1,
            lang: String::new(),
            log_level: crate::logging::LogLevel::Info,
            find_history: Vec::new(),
            replace_history: Vec::new(),
            keybindings: std::collections::HashMap::new(),
            theme: ThemeMode::Light,
            style_theme: default_style_theme(),
            spell_check: false,
            date_time_format: "yyyy-MM-dd HH:mm:ss".to_string(),
            date_time_reverse_order: false,
            delimiter_word_chars_default: true,
            delimiter_word_chars_added: String::new(),
            delimiter_leftmost: "(".to_string(),
            delimiter_rightmost: ")".to_string(),
            delimiter_on_entire_document: false,
            large_file_restriction: true,
            large_file_size_mb: 200,
            large_file_deactivate_word_wrap: true,
            large_file_allow_autocompletion: false,
            large_file_allow_brace_match: false,
            large_file_allow_smart_highlight: false,
            large_file_allow_clickable_link: false,
            large_file_suppress_2gb_warning: false,
            clickable_link_enabled: false,
            clickable_link_no_underline: false,
            clickable_link_fullbox: false,
            uri_customized_schemes: default_uri_schemes(),
            cloud_path: String::new(),
            search_engine: SearchEngineChoice::Google,
            search_engine_custom: String::new(),
            show_whitespace: false,
            show_eol: false,
            auto_close_brackets: false,
            auto_close_parentheses: false,
            auto_close_square_brackets: false,
            auto_close_braces: false,
            edge_column: 0,
            scroll_beyond_last_line: true,
            multi_line_tab: false,
            tab_close_button: true,
            tab_pin_button: true,
            tab_buttons_on_inactive_tabs: false,
            tab_show_only_pinned_button: false,
            tab_double_click2_close: false,
            tab_drag_and_drop: true,
            tab_draw_top_bar: true,
            tab_reduce: true,
            use_first_line_as_tab_name: false,
            hot_exit: true,
            show_menu_bar: true,
            show_status_bar: true,
            tab_vertical: false,
            tab_hide: false,
            tab_quit_on_empty: false,
            tab_compact_label_len: 0,
            show_wrap_marker: false,
            show_markdown_preview: false,
            multi_instance: false,
            recent_workspaces: Vec::new(),
            project_panel_workspaces: [String::new(), String::new(), String::new()],
            fif_project_panels: [false; 3],
            print_settings: crate::pdf::PrintSettings::default(),
        }
    }
}

impl Config {
    /// Directory holding the config file.
    ///
    /// Resolution order:
    /// - `NPP_CONFIG_DIR` (explicit override, used by tests)
    /// - Windows: `%APPDATA%/notepadpp-rs`
    /// - Unix: `$XDG_CONFIG_HOME/notepadpp-rs` or `~/.config/notepadpp-rs`
    pub fn config_dir() -> PathBuf {
        // NPP_CONFIG_DIR overrides everything (used by tests).
        if let Some(dir) = std::env::var_os("NPP_CONFIG_DIR") {
            return PathBuf::from(dir);
        }
        if let Some(dir) = portable_config_dir() {
            return dir;
        }
        let base = default_config_dir();
        if let Some(path) = cached_cloud_choice(&base) {
            return path;
        }
        base
    }

    /// Store or clear the cloud settings directory choice.
    pub fn set_cloud_choice(path: &str) -> io::Result<()> {
        let base = if let Some(dir) = std::env::var_os("NPP_CONFIG_DIR") {
            PathBuf::from(dir)
        } else if let Some(dir) = portable_config_dir() {
            dir
        } else {
            default_config_dir()
        };
        let choice = base.join("cloud").join("choice");
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return match fs::remove_file(&choice) {
                Ok(()) => Ok(()),
                Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(err) => Err(err),
            };
        }
        let candidate = Path::new(trimmed);
        if !candidate.is_absolute() || !candidate.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cloud path must be an existing absolute directory",
            ));
        }
        if let Some(parent) = choice.parent() {
            fs::create_dir_all(parent)?;
        }
        crate::atomic::atomic_write_private_str(&choice, trimmed)
    }

    /// Default config file path (`<config_dir>/config.json`).
    pub fn default_path() -> PathBuf {
        Self::config_dir().join("config.json")
    }

    /// Path of the Notepad++-compatible user language definitions
    /// (`<config_dir>/langs.xml`; per-language indentation lives here
    /// upstream, see `NppParameters::insertTabInfo`).
    pub fn langs_xml_path() -> PathBuf {
        Self::config_dir().join("langs.xml")
    }

    /// Import per-language indentation from a Notepad++ `langs.xml`,
    /// replacing `language_indents`.
    ///
    /// Returns the number of stored overrides (differences from the embedded
    /// `langs.model.xml` defaults, plus explicit inherit-global markers).
    pub fn import_langs_xml(&mut self, xml: &str) -> usize {
        let indents = crate::language::parse_langs_xml_tab_settings(xml);
        let count = indents.len();
        self.language_indents = indents;
        count
    }

    /// Merge per-language overrides from `langs.xml` without replacing values
    /// already present in `config.json` (config overrides win). Returns the
    /// number of newly added entries.
    pub fn merge_langs_xml(&mut self, xml: &str) -> usize {
        let imported = crate::language::parse_langs_xml_tab_settings(xml);
        let mut added = 0usize;
        for (language, indent) in imported {
            if let std::collections::hash_map::Entry::Vacant(entry) =
                self.language_indents.entry(language)
            {
                entry.insert(indent);
                added += 1;
            }
        }
        added
    }

    /// Export per-language indentation into a `langs.xml`, preserving all
    /// other elements/attributes of `base_xml`. Returns an error if `base_xml`
    /// is malformed instead of producing a truncated document.
    pub fn export_langs_xml(&self, base_xml: &str) -> Result<String, String> {
        crate::language::rewrite_langs_xml_tab_settings(base_xml, &self.language_indents)
    }

    /// Write `<config>/langs.xml` using the existing file (or the embedded
    /// `langs.model.xml` when missing) as the base document.
    pub fn save_langs_xml(&self) -> io::Result<()> {
        self.save_langs_xml_to(&Self::langs_xml_path())
    }

    /// Write the `langs.xml` document to `path` (see [`Self::save_langs_xml`]).
    pub fn save_langs_xml_to(&self, path: &Path) -> io::Result<()> {
        let (base, was_utf8) = match read_xml_text(path) {
            Ok((text, was_utf8)) => (text, was_utf8),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                (crate::language::embedded_langs_xml().to_string(), true)
            }
            Err(err) => return Err(err),
        };
        let mut xml = self
            .export_langs_xml(&base)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        if !was_utf8 {
            xml = force_utf8_xml_declaration(&xml);
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        crate::atomic::atomic_write_private_str(path, &xml)
    }

    /// Load the config from the default path, falling back to defaults.
    pub fn load() -> Self {
        let path = Self::default_path();
        let mut config = match Self::load_and_persist_from(&path) {
            Ok(cfg) => cfg,
            Err(e) => {
                // First run: no config file yet — pick the UI language from the
                // installer's choice or the OS locale so the app matches the
                // language the user selected during setup.
                if e.kind() == io::ErrorKind::NotFound {
                    Self {
                        lang: crate::localization::default_ui_language(),
                        ..Self::default()
                    }
                } else {
                    crate::logging::error(
                        "config",
                        format!("failed to load {}: {e}", crate::logging::redact_path(&path)),
                    );
                    eprintln!("[npp-core] Failed to load config from {path:?}: {e}");
                    // Back up the broken file so the user's edits are not
                    // silently overwritten by defaults on the next save.
                    if path.exists() {
                        let bak = path.with_extension("json.bak");
                        // Read the old bytes and write them privately so the
                        // backup has 0o600, not the old file's (possibly 0644)
                        // permissions.
                        if let Ok(data) = fs::read(&path) {
                            let _ = crate::atomic::atomic_write_private(&bak, &data);
                        }
                        crate::logging::error(
                            "config",
                            format!(
                                "backed up broken config to {}",
                                crate::logging::redact_path(&bak)
                            ),
                        );
                        eprintln!("[npp-core] Backed up broken config to {bak:?}");
                    }
                    Self::default()
                }
            }
        };
        if let Ok((xml, _)) = read_xml_text(&Self::langs_xml_path()) {
            config.merge_langs_xml(&xml);
        }
        config
    }

    /// Load a config file. Returns an error if it cannot be read or parsed.
    pub fn load_from(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::load_from_with_migration(path.as_ref()).map(|(cfg, _)| cfg)
    }

    fn load_from_with_migration(path: &Path) -> io::Result<(Self, bool)> {
        let text = fs::read_to_string(path)?;
        let cfg: Self = serde_json::from_str(&text)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        if cfg.schema_version > CONFIG_SCHEMA_VERSION {
            // A future version wrote this file; leave it untouched instead of
            // downgrading or overwriting unknown settings.
            return Ok((cfg, false));
        }
        let migrated = cfg.schema_version < CONFIG_SCHEMA_VERSION;
        Ok((cfg.migrate(), migrated))
    }

    fn load_and_persist_from(path: &Path) -> io::Result<Self> {
        let (cfg, migrated) = Self::load_from_with_migration(path)?;
        if migrated && let Err(err) = cfg.save_to(path) {
            crate::logging::error(
                "config",
                format!("failed to persist migrated config: {err}"),
            );
        }
        Ok(cfg)
    }

    /// Upgrade a config loaded from an older schema.
    fn migrate(mut self) -> Self {
        if self.schema_version < 2 {
            // v1 shipped with the 80-column edge guide enabled by default; it
            // looked like a stray vertical line in empty documents. Treat the
            // old default as disabled while keeping any other custom column.
            if self.edge_column == 80 {
                self.edge_column = 0;
            }
        }
        if self.schema_version < 3 {
            // v0.1.x used defaults that differed from upstream Notepad++.
            // Convert the old defaults to the upstream-compatible values.
            if self.backspace_unindent {
                self.backspace_unindent = false;
            }
            if !self.scroll_beyond_last_line {
                self.scroll_beyond_last_line = true;
            }
            if self.auto_close_brackets {
                self.auto_close_brackets = false;
            }
            if self.show_wrap_marker {
                self.show_wrap_marker = false;
            }
            if self.auto_save_interval_secs == 30 {
                self.auto_save_interval_secs = 7;
            }
        }
        if self.schema_version < 4 {
            // The old single `default_dir` always acted as the dialog
            // directory when non-empty; preserve that as UserDefined mode.
            if self.open_save_dir == OpenSaveDirMode::FollowCurrent
                && !self.default_dir.trim().is_empty()
            {
                self.open_save_dir = OpenSaveDirMode::UserDefined;
            }
        }
        if self.schema_version < 5 {
            // The old config default enabled Markdown preview, but it was not
            // applied to editor views until v0.1.5 (where it showed a blank
            // split preview on every plain-text document). Reset that old
            // default while keeping the feature opt-in via View/Alt+P.
            self.show_markdown_preview = false;
        }
        if self.schema_version < 6 {
            // Upstream Notepad++ enables session snapshot mode
            // (RememberLastSession + periodic backups) by default. The old
            // port default prompted on quit, so migrate old configs to the
            // upstream-compatible Hot Exit default.
            //
            // This intentionally resets the stored value even when a pre-v6
            // config explicitly saved `hot_exit: false`, treating it as the
            // old default rather than an opt-out (the same old-default reset
            // policy as v1..v5). Configs saved at v6 keep an explicit false.
            self.hot_exit = true;
        }
        self.tab_width = self.tab_width.clamp(1, 16);
        self.print_settings = self.print_settings.clone().sanitized();
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self
    }

    /// Save the config to the default path.
    pub fn save(&self) -> io::Result<()> {
        self.save_to(Self::default_path())
    }

    /// Save the config to `path`, creating parent directories.
    pub fn save_to(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        crate::atomic::atomic_write_private_str(path, &text)?;
        Ok(())
    }

    /// Record a find pattern (deduplicated, most recent first, capped).
    pub fn push_find_history(&mut self, pattern: &str) {
        push_history(&mut self.find_history, pattern);
    }

    /// Record a replacement string (deduplicated, most recent first, capped).
    pub fn push_replace_history(&mut self, text: &str) {
        push_history(&mut self.replace_history, text);
    }

    /// Record `path` at the front of the recent list (deduplicated, capped).
    pub fn push_recent(&mut self, path: impl AsRef<Path>) {
        let path = path.as_ref().to_path_buf();
        self.recent_files.retain(|p| p != &path);
        self.recent_files.insert(0, path);
        if self.max_recent_files == 0 {
            self.recent_files.clear();
            return;
        }
        self.recent_files.truncate(self.max_recent_files.min(30));
    }

    /// Add a workspace path to the recent workspaces list.
    pub fn push_recent_workspace(&mut self, path: &str) {
        self.recent_workspaces.retain(|p| p != path);
        self.recent_workspaces.insert(0, path.to_string());
        if self.max_recent_files == 0 {
            self.recent_workspaces.clear();
            return;
        }
        self.recent_workspaces
            .truncate(self.max_recent_files.min(30));
    }

    /// Directory to start an open/save dialog in for `current_path`.
    pub fn dialog_start_dir(&self, current_path: Option<&Path>) -> Option<PathBuf> {
        let non_empty = |text: &str| {
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
        };
        match self.open_save_dir {
            OpenSaveDirMode::FollowCurrent => current_path
                .and_then(Path::parent)
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(Path::to_path_buf),
            OpenSaveDirMode::RememberLast => non_empty(&self.last_used_dir),
            OpenSaveDirMode::UserDefined => non_empty(&self.default_dir),
        }
    }

    /// Remember the directory containing `path` for the last-used mode.
    pub fn remember_dialog_dir(&mut self, path: &Path) {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            self.last_used_dir = parent.to_string_lossy().into_owned();
        }
    }

    /// Whether opening a file of `size_bytes` needs the 2 GB warning.
    ///
    /// Mirrors `FileManager::loadFileData` (`Buffer.cpp:2143`): a file whose
    /// requested buffer (`size + min(1 MiB, size/6)`) exceeds `INT_MAX` warns
    /// unless `large_file_suppress_2gb_warning` is set.
    pub fn needs_huge_file_warning(&self, size_bytes: u64) -> bool {
        if self.large_file_suppress_2gb_warning {
            return false;
        }
        let requested = size_bytes.saturating_add((size_bytes / 6).min(1 << 20));
        requested > i32::MAX as u64
    }

    /// Whether `size_bytes` exceeds the configured large-file threshold.
    pub fn is_large_file_size(&self, size_bytes: u64) -> bool {
        if !self.large_file_restriction {
            return false;
        }
        let limit = self.large_file_size_mb.clamp(1, 4096) as u64 * 1024 * 1024;
        size_bytes >= limit
    }

    /// Effective editor feature policy for a file of `size_bytes`.
    pub fn large_file_policy_for(&self, size_bytes: u64) -> LargeFilePolicy {
        if !self.is_large_file_size(size_bytes) {
            return LargeFilePolicy::unrestricted();
        }
        LargeFilePolicy {
            styling_allowed: false,
            word_wrap_allowed: !self.large_file_deactivate_word_wrap,
            auto_completion_allowed: self.large_file_allow_autocompletion,
            brace_match_allowed: self.large_file_allow_brace_match,
            smart_highlight_allowed: self.large_file_allow_smart_highlight,
            clickable_link_allowed: self.large_file_allow_clickable_link,
        }
    }

    /// Effective indentation `(tab_width, use_spaces)` for a language.
    ///
    /// Precedence: user override (`language_indents` / `langs.xml`) → language
    /// default from embedded `langs.model.xml` (`tabSettings`) → global.
    pub fn indentation_for(&self, language: &str) -> (usize, bool) {
        if let Some(indent) = self.language_indents.get(language) {
            if indent.inherit_global {
                return (self.tab_width.clamp(1, 16), self.use_spaces);
            }
            return (indent.tab_width.clamp(1, 16), indent.use_spaces);
        }
        if let Some(def) = crate::language::LanguageTable::embedded().by_name(language)
            && let Some(width) = def.tab_width
        {
            return (width.clamp(1, 16), def.use_spaces);
        }
        (self.tab_width.clamp(1, 16), self.use_spaces)
    }

    /// Apply the settings that live in [`crate::document::Document`] to a new
    /// document (default EOL, encoding and language).
    pub fn apply_new_document(&self, doc: &mut crate::document::Document) {
        doc.set_eol(self.default_eol);
        doc.set_encoding(self.default_encoding);
        doc.set_language(crate::language::Language::from_name(&self.default_language));
    }

    // ---- Notepad++ config.xml interoperability ---------------------------

    /// Parse the supported subset of a Notepad++ `config.xml`.
    pub fn from_xml(xml: &str) -> Self {
        let mut config = Config::default();
        let mut reader = Reader::from_str(xml);
        reader.config_mut().trim_text(true);

        let mut current: Option<String> = None;
        let mut text_buf = String::new();
        let mut in_history = false;
        loop {
            match reader.read_event() {
                Ok(Event::Start(e)) => match e.local_name().as_ref() {
                    b"GUIConfig" => {
                        let name = xml_attr(&e, b"name");
                        apply_guiconfig_attrs(&mut config, &name, &e);
                        current = Some(name);
                        text_buf.clear();
                    }
                    b"History" => {
                        in_history = true;
                        apply_history_attrs(&mut config, &e);
                    }
                    b"FindHistory" => apply_find_history_attrs(&mut config, &e),
                    b"ProjectPanel" => apply_project_panel_attrs(&mut config, &e),
                    b"File" if in_history => {
                        apply_history_file(&mut config, &e);
                    }
                    _ => {}
                },
                Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                    b"GUIConfig" => {
                        let name = xml_attr(&e, b"name");
                        apply_guiconfig_attrs(&mut config, &name, &e);
                    }
                    b"History" => apply_history_attrs(&mut config, &e),
                    b"FindHistory" => apply_find_history_attrs(&mut config, &e),
                    b"ProjectPanel" => apply_project_panel_attrs(&mut config, &e),
                    b"File" if in_history => apply_history_file(&mut config, &e),
                    _ => {}
                },
                Ok(Event::Text(t)) => {
                    if current.is_some() {
                        let raw = t.decode().unwrap_or_default();
                        match quick_xml::escape::unescape(&raw) {
                            Ok(value) => text_buf.push_str(&value),
                            Err(_) => text_buf.push_str(&raw),
                        }
                    }
                }
                Ok(Event::CData(t)) => {
                    if current.is_some() {
                        text_buf.push_str(&t.decode().unwrap_or_default());
                    }
                }
                Ok(Event::GeneralRef(reference)) => {
                    if current.is_some() {
                        if let Ok(Some(ch)) = reference.resolve_char_ref() {
                            text_buf.push(ch);
                        } else if let Ok(name) = reference.decode() {
                            if let Some(value) = quick_xml::escape::resolve_predefined_entity(&name)
                            {
                                text_buf.push_str(value);
                            } else {
                                text_buf.push('&');
                                text_buf.push_str(&name);
                                text_buf.push(';');
                            }
                        }
                    }
                }
                Ok(Event::End(e)) => match e.local_name().as_ref() {
                    b"GUIConfig" => {
                        if let Some(name) = current.take() {
                            apply_guiconfig_text(&mut config, &name, text_buf.trim());
                        }
                        text_buf.clear();
                    }
                    b"History" => in_history = false,
                    _ => {}
                },
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
        config
    }

    /// Emit the supported subset of a Notepad++ `config.xml`.
    pub fn to_xml(&self) -> String {
        let eol = match self.default_eol {
            Eol::CrLf => 0,
            Eol::Cr => 1,
            Eol::Lf => 2,
        };
        let uni = uni_mode(self.default_encoding);
        let lang_id = crate::language::LANG_NAMES
            .iter()
            .position(|(model, ..)| *model == self.default_language)
            .unwrap_or(0);
        let edge = if self.edge_column > 0 {
            format!("{} ", self.edge_column)
        } else {
            String::new()
        };
        let mut out = String::new();
        out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n");
        out.push_str("<NotepadPlus>\n");
        out.push_str("    <GUIConfigs>\n");
        out.push_str(&format!(
            "        <GUIConfig name=\"TabSetting\" replaceBySpace=\"{}\" size=\"{}\" backspaceUnindent=\"{}\" />\n",
            yesno(self.use_spaces),
            self.tab_width,
            yesno(self.backspace_unindent)
        ));
        let codepage = match self.default_encoding {
            Encoding::CodePage(cp) => cp as i32,
            _ => -1,
        };
        out.push_str(&format!(
            "        <GUIConfig name=\"NewDocDefaultSettings\" format=\"{eol}\" encoding=\"{uni}\" lang=\"{lang_id}\" codepage=\"{codepage}\" useContentAsTabName=\"{}\" />\n",
            yesno(self.use_first_line_as_tab_name)
        ));
        let change_history_mode = match (
            self.show_change_history_margin,
            self.show_change_history_indicator,
        ) {
            (false, false) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (true, true) => 3,
        };
        out.push_str(&format!(
            "        <GUIConfig name=\"ScintillaPrimaryView\" lineNumberMargin=\"{}\" lineNumberDynamicWidth=\"{}\" bookMarkMargin=\"{}\" folderMarkStyle=\"{}\" Wrap=\"{}\" scrollBeyondLastLine=\"{}\" wrapSymbolShow=\"{}\" whiteSpaceShow=\"{}\" eolShow=\"{}\" edgeMultiColumnPos=\"{}\" borderEdge=\"{}\" currentLineIndicator=\"{}\" currentLineFrameWidth=\"{}\" isChangeHistoryEnabled=\"{}\" rightClickKeepsSelection=\"{}\" lineCopyCutWithoutSelection=\"{}\" disableSelectedTextDragDrop=\"{}\" multiSelection=\"{}\" columnSel2MultiEdit=\"{}\" smoothFont=\"{}\" virtualSpace=\"{}\" />\n",
            showhide(self.show_line_numbers),
            yesno(self.line_number_dynamic_width),
            showhide(self.show_bookmark_margin),
            self.folder_style.xml_value(),
            yesno(self.word_wrap),
            yesno(self.scroll_beyond_last_line),
            showhide(self.show_wrap_marker),
            showhide(self.show_whitespace),
            showhide(self.show_eol),
            edge,
            yesno(self.show_border_edge),
            self.highlight_active_line.xml_value(),
            self.highlight_active_line_frame_width.clamp(1, 6),
            change_history_mode,
            yesno(self.editing_right_click_keeps_selection),
            yesno(self.editing_line_cut_copy_without_selection),
            yesno(self.editing_disable_selected_text_drag_drop),
            yesno(self.editing_multi_editing),
            yesno(self.editing_column_to_multi_editing),
            yesno(self.editing_smooth_font),
            yesno(self.editing_virtual_space)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"openSaveDir\" value=\"{}\" defaultDirPath=\"{}\" lastUsedDirPath=\"{}\" />\n",
            self.open_save_dir.xml_value(),
            xml_escape(&self.default_dir),
            xml_escape(&self.last_used_dir)
        ));
        let autoc_action = if !self.auto_completion {
            0
        } else {
            match self.auto_completion_source {
                AutoCompletionSource::Function => 1,
                AutoCompletionSource::Word => 2,
                AutoCompletionSource::Both => 3,
            }
        };
        out.push_str(&format!(
            "        <GUIConfig name=\"auto-completion\" autoCAction=\"{}\" triggerFromNbChar=\"{}\" autoCIgnoreNumbers=\"{}\" insertSelectedItemUseENTER=\"{}\" insertSelectedItemUseTAB=\"{}\" autoCBrief=\"{}\" funcParams=\"{}\" />\n",
            autoc_action,
            self.auto_completion_min_chars.clamp(1, 9),
            yesno(self.auto_completion_ignore_numbers),
            yesno(self.auto_completion_enter_confirm),
            yesno(self.auto_completion_tab_confirm),
            yesno(self.auto_completion_brief),
            yesno(self.auto_completion_func_params)
        ));
        let backup_action = if !self.backup_on_save {
            0
        } else if self.backup_verbose {
            2
        } else {
            1
        };
        out.push_str(&format!(
            "        <GUIConfig name=\"Backup\" action=\"{}\" useCustumDir=\"{}\" dir=\"{}\" isSnapshotMode=\"{}\" snapshotBackupTiming=\"{}\" />\n",
            backup_action,
            yesno(self.backup_use_custom_dir),
            xml_escape(&self.backup_dir),
            yesno(self.auto_save),
            self.auto_save_interval_secs.saturating_mul(1000)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"MarkAll\" matchCase=\"{}\" wholeWordOnly=\"{}\" />\n",
            yesno(self.mark_all_case_sensitive),
            yesno(self.mark_all_word_only)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"SmartHighLight\" matchCase=\"{}\" wholeWordOnly=\"{}\" useFindSettings=\"{}\" onAnotherView=\"no\">{}</GUIConfig>\n",
            yesno(self.smart_highlight_case_sensitive),
            yesno(self.smart_highlight_word_only),
            yesno(self.smart_highlight_use_find_settings),
            yesno(self.smart_highlighting)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"TagsMatchHighLight\" TagAttrHighLight=\"{}\" HighLightNonHtmlZone=\"{}\">{}</GUIConfig>\n",
            yesno(self.tag_attr_highlight),
            yesno(self.highlight_non_html_zone),
            yesno(self.tag_match_highlight)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"Searching\" monospacedFontFindDlg=\"{}\" fillFindFieldWithSelected=\"{}\" fillFindFieldSelectCaret=\"{}\" findDlgAlwaysVisible=\"{}\" fillFindWhatThreshold=\"{}\" fillDirFieldFromActiveDoc=\"{}\" />\n",
            yesno(self.find_monospaced_font),
            yesno(self.fill_find_with_selected),
            yesno(self.fill_find_select_caret),
            yesno(self.find_dialog_always_visible),
            self.fill_find_threshold.clamp(1, 16383),
            yesno(self.fill_find_dir_from_active_doc)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"FinderConfig\" wrappedLines=\"no\" purgeBeforeEverySearch=\"{}\" showOnlyOneEntryPerFoundLine=\"{}\" FiF_ignoreunsavedChangesInOpenedFiles=\"{}\" />\n",
            yesno(self.fif_purge_before_every_search),
            yesno(self.find_show_once_per_found_line),
            yesno(self.fif_prefer_disk)
        ));
        let mut groups = [0u32; 13];
        for name in &self.excluded_languages {
            if let Some(index) = crate::LANG_NAMES
                .iter()
                .position(|(model, ..)| model == name)
            {
                let group = index / 8;
                if group < groups.len() {
                    groups[group] |= 1 << (index % 8);
                }
            }
        }
        let gr_attrs: String = groups
            .iter()
            .enumerate()
            .map(|(i, mask)| format!(" gr{i}=\"{mask}\""))
            .collect();
        out.push_str(&format!(
            "        <GUIConfig name=\"langsExcluded\"{gr_attrs} langMenuCompact=\"{}\" />\n",
            yesno(self.language_menu_compact)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"Print\" lineNumber=\"{}\" formFeedPageBreak=\"{}\" printOption=\"{}\" headerLeft=\"{}\" headerMiddle=\"{}\" headerRight=\"{}\" footerLeft=\"{}\" footerMiddle=\"{}\" footerRight=\"{}\" headerFontName=\"{}\" headerFontStyle=\"{}\" headerFontSize=\"{}\" footerFontName=\"{}\" footerFontStyle=\"{}\" footerFontSize=\"{}\" margeLeft=\"{}\" margeRight=\"{}\" margeTop=\"{}\" margeBottom=\"{}\" />\n",
            yesno(self.print_settings.line_numbers),
            yesno(self.print_settings.form_feed_page_break),
            self.print_settings.print_option,
            xml_escape(&self.print_settings.header_left),
            xml_escape(&self.print_settings.header_middle),
            xml_escape(&self.print_settings.header_right),
            xml_escape(&self.print_settings.footer_left),
            xml_escape(&self.print_settings.footer_middle),
            xml_escape(&self.print_settings.footer_right),
            xml_escape(&self.print_settings.header_font_name),
            self.print_settings.header_font_style,
            self.print_settings.header_font_size,
            xml_escape(&self.print_settings.footer_font_name),
            self.print_settings.footer_font_style,
            self.print_settings.footer_font_size,
            self.print_settings.margin_left,
            self.print_settings.margin_right,
            self.print_settings.margin_top,
            self.print_settings.margin_bottom
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"insertDateTime\" customizedFormat=\"{}\" reverseDefaultOrder=\"{}\" />\n",
            xml_escape(&self.date_time_format),
            yesno(self.date_time_reverse_order)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"wordCharList\" useDefault=\"{}\" charsAdded=\"{}\" />\n",
            yesno(self.delimiter_word_chars_default),
            xml_escape(&self.delimiter_word_chars_added)
        ));
        let left_code = self
            .delimiter_leftmost
            .chars()
            .next()
            .map(u32::from)
            .unwrap_or(40);
        let right_code = self
            .delimiter_rightmost
            .chars()
            .next()
            .map(u32::from)
            .unwrap_or(41);
        out.push_str(&format!(
            "        <GUIConfig name=\"delimiterSelection\" leftmostDelimiter=\"{}\" rightmostDelimiter=\"{}\" delimiterSelectionOnEntireDocument=\"{}\" />\n",
            left_code,
            right_code,
            yesno(self.delimiter_on_entire_document)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"largeFileRestriction\" fileSizeMB=\"{}\" isEnabled=\"{}\" allowAutoCompletion=\"{}\" allowBraceMatch=\"{}\" allowSmartHilite=\"{}\" allowClickableLink=\"{}\" deactivateWordWrap=\"{}\" suppress2GBWarning=\"{}\" />\n",
            self.large_file_size_mb.clamp(1, 4096),
            yesno(self.large_file_restriction),
            yesno(self.large_file_allow_autocompletion),
            yesno(self.large_file_allow_brace_match),
            yesno(self.large_file_allow_smart_highlight),
            yesno(self.large_file_allow_clickable_link),
            yesno(self.large_file_deactivate_word_wrap),
            yesno(self.large_file_suppress_2gb_warning)
        ));
        let engine_choice = match self.search_engine {
            SearchEngineChoice::Custom => 0,
            SearchEngineChoice::DuckDuckGo => 1,
            SearchEngineChoice::Google => 2,
            SearchEngineChoice::Bing => 3,
            SearchEngineChoice::Yahoo => 4,
            SearchEngineChoice::StackOverflow => 5,
        };
        out.push_str(&format!(
            "        <GUIConfig name=\"searchEngine\" searchEngineChoice=\"{}\" searchEngineCustom=\"{}\" />\n",
            engine_choice,
            xml_escape(&self.search_engine_custom)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"uriCustomizedSchemes\">{}</GUIConfig>\n",
            xml_escape(&self.uri_customized_schemes)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"MISC\" backSlashIsEscapeCharacterForSql=\"{}\" \
matlabOctaveMode=\"{}\" vbMultilineStrings=\"{}\" pascalSmartHighlighting=\"{}\" \
haskellAllowHash=\"{}\" haskellAllowQuotes=\"{}\" haskellAllowQuestionmark=\"{}\" \
haskellImportSafe=\"{}\" haskellCpp=\"{}\" verilogTrackPreprocessor=\"{}\" \
verilogUpdatePreprocessor=\"{}\" verilogPortStyling=\"{}\" verilogAllUpperKeywords=\"{}\" />\n",
            yesno(self.backslash_escape_sql),
            yesno(self.matlab_octave_mode),
            yesno(self.vb_multiline_strings),
            yesno(self.pascal_smart_highlighting),
            yesno(self.haskell_allow_hash),
            yesno(self.haskell_allow_quotes),
            yesno(self.haskell_allow_questionmark),
            yesno(self.haskell_highlight_safe),
            yesno(self.haskell_cpp),
            yesno(self.verilog_track_preprocessor),
            yesno(self.verilog_update_preprocessor),
            yesno(self.verilog_port_styling),
            yesno(self.verilog_allupper_keywords)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"MaintainIndent\">{}</GUIConfig>\n",
            self.auto_indent.xml_value()
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"DetectEncoding\">{}</GUIConfig>\n",
            yesno(self.detect_encoding)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"CheckHistoryFiles\">{}</GUIConfig>\n",
            yesno(self.check_history_files)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"RememberLastSession\">{}</GUIConfig>\n",
            yesno(self.remember_last_session)
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"TabBar\" dragAndDrop=\"{}\" drawTopBar=\"{}\" drawInactiveTab=\"yes\" reduce=\"{}\" closeButton=\"{}\" pinButton=\"{}\" showOnlyPinnedButton=\"{}\" buttonsOninactiveTabs=\"{}\" doubleClick2Close=\"{}\" vertical=\"{}\" multiLine=\"{}\" hide=\"{}\" quitOnEmpty=\"{}\" tabCompactLabelLen=\"{}\" />\n",
            yesno(self.tab_drag_and_drop),
            yesno(self.tab_draw_top_bar),
            yesno(self.tab_reduce),
            yesno(self.tab_close_button),
            yesno(self.tab_pin_button),
            yesno(self.tab_show_only_pinned_button),
            yesno(self.tab_buttons_on_inactive_tabs),
            yesno(self.tab_double_click2_close),
            yesno(self.tab_vertical),
            yesno(self.multi_line_tab),
            yesno(self.tab_hide),
            yesno(self.tab_quit_on_empty),
            self.tab_compact_label_len
        ));
        out.push_str(&format!(
            "        <GUIConfig name=\"DarkMode\" enable=\"{}\" enableWindowsMode=\"{}\" />\n",
            yesno(self.theme == ThemeMode::Dark),
            yesno(self.theme == ThemeMode::System)
        ));
        out.push_str("    </GUIConfigs>\n");
        out.push_str(&format!(
            "    <History nbMaxFile=\"{}\" inSubMenu=\"{}\" customLength=\"{}\">\n",
            self.max_recent_files.min(30),
            yesno(self.recent_files_in_submenu),
            self.recent_file_custom_length
        ));
        for path in self.recent_files.iter().take(self.max_recent_files.min(30)) {
            out.push_str(&format!(
                "        <File filename=\"{}\" />\n",
                xml_escape(&path.to_string_lossy())
            ));
        }
        out.push_str("    </History>\n");
        out.push_str(&format!(
            "    <FindHistory fifRecuisive=\"{}\" fifInHiddenFolder=\"{}\" fifProjectPanel1=\"{}\" fifProjectPanel2=\"{}\" fifProjectPanel3=\"{}\" bookmarkLine=\"{}\" purge=\"{}\" />\n",
            yesno(self.fif_recursive),
            yesno(self.fif_include_hidden),
            yesno(self.fif_project_panels[0]),
            yesno(self.fif_project_panels[1]),
            yesno(self.fif_project_panels[2]),
            yesno(self.mark_bookmark_line),
            yesno(self.mark_purge_before_search)
        ));
        out.push_str("    <ProjectPanels>\n");
        for (id, path) in self.project_panel_workspaces.iter().enumerate() {
            out.push_str(&format!(
                "        <ProjectPanel id=\"{id}\" workSpaceFile=\"{}\" />\n",
                xml_escape(path)
            ));
        }
        out.push_str("    </ProjectPanels>\n");
        out.push_str("</NotepadPlus>\n");
        out
    }
}

fn apply_guiconfig_attrs(config: &mut Config, name: &str, e: &quick_xml::events::BytesStart<'_>) {
    match name {
        "Edge" => {
            if let Ok(column) = xml_attr(e, b"column").parse::<usize>() {
                config.edge_column = column;
            }
        }
        "TabSetting" => {
            if let Ok(size) = xml_attr(e, b"size").parse::<usize>()
                && size > 0
            {
                config.tab_width = size.clamp(1, 16);
            }
            if let Some(v) = xml_bool(e, b"replaceBySpace") {
                config.use_spaces = v;
            }
            if let Some(v) = xml_bool(e, b"backspaceUnindent") {
                config.backspace_unindent = v;
            }
        }
        "NewDocDefaultSettings" => {
            if let Ok(format) = xml_attr(e, b"format").parse::<i32>() {
                config.default_eol = match format {
                    1 => Eol::Cr,
                    2 => Eol::Lf,
                    _ => Eol::CrLf,
                };
            }
            if let Ok(uni) = xml_attr(e, b"encoding").parse::<i32>() {
                config.default_encoding = encoding_from_uni_mode(uni);
            }
            if let Ok(cp) = xml_attr(e, b"codepage").parse::<i32>()
                && cp > 0
                && let Ok(cp) = u16::try_from(cp)
            {
                config.default_encoding = Encoding::CodePage(cp);
            }
            if let Ok(id) = xml_attr(e, b"lang").parse::<usize>()
                && let Some((model, ..)) = crate::language::LANG_NAMES.get(id)
            {
                config.default_language = (*model).to_string();
            }
            if let Some(v) = xml_bool(e, b"useContentAsTabName") {
                config.use_first_line_as_tab_name = v;
            }
        }
        "ScintillaPrimaryView" => {
            if let Some(v) = xml_bool(e, b"Wrap") {
                config.word_wrap = v;
            }
            if let Some(v) = xml_showhide(e, b"lineNumberMargin") {
                config.show_line_numbers = v;
            }
            if let Some(v) = xml_bool(e, b"scrollBeyondLastLine") {
                config.scroll_beyond_last_line = v;
            }
            if let Some(v) = xml_showhide(e, b"wrapSymbolShow") {
                config.show_wrap_marker = v;
            }
            if let Some(v) = xml_showhide(e, b"whiteSpaceShow") {
                config.show_whitespace = v;
            }
            if let Some(v) = xml_showhide(e, b"eolShow") {
                config.show_eol = v;
            }
            if let Some(column) = xml_attr(e, b"edgeMultiColumnPos")
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<usize>().ok())
            {
                config.edge_column = column;
            }
            let hilite_show = xml_attr(e, b"currentLineHilitingShow");
            if !hilite_show.is_empty() {
                config.highlight_active_line = if hilite_show == "show" {
                    HighlightActiveLineMode::Highlight
                } else {
                    HighlightActiveLineMode::None
                };
            } else if let Some(mode) =
                HighlightActiveLineMode::from_str_loose(&xml_attr(e, b"currentLineIndicator"))
            {
                config.highlight_active_line = mode;
            }
            if let Ok(width) = xml_attr(e, b"currentLineFrameWidth").trim().parse::<u8>() {
                config.highlight_active_line_frame_width = width.clamp(1, 6);
            }
            if let Some(v) = xml_bool(e, b"lineNumberDynamicWidth") {
                config.line_number_dynamic_width = v;
            }
            if let Some(v) = xml_showhide(e, b"bookMarkMargin") {
                config.show_bookmark_margin = v;
            }
            if let Some(style) = FolderStyle::from_str_loose(&xml_attr(e, b"folderMarkStyle")) {
                config.folder_style = style;
            }
            if let Some(v) = xml_bool(e, b"borderEdge") {
                config.show_border_edge = v;
            }
            for (attr, field) in [
                (
                    b"rightClickKeepsSelection" as &[u8],
                    &mut config.editing_right_click_keeps_selection as &mut bool,
                ),
                (
                    b"lineCopyCutWithoutSelection",
                    &mut config.editing_line_cut_copy_without_selection,
                ),
                (
                    b"disableSelectedTextDragDrop",
                    &mut config.editing_disable_selected_text_drag_drop,
                ),
                (b"multiSelection", &mut config.editing_multi_editing),
                (
                    b"columnSel2MultiEdit",
                    &mut config.editing_column_to_multi_editing,
                ),
                (b"smoothFont", &mut config.editing_smooth_font),
                (b"virtualSpace", &mut config.editing_virtual_space),
            ] {
                if let Some(v) = xml_bool(e, attr) {
                    *field = v;
                }
            }
            let change_mode = xml_attr(e, b"isChangeHistoryEnabled");
            if let Ok(mode) = change_mode.trim().parse::<u8>() {
                config.show_change_history_margin = mode == 1 || mode >= 3;
                config.show_change_history_indicator = mode == 2 || mode >= 3;
            } else if matches!(change_mode.as_str(), "yes" | "true" | "show") {
                config.show_change_history_margin = true;
                config.show_change_history_indicator = false;
            }
        }
        "openSaveDir" => {
            if let Some(mode) = OpenSaveDirMode::from_str_loose(&xml_attr(e, b"value")) {
                config.open_save_dir = mode;
            }
            let default_dir = xml_attr(e, b"defaultDirPath");
            if !default_dir.is_empty() {
                config.default_dir = default_dir;
            }
            let last_dir = xml_attr(e, b"lastUsedDirPath");
            if !last_dir.is_empty() {
                config.last_used_dir = last_dir;
            }
        }
        "auto-completion" => {
            match xml_attr(e, b"autoCAction").trim().parse::<u8>() {
                Ok(0) => config.auto_completion = false,
                Ok(1) => {
                    config.auto_completion = true;
                    config.auto_completion_source = AutoCompletionSource::Function;
                }
                Ok(2) => {
                    config.auto_completion = true;
                    config.auto_completion_source = AutoCompletionSource::Word;
                }
                Ok(3) => {
                    config.auto_completion = true;
                    config.auto_completion_source = AutoCompletionSource::Both;
                }
                _ => {}
            }
            if let Ok(chars) = xml_attr(e, b"triggerFromNbChar").trim().parse::<usize>() {
                config.auto_completion_min_chars = chars.clamp(1, 9);
            }
            if let Some(v) = xml_bool(e, b"autoCIgnoreNumbers") {
                config.auto_completion_ignore_numbers = v;
            }
            if let Some(v) = xml_bool(e, b"insertSelectedItemUseENTER") {
                config.auto_completion_enter_confirm = v;
            }
            if let Some(v) = xml_bool(e, b"insertSelectedItemUseTAB") {
                config.auto_completion_tab_confirm = v;
            }
            if let Some(v) = xml_bool(e, b"autoCBrief") {
                config.auto_completion_brief = v;
            }
            if let Some(v) = xml_bool(e, b"funcParams") {
                config.auto_completion_func_params = v;
            }
        }
        "Backup" => {
            if let Ok(action) = xml_attr(e, b"action").trim().parse::<u8>() {
                config.backup_on_save = action != 0;
                config.backup_verbose = action >= 2;
            }
            if let Some(v) = xml_bool(e, b"useCustumDir") {
                config.backup_use_custom_dir = v;
            }
            let dir = xml_attr(e, b"dir");
            if !dir.is_empty() {
                config.backup_dir = dir;
            }
            if let Some(v) = xml_bool(e, b"isSnapshotMode") {
                config.auto_save = v;
            }
            if let Ok(ms) = xml_attr(e, b"snapshotBackupTiming").trim().parse::<u64>()
                && ms > 0
            {
                config.auto_save_interval_secs = (ms / 1000).max(1);
            }
        }
        "MarkAll" => {
            if let Some(v) = xml_bool(e, b"matchCase") {
                config.mark_all_case_sensitive = v;
            }
            if let Some(v) = xml_bool(e, b"wholeWordOnly") {
                config.mark_all_word_only = v;
            }
        }
        "SmartHighLight" => {
            if let Some(v) = xml_bool(e, b"matchCase") {
                config.smart_highlight_case_sensitive = v;
            }
            if let Some(v) = xml_bool(e, b"wholeWordOnly") {
                config.smart_highlight_word_only = v;
            }
            if let Some(v) = xml_bool(e, b"useFindSettings") {
                config.smart_highlight_use_find_settings = v;
            }
        }
        "TagsMatchHighLight" => {
            if let Some(v) = xml_bool(e, b"TagAttrHighLight") {
                config.tag_attr_highlight = v;
            }
            if let Some(v) = xml_bool(e, b"HighLightNonHtmlZone") {
                config.highlight_non_html_zone = v;
            }
        }
        "Searching" => {
            if let Some(v) = xml_bool(e, b"monospacedFontFindDlg") {
                config.find_monospaced_font = v;
            }
            if let Some(v) = xml_bool(e, b"fillFindFieldWithSelected") {
                config.fill_find_with_selected = v;
            }
            if let Some(v) = xml_bool(e, b"fillFindFieldSelectCaret") {
                config.fill_find_select_caret = v;
            }
            if let Some(v) = xml_bool(e, b"findDlgAlwaysVisible") {
                config.find_dialog_always_visible = v;
            }
            if let Ok(threshold) = xml_attr(e, b"fillFindWhatThreshold")
                .trim()
                .parse::<usize>()
            {
                config.fill_find_threshold = threshold.clamp(1, 16383);
            }
            if let Some(v) = xml_bool(e, b"fillDirFieldFromActiveDoc") {
                config.fill_find_dir_from_active_doc = v;
            }
        }
        "insertDateTime" => {
            let format = xml_attr(e, b"customizedFormat");
            if !format.is_empty() {
                config.date_time_format = format;
            }
            if let Some(v) = xml_bool(e, b"reverseDefaultOrder") {
                config.date_time_reverse_order = v;
            }
        }
        "wordCharList" => {
            if let Some(v) = xml_bool(e, b"useDefault") {
                config.delimiter_word_chars_default = v;
            }
            let added = xml_attr(e, b"charsAdded");
            if !added.is_empty() {
                config.delimiter_word_chars_added = added;
            }
        }
        "delimiterSelection" => {
            if let Ok(code) = xml_attr(e, b"leftmostDelimiter").trim().parse::<u32>()
                && let Some(ch) = char::from_u32(code)
            {
                config.delimiter_leftmost = ch.to_string();
            }
            if let Ok(code) = xml_attr(e, b"rightmostDelimiter").trim().parse::<u32>()
                && let Some(ch) = char::from_u32(code)
            {
                config.delimiter_rightmost = ch.to_string();
            }
            if let Some(v) = xml_bool(e, b"delimiterSelectionOnEntireDocument") {
                config.delimiter_on_entire_document = v;
            }
        }
        "largeFileRestriction" => {
            if let Ok(size) = xml_attr(e, b"fileSizeMB").trim().parse::<usize>() {
                config.large_file_size_mb = size.clamp(1, 4096);
            }
            if let Some(v) = xml_bool(e, b"isEnabled") {
                config.large_file_restriction = v;
            }
            if let Some(v) = xml_bool(e, b"allowAutoCompletion") {
                config.large_file_allow_autocompletion = v;
            }
            if let Some(v) = xml_bool(e, b"allowBraceMatch") {
                config.large_file_allow_brace_match = v;
            }
            if let Some(v) = xml_bool(e, b"allowSmartHilite") {
                config.large_file_allow_smart_highlight = v;
            }
            if let Some(v) = xml_bool(e, b"allowClickableLink") {
                config.large_file_allow_clickable_link = v;
            }
            if let Some(v) = xml_bool(e, b"deactivateWordWrap") {
                config.large_file_deactivate_word_wrap = v;
            }
            if let Some(v) = xml_bool(e, b"suppress2GBWarning") {
                config.large_file_suppress_2gb_warning = v;
            }
        }
        "searchEngine" => {
            match xml_attr(e, b"searchEngineChoice").trim().parse::<u8>() {
                Ok(0) => config.search_engine = SearchEngineChoice::Custom,
                Ok(1) => config.search_engine = SearchEngineChoice::DuckDuckGo,
                Ok(2) => config.search_engine = SearchEngineChoice::Google,
                Ok(3) => config.search_engine = SearchEngineChoice::Bing,
                Ok(4) => config.search_engine = SearchEngineChoice::Yahoo,
                Ok(5) => config.search_engine = SearchEngineChoice::StackOverflow,
                _ => {}
            }
            let custom = xml_attr(e, b"searchEngineCustom");
            if !custom.is_empty() {
                config.search_engine_custom = custom;
            }
        }
        "MISC" => {
            if let Some(v) = xml_bool(e, b"backSlashIsEscapeCharacterForSql") {
                config.backslash_escape_sql = v;
            }
            if let Some(v) = xml_bool(e, b"matlabOctaveMode") {
                config.matlab_octave_mode = v;
            }
            if let Some(v) = xml_bool(e, b"vbMultilineStrings") {
                config.vb_multiline_strings = v;
            }
            if let Some(v) = xml_bool(e, b"pascalSmartHighlighting") {
                config.pascal_smart_highlighting = v;
            }
            if let Some(v) = xml_bool(e, b"haskellAllowHash") {
                config.haskell_allow_hash = v;
            }
            if let Some(v) = xml_bool(e, b"haskellAllowQuotes") {
                config.haskell_allow_quotes = v;
            }
            if let Some(v) = xml_bool(e, b"haskellAllowQuestionmark") {
                config.haskell_allow_questionmark = v;
            }
            if let Some(v) = xml_bool(e, b"haskellImportSafe") {
                config.haskell_highlight_safe = v;
            }
            if let Some(v) = xml_bool(e, b"haskellCpp") {
                config.haskell_cpp = v;
            }
            if let Some(v) = xml_bool(e, b"verilogTrackPreprocessor") {
                config.verilog_track_preprocessor = v;
            }
            if let Some(v) = xml_bool(e, b"verilogUpdatePreprocessor") {
                config.verilog_update_preprocessor = v;
            }
            if let Some(v) = xml_bool(e, b"verilogPortStyling") {
                config.verilog_port_styling = v;
            }
            if let Some(v) = xml_bool(e, b"verilogAllUpperKeywords") {
                config.verilog_allupper_keywords = v;
            }
        }
        "FinderConfig" => {
            if let Some(v) = xml_bool(e, b"purgeBeforeEverySearch") {
                config.fif_purge_before_every_search = v;
            }
            if let Some(v) = xml_bool(e, b"showOnlyOneEntryPerFoundLine") {
                config.find_show_once_per_found_line = v;
            }
            if let Some(v) = xml_bool(e, b"FiF_ignoreunsavedChangesInOpenedFiles") {
                config.fif_prefer_disk = v;
            }
        }
        "langsExcluded" => {
            if let Some(v) = xml_bool(e, b"langMenuCompact") {
                config.language_menu_compact = v;
            }
            let mut excluded = Vec::new();
            for group in 0..13usize {
                let key = format!("gr{group}");
                if let Ok(mask) = xml_attr(e, key.as_bytes()).trim().parse::<u32>() {
                    for bit in 0..8usize {
                        if mask & (1 << bit) != 0 {
                            let index = group * 8 + bit;
                            if let Some((model, ..)) = crate::LANG_NAMES.get(index)
                                && !excluded.iter().any(|name: &String| name == model)
                            {
                                excluded.push((*model).to_string());
                            }
                        }
                    }
                }
            }
            config.excluded_languages = excluded;
        }
        "Print" => {
            if let Some(v) = xml_bool(e, b"lineNumber") {
                config.print_settings.line_numbers = v;
            }
            if let Some(v) = xml_bool(e, b"formFeedPageBreak") {
                config.print_settings.form_feed_page_break = v;
            }
            if let Ok(v) = xml_attr(e, b"printOption").trim().parse::<u8>() {
                config.print_settings.print_option = v;
            }
            config.print_settings.header_left = xml_attr(e, b"headerLeft");
            config.print_settings.header_middle = xml_attr(e, b"headerMiddle");
            config.print_settings.header_right = xml_attr(e, b"headerRight");
            config.print_settings.footer_left = xml_attr(e, b"footerLeft");
            config.print_settings.footer_middle = xml_attr(e, b"footerMiddle");
            config.print_settings.footer_right = xml_attr(e, b"footerRight");
            config.print_settings.header_font_name = xml_attr(e, b"headerFontName");
            config.print_settings.footer_font_name = xml_attr(e, b"footerFontName");
            if let Ok(v) = xml_attr(e, b"headerFontStyle").trim().parse::<i32>() {
                config.print_settings.header_font_style = v;
            }
            if let Ok(v) = xml_attr(e, b"headerFontSize").trim().parse::<i32>() {
                config.print_settings.header_font_size = v;
            }
            if let Ok(v) = xml_attr(e, b"footerFontStyle").trim().parse::<i32>() {
                config.print_settings.footer_font_style = v;
            }
            if let Ok(v) = xml_attr(e, b"footerFontSize").trim().parse::<i32>() {
                config.print_settings.footer_font_size = v;
            }
            if let Ok(v) = xml_attr(e, b"margeLeft").trim().parse::<i32>() {
                config.print_settings.margin_left = v;
            }
            if let Ok(v) = xml_attr(e, b"margeRight").trim().parse::<i32>() {
                config.print_settings.margin_right = v;
            }
            if let Ok(v) = xml_attr(e, b"margeTop").trim().parse::<i32>() {
                config.print_settings.margin_top = v;
            }
            if let Ok(v) = xml_attr(e, b"margeBottom").trim().parse::<i32>() {
                config.print_settings.margin_bottom = v;
            }
            config.print_settings = config.print_settings.clone().sanitized();
        }
        "TabBar" => {
            for (attr, field) in [
                (
                    b"dragAndDrop" as &[u8],
                    &mut config.tab_drag_and_drop as &mut bool,
                ),
                (b"closeButton", &mut config.tab_close_button),
                (b"pinButton", &mut config.tab_pin_button),
                (
                    b"showOnlyPinnedButton",
                    &mut config.tab_show_only_pinned_button,
                ),
                (
                    b"buttonsOninactiveTabs",
                    &mut config.tab_buttons_on_inactive_tabs,
                ),
                (b"doubleClick2Close", &mut config.tab_double_click2_close),
                (b"drawTopBar", &mut config.tab_draw_top_bar),
                (b"reduce", &mut config.tab_reduce),
                (b"multiLine", &mut config.multi_line_tab),
                (b"vertical", &mut config.tab_vertical),
                (b"hide", &mut config.tab_hide),
                (b"quitOnEmpty", &mut config.tab_quit_on_empty),
            ] {
                if let Some(v) = xml_bool(e, attr) {
                    *field = v;
                }
            }
            if let Ok(len) = xml_attr(e, b"tabCompactLabelLen").parse::<usize>() {
                config.tab_compact_label_len = len.min(256);
            }
        }
        "DarkMode" => {
            if let Some(v) = xml_bool(e, b"enableWindowsMode")
                && v
            {
                config.theme = ThemeMode::System;
            } else if let Some(v) = xml_bool(e, b"enable") {
                config.theme = if v { ThemeMode::Dark } else { ThemeMode::Light };
            }
        }
        _ => {}
    }
}

fn apply_find_history_attrs(config: &mut Config, e: &quick_xml::events::BytesStart<'_>) {
    if let Some(v) = xml_bool(e, b"fifRecuisive") {
        config.fif_recursive = v;
    }
    if let Some(v) = xml_bool(e, b"fifInHiddenFolder") {
        config.fif_include_hidden = v;
    }
    for (index, key) in [
        b"fifProjectPanel1".as_slice(),
        b"fifProjectPanel2".as_slice(),
        b"fifProjectPanel3".as_slice(),
    ]
    .into_iter()
    .enumerate()
    {
        if let Some(v) = xml_bool(e, key) {
            config.fif_project_panels[index] = v;
        }
    }
    if let Some(v) = xml_bool(e, b"bookmarkLine") {
        config.mark_bookmark_line = v;
    }
    if let Some(v) = xml_bool(e, b"purge") {
        config.mark_purge_before_search = v;
    }
}

fn apply_project_panel_attrs(config: &mut Config, e: &quick_xml::events::BytesStart<'_>) {
    let Ok(id) = xml_attr(e, b"id").trim().parse::<usize>() else {
        return;
    };
    if id < 3 {
        let path = xml_attr(e, b"workSpaceFile");
        if !path.is_empty() {
            config.project_panel_workspaces[id] = path;
        }
    }
}

fn apply_history_attrs(config: &mut Config, e: &quick_xml::events::BytesStart<'_>) {
    if let Ok(max) = xml_attr(e, b"nbMaxFile").trim().parse::<usize>() {
        config.max_recent_files = max.min(30);
    }
    if let Some(v) = xml_bool(e, b"inSubMenu") {
        config.recent_files_in_submenu = v;
    }
    if let Ok(length) = xml_attr(e, b"customLength").trim().parse::<i32>() {
        config.recent_file_custom_length = length;
    }
    config.recent_files.clear();
}

fn apply_history_file(config: &mut Config, e: &quick_xml::events::BytesStart<'_>) {
    let filename = xml_attr(e, b"filename");
    if !filename.is_empty() && config.recent_files.len() < config.max_recent_files.min(30) {
        config.recent_files.push(PathBuf::from(filename));
    }
}

fn apply_guiconfig_text(config: &mut Config, name: &str, text: &str) {
    match name {
        "DetectEncoding" => config.detect_encoding = parse_bool(text, config.detect_encoding),
        "CheckHistoryFiles" => {
            config.check_history_files = parse_bool(text, config.check_history_files)
        }
        "RememberLastSession" => {
            config.remember_last_session = parse_bool(text, config.remember_last_session)
        }
        "DarkMode" => {
            if let Some(mode) = ThemeMode::from_str_loose(text) {
                config.theme = mode;
            }
        }
        "MaintainIndent" | "MaitainIndent" => {
            if let Some(mode) = AutoIndentMode::from_str_loose(text) {
                config.auto_indent = mode;
            }
        }
        "SmartHighLight" => {
            config.smart_highlighting = parse_bool(text, config.smart_highlighting);
        }
        "TagsMatchHighLight" => {
            config.tag_match_highlight = parse_bool(text, config.tag_match_highlight);
        }
        "uriCustomizedSchemes" if !text.is_empty() => {
            config.uri_customized_schemes = text.to_string();
        }
        _ => {}
    }
}

fn xml_attr(e: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> String {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .map(|a| {
            a.normalized_value(quick_xml::XmlVersion::default())
                .map(|value| value.into_owned())
                .unwrap_or_else(|_| String::from_utf8_lossy(&a.value).into_owned())
        })
        .unwrap_or_default()
}

fn xml_bool(e: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> Option<bool> {
    let value = xml_attr(e, key);
    if value.is_empty() {
        None
    } else {
        Some(parse_bool(&value, false))
    }
}

fn xml_showhide(e: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> Option<bool> {
    let value = xml_attr(e, key);
    match value.as_str() {
        "show" => Some(true),
        "hide" => Some(false),
        _ => None,
    }
}

/// Serde default for boolean settings that are on by default.
fn default_true() -> bool {
    true
}

/// Push `value` to the front of a history list (deduplicated, capped at 20).
fn push_history(list: &mut Vec<String>, value: &str) {
    let value = value.trim();
    if value.is_empty() {
        return;
    }
    list.retain(|v| v != value);
    list.insert(0, value.to_string());
    list.truncate(20);
}

/// Read an XML settings file as UTF-8 text, decoding UTF-16/ANSI files with
/// the same detector as documents. Returns `(text, was_utf8)`.
fn read_xml_text(path: &Path) -> io::Result<(String, bool)> {
    let bytes = fs::read(path)?;
    let (text, was_utf8) = match std::str::from_utf8(&bytes) {
        Ok(text) => (text.to_string(), true),
        Err(_) => {
            let encoding = crate::encoding::detect_encoding(&bytes);
            (crate::encoding::decode(&bytes, encoding), false)
        }
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_string();
    Ok((text, was_utf8))
}

/// Force the XML declaration to UTF-8 after transcoding a non-UTF-8 input.
fn force_utf8_xml_declaration(xml: &str) -> String {
    if xml.trim_start().starts_with("<?xml")
        && let Some(end) = xml.find("?>")
    {
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" ?>");
        out.push_str(&xml[end + 2..]);
        return out;
    }
    xml.to_string()
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn parse_bool(value: &str, default: bool) -> bool {
    match value.trim().to_ascii_lowercase().as_str() {
        "yes" | "true" | "1" | "show" => true,
        "no" | "false" | "0" | "hide" => false,
        _ => default,
    }
}

fn yesno(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn showhide(value: bool) -> &'static str {
    if value { "show" } else { "hide" }
}

/// Notepad++ `UniMode` → [`Encoding`].
fn encoding_from_uni_mode(mode: i32) -> Encoding {
    match mode {
        1 => Encoding::Utf8Bom, // uniUTF8 (with BOM)
        2 => Encoding::Utf16Be, // uni16BE
        3 => Encoding::Utf16Le, // uni16LE
        4 => Encoding::Utf8,    // uniCookie (UTF-8 without BOM)
        6 => Encoding::Utf16Be, // uni16BE_NoBOM
        7 => Encoding::Utf16Le, // uni16LE_NoBOM
        _ => Encoding::Ansi,    // uni8Bit / uni7Bit
    }
}

/// [`Encoding`] → Notepad++ `UniMode`.
fn uni_mode(encoding: Encoding) -> i32 {
    match encoding {
        Encoding::Utf8 => 4,
        Encoding::Utf8Bom => 1,
        Encoding::Utf16Be => 2,
        Encoding::Utf16Le => 3,
        Encoding::Ansi | Encoding::CodePage(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sane() {
        let c = Config::default();
        assert_eq!(c.tab_width, 4);
        assert!(!c.use_spaces);
        assert_eq!(c.max_recent_files, 10);
        assert_eq!(c.lang, "");
        assert_eq!(c.log_level, crate::logging::LogLevel::Info);
        assert_eq!(c.theme, ThemeMode::Light);
        assert!(!c.spell_check);
        assert_eq!(c.edge_column, 0);
        assert!(c.scroll_beyond_last_line);
        assert!(!c.backspace_unindent);
        assert!(!c.auto_close_brackets);
        assert!(c.hot_exit);
        assert_eq!(c.auto_save_interval_secs, 7);
        assert_eq!(c.style_theme, "Default");
    }

    #[test]
    fn style_theme_defaults_for_old_configs_and_roundtrips() {
        // Older config.json files lack `style_theme` and get the Default theme.
        let legacy: Config = serde_json::from_str(r#"{"tab_width":8}"#).unwrap();
        assert_eq!(legacy.style_theme, "Default");
        let chosen: Config = serde_json::from_str(r#"{"style_theme":"Monokai"}"#).unwrap();
        assert_eq!(chosen.style_theme, "Monokai");
        let json = serde_json::to_string(&chosen).unwrap();
        assert!(json.contains("\"style_theme\":\"Monokai\""));
        let round: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(round.style_theme, "Monokai");
        // `style_theme` is JSON-only; config.xml round-trips reset it to Default.
        let xml = chosen.to_xml();
        assert_eq!(Config::from_xml(&xml).style_theme, "Default");
    }

    #[test]
    fn hot_exit_defaults_on_and_migrates_old_configs() {
        let dir = std::env::temp_dir().join(format!("npp-cfg-hot-exit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        // Old schema files that saved the previous false default migrate on.
        // This includes an explicit `hot_exit: false` written before v6,
        // which is intentionally treated as the old default and reset.
        fs::write(&path, r#"{"schema_version":5,"hot_exit":false}"#).unwrap();
        let migrated = Config::load_from(&path).unwrap();
        assert!(migrated.hot_exit);
        assert_eq!(migrated.schema_version, CONFIG_SCHEMA_VERSION);
        // Missing field uses the new default.
        let missing: Config = serde_json::from_str("{}").unwrap();
        assert!(missing.hot_exit);
        // Current-schema configs can still opt out explicitly.
        fs::write(&path, r#"{"schema_version":6,"hot_exit":false}"#).unwrap();
        let opted_out = Config::load_from(&path).unwrap();
        assert!(!opted_out.hot_exit);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn theme_json_and_xml_roundtrip() {
        let json = r#"{"theme":"dark"}"#;
        let c: Config = serde_json::from_str(json).unwrap();
        assert_eq!(c.theme, ThemeMode::Dark);
        assert_eq!(
            serde_json::to_string(&ThemeMode::System).unwrap(),
            "\"system\""
        );
        let xml = c.to_xml();
        assert!(xml.contains("name=\"DarkMode\" enable=\"yes\""));
        assert_eq!(Config::from_xml(&xml).theme, ThemeMode::Dark);
        assert_eq!(
            Config::from_xml("<NotepadPlus><GUIConfig name=\"DarkMode\" enable=\"no\">system</GUIConfig></NotepadPlus>").theme,
            ThemeMode::System
        );
    }

    #[test]
    fn missing_schema_version_is_migrated_as_v1() {
        let dir = std::env::temp_dir().join(format!("npp-cfg-mig-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"tab_width":8,"edge_column":80}"#).unwrap();
        let c = Config::load_from(&path).unwrap();
        assert_eq!(c.tab_width, 8);
        assert_eq!(c.edge_column, 0);
        assert_eq!(c.schema_version, CONFIG_SCHEMA_VERSION);
        let round = serde_json::to_string(&Config::default()).unwrap();
        assert!(round.contains(&format!("\"schema_version\":{CONFIG_SCHEMA_VERSION}")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_dedupes_and_caps() {
        let mut c = Config::default();
        c.push_find_history("a");
        c.push_find_history("b");
        c.push_find_history("a");
        assert_eq!(c.find_history, vec!["a", "b"]);
        for i in 0..30 {
            c.push_find_history(&format!("p{i}"));
        }
        assert_eq!(c.find_history.len(), 20);
        assert_eq!(c.find_history[0], "p29");
    }

    #[allow(clippy::field_reassign_with_default)]
    #[test]
    fn json_roundtrip() {
        let dir = std::env::temp_dir().join(format!("npp-cfg-{}", std::process::id()));
        let path = dir.join("config.json");
        let mut c = Config {
            tab_width: 2,
            use_spaces: true,
            default_encoding: Encoding::CodePage(932),
            default_eol: Eol::Lf,
            ..Config::default()
        };
        c.push_recent("/tmp/a.txt");
        c.push_recent("/tmp/b.txt");
        c.save_to(&path).unwrap();
        let loaded = Config::load_from(&path).unwrap();
        assert_eq!(loaded, c);
        // Unknown fields fall back to defaults.
        fs::write(&path, "{\"tab_width\": 8}").unwrap();
        let partial = Config::load_from(&path).unwrap();
        assert_eq!(partial.tab_width, 8);
        assert_eq!(partial.font_size, 14.0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recent_files_dedupe_and_cap() {
        let mut c = Config {
            max_recent_files: 2,
            ..Config::default()
        };
        c.push_recent("/a");
        c.push_recent("/b");
        c.push_recent("/a");
        assert_eq!(
            c.recent_files,
            vec![PathBuf::from("/a"), PathBuf::from("/b")]
        );
        c.push_recent("/c");
        assert_eq!(
            c.recent_files,
            vec![PathBuf::from("/c"), PathBuf::from("/a")]
        );
    }

    #[allow(clippy::field_reassign_with_default)]
    #[test]
    fn xml_roundtrip_subset() {
        let mut c = Config::default();
        c.tab_width = 3;
        c.use_spaces = true;
        c.word_wrap = true;
        c.show_line_numbers = false;
        c.default_eol = Eol::Lf;
        c.default_encoding = Encoding::Utf8Bom;
        c.default_language = "cpp".to_string();
        c.detect_encoding = false;
        let xml = c.to_xml();
        let parsed = Config::from_xml(&xml);
        assert_eq!(parsed.tab_width, 3);
        assert!(parsed.use_spaces);
        assert!(parsed.word_wrap);
        assert!(!parsed.show_line_numbers);
        assert_eq!(parsed.default_eol, Eol::Lf);
        assert_eq!(parsed.default_encoding, Encoding::Utf8Bom);
        assert_eq!(parsed.default_language, "cpp");
        assert!(!parsed.detect_encoding);
    }

    #[test]
    fn parses_notepadpp_style_config() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8" ?>
<NotepadPlus>
    <GUIConfig name="TabSetting" replaceBySpace="yes" size="8" backspaceUnindent="no" />
    <GUIConfig name="NewDocDefaultSettings" format="2" encoding="1" lang="0" codepage="-1" />
    <GUIConfig name="ScintillaPrimaryView" lineNumberMargin="hide" Wrap="yes" />
    <GUIConfig name="DetectEncoding">no</GUIConfig>
    <GUIConfig name="RememberLastSession">no</GUIConfig>
</NotepadPlus>"#;
        let c = Config::from_xml(xml);
        assert_eq!(c.tab_width, 8);
        assert!(c.use_spaces);
        assert!(!c.backspace_unindent);
        assert_eq!(c.default_eol, Eol::Lf);
        assert_eq!(c.default_encoding, Encoding::Utf8Bom);
        assert!(!c.show_line_numbers);
        assert!(c.word_wrap);
        assert!(!c.detect_encoding);
        assert!(!c.remember_last_session);
    }

    #[test]
    fn v1_config_disables_default_edge_guide() {
        let c: Config =
            serde_json::from_str(r#"{"schema_version":1,"tab_width":4,"edge_column":80}"#).unwrap();
        let c = c.migrate();
        assert_eq!(c.edge_column, 0);
        assert_eq!(c.schema_version, CONFIG_SCHEMA_VERSION);

        let custom = serde_json::from_str::<Config>(
            r#"{"schema_version":1,"tab_width":4,"edge_column":120}"#,
        )
        .unwrap()
        .migrate();
        assert_eq!(custom.edge_column, 120);
    }

    #[test]
    fn load_persists_migration_and_preserves_future_schema() {
        let dir = std::env::temp_dir().join(format!(
            "npp-cfg-persist-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"schema_version":1,"edge_column":80}"#).unwrap();
        let cfg = Config::load_and_persist_from(&path).unwrap();
        assert_eq!(cfg.edge_column, 0);
        assert_eq!(cfg.schema_version, CONFIG_SCHEMA_VERSION);
        let saved: Config = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.edge_column, 0);
        assert_eq!(saved.schema_version, CONFIG_SCHEMA_VERSION);

        let future = format!(
            r#"{{"schema_version":{},"edge_column":200}}"#,
            CONFIG_SCHEMA_VERSION + 1
        );
        fs::write(&path, &future).unwrap();
        let cfg = Config::load_and_persist_from(&path).unwrap();
        assert_eq!(cfg.schema_version, CONFIG_SCHEMA_VERSION + 1);
        assert_eq!(cfg.edge_column, 200);
        assert_eq!(fs::read_to_string(&path).unwrap(), future);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn upstream_xml_shape_and_tabbar_roundtrip() {
        let c = Config {
            edge_column: 100,
            show_whitespace: true,
            scroll_beyond_last_line: true,
            tab_double_click2_close: true,
            tab_close_button: false,
            use_first_line_as_tab_name: true,
            remember_last_session: false,
            theme: ThemeMode::System,
            ..Config::default()
        };
        let xml = c.to_xml();
        assert!(xml.contains("<GUIConfigs>"));
        assert!(xml.contains("name=\"RememberLastSession\""));
        assert!(!xml.contains("name=\"MRU\""));
        assert!(xml.contains("edgeMultiColumnPos=\"100 \""));
        assert!(xml.contains("name=\"TabBar\""));
        assert!(xml.contains("doubleClick2Close=\"yes\""));
        assert!(xml.contains("enableWindowsMode=\"yes\""));
        assert!(xml.contains("useContentAsTabName=\"yes\""));
        let p = Config::from_xml(&xml);
        assert_eq!(p.edge_column, 100);
        assert!(p.show_whitespace);
        assert!(p.scroll_beyond_last_line);
        assert!(p.tab_double_click2_close);
        assert!(!p.tab_close_button);
        assert!(p.use_first_line_as_tab_name);
        assert!(!p.remember_last_session);
        assert_eq!(p.theme, ThemeMode::System);
    }

    #[test]
    fn v2_defaults_migrate_toward_upstream() {
        let c = Config {
            schema_version: 2,
            backspace_unindent: true,
            scroll_beyond_last_line: false,
            auto_close_brackets: true,
            show_wrap_marker: true,
            auto_save_interval_secs: 30,
            ..Config::default()
        }
        .migrate();
        assert!(!c.backspace_unindent);
        assert!(c.scroll_beyond_last_line);
        assert!(!c.auto_close_brackets);
        assert!(!c.show_wrap_marker);
        assert_eq!(c.auto_save_interval_secs, 7);
        assert_eq!(c.schema_version, CONFIG_SCHEMA_VERSION);
    }

    #[test]
    fn auto_indent_and_highlight_modes_accept_legacy_bools() {
        let c: Config =
            serde_json::from_str(r#"{"auto_indent":false,"highlight_active_line":true}"#).unwrap();
        assert_eq!(c.auto_indent, AutoIndentMode::None);
        assert_eq!(c.highlight_active_line, HighlightActiveLineMode::Highlight);
        let c: Config = serde_json::from_str(
            r#"{"auto_indent":"basic","highlight_active_line":"frame","highlight_active_line_frame_width":4}"#,
        )
        .unwrap();
        assert_eq!(c.auto_indent, AutoIndentMode::Basic);
        assert_eq!(c.highlight_active_line, HighlightActiveLineMode::Frame);
        assert_eq!(c.highlight_active_line_frame_width, 4);
        let encoded = serde_json::to_string(&c).unwrap();
        assert!(encoded.contains("\"auto_indent\":\"basic\""));
    }

    #[test]
    fn xml_modes_and_open_save_directory_roundtrip() {
        let c = Config {
            auto_indent: AutoIndentMode::Basic,
            highlight_active_line: HighlightActiveLineMode::Frame,
            highlight_active_line_frame_width: 3,
            open_save_dir: OpenSaveDirMode::RememberLast,
            default_dir: "C:\\work & notes".to_string(),
            last_used_dir: "C:\\last".to_string(),
            ..Config::default()
        };
        let xml = c.to_xml();
        assert!(xml.contains("name=\"MaintainIndent\">2</GUIConfig>"));
        assert!(xml.contains("currentLineIndicator=\"2\""));
        assert!(xml.contains("currentLineFrameWidth=\"3\""));
        assert!(xml.contains("openSaveDir\" value=\"1\""));
        assert!(xml.contains("defaultDirPath=\"C:\\work &amp; notes\""));
        let p = Config::from_xml(&xml);
        assert_eq!(p.auto_indent, AutoIndentMode::Basic);
        assert_eq!(p.highlight_active_line, HighlightActiveLineMode::Frame);
        assert_eq!(p.highlight_active_line_frame_width, 3);
        assert_eq!(p.open_save_dir, OpenSaveDirMode::RememberLast);
        assert_eq!(p.default_dir, "C:\\work & notes");
        assert_eq!(p.last_used_dir, "C:\\last");
        // Legacy MaintainIndent yes/no values map to advanced/none.
        let legacy = Config::from_xml(
            "<NotepadPlus><GUIConfigs>\
             <GUIConfig name=\"MaintainIndent\">no</GUIConfig>\
             </GUIConfigs></NotepadPlus>",
        );
        assert_eq!(legacy.auto_indent, AutoIndentMode::None);
    }

    #[test]
    fn dialog_start_dir_modes() {
        let mut c = Config {
            open_save_dir: OpenSaveDirMode::FollowCurrent,
            ..Config::default()
        };
        assert_eq!(
            c.dialog_start_dir(Some(Path::new("/work/doc/a.txt"))),
            Some(PathBuf::from("/work/doc"))
        );
        assert_eq!(c.dialog_start_dir(None), None);
        c.open_save_dir = OpenSaveDirMode::RememberLast;
        c.last_used_dir = "/last/used".to_string();
        assert_eq!(
            c.dialog_start_dir(Some(Path::new("/work/document.txt"))),
            Some(PathBuf::from("/last/used"))
        );
        c.open_save_dir = OpenSaveDirMode::UserDefined;
        c.default_dir = "/fixed".to_string();
        assert_eq!(
            c.dialog_start_dir(Some(Path::new("/work/doc/a.txt"))),
            Some(PathBuf::from("/fixed"))
        );
        c.remember_dialog_dir(Path::new("/other/file.txt"));
        assert_eq!(c.last_used_dir, "/other");
    }

    #[test]
    fn xml_backup_autocompletion_history_roundtrip() {
        let c = Config {
            auto_completion: true,
            auto_completion_source: AutoCompletionSource::Word,
            auto_completion_min_chars: 4,
            auto_completion_enter_confirm: false,
            auto_completion_tab_confirm: false,
            auto_completion_ignore_numbers: false,
            auto_completion_brief: true,
            auto_completion_func_params: false,
            backup_on_save: true,
            backup_use_custom_dir: true,
            backup_dir: "C:\\Backup & Co".to_string(),
            auto_save: true,
            auto_save_interval_secs: 12,
            max_recent_files: 25,
            recent_files_in_submenu: true,
            recent_file_custom_length: 40,
            recent_files: vec![
                PathBuf::from("/work/one & two.txt"),
                PathBuf::from("/work/three.txt"),
            ],
            ..Config::default()
        };
        let xml = c.to_xml();
        assert!(xml.contains("name=\"auto-completion\" autoCAction=\"2\""));
        assert!(xml.contains("triggerFromNbChar=\"4\""));
        assert!(xml.contains("insertSelectedItemUseTAB=\"no\""));
        assert!(xml.contains("autoCBrief=\"yes\""));
        assert!(xml.contains("name=\"Backup\" action=\"1\""));
        assert!(xml.contains("snapshotBackupTiming=\"12000\""));
        assert!(xml.contains("dir=\"C:\\Backup &amp; Co\""));
        assert!(xml.contains("<History nbMaxFile=\"25\" inSubMenu=\"yes\" customLength=\"40\">"));
        assert!(xml.contains("filename=\"/work/one &amp; two.txt\""));
        assert!(xml.contains("name=\"openSaveDir\" value=\"0\""));
        let p = Config::from_xml(&xml);
        assert!(p.auto_completion);
        assert_eq!(p.auto_completion_source, AutoCompletionSource::Word);
        assert_eq!(p.auto_completion_min_chars, 4);
        assert!(!p.auto_completion_enter_confirm);
        assert!(!p.auto_completion_tab_confirm);
        assert!(!p.auto_completion_ignore_numbers);
        assert!(p.auto_completion_brief);
        assert!(!p.auto_completion_func_params);
        assert!(p.backup_on_save);
        assert!(p.backup_use_custom_dir);
        assert_eq!(p.backup_dir, "C:\\Backup & Co");
        assert!(p.auto_save);
        assert_eq!(p.auto_save_interval_secs, 12);
        assert_eq!(p.max_recent_files, 25);
        assert!(p.recent_files_in_submenu);
        assert_eq!(p.recent_file_custom_length, 40);
        assert_eq!(
            p.recent_files,
            vec![
                PathBuf::from("/work/one & two.txt"),
                PathBuf::from("/work/three.txt"),
            ]
        );
        let disabled = Config::from_xml(
            "<NotepadPlus><GUIConfigs><GUIConfig name=\"auto-completion\" autoCAction=\"0\" /></GUIConfigs></NotepadPlus>",
        );
        assert!(!disabled.auto_completion);
    }

    #[test]
    fn print_and_history_fields_roundtrip_json() {
        let c = Config {
            check_history_files: false,
            print_settings: crate::pdf::PrintSettings {
                paper: crate::pdf::PaperSize::Letter,
                margin_top: 30,
                margin_bottom: 35,
                margin_left: 40,
                margin_right: 45,
                font_size: 12,
                line_numbers: false,
                form_feed_page_break: true,
                print_option: 2,
                header_left: "$(FULL_CURRENT_PATH)".to_string(),
                header_middle: "mid".to_string(),
                header_right: "$(LONG_DATE) $(TIME)".to_string(),
                footer_left: String::new(),
                footer_middle: "-$(CURRENT_PRINTING_PAGE)-".to_string(),
                footer_right: String::new(),
                header_font_name: "IBMPC".to_string(),
                header_font_style: 1,
                header_font_size: 8,
                footer_font_name: String::new(),
                footer_font_style: 0,
                footer_font_size: 9,
            },
            ..Config::default()
        };
        let json = serde_json::to_string(&c).unwrap();
        let p: Config = serde_json::from_str(&json).unwrap();
        assert!(!p.check_history_files);
        assert_eq!(p.print_settings, c.print_settings);
        assert!(!Config::from_xml(&c.to_xml()).check_history_files);
    }

    #[test]
    fn legacy_toolbar_fields_are_ignored() {
        let p: Config = serde_json::from_str(
            r#"{"show_toolbar":true,"toolbar_show_new":true,"check_history_files":false}"#,
        )
        .unwrap();
        assert!(!p.check_history_files);
    }

    #[test]
    fn xml_margins_highlighting_searching_roundtrip() {
        let c = Config {
            show_border_edge: false,
            show_bookmark_margin: false,
            line_number_dynamic_width: false,
            mark_all_case_sensitive: true,
            mark_all_word_only: false,
            smart_highlighting: false,
            smart_highlight_case_sensitive: true,
            smart_highlight_word_only: false,
            smart_highlight_use_find_settings: true,
            fill_find_with_selected: false,
            fill_find_select_caret: false,
            fill_find_threshold: 500,
            find_monospaced_font: true,
            find_dialog_always_visible: true,
            fill_find_dir_from_active_doc: true,
            ..Config::default()
        };
        let xml = c.to_xml();
        assert!(xml.contains("bookMarkMargin=\"hide\""));
        assert!(xml.contains("borderEdge=\"no\""));
        assert!(xml.contains("lineNumberDynamicWidth=\"no\""));
        assert!(xml.contains("name=\"MarkAll\" matchCase=\"yes\" wholeWordOnly=\"no\""));
        assert!(xml.contains("name=\"SmartHighLight\" matchCase=\"yes\""));
        assert!(xml.contains("useFindSettings=\"yes\""));
        assert!(xml.contains(">no</GUIConfig>"));
        assert!(xml.contains("fillFindWhatThreshold=\"500\""));
        let p = Config::from_xml(&xml);
        assert!(!p.show_border_edge);
        assert!(!p.show_bookmark_margin);
        assert!(!p.line_number_dynamic_width);
        assert!(p.mark_all_case_sensitive);
        assert!(!p.mark_all_word_only);
        assert!(!p.smart_highlighting);
        assert!(p.smart_highlight_case_sensitive);
        assert!(!p.smart_highlight_word_only);
        assert!(p.smart_highlight_use_find_settings);
        assert!(!p.fill_find_with_selected);
        assert!(!p.fill_find_select_caret);
        assert_eq!(p.fill_find_threshold, 500);
        assert!(p.find_monospaced_font);
        assert!(p.find_dialog_always_visible);
        assert!(p.fill_find_dir_from_active_doc);
    }

    #[test]
    fn language_indent_overrides_and_editing_options_roundtrip() {
        let mut c = Config::default();
        assert_eq!(c.indentation_for("cpp"), (4, false));
        c.language_indents.insert(
            "cpp".to_string(),
            LanguageIndent {
                tab_width: 2,
                use_spaces: true,
                inherit_global: false,
            },
        );
        assert_eq!(c.indentation_for("cpp"), (2, true));
        // Upstream langs.model.xml gives Python 4 spaces (tabSettings=132).
        assert_eq!(c.indentation_for("python"), (4, true));
        c.editing_multi_editing = false;
        c.editing_line_cut_copy_without_selection = true;
        let json = serde_json::to_string(&c).unwrap();
        let round: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(round.indentation_for("cpp"), (2, true));
        assert!(!round.editing_multi_editing);
        assert!(round.editing_line_cut_copy_without_selection);
    }

    #[test]
    fn xml_datetime_delimiter_performance_cloud_search_roundtrip() {
        let c = Config {
            date_time_format: "dd/MM/yyyy HH:mm".to_string(),
            date_time_reverse_order: true,
            delimiter_word_chars_default: false,
            delimiter_leftmost: "[".to_string(),
            delimiter_rightmost: "]".to_string(),
            delimiter_on_entire_document: true,
            large_file_size_mb: 500,
            large_file_allow_autocompletion: true,
            large_file_allow_brace_match: true,
            large_file_allow_smart_highlight: true,
            large_file_allow_clickable_link: true,
            large_file_suppress_2gb_warning: true,
            search_engine: SearchEngineChoice::StackOverflow,
            search_engine_custom: "https://example.test/?q=$(CURRENT_WORD)".to_string(),
            uri_customized_schemes: "git:// ssh://".to_string(),
            backslash_escape_sql: true,
            matlab_octave_mode: true,
            vb_multiline_strings: true,
            ..Config::default()
        };
        let xml = c.to_xml();
        assert!(xml.contains("name=\"insertDateTime\" customizedFormat=\"dd/MM/yyyy HH:mm\""));
        assert!(xml.contains("reverseDefaultOrder=\"yes\""));
        assert!(xml.contains("name=\"wordCharList\" useDefault=\"no\""));
        assert!(xml.contains("leftmostDelimiter=\"91\" rightmostDelimiter=\"93\""));
        assert!(xml.contains("delimiterSelectionOnEntireDocument=\"yes\""));
        assert!(xml.contains("fileSizeMB=\"500\""));
        assert!(xml.contains("suppress2GBWarning=\"yes\""));
        assert!(xml.contains("name=\"searchEngine\" searchEngineChoice=\"5\""));
        assert!(xml.contains("uriCustomizedSchemes\">git:// ssh://</GUIConfig>"));
        let p = Config::from_xml(&xml);
        assert_eq!(p.date_time_format, "dd/MM/yyyy HH:mm");
        assert!(p.date_time_reverse_order);
        assert!(!p.delimiter_word_chars_default);
        assert_eq!(p.delimiter_leftmost, "[");
        assert_eq!(p.delimiter_rightmost, "]");
        assert!(p.delimiter_on_entire_document);
        assert_eq!(p.large_file_size_mb, 500);
        assert!(p.large_file_allow_autocompletion);
        assert!(p.large_file_allow_brace_match);
        assert!(p.large_file_allow_smart_highlight);
        assert!(p.large_file_allow_clickable_link);
        assert!(p.large_file_suppress_2gb_warning);
        assert_eq!(p.search_engine, SearchEngineChoice::StackOverflow);
        assert_eq!(
            p.search_engine_custom,
            "https://example.test/?q=$(CURRENT_WORD)"
        );
        assert_eq!(p.uri_customized_schemes, "git:// ssh://");
        assert!(p.backslash_escape_sql);
        assert!(xml.contains("matlabOctaveMode=\"yes\""));
        assert!(p.matlab_octave_mode);
        assert!(p.vb_multiline_strings);
    }

    #[test]
    fn matlab_octave_mode_roundtrips_json_and_defaults_off() {
        let c = Config::default();
        assert!(!c.matlab_octave_mode);
        let missing: Config = serde_json::from_str("{}").unwrap();
        assert!(!missing.matlab_octave_mode);

        let c = Config {
            matlab_octave_mode: true,
            ..Config::default()
        };
        let json = serde_json::to_string(&c).unwrap();
        let round: Config = serde_json::from_str(&json).unwrap();
        assert!(round.matlab_octave_mode);

        let xml = c.to_xml();
        assert!(xml.contains("matlabOctaveMode=\"yes\""));
        assert!(Config::from_xml(&xml).matlab_octave_mode);
        let disabled = Config::default();
        let xml = disabled.to_xml();
        assert!(xml.contains("matlabOctaveMode=\"no\""));
        assert!(!Config::from_xml(&xml).matlab_octave_mode);
    }

    #[test]
    fn verilog_lexer_options_roundtrip_json_and_xml() {
        let c = Config::default();
        assert!(c.verilog_track_preprocessor);
        assert!(c.verilog_update_preprocessor);
        assert!(!c.verilog_port_styling);
        assert!(!c.verilog_allupper_keywords);
        let missing: Config = serde_json::from_str("{}").unwrap();
        assert!(missing.verilog_track_preprocessor);
        assert!(missing.verilog_update_preprocessor);
        assert!(!missing.verilog_port_styling);
        assert!(!missing.verilog_allupper_keywords);

        let c = Config {
            verilog_track_preprocessor: false,
            verilog_update_preprocessor: false,
            verilog_port_styling: true,
            verilog_allupper_keywords: true,
            ..Config::default()
        };
        let json = serde_json::to_string(&c).unwrap();
        let round: Config = serde_json::from_str(&json).unwrap();
        assert!(!round.verilog_track_preprocessor);
        assert!(!round.verilog_update_preprocessor);
        assert!(round.verilog_port_styling);
        assert!(round.verilog_allupper_keywords);

        let xml = c.to_xml();
        assert!(xml.contains("verilogTrackPreprocessor=\"no\""));
        assert!(xml.contains("verilogUpdatePreprocessor=\"no\""));
        assert!(xml.contains("verilogPortStyling=\"yes\""));
        assert!(xml.contains("verilogAllUpperKeywords=\"yes\""));
        let parsed = Config::from_xml(&xml);
        assert!(!parsed.verilog_track_preprocessor);
        assert!(!parsed.verilog_update_preprocessor);
        assert!(parsed.verilog_port_styling);
        assert!(parsed.verilog_allupper_keywords);
    }

    #[test]
    fn pascal_and_haskell_lexer_options_roundtrip_json_and_xml() {
        let c = Config::default();
        assert!(c.pascal_smart_highlighting);
        assert!(c.haskell_allow_hash);
        assert!(c.haskell_allow_quotes);
        assert!(!c.haskell_allow_questionmark);
        assert!(c.haskell_highlight_safe);
        assert!(c.haskell_cpp);
        let missing: Config = serde_json::from_str("{}").unwrap();
        assert!(missing.pascal_smart_highlighting);
        assert!(missing.haskell_allow_hash);
        assert!(missing.haskell_allow_quotes);
        assert!(!missing.haskell_allow_questionmark);
        assert!(missing.haskell_highlight_safe);
        assert!(missing.haskell_cpp);

        let c = Config {
            pascal_smart_highlighting: false,
            haskell_allow_hash: false,
            haskell_allow_quotes: false,
            haskell_allow_questionmark: true,
            haskell_highlight_safe: false,
            haskell_cpp: false,
            ..Config::default()
        };
        let json = serde_json::to_string(&c).unwrap();
        let round: Config = serde_json::from_str(&json).unwrap();
        assert!(!round.pascal_smart_highlighting);
        assert!(!round.haskell_allow_hash);
        assert!(!round.haskell_allow_quotes);
        assert!(round.haskell_allow_questionmark);
        assert!(!round.haskell_highlight_safe);
        assert!(!round.haskell_cpp);

        let xml = c.to_xml();
        assert!(xml.contains("pascalSmartHighlighting=\"no\""));
        assert!(xml.contains("haskellAllowHash=\"no\""));
        assert!(xml.contains("haskellAllowQuotes=\"no\""));
        assert!(xml.contains("haskellAllowQuestionmark=\"yes\""));
        assert!(xml.contains("haskellImportSafe=\"no\""));
        assert!(xml.contains("haskellCpp=\"no\""));
        let parsed = Config::from_xml(&xml);
        assert!(!parsed.pascal_smart_highlighting);
        assert!(!parsed.haskell_allow_hash);
        assert!(!parsed.haskell_allow_quotes);
        assert!(parsed.haskell_allow_questionmark);
        assert!(!parsed.haskell_highlight_safe);
        assert!(!parsed.haskell_cpp);

        let defaults = Config::default().to_xml();
        assert!(defaults.contains("pascalSmartHighlighting=\"yes\""));
        assert!(defaults.contains("haskellAllowHash=\"yes\""));
        assert!(defaults.contains("haskellAllowQuotes=\"yes\""));
        assert!(defaults.contains("haskellAllowQuestionmark=\"no\""));
        assert!(defaults.contains("haskellImportSafe=\"yes\""));
        assert!(defaults.contains("haskellCpp=\"yes\""));
    }

    #[test]
    fn schema4_disables_previously_unapplied_markdown_preview() {
        let c: Config =
            serde_json::from_str(r#"{"schema_version":4,"show_markdown_preview":true}"#).unwrap();
        let c = c.migrate();
        assert!(!c.show_markdown_preview);
        assert_eq!(c.schema_version, CONFIG_SCHEMA_VERSION);
        assert!(!Config::default().show_markdown_preview);
    }

    #[test]
    fn schema4_migrates_legacy_default_dir_to_user_defined() {
        let c: Config =
            serde_json::from_str(r#"{"schema_version":3,"default_dir":"/work"}"#).unwrap();
        let c = c.migrate();
        assert_eq!(c.open_save_dir, OpenSaveDirMode::UserDefined);
        assert_eq!(c.schema_version, CONFIG_SCHEMA_VERSION);
        let empty: Config = serde_json::from_str(r#"{"schema_version":3}"#).unwrap();
        assert_eq!(
            empty.migrate().open_save_dir,
            OpenSaveDirMode::FollowCurrent
        );
    }

    #[test]
    fn xml_text_entities_are_decoded_and_hide_line_highlight_is_honored() {
        let xml = "<NotepadPlus><GUIConfigs>\
            <GUIConfig name=\"uriCustomizedSchemes\">git:// a&amp;b</GUIConfig>\
            <GUIConfig name=\"ScintillaPrimaryView\" currentLineHilitingShow=\"hide\" currentLineIndicator=\"2\" />\
            </GUIConfigs></NotepadPlus>";
        let parsed = Config::from_xml(xml);
        assert_eq!(parsed.uri_customized_schemes, "git:// a&b");
        assert_eq!(parsed.highlight_active_line, HighlightActiveLineMode::None);
        let show = Config::from_xml(
            "<NotepadPlus><GUIConfigs><GUIConfig name=\"ScintillaPrimaryView\" currentLineHilitingShow=\"show\" /></GUIConfigs></NotepadPlus>",
        );
        assert_eq!(
            show.highlight_active_line,
            HighlightActiveLineMode::Highlight
        );
    }

    #[test]
    fn print_settings_are_sanitized_on_load_and_render() {
        let c: Config = serde_json::from_str(
            r#"{"print_settings":{"font_size":0,"margin_top":-5,"margin_left":999}}"#,
        )
        .unwrap();
        let c = c.migrate();
        assert_eq!(c.print_settings.font_size, 6);
        assert_eq!(c.print_settings.margin_top, 10);
        assert_eq!(c.print_settings.margin_left, 150);
        let pdf = crate::pdf::text_to_pdf(
            "hello\n",
            "t",
            Some(&crate::pdf::PrintSettings {
                font_size: 0,
                margin_top: 0,
                ..Default::default()
            }),
        );
        assert!(pdf.starts_with(b"%PDF"));
    }

    #[test]
    fn serde_defaults_match_config_default() {
        let parsed: Config = serde_json::from_str("{}").unwrap();
        let default = Config::default();
        assert_eq!(parsed.auto_close_brackets, default.auto_close_brackets);
        assert_eq!(
            parsed.auto_close_parentheses,
            default.auto_close_parentheses
        );
        assert_eq!(
            parsed.auto_close_square_brackets,
            default.auto_close_square_brackets
        );
        assert_eq!(parsed.auto_close_braces, default.auto_close_braces);
        assert_eq!(
            parsed.scroll_beyond_last_line,
            default.scroll_beyond_last_line
        );
        assert_eq!(parsed.show_wrap_marker, default.show_wrap_marker);
        assert_eq!(
            parsed.editing_right_click_keeps_selection,
            default.editing_right_click_keeps_selection
        );
        assert_eq!(
            parsed.editing_line_cut_copy_without_selection,
            default.editing_line_cut_copy_without_selection
        );
        assert_eq!(
            parsed.auto_completion_min_chars,
            default.auto_completion_min_chars
        );
        assert_eq!(parsed.check_history_files, default.check_history_files);
        assert_eq!(parsed.backslash_escape_sql, default.backslash_escape_sql);
        assert_eq!(parsed.vb_multiline_strings, default.vb_multiline_strings);
        assert!(!default.vb_multiline_strings);
    }

    #[test]
    fn change_history_mode_roundtrips_all_four_states_and_bing_maps() {
        for (margin, indicator, mode) in [
            (false, false, "0"),
            (true, false, "1"),
            (false, true, "2"),
            (true, true, "3"),
        ] {
            let c = Config {
                show_change_history_margin: margin,
                show_change_history_indicator: indicator,
                search_engine: SearchEngineChoice::Bing,
                ..Config::default()
            };
            let xml = c.to_xml();
            assert!(xml.contains(&format!("isChangeHistoryEnabled=\"{mode}\"")));
            assert!(xml.contains("searchEngineChoice=\"3\""));
            let p = Config::from_xml(&xml);
            assert_eq!(p.show_change_history_margin, margin);
            assert_eq!(p.show_change_history_indicator, indicator);
            assert_eq!(p.search_engine, SearchEngineChoice::Bing);
        }
    }
    #[test]
    fn large_file_policy_follows_threshold_and_allow_flags() {
        let mut c = Config::default();
        let threshold = c.large_file_size_mb as u64 * 1024 * 1024;
        assert!(!c.is_large_file_size(threshold - 1));
        assert!(c.is_large_file_size(threshold));
        let small = c.large_file_policy_for(threshold - 1);
        assert_eq!(small, LargeFilePolicy::unrestricted());
        let large = c.large_file_policy_for(threshold);
        assert!(!large.styling_allowed);
        assert!(!large.word_wrap_allowed);
        assert!(!large.auto_completion_allowed);
        assert!(!large.brace_match_allowed);
        assert!(!large.smart_highlight_allowed);
        assert!(!large.clickable_link_allowed);

        c.large_file_deactivate_word_wrap = false;
        c.large_file_allow_autocompletion = true;
        c.large_file_allow_brace_match = true;
        c.large_file_allow_smart_highlight = true;
        c.large_file_allow_clickable_link = true;
        let allowed = c.large_file_policy_for(threshold);
        assert!(!allowed.styling_allowed);
        assert!(allowed.word_wrap_allowed);
        assert!(allowed.auto_completion_allowed);
        assert!(allowed.brace_match_allowed);
        assert!(allowed.smart_highlight_allowed);
        assert!(allowed.clickable_link_allowed);

        c.large_file_restriction = false;
        assert!(!c.is_large_file_size(u64::MAX));
        assert_eq!(
            c.large_file_policy_for(u64::MAX),
            LargeFilePolicy::unrestricted()
        );

        let mut huge = Config::default();
        let threshold = (i32::MAX as u64) - (1 << 20);
        assert!(!huge.needs_huge_file_warning(threshold));
        assert!(huge.needs_huge_file_warning(i32::MAX as u64));
        huge.large_file_suppress_2gb_warning = true;
        assert!(!huge.needs_huge_file_warning(u64::MAX));
    }

    #[test]
    fn xml_find_history_options_roundtrip() {
        let c = Config {
            fif_recursive: false,
            fif_include_hidden: true,
            ..Config::default()
        };
        let xml = c.to_xml();
        assert!(xml.contains(
            "<FindHistory fifRecuisive=\"no\" fifInHiddenFolder=\"yes\" fifProjectPanel1=\"no\" fifProjectPanel2=\"no\" fifProjectPanel3=\"no\" bookmarkLine=\"no\" purge=\"no\" />"
        ));
        let p = Config::from_xml(&xml);
        assert!(!p.fif_recursive);
        assert!(p.fif_include_hidden);
        let legacy = Config::from_xml("<NotepadPlus><FindHistory /></NotepadPlus>");
        assert!(legacy.fif_recursive);
        assert!(!legacy.fif_include_hidden);
    }

    #[test]
    fn search_marker_options_roundtrip_xml_and_json() {
        let c = Config {
            mark_bookmark_line: true,
            mark_purge_before_search: true,
            fif_purge_before_every_search: true,
            ..Config::default()
        };
        let xml = c.to_xml();
        assert!(xml.contains(
            "<GUIConfig name=\"FinderConfig\" wrappedLines=\"no\" purgeBeforeEverySearch=\"yes\""
        ));
        assert!(xml.contains("bookmarkLine=\"yes\" purge=\"yes\" />"));
        let p = Config::from_xml(&xml);
        assert!(p.mark_bookmark_line);
        assert!(p.mark_purge_before_search);
        assert!(p.fif_purge_before_every_search);

        let json = serde_json::to_string(&c).unwrap();
        assert!(json.contains("\"mark_bookmark_line\":true"));
        assert!(json.contains("\"mark_purge_before_search\":true"));
        assert!(json.contains("\"fif_purge_before_every_search\":true"));
        let q: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(q, c);

        // Older config files without these keys default to off (upstream
        // defaults for bookmarkLine / purge / purgeBeforeEverySearch).
        let legacy_xml = Config::from_xml(
            "<NotepadPlus><GUIConfigs><GUIConfig name=\"FinderConfig\" /></GUIConfigs><FindHistory /></NotepadPlus>",
        );
        assert!(!legacy_xml.mark_bookmark_line);
        assert!(!legacy_xml.mark_purge_before_search);
        assert!(!legacy_xml.fif_purge_before_every_search);
        let legacy_json: Config = serde_json::from_str("{}").unwrap();
        assert!(!legacy_json.mark_bookmark_line);
        assert!(!legacy_json.mark_purge_before_search);
        assert!(!legacy_json.fif_purge_before_every_search);
    }

    #[test]
    fn xml_project_panels_and_fif_projects_roundtrip() {
        let c = Config {
            project_panel_workspaces: [
                "/tmp/p1.xml".to_string(),
                "/tmp/p2 & p3.xml".to_string(),
                String::new(),
            ],
            fif_project_panels: [true, false, true],
            ..Config::default()
        };
        let xml = c.to_xml();
        assert!(xml.contains(
            "<FindHistory fifRecuisive=\"yes\" fifInHiddenFolder=\"no\" fifProjectPanel1=\"yes\" fifProjectPanel2=\"no\" fifProjectPanel3=\"yes\" bookmarkLine=\"no\" purge=\"no\" />"
        ));
        assert!(xml.contains("<ProjectPanels>"));
        assert!(xml.contains("<ProjectPanel id=\"1\" workSpaceFile=\"/tmp/p2 &amp; p3.xml\" />"));
        let p = Config::from_xml(&xml);
        assert_eq!(p.project_panel_workspaces, c.project_panel_workspaces);
        assert_eq!(p.fif_project_panels, [true, false, true]);
        let legacy = Config::from_xml("<NotepadPlus><FindHistory /></NotepadPlus>");
        assert_eq!(legacy.fif_project_panels, [false, false, false]);
        assert_eq!(
            legacy.project_panel_workspaces,
            c.project_panel_workspaces.map(|_| String::new())
        );
    }

    #[test]
    fn langs_xml_roundtrip_language_indents() {
        let mut c = Config::default();
        c.language_indents.insert(
            "python".to_string(),
            LanguageIndent {
                tab_width: 2,
                use_spaces: true,
                inherit_global: false,
            },
        );
        c.language_indents.insert(
            "cpp".to_string(),
            LanguageIndent {
                tab_width: 8,
                use_spaces: false,
                inherit_global: false,
            },
        );
        let xml = c
            .export_langs_xml(crate::language::embedded_langs_xml())
            .unwrap();
        assert!(xml.contains("tabSettings=\"130\""), "python 2 spaces");
        assert!(xml.contains("tabSettings=\"8\""), "cpp 8 tabs");
        // yaml has no override -> keep the embedded model default (4 spaces).
        assert!(xml.contains("tabSettings=\"132\""), "yaml model default");
        let mut imported = Config::default();
        let count = imported.import_langs_xml(&xml);
        assert_eq!(count, 2);
        assert_eq!(imported.language_indents, c.language_indents);
        assert_eq!(imported.indentation_for("python"), (2, true));
        assert_eq!(imported.indentation_for("cpp"), (8, false));
        assert_eq!(imported.indentation_for("rust"), (4, false));

        let mut empty = Config::default();
        assert_eq!(
            empty.import_langs_xml("<NotepadPlus><Languages /></NotepadPlus>"),
            0
        );
        assert!(empty.language_indents.is_empty());

        // Explicit tabSettings="0" on python keeps inheriting global.
        let mut reset = Config::default();
        let count = reset.import_langs_xml(
            r##"<NotepadPlus><Languages><Language name="python" tabSettings="0" /></Languages></NotepadPlus>"##,
        );
        assert_eq!(count, 1);
        assert!(reset.language_indents["python"].inherit_global);
        assert_eq!(reset.indentation_for("python"), (4, false));
        let exported = reset
            .export_langs_xml(crate::language::embedded_langs_xml())
            .unwrap();
        assert!(exported.contains("tabSettings=\"0\""));
        let mut round = Config::default();
        round.import_langs_xml(&exported);
        assert_eq!(round.indentation_for("python"), (4, false));
        assert!(round.export_langs_xml("<NotepadPlus><Languages>").is_err());
    }

    #[test]
    fn langs_xml_merge_keeps_config_overrides_and_reads_non_utf8() {
        let xml = r##"<NotepadPlus><Languages>
<Language name="python" tabSettings="130" />
<Language name="cpp" tabSettings="8" />
</Languages></NotepadPlus>"##;
        let mut c = Config::default();
        c.language_indents.insert(
            "python".to_string(),
            LanguageIndent {
                tab_width: 6,
                use_spaces: true,
                inherit_global: false,
            },
        );
        let added = c.merge_langs_xml(xml);
        assert_eq!(added, 1);
        assert_eq!(c.indentation_for("python"), (6, true));
        assert_eq!(c.indentation_for("cpp"), (8, false));

        let dir = std::env::temp_dir().join(format!("npp-langs-enc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("langs.xml");
        // UTF-16 LE with BOM.
        let text = "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n<NotepadPlus><Languages><Language name=\"rust\" tabSettings=\"130\" /></Languages></NotepadPlus>";
        let mut bytes = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        fs::write(&path, bytes).unwrap();
        let mut config = Config::default();
        config.language_indents.insert(
            "rust".to_string(),
            LanguageIndent {
                tab_width: 2,
                use_spaces: true,
                inherit_global: false,
            },
        );
        config.save_langs_xml_to(&path).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\" ?>"));
        assert!(saved.contains("tabSettings=\"130\""));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn langs_xml_file_roundtrip_preserves_custom_document() {
        let dir = std::env::temp_dir().join(format!("npp-langs-xml-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("langs.xml");
        let custom = r##"<?xml version="1.0" encoding="UTF-8" ?>
<NotepadPlus>
  <Languages>
    <Language name="rust" ext="rs" commentLine="//">
      <Keywords name="instre1">fn let</Keywords>
    </Language>
  </Languages>
</NotepadPlus>
"##;
        fs::write(&path, custom).unwrap();
        let mut c = Config::default();
        c.language_indents.insert(
            "rust".to_string(),
            LanguageIndent {
                tab_width: 2,
                use_spaces: true,
                inherit_global: false,
            },
        );
        c.save_langs_xml_to(&path).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("tabSettings=\"130\""), "{saved}");
        assert!(saved.contains("fn let"), "{saved}");
        let mut imported = Config::default();
        imported.import_langs_xml(&saved);
        assert_eq!(imported.indentation_for("rust"), (2, true));

        Config::default().save_langs_xml_to(&path).unwrap();
        let reset = fs::read_to_string(&path).unwrap();
        assert!(reset.contains("tabSettings=\"0\""), "{reset}");
        let mut imported = Config::default();
        imported.import_langs_xml(&reset);
        assert!(imported.language_indents.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn xml_tags_folder_excluded_and_print_roundtrip() {
        let c = Config {
            tag_match_highlight: false,
            tag_attr_highlight: false,
            highlight_non_html_zone: true,
            folder_style: FolderStyle::Circle,
            excluded_languages: vec!["html".to_string(), "cpp".to_string()],
            print_settings: crate::pdf::PrintSettings {
                paper: crate::pdf::PaperSize::A4,
                margin_top: 20,
                margin_bottom: 25,
                margin_left: 30,
                margin_right: 35,
                font_size: 10,
                line_numbers: false,
                form_feed_page_break: true,
                print_option: 2,
                header_left: "$(FULL_CURRENT_PATH)".to_string(),
                header_middle: "mid & more <tag> \"q\"".to_string(),
                header_right: "$(LONG_DATE) $(TIME)".to_string(),
                footer_left: String::new(),
                footer_middle: "-$(CURRENT_PRINTING_PAGE)-".to_string(),
                footer_right: "end".to_string(),
                header_font_name: "IBMPC".to_string(),
                header_font_style: 1,
                header_font_size: 8,
                footer_font_name: String::new(),
                footer_font_style: 0,
                footer_font_size: 9,
            },
            ..Config::default()
        };
        let xml = c.to_xml();
        assert!(xml.contains("folderMarkStyle=\"circle\""));
        assert!(xml.contains("name=\"TagsMatchHighLight\" TagAttrHighLight=\"no\" HighLightNonHtmlZone=\"yes\">no</GUIConfig>"));
        // html = lang index 8 (gr1 bit 0), cpp = index 3 (gr0 bit 3).
        assert!(xml.contains("name=\"langsExcluded\" gr0=\"8\" gr1=\"1\""));
        assert!(xml.contains(
            "name=\"Print\" lineNumber=\"no\" formFeedPageBreak=\"yes\" printOption=\"2\""
        ));
        assert!(xml.contains("headerLeft=\"$(FULL_CURRENT_PATH)\""));
        assert!(xml.contains("headerMiddle=\"mid &amp; more &lt;tag&gt; &quot;q&quot;\""));
        assert!(
            xml.contains("margeLeft=\"30\" margeRight=\"35\" margeTop=\"20\" margeBottom=\"25\"")
        );
        assert!(!xml.contains("paper="));
        assert!(!xml.contains("fontSize="));
        // Older config.xml / config.json without Print attributes use the
        // upstream defaults (line numbers on, colour-on-white mode 3).
        let legacy = Config::from_xml(
            "<NotepadPlus><GUIConfigs><GUIConfig name=\"Print\" margeLeft=\"20\" /></GUIConfigs></NotepadPlus>",
        );
        assert!(legacy.print_settings.line_numbers);
        assert_eq!(legacy.print_settings.print_option, 3);
        assert!(!legacy.print_settings.form_feed_page_break);
        assert_eq!(legacy.print_settings.margin_left, 20);
        let legacy_json: Config =
            serde_json::from_str(r#"{"print_settings":{"margin_top":30}}"#).unwrap();
        assert!(legacy_json.print_settings.line_numbers);
        assert_eq!(legacy_json.print_settings.print_option, 3);
        assert_eq!(legacy_json.print_settings.margin_top, 30);
        let p = Config::from_xml(&xml);
        assert!(!p.tag_match_highlight);
        assert!(!p.tag_attr_highlight);
        assert!(p.highlight_non_html_zone);
        assert_eq!(p.folder_style, FolderStyle::Circle);
        assert_eq!(p.excluded_languages, vec!["cpp", "html"]);
        assert_eq!(p.print_settings, c.print_settings);
    }
}
