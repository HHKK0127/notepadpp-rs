//! Core document model for the Notepad++ Rust port.
//!
//! Ported concepts (GPL-3.0-or-later, see LICENSE and docs/porting-plan.md):
//! - Encoding detection/conversion: `PowerEditor/src/Utf8_16.{cpp,h}`,
//!   `PowerEditor/src/EncodingMapper.{cpp,h}`
//! - EOL handling: Scintilla EOL modes (`SC_EOL_LF`, `SC_EOL_CR`, `SC_EOL_CRLF`)
//!   as used by Notepad++.
//! - Language detection: `PowerEditor/src/langs.model.xml` (subset for now).

pub mod document;
pub mod encoding;
pub mod eol;
pub mod find;
pub mod language;

pub use document::Document;
pub use encoding::Encoding;
pub use eol::Eol;
pub use find::{Direction, FindError, Match, SearchOptions};
pub use language::{Language, detect_language};
