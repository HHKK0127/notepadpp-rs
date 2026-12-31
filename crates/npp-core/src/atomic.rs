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
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Process-local counter making temporary file names unique across threads
/// and safe across PID reuse.
static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

/// Write `data` to `path` atomically.
///
/// On POSIX the rename is guaranteed atomic when the source and destination
/// reside on the same filesystem (which they do, because we write to a
/// sibling temporary).
///
/// For **new** files the permissions come from the process umask (typically
/// 0644).  For config files and other sensitive data use
/// [`atomic_write_private`] instead.
///
/// # Durability
///
/// The temporary file is `fsync`ed before the rename, and the parent
/// directory is `fsync`ed after the rename (best-effort — not all
/// filesystems or kernels honour directory fsync).  Without these the write
/// can be lost on power failure even though the rename itself is atomic.
pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    do_atomic_write(path, data, ModePolicy::Umask)
}

/// Like [`atomic_write`] but restricts new files to owner-only (0o600).
/// Use this for config files, connection profiles and other data that
/// should not be world-readable.
pub fn atomic_write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    do_atomic_write(path, data, ModePolicy::Private)
}

enum ModePolicy {
    Umask,
    Private,
}

/// Resolve `path` to the file that should be replaced.
///
/// `canonicalize` fails for a symlink whose target does not exist yet; resolve
/// symlinks manually so a dangling link is preserved and its target created.
fn resolve_write_target(path: &Path) -> PathBuf {
    let mut current = path.to_path_buf();
    for _ in 0..40 {
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => match std::fs::read_link(&current) {
                Ok(target) => {
                    current = if target.is_absolute() {
                        target
                    } else {
                        current.parent().unwrap_or(Path::new(".")).join(target)
                    };
                }
                Err(_) => break,
            },
            _ => break,
        }
    }
    current.canonicalize().unwrap_or(current)
}

fn do_atomic_write(path: &Path, data: &[u8], mode_policy: ModePolicy) -> io::Result<()> {
    let canonical = resolve_write_target(path);
    let parent = canonical.parent().unwrap_or(Path::new("."));
    let file_name = canonical
        .file_name()
        .unwrap_or_default()
        .to_str()
        .unwrap_or("file");

    // 1. Open, write and fsync the temporary.  Retry with a new name if a
    //    stale temporary from a reused PID already occupies it.  On Unix an
    //    existing target's mode is applied at creation time so a private
    //    file never exists as world-readable while being written.
    #[cfg(unix)]
    let existing_mode = {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(&canonical)
            .ok()
            .map(|meta| meta.permissions().mode() & 0o7777)
    };
    let mut tmp_path = None;
    let mut file = None;
    for _ in 0..100 {
        let n = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{file_name}.tmp.{}.{n}", std::process::id()));
        #[cfg(unix)]
        let result = open_new_temp(&candidate, &mode_policy, existing_mode);
        #[cfg(not(unix))]
        let result = open_new_temp(&candidate, &mode_policy);
        match result {
            Ok(f) => {
                tmp_path = Some(candidate);
                file = Some(f);
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    let (Some(tmp_path), Some(mut file)) = (tmp_path, file) else {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not create a unique temporary file",
        ));
    };
    let write_result = (|| -> io::Result<()> {
        file.write_all(data)?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);

    if let Err(e) = write_result {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }

    // 2. Copy permissions from an existing file for non-private writes (new
    //    files keep the process umask).  Private files are created with 0o600
    //    from the start, so there is no window where they are readable.
    if matches!(mode_policy, ModePolicy::Umask)
        && canonical.exists()
        && let Ok(meta) = std::fs::metadata(&canonical)
    {
        let _ = std::fs::set_permissions(&tmp_path, meta.permissions());
    }

    // 3. Atomic rename.
    if let Err(e) = std::fs::rename(&tmp_path, &canonical) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }

    // 4. Best-effort directory fsync — makes the rename durable on most
    //    Linux filesystems.
    #[cfg(unix)]
    {
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
    }

    Ok(())
}

/// Create a new temporary file. On Unix, `Private` files and replacements of
/// an existing file adopt the final mode at creation (so there is no window
/// where data is readable with a broader mode than the target).
#[cfg(unix)]
fn open_new_temp(
    path: &Path,
    mode_policy: &ModePolicy,
    existing_mode: Option<u32>,
) -> io::Result<std::fs::File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let desired = match mode_policy {
        ModePolicy::Private => Some(0o600),
        ModePolicy::Umask => existing_mode,
    };
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    if let Some(mode) = desired {
        opts.mode(mode);
    }
    let file = opts.open(path)?;
    if let Some(mode) = desired {
        let _ = file.set_permissions(std::fs::Permissions::from_mode(mode));
    }
    Ok(file)
}

#[cfg(not(unix))]
fn open_new_temp(path: &Path, mode_policy: &ModePolicy) -> io::Result<std::fs::File> {
    let _ = mode_policy;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    opts.open(path)
}

/// Streaming writer for an owner-only (0600) file that atomically replaces its
/// target when [`AtomicPrivateFile::finish`] succeeds.
///
/// The temporary file is created as a sibling of the target with `0600`
/// permissions and is removed automatically if the writer is dropped before
/// `finish` (including on a download or write error). Unlike
/// [`atomic_write_private`], a symlink at the target path is rejected instead
/// of being followed.
#[derive(Debug)]
pub struct AtomicPrivateFile {
    target: PathBuf,
    parent: PathBuf,
    tmp_path: PathBuf,
    file: Option<std::fs::File>,
    finished: bool,
}

