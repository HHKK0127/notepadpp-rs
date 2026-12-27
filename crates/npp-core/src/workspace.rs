//! Workspace (project) file format and persistence.
//!
//! A workspace is a `.npp-work` file that records the open tabs, active tab,
//! cursor positions and window layout. It extends the session model so a
//! workspace can be saved and reopened across editing sessions.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::session::{Session, SessionTab};

/// One saved workspace.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    /// Optional workspace name (displayed in the window title).
    pub name: String,
    /// The tabs open in this workspace.
    pub tabs: Vec<SessionTab>,
    pub active: usize,
    pub split_open: bool,
    pub secondary: usize,
}

impl Workspace {
    /// Create a workspace from a session snapshot.
    pub fn from_session(session: &Session, name: &str) -> Self {
        Self {
            name: name.to_string(),
            tabs: session.tabs.clone(),
            active: session.active,
            split_open: session.split_open,
            secondary: session.secondary,
        }
    }

    /// Convert back to a session.
    pub fn to_session(&self) -> Session {
        Session {
            tabs: self.tabs.clone(),
            active: self.active,
            split_open: self.split_open,
            secondary: self.secondary,
            saved_at: 0,
        }
    }

    /// File extension for workspace files.
    pub const EXT: &str = "npp-work";

    /// Default directory for recent workspaces.
    pub fn workspaces_dir() -> PathBuf {
        Config::config_dir().join("workspaces")
    }

    /// Save this workspace to a file, updating the recent list.
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        crate::atomic::atomic_write_private_str(path, &text)?;
        // Update recent workspaces.
        let path_str = path.to_string_lossy().into_owned();
        let mut config = Config::load();
        config.push_recent_workspace(&path_str);
        let _ = config.save();
        Ok(())
    }

    /// Load a workspace from a file.
    pub fn load_from(path: &Path) -> io::Result<Self> {
        let text = fs::read_to_string(path)?;
        serde_json::from_str(&text)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }
}

/// Default workspace file name.
pub fn default_workspace_path(name: &str) -> PathBuf {
    let mut p = Workspace::workspaces_dir();
    p.push(format!("{}.{}", name, Workspace::EXT));
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_roundtrip() {
        let dir = std::env::temp_dir().join(format!("npp-ws-{}", std::process::id()));
        let path = dir.join("test.npp-work");
        let ws = Workspace {
            name: "test".to_string(),
            tabs: vec![
                SessionTab::from_file("/tmp/a.txt"),
                SessionTab::from_text("hello\nworld"),
            ],
            active: 0,
            split_open: false,
            secondary: 0,
        };
        ws.save_to(&path).unwrap();
        let loaded = Workspace::load_from(&path).unwrap();
        assert_eq!(loaded, ws);
        let session = loaded.to_session();
        assert_eq!(session.tabs.len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }
}
