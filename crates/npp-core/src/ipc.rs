//! Inter-process communication for single-instance support.
//!
//! On startup, the editor checks whether another instance is already running
//! via a Unix domain socket at `<config_dir>/notepadpp-rs.sock`. If so, it
//! sends the file paths to the running instance and exits. Otherwise it starts
//! the socket server that receives file paths from later instances.
//!
//! Socket permissions are set to 0o600 so other users on the same machine
//! cannot inject file paths.
//!
//! On non-Unix platforms this is a no-op (always starts a new instance).
//!
//! GPL-3.0-or-later — Notepad++ RS project.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Path to the IPC socket (Unix domain).
fn socket_path(config_dir: &Path) -> PathBuf {
    config_dir.join("notepadpp-rs.sock")
}

/// Read timeout for the IPC server.
const SOCKET_TIMEOUT: Duration = Duration::from_secs(30);

/// Try to connect to a running instance and send `files`.
///
/// Returns `true` only if every path was written successfully and the
/// EOF marker (empty line) was sent.
#[cfg(unix)]
pub fn try_send_files(config_dir: &Path, files: &[PathBuf]) -> bool {
    use std::os::unix::net::UnixStream;
    let sock_path = socket_path(config_dir);
    let Ok(mut stream) = UnixStream::connect(&sock_path) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
    for file in files {
        if let Some(s) = file.to_str()
            && writeln!(stream, "{s}").is_err()
        {
            return false;
        }
    }
    writeln!(stream).is_ok()
}

/// On non-Unix, always return `false` (new instance starts).
#[cfg(not(unix))]
pub fn try_send_files(_config_dir: &Path, _files: &[PathBuf]) -> bool {
    false
}

/// Callback invoked when another instance sends file paths.
pub type FileReceiver = Box<dyn Fn(Vec<PathBuf>) + Send + 'static>;

/// Start the IPC server on a background thread.
///
/// Before binding, checks whether the socket already belongs to a live
/// process (by attempting to connect).  If the peer is alive the caller
/// should have already been caught by [`try_send_files`]; if not we skip
/// to avoid stealing another process's socket.  Stale sockets from a
/// crash are removed.
///
/// Socket permissions are set to `0o600` after bind.
///
/// `on_files` is called from the server thread for each batch of received
/// paths.  The caller must forward them to the main loop (e.g. via a
/// channel).
#[cfg(unix)]
pub fn start_server(config_dir: &Path, on_files: FileReceiver) {
    use std::os::unix::net::UnixListener;
    use std::thread;

    let sock_path = socket_path(config_dir);

    // Check if the socket belongs to a live process.
    if sock_path.exists()
        && let Ok(_) = std::os::unix::net::UnixStream::connect(&sock_path)
    {
        // Another process is alive — they'll handle incoming connections.
        return;
    }
    // Stale socket from a crash.
    let _ = std::fs::remove_file(&sock_path);

    let Ok(listener) = UnixListener::bind(&sock_path) else {
        eprintln!("[npp-ipc] failed to bind socket at {sock_path:?}");
        return;
    };

    // Restrict permissions to the owner only.
    let _ = set_permissions(&sock_path, 0o600);

    thread::Builder::new()
        .name("npp-ipc-server".to_string())
        .spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => {
                        let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
                        let reader = BufReader::new(&stream);
                        let mut files = Vec::new();
                        for line in reader.lines().map_while(Result::ok) {
                            if line.is_empty() {
                                break;
                            }
                            files.push(PathBuf::from(line));
                        }
                        if !files.is_empty() {
                            on_files(files);
                        }
                    }
                    Err(e) => {
                        eprintln!("[npp-ipc] accept error: {e}");
                        break;
                    }
                }
            }
            // Cleanup when the thread exits.
            let _ = std::fs::remove_file(&sock_path);
        })
        .ok();
}

#[cfg(unix)]
fn set_permissions(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
pub fn start_server(_config_dir: &Path, _on_files: FileReceiver) {
    // No-op on non-Unix.
}
