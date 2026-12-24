//! Atomic file writes: write to a sibling temporary, then rename into place.
//!
//! This prevents partial/corrupt files when the process crashes, the power
//! fails, or the disk runs full during writing.  The sequence is:
//!
//! 1. Write to `<path>.tmp.<pid>` (sibling directory, same filesystem →
//!    rename is atomic on POSIX).
//! 2. Copy the permissions of an existing file at `path` (if any) onto the
//!    temporary.
//! 3. `rename` the temporary over `path`.
//!
//! Symlinks: the temporary is always created next to the *target* of the
//! symlink (canonicalized), so the rename replaces the linked file, not the
//! symlink itself.
//!
//! GPL-3.0-or-later — Notepad++ RS project.

use std::io;
use std::path::Path;

/// Write `data` to `path` atomically.
///
/// On POSIX the rename is guaranteed atomic when the source and destination
/// reside on the same filesystem (which they do, because we write to a
/// sibling temporary).
pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let parent = canonical.parent().unwrap_or(Path::new("."));
    let file_name = canonical
        .file_name()
        .unwrap_or_default()
        .to_str()
        .unwrap_or("file");

    let tmp_name = format!(".{file_name}.tmp.{}", std::process::id());
    let tmp_path = parent.join(tmp_name);

    // 1. Write to the temporary.
    std::fs::write(&tmp_path, data)?;

    // 2. Copy permissions from the existing file (if any).
    if canonical.exists()
        && let Ok(meta) = std::fs::metadata(&canonical)
    {
        let _ = std::fs::set_permissions(&tmp_path, meta.permissions());
    }

    // 3. Atomic rename.
    std::fs::rename(&tmp_path, &canonical)?;

    Ok(())
}

/// Like [`atomic_write`] but accepts a string.
pub fn atomic_write_str(path: &Path, text: &str) -> io::Result<()> {
    atomic_write(path, text.as_bytes())
}

/// Like [`atomic_write`] but serialises a JSON-serialisable value.
pub fn atomic_write_json<T: serde::Serialize + ?Sized>(path: &Path, value: &T) -> io::Result<()> {
    let json = serde_json::to_string_pretty(value)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    atomic_write_str(path, &json)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("npp-atomic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn atomic_write_creates_file() {
        let dir = test_dir("create");
        let path = dir.join("test.txt");
        atomic_write_str(&path, "hello").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "hello");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn atomic_write_replaces_content() {
        let dir = test_dir("replace");
        let path = dir.join("test.txt");
        std::fs::write(&path, "old").unwrap();
        atomic_write_str(&path, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn atomic_write_preserves_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = test_dir("perm");
        let path = dir.join("test.txt");
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        atomic_write_str(&path, "new").unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn atomic_write_json_roundtrip() {
        let dir = test_dir("json");
        let path = dir.join("cfg.json");
        let val = serde_json::json!({"a": 1, "b": "hello"});
        atomic_write_json(&path, &val).unwrap();
        let got: serde_json::Value =
            serde_json::from_reader(std::fs::File::open(&path).unwrap()).unwrap();
        assert_eq!(got["a"], 1);
        assert_eq!(got["b"], "hello");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
