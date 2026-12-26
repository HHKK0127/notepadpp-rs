//! Lightweight application logging.
//!
//! Logs are appended as plain text to `<config_dir>/logs/notepadpp-rs.log`
//! (`%APPDATA%\notepadpp-rs\logs\notepadpp-rs.log` on Windows,
//! `~/.config/notepadpp-rs/logs/notepadpp-rs.log` on Linux). Each line carries
//! an ISO-8601 UTC timestamp, the level and a short target (`app`, `file`,
//! `ipc`, `panic`, ...).
//!
//! Rotation keeps disk usage bounded: when the active file would exceed
//! [`MAX_LOG_BYTES`], it is renamed to `.1`, older generations shift up to
//! `.MAX_LOG_GENERATIONS`, and the oldest is deleted.
//!
//! The default level is [`LogLevel::Info`]; [`LogLevel::Debug`] is the verbose
//! troubleshooting mode and [`LogLevel::Off`] disables file output entirely.
//!
//! GPL-3.0-or-later — Notepad++ RS project.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Once};
use std::time::{SystemTime, UNIX_EPOCH};

/// Maximum size of the active log file before rotation (2 MiB).
pub const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

/// Number of rotated generations kept next to the active log (`.1` .. `.5`).
pub const MAX_LOG_GENERATIONS: usize = 5;

/// Log verbosity setting persisted in `config.json`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// Disable logging.
    Off,
    /// Only errors (failures, panics).
    Error,
    /// Errors plus lifecycle/operations (start, exit, file open/save/close).
    #[default]
    Info,
    /// Everything, including verbose troubleshooting details.
    Debug,
}

impl LogLevel {
    /// Localization key for the human-readable label.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Off => "log.off",
            Self::Error => "log.error",
            Self::Info => "log.info",
            Self::Debug => "log.debug",
        }
    }
}

struct LoggerState {
    level: LogLevel,
    path: PathBuf,
}

static LOGGER: Mutex<Option<LoggerState>> = Mutex::new(None);
/// Serializes rotation + append across UI, IPC worker and panic-hook threads.
static WRITE_LOCK: Mutex<()> = Mutex::new(());
static PANIC_HOOK: Once = Once::new();

/// Path of the active log file under `<config_dir>/logs/notepadpp-rs.log`.
pub fn log_file_path() -> PathBuf {
    crate::config::Config::config_dir()
        .join("logs")
        .join("notepadpp-rs.log")
}

/// Initialize logging with the given level at the default log path.
///
/// Safe to call before the config is loaded (pass [`LogLevel::Error`]) and
/// again after loading the user's configured level via [`set_level`].
pub fn init(level: LogLevel) {
    init_in(&log_dir_default(), level);
}

fn log_dir_default() -> PathBuf {
    crate::config::Config::config_dir().join("logs")
}

/// Initialize logging into an explicit directory (used by tests).
pub fn init_in(log_dir: &Path, level: LogLevel) {
    let mut guard = LOGGER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = Some(LoggerState {
        level,
        path: log_dir.join("notepadpp-rs.log"),
    });
}

/// Change the active verbosity without changing the log file.
pub fn set_level(level: LogLevel) {
    match LOGGER.lock() {
        Ok(mut guard) => {
            if let Some(state) = guard.as_mut() {
                state.level = level;
            }
        }
        Err(poisoned) => {
            if let Some(state) = poisoned.into_inner().as_mut() {
                state.level = level;
            }
        }
    }
}

/// Current configured log level (`Off` when logging was never initialized).
pub fn level() -> LogLevel {
    LOGGER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .map(|state| state.level)
        .unwrap_or(LogLevel::Off)
}

/// Whether a message at `level` would currently be written.
pub fn is_enabled(level: LogLevel) -> bool {
    let active = self::level();
    active != LogLevel::Off && level != LogLevel::Off && level <= active
}

/// Append an error line.
pub fn error(target: &str, message: impl AsRef<str>) {
    log(LogLevel::Error, target, message);
}

/// Append an informational line.
pub fn info(target: &str, message: impl AsRef<str>) {
    log(LogLevel::Info, target, message);
}

/// Append a debug line (written only when the level is [`LogLevel::Debug`]).
pub fn debug(target: &str, message: impl AsRef<str>) {
    log(LogLevel::Debug, target, message);
}

