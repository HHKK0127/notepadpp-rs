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
            ("menu.plugins", "Plugins"),
            ("menu.window", "Window"),
            ("menu.help", "?"),
            ("dialog.settings", "Settings"),
            ("dialog.column_editor", "Column Editor"),
            ("dialog.compare", "Compare Documents"),
            ("dialog.go_to_line", "Go to line:"),
            ("dialog.save_changes", "Save changes before closing?"),
            ("button.apply", "Apply"),
            ("button.cancel", "Cancel"),
            ("button.close", "Close"),
            ("button.insert", "Insert"),
            ("button.reset", "Reset"),
            ("button.save", "Save"),
            ("button.dont_save", "Don't Save"),
            ("button.go", "Go"),
            ("find.title", "Find"),
            ("find.replace", "Replace"),
            ("panel.function_list", "Function List"),
            ("status.no_macro", "No macro recorded"),
            ("status.need_two_tabs", "Compare: need at least two tabs"),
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
