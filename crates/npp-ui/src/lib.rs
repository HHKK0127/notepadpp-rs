//! GPUI user interface for the Notepad++ Rust port.

pub mod app;
pub mod components;
pub mod editor_view;
pub mod fonts;
pub mod helpers;
pub mod macros;
pub mod markdown_preview;
pub mod oklab;
mod rich_clipboard;
pub mod syntax;
pub mod text_input;
pub mod theme;

pub use app::{LaunchOptions, NotepadApp, run, run_with_options};
