//! External file-change detection (polling-based).
//!
//! Watches loaded files and detects when they were modified outside the
//! editor (e.g. by another program). Polling on a background thread avoids a
//! runtime dependency on platform watch APIs and works on every OS.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// Information about one watched file.
#[derive(Debug, Clone)]
struct WatchEntry {
    #[allow(dead_code)]
    path: PathBuf,
    /// Last known modification time (nanoseconds since epoch).
    modified_ns: u128,
    /// Size at the last poll.
    size: u64,
}

/// The file-change watcher.
#[derive(Debug, Default)]
pub struct FileWatcher {
    entries: HashMap<PathBuf, WatchEntry>,
}

impl FileWatcher {
    /// Create an empty watcher.
    pub fn new() -> Self {
        Self::default()
    }

    /// Begin watching `path` (registers its current mtime/size).
    pub fn watch(&mut self, path: &std::path::Path) {
        if let Some((mtime_ns, size)) = stat_ns(path) {
            self.entries.insert(
                path.to_path_buf(),
                WatchEntry {
                    path: path.to_path_buf(),
                    modified_ns: mtime_ns,
                    size,
                },
            );
        }
    }

    /// Stop watching `path`.
    pub fn unwatch(&mut self, path: &std::path::Path) {
        self.entries.remove(path);
    }

    /// Stop watching everything not in `active`.
    pub fn retain_only(&mut self, active: &[PathBuf]) {
        let keep: std::collections::HashSet<PathBuf> = active.iter().cloned().collect();
        self.entries.retain(|p, _| keep.contains(p));
    }

    /// Whether `path` is currently watched.
    pub fn is_watching(&self, path: &std::path::Path) -> bool {
        self.entries.contains_key(path)
    }

    /// Check for external modifications. Returns the paths whose mtime or
    /// size changed since the last poll.
    pub fn changed(&mut self) -> Vec<PathBuf> {
        let mut changed = Vec::new();
        // Take entries to avoid borrow issues, then re-register unchanged.
        let paths: Vec<PathBuf> = self.entries.keys().cloned().collect();
        for path in paths {
            let Some((mtime_ns, size)) = stat_ns(&path) else {
                // File deleted or unreadable — treat as unchanged (the editor
                // will handle missing files through save/load errors).
                continue;
            };
            let changed_by_stat = self
                .entries
                .get(&path)
                .is_some_and(|e| e.modified_ns != mtime_ns || e.size != size);
            if changed_by_stat {
                changed.push(path.clone());
                // Update the baseline so it is not reported again until the
                // next change.
                if let Some(entry) = self.entries.get_mut(&path) {
                    entry.modified_ns = mtime_ns;
                    entry.size = size;
                }
            }
        }
        changed
    }

    /// Number of watched files.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no files are watched.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Stat `path`, returning `(mtime_nanoseconds, size)` or `None` if it cannot
/// be read.  Nanosecond precision catches edits that happen within the same
/// clock second (e.g. an external tool that writes quickly).
fn stat_ns(path: &std::path::Path) -> Option<(u128, u64)> {
    let meta = fs::metadata(path).ok()?;
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as u128 * 1_000_000_000 + d.subsec_nanos() as u128)
        .unwrap_or(0);
    Some((mtime_ns, meta.len()))
}

/// A handle to a background polling thread.
pub struct WatcherThread {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl WatcherThread {
    /// Start polling every `interval` and call `on_changed` for each changed
    /// file. Returns a handle; dropping it stops the thread.
    pub fn start(
        paths: Vec<PathBuf>,
        interval: Duration,
        on_changed: impl Fn(Vec<PathBuf>) + Send + 'static,
    ) -> Self {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_flag = stop.clone();
        std::thread::Builder::new()
            .name("npp-file-watch".to_string())
            .spawn(move || {
                let mut watcher = FileWatcher::new();
                for p in &paths {
                    watcher.watch(p);
                }
                while !stop_flag.load(std::sync::atomic::Ordering::Relaxed) {
                    std::thread::sleep(interval);
                    let changed = watcher.changed();
                    if !changed.is_empty() {
                        on_changed(changed);
                    }
                }
            })
            .ok();
        Self { stop }
    }
}

impl Drop for WatcherThread {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_external_change() {
        let dir = std::env::temp_dir().join(format!("npp-watch-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("file.txt");
        fs::write(&path, "v1").unwrap();

        let mut watcher = FileWatcher::new();
        watcher.watch(&path);
        assert!(watcher.is_watching(&path));
        assert!(watcher.changed().is_empty());

        // Simulate external edit.
        std::thread::sleep(Duration::from_millis(1100)); // mtime granularity
        fs::write(&path, "v2 content that is longer").unwrap();

        let changed = watcher.changed();
        assert_eq!(changed.len(), 1, "{changed:?}");
        assert_eq!(changed[0], path);
        // Second poll reports nothing (baseline updated).
        assert!(watcher.changed().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn retain_only_keeps_listed_paths() {
        let dir = std::env::temp_dir().join(format!("npp-watch2-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();

        let mut watcher = FileWatcher::new();
        watcher.watch(&a);
        watcher.watch(&b);
        assert_eq!(watcher.len(), 2);

        let a_clone = a.clone();
        watcher.retain_only(&[a]);
        assert_eq!(watcher.len(), 1);
        assert!(watcher.is_watching(&a_clone));
        assert!(!watcher.is_watching(&b));
        let _ = fs::remove_dir_all(&dir);
    }
}
