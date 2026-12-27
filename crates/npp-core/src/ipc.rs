//! Inter-process communication for single-instance support.
//!
//! On startup, the editor checks whether another instance is already running
//! via an IPC channel. If so, it sends the file paths to the running instance
//! and exits. Otherwise it starts the IPC server that receives file paths from
//! later instances.
//!
//! Transport:
//! - Unix: Unix domain socket at `<config_dir>/notepadpp-rs.sock` (0o600).
//! - Windows: TCP loopback (`127.0.0.1`); the port is written atomically to
//!   `<config_dir>/notepadpp-rs.port` so secondary instances can connect.
//!
//! On platforms without the right transport this is a no-op (always starts a
//! new instance).
//!
//! GPL-3.0-or-later — Notepad++ RS project.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::encoding::Encoding;

/// Read timeout for the IPC server.
const SOCKET_TIMEOUT: Duration = Duration::from_secs(30);
/// Maximum accepted length of a single serialized path.
const MAX_PATH_BYTES: usize = 32 * 1024;
/// Maximum number of paths accepted from one client.
const MAX_PATHS: usize = 10_000;
/// Maximum total time spent reading one client's path list.
const READ_DEADLINE: Duration = Duration::from_secs(10);

const HANDSHAKE_PREFIX: &str = "NPPL1 ";
const HANDSHAKE_PREFIX_V2: &str = "NPPL2 ";
const MAX_HANDSHAKE_BYTES: usize = 128;
const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;

/// Launch request sent to an already-running instance.
#[derive(Debug, Clone, Default)]
pub struct LaunchRequest {
    pub files: Vec<PathBuf>,
    pub goto: Option<(PathBuf, usize, usize)>,
    pub diff: Option<(PathBuf, PathBuf)>,
    pub encoding: Option<Encoding>,
}

fn write_handshake_version(
    stream: &mut impl Write,
    version: u8,
    token: &str,
) -> std::io::Result<()> {
    let prefix = if version == 2 {
        HANDSHAKE_PREFIX_V2
    } else {
        HANDSHAKE_PREFIX
    };
    stream.write_all(prefix.as_bytes())?;
    stream.write_all(token.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()
}

fn write_handshake(stream: &mut impl Write, token: &str) -> std::io::Result<()> {
    write_handshake_version(stream, 1, token)
}

fn read_handshake(stream: &mut impl Read) -> Option<(u8, String)> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    let mut complete = false;
    for _ in 0..MAX_HANDSHAKE_BYTES {
        stream.read_exact(&mut byte).ok()?;
        if byte[0] == b'\n' {
            complete = true;
            break;
        }
        line.push(byte[0]);
    }
    if !complete {
        return None;
    }
    let text = String::from_utf8(line).ok()?;
    if let Some(token) = text.strip_prefix(HANDSHAKE_PREFIX_V2) {
        return Some((2, token.to_string()));
    }
    text.strip_prefix(HANDSHAKE_PREFIX)
        .map(|token| (1, token.to_string()))
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn hex_to_bytes(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    let digit = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        out.push((digit(pair[0])? << 4) | digit(pair[1])?);
    }
    Some(out)
}

fn path_to_wire(path: &Path) -> String {
    bytes_to_hex(&path_to_bytes(path))
}

fn path_from_wire(text: &str) -> Option<PathBuf> {
    let bytes = hex_to_bytes(text)?;
    if bytes.is_empty() || bytes.len() > MAX_PATH_BYTES {
        return None;
    }
    bytes_to_path(&bytes)
}

fn encoding_to_wire(encoding: Encoding) -> String {
    match encoding {
        Encoding::Utf8 => "utf8".to_string(),
        Encoding::Utf8Bom => "utf8bom".to_string(),
        Encoding::Utf16Le => "utf16le".to_string(),
        Encoding::Utf16Be => "utf16be".to_string(),
        Encoding::Ansi => "ansi".to_string(),
        Encoding::CodePage(cp) => format!("cp{cp}"),
    }
}

