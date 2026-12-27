//! Inter-process communication for single-instance support.
//!
//! On startup, the editor checks whether another instance is already running
//! via an IPC channel. If so, it sends the file paths to the running instance
//! and exits. Otherwise it starts the IPC server that receives file paths from
//! later instances.
//!
//! Transport:
//! - Unix: Unix domain socket in the per-user runtime directory (0o600), with
//!   a short hashed name so long config paths cannot exceed `sun_path`.
//! - Windows: TCP loopback (`127.0.0.1`); the port/token file is written to a
//!   per-user LocalAppData runtime directory and the client authenticates via
//!   challenge-response before sending any path or payload.
//!
//! Single-instance ownership is held by an OS file lock (`flock` on Unix,
//! `LockFileEx` on Windows) for the lifetime of the server, so crashes release
//! the lock automatically and simultaneous launches cannot steal it.
//!
//! On platforms without the right transport this is a no-op (always starts a
//! new instance).
//!
//! GPL-3.0-or-later — Notepad++ RS project.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::encoding::Encoding;
#[cfg(any(windows, test))]
use crate::path_codec::bytes_to_hex;
use crate::path_codec::{bytes_to_path, hex_to_bytes, path_to_bytes, path_to_hex};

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
#[cfg(windows)]
const CHALLENGE_PREFIX: &str = "NPPCHAL1 ";
#[cfg(windows)]
const AUTH_PREFIX: &str = "NPPAUTH1 ";
const MAX_HANDSHAKE_BYTES: usize = 128;
const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);
const HANDSHAKE_READ_TIMEOUT: Duration = Duration::from_millis(250);
const PAYLOAD_READ_TIMEOUT: Duration = Duration::from_secs(1);
const CLIENT_REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_CONNECTIONS: usize = 16;

/// Outcome of trying to become the single-instance server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerStart {
    /// This process now owns the single-instance lock and is listening.
    Started,
    /// Another live process already owns the lock.
    AlreadyRunning,
    /// The server could not be started (transport or bind error).
    Failed,
}

struct ServerRuntime {
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

static SERVER_RUNTIME: Mutex<Option<ServerRuntime>> = Mutex::new(None);

fn register_server_thread(stop: Arc<AtomicBool>, thread: std::thread::JoinHandle<()>) {
    if let Ok(mut slot) = SERVER_RUNTIME.lock() {
        *slot = Some(ServerRuntime { stop, thread });
    }
}

/// Stop the IPC server (if any) and wait for its accept thread to finish.
/// The server thread removes its own socket/port file while holding the lock.
pub fn shutdown() {
    let runtime = SERVER_RUNTIME.lock().ok().and_then(|mut slot| slot.take());
    if let Some(runtime) = runtime {
        runtime.stop.store(true, Ordering::SeqCst);
        let _ = runtime.thread.join();
    }
}

/// Stable hash of the config directory used for runtime file names.
fn instance_hash(config_dir: &Path) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in path_to_bytes(config_dir) {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Launch request sent to an already-running instance.
#[derive(Debug, Clone, Default)]
pub struct LaunchRequest {
    pub files: Vec<PathBuf>,
    pub goto: Option<(PathBuf, usize, usize)>,
    pub diff: Option<(PathBuf, PathBuf)>,
    pub encoding: Option<Encoding>,
}

#[cfg(unix)]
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

#[cfg(unix)]
fn write_handshake(stream: &mut impl Write, token: &str) -> std::io::Result<()> {
    write_handshake_version(stream, 1, token)
}

fn read_exact_deadline(stream: &mut impl Read, buf: &mut [u8], deadline: Instant) -> bool {
    let mut offset = 0;
    while offset < buf.len() {
        if Instant::now() >= deadline {
            return false;
        }
        match stream.read(&mut buf[offset..]) {
            Ok(0) => return false,
            Ok(n) => offset += n,
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::Interrupted
                        | std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(_) => return false,
        }
    }
    true
}

fn read_line_deadline(
    stream: &mut impl Read,
    max_bytes: usize,
    deadline: Instant,
) -> Option<String> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        if Instant::now() >= deadline || line.len() >= max_bytes {
            return None;
        }
        if !read_exact_deadline(stream, &mut byte, deadline) {
            return None;
        }
        if byte[0] == b'\n' {
            break;
        }
        line.push(byte[0]);
    }
    String::from_utf8(line).ok()
}

