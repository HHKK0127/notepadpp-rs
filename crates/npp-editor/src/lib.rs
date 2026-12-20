//! Editing model for the Notepad++ Rust port.
//!
//! This crate is GUI-independent: it owns the text buffer, cursor/selection,
//! and undo/redo. It plays the role that Scintilla's document model plays in
//! Notepad++ (`scintilla/src/Document.cxx`, `Selection.cxx`, `UndoHistory.cxx`).

pub mod editor;

pub use editor::{EditorState, MacroStep, Motion};