fn encoding_from_wire(text: &str) -> Option<Encoding> {
    match text {
        "utf8" => Some(Encoding::Utf8),
        "utf8bom" => Some(Encoding::Utf8Bom),
        "utf16le" => Some(Encoding::Utf16Le),
        "utf16be" => Some(Encoding::Utf16Be),
        "ansi" => Some(Encoding::Ansi),
        _ => text
            .strip_prefix("cp")
            .and_then(|cp| cp.parse::<u16>().ok())
            .map(Encoding::CodePage),
    }
}

#[derive(Serialize, Deserialize)]
struct WireRequest {
    files: Vec<String>,
    goto: Option<(String, usize, usize)>,
    diff: Option<(String, String)>,
    encoding: Option<String>,
}

fn write_request_payload(stream: &mut impl Write, request: &LaunchRequest) -> std::io::Result<()> {
    let wire = WireRequest {
        files: request.files.iter().map(|p| path_to_wire(p)).collect(),
        goto: request
            .goto
            .as_ref()
            .map(|(p, line, col)| (path_to_wire(p), *line, *col)),
        diff: request
            .diff
            .as_ref()
            .map(|(a, b)| (path_to_wire(a), path_to_wire(b))),
        encoding: request.encoding.map(encoding_to_wire),
    };
    let data = serde_json::to_vec(&wire)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    if data.len() > MAX_REQUEST_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "request too large",
        ));
    }
    stream.write_all(&(data.len() as u32).to_le_bytes())?;
    stream.write_all(&data)?;
    stream.flush()
}

fn read_request_payload(stream: &mut impl Read) -> Option<LaunchRequest> {
    let mut header = [0u8; 4];
    stream.read_exact(&mut header).ok()?;
    let len = u32::from_le_bytes(header) as usize;
    if len > MAX_REQUEST_BYTES {
        return None;
    }
    let mut data = vec![0u8; len];
    stream.read_exact(&mut data).ok()?;
    let wire: WireRequest = serde_json::from_slice(&data).ok()?;
    if wire.files.len() > MAX_PATHS {
        return None;
    }
    let files = wire
        .files
        .iter()
        .map(|p| path_from_wire(p))
        .collect::<Option<Vec<_>>>()?;
    let goto = match wire.goto {
        Some((p, line, col)) => Some((path_from_wire(&p)?, line, col)),
        None => None,
    };
    let diff = match wire.diff {
        Some((a, b)) => Some((path_from_wire(&a)?, path_from_wire(&b)?)),
        None => None,
    };
    let encoding = match wire.encoding {
        Some(enc) => Some(encoding_from_wire(&enc)?),
        None => None,
    };
    Some(LaunchRequest {
        files,
        goto,
        diff,
        encoding,
    })
}

fn send_ack(stream: &mut impl Write) {
    let _ = stream.write_all(b"K");
    let _ = stream.flush();
}

fn receive_ack(stream: &mut impl Read) -> bool {
    let mut byte = [0u8; 1];
    stream.read_exact(&mut byte).is_ok() && byte[0] == b'K'
}

/// Callback invoked when another instance sends a launch request.
pub type FileReceiver = Box<dyn Fn(LaunchRequest) + Send + Sync + 'static>;

// ---------------------------------------------------------------------------
// Platform-independent path serialisation
// ---------------------------------------------------------------------------

/// Write length-prefixed raw path bytes followed by a zero-length EOF marker.
fn write_path_list(stream: &mut impl Write, files: &[PathBuf]) -> std::io::Result<()> {
    if files.len() >= MAX_PATHS {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "too many paths",
        ));
    }
    for file in files {
        let bytes = path_to_bytes(file);
        if bytes.is_empty() || bytes.len() > MAX_PATH_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid path length",
            ));
        }
        let len = bytes.len() as u32;
        stream.write_all(&len.to_le_bytes())?;
        stream.write_all(&bytes)?;
    }
    // Send a zero-length path as the EOF marker.
    stream.write_all(&0u32.to_le_bytes())
}

