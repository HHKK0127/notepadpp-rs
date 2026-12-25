//! Session persistence (Notepad++'s "Remember last session").
//!
//! Records the open tabs, the active tab, the split-view state and each tab's
//! cursor. Untitled tabs keep their text (bounded) so they survive a restart.

use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config::Config;

/// Text kept for an untitled tab (characters); longer content is truncated.
pub const MAX_UNTITLED_CHARS: usize = 200_000;

/// One saved tab.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionTab {
    /// File path, or `None` for an untitled tab.
    pub path: Option<String>,
    /// Text of an untitled tab (bounded by [`MAX_UNTITLED_CHARS`]).
    pub text: Option<String>,
    pub cursor_line: usize,
    pub cursor_col: usize,
}

impl SessionTab {
    pub fn from_file(path: impl Into<String>) -> Self {
        Self {
            path: Some(path.into()),
            ..Self::default()
        }
    }

    pub fn from_text(text: impl Into<String>) -> Self {
        let text = text.into();
        let text = if text.chars().count() > MAX_UNTITLED_CHARS {
            text.chars().take(MAX_UNTITLED_CHARS).collect()
        } else {
            text
        };
        Self {
            path: None,
            text: Some(text),
            cursor_line: 0,
            cursor_col: 0,
        }
    }
}

/// The saved session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub tabs: Vec<SessionTab>,
    pub active: usize,
    pub split_open: bool,
    pub secondary: usize,
}

impl Session {
    /// `<config_dir>/session.json`.
    pub fn default_path() -> PathBuf {
        Config::config_dir().join("session.json")
    }

    /// Load the session, returning `None` when there is none or it is invalid.
    pub fn load() -> Option<Session> {
        Self::load_from(Self::default_path()).ok()
    }

    pub fn load_from(path: impl AsRef<std::path::Path>) -> io::Result<Session> {
        let text = fs::read_to_string(path)?;
        serde_json::from_str(&text)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
    }

    /// Save the session to the default path.
    pub fn save(&self) -> io::Result<()> {
        self.save_to(Self::default_path())
    }

    pub fn save_to(&self, path: impl AsRef<std::path::Path>) -> io::Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        crate::atomic::atomic_write_private_str(path, &text)?;
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let dir = std::env::temp_dir().join(format!("npp-session-{}", std::process::id()));
        let path = dir.join("session.json");
        let session = Session {
            tabs: vec![
                SessionTab::from_file("/tmp/a.txt"),
                SessionTab {
                    path: None,
                    text: Some("hello".to_string()),
                    cursor_line: 2,
                    cursor_col: 3,
                },
            ],
            active: 1,
            split_open: true,
            secondary: 0,
        };
        session.save_to(&path).unwrap();
        let loaded = Session::load_from(&path).unwrap();
        assert_eq!(loaded, session);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn untitled_text_is_bounded() {
        let long: String = "x".repeat(MAX_UNTITLED_CHARS + 100);
        let tab = SessionTab::from_text(long);
        assert_eq!(tab.text.unwrap().chars().count(), MAX_UNTITLED_CHARS);
    }

    #[test]
    fn missing_file_is_none() {
        assert!(Session::load_from("/no/such/session.json").is_err());
    }
}
