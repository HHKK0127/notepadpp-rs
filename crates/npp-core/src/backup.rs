//! Crash-recovery backups.
//!
//! While a document has unsaved changes, its text is periodically written to a
//! backup file under `<config_dir>/backup/`. On the next start the backups are
//! read back so unsaved work survives a crash. A clean save or close removes
//! the backup.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::Config;

/// A backup file's contents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct BackupFile {
    key: String,
    text: String,
    #[serde(default)]
    saved_at: u64,
    #[serde(default)]
    saved_at_nanos: u64,
}

/// A backup read directly from a `.bak` path, including its save timestamp.
#[derive(Debug, Clone, PartialEq)]
pub struct BackupRecord {
    pub key: String,
    pub text: String,
    /// Milliseconds since the Unix epoch (legacy field).
    pub saved_at: u64,
    /// Nanoseconds since the Unix epoch when available.
    pub saved_at_nanos: u64,
}

fn now_unix() -> (u64, u64) {
    let duration = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    (
        duration.as_millis().min(u64::MAX as u128) as u64,
        duration.as_nanos().min(u64::MAX as u128) as u64,
    )
}

/// One backup on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupEntry {
    /// The original key (a file path, or `untitled-<n>`).
    pub key: String,
    pub path: PathBuf,
}

/// Reads and writes crash-recovery backups.
#[derive(Debug, Clone)]
pub struct BackupManager {
    dir: PathBuf,
}

impl BackupManager {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The default backup directory (`<config_dir>/backup`).
    pub fn new_default() -> Self {
        Self::new(Config::config_dir().join("backup"))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn file(&self, key: &str) -> PathBuf {
        // The sanitized name is for readability; the hash keeps distinct keys
        // (e.g. `/a/b.txt` and `/a_b.txt`) in distinct files.
        self.dir
            .join(format!("{}-{:016x}.bak", sanitize(key), fnv1a(key)))
    }

    /// On-disk path for `key` (whether or not the backup currently exists).
    pub fn path_for_key(&self, key: &str) -> PathBuf {
        self.file(key)
    }

    /// Write (or overwrite) the backup for `key`.
    pub fn write(&self, key: &str, text: &str) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let (saved_at, saved_at_nanos) = now_unix();
        let payload = BackupFile {
            key: key.to_string(),
            text: text.to_string(),
            saved_at,
            saved_at_nanos,
        };
        let json = serde_json::to_string(&payload)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        crate::atomic::atomic_write_private_str(&self.file(key), &json)
    }

    /// Read the backup for `key`, if present. A corrupt backup is an error
    /// (the caller can report it and leave the file for manual recovery).
    pub fn read(&self, key: &str) -> io::Result<Option<String>> {
        match fs::read_to_string(self.file(key)) {
            Ok(raw) => serde_json::from_str::<BackupFile>(&raw)
                .map(|b| Some(b.text))
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Remove the backup for `key` (missing file is not an error).
    pub fn remove(&self, key: &str) -> io::Result<()> {
        match fs::remove_file(self.file(key)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Every `.bak` file path on disk, including corrupt ones.
    pub fn list_paths(&self) -> io::Result<Vec<PathBuf>> {
        let mut out = Vec::new();
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e),
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("bak") {
                out.push(path);
            }
        }
        out.sort();
        Ok(out)
    }

    /// Read a backup directly by its `.bak` path.
    pub fn read_path(&self, path: &Path) -> io::Result<String> {
        let raw = fs::read_to_string(path)?;
        serde_json::from_str::<BackupFile>(&raw)
            .map(|b| b.text)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
    }

    /// Read a backup with its key and save timestamp directly by `.bak` path.
    pub fn read_path_record(&self, path: &Path) -> io::Result<BackupRecord> {
        let raw = fs::read_to_string(path)?;
        serde_json::from_str::<BackupFile>(&raw)
            .map(|b| BackupRecord {
                key: b.key,
                text: b.text,
                saved_at: b.saved_at,
                saved_at_nanos: b.saved_at_nanos,
            })
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
    }

    /// Return the original key stored inside a backup file.
    pub fn read_path_key(&self, path: &Path) -> io::Result<String> {
        self.read_path_record(path).map(|record| record.key)
    }

    /// Remove a backup directly by its `.bak` path.
    pub fn remove_path(&self, path: &Path) -> io::Result<()> {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Every backup on disk.
    pub fn list(&self) -> io::Result<Vec<BackupEntry>> {
        let mut out = Vec::new();
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e),
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("bak") {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(&path)
                && let Ok(file) = serde_json::from_str::<BackupFile>(&raw)
            {
                out.push(BackupEntry {
                    key: file.key,
                    path,
                });
            }
        }
        out.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(out)
    }

    /// Delete every backup (only `.bak` files — leaves user files alone).
    pub fn clear(&self) -> io::Result<()> {
        if let Ok(entries) = fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("bak") {
                    let _ = fs::remove_file(path);
                }
            }
        }
        Ok(())
    }
}