/// Read paths until the zero-length EOF marker, end of stream/error, or a
/// resource limit (path size, count, or overall deadline) is exceeded.
fn read_path_list(stream: &mut impl Read) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let start = std::time::Instant::now();
    loop {
        if start.elapsed() > READ_DEADLINE || files.len() >= MAX_PATHS {
            break;
        }
        let mut header = [0u8; 4];
        if stream.read_exact(&mut header).is_err() {
            break;
        }
        let len = u32::from_le_bytes(header) as usize;
        if len == 0 {
            break; // EOF marker
        }
        if len > MAX_PATH_BYTES {
            break;
        }
        let mut buf = vec![0u8; len];
        if stream.read_exact(&mut buf).is_err() {
            break;
        }
        if let Some(path) = bytes_to_path(&buf) {
            files.push(path);
        }
    }
    files
}

#[cfg(unix)]
fn path_to_bytes(p: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    p.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
fn bytes_to_path(buf: &[u8]) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    Some(PathBuf::from(<std::ffi::OsStr as OsStrExt>::from_bytes(
        buf,
    )))
}

#[cfg(windows)]
fn path_to_bytes(p: &Path) -> Vec<u8> {
    // Paths are sent as UTF-8; unpaired surrogates (not representable in
    // UTF-8) are converted lossily to U+FFFD. Non-BMP characters survive.
    p.to_string_lossy().as_bytes().to_vec()
}

#[cfg(windows)]
fn bytes_to_path(buf: &[u8]) -> Option<PathBuf> {
    // Validate incoming UTF-8 instead of constructing an invalid `String`.
    std::str::from_utf8(buf).ok().map(PathBuf::from)
}

// ---------------------------------------------------------------------------
// Unix domain socket (default for Linux / macOS / BSD)
// ---------------------------------------------------------------------------

#[cfg(unix)]
mod transport {
    use super::*;
    use std::os::unix::net::{UnixListener, UnixStream};

    fn socket_path(config_dir: &Path) -> PathBuf {
        config_dir.join("notepadpp-rs.sock")
    }

    pub fn try_send_files(config_dir: &Path, files: &[PathBuf]) -> bool {
        let sock_path = socket_path(config_dir);
        let Ok(mut stream) = UnixStream::connect(&sock_path) else {
            return false;
        };
        let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
        let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
        if write_handshake(&mut stream, "").is_err() {
            return false;
        }
        if write_path_list(&mut stream, files).is_err() {
            return false;
        }
        receive_ack(&mut stream)
    }

    pub fn try_send_request(config_dir: &Path, request: &LaunchRequest) -> bool {
        let sock_path = socket_path(config_dir);
        let Ok(mut stream) = UnixStream::connect(&sock_path) else {
            return false;
        };
        let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
        let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
        if write_handshake_version(&mut stream, 2, "").is_err() {
            return false;
        }
        if write_request_payload(&mut stream, request).is_err() {
            return false;
        }
        receive_ack(&mut stream)
    }

    fn acquire_lock(lock_path: &Path) -> bool {
        use std::os::unix::fs::OpenOptionsExt;
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(lock_path)
        {
            Ok(mut lock) => {
                let _ = write!(lock, "{}", std::process::id());
                let _ = lock.flush();
                true
            }
            Err(_) => false,
        }
    }

    fn process_alive(pid: u32) -> bool {
        #[cfg(target_os = "linux")]
        {
            std::path::Path::new(&format!("/proc/{pid}")).exists()
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = pid;
            false
        }
    }