impl AtomicPrivateFile {
    /// Create a private temporary file next to `path`. A symlink at `path` is
    /// rejected without touching its target.
    pub fn create(path: &Path) -> io::Result<Self> {
        if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Refusing to overwrite a symlink",
            ));
        }
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_path_buf();
        let file_name = path
            .file_name()
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "Invalid download target path")
            })?
            .to_string_lossy()
            .into_owned();
        let mut tmp_path = None;
        let mut file = None;
        for _ in 0..100 {
            let n = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".{file_name}.tmp.{}.{n}", std::process::id()));
            #[cfg(unix)]
            let result = open_new_temp(&candidate, &ModePolicy::Private, None);
            #[cfg(not(unix))]
            let result = open_new_temp(&candidate, &ModePolicy::Private);
            match result {
                Ok(handle) => {
                    tmp_path = Some(candidate);
                    file = Some(handle);
                    break;
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        let (Some(tmp_path), Some(file)) = (tmp_path, file) else {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "could not create a unique temporary file",
            ));
        };
        Ok(Self {
            target: path.to_path_buf(),
            parent,
            tmp_path,
            file: Some(file),
            finished: false,
        })
    }

    /// Flush and `fsync` the temporary file, rename it over the target, and
    /// best-effort `fsync` the parent directory.
    pub fn finish(mut self) -> io::Result<()> {
        let Some(file) = self.file.take() else {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "download file already finished",
            ));
        };
        file.sync_all()?;
        drop(file);
        std::fs::rename(&self.tmp_path, &self.target)?;
        self.finished = true;
        #[cfg(unix)]
        if let Ok(dir) = std::fs::File::open(&self.parent) {
            let _ = dir.sync_all();
        }
        Ok(())
    }
}

impl Write for AtomicPrivateFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self.file.as_mut() {
            Some(file) => file.write(buf),
            None => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "download file already finished",
            )),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.file.as_mut() {
            Some(file) => file.flush(),
            None => Ok(()),
        }
    }
}

impl Drop for AtomicPrivateFile {
    fn drop(&mut self) {
        if !self.finished {
            self.file.take();
            let _ = std::fs::remove_file(&self.tmp_path);
        }
    }
}

/// Like [`atomic_write`] but accepts a string.
pub fn atomic_write_str(path: &Path, text: &str) -> io::Result<()> {
    atomic_write(path, text.as_bytes())
}

/// Like [`atomic_write_private`] but accepts a string.
pub fn atomic_write_private_str(path: &Path, text: &str) -> io::Result<()> {
    atomic_write_private(path, text.as_bytes())
}

/// Like [`atomic_write_private`] but serialises a JSON-serialisable value.
pub fn atomic_write_private_json<T: serde::Serialize + ?Sized>(
    path: &Path,
    value: &T,
) -> io::Result<()> {
    let json = serde_json::to_string_pretty(value)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    atomic_write_private_str(path, &json)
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

    #[cfg(unix)]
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
        atomic_write_private_json(&path, &val).unwrap();
        let got: serde_json::Value =
            serde_json::from_reader(std::fs::File::open(&path).unwrap()).unwrap();
        assert_eq!(got["a"], 1);
        assert_eq!(got["b"], "hello");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[cfg(unix)]
    #[test]
    fn atomic_write_through_dangling_symlink_keeps_link() {
        let dir = test_dir("dangling-symlink");
        let target = dir.join("target.txt");
        let link = dir.join("link.txt");
        std::os::unix::fs::symlink("target.txt", &link).unwrap();
        atomic_write(&link, b"payload").unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "symlink must be preserved"
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"payload");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_private_temp_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = test_dir("private-temp-mode");
        let path = dir.join("secret.txt");
        atomic_write_private(&path, b"secret").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn atomic_write_cleans_temp_on_success() {
        let dir = test_dir("no-leftover");
        let path = dir.join("t.txt");
        atomic_write(&path, b"a").unwrap();
        atomic_write(&path, b"b").unwrap();
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_private_creates_file_with_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = test_dir("private-create");
        let path = dir.join("secret.txt");
        atomic_write_private_str(&path, "sensitive").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "new private file should be 0600, got {mode:o}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn atomic_private_file_streams_chunks_and_replaces_atomically() {
        use std::os::unix::fs::PermissionsExt;
        let dir = test_dir("private-stream");
        let path = dir.join("streamed.bin");
        std::fs::write(&path, b"old").unwrap();
        {
            let mut writer = AtomicPrivateFile::create(&path).unwrap();
            writer.write_all(b"hello ").unwrap();
            writer.write_all(b"world").unwrap();
            writer.finish().unwrap();
        }
        assert_eq!(std::fs::read(&path).unwrap(), b"hello world");
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn atomic_private_file_drop_without_finish_removes_temporary_file() {
        let dir = test_dir("private-stream-drop");
        let path = dir.join("partial.bin");
        std::fs::write(&path, b"original").unwrap();
        {
            let mut writer = AtomicPrivateFile::create(&path).unwrap();
            writer.write_all(b"partial").unwrap();
        }
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        let leftover: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftover.is_empty(), "{leftover:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn atomic_private_file_refuses_symlink_target() {
        let dir = test_dir("private-stream-symlink");
        let target = dir.join("target.bin");
        let link = dir.join("link.bin");
        std::fs::write(&target, b"safe").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let error = AtomicPrivateFile::create(&link).unwrap_err();
        assert!(error.to_string().contains("symlink"), "{error}");
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"safe");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_private_upgrades_existing_file_to_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = test_dir("private-upgrade");
        let path = dir.join("old-config.json");
        // Create a file with permissive permissions (simulating an upgrade).
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        // Overwrite with private write — must force 0600.
        atomic_write_private_str(&path, "new").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            mode, 0o600,
            "private write should upgrade 0644→0600, got {mode:o}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
