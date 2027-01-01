//! Core document model for the Notepad++ Rust port.
//!
//! Ported concepts (GPL-3.0-or-later, see LICENSE and docs/porting-plan.md):
//! - Encoding detection/conversion: `PowerEditor/src/Utf8_16.{cpp,h}`,
//!   `PowerEditor/src/EncodingMapper.{cpp,h}`
//! - EOL handling: Scintilla EOL modes (`SC_EOL_LF`, `SC_EOL_CR`, `SC_EOL_CRLF`)
//!   as used by Notepad++.
//! - Language detection: `PowerEditor/src/langs.model.xml` (subset for now).

pub mod atomic;
pub mod backup;
pub mod compare;
pub mod config;
pub mod disambiguate;
pub mod doc_id;
pub mod document;
pub mod encoding;
pub mod eol;
pub mod filevars;
pub mod filewatch;
pub mod find;
pub mod fuzzy;
pub mod ipc;
pub mod kana;
pub mod language;
pub mod lexer;
pub mod localization;
pub mod logging;
pub mod oem;
pub mod outline;
pub mod path_codec;
pub mod pdf;
pub mod position;
pub mod project;
pub mod remote;
pub mod session;
pub mod signatures;
pub mod spell;
pub mod style;
pub mod tabmenu;
pub mod tag_match;
pub mod udl;
pub mod updater;
pub mod workspace;

pub use backup::{BackupEntry, BackupManager, BackupRecord};
pub use compare::{DiffKind, DiffLine, diff_counts, diff_lines};
pub use config::Config;
pub use doc_id::new_doc_id;
pub use document::{Document, OriginalFile};
pub use encoding::{CODE_PAGES, CodePageInfo, Encoding};
pub use eol::Eol;
pub use find::{
    Direction, FileFilter, FileMatch, FileReplace, FindError, Match, ReplaceInFilesResult,
    SearchOptions, WalkOptions, find_in_files, find_in_files_filtered,
    find_in_files_filtered_with_options, find_in_files_list,
    replace_in_files_filtered_with_options, replace_in_files_list,
};
pub use language::{LANG_NAMES, Language, LanguageDef, LanguageTable, detect_language};
pub use lexer::{Embedded, LexState, Lexer, Token, TokenKind};
pub use localization::{Localization, available_languages};
pub use logging::LogLevel;
pub use outline::{OutlineEntry, OutlineKind, outline};
pub use session::{Session, SessionTab};
pub use signatures::{
    ApiEnvironment, ApiFile, CallTipText, FunctionOverload, FunctionSignature, call_context_at,
    choose_overload_index, default_environment_for, extract_signatures, find_signature,
    format_call_tip, load_api_file, parse_api_xml, split_params,
};
pub use style::{
    LexerStyle, StyleDef, StyleOverride, StyleTable, UserStyles, active_theme_name, load_theme,
    load_user_styles, save_user_styles, set_active_theme, theme_names,
};
pub use tabmenu::{TabContextMenuItem, load_tab_context_menu, parse_tab_context_menu};
pub use tag_match::{TagMatch, match_tags_at, match_tags_at_for_language};
