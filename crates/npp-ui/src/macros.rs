//! Named macros persisted to `~/.config/notepadpp-rs/macros.json`.
//!
//! Port of Notepad++'s "Macro" menu (save / manage / play named macros).
//! Upstream reference: `PowerEditor/src/Notepad_plus.cpp` (macro handling).

use std::path::PathBuf;

use npp_core::Config;
use npp_editor::MacroStep;
use serde::{Deserialize, Serialize};

/// A saved macro: a name and its recorded steps.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NamedMacro {
    pub name: String,
    pub steps: Vec<MacroStep>,
}

/// Path of the macro store (`$XDG_CONFIG_HOME/notepadpp-rs/macros.json`).
pub fn macros_path() -> PathBuf {
    Config::config_dir().join("macros.json")
}

/// Load all saved macros (empty when the file is missing or unreadable).
pub fn load() -> Vec<NamedMacro> {
    let Ok(text) = std::fs::read_to_string(macros_path()) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// Persist the macros, creating the config directory if needed.
pub fn save(macros: &[NamedMacro]) -> std::io::Result<()> {
    let dir = Config::config_dir();
    std::fs::create_dir_all(&dir)?;
    let text = serde_json::to_string_pretty(macros).unwrap_or_else(|_| "[]".to_string());
    npp_core::atomic::atomic_write_private_str(dir.join("macros.json").as_path(), &text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use npp_editor::Motion;

    #[test]
    fn round_trips_macros_json() {
        let macros = vec![NamedMacro {
            name: "indent".to_string(),
            steps: vec![
                MacroStep::Insert("x".to_string()),
                MacroStep::Motion(Motion::Down, false),
                MacroStep::Tab,
            ],
        }];
        let text = serde_json::to_string(&macros).unwrap();
        let back: Vec<NamedMacro> = serde_json::from_str(&text).unwrap();
        assert_eq!(macros, back);
    }
}
