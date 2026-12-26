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
    /// Whether the file was missing at the last poll.
    missing: bool,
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
                    missing: false,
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
    /// size changed since the last poll, plus files that were deleted or
    /// recreated. Each transition is reported once.
    pub fn changed(&mut self) -> Vec<PathBuf> {
        let mut changed = Vec::new();
        let paths: Vec<PathBuf> = self.entries.keys().cloned().collect();
        for path in paths {
            match stat_ns(&path) {
                Some((mtime_ns, size)) => {
                    let Some(entry) = self.entries.get_mut(&path) else {
                        continue;
                    };
                    let changed_by_stat =
                        entry.missing || entry.modified_ns != mtime_ns || entry.size != size;
                    if changed_by_stat {
                        entry.modified_ns = mtime_ns;
                        entry.size = size;
                        entry.missing = false;
                        changed.push(path);
                    }
                }
                None => {
                    // File deleted or unreadable: report the transition once
                    // and stay quiet until it is recreated.
                    if let Some(entry) = self.entries.get_mut(&path)
                        && !entry.missing
                    {
                        entry.missing = true;
                        changed.push(path);
                    }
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
    /// Dropping (or taking) the sender wakes `recv_timeout` immediately.
    stop: Option<std::sync::mpsc::Sender<()>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl WatcherThread {
    /// Start polling every `interval` and call `on_changed` for each changed
    /// file. Returns a handle; dropping it stops and joins the thread.
    pub fn start(
        paths: Vec<PathBuf>,
        interval: Duration,
        on_changed: impl Fn(Vec<PathBuf>) + Send + 'static,
    ) -> Self {
        let (stop, wake) = std::sync::mpsc::channel::<()>();
        let handle = std::thread::Builder::new()
            .name("npp-file-watch".to_string())
            .spawn(move || {
                let mut watcher = FileWatcher::new();
                for p in &paths {
                    watcher.watch(p);
                }
                loop {
                    match wake.recv_timeout(interval) {
                        Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    let changed = watcher.changed();
                    if !changed.is_empty() {
                        on_changed(changed);
                    }
                }
            })
            .ok();
        Self {
            stop: Some(stop),
            handle,
        }
    }
}

impl Drop for WatcherThread {
    fn drop(&mut self) {
        // Close the channel to wake the sleeping worker, then wait for it so
        // `on_changed` cannot fire after the owner is gone.
        self.stop.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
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
    fn detects_deletion_and_recreation_once() {
        let dir = std::env::temp_dir().join(format!("npp-watch3-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("file.txt");
        fs::write(&path, "a").unwrap();
        let mut watcher = FileWatcher::new();
        watcher.watch(&path);
        assert!(watcher.changed().is_empty());

        fs::remove_file(&path).unwrap();
        assert_eq!(watcher.changed(), vec![path.clone()]);
        assert!(watcher.changed().is_empty(), "deletion repeated");

        fs::write(&path, "back").unwrap();
        assert_eq!(watcher.changed(), vec![path.clone()]);
        assert!(watcher.changed().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn watcher_thread_drop_joins_worker() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        struct DropFlag(Arc<AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = DropFlag(stopped.clone());
        let thread = WatcherThread::start(Vec::new(), Duration::from_secs(60), move |_| {
            let _ = &flag;
        });
        let started = std::time::Instant::now();
        drop(thread);
        assert!(
            stopped.load(Ordering::SeqCst),
            "worker was not joined on drop"
        );
        assert!(started.elapsed() < Duration::from_secs(5));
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