/// Append a line at `level` if enabled.
pub fn log(level: LogLevel, target: &str, message: impl AsRef<str>) {
    if !is_enabled(level) {
        return;
    }
    let path = match LOGGER.lock() {
        Ok(guard) => guard.as_ref().map(|state| state.path.clone()),
        Err(poisoned) => poisoned
            .into_inner()
            .as_ref()
            .map(|state| state.path.clone()),
    };
    let Some(path) = path else {
        return;
    };
    let line = format_log_line(level, target, message.as_ref());
    append_line(&path, &line);
}

/// Best-effort write that never blocks (used by the panic hook).
fn try_log_panic(message: &str) {
    let path = match LOGGER.try_lock() {
        Ok(guard) => guard
            .as_ref()
            .filter(|state| state.level != LogLevel::Off)
            .map(|state| state.path.clone()),
        Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned
            .into_inner()
            .as_ref()
            .filter(|state| state.level != LogLevel::Off)
            .map(|state| state.path.clone()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    };
    if let Some(path) = path {
        // Do not deadlock if the panic happened while holding the write lock.
        let Ok(_guard) = WRITE_LOCK.try_lock() else {
            return;
        };
        let line = format_log_line(LogLevel::Error, "panic", message);
        append_line_unlocked(&path, &line);
    }
}

/// Install a panic hook that records panics to the log file before running
/// the previous hook. Idempotent.
pub fn install_panic_hook() {
    PANIC_HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let payload = if let Some(text) = info.payload().downcast_ref::<&str>() {
                (*text).to_string()
            } else if let Some(text) = info.payload().downcast_ref::<String>() {
                text.clone()
            } else {
                "<non-string panic payload>".to_string()
            };
            let location = info
                .location()
                .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
                .unwrap_or_else(|| "<unknown location>".to_string());
            let thread = std::thread::current()
                .name()
                .unwrap_or("<unnamed>")
                .to_string();
            try_log_panic(&format!(
                "thread '{thread}' panicked at {location}: {payload}"
            ));
            previous(info);
        }));
    });
}

/// Measures an operation and logs its duration at Debug level on drop.
#[must_use]
pub struct Span {
    target: &'static str,
    name: &'static str,
    started: std::time::Instant,
}

impl Span {
    pub fn start(target: &'static str, name: &'static str) -> Self {
        Self {
            target,
            name,
            started: std::time::Instant::now(),
        }
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        if is_enabled(LogLevel::Debug) {
            debug(
                self.target,
                format!(
                    "{} took {:.2} ms",
                    self.name,
                    self.started.elapsed().as_secs_f64() * 1000.0
                ),
            );
        }
    }
}

/// Replace absolute home/config prefixes with `~` / `%APPDATA%` before logging
/// a path, so shared logs do not expose the full user profile path.
pub fn redact_path(path: &Path) -> String {
    let text = path.to_string_lossy().to_string();
    for (var, token) in [
        ("APPDATA", "%APPDATA%"),
        ("USERPROFILE", "~"),
        ("HOME", "~"),
    ] {
        if let Some(root) = std::env::var_os(var) {
            let root = root.to_string_lossy();
            if root.is_empty() {
                continue;
            }
            let root = root.trim_end_matches(['/', '\\']);
            if text.len() == root.len() && path_prefix_matches(&text, root) {
                return token.to_string();
            }
            for sep in ['/', '\\'] {
                let prefix = format!("{root}{sep}");
                if let Some(rest) = strip_path_prefix(&text, &prefix) {
                    return format!("{token}{sep}{rest}");
                }
            }
        }
    }
    text
}

fn path_prefix_matches(text: &str, prefix: &str) -> bool {
    if cfg!(windows) {
        text.eq_ignore_ascii_case(prefix)
    } else {
        text == prefix
    }
}

fn strip_path_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    if cfg!(windows) {
        if text.len() >= prefix.len()
            && text.is_char_boundary(prefix.len())
            && text[..prefix.len()].eq_ignore_ascii_case(prefix)
        {
            Some(&text[prefix.len()..])
        } else {
            None
        }
    } else {
        text.strip_prefix(prefix)
    }
}

fn level_name(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Off => "OFF",
        LogLevel::Error => "ERROR",
        LogLevel::Info => "INFO",
        LogLevel::Debug => "DEBUG",
    }
}

fn format_log_line(level: LogLevel, target: &str, message: &str) -> String {
    let ts = format_timestamp(SystemTime::now());
    let message = message.replace('\r', "").replace('\n', " | ");
    format!("{ts} [{}] [{target}] {message}", level_name(level))
}

fn append_line(path: &Path, line: &str) {
    let _guard = WRITE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    append_line_with_limits(path, line, MAX_LOG_BYTES, MAX_LOG_GENERATIONS);
}