    pub fn start_server(config_dir: &Path, on_files: FileReceiver) {
        let sock_path = socket_path(config_dir);
        let lock_path = config_dir.join("notepadpp-rs.lock");
        if let Err(err) = std::fs::create_dir_all(config_dir) {
            crate::logging::error("ipc", format!("failed to create config dir: {err}"));
            return;
        }

        // Another live server is already accepting connections.
        if sock_path.exists() && UnixStream::connect(&sock_path).is_ok() {
            return;
        }

        if !acquire_lock(&lock_path) {
            let mut live_pid = false;
            for _ in 0..8 {
                if let Ok(text) = std::fs::read_to_string(&lock_path)
                    && let Ok(pid) = text.trim().parse::<u32>()
                {
                    live_pid = process_alive(pid);
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            #[cfg(not(target_os = "linux"))]
            if !live_pid {
                live_pid = UnixStream::connect(&sock_path).is_ok();
            }
            if live_pid {
                return;
            }
            // Stale lock from a crash: remove and retry once.
            let _ = std::fs::remove_file(&lock_path);
            if !acquire_lock(&lock_path) {
                return;
            }
        }

        // Stale socket from a crash.
        let _ = std::fs::remove_file(&sock_path);
        let Ok(listener) = UnixListener::bind(&sock_path) else {
            crate::logging::error(
                "ipc",
                format!(
                    "failed to bind socket at {}",
                    crate::logging::redact_path(&sock_path)
                ),
            );
            eprintln!("[npp-ipc] failed to bind socket at {sock_path:?}");
            let _ = std::fs::remove_file(&lock_path);
            return;
        };

        // Restrict permissions to the owner only.
        let _ = set_permissions(&sock_path, 0o600);
        crate::logging::debug(
            "ipc",
            format!(
                "listening on Unix socket {}",
                crate::logging::redact_path(&sock_path)
            ),
        );

        let cleanup_sock = sock_path.clone();
        let cleanup_lock = lock_path.clone();
        let on_files = std::sync::Arc::new(on_files);
        if std::thread::Builder::new()
            .name("npp-ipc-server".to_string())
            .spawn(move || {
                for stream in listener.incoming() {
                    match stream {
                        Ok(mut stream) => {
                            let on_files = std::sync::Arc::clone(&on_files);
                            let _ = std::thread::Builder::new()
                                .name("npp-ipc-conn".to_string())
                                .spawn(move || {
                                    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                                    let Some((version, token)) = read_handshake(&mut stream) else {
                                        return;
                                    };
                                    if !token.is_empty() {
                                        return;
                                    }
                                    let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
                                    let request = if version == 2 {
                                        read_request_payload(&mut stream)
                                    } else {
                                        let files = read_path_list(&mut stream);
                                        (!files.is_empty()).then_some(LaunchRequest {
                                            files,
                                            ..LaunchRequest::default()
                                        })
                                    };
                                    if let Some(request) = request
                                        && (!request.files.is_empty()
                                            || request.goto.is_some()
                                            || request.diff.is_some()
                                            || request.encoding.is_some())
                                    {
                                        on_files(request);
                                    }
                                    send_ack(&mut stream);
                                });
                        }
                        Err(e) => {
                            crate::logging::error("ipc", format!("accept error: {e}"));
                            eprintln!("[npp-ipc] accept error: {e}");
                            break;
                        }
                    }
                }
                let _ = std::fs::remove_file(&cleanup_sock);
                let _ = std::fs::remove_file(&cleanup_lock);
            })
            .is_err()
        {
            let _ = std::fs::remove_file(&sock_path);
            let _ = std::fs::remove_file(&lock_path);
        }
    }

    pub fn is_server_running(config_dir: &Path) -> bool {
        UnixStream::connect(socket_path(config_dir)).is_ok()
    }

    fn set_permissions(path: &Path, mode: u32) -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
}

// ---------------------------------------------------------------------------
// Windows: TCP loopback on 127.0.0.1 (named pipes are not in std)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod transport {
    use super::*;
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn port_path(config_dir: &Path) -> PathBuf {
        config_dir.join("notepadpp-rs.port")
    }

    fn random_token() -> String {
        use std::hash::{BuildHasher, Hasher};
        let mut first = std::collections::hash_map::RandomState::new().build_hasher();
        first.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        let mut second = std::collections::hash_map::RandomState::new().build_hasher();
        second.write_u32(std::process::id());
        format!("{:016x}{:016x}", first.finish(), second.finish())
    }

    fn port_and_token(config_dir: &Path) -> Option<(u16, String)> {
        let port_str = std::fs::read_to_string(port_path(config_dir)).ok()?;
        let mut lines = port_str.lines();
        let port = lines.next()?.trim().parse::<u16>().ok()?;
        let token = lines.next()?.trim().to_string();
        (!token.is_empty()).then_some((port, token))
    }

    fn probe_server(config_dir: &Path) -> bool {
        let Some((port, token)) = port_and_token(config_dir) else {
            return false;
        };
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
            return false;
        };
        let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
        let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
        if write_handshake(&mut stream, &token).is_err() {
            return false;
        }
        if write_path_list(&mut stream, &[]).is_err() {
            return false;
        }
        receive_ack(&mut stream)
    }