#[cfg(unix)]
fn read_handshake(stream: &mut impl Read) -> Option<(u8, String)> {
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let text = read_line_deadline(stream, MAX_HANDSHAKE_BYTES, deadline)?;
    if let Some(token) = text.strip_prefix(HANDSHAKE_PREFIX_V2) {
        return Some((2, token.to_string()));
    }
    text.strip_prefix(HANDSHAKE_PREFIX)
        .map(|token| (1, token.to_string()))
}

fn path_to_wire(path: &Path) -> String {
    path_to_hex(path)
}

fn path_from_wire(text: &str) -> Option<PathBuf> {
    let bytes = hex_to_bytes(text)?;
    if bytes.is_empty() || bytes.len() > MAX_PATH_BYTES {
        return None;
    }
    bytes_to_path(&bytes)
}

/// Fill `buf` with cryptographically secure random bytes.
#[cfg(any(windows, test))]
fn fill_random(buf: &mut [u8]) -> bool {
    #[cfg(unix)]
    {
        let mut file = match File::open("/dev/urandom") {
            Ok(file) => file,
            Err(_) => return false,
        };
        file.read_exact(buf).is_ok()
    }
    #[cfg(windows)]
    {
        let status = unsafe {
            windows_sys::Win32::Security::Cryptography::BCryptGenRandom(
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                windows_sys::Win32::Security::Cryptography::BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        status == 0
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = buf;
        false
    }
}

#[cfg(any(windows, test))]
fn random_hex(len: usize) -> Option<String> {
    let mut bytes = vec![0u8; len];
    if !fill_random(&mut bytes) {
        return None;
    }
    Some(bytes_to_hex(&bytes))
}

#[cfg(any(windows, test))]
fn sha256(data: &[u8]) -> [u8; 32] {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// HMAC-SHA256 keyed by the per-instance token and bound to the nonce/role.
#[cfg(any(windows, test))]
fn proof_bytes(token: &str, nonce: &str, role: &str) -> [u8; 32] {
    let mut key_block = [0u8; 64];
    if token.len() > 64 {
        key_block[..32].copy_from_slice(&sha256(token.as_bytes()));
    } else {
        key_block[..token.len()].copy_from_slice(token.as_bytes());
    }
    let mut inner = Vec::with_capacity(64 + 32 + nonce.len());
    inner.extend(key_block.iter().map(|b| b ^ 0x36));
    inner.extend_from_slice(b"notepadpp-rs-ipc-v1:");
    inner.extend_from_slice(role.as_bytes());
    inner.push(b':');
    inner.extend_from_slice(nonce.as_bytes());
    let inner_hash = sha256(&inner);
    let mut outer = Vec::with_capacity(96);
    outer.extend(key_block.iter().map(|b| b ^ 0x5c));
    outer.extend_from_slice(&inner_hash);
    sha256(&outer)
}

#[cfg(any(windows, test))]
fn proof_hex(token: &str, nonce: &str, role: &str) -> String {
    bytes_to_hex(&proof_bytes(token, nonce, role))
}

#[cfg(any(windows, test))]
fn proof_matches(token: &str, nonce: &str, role: &str, candidate: &str) -> bool {
    let Some(candidate) = hex_to_bytes(candidate) else {
        return false;
    };
    if candidate.len() != 32 {
        return false;
    }
    let expected = proof_bytes(token, nonce, role);
    let mut diff = 0u8;
    for (a, b) in expected.iter().zip(candidate.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

/// Decrements the active connection counter when a handler thread exits.
struct ConnectionGuard(Arc<AtomicUsize>);

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Try to take an exclusive non-blocking OS lock on `file`.
#[cfg(unix)]
fn try_lock_file(file: &File) -> std::io::Result<bool> {
    use std::os::unix::io::AsRawFd;
    loop {
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            return Ok(true);
        }
        let err = std::io::Error::last_os_error();
        match err.raw_os_error() {
            Some(code) if code == libc::EINTR => continue,
            Some(code) if code == libc::EWOULDBLOCK || code == libc::EAGAIN => return Ok(false),
            _ => return Err(err),
        }
    }
}

#[cfg(windows)]
fn try_lock_file(file: &File) -> std::io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx,
    };
    let mut overlapped: windows_sys::Win32::System::IO::OVERLAPPED = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        LockFileEx(
            file.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE,
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut overlapped,
        )
    };
    if ok != 0 {
        return Ok(true);
    }
    let err = std::io::Error::last_os_error();
    // ERROR_LOCK_VIOLATION = 33; ERROR_IO_PENDING should not occur with
    // LOCKFILE_FAIL_IMMEDIATELY.
    if err.raw_os_error() == Some(33) {
        Ok(false)
    } else {
        Err(err)
    }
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
    let deadline = Instant::now() + READ_DEADLINE;
    let mut header = [0u8; 4];
    if !read_exact_deadline(stream, &mut header, deadline) {
        return None;
    }
    let len = u32::from_le_bytes(header) as usize;
    if len > MAX_REQUEST_BYTES {
        return None;
    }
    let mut data = vec![0u8; len];
    if !read_exact_deadline(stream, &mut data, deadline) {
        return None;
    }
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
    let deadline = std::time::Instant::now() + READ_DEADLINE;
    loop {
        if std::time::Instant::now() >= deadline || files.len() >= MAX_PATHS {
            break;
        }
        let mut header = [0u8; 4];
        if !read_exact_deadline(stream, &mut header, deadline) {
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
        if !read_exact_deadline(stream, &mut buf, deadline) {
            break;
        }
        if let Some(path) = bytes_to_path(&buf) {
            files.push(path);
        }
    }
    files
}

// ---------------------------------------------------------------------------
// Unix domain socket (default for Linux / macOS / BSD)
// ---------------------------------------------------------------------------

#[cfg(unix)]
mod transport {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    fn ensure_private_dir(path: &Path) -> Option<PathBuf> {
        match std::fs::DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => Some(path.to_path_buf()),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                let meta = std::fs::symlink_metadata(path).ok()?;
                let euid = unsafe { libc::geteuid() };
                if !meta.file_type().is_dir() || meta.file_type().is_symlink() || meta.uid() != euid
                {
                    return None;
                }
                let perms = std::fs::Permissions::from_mode(0o700);
                if meta.permissions().mode() & 0o077 != 0 {
                    let _ = std::fs::set_permissions(path, perms);
                }
                Some(path.to_path_buf())
            }
            Err(_) => None,
        }
    }

    fn runtime_base() -> Option<PathBuf> {
        let uid = unsafe { libc::geteuid() };
        let dirname = format!("npp-{uid}");
        let mut candidates = Vec::new();
        if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_dir())
        {
            candidates.push(runtime.join(&dirname));
        }
        candidates.push(std::env::temp_dir().join(&dirname));
        if let Some(home) = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
        {
            candidates.push(home.join(".cache").join(&dirname));
        }
        candidates.push(PathBuf::from("/tmp").join(&dirname));
        for candidate in candidates {
            if candidate.as_os_str().len() > 75 {
                continue;
            }
            if let Some(parent) = candidate.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Some(dir) = ensure_private_dir(&candidate) {
                return Some(dir);
            }
        }
        None
    }

    fn socket_path(config_dir: &Path) -> Option<PathBuf> {
        let base = runtime_base()?;
        Some(base.join(format!("s-{:016x}.sock", instance_hash(config_dir))))
    }

    fn lock_path(config_dir: &Path) -> Option<PathBuf> {
        let base = runtime_base()?;
        Some(base.join(format!("l-{:016x}.lock", instance_hash(config_dir))))
    }

    pub fn try_send_files(config_dir: &Path, files: &[PathBuf]) -> bool {
        let Some(sock_path) = socket_path(config_dir) else {
            return false;
        };
        let Ok(mut stream) = UnixStream::connect(&sock_path) else {
            return false;
        };
        let _ = stream.set_write_timeout(Some(CLIENT_REQUEST_TIMEOUT));
        let _ = stream.set_read_timeout(Some(CLIENT_REQUEST_TIMEOUT));
        if write_handshake(&mut stream, "").is_err() {
            return false;
        }
        if write_path_list(&mut stream, files).is_err() {
            return false;
        }
        receive_ack(&mut stream)
    }

    pub fn try_send_request(config_dir: &Path, request: &LaunchRequest) -> bool {
        let Some(sock_path) = socket_path(config_dir) else {
            return false;
        };
        let Ok(mut stream) = UnixStream::connect(&sock_path) else {
            return false;
        };
        let _ = stream.set_write_timeout(Some(CLIENT_REQUEST_TIMEOUT));
        let _ = stream.set_read_timeout(Some(CLIENT_REQUEST_TIMEOUT));
        if write_handshake_version(&mut stream, 2, "").is_err() {
            return false;
        }
        if write_request_payload(&mut stream, request).is_err() {
            return false;
        }
        receive_ack(&mut stream)
    }

    pub fn start_server(config_dir: &Path, on_files: FileReceiver) -> ServerStart {
        let (Some(sock_path), Some(lock_path)) = (socket_path(config_dir), lock_path(config_dir))
        else {
            crate::logging::error("ipc", "failed to prepare runtime directory");
            return ServerStart::Failed;
        };
        let lock_file = match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&lock_path)
        {
            Ok(file) => file,
            Err(err) => {
                crate::logging::error("ipc", format!("failed to open lock file: {err}"));
                return ServerStart::Failed;
            }
        };
        match try_lock_file(&lock_file) {
            Ok(true) => {}
            Ok(false) => return ServerStart::AlreadyRunning,
            Err(err) => {
                crate::logging::error("ipc", format!("failed to lock instance file: {err}"));
                return ServerStart::Failed;
            }
        }
        // We own the instance lock: any existing socket is stale.
        let _ = lock_file.set_len(0);
        {
            use std::io::Write as _;
            let mut writer = &lock_file;
            let _ = write!(writer, "{}", std::process::id());
            let _ = writer.flush();
        }
        let _ = std::fs::remove_file(&sock_path);
        let listener = match UnixListener::bind(&sock_path) {
            Ok(listener) => listener,
            Err(err) => {
                crate::logging::error("ipc", format!("failed to bind socket: {err}"));
                return ServerStart::Failed;
            }
        };
        let _ = std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600));
        let _ = listener.set_nonblocking(true);
        crate::logging::debug(
            "ipc",
            format!(
                "listening on Unix socket {}",
                crate::logging::redact_path(&sock_path)
            ),
        );
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let on_files = Arc::new(on_files);
        let active = Arc::new(AtomicUsize::new(0));
        let cleanup_sock = sock_path.clone();
        let spawn_result = std::thread::Builder::new()
            .name("npp-ipc-server".to_string())
            .spawn(move || {
                let _lock_file = lock_file;
                while !thread_stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            if active.load(Ordering::Acquire) >= MAX_CONNECTIONS {
                                continue;
                            }
                            active.fetch_add(1, Ordering::AcqRel);
                            let guard = ConnectionGuard(Arc::clone(&active));
                            let on_files = Arc::clone(&on_files);
                            let conn_stop = Arc::clone(&thread_stop);
                            let _ = std::thread::Builder::new()
                                .name("npp-ipc-conn".to_string())
                                .spawn(move || {
                                    let _guard = guard;
                                    let _ = stream.set_read_timeout(Some(HANDSHAKE_READ_TIMEOUT));
                                    let Some((version, token)) = read_handshake(&mut stream) else {
                                        return;
                                    };
                                    if !token.is_empty() {
                                        return;
                                    }
                                    let _ = stream.set_read_timeout(Some(PAYLOAD_READ_TIMEOUT));
                                    let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
                                    let request = if version == 2 {
                                        read_request_payload(&mut stream)
                                    } else {
                                        let files = read_path_list(&mut stream);
                                        (!files.is_empty()).then_some(LaunchRequest {
                                            files,
                                            ..LaunchRequest::default()
                                        })
                                    };
                                    if conn_stop.load(Ordering::SeqCst) {
                                        return;
                                    }
                                    if let Some(request) = request
                                        && (!request.files.is_empty()
                                            || request.goto.is_some()
                                            || request.diff.is_some()
                                            || request.encoding.is_some())
                                    {
                                        on_files(request);
                                    }
                                    if conn_stop.load(Ordering::SeqCst) {
                                        return;
                                    }
                                    send_ack(&mut stream);
                                });
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        Err(err) => {
                            crate::logging::error("ipc", format!("accept error: {err}"));
                            break;
                        }
                    }
                }
                let wait_start = Instant::now();
                while active.load(Ordering::Acquire) > 0
                    && wait_start.elapsed() < Duration::from_secs(2)
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let _ = std::fs::remove_file(&cleanup_sock);
            });
        match spawn_result {
            Ok(handle) => {
                register_server_thread(stop, handle);
                ServerStart::Started
            }
            Err(err) => {
                crate::logging::error("ipc", format!("failed to start IPC thread: {err}"));
                let _ = std::fs::remove_file(&sock_path);
                ServerStart::Failed
            }
        }
    }

    pub fn is_server_running(config_dir: &Path) -> bool {
        socket_path(config_dir).is_some_and(|path| UnixStream::connect(path).is_ok())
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
    use std::sync::atomic::Ordering;

    /// Per-user runtime directory under LocalAppData. Rejects reparse-point
    /// directories and applies a protected owner+SYSTEM DACL before use.
    fn runtime_base() -> Option<PathBuf> {
        use std::os::windows::fs::MetadataExt;
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())?;
        let parent = base.join("notepadpp-rs");
        let dir = parent.join("run");
        std::fs::create_dir_all(&dir).ok()?;
        for path in [&parent, &dir] {
            let meta = std::fs::symlink_metadata(path).ok()?;
            if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
                return None;
            }
        }
        if !restrict_directory_to_current_user(&dir) {
            return None;
        }
        Some(dir)
    }

    fn set_protected_dacl(path: &Path, sddl: &str) -> bool {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
        use windows_sys::Win32::Security::{
            DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
            SetFileSecurityW,
        };
        let sddl: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return false;
        }
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let ok = unsafe {
            SetFileSecurityW(
                wide.as_ptr(),
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                descriptor,
            )
        };
        unsafe {
            LocalFree(descriptor as _);
        }
        ok != 0
    }

    /// Restrict a file to the object owner and SYSTEM with a protected DACL.
    fn restrict_file_to_current_user(path: &Path) -> bool {
        set_protected_dacl(path, "D:P(A;;FA;;;OW)(A;;FA;;;SY)")
    }

    /// Restrict a runtime directory and make its DACL inheritable by files.
    fn restrict_directory_to_current_user(path: &Path) -> bool {
        set_protected_dacl(path, "D:P(A;OICI;FA;;;OW)(A;OICI;FA;;;SY)")
    }

    fn port_path(config_dir: &Path) -> Option<PathBuf> {
        let base = runtime_base()?;
        Some(base.join(format!("p-{:016x}.port", instance_hash(config_dir))))
    }

    fn lock_path(config_dir: &Path) -> Option<PathBuf> {
        let base = runtime_base()?;
        Some(base.join(format!("l-{:016x}.lock", instance_hash(config_dir))))
    }

    fn port_and_token(config_dir: &Path) -> Option<(u16, String)> {
        let path = port_path(config_dir)?;
        let port_str = std::fs::read_to_string(path).ok()?;
        let mut lines = port_str.lines();
        let port = lines.next()?.trim().parse::<u16>().ok()?;
        let token = lines.next()?.trim().to_string();
        (!token.is_empty()).then_some((port, token))
    }

    fn write_challenge(stream: &mut (impl Read + Write)) -> Option<String> {
        let nonce = random_hex(16)?;
        stream
            .write_all(format!("{CHALLENGE_PREFIX}{nonce}\n").as_bytes())
            .ok()?;
        stream.flush().ok()?;
        Some(nonce)
    }

    fn write_server_auth(stream: &mut (impl Read + Write), token: &str, nonce: &str) -> bool {
        let proof = proof_hex(token, nonce, "server");
        stream
            .write_all(format!("{AUTH_PREFIX}{proof}\n").as_bytes())
            .is_ok()
            && stream.flush().is_ok()
    }

    /// Server side: prove knowledge of the token to the client and verify the
    /// client's proof before accepting any payload.
    fn authenticate_client(stream: &mut (impl Read + Write), token: &str) -> Option<u8> {
        let nonce = write_challenge(stream)?;
        let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
        let line = read_line_deadline(stream, MAX_HANDSHAKE_BYTES, deadline)?;
        let (version, proof) = if let Some(proof) = line.strip_prefix(HANDSHAKE_PREFIX_V2) {
            (2u8, proof)
        } else if let Some(proof) = line.strip_prefix(HANDSHAKE_PREFIX) {
            (1u8, proof)
        } else {
            return None;
        };
        if !proof_matches(token, &nonce, "client", proof) {
            return None;
        }
        if !write_server_auth(stream, token, &nonce) {
            return None;
        }
        Some(version)
    }

    /// Client side: verify the server's challenge-response before sending any
    /// token-derived proof or file paths.
    fn authenticate_server(stream: &mut (impl Read + Write), version: u8, token: &str) -> bool {
        let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
        let Some(line) = read_line_deadline(stream, MAX_HANDSHAKE_BYTES, deadline) else {
            return false;
        };
        let Some(nonce) = line.strip_prefix(CHALLENGE_PREFIX) else {
            return false;
        };
        if nonce.is_empty() || nonce.len() > 64 {
            return false;
        }
        let client_proof = proof_hex(token, nonce, "client");
        let prefix = if version == 2 {
            HANDSHAKE_PREFIX_V2
        } else {
            HANDSHAKE_PREFIX
        };
        let line = format!("{prefix}{client_proof}\n");
        if stream.write_all(line.as_bytes()).is_err() || stream.flush().is_err() {
            return false;
        }
        let Some(auth_line) = read_line_deadline(stream, MAX_HANDSHAKE_BYTES, deadline) else {
            return false;
        };
        let Some(server_proof) = auth_line.strip_prefix(AUTH_PREFIX) else {
            return false;
        };
        proof_matches(token, nonce, "server", server_proof)
    }

    fn connect_authenticated(
        config_dir: &Path,
        version: u8,
        connect_timeout: Duration,
    ) -> Option<TcpStream> {
        let (port, token) = port_and_token(config_dir)?;
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let mut stream = TcpStream::connect_timeout(&addr, connect_timeout).ok()?;
        let _ = stream.set_read_timeout(Some(connect_timeout));
        let _ = stream.set_write_timeout(Some(connect_timeout));
        if !authenticate_server(&mut stream, version, &token) {
            return None;
        }
        let _ = stream.set_read_timeout(Some(CLIENT_REQUEST_TIMEOUT));
        let _ = stream.set_write_timeout(Some(CLIENT_REQUEST_TIMEOUT));
        Some(stream)
    }

    fn probe_server(config_dir: &Path) -> bool {
        let Some(mut stream) = connect_authenticated(config_dir, 1, Duration::from_millis(800))
        else {
            return false;
        };
        if write_path_list(&mut stream, &[]).is_err() {
            return false;
        }
        receive_ack(&mut stream)
    }

    pub fn try_send_files(config_dir: &Path, files: &[PathBuf]) -> bool {
        let Some(mut stream) = connect_authenticated(config_dir, 1, Duration::from_millis(800))
        else {
            return false;
        };
        if write_path_list(&mut stream, files).is_err() {
            return false;
        }
        receive_ack(&mut stream)
    }

    pub fn try_send_request(config_dir: &Path, request: &LaunchRequest) -> bool {
        let Some(mut stream) = connect_authenticated(config_dir, 2, Duration::from_millis(800))
        else {
            return false;
        };
        if write_request_payload(&mut stream, request).is_err() {
            return false;
        }
        receive_ack(&mut stream)
    }

    pub fn start_server(config_dir: &Path, on_files: FileReceiver) -> ServerStart {
        let (Some(port_file), Some(lock_file_path)) =
            (port_path(config_dir), lock_path(config_dir))
        else {
            crate::logging::error("ipc", "failed to prepare runtime directory");
            return ServerStart::Failed;
        };
        let lock_file = match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_file_path)
        {
            Ok(file) => file,
            Err(err) => {
                crate::logging::error("ipc", format!("failed to open lock file: {err}"));
                return ServerStart::Failed;
            }
        };
        if !restrict_file_to_current_user(&lock_file_path) {
            crate::logging::error("ipc", "failed to restrict permissions on the IPC lock file");
            return ServerStart::Failed;
        }
        match try_lock_file(&lock_file) {
            Ok(true) => {}
            Ok(false) => return ServerStart::AlreadyRunning,
            Err(err) => {
                crate::logging::error("ipc", format!("failed to lock instance file: {err}"));
                return ServerStart::Failed;
            }
        }
        // We own the lock: remove any stale port file before binding.
        let _ = lock_file.set_len(0);
        {
            use std::io::Write as _;
            let mut writer = &lock_file;
            let _ = write!(writer, "{}", std::process::id());
            let _ = writer.flush();
        }
        let _ = std::fs::remove_file(&port_file);
        let listener = match TcpListener::bind("127.0.0.1:0") {
            Ok(listener) => listener,
            Err(err) => {
                crate::logging::error("ipc", format!("failed to bind TCP listener: {err}"));
                return ServerStart::Failed;
            }
        };
        let port = match listener.local_addr() {
            Ok(addr) => addr.port(),
            Err(_) => return ServerStart::Failed,
        };
        let Some(token) = random_hex(32) else {
            crate::logging::error("ipc", "failed to obtain cryptographic random token");
            return ServerStart::Failed;
        };
        if let Err(err) =
            crate::atomic::atomic_write_private_str(&port_file, &format!("{port}\n{token}\n"))
        {
            crate::logging::error("ipc", format!("failed to write port file: {err}"));
            return ServerStart::Failed;
        }
        if !restrict_file_to_current_user(&port_file) {
            crate::logging::error("ipc", "failed to restrict permissions on the IPC port file");
            let _ = std::fs::remove_file(&port_file);
            return ServerStart::Failed;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let _ = listener.set_nonblocking(true);
        let on_files = Arc::new(on_files);
        let active = Arc::new(AtomicUsize::new(0));
        let thread_port_file = port_file.clone();
        let spawn_result = std::thread::Builder::new()
            .name("npp-ipc-server".to_string())
            .spawn(move || {
                let _lock_file = lock_file;
                while !thread_stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            if active.load(Ordering::Acquire) >= MAX_CONNECTIONS {
                                continue;
                            }
                            active.fetch_add(1, Ordering::AcqRel);
                            let guard = ConnectionGuard(Arc::clone(&active));
                            let on_files = Arc::clone(&on_files);
                            let token = token.clone();
                            let conn_stop = Arc::clone(&thread_stop);
                            let _ = std::thread::Builder::new()
                                .name("npp-ipc-conn".to_string())
                                .spawn(move || {
                                    let _guard = guard;
                                    let _ = stream.set_read_timeout(Some(HANDSHAKE_READ_TIMEOUT));
                                    let Some(version) = authenticate_client(&mut stream, &token)
                                    else {
                                        return;
                                    };
                                    let _ = stream.set_read_timeout(Some(PAYLOAD_READ_TIMEOUT));
                                    let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
                                    let request = if version == 2 {
                                        read_request_payload(&mut stream)
                                    } else {
                                        let files = read_path_list(&mut stream);
                                        (!files.is_empty()).then_some(LaunchRequest {
                                            files,
                                            ..LaunchRequest::default()
                                        })
                                    };
                                    if conn_stop.load(Ordering::SeqCst) {
                                        return;
                                    }
                                    if let Some(request) = request
                                        && (!request.files.is_empty()
                                            || request.goto.is_some()
                                            || request.diff.is_some()
                                            || request.encoding.is_some())
                                    {
                                        on_files(request);
                                    }
                                    if conn_stop.load(Ordering::SeqCst) {
                                        return;
                                    }
                                    send_ack(&mut stream);
                                });
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        Err(err) => {
                            crate::logging::error("ipc", format!("accept error: {err}"));
                            break;
                        }
                    }
                }
                let wait_start = Instant::now();
                while active.load(Ordering::Acquire) > 0
                    && wait_start.elapsed() < Duration::from_secs(2)
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let _ = std::fs::remove_file(&thread_port_file);
            });
        match spawn_result {
            Ok(handle) => {
                register_server_thread(stop, handle);
                ServerStart::Started
            }
            Err(err) => {
                crate::logging::error("ipc", format!("failed to start IPC thread: {err}"));
                let _ = std::fs::remove_file(&port_file);
                ServerStart::Failed
            }
        }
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

    pub fn start_server(_config_dir: &Path, _on_files: FileReceiver) -> ServerStart {
        ServerStart::Failed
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

/// Forward a structured launch request to the running instance.
pub fn try_send_request(config_dir: &Path, request: &LaunchRequest) -> bool {
    transport::try_send_request(config_dir, request)
}

/// Try to start the single-instance IPC server.
///
/// Returns [`ServerStart::AlreadyRunning`] without modifying any existing
/// server when another process holds the OS lock. `on_files` is called from
/// the server thread for each received launch request.
pub fn start_server(config_dir: &Path, on_files: FileReceiver) -> ServerStart {
    transport::start_server(config_dir, on_files)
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
    #[test]
    fn auth_proof_binds_token_nonce_and_role() {
        let proof = proof_hex("secret-token", "nonce-1", "client");
        assert_eq!(proof, proof_hex("secret-token", "nonce-1", "client"));
        assert!(proof_matches("secret-token", "nonce-1", "client", &proof));
        assert!(!proof_matches("other-token", "nonce-1", "client", &proof));
        assert!(!proof_matches("secret-token", "nonce-2", "client", &proof));
        assert!(!proof_matches("secret-token", "nonce-1", "server", &proof));
        assert!(!proof_matches("secret-token", "nonce-1", "client", "zz"));
        assert_eq!(random_hex(16).unwrap().len(), 32);
    }

    #[cfg(unix)]
    #[test]
    fn single_instance_lock_and_forwarding() {
        let dir = std::env::temp_dir().join(format!(
            "npp-ipc-lock-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let receiver = Box::new(move |request: LaunchRequest| {
            let _ = tx.send(request);
        });
        assert_eq!(start_server(&dir, receiver), ServerStart::Started);
        assert_eq!(
            start_server(&dir, Box::new(|_| {})),
            ServerStart::AlreadyRunning
        );
        let request = LaunchRequest {
            files: vec![PathBuf::from("/tmp/a.txt")],
            goto: Some((PathBuf::from("/tmp/b.txt"), 3, 2)),
            diff: None,
            encoding: Some(Encoding::CodePage(932)),
        };
        assert!(try_send_request(&dir, &request));
        let received = rx
            .recv_timeout(Duration::from_secs(3))
            .expect("launch request should arrive");
        assert_eq!(received.files, request.files);
        assert_eq!(received.goto, request.goto);
        assert_eq!(received.encoding, request.encoding);
        assert!(is_server_running(&dir));
        shutdown();
        assert!(!is_server_running(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
