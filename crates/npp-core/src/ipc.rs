//! Inter-process communication for single-instance support.
//!
//! On startup, the editor checks whether another instance is already running
//! via a Unix domain socket at `<config_dir>/notepadpp-rs.sock`. If so, it
//! sends the file paths to the running instance and exits. Otherwise it starts
//! the socket server that receives file paths from later instances.
//!
//! On non-Unix platforms this is a no-op (always starts a new instance).

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

/// Path to the IPC socket (Unix domain).
fn socket_path(config_dir: &Path) -> PathBuf {
    config_dir.join("notepadpp-rs.sock")
}

/// Try to connect to a running instance and send `files`.
/// Returns `true` if the connection succeeded and the files were sent.
#[cfg(unix)]
pub fn try_send_files(config_dir: &Path, files: &[PathBuf]) -> bool {
    use std::os::unix::net::UnixStream;
    let sock_path = socket_path(config_dir);
    let Ok(mut stream) = UnixStream::connect(&sock_path) else {
        return false;
    };
    // Send each file path as a line, then an empty line to signal EOF.
    for file in files {
        if let Some(s) = file.to_str() {
            let _ = writeln!(stream, "{s}");
        }
    }
    let _ = writeln!(stream);
    true
}

/// On non-Unix, always return `false` (new instance starts).
#[cfg(not(unix))]
pub fn try_send_files(_config_dir: &Path, _files: &[PathBuf]) -> bool {
    false
}

/// Callback invoked when another instance sends file paths.
pub type FileReceiver = Box<dyn Fn(Vec<PathBuf>) + Send + 'static>;

/// Start the IPC server on a background thread, or do nothing if the socket
/// already exists (meaning we're the second instance — but that should already
/// have been caught by [`try_send_files`]).
///
/// `on_files` is called from the server thread for each batch of received
/// paths. The caller must forward them to the main loop (e.g. via a channel).
#[cfg(unix)]
pub fn start_server(config_dir: &Path, on_files: FileReceiver) {
    use std::os::unix::net::UnixListener;
    use std::thread;

    let sock_path = socket_path(config_dir);
    // Remove any leftover socket from a previous crash.
    let _ = std::fs::remove_file(&sock_path);

    let Ok(listener) = UnixListener::bind(&sock_path) else {
        eprintln!("[npp-ipc] failed to bind socket at {sock_path:?}");
        return;
    };

    thread::Builder::new()
        .name("npp-ipc-server".to_string())
        .spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => {
                        let reader = BufReader::new(&stream);
                        let mut files = Vec::new();
                        for line in reader.lines().map_while(Result::ok) {
                            if line.is_empty() {
                                break;
                            }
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

#[cfg(not(unix))]
pub fn start_server(_config_dir: &Path, _on_files: FileReceiver) {
    // No-op on non-Unix.
}