fn append_line_unlocked(path: &Path, line: &str) {
    append_line_with_limits(path, line, MAX_LOG_BYTES, MAX_LOG_GENERATIONS);
}

fn append_line_with_limits(path: &Path, line: &str, max_bytes: u64, generations: usize) {
    let Some(parent) = path.parent() else {
        return;
    };
    if !parent.exists() {
        if fs::create_dir_all(parent).is_err() {
            return;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    let bytes = line.len() + 1;
    if let Ok(meta) = fs::metadata(path) {
        let current = meta.len();
        if current > 0 && current + bytes as u64 > max_bytes {
            rotate(path, generations);
            if fs::metadata(path)
                .map(|m| m.len() > 0 && m.len() + bytes as u64 > max_bytes)
                .unwrap_or(false)
            {
                let _ = OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(path);
            }
        }
    }
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let Ok(mut file) = opts.open(path) else {
        return;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
    }
    let _ = writeln!(file, "{line}");
}

fn rotate(path: &Path, generations: usize) {
    if generations == 0 {
        let _ = fs::remove_file(path);
        return;
    }
    let _ = fs::remove_file(rotated_path(path, generations));
    for generation in (1..generations).rev() {
        let from = rotated_path(path, generation);
        if from.exists() {
            let _ = fs::rename(&from, rotated_path(path, generation + 1));
        }
    }
    if path.exists() {
        let _ = fs::rename(path, rotated_path(path, 1));
    }
}

fn rotated_path(path: &Path, generation: usize) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".{generation}"));
    PathBuf::from(name)
}

/// Format `SystemTime` as `YYYY-MM-DDTHH:MM:SSZ` (UTC).
fn format_timestamp(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Convert days since 1970-01-01 to `(year, month, day)` (Howard Hinnant's
/// civil-from-days algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_formats_known_epoch() {
        let t = UNIX_EPOCH + std::time::Duration::from_secs(1_774_180_800);
        assert_eq!(format_timestamp(t), "2026-03-22T12:00:00Z");
        assert_eq!(format_timestamp(UNIX_EPOCH), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn rotation_keeps_generation_and_size_caps() {
        let dir = std::env::temp_dir().join(format!("npp-log-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("notepadpp-rs.log");
        let line = "2026-01-01T00:00:00Z [INFO] [test] hello";
        for _ in 0..20 {
            append_line_with_limits(&path, line, 120, 2);
        }
        assert!(path.exists());
        assert!(rotated_path(&path, 1).exists());
        assert!(rotated_path(&path, 2).exists());
        assert!(!rotated_path(&path, 3).exists());
        for p in [path.clone(), rotated_path(&path, 1), rotated_path(&path, 2)] {
            assert!(fs::metadata(&p).unwrap().len() <= 120);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn level_filtering_and_redaction() {
        let dir = std::env::temp_dir().join(format!("npp-log-lvl-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        init_in(&dir, LogLevel::Info);
        error("test", "err-line");
        info("test", "info-line");
        debug("test", "debug-line");
        let text = fs::read_to_string(dir.join("notepadpp-rs.log")).unwrap();
        assert!(text.contains("[ERROR] [test] err-line"));
        assert!(text.contains("[INFO] [test] info-line"));
        assert!(!text.contains("debug-line"));
        assert!(is_enabled(LogLevel::Info));
        assert!(!is_enabled(LogLevel::Debug));

        set_level(LogLevel::Debug);
        debug("test", "debug-line");
        let text = fs::read_to_string(dir.join("notepadpp-rs.log")).unwrap();
        assert!(text.contains("debug-line"));

        set_level(LogLevel::Off);
        error("test", "after-off");
        let text = fs::read_to_string(dir.join("notepadpp-rs.log")).unwrap();
        assert!(!text.contains("after-off"));

        let redacted = redact_path(&std::env::temp_dir().join("x.txt"));
        assert!(
            redacted.starts_with('~')
                || redacted == std::env::temp_dir().join("x.txt").display().to_string()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn level_serializes_lowercase() {
        assert_eq!(serde_json::to_string(&LogLevel::Off).unwrap(), "\"off\"");
        assert_eq!(
            serde_json::to_string(&LogLevel::Error).unwrap(),
            "\"error\""
        );
        assert_eq!(serde_json::to_string(&LogLevel::Info).unwrap(), "\"info\"");
        assert_eq!(
            serde_json::to_string(&LogLevel::Debug).unwrap(),
            "\"debug\""
        );
        let parsed: LogLevel = serde_json::from_str("\"debug\"").unwrap();
        assert_eq!(parsed, LogLevel::Debug);
    }
}