/// FNV-1a 64-bit hash, stable across runs (unlike `DefaultHasher`), so a
/// backup written by one run is found by the next.
fn fnv1a(s: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for b in s.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn sanitize(key: &str) -> String {
    let mut out: String = key
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    // Keep filenames bounded.
    if out.chars().count() > 120 {
        out = out.chars().take(120).collect();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_manager() -> (BackupManager, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "npp-backup-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        (BackupManager::new(&dir), dir)
    }

    #[test]
    fn write_read_remove_roundtrip() {
        let (mgr, dir) = temp_manager();
        assert_eq!(mgr.read("/tmp/a.txt").unwrap(), None);
        mgr.write("/tmp/a.txt", "hello\nworld").unwrap();
        assert_eq!(
            mgr.read("/tmp/a.txt").unwrap().as_deref(),
            Some("hello\nworld")
        );
        let list = mgr.list().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].key, "/tmp/a.txt");
        mgr.remove("/tmp/a.txt").unwrap();
        assert_eq!(mgr.read("/tmp/a.txt").unwrap(), None);
        assert!(mgr.list().unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_backup_is_reported_as_error() {
        let (mgr, dir) = temp_manager();
        mgr.write("/tmp/broken.txt", "data").unwrap();
        let file = mgr.file("/tmp/broken.txt");
        fs::write(&file, "not-json").unwrap();
        let err = mgr.read("/tmp/broken.txt").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn colliding_sanitized_keys_do_not_overwrite() {
        // `/home/a/b.txt` and `/home/a_b.txt` sanitize to the same name; the
        // hash suffix must keep their backups separate.
        let (mgr, dir) = temp_manager();
        mgr.write("/home/a/b.txt", "first").unwrap();
        mgr.write("/home/a_b.txt", "second").unwrap();
        assert_eq!(mgr.read("/home/a/b.txt").unwrap().as_deref(), Some("first"));
        assert_eq!(
            mgr.read("/home/a_b.txt").unwrap().as_deref(),
            Some("second")
        );
        assert_eq!(mgr.list().unwrap().len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_preserves_original_keys() {
        let (mgr, dir) = temp_manager();
        mgr.write("untitled-1", "draft").unwrap();
        mgr.write("/home/user/x.rs", "code").unwrap();
        let keys: Vec<_> = mgr.list().unwrap().into_iter().map(|e| e.key).collect();
        assert!(keys.contains(&"untitled-1".to_string()));
        assert!(keys.contains(&"/home/user/x.rs".to_string()));
        mgr.clear().unwrap();
        assert!(mgr.list().unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_does_not_delete_non_bak_files() {
        let (mgr, dir) = temp_manager();
        // Write a backup.
        mgr.write("key1", "text").unwrap();
        // Place a non-backup file next to it.
        let user_file = dir.join("important.txt");
        fs::write(&user_file, "user data").unwrap();
        // clear() must only remove .bak files.
        mgr.clear().unwrap();
        assert!(mgr.list().unwrap().is_empty());
        assert!(
            user_file.exists(),
            "clear() should not delete non-.bak files"
        );
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn write_sets_saved_at_timestamp() {
        let (mgr, dir) = temp_manager();
        mgr.write("/tmp/stamped.txt", "data").unwrap();
        let paths = mgr.list_paths().unwrap();
        let record = mgr.read_path_record(&paths[0]).unwrap();
        assert_eq!(record.key, "/tmp/stamped.txt");
        assert_eq!(record.text, "data");
        assert!(record.saved_at > 0);
        assert!(record.saved_at_nanos > 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
