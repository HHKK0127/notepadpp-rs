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

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Path to the IPC socket (Unix domain).
fn socket_path(config_dir: &Path) -> PathBuf {
    config_dir.join("notepadpp-rs.sock")
}

/// Read timeout for the IPC server.
const SOCKET_TIMEOUT: Duration = Duration::from_secs(30);

/// Write length-prefixed raw path bytes followed by a zero-length EOF marker.
#[cfg(unix)]
fn write_path_list(stream: &mut impl Write, files: &[PathBuf]) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    for file in files {
        // Send each path as: 4-byte little-endian length + raw bytes.
        let bytes = file.as_os_str().as_bytes();
        let len: u32 = bytes
            .len()
            .try_into()
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "path too long"))?;
        stream.write_all(&len.to_le_bytes())?;
        stream.write_all(bytes)?;
    }
    // Send a zero-length path as the EOF marker.
    stream.write_all(&0u32.to_le_bytes())
}

/// Read paths until the zero-length EOF marker or end of stream/error.
#[cfg(unix)]
fn read_path_list(stream: &mut impl Read) -> Vec<PathBuf> {
    let mut files = Vec::new();
    loop {
        let mut header = [0u8; 4];
        if stream.read_exact(&mut header).is_err() {
            break;
        }
        let len = u32::from_le_bytes(header) as usize;
        if len == 0 {
            break; // EOF marker
        }
        let mut buf = vec![0u8; len];
        if stream.read_exact(&mut buf).is_err() {
            break;
        }
        // On Unix these bytes are already the native OsStr encoding, so
        // non-UTF-8 paths survive the round trip unchanged.
        files.push(PathBuf::from(
            <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(&buf),
        ));
    }
    files
}

/// Try to connect to a running instance and send `files`.
///
/// Returns `true` only if every path was written successfully and the
/// EOF marker (empty byte) was sent.
///
/// Paths are sent as length-prefixed raw byte sequences so that paths with
/// newlines or non-UTF-8 bytes are not corrupted.
#[cfg(unix)]
pub fn try_send_files(config_dir: &Path, files: &[PathBuf]) -> bool {
    use std::os::unix::net::UnixStream;
    let sock_path = socket_path(config_dir);
    let Ok(mut stream) = UnixStream::connect(&sock_path) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
    write_path_list(&mut stream, files).is_ok()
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
                    Ok(mut stream) => {
                        let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
                        let files = read_path_list(&mut stream);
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::net::UnixListener;

    #[test]
    fn non_utf8_paths_round_trip_through_the_socket() {
        let dir = std::env::temp_dir().join(format!("npp-ipc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let listener = UnixListener::bind(socket_path(&dir)).unwrap();
        let acceptor = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            read_path_list(&mut stream)
        });

        let raw = PathBuf::from(OsStr::from_bytes(b"/tmp/\xff\xfe non-utf8\nname.txt"));
        let nested = PathBuf::from("/tmp/line\nbreak and 日本.txt");
        let sent = vec![raw.clone(), nested.clone()];
        assert!(try_send_files(&dir, &sent));
        let received = acceptor.join().unwrap();
        assert_eq!(received, sent);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