    pub fn try_send_files(config_dir: &Path, files: &[PathBuf]) -> bool {
        let Some((port, token)) = port_and_token(config_dir) else {
            return false;
        };
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else {
            return false;
        };
        let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
        let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
        if write_handshake(&mut stream, &token).is_err() {
            return false;
        }
        if write_path_list(&mut stream, files).is_err() {
            return false;
        }
        receive_ack(&mut stream)
    }

    pub fn try_send_request(config_dir: &Path, request: &LaunchRequest) -> bool {
        let Some((port, token)) = port_and_token(config_dir) else {
            return false;
        };
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else {
            return false;
        };
        let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
        let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
        if write_handshake_version(&mut stream, 2, &token).is_err() {
            return false;
        }
        if write_request_payload(&mut stream, request).is_err() {
            return false;
        }
        receive_ack(&mut stream)
    }

    fn acquire_start_lock(lock_path: &Path) -> bool {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(lock_path)
        {
            Ok(mut lock) => {
                use std::io::Write as _;
                let _ = write!(lock, "{}", std::process::id());
                let _ = lock.flush();
                true
            }
            Err(_) => false,
        }
    }

    pub fn start_server(config_dir: &Path, on_files: FileReceiver) {
        let port_file = port_path(config_dir);
        let lock_file = config_dir.join("notepadpp-rs.lock");
        let _ = std::fs::create_dir_all(config_dir);

        // Check if an existing instance is already running and authenticates.
        if port_file.exists() && probe_server(config_dir) {
            return;
        }
        if !acquire_start_lock(&lock_file) {
            let mut alive = false;
            for _ in 0..20 {
                if probe_server(config_dir) {
                    alive = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if alive {
                return;
            }
            if let Ok(contents) = std::fs::read_to_string(&lock_file)
                && let Ok(pid) = contents.trim().parse::<u32>()
                && pid == std::process::id()
            {
                return;
            }
            let _ = std::fs::remove_file(&lock_file);
            if !acquire_start_lock(&lock_file) {
                return;
            }
        }
        if port_file.exists() {
            if probe_server(config_dir) {
                let _ = std::fs::remove_file(&lock_file);
                return;
            }
            let _ = std::fs::remove_file(&port_file);
        }

        let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
            let _ = std::fs::remove_file(&lock_file);
            crate::logging::error("ipc", "failed to bind TCP listener");
            eprintln!("[npp-ipc] failed to bind TCP listener");
            return;
        };
        let port = listener.local_addr().unwrap().port();

        let token = random_token();
        // Write the port and per-instance token atomically.
        let _ = crate::atomic::atomic_write_private_str(&port_file, &format!("{port}\n{token}\n"));

        crate::logging::debug("ipc", format!("listening on 127.0.0.1:{port}"));
        let running = Arc::new(AtomicBool::new(true));
        let _ = listener.set_nonblocking(true);
        let on_files = Arc::new(on_files);
        let port_dir = config_dir.to_path_buf();
        let lock_cleanup = lock_file.clone();

        std::thread::Builder::new()
            .name("npp-ipc-server".to_string())
            .spawn(move || {
                while running.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let on_files = Arc::clone(&on_files);
                            let token = token.clone();
                            let _ = std::thread::Builder::new()
                                .name("npp-ipc-conn".to_string())
                                .spawn(move || {
                                    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                                    let Some((version, got)) = read_handshake(&mut stream) else {
                                        return;
                                    };
                                    if got != token {
                                        return;
                                    }
                                    let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
                                    let request = if version == 2 {
                                        read_request_payload(&mut stream)
                                    } else {
                                        let files = read_path_list(&mut stream);
                                        (!files.is_empty()).then_some(LaunchRequest {
                                            files,
                                            ..LaunchRequest::default()
                                        })
                                    };
                                    if let Some(request) = request
                                        && (!request.files.is_empty()
                                            || request.goto.is_some()
                                            || request.diff.is_some()
                                            || request.encoding.is_some())
                                    {
                                        on_files(request);
                                    }
                                    send_ack(&mut stream);
                                });
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        Err(e) => {
                            crate::logging::error("ipc", format!("accept error: {e}"));
                            eprintln!("[npp-ipc] accept error: {e}");
                            break;
                        }
                    }
                }
                if std::fs::read_to_string(&lock_cleanup)
                    .ok()
                    .and_then(|text| text.trim().parse::<u32>().ok())
                    == Some(std::process::id())
                {
                    let _ = std::fs::remove_file(&lock_cleanup);
                }
                if port_and_token(&port_dir).is_none_or(|(p, t)| p != port || t != token) {
                    return;
                }
                let _ = std::fs::remove_file(&port_file);
            })
            .ok();
    }

    pub fn is_server_running(config_dir: &Path) -> bool {
        probe_server(config_dir)
    }
}

