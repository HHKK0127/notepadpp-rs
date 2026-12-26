//! Action definitions, menu commands and key bindings.

use crate::editor_view;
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
        KeyBinding::new(kb("zoom_in", "ctrl-plus"), editor_view::ZoomIn, None),
        KeyBinding::new(kb("zoom_out", "ctrl-minus"), editor_view::ZoomOut, None),
        KeyBinding::new(kb("zoom_reset", "ctrl-0"), editor_view::ZoomReset, None),
        KeyBinding::new(kb("toggle_split", "ctrl-backslash"), ToggleSplit, None),
    ]);
}
