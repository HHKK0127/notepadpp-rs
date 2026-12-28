//! Action definitions, menu commands and key bindings.

use crate::editor_view;
use crate::text_input;
use gpui::{App, KeyBinding, actions};
use npp_core::{Encoding, Eol, Language};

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
        ProjectMoveUp,
        ProjectMoveDown,
        ProjectRename,
        ProjectRemove,
    ]
);

pub const REBINDABLE_KEYS: &[(&str, &str, &str)] = &[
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

#[derive(Clone, PartialEq, Eq)]
pub enum MenuCommand {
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
    /// Hover/click target that opens the Recent Files submenu.
    RecentSubmenu,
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
    /// Search the current selection/word on the configured search engine.
    SearchOnInternet,
    /// Insert the configured date/time string.
    InsertDateTime,
    /// Open a folder in the tree panel.
    OpenFolder,
    /// Toggle the folder tree panel.
    ToggleFolderPanel,
    /// Toggle Project Panel 1/2/3 (0-based index).
    ToggleProjectPanel(usize),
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
    /// Show the function parameter hint at the caret.
    FunctionParametersHint,
    /// Show the previous overload in the active hint.
    FunctionParametersPrevHint,
    /// Show the next overload in the active hint.
    FunctionParametersNextHint,
    MacroRecord,
    MacroPlay,
    Compare,
    Settings,
    Eol(Eol),
    Encoding(Encoding),
    Language(Language),
    /// First-letter group row in the compact Language menu.
    LanguageGroup(char),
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HistoryKind {
    Find,
    Replace,
}

pub fn register_key_bindings(cx: &mut App, overrides: &std::collections::HashMap<String, String>) {
    let kb = |id: &str, default: &'static str| -> &'static str {
        match overrides.get(id) {
            Some(key) => {
                let static_key = crate::helpers::cache_key(key.clone());
                if gpui::Keystroke::parse(static_key).is_ok() {
                    static_key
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
        KeyBinding::new(kb("find", "ctrl-f"), OpenFind, None),
        KeyBinding::new(kb("find_next", "f3"), FindNext, None),
        KeyBinding::new(kb("find_prev", "shift-f3"), FindPrev, None),
        KeyBinding::new(kb("replace", "ctrl-h"), OpenReplace, None),
        KeyBinding::new(kb("find_in_files", "ctrl-shift-f"), OpenFindInFiles, None),
        KeyBinding::new(kb("goto", "ctrl-g"), OpenGoToLine, None),
        KeyBinding::new(kb("settings", "ctrl-,"), OpenSettings, None),
        KeyBinding::new(kb("split", "ctrl-\\"), ToggleSplit, None),
        KeyBinding::new(kb("outline", "ctrl-shift-o"), ToggleOutline, None),
        KeyBinding::new(kb("document_map", "ctrl-shift-m"), ToggleDocumentMap, None),
        KeyBinding::new(kb("column_editor", "alt-c"), OpenColumnEditor, None),
        KeyBinding::new(kb("macro_record", "ctrl-shift-r"), MacroRecord, None),
        KeyBinding::new(kb("macro_play", "ctrl-shift-p"), MacroPlay, None),
        KeyBinding::new(kb("compare", "alt-d"), CompareFiles, None),
        // EditorView-level actions (not rebindable, with fixed defaults)
        KeyBinding::new(kb("next_tab", "ctrl-tab"), NextTab, None),
        KeyBinding::new(kb("prev_tab", "ctrl-shift-tab"), PrevTab, None),
        KeyBinding::new(kb("select_all", "ctrl-a"), editor_view::SelectAll, None),
        KeyBinding::new(kb("undo", "ctrl-z"), editor_view::Undo, None),
        KeyBinding::new(kb("redo", "ctrl-y"), editor_view::Redo, None),
        KeyBinding::new(kb("cut", "ctrl-x"), editor_view::Cut, None),
        KeyBinding::new(kb("copy", "ctrl-c"), editor_view::Copy, None),
        KeyBinding::new(kb("paste", "ctrl-v"), editor_view::Paste, None),
        KeyBinding::new(
            kb("duplicate_line", "ctrl-d"),
            editor_view::DuplicateLine,
            None,
        ),
        KeyBinding::new(kb("delete_line", "ctrl-l"), editor_view::DeleteLine, None),
        KeyBinding::new(
            kb("move_line_up", "ctrl-shift-up"),
            editor_view::MoveLineUp,
            None,
        ),
        KeyBinding::new(
            kb("move_line_down", "ctrl-shift-down"),
            editor_view::MoveLineDown,
            None,
        ),
        KeyBinding::new("ctrl-=", editor_view::ZoomIn, None),
        KeyBinding::new("ctrl-+", editor_view::ZoomIn, None),
        KeyBinding::new("ctrl--", editor_view::ZoomOut, None),
        KeyBinding::new("ctrl-0", editor_view::ZoomReset, None),
        KeyBinding::new(kb("toggle_split", "ctrl-backslash"), ToggleSplit, None),
        // ---- fixed editor keys (arrows, editing keys, navigation) ----------
        KeyBinding::new("backspace", editor_view::Backspace, None),
        KeyBinding::new("delete", editor_view::Delete, None),
        KeyBinding::new("enter", editor_view::Enter, None),
        KeyBinding::new("tab", editor_view::Tab, None),
        KeyBinding::new("shift-tab", editor_view::Unindent, None),
        KeyBinding::new("left", editor_view::Left, None),
        KeyBinding::new("right", editor_view::Right, None),
        KeyBinding::new("up", editor_view::Up, None),
        KeyBinding::new("down", editor_view::Down, None),
        KeyBinding::new("home", editor_view::Home, None),
        KeyBinding::new("end", editor_view::End, None),
        KeyBinding::new("shift-left", editor_view::SelectLeft, None),
        KeyBinding::new("shift-right", editor_view::SelectRight, None),
        KeyBinding::new("shift-up", editor_view::SelectUp, None),
        KeyBinding::new("shift-down", editor_view::SelectDown, None),
        KeyBinding::new("shift-home", editor_view::SelectHome, None),
        KeyBinding::new("shift-end", editor_view::SelectEnd, None),
        KeyBinding::new("ctrl-home", editor_view::DocStart, None),
        KeyBinding::new("ctrl-end", editor_view::DocEnd, None),
        KeyBinding::new("ctrl-shift-home", editor_view::SelectDocStart, None),
        KeyBinding::new("ctrl-shift-end", editor_view::SelectDocEnd, None),
        KeyBinding::new("ctrl-left", editor_view::WordLeft, None),
        KeyBinding::new("ctrl-right", editor_view::WordRight, None),
        KeyBinding::new("ctrl-shift-left", editor_view::SelectWordLeft, None),
        KeyBinding::new("ctrl-shift-right", editor_view::SelectWordRight, None),
        KeyBinding::new("ctrl-pageup", PrevTab, None),
        KeyBinding::new("ctrl-pagedown", NextTab, None),
        KeyBinding::new("pageup", editor_view::PageUp, None),
        KeyBinding::new("pagedown", editor_view::PageDown, None),
        KeyBinding::new("shift-pageup", editor_view::SelectPageUp, None),
        KeyBinding::new("shift-pagedown", editor_view::SelectPageDown, None),
        KeyBinding::new("ctrl-b", editor_view::MatchBracket, None),
        // Escape dismisses editor popups first, then falls back to ClosePanel.
        KeyBinding::new("escape", editor_view::DismissCompletion, Some("Editor")),
        KeyBinding::new("escape", ClosePanel, None),
        // Text input controls (find/replace/rename/settings/...).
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
        KeyBinding::new("ctrl-alt-f", editor_view::ToggleFold, None),
        KeyBinding::new("alt-0", editor_view::FoldAll, None),
        KeyBinding::new("alt-shift-0", editor_view::UnfoldAll, None),
        KeyBinding::new("ctrl-alt-down", editor_view::AddCaretBelow, None),
        KeyBinding::new("ctrl-alt-up", editor_view::AddCaretAbove, None),
        KeyBinding::new("ctrl-f2", editor_view::ToggleBookmark, None),
        KeyBinding::new("f2", editor_view::NextBookmark, None),
        KeyBinding::new("shift-f2", editor_view::PrevBookmark, None),
        KeyBinding::new("ctrl-shift-space", editor_view::FunctionCallTip, None),
        KeyBinding::new("alt-up", editor_view::FunctionCallTipPrev, None),
        KeyBinding::new("alt-down", editor_view::FunctionCallTipNext, None),
        KeyBinding::new("alt-p", editor_view::TogglePreview, None),
        KeyBinding::new("ctrl-shift-z", editor_view::Redo, None),
        KeyBinding::new("alt-left", NavigateBack, None),
        KeyBinding::new("alt-right", NavigateForward, None),
        // Project Panel tree shortcuts (upstream TreeView key handling).
        KeyBinding::new("ctrl-up", ProjectMoveUp, Some("ProjectPanel")),
        KeyBinding::new("ctrl-down", ProjectMoveDown, Some("ProjectPanel")),
        KeyBinding::new("f2", ProjectRename, Some("ProjectPanel")),
        KeyBinding::new("delete", ProjectRemove, Some("ProjectPanel")),
    ]);
}