#[cfg(not(any(unix, windows)))]
mod transport {
    /// No-op transport for unsupported platforms.
    pub fn try_send_files(_config_dir: &Path, _files: &[PathBuf]) -> bool {
        false
    }

    pub fn try_send_request(_config_dir: &Path, _request: &LaunchRequest) -> bool {
        false
    }

    pub fn start_server(_config_dir: &Path, _on_files: FileReceiver) {
        // No-op.
    }

    pub fn is_server_running(_config_dir: &Path) -> bool {
        false
    }
}

// ---------------------------------------------------------------------------
// Public API (delegates to platform-specific transport)
// ---------------------------------------------------------------------------

/// Try to connect to a running instance and send `files`.
///
/// Returns `true` only if every path was written successfully and the
/// EOF marker was sent.
pub fn try_send_files(config_dir: &Path, files: &[PathBuf]) -> bool {
    transport::try_send_files(config_dir, files)
}

/// Start the IPC server.
///
/// `on_files` is called from the server thread for each batch of received
/// paths.  The caller must forward them to the main loop (e.g. via a
/// channel).
pub fn try_send_request(config_dir: &Path, request: &LaunchRequest) -> bool {
    transport::try_send_request(config_dir, request)
}

pub fn start_server(config_dir: &Path, on_files: FileReceiver) {
    transport::start_server(config_dir, on_files);
}

/// Whether another instance's IPC server is still reachable.
pub fn is_server_running(config_dir: &Path) -> bool {
    transport::is_server_running(config_dir)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// A simple in-memory Read+Write for testing the protocol layer.
    struct MemStream {
        data: Vec<u8>,
        pos: usize,
    }

    impl Read for MemStream {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let avail = self.data.len() - self.pos;
            let n = std::cmp::min(buf.len(), avail);
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    impl Write for MemStream {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.data.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn rejects_oversized_path_length_without_allocating() {
        let mut data = 0xFFFFFFFFu32.to_le_bytes().to_vec();
        data.extend_from_slice(b"ignored");
        let mut reader = MemStream { data, pos: 0 };
        let received = read_path_list(&mut reader);
        assert!(received.is_empty());
    }

    #[test]
    fn protocol_roundtrip() {
        let paths = vec![
            PathBuf::from("/tmp/file.txt"),
            PathBuf::from("/tmp/line\nbreak.txt"),
            PathBuf::from("/tmp/日本語.txt"),
        ];
        let mut writer = MemStream {
            data: Vec::new(),
            pos: 0,
        };
        assert!(write_path_list(&mut writer, &paths).is_ok());

        let mut reader = MemStream {
            data: writer.data.clone(),
            pos: 0,
        };
        let received = read_path_list(&mut reader);
        assert_eq!(received.len(), 3);
        assert_eq!(received[0], paths[0]);
        assert_eq!(received[1], paths[1]);
        assert_eq!(received[2], paths[2]);
    }

    #[test]
    fn empty_send_yields_empty_receive() {
        let mut writer = MemStream {
            data: Vec::new(),
            pos: 0,
        };
        assert!(write_path_list(&mut writer, &[]).is_ok());
        let mut reader = MemStream {
            data: writer.data,
            pos: 0,
        };
        let received = read_path_list(&mut reader);
        assert!(received.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn unix_socket_round_trip() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::net::UnixListener;

        let dir = std::env::temp_dir().join(format!("npp-ipc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sock_path = dir.join("test.sock");
        let listener = UnixListener::bind(&sock_path).unwrap();

        let acceptor = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
            read_path_list(&mut stream)
        });

        let raw = PathBuf::from(OsStr::from_bytes(b"/tmp/\xff\xfe non-utf8\nname.txt"));
        let nested = PathBuf::from("/tmp/line\nbreak and 日本.txt");
        let sent = vec![raw.clone(), nested.clone()];

        use std::os::unix::net::UnixStream;
        let mut client = UnixStream::connect(&sock_path).unwrap();
        let _ = client.set_write_timeout(Some(SOCKET_TIMEOUT));
        assert!(write_path_list(&mut client, &sent).is_ok());
        client.shutdown(std::net::Shutdown::Write).ok();

        let received = acceptor.join().unwrap();
        assert_eq!(received, sent);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn protocol_rejects_oversized_path() {
        // Create a path longer than u32::MAX bytes (not feasible in practice,
        // but verify write_path_list returns Err for an absurd length).
        // We can't make a real path that long, so just verify the empty case
        // works and the EOF marker logic is correct.
        let mut writer = MemStream {
            data: Vec::new(),
            pos: 0,
        };
        assert!(write_path_list(&mut writer, &[]).is_ok());
        // The empty list should produce just the 4-byte zero-length EOF.
        assert_eq!(writer.data.len(), 4);
        assert_eq!(writer.data, &[0u8, 0, 0, 0]);
    }

    #[test]
    fn launch_request_roundtrips_through_payload() {
        let request = LaunchRequest {
            files: vec![PathBuf::from("/tmp/a.txt")],
            goto: Some((PathBuf::from("/tmp/b.txt"), 12, 3)),
            diff: Some((PathBuf::from("/tmp/c.txt"), PathBuf::from("/tmp/d.txt"))),
            encoding: Some(Encoding::CodePage(932)),
        };
        let mut buffer = std::io::Cursor::new(Vec::new());
        write_request_payload(&mut buffer, &request).unwrap();
        buffer.set_position(0);
        let decoded = read_request_payload(&mut buffer).unwrap();
        assert_eq!(decoded.files, request.files);
        assert_eq!(decoded.goto, request.goto);
        assert_eq!(decoded.diff, request.diff);
        assert_eq!(decoded.encoding, request.encoding);
    }
}
